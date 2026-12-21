//! The fight lab (#1906, Atlas 5.2.i1906): `mmorpg-scenario fight-lab`.
//!
//! Bots fight by the fresh fighting rules in the combat sandbox's zone itself, through a
//! player's commands: every fight weapon against every fight weapon (two bot-driven players
//! hostile to each other, as the sandbox's trainee and its partner are), and every weapon
//! against the sandbox's own enemy groups, which fight on their skeletons (#1916). The lab
//! owns no host, no rules and no numbers: the fight is the sandbox's content
//! (`mmorpg_core::sandbox`) run by the ordinary zone simulation, the bots are
//! `mmorpg-fight-bot`'s one brain, and what a fight measures (who is left standing, how long it
//! took, the health left, and which move or ability each point of damage came from) is read off
//! the zone. Every number is deterministic for the content and the seed; wall-clock time is
//! only reported beside the table, never in it.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::process::ExitCode;
use std::sync::{Arc, LazyLock};

use mmorpg_core::sim_fight::MoveRef;
use mmorpg_core::{
    CharacterId, CharacterLocation, CharacterRecord, ClassChoice, EntityRef,
    EphemeralCharacterBuild, Equipment, EquipmentSlot, FightFrom, FightKit, ItemId,
    PLAYER_HALF_EXTENTS_UNITS, PlayerClass, PlayerId, Sex, TICK_HZ, ZoneCommand, ZoneEvent,
    ZoneSimulation,
};
use mmorpg_fight_bot::{Bot, Skill};
use mmorpg_greyhaven::sandbox;

const USAGE: &str = "usage: mmorpg-scenario fight-lab [--fights N] [--skill novice|average|expert] [--distance METRES] [--seed S] [--threads N] [--out DIR]\n       mmorpg-scenario fight-lab [--fights N] [--skill NAME] [--distance METRES] [--seed S] [--threads N] --mirror\n       mmorpg-scenario fight-lab [--skill NAME] [--distance METRES] [--seed S] --trace WEAPON <WEAPON|wolves|bandits|brute|camp>\n       mmorpg-scenario fight-lab [--skill NAME] [--distance METRES] [--seed S] --record WEAPON <WEAPON|wolves|bandits|brute|camp> OUT.json";

/// The players of a fight: side A, and side B when it is a fighter.
const A: PlayerId = 1;
const B: PlayerId = 2;
/// The level every fighter and enemy group fights at, and the gear a fighter wears.
const LEVEL: u8 = 6;
/// A fight not over by then is a draw: 90 s.
const LIMIT_TICKS: u64 = 90 * TICK_HZ as u64;
/// The middle of the sandbox's fight floor (Z, in units): two fighters start either side of it.
const FLOOR_MIDDLE: i32 = -1_000;

/// One of the sandbox's fight kits (#1908, `mmorpg_core::sandbox::fight_kits`): the items a
/// fighter equips, in the hands of the class whose slots it fights with, as the approved demo
/// pairs them: the Warden's slots for every blade, staff and mace, the Ranger's for the bow,
/// the Arcanist's for the wand. A fighter holds what its items say; the lab arms it with
/// nothing else.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Kit {
    pub name: &'static str,
    /// What the table's JSON and `--trace` call it: the fight weapon's name, with `+shield`
    /// when a shield is carried beside it.
    pub key: &'static str,
    pub class: PlayerClass,
    /// The items in its hands.
    pub main_hand: ItemId,
    pub off_hand: Option<ItemId>,
}

/// The lab's kits: every fight weapon as items, the sword with a shield and without.
pub static KITS: LazyLock<Vec<Kit>> = LazyLock::new(|| {
    mmorpg_greyhaven::install();
    sandbox::fight_kits()
        .into_iter()
        .map(|kit| {
            let weapon = kit.weapon.name();
            Kit {
                name: kit.name,
                key: if kit.shield {
                    // Built once for the process.
                    format!("{weapon}+shield").leak()
                } else {
                    weapon
                },
                class: match weapon {
                    "bow" => PlayerClass::Ranger,
                    "wand" => PlayerClass::Arcanist,
                    _ => PlayerClass::Warden,
                },
                main_hand: kit.main_hand,
                off_hand: kit.off_hand,
            }
        })
        .collect()
});

/// One enemy group of the sandbox: creatures by template name, how many, the bearing they stand
/// at from the fighter's start (degrees to its right) and how much farther than the fight's
/// distance (centimetres).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Pack {
    pub key: &'static str,
    pub name: &'static str,
    pub groups: &'static [(&'static str, u8, i16, u16)],
}

pub const PACKS: [Pack; 4] = [
    Pack {
        key: "wolves",
        name: "Three wolves",
        groups: &[("Timber Wolf", 3, 0, 0)],
    },
    Pack {
        key: "bandits",
        name: "Two bandits",
        groups: &[("Redbrand Bandit", 2, 0, 0)],
    },
    Pack {
        key: "brute",
        name: "A brute",
        groups: &[("Redbrand Brute", 1, 0, 0)],
    },
    Pack {
        key: "camp",
        name: "Two bandits and a brute",
        groups: &[
            ("Redbrand Bandit", 1, -12, 0),
            ("Redbrand Brute", 1, 0, 150),
            ("Redbrand Bandit", 1, 12, 0),
        ],
    },
];

/// Who stands against side A.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Foe {
    Fighter(Kit, Skill),
    Pack(Pack),
}

/// One fight: side A's bot against a second bot or an enemy group.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Setup {
    pub kit: Kit,
    pub skill: Skill,
    pub foe: Foe,
    /// How far apart the sides start, in centimetres.
    pub distance: u16,
    pub seed: u64,
    /// The sides take each other's player numbers: side A is player 2, where it stood. A
    /// diagnosis of what a player number alone decides; the table never swaps.
    pub swapped: bool,
}

/// How a fight ended.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Outcome {
    /// The side left standing: 0 for A, 1 for B; `None` when time ran out or both fell.
    pub winner: Option<u8>,
    pub ticks: u64,
    /// The health each side has left, in thousandths of its whole.
    pub left: [u32; 2],
    /// Side A's damage by where it came from.
    pub dealt: BTreeMap<String, u64>,
    /// Side B's damage, when it is a fighter.
    pub taken: u64,
}

/// The fighters' records, built once: for each kit a level 6 character of its class in
/// standard armour with the kit's items in its hands, with full health and class bar, as every
/// sandbox fight starts its fighters.
pub struct Records {
    by_kit: Vec<(Kit, CharacterRecord)>,
}

