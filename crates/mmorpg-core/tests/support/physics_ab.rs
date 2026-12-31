//! The deterministic drivers the physics backend A/B test and timing example run
//! (physics-engine #330): existing headless bot scenarios replayed command by command
//! against the real zone simulation, and the Greyhaven combat workload script. A driver
//! builds its zone on whichever backend `physics::using_backend` selects on this thread, so
//! both backends see the same initial state, inputs and tick count.
//!
//! Bot scenarios are the `mmorpg-scenarios` TOML files. The bot runner admits each bot
//! through `game-server`, whose sessions number players from 1 in admission order, and
//! submits each command with the bot's next sequence; this replay applies the same commands
//! directly to the zone. Only the actions the replayed scenarios use are supported.

use std::error::Error;

use mmorpg_core::{CreatureId, EntityRef, PlayerId, ZoneCommand, ZoneId, ZoneSimulation};

use super::greyhaven_workload::{self, Fixture};

/// Greyhaven by the earlier combat (#1943): the scripted runs below drive its charges, bolts and
/// swings through both physics backends, as Battle Royale still does. The bot scenarios and the
/// combat workload play the hosted content itself.
fn earlier_greyhaven() -> std::sync::Arc<mmorpg_core::ZoneContent> {
    earlier(&mmorpg_greyhaven::greyhaven_vale::content())
}

/// `content` by the earlier combat.
fn earlier(content: &mmorpg_core::ZoneContent) -> std::sync::Arc<mmorpg_core::ZoneContent> {
    std::sync::Arc::new(
        content
            .clone()
            .without_fight_rules()
            .with_timed_combat(mmorpg_core::TimedCombat::ARENA)
            .expect("the arena timing is valid"),
    )
}

#[derive(Clone, Debug)]
enum Action {
    Join,
    /// A move toward a fixed facing, or aimed at a unit as the bot runner aims it.
    Move {
        forward: i8,
        strafe: i8,
        facing: Option<u16>,
        at: Option<EntityRef>,
    },
    SelectTarget(EntityRef),
    /// A swing (#517) toward a fixed facing, or aimed at a unit as the bot runner aims it.
    Swing {
        facing: Option<u16>,
        at: Option<EntityRef>,
    },
    ReleaseSpirit,
}

#[derive(Clone, Debug)]
struct Step {
    tick: u64,
    bot: usize,
    action: Action,
}

/// A scenario `position` expectation: the named player's rounded position at `tick`.
#[derive(Clone, Debug)]
pub struct PositionExpectation {
    pub tick: u64,
    pub bot: usize,
    pub position: [i32; 3],
}

/// A parsed bot scenario.
#[derive(Clone, Debug)]
pub struct BotScenario {
    pub name: String,
    pub zone: u32,
    pub ticks: u64,
    pub bots: Vec<String>,
    steps: Vec<Step>,
    pub positions: Vec<PositionExpectation>,
}

fn field<'a>(table: &'a toml::Table, key: &str) -> Result<&'a toml::Value, String> {
    table.get(key).ok_or_else(|| format!("missing {key}"))
}

fn integer<T: TryFrom<i64>>(table: &toml::Table, key: &str) -> Result<T, String> {
    let value = field(table, key)?
        .as_integer()
        .ok_or_else(|| format!("{key} is not an integer"))?;
    T::try_from(value).map_err(|_| format!("{key} is out of range"))
}

fn text<'a>(table: &'a toml::Table, key: &str) -> Result<&'a str, String> {
    field(table, key)?
        .as_str()
        .ok_or_else(|| format!("{key} is not a string"))
}

fn tables<'a>(table: &'a toml::Table, key: &str) -> Vec<&'a toml::Table> {
    table
        .get(key)
        .and_then(toml::Value::as_array)
        .map(|items| items.iter().filter_map(toml::Value::as_table).collect())
        .unwrap_or_default()
}

/// The facing `player` steps along toward the living `target` while it stands beyond the
/// player's standing strike reach with its weapon in the player's projection, as the bot runner
/// steps in before a swing (#1249), its last step turned aside so it ends within reach
/// (#1391); `None` once within it.
fn step_in(zone: &ZoneSimulation, player: PlayerId, target: Option<EntityRef>) -> Option<u16> {
    let view = zone.snapshot_for_player(player).ok()?;
    let at = |entity: EntityRef| view.entities.iter().find(|unit| unit.entity() == entity);
    let (me, unit) = (at(EntityRef::Player(player))?, at(target?)?);
    if unit.flags.dead {
        return None;
    }
    let stand_off = if let Some(bar) = view.viewer.fight {
        let class = view.viewer.class.map(|choice| choice.class);
        let weapon = &mmorpg_core::fight_rules()
            .kit(bar.arms()?, class)
            .kit
            .weapon;
        let reach = if weapon.ranged {
            weapon.range
        } else {
            weapon.chain.iter().map(|one| one.reach).reduce(f32::min)?
        };
        ((reach * 100.0) as i32 - 10).max(1)
    } else {
        let family = me
            .flags
            .weapon
            .unwrap_or(mmorpg_core::WeaponFamily::Unarmed);
        mmorpg_core::FamilyMelee::of(family).step_in_units()
    };
    mmorpg_core::approach::step_in_facing(
        [me.position[0], me.position[2]],
        [unit.position[0], unit.position[2]],
        stand_off,
    )
}

/// How far (yaw units) a held step in's aim may drift before the bot re-aims it, as the bot
/// runner's `STEP_IN_REAIM_YAW`.
const STEP_IN_REAIM_YAW: u16 = 512;

/// The yaw from `player` toward `target` in the player's projection, as the bot runner aims a
/// swing (#517); the player's own facing while either is out of view.
fn aim(zone: &ZoneSimulation, player: PlayerId, target: Option<EntityRef>) -> u16 {
    let Ok(view) = zone.snapshot_for_player(player) else {
        return 0;
    };
    let at = |entity: EntityRef| view.entities.iter().find(|unit| unit.entity() == entity);
    let Some(me) = at(EntityRef::Player(player)) else {
        return 0;
    };
    target
        .and_then(at)
        .and_then(|unit| {
            mmorpg_core::trig::yaw_from_vector(
                unit.position[0] - me.position[0],
                unit.position[2] - me.position[2],
            )
        })
        .unwrap_or(me.facing)
}

