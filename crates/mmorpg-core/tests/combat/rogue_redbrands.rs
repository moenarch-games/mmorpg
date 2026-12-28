//! The Rogue against three Redbrand Bandits (#949, Atlas 5.2.i949-3): the opportunist slice's
//! encounter. A level-8 Rogue stands among three engaged Redbrand Bandits (the hosted template,
//! made sturdy so nobody dies), one blocking the way north, one west and one east, all facing
//! it. Gouge holds the blocker; a Sinister Strike from where the Rogue stands is ordinary, one
//! after stepping round a bandit's side flanks it for the bonus. Circling the same bandit again
//! is contested by its wariness (#1024), while switching to another bandit, or striking the one a
//! Gouge holds, still opens a flank; once the Rogue's opening focus is spent its strikes come
//! slower than the wariness lasts. Gouge holds one bandit 2 s, so all three hurt the Rogue. The
//! fight replays exactly. The trickster's Smoke Bomb (Atlas 5.2.i949-6) clouds the bandits: those
//! inside lose the Rogue until it strikes them, so it chooses which one fights it and takes a
//! third less damage for the same strikes.
use crate::support;

use std::sync::Arc;

use mmorpg_core::ability::ids;
use mmorpg_core::{
    AbilityId, CanonicalZoneSnapshot, CreatureId, EntityRef, GLOBAL_COOLDOWN_TICKS, SpawnGrid,
    StaticCollider, ZoneAreas, ZoneCommand, ZoneContent, ZoneDefinition, ZoneEvent, ZoneId,
    ZoneSimulation,
};
use mmorpg_greyhaven::greyhaven_vale::{self, units::templates::REDBRAND_BANDIT};
use support::arena::{self, NORTHWARD};

const ROGUE: u8 = 4;
const EASTWARD: u16 = 16_384;
const SOUTHWARD: u16 = 32_768;
const WESTWARD: u16 = 49_152;
/// The bandit blocking the way north, and the two at the Rogue's sides.
const NORTH: u32 = 1;
const WEST: u32 = 2;
const EAST: u32 = 3;
/// How long the Rogue circles for one strike before striking anyway: one global cooldown.
const PATIENCE: u16 = GLOBAL_COOLDOWN_TICKS;

fn bandit(id: u32) -> EntityRef {
    EntityRef::Creature(CreatureId::new(id))
}

/// Flat ground and three hosted Redbrand Bandits (level 4, with their Crude Bandage) 1.5 m
/// north, west and east of the Rogue, facing it; sturdy enough to outlast the test.
fn content() -> Arc<ZoneContent> {
    let definition = ZoneDefinition::with_spawn_grid(
        mmorpg_core::STANDARD_GRAVITY,
        SpawnGrid {
            origin: [-5_000, -5_000],
            columns: 32,
            spacing: 100,
        },
        vec![StaticCollider {
            id: 1,
            position: [0, -50, 0],
            half_extents: [10_000, 50, 10_000],
        }],
    )
    .unwrap();
    let hosted = greyhaven_vale::content();
    let redbrand = mmorpg_core::CreatureTemplate {
        min_level: 4,
        max_level: 4,
        health: 50_000,
        health_per_level: 0,
        ..hosted.creature_template(REDBRAND_BANDIT).unwrap().clone()
    };
    let spawns = [
        (NORTH, [0, 150], SOUTHWARD),
        (WEST, [-150, 0], EASTWARD),
        (EAST, [150, 0], WESTWARD),
    ]
    .into_iter()
    .map(|(id, at, facing)| mmorpg_core::CreatureSpawn {
        facing,
        ..arena::spawn(id, REDBRAND_BANDIT, at)
    })
    .collect();
    Arc::new(
        ZoneContent::new(
            definition,
            ZoneAreas::default(),
            vec![redbrand],
            spawns,
            Vec::new(),
            arena::GRAVEYARD,
        )
        .unwrap()
        .with_creature_abilities(vec![(
            REDBRAND_BANDIT,
            hosted.creature_ability(REDBRAND_BANDIT).unwrap(),
        )])
        .unwrap(),
    )
}

