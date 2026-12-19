//! The balance sheet (#1765): `mmorpg-scenario balance`.
//!
//! Every playable class fights every Greyhaven creature template at each of its levels, alone
//! and in pulls of two and three, on flat ground through the ordinary zone simulation
//! (`ZoneSimulation`), with the hosted creature templates, creature abilities, shields, boss
//! rules and fight kits. The shared fight bot plays each character from its own view, then
//! rests until its health and mana are back.
//! The runner owns no rules and writes no content: it measures time-to-kill, damage taken,
//! health left, resource flow, downtime and deaths, aggregates them over seeds and flags the
//! cells outside proposed target bands. Every number is deterministic for the content and
//! seeds; wall-clock time is never read.

mod sheet;

use std::process::ExitCode;
use std::sync::Arc;

use mmorpg_core::greyhaven_vale::units;
use mmorpg_core::{
    AbilityEffect, CharacterId, CharacterLocation, CharacterRecord, ClassChoice, CreatureBehaviour,
    CreatureId, CreatureSpawn, CreatureTemplate, EphemeralCharacterBuild, FightAim, FightInput,
    PLAYER_HALF_EXTENTS_UNITS, PlayerClass, ResourceKind, Sex, StaticCollider, TICK_HZ, ZoneAreas,
    ZoneCommand, ZoneContent, ZoneDefinition, ZoneId, ZoneSimulation, ZoneSnapshot,
};
use mmorpg_fight_bot::Skill as BotSkill;
use strum::VariantArray;

pub use sheet::{Cell, CellResult, Summary};

const USAGE: &str = "usage: mmorpg-scenario balance [--seeds N] [--threads N] [--class NAME] [--template ID] [--out DIR] [--skilled] [--trace]";

const ZONE: ZoneId = ZoneId::new(1);
const PLAYER: u32 = 1;
/// Creatures stand this far north of the player, outside every aggro radius (at most 20 m).
const SPAWN_DISTANCE_UNITS: i32 = 2_200;
/// A bat waits this far away, inside its 15 m leash.
const FLIER_DISTANCE_UNITS: i32 = 1_200;
/// Pull members stand this far apart, well inside the 8 m assist radius.
const PULL_SPACING_UNITS: i32 = 250;
/// A fight that has not ended after this long is a timeout.
const FIGHT_LIMIT_TICKS: u64 = 120 * TICK_HZ as u64;
/// Resting stops at this long even if the character has not recovered.
const REST_LIMIT_TICKS: u64 = 180 * TICK_HZ as u64;
/// Rest ends when health and mana are back to this percentage of their maximum.
const RECOVERED_PERCENT: u32 = 95;

/// The gear a character of `level` wears: what creation hands out below level 3, then the
/// class weapon and Greyhaven's catalog armour (`EphemeralCharacterBuild::standard`).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum Gear {
    Starter,
    Standard,
}

impl Gear {
    #[must_use]
    pub const fn for_level(level: u8) -> Self {
        if level < 3 {
            Self::Starter
        } else {
            Self::Standard
        }
    }

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Starter => "starter",
            Self::Standard => "standard",
        }
    }
}

/// The same fighter brain at novice and expert skill. The novice stands in blows
/// so the baseline measures the damage a player takes without rolling.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Ord, PartialOrd)]
pub enum Skill {
    #[default]
    Unskilled,
    Skilled,
}

impl Skill {
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Unskilled => "unskilled",
            Self::Skilled => "skilled",
        }
    }
}

/// How hard a template is meant to be: elite, a heavy non-elite (200 health or more at its
/// level, a large or armoured foe) or an ordinary creature.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum Tier {
    Normal,
    Heavy,
    Elite,
}

impl Tier {
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Heavy => "heavy",
            Self::Elite => "elite",
        }
    }

    fn of(template: &CreatureTemplate, level: u8) -> Self {
        if template.elite {
            Self::Elite
        } else if health_at(template, level) >= 200 {
            Self::Heavy
        } else {
            Self::Normal
        }
    }
}

/// A template's maximum health at `level`.
#[must_use]
pub fn health_at(template: &CreatureTemplate, level: u8) -> u32 {
    template.health
        + template.health_per_level * u32::from(level.saturating_sub(template.min_level))
}