impl BotScenario {
    /// Parses a bot scenario file; fails on any action this replay does not support.
    pub fn parse(source: &str) -> Result<Self, String> {
        let table: toml::Table = source.parse().map_err(|error| format!("{error}"))?;
        let bots: Vec<String> = tables(&table, "bots")
            .iter()
            .map(|bot| text(bot, "name").map(str::to_owned))
            .collect::<Result<_, _>>()?;
        let bot = |name: &str| {
            bots.iter()
                .position(|bot| bot == name)
                .ok_or_else(|| format!("unknown bot {name}"))
        };
        // The replayed scenarios name creatures alone.
        let unit = |spec: &str| -> Result<EntityRef, String> {
            let id = spec
                .strip_prefix("creature:")
                .and_then(|id| id.parse().ok());
            let id = id.ok_or_else(|| format!("unit {spec} is not replayed"))?;
            Ok(EntityRef::Creature(CreatureId::new(id)))
        };
        let facing = |step: &toml::Table| -> Result<Option<u16>, String> {
            step.contains_key("facing")
                .then(|| integer(step, "facing"))
                .transpose()
        };
        let at = |step: &toml::Table| -> Result<Option<EntityRef>, String> {
            step.contains_key("entity")
                .then(|| unit(text(step, "entity")?))
                .transpose()
        };
        let mut steps = Vec::new();
        for step in tables(&table, "steps") {
            if step.contains_key("seq") || step.contains_key("connection_epoch") {
                return Err("explicit sequences are not replayed".into());
            }
            let action = match text(step, "action")? {
                "join" => Action::Join,
                "move" => Action::Move {
                    forward: integer(step, "forward")?,
                    strafe: integer(step, "strafe")?,
                    facing: facing(step)?,
                    at: at(step)?,
                },
                "select_target" => Action::SelectTarget(unit(text(step, "entity")?)?),
                "swing" => Action::Swing {
                    facing: facing(step)?,
                    at: at(step)?,
                },
                "release_spirit" => Action::ReleaseSpirit,
                other => return Err(format!("action {other} is not replayed")),
            };
            let (tick, bot) = (integer(step, "tick")?, bot(text(step, "bot")?)?);
            // A repeating swing unrolls as the bot runner unrolls it (#517).
            if step.contains_key("until") {
                let (until, every): (u64, usize) =
                    (integer(step, "until")?, integer(step, "every")?);
                for tick in (tick..until).step_by(every) {
                    steps.push(Step {
                        tick,
                        bot,
                        action: action.clone(),
                    });
                }
            } else {
                steps.push(Step { tick, bot, action });
            }
        }
        steps.sort_by_key(|step| step.tick);
        let mut positions = Vec::new();
        for expectation in tables(&table, "expect") {
            if text(expectation, "kind")? != "position" {
                continue;
            }
            let player = expectation
                .get("target")
                .and_then(toml::Value::as_str)
                .map_or_else(|| text(expectation, "bot"), Ok)?;
            let position = field(expectation, "position")?
                .as_array()
                .and_then(|axes| {
                    let axes: Vec<_> = axes
                        .iter()
                        .filter_map(|axis| i32::try_from(axis.as_integer()?).ok())
                        .collect();
                    <[i32; 3]>::try_from(axes).ok()
                })
                .ok_or("bad expected position")?;
            positions.push(PositionExpectation {
                tick: integer(expectation, "tick")?,
                bot: bot(player)?,
                position,
            });
        }
        Ok(Self {
            name: text(&table, "name")?.to_owned(),
            zone: integer(&table, "zone")?,
            ticks: integer(&table, "ticks")?,
            bots,
            steps,
            positions,
        })
    }
}

/// One deterministic driver.
#[derive(Clone, Debug)]
pub enum Workload {
    Bots(BotScenario),
    Greyhaven(Fixture),
    /// The hill ogre (#297): body-blocking, shoving and stomping in Southmeadow Downs.
    OgreBrawl,
    /// The mill hoist (#56): a player rides the moving platform up and walks off at the top.
    MillHoist,
    /// Charges through Wolfrun Woods (#57): four level-6 Wardens charge at wolves among the
    /// trunks; a charge needs a path as wide as the body (`World::cast_shape`).
    ChargePath,
    /// The Redbrand watch post (#305): an arcanist draws the camp's bandits past the post and
    /// blasts them there, breaking pieces whose colliders leave both physical worlds.
    WatchPost,
    /// The mill dock's ramps (#59): one player walks up the cart ramp onto the dock and back
    /// down and across it, another walks into the steep chute.
    MillRamps,
    /// Millbrook's heavy crates (#58): two Wardens Shield Bash them across the yard, then one
    /// walks into a crate where it rests.
    CrateShove,
    /// Greyhaven Outpost's crates (#288): two players smash crates 900 and 901, whose pieces
    /// fly, settle and despawn as debris on each backend.
    CrateSmash,
    /// A chain of sixteen powder barrels (#666): an Arcanist Firebolts one from beyond the
    /// blast, the explosions chain through the rest in one tick, and the per-tick cap throws
    /// the first 64 pieces, which fly, settle and despawn.
    BarrelChain,
    /// Magic missiles in Wolfrun Woods (#289): four level-6 Arcanists Firebolt wolves among the
    /// trunks (homing missiles), then cast free Firebolts along their facing into the woods.
    Missiles,
    /// Running jumps with authored momentum (#413): a Warden and a Ranger in Greyhaven
    /// Outpost run, jump, let go or turn mid-air, and land, under [`TRAVERSAL_GRAPH`], whose
    /// airborne phase keeps the velocity contact realized and steers at most 6 m/s².
    Traversal,
    /// Climbing and mantling (#490): one player jumps at a highland crag's ledged buttress
    /// (#1195), climbs, lets go, grabs it again and climbs over its crown; another mantles the
    /// mill's loading dock.
    Climb,
    /// Dodge rolls (#516): one player rolls back, forward and diagonally in Greyhaven Outpost,
    /// another into a highland crag and back out, a third back off the mill's loading dock.
    Roll,
    /// Swimming in Stillwater Lake (#274, #537): one player runs and jumps off the west shore's
    /// bank into the lake, swims out, dives to the basin's floor and rises again; another starts
    /// on the floor in the deep water, presses down onto it and rises to the surface.
    Swim,
    /// Floating and drifting (#667): a Warden breaks a barrel standing in Greyhaven Brook, whose
    /// pieces float and drift downstream; a heavy crate dropped into Stillwater settles afloat
    /// and a boulder sinks.
    BrookFloat,
}

/// The swim workload's length.
pub const SWIM_TICKS: usize = mmorpg_core::golden::t30(360) as usize;

/// The wader on the lake's level west shore, 4 m from its bank, and the diver on the basin's
/// floor near its centre, by ID and feet XZ.
const SWIM_PLAYERS: [(u32, [f32; 2]); 2] = [(1, [3_600.0, -5_500.0]), (2, [5_300.0, -5_400.0])];

/// The swim's commands at `tick` (30 Hz).
fn swim_commands(tick: usize) -> Vec<(u32, ZoneCommand)> {
    // East, along the lake's long axis.
    let east = |forward| ZoneCommand::Move {
        forward,
        strafe: 0,
        facing: 16_384,
    };
    // The wader leaves the bank in a jump, so neither controller's ground snap meets the
    // too-steep bank (Rapier's snaps onto it). Nobody walks along the heightfield floor, where
    // Rapier's controller catches on cell seams.
    match tick {
        0 => vec![(1, east(1)), (2, ZoneCommand::Rise(-1))],
        16 => vec![(1, ZoneCommand::Jump)],
        90 => vec![(1, ZoneCommand::Rise(-1))],
        180 => vec![(1, east(0))],
        240 => vec![(1, ZoneCommand::Rise(0)), (2, ZoneCommand::Rise(1))],
        300 => vec![(1, ZoneCommand::Rise(1))],
        _ => Vec::new(),
    }
}

/// The roll workload's length.
pub const ROLL_TICKS: usize = mmorpg_core::golden::t30(200) as usize;

/// The plaza roller, the crag roller and the dock roller, by ID, feet XZ and whether it stands
/// on the dock's deck ([`dock_deck`]) rather than the terrain.
pub const ROLL_PLAYERS: [(u32, [f32; 2], bool); 3] = [
    (1, [2_200.0, 850.0], false),
    (2, [1_500.0, -28_900.0], false),
    (3, [8_250.0, 1_950.0], true),
];

/// The height of the mill's loading-dock deck over the terrace it stands on: the top of the
/// collision its art generates (#683), a few centimetres under its ramps.
#[must_use]
pub fn dock_deck() -> f32 {
    use mmorpg_greyhaven::greyhaven_vale::{basin, ids};
    let content = earlier_greyhaven();
    let dock = content
        .definition()
        .static_meshes()
        .iter()
        .find(|mesh| mesh.id == ids::MILL_DOCK)
        .expect("the dock collides as its art");
    let top = dock
        .vertices
        .iter()
        .map(|vertex| vertex[1])
        .max()
        .unwrap_or_default();
    #[allow(clippy::cast_precision_loss)]
    let deck = (dock.position[1] + top - basin::TERRACE_Y) as f32;
    deck
}

/// The roll commands at `tick` (30 Hz). A roll lasts 18 of these ticks and its cooldown 30.
fn roll_commands(tick: usize) -> Vec<(u32, ZoneCommand)> {
    let held = |forward, strafe| ZoneCommand::Move {
        forward,
        strafe,
        facing: 32_768,
    };
    match tick {
        0 => vec![(1, held(0, 0)), (2, held(1, 0)), (3, held(0, 0))],
        // Into the crag at full tilt; standing still, back off the dock.
        3 => vec![(2, ZoneCommand::Roll)],
        5 => vec![(1, ZoneCommand::Roll)],
        10 => vec![(3, ZoneCommand::Roll)],
        30 => vec![(2, held(0, 0))],
        60 => vec![(1, held(1, 0))],
        62 => vec![(1, ZoneCommand::Roll)],
        // Keys released mid-roll: the roll carries on.
        64 => vec![(1, held(0, 0))],
        // Standing still, back out from the crag.
        80 => vec![(2, ZoneCommand::Roll)],
        120 => vec![(1, held(1, 1))],
        122 => vec![(1, ZoneCommand::Roll)],
        140 => vec![(1, held(0, 0))],
        _ => Vec::new(),
    }
}