/// One step of the Rogue's plan.
#[derive(Clone, Copy, Debug)]
enum Step {
    /// Gouge this bandit.
    Gouge(u32),
    /// Throw the Smoke Bomb onto this bandit (#949), after the global cooldown.
    Smoke(u32),
    /// After the global cooldown, Sinister Strike this bandit, first circling it (strafing to
    /// this side while aiming at it) until the Rogue stands on its flank, for at most
    /// [`PATIENCE`], when given a side.
    Strike(u32, Option<i8>),
}

/// One Sinister Strike: its target, damage, whether it flanked and how many ticks the Rogue
/// circled for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Outcome {
    target: u32,
    damage: u32,
    flanked: bool,
    circled: u16,
}

#[derive(Debug, PartialEq)]
struct Fight {
    strikes: Vec<Outcome>,
    /// Damage each bandit (north, west, east) dealt the Rogue …
    taken: [u32; 3],
    /// … and of it, while a smoke cloud stood (#949), and for how many ticks one stood.
    in_smoke: [u32; 3],
    smoke_ticks: u32,
    /// The zone tick the fight ended on.
    ticks: u64,
    rogue_health: u32,
    state: CanonicalZoneSnapshot,
}

impl Fight {
    fn flanks(&self) -> Vec<bool> {
        self.strikes.iter().map(|strike| strike.flanked).collect()
    }
}

/// Whether the Rogue stands on `target`'s flank now.
fn on_flank(zone: &ZoneSimulation, target: u32) -> bool {
    let state = zone.snapshot().unwrap();
    let record = state
        .creatures
        .iter()
        .find(|record| record.creature_id == CreatureId::new(target))
        .unwrap();
    let toward = arena::aim_at(zone, 1, bandit(target)).unwrap().0;
    mmorpg_core::flanks(record.facing, toward.wrapping_add(SOUTHWARD))
}

/// How the Rogue pays for its abilities.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Focus {
    /// A full bar before every step, so only position decides.
    Full,
    /// Only what it has earned: it waits until it can afford the next step, as a player does
    /// once its opening bar is spent (5 focus a second, 25 a Sinister Strike).
    Earned,
}

/// The Rogue's focus now.
fn focus(zone: &ZoneSimulation) -> u16 {
    zone.snapshot().unwrap().players[0]
        .combat
        .abilities
        .resource
}