impl Records {
    /// # Panics
    /// When the sandbox's content refuses a standard character or a kit's items, which no
    /// checked-in content does.
    #[must_use]
    pub fn new() -> Self {
        mmorpg_greyhaven::install();
        let content = sandbox::empty();
        let mut by_kit: Vec<(Kit, CharacterRecord)> = Vec::new();
        for &kit in KITS.iter() {
            let choice = ClassChoice {
                class: kit.class,
                sex: Sex::Female,
            };
            let id = CharacterId::new(format!("fight-lab-{}", kit.class.name()))
                .expect("a valid character id");
            let mut record =
                CharacterRecord::fresh(sandbox::ZONE_ID, Arc::clone(&content), choice, id)
                    .expect("a fresh record");
            record.level = LEVEL;
            record.experience = 0;
            record.quests.taught = mmorpg_core::apprenticeship::previously_taught(kit.class, LEVEL);
            // The standard armour; the hands hold the kit's items and nothing else (#1908).
            let mut slots = *EphemeralCharacterBuild::standard(choice)
                .expect("the standard gear is valid")
                .equipment()
                .slots();
            slots[usize::from(EquipmentSlot::MainHand.index())] = Some(kit.main_hand);
            slots[usize::from(EquipmentSlot::OffHand.index())] = kit.off_hand;
            record.equipment = Equipment::from_slots(slots).expect("the kit's items fit its hands");
            record.health = mmorpg_core::unit::player_max_health(LEVEL)
                + record.equipment.totals().bonus_health();
            record.resource = kit.class.resource().max(LEVEL);
            by_kit.push((kit, record));
        }
        Self { by_kit }
    }

    /// The record of `kit`'s fighter standing at `[x, z]` (units), facing `facing`.
    fn at(&self, kit: Kit, [x, z]: [i32; 2], facing: u16) -> CharacterRecord {
        let mut record = self
            .by_kit
            .iter()
            .find(|(other, _)| *other == kit)
            .map(|(_, record)| record.clone())
            .expect("every kit has a record");
        record.location = CharacterLocation {
            zone_id: sandbox::ZONE_ID,
            position: [x, PLAYER_HALF_EXTENTS_UNITS[1], z],
            facing,
        };
        record
    }
}

impl Default for Records {
    fn default() -> Self {
        Self::new()
    }
}

/// The sandbox opponents of `pack`, `distance` centimetres ahead of the start.
fn opponents(pack: Pack, distance: u16) -> Vec<sandbox::Opponent> {
    let templates = sandbox::opponent_templates();
    pack.groups
        .iter()
        .map(|&(name, count, bearing, farther)| {
            let (template, _, [low, high]) = templates
                .iter()
                .find(|(_, other, _)| other == name)
                .cloned()
                .expect("the sandbox spawns the lab's creatures");
            sandbox::Opponent {
                template,
                level: LEVEL.clamp(low, high),
                count,
                distance: distance + farther,
                bearing,
            }
        })
        .collect()
}

/// Where a kit's damage came from, as the table names it: the weapon's chain, its finisher, its
/// move while running, backing off or in the air, its charged move, or a class ability by name.
fn source(kit: &FightKit, from: FightFrom) -> String {
    let of_move = |named: MoveRef| match named {
        MoveRef::Chain(0 | 1) => "chain".to_owned(),
        MoveRef::Chain(_) => "finisher".to_owned(),
        MoveRef::Running => "running".to_owned(),
        MoveRef::Backing => "backing".to_owned(),
        MoveRef::Airborne => "airborne".to_owned(),
        MoveRef::Charged(_) => "charged".to_owned(),
        MoveRef::Slot { .. } => kit
            .kit
            .mv(named)
            .and_then(|mv| mv.ability.clone())
            .unwrap_or_else(|| "slot".to_owned()),
    };
    match from {
        FightFrom::Move(named) => of_move(named),
        // An ability names the first of the kit's moves that looses it: a bow's split shot is
        // its finisher before it is its move in the air.
        FightFrom::Ability(ability) => kit
            .kit
            .moves()
            .find(|&(named, _)| kit.ability(named) == Some(ability))
            .map(|(named, _)| of_move(named))
            .or_else(|| {
                mmorpg_core::ability_by_id(ability)
                    .map(|ability| ability.name.to_lowercase().replace(' ', "-"))
            })
            .unwrap_or_else(|| "other".to_owned()),
        FightFrom::Other => "other".to_owned(),
    }
}

/// The kit `player` plays by in `zone`: what its body shows of its hands and class, which its
/// equipped items alone decide.
fn fight_kit(zone: &ZoneSimulation, player: PlayerId) -> &'static FightKit {
    let tell = zone
        .fight_tell(player)
        .expect("a sandbox fighter plays by the fresh rules");
    mmorpg_core::fight_rules().kit(tell.arms, tell.class)
}

/// One fighter as the lab drives it.
struct Side {
    player: PlayerId,
    bot: Bot,
    sequence: u32,
}

impl Side {
    /// Admits the fighter of `record` as `player` where it stands, its weapon drawn, and gives
    /// it a bot. It fights with the items the record holds.
    fn enter(
        zone: &mut ZoneSimulation,
        player: PlayerId,
        record: &CharacterRecord,
        bot: Bot,
    ) -> Self {
        zone.admit_character(player, record)
            .expect("the sandbox admits a standard fighter");
        zone.ready_sandbox_fighter(player)
            .expect("a sandbox readies its fighters");
        Self {
            player,
            bot,
            sequence: 0,
        }
    }
}