/// The roll workload's zone: [`ROLL_PLAYERS`] placed with their feet on the terrain or the dock.
fn roll_zone() -> Result<ZoneSimulation, Box<dyn Error>> {
    let zone = placed_zone(&ROLL_PLAYERS.map(|(player, at, _)| (player, at)))?;
    let mut state = zone.snapshot()?;
    for (snapshot, (.., on_dock)) in state.players.iter_mut().zip(ROLL_PLAYERS) {
        if on_dock {
            snapshot.position[1] += dock_deck();
        }
    }
    let content = std::sync::Arc::clone(zone.content());
    Ok(ZoneSimulation::from_snapshot(state, content)?)
}

/// The climb's length.
pub const CLIMB_TICKS: usize = mmorpg_core::golden::t30(520) as usize;

/// The climber below the crag flanking the gorge's top and the mantler in the mill's yard, by
/// ID and feet XZ. The crag is a sculpted buttress since #1195: on its faceted rock the two
/// backends can start the mantle a tick apart (5 units, beyond the scripted bound) where a
/// probe meets the crown's edge within their sub-unit contact detail; from this start they
/// agree on every tick.
const CLIMB_PLAYERS: [(u32, [f32; 2]); 2] = [(1, [1_420.0, -28_900.0]), (2, [8_250.0, 2_300.0])];

/// The climb's commands at `tick` (30 Hz): both walk north into their walls and jump; the
/// climber climbs, lets go (a jump, releasing the keys so it drops to the ground), grabs again
/// (another jump) and climbs on over the buttress's crown (#1195); the mantler stands on the
/// dock.
fn climb_commands(tick: usize) -> Vec<(u32, ZoneCommand)> {
    let hold = |forward| ZoneCommand::Move {
        forward,
        strafe: 0,
        facing: 32_768,
    };
    match tick {
        0 => vec![(1, hold(1)), (2, hold(1))],
        20 => vec![(1, ZoneCommand::Jump), (2, ZoneCommand::Jump)],
        50 => vec![(2, hold(0))],
        80 => vec![(1, ZoneCommand::Jump), (1, hold(0))],
        110 => vec![(1, hold(1))],
        112 => vec![(1, ZoneCommand::Jump)],
        // Mid-mantle over the crown: the mantle carries on and the climber stands on the crag.
        440 => vec![(1, hold(0))],
        _ => Vec::new(),
    }
}

/// The traversal workload's graph: momentum through the air, slowed landings.
pub static TRAVERSAL_GRAPH: mmorpg_core::action::ActionGraph = mmorpg_core::action::ActionGraph {
    movement: &[
        mmorpg_core::action::MovementRule {
            action: mmorpg_core::action::ActionId::Airborne,
            phase: mmorpg_core::action::Phase::Active,
            conditions: &[],
            movement: mmorpg_core::action::Movement {
                steering_percent: 100,
                momentum_percent: 100,
                max_acceleration_cms2: Some(600),
            },
        },
        mmorpg_core::action::MovementRule {
            action: mmorpg_core::action::ActionId::Landing,
            phase: mmorpg_core::action::Phase::Recovery,
            conditions: &[],
            movement: mmorpg_core::action::Movement {
                steering_percent: 50,
                momentum_percent: 0,
                max_acceleration_cms2: None,
            },
        },
    ],
    ..mmorpg_core::action::BASELINE
};

/// The traversal workload's length.
pub const TRAVERSAL_TICKS: usize = mmorpg_core::golden::t30(240) as usize;

/// A Warden and a Ranger in the outpost, by ID and feet XZ.
// On the level spawn plaza, for momentum and air control: authored contacts have their own tests.
const TRAVERSAL_PLAYERS: [(u32, [f32; 2]); 2] = [(1, [-1_000.0, 2_200.0]), (2, [-890.0, 2_200.0])];

/// The traversal commands at `tick` (30 Hz): run, jump, let go (player 1) or turn back
/// (player 2) in the air, land, and again.
fn traversal_commands(tick: usize) -> Vec<(u32, ZoneCommand)> {
    let run = |forward, facing| ZoneCommand::Move {
        forward,
        strafe: 0,
        facing,
    };
    let (south, east, north) = (32_768, 16_384, 0);
    match tick {
        0 => vec![
            (1, ZoneCommand::ChooseClass { class: 0, sex: 0 }),
            (2, ZoneCommand::ChooseClass { class: 1, sex: 1 }),
        ],
        1 => vec![(1, run(1, south)), (2, run(1, south))],
        20 | 100 => vec![(1, ZoneCommand::Jump), (2, ZoneCommand::Jump)],
        22 | 102 => vec![(1, run(0, south)), (2, run(1, north))],
        60 => vec![(1, run(1, east)), (2, run(1, east))],
        150 => vec![(1, run(0, east)), (2, run(0, east))],
        _ => Vec::new(),
    }
}

/// The crate-smash workload's length: the crates break, and their debris settles and
/// despawns (5 s).
pub const CRATE_SMASH_TICKS: usize = mmorpg_core::golden::t30(360) as usize;

/// Two players 0.8 m south of crates 900 and 901: inside an unarmed strike's reach (#1249).
const CRATE_SMASH_PLAYERS: [(u32, [f32; 2]); 2] = [(1, [2_200.0, 920.0]), (2, [2_310.0, 920.0])];

/// The crate-smash commands: face north, target the crate, swing north at it (#517) until it
/// breaks.
fn crate_smash_commands(tick: usize) -> Vec<(u32, ZoneCommand)> {
    [(1, 900), (2, 901)]
        .into_iter()
        .filter_map(|(player, prop)| match tick {
            0 => Some((
                player,
                ZoneCommand::Move {
                    forward: 0,
                    strafe: 0,
                    facing: 0,
                },
            )),
            1 => Some((
                player,
                ZoneCommand::SelectTarget(Some(EntityRef::Creature(CreatureId::new(prop)))),
            )),
            2..CRATE_SMASH_TICKS => Some((
                player,
                ZoneCommand::Swing {
                    facing: 0,
                    aim: None,
                },
            )),
            _ => None,
        })
        .collect()
}

/// The barrel chain's length: the Firebolt's cast and flight, then the debris flies, settles
/// and despawns (5 s).
pub const BARREL_CHAIN_TICKS: usize = mmorpg_core::golden::t30(300) as usize;

/// The Arcanist, 9 m south of the barrels: beyond every blast, within Firebolt's reach.
const BARREL_CHAIN_PLAYERS: [(u32, [f32; 2]); 1] = [(1, [340.0, 2_060.0])];

/// The first chain barrel's spawn ID: above every Greyhaven creature.
pub const BARREL_CHAIN_FIRST: u32 = 9_000;

/// Greyhaven with sixteen powder barrels in a 4×4 grid, 1.2 m apart, north of the spawn plaza
/// and east of the lower market. The Arcanist stands due south of the nearest barrel.
fn barrel_chain_zone() -> Result<ZoneSimulation, Box<dyn Error>> {
    let zone = placed_zone_in(barrel_chain_content()?, &BARREL_CHAIN_PLAYERS)?;
    let mut state = zone.snapshot()?;
    for player in &mut state.players {
        player.combat.level = 6;
        player.combat.health = mmorpg_core::unit::player_max_health(6);
        player.combat.abilities.class = Some(mmorpg_core::ClassChoice {
            class: mmorpg_core::PlayerClass::Arcanist,
            sex: mmorpg_core::Sex::Female,
        });
        player.combat.abilities.resource = 100;
    }
    Ok(ZoneSimulation::from_snapshot(
        state,
        std::sync::Arc::clone(zone.content()),
    )?)
}