/// A level-8 Rogue at the origin among the three bandits plays `plan`.
fn fight(plan: &[Step], paying: Focus) -> Fight {
    let content = content();
    let mut zone = ZoneSimulation::with_content(ZoneId::new(9), Arc::clone(&content)).unwrap();
    zone.add_player(1).unwrap();
    let mut zone = support::classes::at_level(zone, 1, 8);
    zone.apply_command(
        1,
        1,
        ZoneCommand::ChooseClass {
            class: ROGUE,
            sex: 0,
        },
    )
    .unwrap();
    zone.advance_tick().unwrap();
    let mut state = zone.snapshot().unwrap();
    state.players[0].position = [0.0, 90.0, 0.0];
    let mut zone = ZoneSimulation::from_snapshot(state, Arc::clone(&content)).unwrap();
    let mut sequence = 1;
    let mut send = |zone: &mut ZoneSimulation, command: ZoneCommand| {
        sequence += 1;
        zone.apply_command(1, sequence, command).unwrap();
    };
    let cast = |ability: AbilityId, target: u32, facing: u16| ZoneCommand::UseAbility {
        ability: ability.get(),
        target: Some(bandit(target)),
        facing: Some(facing),
    };
    let mut log = Log::default();
    send(&mut zone, arena::stand(NORTHWARD));
    advance(&mut zone, &mut log);
    let mut strikes = Vec::new();
    for &step in plan {
        let mut state = zone.snapshot().unwrap();
        match paying {
            Focus::Full => state.players[0].combat.abilities.resource = 100,
            // A long fight against three bandits would kill the Rogue; this one measures the
            // strikes' cadence, so it keeps the Rogue standing.
            Focus::Earned => {
                state.players[0].combat.health = mmorpg_core::unit::player_max_health(8);
            }
        }
        zone = ZoneSimulation::from_snapshot(state, Arc::clone(&content)).unwrap();
        match step {
            Step::Gouge(target) => {
                let facing = arena::aim_at(&zone, 1, bandit(target)).unwrap().0;
                send(&mut zone, cast(ids::GOUGE, target, facing));
                advance(&mut zone, &mut log);
            }
            Step::Smoke(target) => {
                while zone.snapshot().unwrap().players[0]
                    .combat
                    .abilities
                    .global_cooldown
                    > 0
                {
                    let facing = arena::aim_at(&zone, 1, bandit(target)).unwrap().0;
                    send(&mut zone, arena::stand(facing));
                    advance(&mut zone, &mut log);
                }
                let facing = arena::aim_at(&zone, 1, bandit(target)).unwrap().0;
                send(&mut zone, cast(ids::SMOKE_BOMB, target, facing));
                // Until it bursts.
                let mut flown = 0;
                while zone.snapshot().unwrap().smoke.is_empty() {
                    assert!(flown < 120, "the smoke bomb never burst");
                    advance(&mut zone, &mut log);
                    flown += 1;
                }
            }
            Step::Strike(target, side) => {
                // Wait out the global cooldown and for the strike's focus facing the bandit,
                // then circle if asked.
                let cost = mmorpg_core::ability_by_id(ids::SINISTER_STRIKE)
                    .unwrap()
                    .cost;
                let mut waited = 0;
                while waited < GLOBAL_COOLDOWN_TICKS || focus(&zone) < cost {
                    assert!(waited < 600, "no focus after 10 s");
                    let facing = arena::aim_at(&zone, 1, bandit(target)).unwrap().0;
                    send(&mut zone, arena::stand(facing));
                    advance(&mut zone, &mut log);
                    waited += 1;
                }
                let mut circled = 0;
                while let Some(strafe) = side
                    && circled < PATIENCE
                    && !on_flank(&zone, target)
                {
                    let (facing, distance) = arena::aim_at(&zone, 1, bandit(target)).unwrap();
                    // Keep to about 1.15 m from it, inside its reach.
                    let forward = match distance.isqrt() {
                        ..=100 => -1,
                        101..=130 => 0,
                        _ => 1,
                    };
                    send(
                        &mut zone,
                        ZoneCommand::Move {
                            forward,
                            strafe,
                            facing,
                        },
                    );
                    advance(&mut zone, &mut log);
                    circled += 1;
                }
                let facing = arena::aim_at(&zone, 1, bandit(target)).unwrap().0;
                send(&mut zone, arena::stand(facing));
                send(&mut zone, cast(ids::SINISTER_STRIKE, target, facing));
                let from = log.events.len();
                for _ in 0..2 {
                    advance(&mut zone, &mut log);
                }
                let events: Vec<ZoneEvent> =
                    log.events[from..].iter().map(|&(_, event)| event).collect();
                let damage = events
                    .iter()
                    .find_map(|event| match *event {
                        ZoneEvent::DamageDealt {
                            source: EntityRef::Player(1),
                            target: hit,
                            amount,
                            ..
                        } if hit == bandit(target) => Some(u32::from(amount)),
                        _ => None,
                    })
                    .unwrap_or(0);
                let flanked = events.iter().any(|event| {
                    matches!(*event, ZoneEvent::Flanked { target: hit, .. } if hit == bandit(target))
                });
                strikes.push(Outcome {
                    target,
                    damage,
                    flanked,
                    circled,
                });
            }
        }
    }
    let taken_while = |smoky: bool| {
        [NORTH, WEST, EAST].map(|id| {
            log.events
                .iter()
                .filter(|&&(during, _)| during || !smoky)
                .filter_map(|&(_, event)| match event {
                    ZoneEvent::DamageTaken {
                        source,
                        target: EntityRef::Player(1),
                        amount,
                        ..
                    } if source == bandit(id) => Some(u32::from(amount)),
                    _ => None,
                })
                .sum()
        })
    };
    let state = zone.snapshot().unwrap();
    Fight {
        strikes,
        taken: taken_while(false),
        in_smoke: taken_while(true),
        smoke_ticks: log.smoke_ticks,
        ticks: state.tick,
        rogue_health: state.players[0].combat.health,
        state,
    }
}