/// One fight's measurements.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Fight {
    pub outcome: Outcome,
    /// Ticks from the first command to the last creature's death, the player's death or the
    /// limit.
    pub fight_ticks: u64,
    pub max_health: u32,
    pub damage_taken: u32,
    pub healed: u32,
    pub health_left: u32,
    pub resource_max: u16,
    pub resource_start: u16,
    pub resource_spent: u32,
    pub resource_gained: u32,
    pub resource_end: u16,
    /// Ticks resting after a win until recovered, or [`REST_LIMIT_TICKS`].
    pub rest_ticks: u64,
    pub rest_capped: bool,
    pub rest_health_gained: u32,
    pub rest_mana_gained: u32,
    pub abilities_used: u32,
    pub swings: u32,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Outcome {
    #[default]
    Win,
    Death,
    Timeout,
}

/// The run's options.
#[derive(Clone, Debug)]
pub struct Options {
    pub seeds: u32,
    pub threads: usize,
    pub class: Option<PlayerClass>,
    pub template: Option<u32>,
    /// How the bots play; the sheet compares both (#1770), `--trace` follows this one.
    pub skill: Skill,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            seeds: 4,
            threads: 2,
            class: None,
            template: None,
            skill: Skill::Unskilled,
        }
    }
}

pub fn main(arguments: &[String]) -> ExitCode {
    let mut options = Options::default();
    let mut out = None;
    let mut trace = false;
    let mut arguments = arguments.iter();
    while let Some(argument) = arguments.next() {
        let mut value = |name: &str| {
            arguments
                .next()
                .cloned()
                .ok_or_else(|| format!("{name} needs a value"))
        };
        let parsed: Result<(), String> = match argument.as_str() {
            "-h" | "--help" => {
                println!("{USAGE}");
                return ExitCode::SUCCESS;
            }
            "--seeds" => value("--seeds").and_then(|text| {
                options.seeds = text.parse().map_err(|_| format!("bad --seeds {text}"))?;
                Ok(())
            }),
            "--threads" => value("--threads").and_then(|text| {
                options.threads = text
                    .parse::<usize>()
                    .map_err(|_| format!("bad --threads {text}"))?
                    .max(1);
                Ok(())
            }),
            "--class" => value("--class").and_then(|text| {
                options.class = Some(
                    PlayerClass::VARIANTS
                        .iter()
                        .copied()
                        .find(|class| class.name() == text)
                        .ok_or_else(|| format!("unknown class {text}"))?,
                );
                Ok(())
            }),
            "--template" => value("--template").and_then(|text| {
                options.template =
                    Some(text.parse().map_err(|_| format!("bad --template {text}"))?);
                Ok(())
            }),
            "--skilled" => {
                options.skill = Skill::Skilled;
                Ok(())
            }
            "--trace" => {
                trace = true;
                Ok(())
            }
            "--out" => value("--out").map(|text| out = Some(std::path::PathBuf::from(text))),
            other => Err(format!("unknown argument {other}")),
        };
        if let Err(error) = parsed {
            eprintln!("{error}\n{USAGE}");
            return ExitCode::from(2);
        }
    }
    if options.seeds == 0 {
        eprintln!("--seeds must be at least 1\n{USAGE}");
        return ExitCode::from(2);
    }
    if trace {
        // Every selected cell's first seed, tick by tick: for checking what a bot does.
        mmorpg_core::greyhaven_vale::install();
        for cell in cells(&options) {
            println!("# {cell:?}");
            let fight = fight(&cell, 0, options.skill, true);
            println!("# {fight:?}");
        }
        return ExitCode::SUCCESS;
    }
    // The sheet is the unskilled bots' (#1765); skilled bots (#1770) play the same matrix
    // beside it, and the sheet closes with both side by side.
    let results = run(&Options {
        skill: Skill::Unskilled,
        ..options.clone()
    });
    let skilled = run(&Options {
        skill: Skill::Skilled,
        ..options.clone()
    });
    let summary = Summary::new(&results, options.seeds);
    let mut markdown = summary.markdown(&results);
    markdown.push_str(&sheet::skill_comparison(&results, &skilled));
    match out {
        Some(dir) => {
            let written = std::fs::create_dir_all(&dir)
                .and_then(|()| std::fs::write(dir.join("sheet.md"), &markdown))
                .and_then(|()| std::fs::write(dir.join("cells.csv"), sheet::csv(&results)))
                .and_then(|()| std::fs::write(dir.join("cells-skilled.csv"), sheet::csv(&skilled)));
            if let Err(error) = written {
                eprintln!("{}: {error}", dir.display());
                return ExitCode::from(2);
            }
            println!(
                "{} cells, {} fights; {} outliers; written to {}",
                results.len(),
                results.len() as u64 * u64::from(options.seeds),
                summary.outliers.len(),
                dir.display()
            );
        }
        None => print!("{markdown}"),
    }
    ExitCode::SUCCESS
}