/// Greyhaven with the barrel chain's sixteen powder barrels.
fn barrel_chain_content() -> Result<std::sync::Arc<mmorpg_core::ZoneContent>, Box<dyn Error>> {
    let hosted = earlier_greyhaven();
    let barrel = hosted
        .creature_templates()
        .iter()
        .find(|template| template.prop() == Some(mmorpg_core::PropKind::ExplosiveBarrel))
        .ok_or("Greyhaven has no powder barrel")?
        .id;
    let spawns = (0..16).map(|index: u32| mmorpg_core::CreatureSpawn {
        id: CreatureId::new(BARREL_CHAIN_FIRST + index),
        template: barrel,
        position: [
            220 + 120 * i32::try_from(index % 4).expect("column"),
            800 + 120 * i32::try_from(index / 4).expect("row"),
        ],
        facing: 0,
        wander_radius: 0,
        levels: None,
    });
    Ok(earlier(
        &*mmorpg_greyhaven::greyhaven_vale::content_with_extra_spawns(spawns)?,
    ))
}

/// The barrel chain's commands: face the barrels (north), target the nearest and Firebolt it.
fn barrel_chain_commands(tick: usize) -> Vec<(u32, ZoneCommand)> {
    match tick {
        0 => vec![(
            1,
            ZoneCommand::Move {
                forward: 0,
                strafe: 0,
                facing: 32_768,
            },
        )],
        1 => vec![(
            1,
            ZoneCommand::SelectTarget(Some(EntityRef::Creature(CreatureId::new(
                BARREL_CHAIN_FIRST + 13,
            )))),
        )],
        2 => vec![(
            1,
            ZoneCommand::UseAbility {
                ability: mmorpg_core::ability::ids::FIREBOLT.get(),
                target: None,
                facing: None,
            },
        )],
        _ => Vec::new(),
    }
}

/// The brook-float workload's length (#667): the barrel breaks, its pieces float and drift
/// until they despawn; the crate settles afloat and the boulder sinks in Stillwater (8 s).
pub const BROOK_FLOAT_TICKS: usize = mmorpg_core::golden::t30(240) as usize;

/// Where the barrel stands in Greyhaven Brook, where the Warden wades and which way it faces
/// (#667): the middle of the brook's longest straight reach on its course as the content gives
/// it (Greyhaven ground 4's, #1598), the Warden 0.8 m upstream inside an unarmed strike's reach
/// (#1249), facing downstream.
pub fn brook_float_site() -> ([i32; 2], [f32; 2], u16) {
    let points = mmorpg_greyhaven::greyhaven_vale::brook::village();
    let length = |pair: &[[i32; 2]]| {
        f64::from(pair[1][0] - pair[0][0]).hypot(f64::from(pair[1][1] - pair[0][1]))
    };
    let reach = points
        .windows(2)
        .fold(None::<&[[i32; 2]]>, |best, pair| match best {
            Some(best) if length(best) >= length(pair) => Some(best),
            _ => Some(pair),
        })
        .expect("the brook has a reach");
    let [a, b] = [reach[0], reach[1]].map(|p| p.map(f64::from));
    let along = [b[0] - a[0], b[1] - a[1]].map(|axis| axis / length(reach));
    let middle = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
    #[allow(clippy::cast_possible_truncation)]
    let barrel = middle.map(|axis| axis.round() as i32);
    #[allow(clippy::cast_possible_truncation)]
    let warden = [0, 1].map(|axis| (middle[axis] - 80.0 * along[axis]) as f32);
    let [east, north] = [0, 1].map(|axis| reach[1][axis] - reach[0][axis]);
    let facing = mmorpg_core::trig::yaw_from_vector(east, north).expect("the reach has a length");
    (barrel, warden, facing)
}

/// The Warden by the barrel ([`brook_float_site`]) and a watcher on Stillwater's terrace.
fn brook_float_players() -> [(u32, [f32; 2]); 2] {
    [(1, brook_float_site().1), (2, [-6_500.0, -5_300.0])]
}

/// The barrel standing in the brook, the heavy crate and the boulder dropped into Stillwater.
pub const BROOK_FLOAT_BARREL: u32 = 9_300;
pub const BROOK_FLOAT_CRATE: u32 = 9_301;
pub const BROOK_FLOAT_BOULDER: u32 = 9_302;
/// Where the crate and the boulder fall into the lake, their centres 40 and 80 units over the
/// surface, drifting east at one unit per tick.
pub const BROOK_FLOAT_LAKE: [[f32; 2]; 2] = [[-9_200.0, -5_300.0], [-8_000.0, -5_000.0]];

/// Greyhaven with a barrel in the brook ([`brook_float_site`]) and a heavy crate and a boulder on
/// Stillwater's south shore.
fn brook_float_content() -> Result<std::sync::Arc<mmorpg_core::ZoneContent>, Box<dyn Error>> {
    let hosted = earlier_greyhaven();
    let template = |kind| {
        hosted
            .creature_templates()
            .iter()
            .find(|template| template.prop() == Some(kind))
            .map(|template| template.id)
            .ok_or("Greyhaven lacks a prop kind")
    };
    let spawn = |id, template, position| mmorpg_core::CreatureSpawn {
        id: CreatureId::new(id),
        template,
        position,
        facing: 0,
        wander_radius: 0,
        levels: None,
    };
    Ok(earlier(
        &*mmorpg_greyhaven::greyhaven_vale::content_with_extra_spawns([
            spawn(
                BROOK_FLOAT_BARREL,
                template(mmorpg_core::PropKind::Barrel)?,
                brook_float_site().0,
            ),
            spawn(
                BROOK_FLOAT_CRATE,
                template(mmorpg_core::PropKind::HeavyCrate)?,
                [-9_000, -6_700],
            ),
            spawn(
                BROOK_FLOAT_BOULDER,
                template(mmorpg_core::PropKind::Boulder)?,
                [-9_200, -6_700],
            ),
        ])?,
    ))
}

/// The brook-float zone: the players placed, the Warden at level 6, the crate and the boulder
/// falling into the lake.
fn brook_float_zone() -> Result<ZoneSimulation, Box<dyn Error>> {
    let zone = placed_zone_in(brook_float_content()?, &brook_float_players())?;
    let mut state = zone.snapshot()?;
    for player in &mut state.players {
        player.combat.level = 6;
        player.combat.health = mmorpg_core::unit::player_max_health(6);
    }
    #[allow(clippy::cast_precision_loss)]
    let surface = mmorpg_greyhaven::greyhaven_vale::lake::SURFACE as f32;
    for creature in &mut state.creatures {
        let (at, over) = match creature.creature_id.get() {
            BROOK_FLOAT_CRATE => (BROOK_FLOAT_LAKE[0], 40.0),
            BROOK_FLOAT_BOULDER => (BROOK_FLOAT_LAKE[1], 80.0),
            _ => continue,
        };
        creature.position = [at[0], surface + over, at[1]];
        creature.velocity = [1.0, 0.0, 0.0];
    }
    Ok(ZoneSimulation::from_snapshot(
        state,
        std::sync::Arc::clone(zone.content()),
    )?)
}

/// The brook-float commands: the Warden faces downstream ([`brook_float_site`]), targets the
/// barrel and swings at it until it breaks.
fn brook_float_commands(tick: usize) -> Vec<(u32, ZoneCommand)> {
    let facing = brook_float_site().2;
    match tick {
        0 => vec![(
            1,
            ZoneCommand::Move {
                forward: 0,
                strafe: 0,
                facing,
            },
        )],
        1 => vec![(
            1,
            ZoneCommand::SelectTarget(Some(EntityRef::Creature(CreatureId::new(
                BROOK_FLOAT_BARREL,
            )))),
        )],
        2..BROOK_FLOAT_TICKS => vec![(1, ZoneCommand::Swing { facing, aim: None })],
        _ => Vec::new(),
    }
}

/// The missile workload's length.
pub const MISSILES_TICKS: usize = mmorpg_core::golden::t30(300) as usize;