/// The Rogue's events, each with whether a smoke cloud stood through its tick, and how many
/// ticks one stood.
#[derive(Default)]
struct Log {
    events: Vec<(bool, ZoneEvent)>,
    smoke_ticks: u32,
}

/// One tick, keeping the Rogue's events and whether a smoke cloud stood through it.
fn advance(zone: &mut ZoneSimulation, log: &mut Log) {
    let smoky = !zone.snapshot().unwrap().smoke.is_empty();
    zone.advance_tick().unwrap();
    log.smoke_ticks += u32::from(smoky);
    let events = zone.snapshot_for_player(1).unwrap().events;
    log.events
        .extend(events.into_iter().map(|event| (smoky, event)));
}

#[test]
fn gouge_then_a_flank_pays_against_three_redbrands_and_the_front_stays_ordinary() {
    use Step::{Gouge, Strike};
    // Gouge the blocker; strike the east bandit from where the Rogue stands (it faces the
    // Rogue: ordinary), step round the west bandit's side and strike it (a flank), circle it
    // again while it is wary (contested: ordinary), then switch to the east bandit, which is
    // not wary, and circle it (a flank).
    let plan = [
        Gouge(NORTH),
        Strike(EAST, None),
        Strike(WEST, Some(1)),
        Strike(WEST, Some(1)),
        Strike(EAST, Some(-1)),
    ];
    let encounter = fight(&plan, Focus::Full);
    eprintln!(
        "Gouge and flank the trio: {:?}; taken {:?} in {} ticks, {} health left",
        encounter.strikes, encounter.taken, encounter.ticks, encounter.rogue_health
    );
    assert_eq!(encounter.flanks(), [false, true, false, true]);
    assert!(encounter.strikes.iter().all(|strike| strike.damage > 0));
    // A flank opens in about half a second of circling, inside one global cooldown.
    assert!(
        encounter.strikes[1].circled <= 40,
        "{:?}",
        encounter.strikes
    );
    // Every flank outdamages every ordinary strike: the 150% payoff.
    let (flanks, ordinary): (Vec<&Outcome>, Vec<&Outcome>) =
        encounter.strikes.iter().partition(|strike| strike.flanked);
    let least_flank = flanks.iter().map(|strike| strike.damage).min().unwrap();
    let most_ordinary = ordinary.iter().map(|strike| strike.damage).max().unwrap();
    assert!(least_flank > most_ordinary, "{:?}", encounter.strikes);
    // Gouge holds the blocker only 2 s: all three bandits hurt the Rogue, which still stands.
    assert!(
        encounter.taken.iter().all(|&taken| taken > 0),
        "{:?}",
        encounter.taken
    );
    let full = mmorpg_core::unit::player_max_health(8);
    assert!(
        (1..full).contains(&encounter.rogue_health),
        "{}",
        encounter.rogue_health
    );

    // Exact replay.
    assert_eq!(fight(&plan, Focus::Full), encounter);
}