/// Every cell of the matrix: each class at each level of each fightable template, alone, and
/// in pulls of two and three for the aggressive ordinary templates.
#[must_use]
pub fn cells(options: &Options) -> Vec<Cell> {
    let hosted = mmorpg_core::greyhaven_vale::content();
    let mut cells = Vec::new();
    for template in hosted.creature_templates() {
        if template.prop().is_some()
            || template.min_level == template.max_level
                && template.health_per_level == 0
                && template.damage == [1, 1]
        {
            // Props and the practice yard's sparring partner (1 damage) are not fights.
            continue;
        }
        if options.template.is_some_and(|id| id != template.id.get()) {
            continue;
        }
        for level in template.min_level..=template.max_level {
            let tier = Tier::of(template, level);
            let pulls: &[u8] =
                if tier != Tier::Normal || template.behaviour != CreatureBehaviour::Aggressive {
                    &[1]
                } else {
                    &[1, 2, 3]
                };
            for &pull in pulls {
                for &class in PlayerClass::VARIANTS {
                    if options.class.is_some_and(|only| only != class) {
                        continue;
                    }
                    cells.push(Cell {
                        class,
                        level,
                        gear: Gear::for_level(level),
                        template: template.id.get(),
                        name: template.name.to_string(),
                        family: format!("{:?}", template.family).to_lowercase(),
                        tier,
                        creature_health: health_at(template, level),
                        pull,
                    });
                }
            }
        }
    }
    cells.sort();
    cells
}

/// Runs every cell over `options.seeds` seeds on `options.threads` threads; the results are in
/// cell order whatever the thread count.
#[must_use]
pub fn run(options: &Options) -> Vec<CellResult> {
    mmorpg_core::greyhaven_vale::install();
    let cells = cells(options);
    let next = std::sync::atomic::AtomicUsize::new(0);
    let mut results: Vec<Option<CellResult>> = vec![None; cells.len()];
    let slots = std::sync::Mutex::new(&mut results);
    std::thread::scope(|scope| {
        for _ in 0..options.threads {
            scope.spawn(|| {
                loop {
                    let index = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let Some(cell) = cells.get(index) else {
                        break;
                    };
                    let fights = (0..options.seeds)
                        .map(|seed| fight(cell, u64::from(seed), options.skill, false))
                        .collect::<Vec<_>>();
                    let result = CellResult::new(cell.clone(), &fights);
                    slots.lock().expect("no worker panicked")[index] = Some(result);
                }
            });
        }
    });
    results
        .into_iter()
        .map(|result| result.expect("every cell ran"))
        .collect()
}