/// What a fight shows whoever follows it.
pub enum Watch<'a> {
    /// The zone as the fight starts: its fighters in, before any command.
    Start(&'a ZoneSimulation),
    /// A command a bot sends, with its player, before the zone takes it.
    Command(PlayerId, &'a ZoneCommand),
    /// The zone after a tick.
    Tick(&'a ZoneSimulation),
}

/// Plays one fight to its end; `watch` sees every command a bot sends and the zone after every
/// tick.
///
/// # Panics
/// When the zone refuses a bot's command or a tick, which is a defect of the bot or the zone.
pub fn fight_watched(records: &Records, setup: &Setup, mut watch: impl FnMut(Watch)) -> Outcome {
    let [start_x, start_z] = sandbox::START;
    let (enemies, place_a, place_b) = match setup.foe {
        Foe::Pack(pack) => (
            opponents(pack, setup.distance),
            ([start_x, start_z], sandbox::START_FACING),
            None,
        ),
        Foe::Fighter(..) => {
            let half = i32::from(setup.distance) / 2;
            (
                Vec::new(),
                ([0, FLOOR_MIDDLE + half], sandbox::START_FACING),
                Some(([0, FLOOR_MIDDLE - half], 0)),
            )
        }
    };
    let pack_size: usize = enemies.iter().map(|group| usize::from(group.count)).sum();
    let content = sandbox::content_with(&enemies, true).expect("the lab's fights are valid");
    let mut zone = ZoneSimulation::with_world_seed(sandbox::ZONE_ID, content, setup.seed)
        .expect("a sandbox zone");
    // Side A is player 1 and side B player 2, unless the fight swaps their numbers.
    let (a, b) = if setup.swapped { (B, A) } else { (A, B) };
    let mut sides = vec![Side::enter(
        &mut zone,
        a,
        &records.at(setup.kit, place_a.0, place_a.1),
        Bot::new(setup.skill, mmorpg_core::rng::splitmix64(setup.seed ^ 0xa)),
    )];
    if let (Foe::Fighter(kit, skill), Some((at, facing))) = (setup.foe, place_b) {
        sides.push(Side::enter(
            &mut zone,
            b,
            &records.at(kit, at, facing),
            Bot::new(skill, mmorpg_core::rng::splitmix64(setup.seed ^ 0xb)),
        ));
    }
    let kit_a = fight_kit(&zone, a);
    watch(Watch::Start(&zone));
    let mut outcome = Outcome::default();
    let mut fallen = 0;
    let alive = |zone: &ZoneSimulation, player| zone.player_is_alive(player) == Some(true);
    while outcome.ticks < LIMIT_TICKS {
        // Both bots decide on the same zone before either's commands arrive.
        let commands: Vec<Vec<ZoneCommand>> = sides
            .iter_mut()
            .map(|side| side.bot.play(&zone, side.player))
            .collect();
        for (side, commands) in sides.iter_mut().zip(commands) {
            for command in commands {
                watch(Watch::Command(side.player, &command));
                side.sequence += 1;
                zone.apply_command(side.player, side.sequence, command)
                    .expect("the zone takes a bot's command");
            }
        }
        zone.advance_tick().expect("the sandbox steps");
        outcome.ticks += 1;
        watch(Watch::Tick(&zone));
        for hit in zone.fight_hits(a) {
            *outcome.dealt.entry(source(kit_a, hit.from)).or_default() += u64::from(hit.amount);
        }
        outcome.taken += zone
            .fight_hits(b)
            .iter()
            .map(|hit| u64::from(hit.amount))
            .sum::<u64>();
        fallen += zone
            .player_events(a)
            .iter()
            .filter(|event| {
                matches!(
                    event,
                    ZoneEvent::Died {
                        entity: EntityRef::Creature(_),
                        ..
                    }
                )
            })
            .count();
        let stands = [
            alive(&zone, a),
            match setup.foe {
                Foe::Fighter(..) => alive(&zone, b),
                Foe::Pack(_) => fallen < pack_size,
            },
        ];
        if stands != [true, true] {
            outcome.winner = match stands {
                [true, false] => Some(0),
                [false, true] => Some(1),
                _ => None,
            };
            break;
        }
    }
    let foe = matches!(setup.foe, Foe::Fighter(..)).then_some(b);
    outcome.left = health_left(&zone, a, foe, pack_size);
    outcome
}

/// [`fight_watched`] without a watcher.
#[must_use]
pub fn fight(records: &Records, setup: &Setup) -> Outcome {
    fight_watched(records, setup, |_| {})
}

/// The format of a [`record`]ed fight, which the combat sandbox's *Load* opens (#1785).
pub const HEADLESS_FORMAT: &str = "mmorpg-headless-fight";

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}

/// Plays one fight and writes it as a headless fight (#1785, Atlas 5.6.i1785): the sandbox fight
/// it is (as `mmorpg_local_host::sandbox::Fight` reads it), the zone's canonical snapshot as the
/// fight starts and every command both bots sent, with the tick, player and sequence the zone
/// took it at. The browser's local host plays it again through its one recorder
/// (`sandbox_recording::open`), so the page's *Load* opens it as a sandbox recording: its
/// inspector, summary and comparison work on it. Side A is the recording's viewer, side B its
/// partner when it is a fighter; `skill` names the bots' skill for the fight's setup.
///
/// # Panics
/// As [`fight_watched`], or when the sandbox's snapshot does not encode, a defect of the zone.
#[must_use]
pub fn record(records: &Records, setup: &Setup, skill: &str) -> (Outcome, serde_json::Value) {
    let mut start = None;
    let mut tick = 0;
    let mut sequences: BTreeMap<PlayerId, u32> = BTreeMap::new();
    let mut commands = Vec::new();
    let mut revision = 0;
    let outcome = fight_watched(records, setup, |watch| match watch {
        Watch::Start(zone) => {
            let snapshot = zone.snapshot().expect("the sandbox has a snapshot");
            tick = zone.current_tick();
            start = Some((
                mmorpg_protocol::encode_canonical_snapshot(&snapshot)
                    .expect("a sandbox snapshot encodes"),
                tick,
            ));
            revision = zone.content().revision();
        }
        Watch::Command(player, command) => {
            let sequence = sequences.entry(player).or_default();
            *sequence += 1;
            commands.push(serde_json::json!({
                "tick": tick,
                "player": player,
                "sequence": *sequence,
                "bytes": hex(&mmorpg_protocol::encode_command(*command)),
            }));
        }
        Watch::Tick(zone) => tick = zone.current_tick(),
    });
    let (start, start_tick) = start.expect("every fight starts");
    let (a, b) = if setup.swapped { (B, A) } else { (A, B) };
    let hands = |kit: Kit| {
        (
            kit.main_hand.get(),
            kit.off_hand.map_or(0, mmorpg_core::ItemId::get),
        )
    };
    let (main_hand, off_hand) = hands(setup.kit);
    let (opponents, partner) = match setup.foe {
        Foe::Pack(pack) => (opponents(pack, setup.distance), None),
        Foe::Fighter(kit, _) => {
            let (main_hand, off_hand) = hands(kit);
            (
                Vec::new(),
                Some(serde_json::json!({
                    "className": kit.class.name(),
                    "level": LEVEL,
                    "gear": "standard",
                    "mainHand": main_hand,
                    "offHand": off_hand,
                    "skill": skill,
                    "behaviour": "spar",
                    "distance": setup.distance,
                    "bearing": 0,
                })),
            )
        }
    };
    let fight = serde_json::json!({
        "opponents": opponents.iter().map(|group| serde_json::json!({
            "template": group.template.get(),
            "level": group.level,
            "count": group.count,
            "distance": group.distance,
            "bearing": group.bearing,
        })).collect::<Vec<_>>(),
        "partner": partner,
        "fresh": true,
        "mainHand": main_hand,
        "offHand": off_hand,
        "bot": skill,
    });
    let file = serde_json::json!({
        "format": HEADLESS_FORMAT,
        "fight": fight,
        "seed": setup.seed.to_string(),
        "contentRevision": format!("{revision:016x}"),
        "protocolId": mmorpg_protocol::PROTOCOL_ID,
        "viewer": a,
        "partner": matches!(setup.foe, Foe::Fighter(..)).then_some(b),
        "startTick": start_tick,
        "endTick": tick,
        "start": hex(&start),
        "commands": commands,
    });
    (outcome, file)
}

/// Plays one fight and prints what happens in it: each fight input and roll a bot sends, each
/// hit with where it came from, and once a second where the fighters stand. For checking what a
/// bot does.
fn trace(records: &Records, setup: &Setup) -> Outcome {
    let fighters = [true, matches!(setup.foe, Foe::Fighter(..))];
    let mut tick = 0;
    let outcome = fight_watched(records, setup, |watch| match watch {
        Watch::Command(player, ZoneCommand::Fight { input, aim }) => {
            println!(
                "{tick:5} player {player} {input:?} yaw {} pitch {}",
                aim.yaw, aim.pitch
            );
        }
        Watch::Command(player, ZoneCommand::Roll) => println!("{tick:5} player {player} rolls"),
        Watch::Start(_) | Watch::Command(..) => {}
        Watch::Tick(zone) => {
            tick = zone.current_tick();
            for (player, fights) in [A, B].into_iter().zip(fighters) {
                if !fights {
                    continue;
                }
                let kit = fight_kit(zone, player);
                // What the zone turned aside or refused.
                for event in zone.player_events(player) {
                    match event {
                        ZoneEvent::Blocked { source, target, .. }
                        | ZoneEvent::Miss { source, target }
                        | ZoneEvent::Evade { source, target }
                            if *source == EntityRef::Player(player) =>
                        {
                            println!("{tick:5} player {player} is turned aside by {target:?}");
                        }
                        ZoneEvent::Error { code, .. } => {
                            println!("{tick:5} player {player} is refused: {code:?}");
                        }
                        _ => {}
                    }
                }
                for hit in zone.fight_hits(player) {
                    println!(
                        "{tick:5} player {player} hits {:?} for {} with {}",
                        hit.target,
                        hit.amount,
                        source(kit, hit.from)
                    );
                }
            }
            if tick.is_multiple_of(u64::from(TICK_HZ)) {
                let at = |player| {
                    zone.player_motion(player)
                        .map(|(at, _)| format!("({:.1}, {:.1})", at[0] / 100.0, at[2] / 100.0))
                };
                let doing = |player| zone.fight_tell(player).and_then(|tell| tell.doing);
                println!(
                    "{tick:5} player 1 at {:?} doing {:?}; player 2 at {:?} doing {:?}",
                    at(A),
                    doing(A),
                    at(B),
                    doing(B)
                );
            }
        }
    });
    println!("{outcome:?}");
    outcome
}

/// The health each side has left, in thousandths: a fighter's own (side A's player `a`, and
/// side B's `b` when it is a fighter), an enemy group's as side A sees its creatures.
fn health_left(
    zone: &ZoneSimulation,
    a: PlayerId,
    b: Option<PlayerId>,
    pack_size: usize,
) -> [u32; 2] {
    let own = |player| {
        zone.snapshot_for_player(player).map_or(0, |view| {
            if view.viewer.dead {
                0
            } else {
                view.viewer.health * 1_000 / view.viewer.max_health.max(1)
            }
        })
    };
    let b = if let Some(b) = b {
        own(b)
    } else {
        let percent: u32 = zone.snapshot_for_player(a).map_or(0, |view| {
            view.entities
                .iter()
                .filter(|unit| unit.kind == mmorpg_core::EntityKind::Creature && !unit.flags.dead)
                .map(|unit| u32::from(unit.health_percent))
                .sum()
        });
        percent * 10 / u32::try_from(pack_size.max(1)).unwrap_or(1)
    };
    [own(a), b]
}

/// Many fights of one pairing, added up.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Tally {
    pub fights: u32,
    pub wins: u32,
    pub losses: u32,
    pub draws: u32,
    pub ticks: u64,
    /// Side A's health left over its wins, in thousandths.
    pub left: u64,
    pub dealt: BTreeMap<String, u64>,
}