#[test]
fn circling_one_redbrand_is_contested_but_a_gouge_or_a_switch_opens_a_flank() {
    use Step::{Gouge, Strike};
    let circle_west = [Strike(WEST, Some(1)); 6];
    let plan = |strikes: &[Step]| [&[Gouge(NORTH)], strikes].concat();

    // On a full bar, circling the same bandit every global cooldown flanks only every other
    // strike: after a flank it guards its flank for 3 s and turns faster than the Rogue can
    // circle it, so each wary circle uses up the Rogue's whole patience.
    let farm = fight(&plan(&circle_west), Focus::Full);
    eprintln!("circling the west bandit: {:?}", farm.strikes);
    assert_eq!(farm.flanks(), [true, false, true, false, true, false]);
    assert!(
        farm.strikes
            .iter()
            .filter(|strike| !strike.flanked)
            .all(|strike| strike.circled == PATIENCE),
        "{:?}",
        farm.strikes
    );

    // Choosing the other bandit each time flanks every strike: target selection pays.
    let switch = fight(
        &plan(&[
            Strike(WEST, Some(1)),
            Strike(EAST, Some(-1)),
            Strike(WEST, Some(1)),
            Strike(EAST, Some(-1)),
        ]),
        Focus::Full,
    );
    eprintln!("switching bandits: {:?}", switch.strikes);
    assert_eq!(switch.flanks(), [true; 4]);

    // A Gouge freezes its victim's facing: stepping behind the blocker it holds flanks it.
    let gouged = fight(&plan(&[Strike(NORTH, Some(1))]), Focus::Full);
    eprintln!("behind the gouged blocker: {:?}", gouged.strikes);
    assert_eq!(gouged.flanks(), [true]);

    // On earned focus the opening bar buys the same alternation, then one strike about every
    // 5 s (5 focus a second, 25 a strike): longer than the 3 s wariness, so once the bar is
    // spent every circle of the same bandit flanks again. No wariness length contests that
    // cadence and still lets a switch back to a bandit flanked about 4 s before open a flank
    // (Atlas 5.2.i949-3).
    let earned = fight(&plan(&[Strike(WEST, Some(1)); 12]), Focus::Earned);
    eprintln!(
        "circling the west bandit on earned focus: {:?}",
        earned.strikes
    );
    let flanks = earned.flanks();
    assert_eq!(flanks[..6], [true, false, true, false, true, false]);
    assert!(flanks[6..].iter().all(|&flanked| flanked), "{flanks:?}");
}

#[test]
fn a_smoke_bomb_keeps_two_redbrands_out_while_the_rogue_takes_the_third() {
    use Step::{Gouge, Smoke, Strike};
    // The opportunist baseline of Atlas 5.2.i949-3: Gouge the blocker, then four strikes on the
    // side bandits, two of them flanks.
    let baseline = fight(
        &[
            Gouge(NORTH),
            Strike(EAST, None),
            Strike(WEST, Some(1)),
            Strike(WEST, Some(1)),
            Strike(EAST, Some(-1)),
        ],
        Focus::Full,
    );
    // The trickster (Atlas 5.2.i949-6): a Smoke Bomb onto the blocker clouds all three
    // bandits. Striking the east one gives the Rogue away to it alone, so it fights the Rogue
    // while the north and west ones stand blind. As the cloud fades the Rogue gouges the
    // blocker and flanks the west bandit, then the east one again.
    let plan = [
        Smoke(NORTH),
        Strike(EAST, None),
        Strike(EAST, Some(-1)),
        Gouge(NORTH),
        Strike(WEST, Some(1)),
        Strike(EAST, Some(-1)),
    ];
    let smoked = fight(&plan, Focus::Full);
    let total = |fight: &Fight| fight.taken.iter().sum::<u32>();
    let dealt = |fight: &Fight| {
        fight
            .strikes
            .iter()
            .map(|strike| strike.damage)
            .sum::<u32>()
    };
    eprintln!(
        "baseline: {:?}, taken {:?} = {} in {} ticks",
        baseline.strikes,
        baseline.taken,
        total(&baseline),
        baseline.ticks
    );
    eprintln!(
        "smoke: {:?}, taken {:?} = {} in {} ticks; {:?} of it in {} ticks of smoke",
        smoked.strikes,
        smoked.taken,
        total(&smoked),
        smoked.ticks,
        smoked.in_smoke,
        smoked.smoke_ticks
    );
    // The cloud stands its 4 s, and while it does only the bandit the Rogue struck hurts it.
    assert_eq!(
        smoked.smoke_ticks,
        u32::from(mmorpg_core::ability::smoke_bomb_ticks())
    );
    assert_eq!(smoked.in_smoke[..2], [0, 0], "{:?}", smoked.in_smoke);
    assert!(smoked.in_smoke[2] > 0, "{:?}", smoked.in_smoke);
    // The same four strikes' worth of fight costs the Rogue a third less health, and it lands
    // as much damage with more flanks.
    assert!(
        total(&smoked) * 3 <= total(&baseline) * 2,
        "{} vs {}",
        total(&smoked),
        total(&baseline)
    );
    assert!(dealt(&smoked) >= dealt(&baseline));
    assert!(
        smoked.flanks().iter().filter(|&&flank| flank).count()
            > baseline.flanks().iter().filter(|&&flank| flank).count()
    );
    // The cloud goes through every snapshot round trip of the plan; the fight replays exactly.
    assert_eq!(fight(&plan, Focus::Full), smoked);
}