/// The arena a cell fights in: 200 m of flat ground, the template's creatures to the north and
/// the hosted rules that bind to the template.
fn arena(cell: &Cell, seed: u64) -> Arc<ZoneContent> {
    let hosted = mmorpg_core::greyhaven_vale::content();
    let template = hosted
        .creature_templates()
        .iter()
        .find(|template| template.id.get() == cell.template)
        .expect("cells name hosted templates")
        .clone();
    let ground = ZoneDefinition::with_spawn_grid(
        mmorpg_core::STANDARD_GRAVITY,
        mmorpg_core::SpawnGrid {
            // Out of the way: the character enters at its record's position.
            origin: [-8_000, -8_000],
            columns: 4,
            spacing: 100,
        },
        vec![StaticCollider {
            id: 1,
            position: [0, -50, 0],
            half_extents: [10_000, 50, 10_000],
        }],
    )
    .expect("flat ground is valid");
    let offsets: &[i32] = match cell.pull {
        1 => &[0],
        2 => &[-PULL_SPACING_UNITS / 2, PULL_SPACING_UNITS / 2],
        _ => &[-PULL_SPACING_UNITS, 0, PULL_SPACING_UNITS],
    };
    // A flier gives a fight up 15 m from its roost (`flight::LEASH_UNITS`), so it waits closer.
    let distance = if template.family == mmorpg_core::CreatureFamily::Bat {
        FLIER_DISTANCE_UNITS
    } else {
        SPAWN_DISTANCE_UNITS
    };
    let spawns = offsets
        .iter()
        .enumerate()
        .map(|(index, &x)| CreatureSpawn {
            id: CreatureId::new(index as u32 + 1),
            template: template.id,
            position: [x, distance],
            // Facing the player, to the south.
            facing: 32_768,
            wander_radius: 0,
            levels: Some([cell.level, cell.level]),
        })
        .collect();
    let id = template.id;
    let content = ZoneContent::new(
        ground,
        ZoneAreas::default(),
        vec![template],
        spawns,
        Vec::new(),
        [0, -5_000],
    )
    .expect("the arena is valid")
    .with_rng_seed(
        0x00ba_1a9c_e000 ^ seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ u64::from(cell.level),
    )
    .with_fight_rules(hosted.fight_rules().expect("Greyhaven has fight kits"))
    .with_foes(
        units::foes()
            .into_iter()
            .filter(|(template, _)| *template == id)
            .collect(),
    )
    .expect("the hosted foe has a motion source")
    .with_creature_abilities(
        hosted
            .creature_abilities()
            .iter()
            .copied()
            .filter(|(template, _)| *template == id)
            .collect(),
    )
    .expect("hosted creature abilities are valid")
    .with_bosses(
        units::bosses()
            .into_iter()
            .filter(|boss| boss.template == id)
            .collect(),
    )
    .expect("hosted boss rules are valid")
    .with_shielded(
        units::greyhaven_shielded()
            .into_iter()
            .filter(|template| *template == id)
            .collect(),
    )
    .expect("hosted shields are valid");
    Arc::new(content)
}

/// The cell's character: a fresh record of the class at the cell's level, its gear, full
/// health and the level's starting resource, at the origin facing the creatures.
fn character(cell: &Cell, content: &Arc<ZoneContent>) -> CharacterRecord {
    let choice = ClassChoice {
        class: cell.class,
        sex: Sex::Female,
    };
    let id = CharacterId::new(format!("balance-{}", cell.class.name())).expect("a valid id");
    let mut record =
        CharacterRecord::fresh(ZONE, Arc::clone(content), choice, id).expect("a fresh record");
    record.level = cell.level;
    record.experience = 0;
    if cell.gear == Gear::Standard {
        record.equipment = EphemeralCharacterBuild::standard(choice)
            .expect("the standard gear is valid")
            .equipment();
    }
    record.health =
        mmorpg_core::unit::player_max_health(cell.level) + record.equipment.totals().bonus_health();
    record.resource = cell.class.resource().start(cell.level);
    record.location = CharacterLocation {
        zone_id: ZONE,
        position: [0, PLAYER_HALF_EXTENTS_UNITS[1], 0],
        facing: 0,
    };
    record
}