impl Tally {
    fn count(&mut self, outcome: &Outcome) {
        self.fights += 1;
        match outcome.winner {
            Some(0) => {
                self.wins += 1;
                self.left += u64::from(outcome.left[0]);
            }
            Some(_) => self.losses += 1,
            None => self.draws += 1,
        }
        self.ticks += outcome.ticks;
        for (source, amount) in &outcome.dealt {
            *self.dealt.entry(source.clone()).or_default() += amount;
        }
    }

    /// `part` of `whole` in percent, rounded; 0 of nothing.
    fn percent(part: u32, whole: u32) -> u32 {
        (part * 100 + whole / 2).checked_div(whole).unwrap_or(0)
    }

    #[must_use]
    pub fn win_percent(&self) -> u32 {
        Self::percent(self.wins, self.fights)
    }

    /// The mean length of a fight, in tenths of a second.
    #[must_use]
    pub fn deciseconds(&self) -> u64 {
        let ticks = u64::from(self.fights) * u64::from(TICK_HZ);
        (self.ticks * 10 + ticks / 2)
            .checked_div(ticks)
            .unwrap_or(0)
    }

    /// Side A's mean health left after a win, in percent.
    #[must_use]
    pub fn left_percent(&self) -> u64 {
        let whole = u64::from(self.wins) * 10;
        (self.left + whole / 2).checked_div(whole).unwrap_or(0)
    }
}

/// The run's options.
#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    /// Fights per pairing.
    pub fights: u32,
    pub skill_name: String,
    pub skill: Skill,
    /// How far apart the sides start, in centimetres.
    pub distance: u16,
    pub seed: u64,
    pub threads: usize,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            fights: 20,
            skill_name: "average".to_owned(),
            skill: Skill::AVERAGE,
            distance: 1_200,
            seed: 1,
            threads: 4,
        }
    }
}

/// The whole table: every kit against every kit, and every kit against every enemy group.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Table {
    /// `[row][column]`: the row kit as side A against the column kit.
    pub duels: Vec<Vec<Tally>>,
    /// `[kit][pack]`.
    pub hunts: Vec<Vec<Tally>>,
}

impl Table {
    #[must_use]
    pub fn fights(&self) -> u64 {
        self.duels
            .iter()
            .chain(&self.hunts)
            .flatten()
            .map(|tally| u64::from(tally.fights))
            .sum()
    }
}

/// The seed of fight `index` of a pairing: side A's kit, then the kit or (past the kits) the
/// enemy group it meets.
fn fight_seed(options: &Options, a: usize, b: usize, index: u32) -> u64 {
    mmorpg_core::rng::splitmix64(
        options
            .seed
            .wrapping_mul(1_000_003)
            .wrapping_add(u64::from(index) * 7_919 + a as u64 * 131 + b as u64 * 17),
    )
}

/// `options.fights` fights of each of `count` pairings, added up, on `options.threads` threads:
/// `play` fights fight `index` of a pairing. Fights are independent, so the tallies are the
/// same whatever the thread count.
fn pairings(
    options: &Options,
    count: usize,
    play: impl Fn(usize, u32) -> Outcome + Sync,
) -> Vec<Tally> {
    let next = std::sync::atomic::AtomicUsize::new(0);
    let mut cells: Vec<Option<Tally>> = vec![None; count];
    let slots = std::sync::Mutex::new(&mut cells);
    std::thread::scope(|scope| {
        for _ in 0..options.threads.max(1) {
            scope.spawn(|| {
                loop {
                    let index = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    if index >= count {
                        break;
                    }
                    let mut tally = Tally::default();
                    for fight_index in 0..options.fights {
                        tally.count(&play(index, fight_index));
                    }
                    slots.lock().expect("no worker panicked")[index] = Some(tally);
                }
            });
        }
    });
    cells
        .into_iter()
        .map(|cell| cell.expect("every pairing ran"))
        .collect()
}