#[test]
fn smoke_hides_only_its_thrower_and_only_inside_the_cloud() {
    let content = content();
    let mut zone = ZoneSimulation::with_content(ZoneId::new(9), Arc::clone(&content)).unwrap();
    zone.add_player(1).unwrap();
    zone.add_player(2).unwrap();
    let mut zone = support::classes::at_level(zone, 1, 8);
    zone.apply_command(
        1,
        1,
        ZoneCommand::ChooseClass {
            class: ROGUE,
            sex: 0,
        },
    )
    .unwrap();
    zone.advance_tick().unwrap();
    // The Rogue at the origin and a second player 1 m south of it, both on every bandit's
    // threat table, the Rogue leading. The east bandit stands 6 m off, outside a cloud on the
    // north one; the west bandit has only the Rogue on its table.
    let mut state = zone.snapshot().unwrap();
    state.players[0].position = [0.0, 90.0, 0.0];
    state.players[1].position = [0.0, 90.0, -100.0];
    for creature in &mut state.creatures {
        let id = creature.creature_id.get();
        if id == EAST {
            creature.position[0] = 600.0;
        }
        creature.ai = mmorpg_core::CreatureAi::Engaged;
        creature.threat = vec![mmorpg_core::ThreatEntry {
            entity: EntityRef::Player(1),
            threat: 50,
        }];
        if id != WEST {
            creature.threat.push(mmorpg_core::ThreatEntry {
                entity: EntityRef::Player(2),
                threat: 10,
            });
        }
    }
    let mut zone = ZoneSimulation::from_snapshot(state, Arc::clone(&content)).unwrap();
    // Whom a bandit targets, as the players' projections show it.
    let target_of = |zone: &ZoneSimulation, id: u32| {
        [1, 2].into_iter().find_map(|viewer| {
            zone.snapshot_for_player(viewer)
                .unwrap()
                .entities
                .iter()
                .any(|entity| entity.entity() == bandit(id) && entity.flags.targets_viewer)
                .then_some(EntityRef::Player(viewer))
        })
    };
    for id in [NORTH, WEST, EAST] {
        assert_eq!(target_of(&zone, id), Some(EntityRef::Player(1)));
    }
    let facing = arena::aim_at(&zone, 1, bandit(NORTH)).unwrap().0;
    zone.apply_command(
        1,
        2,
        ZoneCommand::UseAbility {
            ability: ids::SMOKE_BOMB.get(),
            target: Some(bandit(NORTH)),
            facing: Some(facing),
        },
    )
    .unwrap();
    let mut flown = 0;
    while zone.snapshot().unwrap().smoke.is_empty() {
        assert!(flown < 120, "the smoke bomb never burst");
        zone.advance_tick().unwrap();
        flown += 1;
    }
    zone.advance_tick().unwrap();
    // Inside the cloud the north bandit fights the other player and the west one, which has
    // nobody else, stands blind instead of evading; the east bandit outside still sees the Rogue.
    assert_eq!(target_of(&zone, NORTH), Some(EntityRef::Player(2)));
    assert_eq!(target_of(&zone, WEST), None);
    assert_eq!(target_of(&zone, EAST), Some(EntityRef::Player(1)));
    let state = zone.snapshot().unwrap();
    let west = state
        .creatures
        .iter()
        .find(|record| record.creature_id == CreatureId::new(WEST))
        .unwrap();
    assert_eq!(west.ai, mmorpg_core::CreatureAi::Engaged);
    // Once it fades every bandit takes the Rogue back.
    for _ in 0..mmorpg_core::ability::smoke_bomb_ticks() {
        zone.advance_tick().unwrap();
    }
    assert!(zone.snapshot().unwrap().smoke.is_empty());
    for id in [NORTH, WEST, EAST] {
        assert_eq!(target_of(&zone, id), Some(EntityRef::Player(1)), "{id}");
    }
}