/// Plays one fight and the rest after it; `trace` prints every tick.
#[must_use]
pub fn fight(cell: &Cell, seed: u64, skill: Skill, trace: bool) -> Fight {
    let content = arena(cell, seed);
    let record = character(cell, &content);
    let mut zone = ZoneSimulation::with_content(ZONE, Arc::clone(&content)).expect("arena zone");
    zone.admit_character(PLAYER, &record)
        .expect("the record fits the arena");
    let profile = match skill {
        Skill::Unskilled => BotSkill {
            dodge: 0.0,
            ..BotSkill::NOVICE
        },
        Skill::Skilled => BotSkill::EXPERT,
    };
    let mut bot = mmorpg_fight_bot::Bot::new(profile, seed);
    let mut sequence = 0;
    let mut send = |zone: &mut ZoneSimulation, command| {
        sequence += 1;
        zone.apply_command(PLAYER, sequence, command)
            .expect("a valid bot command");
    };
    send(&mut zone, ZoneCommand::SetWeaponDrawn(true));
    for _ in 0..10 {
        zone.advance_tick().expect("the arena steps");
    }
    let mut view = zone
        .snapshot_for_player(PLAYER)
        .expect("the player sees itself");
    let mut measured = Fight {
        max_health: view.viewer.max_health,
        resource_max: view.viewer.resource.map_or(0, |resource| resource.max),
        resource_start: view.viewer.resource.map_or(0, |resource| resource.value),
        ..Fight::default()
    };
    let mut health = view.viewer.health;
    let mut resource = measured.resource_start;
    let mut ticks = 0;
    measured.outcome = loop {
        if view.viewer.dead {
            break Outcome::Death;
        }
        if creatures_alive(&view) == 0 && ticks > 0 {
            break Outcome::Win;
        }
        if ticks >= FIGHT_LIMIT_TICKS {
            break Outcome::Timeout;
        }
        for command in bot.play(&zone, PLAYER) {
            if let ZoneCommand::Fight { input, .. } = command {
                match input {
                    FightInput::Ability(_) => measured.abilities_used += 1,
                    FightInput::Basic | FightInput::Release => measured.swings += 1,
                    _ => {}
                }
            }
            send(&mut zone, command);
        }
        zone.advance_tick().expect("the arena steps");
        ticks += 1;
        view = zone
            .snapshot_for_player(PLAYER)
            .expect("the player sees itself");
        track(&view, &mut health, &mut resource, &mut measured);
        if trace {
            trace_line(ticks, &view);
        }
    };
    measured.fight_ticks = ticks;
    measured.health_left = view.viewer.health;
    measured.resource_end = view.viewer.resource.map_or(0, |resource| resource.value);
    if measured.outcome == Outcome::Win {
        let mana = view
            .viewer
            .resource
            .is_some_and(|resource| resource.kind == ResourceKind::Mana);
        let start_health = view.viewer.health;
        let start_mana = if mana { measured.resource_end } else { 0 };
        let mut rest = 0_u64;
        while !recovered(&view, mana) && rest < REST_LIMIT_TICKS {
            if rest == 0 {
                send(
                    &mut zone,
                    ZoneCommand::Move {
                        forward: 0,
                        strafe: 0,
                        facing: 0,
                    },
                );
            }
            if rest.is_multiple_of(TICK_HZ as u64)
                && let Some(slot) = rest_heal(&view)
            {
                send(
                    &mut zone,
                    ZoneCommand::Fight {
                        input: FightInput::Ability(slot),
                        aim: FightAim { yaw: 0, pitch: 0 },
                    },
                );
            }
            zone.advance_tick().expect("the arena steps");
            rest += 1;
            view = zone
                .snapshot_for_player(PLAYER)
                .expect("the player sees itself");
        }
        measured.rest_ticks = rest;
        measured.rest_capped = !recovered(&view, mana);
        measured.rest_health_gained = view.viewer.health.saturating_sub(start_health);
        if mana {
            measured.rest_mana_gained = u32::from(
                view.viewer
                    .resource
                    .map_or(0, |resource| resource.value)
                    .saturating_sub(start_mana),
            );
        }
    }
    measured
}

/// Rest uses the actual equipped heal, including its cost and cooldown.
fn rest_heal(view: &ZoneSnapshot) -> Option<u8> {
    if view.viewer.health * 100 >= view.viewer.max_health * 80 {
        return None;
    }
    let bar = view.fight_view()?;
    let slot = bar.slots.iter().position(|slot| {
        slot.cooldown == 0
            && slot.cost <= bar.bar[0]
            && !view.auras.iter().any(|aura| aura.ability == slot.ability)
            && mmorpg_core::ability_by_id(slot.ability).is_some_and(|ability| {
                matches!(
                    ability.effect,
                    AbilityEffect::HealOverTime { .. } | AbilityEffect::Bandage { .. }
                )
            })
    })?;
    u8::try_from(slot).ok()
}