/// The mirror matches alone, each fought twice from the same seeds: as the table fights them,
/// and with the two sides' player numbers swapped. What follows the number and not the side of
/// the floor is the zone's doing, not the fighters'. `[kit][swapped]`, counted for the south
/// side.
#[must_use]
pub fn mirrors(options: &Options) -> Vec<[Tally; 2]> {
    let records = Records::new();
    let cells = pairings(options, KITS.len() * 2, |index, fight_index| {
        let kit = index / 2;
        fight(
            &records,
            &Setup {
                kit: KITS[kit],
                skill: options.skill,
                foe: Foe::Fighter(KITS[kit], options.skill),
                distance: options.distance,
                seed: fight_seed(options, kit, kit, fight_index),
                swapped: index % 2 == 1,
            },
        )
    });
    cells.as_chunks::<2>().0.to_vec()
}

/// The mirror check as text: who wins by player number, whichever side of the floor it starts
/// on.
#[must_use]
pub fn mirror_text(options: &Options, mirrors: &[[Tally; 2]]) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "# Mirror check: {} bots\n\n{} fights each way, seed {}: the mirror matches as the table fights them, and again from the same seeds with the two sides' player numbers swapped. What follows the number, not the side of the floor, is the zone's doing.\n\n| | Player 1 south: P1 · P2 wins | Player 1 north: P1 · P2 wins | Player 1 in all | South side in all |\n| --- | ---: | ---: | ---: | ---: |",
        options.skill_name, options.fights, options.seed
    );
    let mut all = [0_u32; 4];
    let mut row = |name: &str, [plain, swapped]: [&Tally; 2]| {
        // Side A is the south side: player 1 as the table fights, player 2 when swapped.
        let first = plain.wins + swapped.losses;
        let second = plain.losses + swapped.wins;
        let south = plain.wins + swapped.wins;
        let north = plain.losses + swapped.losses;
        let _ = writeln!(
            out,
            "| {name} | {} · {} | {} · {} | {} % | {} % |",
            plain.wins,
            plain.losses,
            swapped.losses,
            swapped.wins,
            Tally::percent(first, first + second),
            Tally::percent(south, south + north),
        );
        [first, second, south, north]
    };
    for (kit, [plain, swapped]) in KITS.iter().zip(mirrors) {
        let counts = row(kit.name, [plain, swapped]);
        for (sum, count) in all.iter_mut().zip(counts) {
            *sum += count;
        }
    }
    let _ = writeln!(
        out,
        "\nOf {} decided fights player 1 won {} ({} %) and the south side {} ({} %).",
        all[0] + all[1],
        all[0],
        Tally::percent(all[0], all[0] + all[1]),
        all[2],
        Tally::percent(all[2], all[2] + all[3]),
    );
    out
}

/// Runs the whole table on `options.threads` threads. Fights are independent, so the table is
/// the same whatever the thread count.
#[must_use]
pub fn run(options: &Options) -> Table {
    let records = Records::new();
    let foes: Vec<Foe> = KITS
        .iter()
        .map(|&kit| Foe::Fighter(kit, options.skill))
        .chain(PACKS.iter().map(|&pack| Foe::Pack(pack)))
        .collect();
    let jobs: Vec<(usize, usize)> = (0..KITS.len())
        .flat_map(|a| (0..foes.len()).map(move |b| (a, b)))
        .collect();
    let cells = pairings(options, jobs.len(), |index, fight_index| {
        let (a, b) = jobs[index];
        fight(
            &records,
            &Setup {
                kit: KITS[a],
                skill: options.skill,
                foe: foes[b],
                distance: options.distance,
                seed: fight_seed(options, a, b, fight_index),
                swapped: false,
            },
        )
    });
    let mut table = Table::default();
    let mut cells = cells.into_iter();
    for _ in 0..KITS.len() {
        let row: Vec<Tally> = cells.by_ref().take(foes.len()).collect();
        table.duels.push(row[..KITS.len()].to_vec());
        table.hunts.push(row[KITS.len()..].to_vec());
    }
    table
}

/// A kit's damage sources as shares of what it dealt, largest first: `chain 46 · running 26`.
fn shares(cells: &[Tally]) -> String {
    let mut by: BTreeMap<&str, u64> = BTreeMap::new();
    for cell in cells {
        for (source, amount) in &cell.dealt {
            *by.entry(source).or_default() += amount;
        }
    }
    let all: u64 = by.values().sum();
    if all == 0 {
        return "nothing".to_owned();
    }
    let mut sorted: Vec<(&str, u64)> = by.into_iter().collect();
    sorted.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
    sorted
        .into_iter()
        .take(8)
        .map(|(source, amount)| format!("{source} {}", (amount * 100 + all / 2) / all))
        .collect::<Vec<_>>()
        .join(" · ")
}