/// The missile commands: Arcanists, wolves as targets, homing Firebolts, then free ones.
fn missiles_commands(tick: usize) -> Vec<(u32, ZoneCommand)> {
    let wolves = [102, 103, 101, 107];
    let firebolt = |target| ZoneCommand::UseAbility {
        ability: mmorpg_core::ability::ids::FIREBOLT.get(),
        target,
        facing: None,
    };
    (1..=4)
        .flat_map(|player: u32| {
            let wolf = wolves[usize::try_from(player - 1).expect("four players")];
            let facing = u16::try_from(player * 16_384 - 8_192).expect("a facing");
            match tick {
                0 => vec![(player, ZoneCommand::ChooseClass { class: 2, sex: 0 })],
                1 => vec![(
                    player,
                    ZoneCommand::SelectTarget(Some(EntityRef::Creature(CreatureId::new(wolf)))),
                )],
                2 => vec![(player, firebolt(None))],
                150 => vec![
                    (player, ZoneCommand::SelectTarget(None)),
                    (
                        player,
                        ZoneCommand::Move {
                            forward: 0,
                            strafe: 0,
                            facing,
                        },
                    ),
                ],
                151 => vec![(player, firebolt(None))],
                _ => Vec::new(),
            }
        })
        .collect()
}

/// The crate workload's length.
pub const CRATE_SHOVE_TICKS: usize = mmorpg_core::golden::t30(180) as usize;

/// Two Wardens 2 m south of heavy crates 917 and 918.
const CRATE_SHOVE_PLAYERS: [(u32, [f32; 2]); 2] =
    [(1, [7_400.0, 3_000.0]), (2, [7_550.0, 3_000.0])];

/// Two level-6 Wardens who know Shield Bash, with full rage by the crates.
fn crate_shove_zone() -> Result<ZoneSimulation, Box<dyn Error>> {
    let zone = placed_zone_at_level(&CRATE_SHOVE_PLAYERS, 6)?;
    let mut state = zone.snapshot()?;
    for player in &mut state.players {
        player.combat.abilities.class = Some(mmorpg_core::ClassChoice {
            class: mmorpg_core::PlayerClass::Warden,
            sex: mmorpg_core::Sex::Female,
        });
        player.combat.abilities.resource = 100;
        player
            .quests
            .taught
            .insert(mmorpg_core::ability::ids::SHIELD_BASH);
    }
    Ok(ZoneSimulation::from_snapshot(
        state,
        std::sync::Arc::clone(zone.content()),
    )?)
}

/// The crate commands: Wardens facing north, the crates as targets, bashes, then player 2
/// walks north into its crate.
fn crate_shove_commands(tick: usize) -> Vec<(u32, ZoneCommand)> {
    let stand = |forward| ZoneCommand::Move {
        forward,
        strafe: 0,
        facing: 0,
    };
    let crates = [(1, 917), (2, 918)];
    crates
        .into_iter()
        .flat_map(|(player, prop)| match tick {
            0 => vec![(player, stand(0))],
            1 => vec![(
                player,
                ZoneCommand::SelectTarget(Some(EntityRef::Creature(CreatureId::new(prop)))),
            )],
            2 => vec![(
                player,
                ZoneCommand::UseAbility {
                    ability: mmorpg_core::ability::ids::SHIELD_BASH.get(),
                    target: None,
                    facing: None,
                },
            )],
            60 if player == 2 => vec![(player, stand(1))],
            150 if player == 2 => vec![(player, stand(0))],
            _ => Vec::new(),
        })
        .collect()
}

/// The charge workload's length.
pub const CHARGE_PATH_TICKS: usize = mmorpg_core::golden::t30(240) as usize;

/// The Wardens by ID and feet XZ, on Wolfrun Woods trunk-grid corners near wolves.
const CHARGE_PATH_PLAYERS: [(u32, [f32; 2]); 4] = [
    (1, [-7_550.0, -2_700.0]),
    (2, [-6_650.0, -2_250.0]),
    (3, [-8_900.0, -2_700.0]),
    (4, [-7_100.0, -900.0]),
];

/// The charge workload begins with trained Wardens at their starting positions.
fn charge_path_zone() -> Result<ZoneSimulation, Box<dyn Error>> {
    let zone = placed_zone_at_level(&CHARGE_PATH_PLAYERS, 6)?;
    let mut state = zone.snapshot()?;
    for player in &mut state.players {
        player.combat.abilities.class = Some(mmorpg_core::ClassChoice {
            class: mmorpg_core::PlayerClass::Warden,
            sex: mmorpg_core::Sex::Male,
        });
        player
            .quests
            .taught
            .insert(mmorpg_core::ability::ids::CHARGE);
    }
    Ok(ZoneSimulation::from_snapshot(
        state,
        std::sync::Arc::clone(zone.content()),
    )?)
}

/// The charge workload's commands: each Warden targets a wolf and charges.
fn charge_path_commands(tick: usize) -> Vec<(u32, ZoneCommand)> {
    // Wolves 102, 103, 101 and 107 (Greyhaven spawns).
    let wolves = [102, 103, 101, 107];
    (1..=4)
        .flat_map(|player: u32| {
            let wolf = wolves[usize::try_from(player - 1).expect("four players")];
            match tick {
                1 => vec![(
                    player,
                    ZoneCommand::SelectTarget(Some(EntityRef::Creature(CreatureId::new(wolf)))),
                )],
                2 => vec![(
                    player,
                    ZoneCommand::UseAbility {
                        ability: mmorpg_core::ability::ids::CHARGE.get(),
                        target: None,
                        facing: None,
                    },
                )],
                _ => Vec::new(),
            }
        })
        .collect()
}

/// The watch post workload's length.
pub const WATCH_POST_TICKS: usize = mmorpg_core::golden::t30(420) as usize;

/// The arcanist just south of the watch post, on the approach to the quarry's gateway, and a
/// ranger beside it (#1195).
const WATCH_POST_PLAYERS: [(u32, [f32; 2]); 2] =
    [(1, [-3_500.0, -11_550.0]), (2, [-3_900.0, -11_500.0])];

/// The two bandits who charge them, out of the quarry where they stood round the post before it
/// moved to the gateway (#1195): one 6 m off the arcanist and one beyond the ranger.
const WATCH_POST_BANDITS: [(u32, [f32; 2]); 2] =
    [(413, [-3_200.0, -11_100.0]), (400, [-5_200.0, -10_700.0])];

/// The watch post workload's zone: [`WATCH_POST_PLAYERS`] at level six and
/// [`WATCH_POST_BANDITS`] standing on the ground.
fn watch_post_zone() -> Result<ZoneSimulation, Box<dyn Error>> {
    let zone = placed_zone_at_level(&WATCH_POST_PLAYERS, 6)?;
    let mut state = zone.snapshot()?;
    for creature in &mut state.creatures {
        let Some(&(_, [x, z])) = WATCH_POST_BANDITS
            .iter()
            .find(|(id, _)| *id == creature.creature_id.get())
        else {
            continue;
        };
        #[allow(clippy::cast_possible_truncation)]
        let ground = zone.content().definition().ground_at(x as i32, z as i32);
        #[allow(clippy::cast_precision_loss)]
        let y = (ground + 90) as f32;
        creature.position = [x, y, z];
    }
    Ok(ZoneSimulation::from_snapshot(
        state,
        std::sync::Arc::clone(zone.content()),
    )?)
}