fn trace_line(tick: u64, view: &ZoneSnapshot) {
    let units: Vec<String> = view
        .entities
        .iter()
        .filter(|unit| unit.kind != mmorpg_core::EntityKind::Player)
        .map(|unit| {
            format!(
                "{:?}{} ({},{}) {}%{}",
                unit.kind,
                unit.id,
                unit.position[0],
                unit.position[2],
                unit.health_percent,
                if unit.flags.dead { " dead" } else { "" }
            )
        })
        .collect();
    let me = view
        .entities
        .iter()
        .find(|unit| unit.kind == mmorpg_core::EntityKind::Player)
        .map_or([0; 3], |unit| unit.position);
    println!(
        "t={tick} me=({},{}) hp={}/{} res={} cast={:?} target={:?} [{}] events={:?}",
        me[0],
        me[2],
        view.viewer.health,
        view.viewer.max_health,
        view.viewer.resource.map_or(0, |resource| resource.value),
        view.viewer.cast.map(|cast| cast.ability.get()),
        view.viewer.target,
        units.join(", "),
        view.events
    );
}

fn creatures_alive(view: &ZoneSnapshot) -> usize {
    view.entities
        .iter()
        .filter(|unit| unit.kind == mmorpg_core::EntityKind::Creature && !unit.flags.dead)
        .count()
}

fn recovered(view: &ZoneSnapshot, mana: bool) -> bool {
    let full = |value: u32, max: u32| value * 100 >= max * RECOVERED_PERCENT;
    full(view.viewer.health, view.viewer.max_health)
        && (!mana
            || view
                .viewer
                .resource
                .is_none_or(|resource| full(u32::from(resource.value), u32::from(resource.max))))
}

fn track(view: &ZoneSnapshot, health: &mut u32, resource: &mut u16, measured: &mut Fight) {
    let now = view.viewer.health;
    if now < *health {
        measured.damage_taken += *health - now;
    } else {
        measured.healed += now - *health;
    }
    *health = now;
    let value = view.viewer.resource.map_or(0, |resource| resource.value);
    if value < *resource {
        measured.resource_spent += u32::from(*resource - value);
    } else {
        measured.resource_gained += u32::from(value - *resource);
    }
    *resource = value;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cell_replays_exactly_and_the_matrix_covers_every_class() {
        mmorpg_core::greyhaven_vale::install();
        let options = Options {
            template: Some(1),
            ..Options::default()
        };
        let cells = cells(&options);
        // The Timber Wolf's two levels, alone and in pulls of two and three, for every class.
        assert_eq!(cells.len(), 2 * 3 * PlayerClass::VARIANTS.len());
        let cell = &cells[0];
        assert_eq!(
            (cell.level, cell.pull, cell.class),
            (1, 1, PlayerClass::Warden)
        );
        let first = fight(cell, 0, Skill::Unskilled, false);
        assert_eq!(
            first,
            fight(cell, 0, Skill::Unskilled, false),
            "a fight replays exactly"
        );
        assert_eq!(first.outcome, Outcome::Win);
        assert!(first.damage_taken > 0 && first.fight_ticks > 0);
    }

    /// A skilled bot rolls from a boar's charges (#1770) and takes less from it.
    #[test]
    fn a_skilled_bot_rolls_from_a_boars_charges() {
        mmorpg_core::greyhaven_vale::install();
        let options = Options {
            template: Some(2),
            class: Some(PlayerClass::Warden),
            ..Options::default()
        };
        let cell = &cells(&options)[0];
        let unskilled = fight(cell, 0, Skill::Unskilled, false);
        let skilled = fight(cell, 0, Skill::Skilled, false);
        assert_eq!(skilled.outcome, Outcome::Win);
        assert!(
            skilled.damage_taken < unskilled.damage_taken,
            "{skilled:?} against {unskilled:?}"
        );
    }
}