/// The table as Markdown.
#[must_use]
pub fn markdown(options: &Options, table: &Table) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "# Fight lab: {} bots\n\n{} fights per pairing, starting {} m apart, seed {}. A fight past 90 s, or one both sides fall in, is a draw. Fighters are level {LEVEL} in standard armour, fight with the items of their kit in hand, and start with full health and a full class bar, as every sandbox fight does.\n",
        options.skill_name,
        options.fights,
        f64::from(options.distance) / 100.0,
        options.seed,
    );
    // What each kit holds: a fighter fights with what it has equipped (#1908).
    let _ = writeln!(
        out,
        "## The kits\n\nEach kit is the items in its fighter's hands, and the class whose slots it fights with. Stats are the items' own.\n\n| | Main hand | Off hand | Slots | Item stats |\n| --- | --- | --- | --- | --- |"
    );
    for kit in KITS.iter() {
        let item = |item: ItemId| mmorpg_core::item_template(item);
        let name = |held: Option<ItemId>| held.and_then(item).map_or("empty", |item| item.name);
        let stats = [Some(kit.main_hand), kit.off_hand]
            .into_iter()
            .flatten()
            .filter_map(item)
            .fold([0_u16; 4], |mut sum, item| {
                let stats = item.stats;
                let each = [
                    stats.stamina,
                    stats.strength,
                    stats.agility,
                    stats.intellect,
                ];
                for (total, value) in sum.iter_mut().zip(each) {
                    *total += u16::from(value);
                }
                sum
            });
        let stats: Vec<String> = stats
            .into_iter()
            .zip(["stamina", "strength", "agility", "intellect"])
            .filter(|&(value, _)| value > 0)
            .map(|(value, name)| format!("+{value} {name}"))
            .collect();
        let _ = writeln!(
            out,
            "| **{}** | {} | {} | {} | {} |",
            kit.name,
            name(Some(kit.main_hand)),
            name(kit.off_hand),
            kit.class.name(),
            if stats.is_empty() {
                "none".to_owned()
            } else {
                stats.join(", ")
            }
        );
    }
    let _ = writeln!(
        out,
        "\n## Every weapon against every weapon\n\nThe row wins against the column, in percent of their fights. `All` leaves the mirror match out; `Seconds` is the mean length of the row's fights.\n"
    );
    let _ = write!(out, "| |");
    for kit in KITS.iter() {
        let _ = write!(out, " {} |", kit.name);
    }
    let _ = writeln!(out, " All | Seconds |");
    let _ = writeln!(out, "| --- |{}", " ---: |".repeat(KITS.len() + 2));
    for (a, row) in table.duels.iter().enumerate() {
        let _ = write!(out, "| **{}** |", KITS[a].name);
        let (mut wins, mut fights, mut ticks, mut all) = (0, 0, 0, 0);
        for (b, cell) in row.iter().enumerate() {
            let _ = write!(out, " {} |", cell.win_percent());
            if a != b {
                wins += cell.wins;
                fights += cell.fights;
            }
            ticks += cell.ticks;
            all += u64::from(cell.fights);
        }
        let seconds = if all == 0 {
            0
        } else {
            (ticks * 10 + all * u64::from(TICK_HZ) / 2) / (all * u64::from(TICK_HZ))
        };
        let _ = writeln!(
            out,
            " **{}** | {}.{} |",
            Tally::percent(wins, fights),
            seconds / 10,
            seconds % 10
        );
    }
    let _ = writeln!(
        out,
        "\n## Mirror matches\n\nThe same weapon and skill on both sides: player 1 starts on the south half of the floor, player 2 on the north. Neither should be favoured.\n\n| | Player 1 wins | Player 2 wins | Draws | Seconds |\n| --- | ---: | ---: | ---: | ---: |"
    );
    let mut mirror = Tally::default();
    for (index, row) in table.duels.iter().enumerate() {
        let cell = &row[index];
        let _ = writeln!(
            out,
            "| {} | {} | {} | {} | {}.{} |",
            KITS[index].name,
            cell.win_percent(),
            Tally::percent(cell.losses, cell.fights),
            Tally::percent(cell.draws, cell.fights),
            cell.deciseconds() / 10,
            cell.deciseconds() % 10
        );
        mirror.fights += cell.fights;
        mirror.wins += cell.wins;
        mirror.losses += cell.losses;
        mirror.draws += cell.draws;
        mirror.ticks += cell.ticks;
    }
    let _ = writeln!(
        out,
        "| **All** | **{}** | **{}** | {} | {}.{} |",
        mirror.win_percent(),
        Tally::percent(mirror.losses, mirror.fights),
        Tally::percent(mirror.draws, mirror.fights),
        mirror.deciseconds() / 10,
        mirror.deciseconds() % 10
    );
    let _ = writeln!(
        out,
        "\n## Every weapon against the enemy groups\n\nWins in percent · seconds a fight lasts · health left after a win in percent. The creatures are level {LEVEL} (or the nearest their template allows) and fight on their skeletons as the demo's enemies do (#1916).\n"
    );
    let _ = write!(out, "| |");
    for pack in PACKS {
        let _ = write!(out, " {} |", pack.name);
    }
    let _ = writeln!(out, "\n| --- |{}", " ---: |".repeat(PACKS.len()));
    for (index, row) in table.hunts.iter().enumerate() {
        let _ = write!(out, "| **{}** |", KITS[index].name);
        for cell in row {
            let _ = write!(
                out,
                " {} % · {} s · {} % |",
                cell.win_percent(),
                (cell.deciseconds() + 5) / 10,
                cell.left_percent()
            );
        }
        let _ = writeln!(out);
    }
    let _ = writeln!(
        out,
        "\n## Where each weapon's damage came from\n\nShares of all the damage the weapon dealt as the row of the tables above, in percent: its chain's first two moves, its finisher, its move while running forward, backing off or in the air, its charged move, and each class ability by name.\n\n| | Against fighters | Against the enemy groups |\n| --- | --- | --- |"
    );
    for (index, kit) in KITS.iter().enumerate() {
        let _ = writeln!(
            out,
            "| **{}** | {} | {} |",
            kit.name,
            shares(&table.duels[index]),
            shares(&table.hunts[index])
        );
    }
    out
}

/// The table as JSON: the options, then one record a pairing.
#[must_use]
pub fn json(options: &Options, table: &Table) -> String {
    let cell = |a: &str, b: &str, tally: &Tally| {
        serde_json::json!({
            "a": a,
            "b": b,
            "fights": tally.fights,
            "wins": tally.wins,
            "losses": tally.losses,
            "draws": tally.draws,
            "winPercent": tally.win_percent(),
            "meanSeconds": tally.deciseconds() as f64 / 10.0,
            "healthLeftPercent": tally.left_percent(),
            "damage": tally.dealt,
        })
    };
    let duels: Vec<_> = table
        .duels
        .iter()
        .enumerate()
        .flat_map(|(a, row)| {
            row.iter()
                .enumerate()
                .map(move |(b, tally)| cell(KITS[a].key, KITS[b].key, tally))
        })
        .collect();
    let hunts: Vec<_> = table
        .hunts
        .iter()
        .enumerate()
        .flat_map(|(a, row)| {
            row.iter()
                .enumerate()
                .map(move |(b, tally)| cell(KITS[a].key, PACKS[b].key, tally))
        })
        .collect();
    let skill = options.skill;
    let mut text = serde_json::to_string_pretty(&serde_json::json!({
        "format": "mmorpg-fight-lab",
        "skill": {
            "name": options.skill_name,
            "react": skill.react,
            "aim": skill.aim,
            "dodge": skill.dodge,
            "think": skill.think,
            "wits": skill.wits,
        },
        "fightsPerPairing": options.fights,
        "distanceMetres": f64::from(options.distance) / 100.0,
        "seed": options.seed,
        "level": LEVEL,
        "kits": KITS.iter().map(|kit| {
            let item = |item: ItemId| mmorpg_core::item_template(item).map(|item| item.name);
            serde_json::json!({
                "name": kit.name, "key": kit.key, "class": kit.class.name(),
                "mainHand": item(kit.main_hand), "offHand": kit.off_hand.and_then(item),
            })
        }).collect::<Vec<_>>(),
        "packs": PACKS.iter().map(|pack| serde_json::json!({
            "key": pack.key, "name": pack.name,
        })).collect::<Vec<_>>(),
        "duels": duels,
        "hunts": hunts,
    }))
    .expect("the table is plain JSON");
    text.push('\n');
    text
}