/// The watch post commands: classes, the nearest bandits as targets, Fire Blasts and arrows
/// fired where the standing players turn to face them, and the ranger's swings at its bandit
/// (#517).
fn watch_post_commands(tick: usize, zone: &ZoneSimulation) -> Vec<(u32, ZoneCommand)> {
    let creature = |id| Some(EntityRef::Creature(CreatureId::new(id)));
    let face = |player, id| ZoneCommand::Move {
        forward: 0,
        strafe: 0,
        facing: aim(zone, player, creature(id)),
    };
    let ability = |ability: mmorpg_core::AbilityId, target| ZoneCommand::UseAbility {
        ability: ability.get(),
        target,
        facing: None,
    };
    use mmorpg_core::ability::ids;
    match tick {
        0 => vec![
            (1, ZoneCommand::ChooseClass { class: 2, sex: 0 }),
            (2, ZoneCommand::ChooseClass { class: 1, sex: 1 }),
        ],
        1 => vec![
            (1, ZoneCommand::SelectTarget(creature(413))),
            (2, ZoneCommand::SelectTarget(creature(400))),
        ],
        // The bandits run at them past the post; blast whoever is at the walls.
        30 | 340 => vec![
            (1, face(1, 413)),
            (1, ability(ids::FIRE_BLAST, creature(413))),
        ],
        60 | 120 | 200 => vec![
            (2, face(2, 400)),
            (2, ability(ids::AIMED_SHOT, creature(400))),
        ],
        2..WATCH_POST_TICKS => vec![(
            2,
            ZoneCommand::Swing {
                facing: aim(zone, 2, creature(400)),
                aim: None,
            },
        )],
        _ => Vec::new(),
    }
}

/// The ramp walk's length.
pub const MILL_RAMPS_TICKS: usize = mmorpg_core::golden::t30(240) as usize;

/// The ramp walk's players by ID and feet XZ.
const MILL_RAMPS_PLAYERS: [(u32, [f32; 2]); 2] = [(1, [7_300.0, 1_950.0]), (2, [8_250.0, 1_500.0])];

/// The ramp walk's commands at `tick`.
fn mill_ramps_commands(tick: usize) -> Vec<(u32, ZoneCommand)> {
    let walk = |facing| ZoneCommand::Move {
        forward: 1,
        strafe: 0,
        facing,
    };
    let (east, west, plus_z, minus_z) = (16_384, 49_152, 0, 32_768);
    match tick {
        0 => vec![(1, walk(east)), (2, walk(plus_z))],
        44 => vec![(1, walk(west))],
        // Back on the ramp, across its slope.
        60 => vec![(1, walk(plus_z))],
        64 => vec![(1, walk(minus_z))],
        72 => vec![(1, walk(west))],
        120 => vec![(1, walk(east)), (2, walk(minus_z))],
        150 => vec![
            (
                1,
                ZoneCommand::Move {
                    forward: 0,
                    strafe: 0,
                    facing: east,
                },
            ),
            (
                2,
                ZoneCommand::Move {
                    forward: 0,
                    strafe: 0,
                    facing: plus_z,
                },
            ),
        ],
        _ => Vec::new(),
    }
}

/// The mill hoist ride: one full cycle and a little more.
pub const MILL_HOIST_TICKS: usize = mmorpg_core::golden::t30(640) as usize;

/// The hoist ride's commands: player 1 stands on the resting hoist from the start and walks
/// east onto the windmill's gallery once the hoist is up.
fn mill_hoist_commands(tick: usize) -> Vec<(u32, ZoneCommand)> {
    let top = mmorpg_greyhaven::greyhaven_vale::MILL_HOIST;
    let up = usize::try_from(top.dwell + top.travel_ticks()).expect("ticks fit");
    let walk = |forward| ZoneCommand::Move {
        forward,
        strafe: 0,
        facing: 16_384,
    };
    let after = |ticks| up + usize::try_from(mmorpg_core::golden::t30(ticks)).expect("ticks fit");
    if tick == after(10) {
        vec![(1, walk(1))]
    } else if tick == after(30) {
        vec![(1, walk(0))]
    } else {
        Vec::new()
    }
}

/// The hoist ride's initial zone: Greyhaven with player 1 on the resting hoist.
fn mill_hoist_zone() -> Result<ZoneSimulation, Box<dyn Error>> {
    let content = earlier_greyhaven();
    let mut zone = ZoneSimulation::with_content(ZoneId::new(1), std::sync::Arc::clone(&content))?;
    zone.add_player(1)?;
    let mut state = zone.snapshot()?;
    let [x, _, z] = mmorpg_greyhaven::greyhaven_vale::MILL_HOIST.low;
    #[allow(clippy::cast_precision_loss)]
    let feet = [
        x as f32,
        (mmorpg_greyhaven::greyhaven_vale::basin::TERRACE_Y + 90) as f32,
        z as f32,
    ];
    state.players[0].position = feet;
    Ok(ZoneSimulation::from_snapshot(state, content)?)
}

/// The ogre brawl's script length.
pub const OGRE_BRAWL_TICKS: usize = mmorpg_core::golden::t30(360) as usize;
/// The hill ogre and its spawn point (Greyhaven content).
const OGRE: u32 = 710;
const OGRE_AT: [f32; 2] = [7_450.0, 18_150.0];
/// Yaws: 0 faces +Z, a quarter turn +X.
const SOUTH: u16 = 32_768;
const WEST: u16 = 49_152;

/// The brawl's players by ID and feet XZ: 1 provokes the ogre from 3 m south and later runs
/// on south past 2, who stands in the ogre's way; 3 walks into the ogre's side from the east.
const OGRE_BRAWL_PLAYERS: [(u32, [f32; 2]); 3] = [
    (1, [OGRE_AT[0], OGRE_AT[1] - 300.0]),
    (2, [OGRE_AT[0] + 20.0, OGRE_AT[1] - 800.0]),
    (3, [OGRE_AT[0] + 600.0, OGRE_AT[1]]),
];

/// The brawl's commands at `tick`, as `(player, command)`.
fn ogre_brawl_commands(tick: usize) -> Vec<(u32, ZoneCommand)> {
    let walk = |facing| ZoneCommand::Move {
        forward: 1,
        strafe: 0,
        facing,
    };
    let stand = |facing| ZoneCommand::Move {
        forward: 0,
        strafe: 0,
        facing,
    };
    let ogre = Some(EntityRef::Creature(CreatureId::new(OGRE)));
    match tick {
        0 => vec![(1, ZoneCommand::SelectTarget(ogre)), (3, walk(WEST))],
        60 => vec![(1, walk(SOUTH)), (3, stand(WEST))],
        110 => vec![(1, stand(0))],
        200 => vec![(3, walk(WEST))],
        240 => vec![(3, stand(WEST))],
        // While 1 stands facing the ogre to its north it keeps swinging (#517).
        1..60 | 111..OGRE_BRAWL_TICKS => vec![(
            1,
            ZoneCommand::Swing {
                facing: 0,
                aim: None,
            },
        )],
        _ => Vec::new(),
    }
}

/// The ogre brawl's initial zone: Greyhaven with its three players placed by the ogre.
fn ogre_brawl_zone() -> Result<ZoneSimulation, Box<dyn Error>> {
    placed_zone(&OGRE_BRAWL_PLAYERS)
}

/// [`placed_zone`] with every player at `level` and full health.
fn placed_zone_at_level(
    players: &[(u32, [f32; 2])],
    level: u8,
) -> Result<ZoneSimulation, Box<dyn Error>> {
    let zone = placed_zone(players)?;
    let mut state = zone.snapshot()?;
    for player in &mut state.players {
        player.combat.level = level;
        player.combat.health = mmorpg_core::unit::player_max_health(level);
    }
    Ok(ZoneSimulation::from_snapshot(
        state,
        std::sync::Arc::clone(zone.content()),
    )?)
}

/// [`placed_zone`] running [`TRAVERSAL_GRAPH`].
fn traversal_zone(players: &[(u32, [f32; 2])]) -> Result<ZoneSimulation, Box<dyn Error>> {
    let mut zone = placed_zone(players)?;
    zone.set_action_graph(&TRAVERSAL_GRAPH)
        .map_err(|error| format!("{error:?}"))?;
    Ok(zone)
}

/// Greyhaven with `players` placed at their feet XZ, standing on the ground.
fn placed_zone(players: &[(u32, [f32; 2])]) -> Result<ZoneSimulation, Box<dyn Error>> {
    placed_zone_in(earlier_greyhaven(), players)
}

/// [`placed_zone`] in `content`.
fn placed_zone_in(
    content: std::sync::Arc<mmorpg_core::ZoneContent>,
    players: &[(u32, [f32; 2])],
) -> Result<ZoneSimulation, Box<dyn Error>> {
    let mut zone = ZoneSimulation::with_content(ZoneId::new(1), std::sync::Arc::clone(&content))?;
    for &(player, _) in players {
        zone.add_player(player)?;
    }
    let mut state = zone.snapshot()?;
    for &(player, [x, z]) in players {
        let snapshot = state
            .players
            .iter_mut()
            .find(|snapshot| snapshot.player_id == player)
            .ok_or("missing brawl player")?;
        #[allow(clippy::cast_precision_loss)]
        let y = zone.ground_probe(x as i32, z as i32) as f32 + 90.0;
        snapshot.position = [x, y, z];
    }
    Ok(ZoneSimulation::from_snapshot(state, content)?)
}

impl Workload {
    #[must_use]
    pub fn name(&self) -> &str {
        match self {
            Self::Bots(scenario) => &scenario.name,
            Self::Greyhaven(fixture) => fixture.name,
            Self::OgreBrawl => "vale-ogre-brawl",
            Self::MillHoist => "vale-mill-hoist",
            Self::MillRamps => "vale-mill-ramps",
            Self::ChargePath => "vale-charge-path",
            Self::WatchPost => "vale-watch-post",
            Self::CrateShove => "vale-crate-shove",
            Self::CrateSmash => "vale-crate-smash",
            Self::BarrelChain => "vale-barrel-chain",
            Self::Missiles => "vale-missiles",
            Self::Traversal => "vale-traversal",
            Self::Climb => "vale-climb",
            Self::Roll => "vale-roll",
            Self::Swim => "vale-swim",
            Self::BrookFloat => "vale-brook-float",
        }
    }

    /// The zone content the workload runs: Greyhaven, with the barrel chain's barrels added.
    pub fn content(&self) -> Result<std::sync::Arc<mmorpg_core::ZoneContent>, Box<dyn Error>> {
        match self {
            Self::BarrelChain => barrel_chain_content(),
            Self::BrookFloat => brook_float_content(),
            Self::Bots(_) | Self::Greyhaven(_) => Ok(mmorpg_greyhaven::greyhaven_vale::content()),
            _ => Ok(earlier_greyhaven()),
        }
    }

    #[must_use]
    pub fn ticks(&self) -> usize {
        match self {
            Self::Bots(scenario) => usize::try_from(scenario.ticks).expect("tick count fits"),
            Self::Greyhaven(_) => greyhaven_workload::TICKS,
            Self::OgreBrawl => OGRE_BRAWL_TICKS,
            Self::MillHoist => MILL_HOIST_TICKS,
            Self::MillRamps => MILL_RAMPS_TICKS,
            Self::ChargePath => CHARGE_PATH_TICKS,
            Self::WatchPost => WATCH_POST_TICKS,
            Self::CrateShove => CRATE_SHOVE_TICKS,
            Self::CrateSmash => CRATE_SMASH_TICKS,
            Self::BarrelChain => BARREL_CHAIN_TICKS,
            Self::Missiles => MISSILES_TICKS,
            Self::Traversal => TRAVERSAL_TICKS,
            Self::Climb => CLIMB_TICKS,
            Self::Roll => ROLL_TICKS,
            Self::Swim => SWIM_TICKS,
            Self::BrookFloat => BROOK_FLOAT_TICKS,
        }
    }
}

/// The bot scenarios the A/B comparison replays: scripted movement through the hub and
/// gates, and a combat walk through the woods and its terrain.
pub const BOT_SCENARIOS: [&str; 3] = [
    include_str!("../../../mmorpg-scenarios/scenarios/bots/two-bots-move.toml"),
    include_str!("../../../mmorpg-scenarios/scenarios/bots/vale-hub-walk.toml"),
    include_str!("../../../mmorpg-scenarios/scenarios/bots/vale-wolf-hunt.toml"),
];

/// Every workload, bot scenarios first, then the Greyhaven combat fixtures.
pub fn workloads() -> Result<Vec<Workload>, String> {
    let mut workloads: Vec<_> = BOT_SCENARIOS
        .iter()
        .map(|source| BotScenario::parse(source).map(Workload::Bots))
        .collect::<Result<_, _>>()?;
    workloads.extend(greyhaven_workload::FIXTURES.map(Workload::Greyhaven));
    workloads.push(Workload::OgreBrawl);
    workloads.push(Workload::MillHoist);
    workloads.push(Workload::MillRamps);
    workloads.push(Workload::ChargePath);
    workloads.push(Workload::WatchPost);
    workloads.push(Workload::CrateShove);
    workloads.push(Workload::CrateSmash);
    workloads.push(Workload::BarrelChain);
    workloads.push(Workload::Missiles);
    workloads.push(Workload::Traversal);
    workloads.push(Workload::Climb);
    workloads.push(Workload::Roll);
    workloads.push(Workload::Swim);
    workloads.push(Workload::BrookFloat);
    Ok(workloads)
}

/// A workload in progress on one zone.
pub struct Run {
    pub zone: ZoneSimulation,
    workload: Workload,
    /// Each bot's player once joined, and its next command sequence.
    players: Vec<Option<PlayerId>>,
    sequences: Vec<u32>,
    /// Each bot's step in (#1249): the unit and the facing its held step runs along (#1391).
    stepping_in: Vec<Option<(EntityRef, u16)>>,
    next_player: PlayerId,
    next_step: usize,
    /// Completed ticks.
    pub tick: usize,
    /// Each applied bot command's outcome, in order: `applied` or the zone's refusal.
    pub outcomes: Vec<String>,
}

impl Run {
    /// Builds the workload's initial zone on the current thread's backend.
    pub fn new(workload: &Workload) -> Result<Self, Box<dyn Error>> {
        let (zone, bots) = match workload {
            Workload::Bots(scenario) => (
                ZoneSimulation::with_content(
                    ZoneId::new(scenario.zone),
                    mmorpg_greyhaven::greyhaven_vale::content(),
                )?,
                scenario.bots.len(),
            ),
            Workload::Greyhaven(fixture) => (greyhaven_workload::initial_zone(*fixture)?, 0),
            Workload::OgreBrawl => (ogre_brawl_zone()?, 0),
            Workload::MillHoist => (mill_hoist_zone()?, 0),
            Workload::MillRamps => (placed_zone(&MILL_RAMPS_PLAYERS)?, 0),
            Workload::ChargePath => (charge_path_zone()?, 0),
            Workload::WatchPost => (watch_post_zone()?, 0),
            Workload::CrateShove => (crate_shove_zone()?, 0),
            Workload::CrateSmash => (placed_zone_at_level(&CRATE_SMASH_PLAYERS, 6)?, 0),
            Workload::BarrelChain => (barrel_chain_zone()?, 0),
            Workload::Missiles => (placed_zone_at_level(&CHARGE_PATH_PLAYERS, 6)?, 0),
            Workload::Traversal => (traversal_zone(&TRAVERSAL_PLAYERS)?, 0),
            Workload::Climb => (placed_zone(&CLIMB_PLAYERS)?, 0),
            Workload::Roll => (roll_zone()?, 0),
            Workload::Swim => (placed_zone(&SWIM_PLAYERS)?, 0),
            Workload::BrookFloat => (brook_float_zone()?, 0),
        };
        Ok(Self {
            zone,
            workload: workload.clone(),
            players: vec![None; bots],
            sequences: vec![1; bots],
            stepping_in: vec![None; bots],
            next_player: 1,
            next_step: 0,
            tick: 0,
            outcomes: Vec::new(),
        })
    }

    /// The same run restored from the zone's canonical snapshot (Atlas 2.1.5): physics is
    /// rebuilt from game state on the current thread's backend.
    pub fn recovered(&self) -> Result<Self, Box<dyn Error>> {
        let mut zone = ZoneSimulation::from_snapshot(
            self.zone.snapshot()?,
            std::sync::Arc::clone(self.zone.content()),
        )?;
        // The graph is zone setup, not canonical state.
        zone.set_action_graph(self.zone.action_graph())
            .map_err(|error| format!("{error:?}"))?;
        Ok(Self {
            zone,
            workload: self.workload.clone(),
            players: self.players.clone(),
            sequences: self.sequences.clone(),
            stepping_in: self.stepping_in.clone(),
            next_player: self.next_player,
            next_step: self.next_step,
            tick: self.tick,
            outcomes: self.outcomes.clone(),
        })
    }