pub fn main(arguments: &[String]) -> ExitCode {
    let mut options = Options::default();
    let mut out = None;
    let mut traced = None;
    let mut recorded = None;
    let mut mirror = false;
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
            "--fights" => value("--fights").and_then(|text| {
                options.fights = text
                    .parse()
                    .ok()
                    .filter(|fights| *fights > 0)
                    .ok_or_else(|| format!("bad --fights {text}"))?;
                Ok(())
            }),
            "--skill" => value("--skill").and_then(|text| {
                options.skill =
                    Skill::named(&text).ok_or_else(|| format!("unknown --skill {text}"))?;
                options.skill_name = text;
                Ok(())
            }),
            "--distance" => value("--distance").and_then(|text| {
                let metres: f64 = text
                    .parse()
                    .ok()
                    .filter(|metres| (2.0..=28.0).contains(metres))
                    .ok_or_else(|| {
                        format!("--distance lies between 2 and 28 metres, not {text}")
                    })?;
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                {
                    options.distance = (metres * 100.0).round() as u16;
                }
                Ok(())
            }),
            "--seed" => value("--seed").and_then(|text| {
                options.seed = text.parse().map_err(|_| format!("bad --seed {text}"))?;
                Ok(())
            }),
            "--threads" => value("--threads").and_then(|text| {
                options.threads = text
                    .parse::<usize>()
                    .map_err(|_| format!("bad --threads {text}"))?
                    .max(1);
                Ok(())
            }),
            "--out" => value("--out").map(|text| out = Some(std::path::PathBuf::from(text))),
            "--mirror" => {
                mirror = true;
                Ok(())
            }
            flag @ ("--trace" | "--record") => value(flag).and_then(|a| {
                let b = value(flag)?;
                let kit = |name: &str| KITS.iter().copied().find(|kit| kit.key == name);
                let a = kit(&a).ok_or_else(|| format!("{a} names no fight weapon"))?;
                let b = match (kit(&b), PACKS.iter().find(|pack| pack.key == b)) {
                    (Some(kit), _) => Foe::Fighter(kit, Skill::AVERAGE),
                    (None, Some(pack)) => Foe::Pack(*pack),
                    (None, None) => {
                        return Err(format!("{b} names no fight weapon or enemy group"));
                    }
                };
                if flag == "--record" {
                    recorded = Some(std::path::PathBuf::from(value(flag)?));
                }
                traced = Some((a, b));
                Ok(())
            }),
            other => Err(format!("unknown argument {other}")),
        };
        if let Err(error) = parsed {
            eprintln!("{error}\n{USAGE}");
            return ExitCode::from(2);
        }
    }
    if let Some((kit, foe)) = traced {
        // One fight of the pairing, followed: the bots of both sides play at the run's skill.
        let foe = match foe {
            Foe::Fighter(kit, _) => Foe::Fighter(kit, options.skill),
            pack @ Foe::Pack(_) => pack,
        };
        let setup = Setup {
            kit,
            skill: options.skill,
            foe,
            distance: options.distance,
            seed: options.seed,
            swapped: false,
        };
        let Some(path) = recorded else {
            trace(&Records::new(), &setup);
            return ExitCode::SUCCESS;
        };
        // One fight written for the combat sandbox's Load (#1785).
        let (outcome, file) = record(&Records::new(), &setup, &options.skill_name);
        let mut text = serde_json::to_string(&file).expect("the fight is plain JSON");
        text.push('\n');
        if let Err(error) = std::fs::write(&path, text) {
            eprintln!("{}: {error}", path.display());
            return ExitCode::from(2);
        }
        println!("{outcome:?}\nwritten to {}", path.display());
        return ExitCode::SUCCESS;
    }
    if mirror {
        let text = mirror_text(&options, &mirrors(&options));
        return match out {
            Some(dir) => {
                let written = std::fs::create_dir_all(&dir)
                    .and_then(|()| std::fs::write(dir.join("mirror.md"), &text));
                if let Err(error) = written {
                    eprintln!("{}: {error}", dir.display());
                    return ExitCode::from(2);
                }
                println!("written to {}", dir.display());
                ExitCode::SUCCESS
            }
            None => {
                print!("{text}");
                ExitCode::SUCCESS
            }
        };
    }
    // Wall-clock time is reported beside the table only: it never reaches the files.
    let started = std::time::Instant::now();
    let table = run(&options);
    let seconds = started.elapsed().as_secs_f64();
    let text = markdown(&options, &table);
    match out {
        Some(dir) => {
            let written = std::fs::create_dir_all(&dir)
                .and_then(|()| std::fs::write(dir.join("table.md"), &text))
                .and_then(|()| std::fs::write(dir.join("table.json"), json(&options, &table)));
            if let Err(error) = written {
                eprintln!("{}: {error}", dir.display());
                return ExitCode::from(2);
            }
            println!("written to {}", dir.display());
        }
        None => print!("{text}"),
    }
    #[allow(clippy::cast_precision_loss)]
    let fights = table.fights() as f64;
    eprintln!(
        "{fights} fights in {seconds:.1} s on {} threads: {:.1} fights a second",
        options.threads,
        fights / seconds.max(1e-9)
    );
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    fn duel(a: Kit, a_skill: Skill, b: Kit, b_skill: Skill, seed: u64) -> Setup {
        Setup {
            kit: a,
            skill: a_skill,
            foe: Foe::Fighter(b, b_skill),
            distance: 1_200,
            seed,
            swapped: false,
        }
    }

    fn kit(key: &str) -> Kit {
        KITS.iter()
            .copied()
            .find(|kit| kit.key == key)
            .expect("one of the lab's kits")
    }

    fn the_sword() -> Kit {
        kit("sword+shield")
    }

    fn the_bow() -> Kit {
        kit("bow")
    }

    /// The lab's kits are the sandbox's ten, each armed with items alone (#1908): its fighter
    /// holds the fight weapon its items name, with a shield only where the kit carries one.
    #[test]
    fn every_kit_arms_its_fighter_with_items() {
        let records = Records::new();
        let keys: Vec<_> = KITS.iter().map(|kit| kit.key).collect();
        assert_eq!(
            keys,
            [
                "sword+shield",
                "bow",
                "staff",
                "wand",
                "daggers",
                "greatsword",
                "axes",
                "sword",
                "dagger",
                "mace"
            ]
        );
        for &kit in KITS.iter() {
            let content = sandbox::content_with(&[], true).unwrap();
            let mut zone = ZoneSimulation::with_world_seed(sandbox::ZONE_ID, content, 1).unwrap();
            let record = records.at(kit, sandbox::START, sandbox::START_FACING);
            Side::enter(&mut zone, A, &record, Bot::new(Skill::AVERAGE, 1));
            let played = fight_kit(&zone, A);
            let weapon = played.arms.weapon.expect("a fight weapon").name();
            let key = format!(
                "{weapon}{}",
                if played.arms.shield { "+shield" } else { "" }
            );
            assert_eq!(key, kit.key);
            assert_eq!(played.class, Some(kit.class), "{}", kit.key);
            assert_eq!(played.kit.slots.len(), mmorpg_core::FIGHT_SLOTS);
        }
    }

    /// The same fight and seed play the same commands to the same end, and another seed does
    /// not.
    #[test]
    fn a_fight_replays_from_its_seed() {
        let records = Records::new();
        let play = |seed| {
            let mut sent = Vec::new();
            let outcome = fight_watched(
                &records,
                &duel(the_sword(), Skill::AVERAGE, the_bow(), Skill::AVERAGE, seed),
                |watch| {
                    if let Watch::Command(player, command) = watch {
                        sent.push((player, *command));
                    }
                },
            );
            (outcome, sent)
        };
        let first = play(11);
        assert_eq!(first, play(11));
        assert_ne!(first.1, play(12).1);
        assert!(first.0.ticks > 60, "the fight was fought: {:?}", first.0);
    }

    /// A bot sends a player's fresh-rules commands only: where it walks and looks, fight
    /// inputs, a roll or a jump. Never a command of the earlier combat, which the zone would
    /// refuse.
    #[test]
    fn a_bot_sends_only_movement_fight_inputs_and_rolls() {
        let records = Records::new();
        let mut kinds = [0_u32; 3];
        for (a, b) in [(the_sword(), the_bow()), (kit("wand"), kit("greatsword"))] {
            let outcome = fight_watched(
                &records,
                &duel(a, Skill::EXPERT, b, Skill::NOVICE, 5),
                |watch| match watch {
                    Watch::Command(_, ZoneCommand::Move { .. }) => kinds[0] += 1,
                    Watch::Command(_, ZoneCommand::Fight { .. }) => kinds[1] += 1,
                    Watch::Command(_, ZoneCommand::Roll | ZoneCommand::Jump) => kinds[2] += 1,
                    Watch::Command(_, other) => panic!("a bot sent {other:?}"),
                    Watch::Start(_) | Watch::Tick(_) => {}
                },
            );
            assert!(outcome.ticks > 0);
        }
        assert!(kinds[0] > 0 && kinds[1] > 0, "{kinds:?}");
    }

    /// With the same weapon an expert beats a novice clearly more often than not.
    #[test]
    fn an_expert_beats_a_novice_with_the_same_weapon() {
        let records = Records::new();
        let mut wins = 0;
        let seeds = 10;
        for seed in 0..seeds {
            // The expert takes each side in turn.
            let expert_first = seed % 2 == 0;
            let (a, b) = if expert_first {
                (Skill::EXPERT, Skill::NOVICE)
            } else {
                (Skill::NOVICE, Skill::EXPERT)
            };
            let outcome = fight(&records, &duel(the_sword(), a, the_sword(), b, 100 + seed));
            if outcome.winner == Some(u8::from(!expert_first)) {
                wins += 1;
            }
        }
        assert!(wins >= 7, "the expert won {wins} of {seeds}");
    }

    /// A mirror match is not one-sided: over a fixed set of seeds each player number wins some,
    /// and both deal damage.
    #[test]
    fn a_mirror_match_favours_neither_player() {
        let records = Records::new();
        let mut wins = [0_u32; 2];
        let seeds = 12;
        for seed in 0..seeds {
            let outcome = fight(
                &records,
                &duel(
                    the_sword(),
                    Skill::AVERAGE,
                    the_sword(),
                    Skill::AVERAGE,
                    300 + seed,
                ),
            );
            assert!(
                outcome.dealt.values().sum::<u64>() > 0 && outcome.taken > 0,
                "both fighters land blows: {outcome:?}"
            );
            if let Some(winner) = outcome.winner {
                wins[usize::from(winner)] += 1;
            }
        }
        assert!(
            wins[0] >= 3 && wins[1] >= 3,
            "player 1 won {} and player 2 {} of {seeds}",
            wins[0],
            wins[1]
        );
    }

    /// A fighter beats the sandbox's wolves, and its damage is named by where it came from.
    #[test]
    fn a_hunt_ends_and_names_its_damage() {
        let records = Records::new();
        let outcome = fight(
            &records,
            &Setup {
                kit: the_sword(),
                skill: Skill::EXPERT,
                foe: Foe::Pack(PACKS[0]),
                distance: 1_200,
                seed: 9,
                swapped: false,
            },
        );
        assert!(outcome.winner.is_some(), "{outcome:?}");
        assert!(outcome.dealt.contains_key("chain"), "{outcome:?}");
        assert!(!outcome.dealt.contains_key("other"), "{outcome:?}");
    }

    /// Why player 1 wins more greatsword mirrors (the lab's first table, #1906): the zone ticks
    /// its fighters in player order, and a blow that staggers ends what its target was doing
    /// at once. Two greatswords swung in the same tick from the same distance would cut each
    /// other in the same tick; the lower player number's lands, and the other's never does.
    /// This holds the lab's explanation to the zone, and should be turned round when a tick's
    /// cuts are resolved together.
    #[test]
    fn a_same_tick_trade_goes_to_the_lower_player_number() {
        use mmorpg_core::{FightAim, FightInput};
        let records = Records::new();
        let greatsword = kit("greatsword");
        let content = sandbox::content_with(&[], true).unwrap();
        let mut zone = ZoneSimulation::with_world_seed(sandbox::ZONE_ID, content, 1).unwrap();
        // Two metres apart, facing each other: inside both sweeps' reach.
        for (player, z, facing) in [
            (A, FLOOR_MIDDLE + 100, sandbox::START_FACING),
            (B, FLOOR_MIDDLE - 100, 0),
        ] {
            let record = records.at(greatsword, [0, z], facing);
            Side::enter(&mut zone, player, &record, Bot::new(Skill::AVERAGE, 1));
            let aim = FightAim {
                yaw: facing,
                pitch: 0,
            };
            zone.apply_command(
                player,
                1,
                ZoneCommand::Fight {
                    input: FightInput::Basic,
                    aim,
                },
            )
            .unwrap();
            zone.apply_command(
                player,
                2,
                ZoneCommand::Fight {
                    input: FightInput::BasicUp,
                    aim,
                },
            )
            .unwrap();
        }
        let mut dealt = [0_u32; 2];
        for _ in 0..90 {
            zone.advance_tick().unwrap();
            for (index, player) in [A, B].into_iter().enumerate() {
                dealt[index] += zone
                    .fight_hits(player)
                    .iter()
                    .map(|hit| hit.amount)
                    .sum::<u32>();
            }
        }
        assert!(dealt[0] > 0, "player 1's sweep lands: {dealt:?}");
        assert_eq!(
            dealt[1], 0,
            "player 2's equal sweep is staggered away: {dealt:?}"
        );
    }

    /// A pairing's fights add up to its wins, losses and draws.
    #[test]
    fn a_tally_adds_its_fights_up() {
        let records = Records::new();
        let setup = duel(the_sword(), Skill::AVERAGE, the_bow(), Skill::AVERAGE, 21);
        let mut tally = Tally::default();
        tally.count(&fight(&records, &setup));
        tally.count(&fight(&records, &setup));
        assert_eq!(tally.fights, 2);
        assert_eq!(tally.wins + tally.losses + tally.draws, 2);
        assert!(tally.deciseconds() > 0);
    }
}