    /// Whether every tick of the workload has run.
    #[must_use]
    pub fn finished(&self) -> bool {
        self.tick >= self.workload.ticks()
    }

    /// The player a bot joined as.
    #[must_use]
    pub fn player(&self, bot: usize) -> Option<PlayerId> {
        self.players.get(bot).copied().flatten()
    }

    /// A move or swing's facing: the fixed one, else aimed at `at` as the bot runner aims (#517).
    fn facing(
        &self,
        bot: usize,
        facing: Option<u16>,
        at: Option<EntityRef>,
    ) -> Result<u16, Box<dyn Error>> {
        if let Some(facing) = facing {
            return Ok(facing);
        }
        let player = self.player(bot).ok_or("bot has not joined")?;
        Ok(aim(&self.zone, player, at))
    }

    /// Applies this tick's inputs, then advances the zone one tick.
    pub fn advance(&mut self) -> Result<(), Box<dyn Error>> {
        self.inputs()?;
        self.zone.advance_tick()?;
        self.tick += 1;
        Ok(())
    }

    /// Applies this tick's inputs without advancing (the timing example measures them with
    /// the tick).
    pub fn inputs(&mut self) -> Result<(), Box<dyn Error>> {
        match &self.workload {
            Workload::Greyhaven(fixture) => {
                greyhaven_workload::commands(&mut self.zone, *fixture, self.tick)?;
            }
            Workload::OgreBrawl
            | Workload::MillHoist
            | Workload::MillRamps
            | Workload::ChargePath
            | Workload::WatchPost
            | Workload::CrateShove
            | Workload::CrateSmash
            | Workload::BarrelChain
            | Workload::Missiles
            | Workload::Traversal
            | Workload::Climb
            | Workload::Roll
            | Workload::Swim
            | Workload::BrookFloat => {
                // The scripts are written in 30 Hz ticks: they run at the same moments at TICK_HZ.
                let scale = usize::from(mmorpg_core::TICK_HZ) / 30;
                let at = if self.tick.is_multiple_of(scale) {
                    self.tick / scale
                } else {
                    usize::MAX
                };
                let commands = match self.workload {
                    Workload::OgreBrawl => ogre_brawl_commands(at),
                    // Timed from the hoist's own schedule, in zone ticks.
                    Workload::MillHoist => mill_hoist_commands(self.tick),
                    Workload::ChargePath => charge_path_commands(at),
                    Workload::WatchPost => watch_post_commands(at, &self.zone),
                    Workload::CrateShove => crate_shove_commands(at),
                    Workload::CrateSmash => crate_smash_commands(at),
                    Workload::BarrelChain => barrel_chain_commands(at),
                    Workload::Missiles => missiles_commands(at),
                    Workload::Traversal => traversal_commands(at),
                    Workload::Climb => climb_commands(at),
                    Workload::Roll => roll_commands(at),
                    Workload::Swim => swim_commands(at),
                    Workload::BrookFloat => brook_float_commands(at),
                    _ => mill_ramps_commands(at),
                };
                for (player, command) in commands {
                    let sequence = self.next_sequence(player);
                    self.submit(player, sequence, command);
                }
            }
            Workload::Bots(scenario) => {
                let scenario = scenario.clone();
                self.follow_step_ins();
                while let Some(step) = scenario.steps.get(self.next_step) {
                    if usize::try_from(step.tick)? != self.tick {
                        break;
                    }
                    self.apply(step)?;
                    self.next_step += 1;
                }
            }
        }
        Ok(())
    }

    /// Follows each bot's step in before the tick's steps, as the bot runner does (#1391):
    /// re-aims it past [`STEP_IN_REAIM_YAW`] and stops the bot once within reach.
    fn follow_step_ins(&mut self) {
        for bot in 0..self.stepping_in.len() {
            let (Some((target, held)), Some(player)) = (self.stepping_in[bot], self.player(bot))
            else {
                continue;
            };
            let next = step_in(&self.zone, player, Some(target));
            if next.is_some_and(|facing| {
                facing.wrapping_sub(held).cast_signed().unsigned_abs() <= STEP_IN_REAIM_YAW
            }) {
                continue;
            }
            self.stepping_in[bot] = next.map(|facing| (target, facing));
            let command = ZoneCommand::Move {
                forward: i8::from(next.is_some()),
                strafe: 0,
                facing: next.unwrap_or(held),
            };
            let sequence = self.sequences[bot];
            self.sequences[bot] += 1;
            self.submit(player, sequence, command);
        }
    }

    /// Applies `command` and records whether the zone took it.
    fn submit(&mut self, player: PlayerId, sequence: u32, command: ZoneCommand) {
        let outcome = match self.zone.apply_command(player, sequence, command) {
            Ok(()) => "applied".to_owned(),
            Err(error) => format!("refused: {error}"),
        };
        self.outcomes.push(outcome);
    }

    /// The next command sequence of a scripted (non-bot) player.
    fn next_sequence(&mut self, player: PlayerId) -> u32 {
        let index = usize::try_from(player).expect("player IDs fit") - 1;
        if self.sequences.len() <= index {
            self.sequences.resize(index + 1, 1);
        }
        let sequence = self.sequences[index];
        self.sequences[index] += 1;
        sequence
    }

    fn apply(&mut self, step: &Step) -> Result<(), Box<dyn Error>> {
        let command = match &step.action {
            Action::Join => {
                let player = self.next_player;
                self.next_player += 1;
                self.zone.add_player(player)?;
                self.players[step.bot] = Some(player);
                return Ok(());
            }
            Action::Move {
                forward,
                strafe,
                facing,
                at,
            } => {
                // The scenario's own movement replaces a step in.
                self.stepping_in[step.bot] = None;
                ZoneCommand::Move {
                    forward: *forward,
                    strafe: *strafe,
                    facing: self.facing(step.bot, *facing, *at)?,
                }
            }
            Action::SelectTarget(unit) => ZoneCommand::SelectTarget(Some(*unit)),
            Action::Swing { facing, at } => {
                let player = self.player(step.bot).ok_or("bot has not joined")?;
                let toward = self.facing(step.bot, *facing, *at)?;
                // Aimed at a unit beyond its weapon's reach, the bot steps in first (#1249) and
                // stops once within it ([`Self::follow_step_ins`], #1391).
                let target = *at;
                let stepping = facing
                    .is_none()
                    .then(|| step_in(&self.zone, player, target))
                    .flatten();
                if let (Some(target), Some(toward)) = (target, stepping) {
                    self.stepping_in[step.bot] = Some((target, toward));
                    ZoneCommand::Move {
                        forward: 1,
                        strafe: 0,
                        facing: toward,
                    }
                } else if self.zone.content().fight_rules().is_some() {
                    let view = self.zone.snapshot_for_player(player)?;
                    let at = |unit| view.entities.iter().find(|one| Some(one.entity()) == unit);
                    let aim = at(Some(EntityRef::Player(player)))
                        .zip(at(target))
                        .and_then(|(me, it)| {
                            mmorpg_core::FightAim::between(me.position, it.position)
                        })
                        .unwrap_or(mmorpg_core::FightAim {
                            yaw: toward,
                            pitch: 0,
                        });
                    // A tap: pressed and let go in one tick, as the bot runner sends it.
                    let [down, up] = aim.basic_attack();
                    let sequence = self.sequences[step.bot];
                    self.sequences[step.bot] += 1;
                    self.submit(player, sequence, down);
                    up
                } else {
                    ZoneCommand::Swing {
                        facing: toward,
                        aim: None,
                    }
                }
            }
            Action::ReleaseSpirit => ZoneCommand::ReleaseSpirit,
        };
        let player = self.player(step.bot).ok_or("bot has not joined")?;
        let sequence = self.sequences[step.bot];
        self.sequences[step.bot] += 1;
        self.submit(player, sequence, command);
        Ok(())
    }
}
