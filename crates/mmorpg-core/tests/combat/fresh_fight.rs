//! The fresh fighting rules in the combat sandbox (#1896, #1904): a fighter's body, its hit and
//! its picture come from its `sim_fight::Fighter` alone, through the zone's one adapter
//! (`src/fight.rs`), and nothing of the earlier strike code runs beside it.
use crate::support;

use std::sync::Arc;

use mmorpg_core::sim_fight::MoveRef;
use mmorpg_core::{
    AbilityId, CreatureId, EntityRef, Equipment, ErrorCode, FightAim, FightArms, FightInput,
    FightKit, FightSkeleton, FightWeapon, ItemId, ItemStack, PlayerClass, Roll, ZoneCommand,
    ZoneContent, ZoneEvent, ZoneSimulation,
};
use mmorpg_greyhaven::sandbox;
use support::classes;

const WARDEN: u8 = 0;
const RANGER: u8 = 1;
/// Catalog items: the starters, the single Worn Dagger of every bag and a spear.
const WORN_DAGGER: u32 = 2;
const MILITIA_SPEAR: u32 = 23;
const WORN_SHORTSWORD: u32 = 62;
const WORN_MACE: u32 = 64;
const WORN_BUCKLER: u32 = 66;
const WORN_DAGGERS: u32 = 68;
const ENEMY: EntityRef = EntityRef::Creature(CreatureId::new(1));
/// A quarter turn, in yaw units.
const QUARTER: u16 = 16_384;

/// A sandbox fight by the fresh rules: `count` creatures named `name` standing `distance`
/// centimetres ahead of the start.
fn fresh(name: &str, count: u8, distance: u16) -> Arc<ZoneContent> {
    let (template, _, [low, high]) = sandbox::opponent_templates()
        .into_iter()
        .find(|(_, other, _)| other == name)
        .expect("a Greyhaven creature");
    let opponents = [sandbox::Opponent {
        template,
        level: 4_u8.clamp(low, high),
        count,
        distance,
        bearing: 0,
    }];
    sandbox::content_with(&opponents, true).expect("a sandbox fight")
}

fn level() -> FightAim {
    FightAim {
        yaw: sandbox::START_FACING,
        pitch: 0,
    }
}

/// What hands hold that name fight weapon `weapon`, with a shield beside it or not.
fn arms(weapon: &str, shield: bool) -> FightArms {
    let named = FightWeapon::named(weapon).expect("a fight weapon");
    mmorpg_core::fight_rules().arms(Some(named), shield)
}

/// The kit `weapon` gives `class`, with a shield where the weapon takes one: a starter Warden's
/// sword is carried with its buckler.
fn kit(weapon: &str, class: PlayerClass) -> &'static FightKit {
    mmorpg_core::fight_rules().kit(arms(weapon, true), Some(class))
}

struct Fighter {
    zone: ZoneSimulation,
    sequence: u32,
    /// Every event the fighter heard, with the zone tick that raised it.
    events: Vec<(u64, ZoneEvent)>,
}

impl Fighter {
    /// A level 6 fighter of `class` at the sandbox's start, facing its opponents, with full
    /// class bar.
    fn new(content: Arc<ZoneContent>, class: u8) -> Self {
        let mut zone = ZoneSimulation::with_world_seed(sandbox::ZONE_ID, content, 7).unwrap();
        zone.add_player(1).unwrap();
        let zone = classes::at_level(zone, 1, 6);
        let mut state = zone.snapshot().unwrap();
        let [x, z] = sandbox::START;
        state.players[0].position = [x as f32, 90.0, z as f32];
        state.players[0].facing = sandbox::START_FACING;
        let zone = ZoneSimulation::from_snapshot(state, Arc::clone(zone.content())).unwrap();
        let mut fighter = Self {
            zone,
            sequence: 0,
            events: Vec::new(),
        };
        fighter.send(ZoneCommand::ChooseClass { class, sex: 0 });
        fighter.look(sandbox::START_FACING);
        fighter.tick();
        fighter.set_bar(100);
        fighter
    }

    fn send(&mut self, command: ZoneCommand) {
        self.sequence += 1;
        self.zone.apply_command(1, self.sequence, command).unwrap();
    }

    /// Looks along `yaw` without moving.
    fn look(&mut self, yaw: u16) {
        self.send(ZoneCommand::Move {
            forward: 0,
            strafe: 0,
            facing: yaw,
        });
    }

    fn fight(&mut self, input: FightInput) {
        self.fight_along(input, level());
    }

    /// The basic input pressed, held for one tick and let go.
    fn tap(&mut self) {
        self.fight(FightInput::Basic);
        self.tick();
        self.fight(FightInput::BasicUp);
    }

    fn fight_along(&mut self, input: FightInput, aim: FightAim) {
        self.send(ZoneCommand::Fight { input, aim });
    }

    fn tick(&mut self) {
        self.zone.advance_tick().unwrap();
        let tick = self.zone.current_tick();
        let events = self.zone.snapshot_for_player(1).unwrap().events;
        self.events
            .extend(events.into_iter().map(|event| (tick, event)));
    }

    fn ticks(&mut self, count: u32) {
        for _ in 0..count {
            self.tick();
        }
    }

    /// Puts catalog items in the fighter's two hands as a set-up, in place of what they held:
    /// the main hand's and the off hand's, `None` for an empty hand.
    fn hold(&mut self, main_hand: Option<u32>, off_hand: Option<u32>) {
        let mut state = self.zone.snapshot().unwrap();
        let mut slots = *state.players[0].equipment.slots();
        slots[0] = main_hand.map(ItemId::new);
        slots[1] = off_hand.map(ItemId::new);
        state.players[0].equipment = Equipment::from_slots(slots).expect("items for the hands");
        self.zone = ZoneSimulation::from_snapshot(state, Arc::clone(self.zone.content())).unwrap();
    }

    /// Puts one of catalog item `item` in the fighter's first bag slot, as a set-up.
    fn carry(&mut self, item: u32) {
        let mut state = self.zone.snapshot().unwrap();
        let mut slots = *state.players[0].inventory.slots();
        slots[0] = Some(ItemStack::new(ItemId::new(item), 1).unwrap());
        state.players[0].inventory = mmorpg_core::Inventory::from_slots(slots);
        self.zone = ZoneSimulation::from_snapshot(state, Arc::clone(self.zone.content())).unwrap();
    }

    /// What the zone says the fighter's hands hold.
    fn arms(&self) -> FightArms {
        self.zone.fight_view(1).expect("a fresh fighter").arms
    }

    /// The refusals the fighter heard.
    fn refusals(&self) -> Vec<ErrorCode> {
        self.events
            .iter()
            .filter_map(|(_, event)| match *event {
                ZoneEvent::Error { code, .. } => Some(code),
                _ => None,
            })
            .collect()
    }

    /// The first creature begins no attack for a long while, as a set-up.
    fn calm_enemy(&mut self) {
        let mut state = self.zone.snapshot().unwrap();
        state.creatures[0].swing_timer = 6_000;
        self.zone = ZoneSimulation::from_snapshot(state, Arc::clone(self.zone.content())).unwrap();
    }

    /// Sets the class bar, of 100.
    fn set_bar(&mut self, value: u16) {
        let mut state = self.zone.snapshot().unwrap();
        state.players[0].combat.abilities.resource = value;
        self.zone = ZoneSimulation::from_snapshot(state, Arc::clone(self.zone.content())).unwrap();
    }

    fn state(&self) -> mmorpg_core::CanonicalPlayerSnapshot {
        self.zone.snapshot().unwrap().players.remove(0)
    }

    /// The move in progress and the tick it is at.
    fn act(&self) -> Option<(MoveRef, u16)> {
        self.state()
            .combat
            .fight
            .fighter
            .act
            .map(|act| (act.mv, act.tick))
    }

    fn skeleton(&self) -> FightSkeleton {
        self.zone.fight_skeleton(1).expect("a fresh fighter")
    }

    /// The damage the fighter dealt `unit`, with the tick of each blow.
    fn blows(&self, unit: EntityRef) -> Vec<(u64, u32)> {
        self.events
            .iter()
            .filter_map(|&(tick, ref event)| match *event {
                ZoneEvent::DamageDealt { target, amount, .. } if target == unit => {
                    Some((tick, u32::from(amount)))
                }
                _ => None,
            })
            .collect()
    }

    fn used(&self) -> Vec<&'static str> {
        self.events
            .iter()
            .filter_map(|(_, event)| match *event {
                ZoneEvent::AbilityUsed { ability, .. } => Some(name(ability)),
                _ => None,
            })
            .collect()
    }
}

fn name(ability: AbilityId) -> &'static str {
    mmorpg_core::ABILITY_CATALOG
        .key(ability)
        .expect("a catalog ability")
}

fn distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// Whether a chain move at `tick` of its motion is cutting: after its cut's first tick, up to
/// and including its last.
fn cutting(kit: &FightKit, act: Option<(MoveRef, u16)>) -> bool {
    act.is_some_and(|(named, tick)| {
        kit.kit
            .mv(named)
            .and_then(|one| one.motion.cut)
            .is_some_and(|cut| tick > cut.from && tick <= cut.to)
    })
}

#[test]
fn a_held_sword_chain_cuts_a_standing_enemy_at_its_motions_cut_ticks_with_the_blade_in_hand() {
    let mut warden = Fighter::new(fresh("Redbrand Bandit", 1, 150), WARDEN);
    // The bandit strikes back on its skeleton (#1916): it holds its club here, so nothing but
    // the chain moves the bodies.
    warden.calm_enemy();
    let sword = kit("sword", PlayerClass::Warden);
    assert_eq!(
        warden.arms(),
        arms("sword", true),
        "its starter sword and buckler"
    );
    // The basic input stays held: the chain goes on by itself.
    warden.fight(FightInput::Basic);
    let mut struck = Vec::new();
    let mut cuts = 0;
    for _ in 0..110 {
        let before = warden.blows(ENEMY).len();
        warden.tick();
        let (act, skeleton) = (warden.act(), warden.skeleton());
        let blade = skeleton.parts.weapon;
        // The blade is the skeleton's: it starts at the hand that holds it, a metre long.
        assert!(distance(blade[0], skeleton.parts.hand) < 0.01, "{act:?}");
        assert!(
            (distance(blade[0], blade[1]) - 100.0).abs() < 0.1,
            "{act:?}"
        );
        // The limb sweeps exactly while the motion cuts, sample by sample up to where the
        // blade now is (the body's own step lies between the cut and this picture).
        let cut = cutting(sword, act);
        assert_eq!(!skeleton.swept.is_empty(), cut, "{act:?}");
        if cut {
            cuts += 1;
            assert_eq!(skeleton.swept.len(), 6, "one line a sample");
            let last = skeleton.swept[5];
            assert!(distance(last[0], blade[0]) < 4.0 && distance(last[1], blade[1]) < 4.0);
        }
        // A blow lands only where the blade is cutting.
        if warden.blows(ENEMY).len() > before {
            assert!(cut, "a blow outside the cut: {act:?}");
            struck.push(act.unwrap().0);
        }
    }
    assert_eq!(
        struck,
        [MoveRef::Chain(0), MoveRef::Chain(1), MoveRef::Chain(2)],
        "each motion cuts the enemy once"
    );
    assert!(cuts >= 25, "three cuts ran: {cuts} ticks");
    // The finisher opened the window, and the hits filled no bar that was full.
    assert!(warden.zone.fight_view(1).unwrap().opening > 0);
}

/// What a fighter's body shows a watcher (#1906): the move it is in and how far, what a basic
/// press would begin next, each hit with the move or ability it came from, and the statuses on
/// the unit it struck. A zone outside the fresh rules shows none of it.
#[test]
fn a_fighter_shows_its_move_its_hits_and_the_statuses_it_leaves() {
    use mmorpg_core::{AuraKind, FightFrom};
    let mut warden = Fighter::new(fresh("Redbrand Bandit", 1, 150), WARDEN);
    let rest = warden.zone.fight_tell(1).expect("a fresh fighter");
    assert_eq!(
        (rest.arms, rest.class, rest.doing),
        (arms("sword", true), Some(PlayerClass::Warden), None)
    );
    assert_eq!(rest.basic, MoveRef::Chain(0));
    assert!(rest.grounded && rest.roll_ready && !rest.held && !rest.committed);
    assert!(warden.zone.fight_statuses(ENEMY).is_empty());
    // One cut: the tell follows the motion tick by tick, and the blow is the chain's first.
    warden.fight(FightInput::Basic);
    warden.fight(FightInput::BasicUp);
    let mut hits = Vec::new();
    for _ in 0..40 {
        warden.tick();
        let tell = warden.zone.fight_tell(1).unwrap();
        assert_eq!(tell.doing, warden.act());
        hits.extend(warden.zone.fight_hits(1).iter().copied());
    }
    let dealt = warden.blows(ENEMY);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(
        (hits[0].from, hits[0].target, hits[0].amount),
        (FightFrom::Move(MoveRef::Chain(0)), ENEMY, dealt[0].1)
    );
    assert_eq!(
        warden.zone.fight_tell(1).unwrap().basic,
        MoveRef::Chain(1),
        "the chain goes on"
    );
    // A bash lands as its ability and leaves its stun on the enemy for a watcher to see.
    warden.ticks(60);
    warden.fight(FightInput::Ability(0));
    let mut bashed = Vec::new();
    for _ in 0..60 {
        warden.tick();
        bashed.extend(warden.zone.fight_hits(1).iter().copied());
    }
    assert!(
        warden.used().contains(&"shield-bash"),
        "{:?}",
        warden.used()
    );
    assert!(bashed.is_empty(), "a bash deals no damage: {bashed:?}");
    let statuses = warden.zone.fight_statuses(ENEMY);
    assert!(
        statuses.iter().any(|status| status.kind == AuraKind::Stun),
        "{statuses:?}"
    );
    // Outside the fresh rules there is nothing to show, and the views changed nothing.
    let plain = sandbox::content_with(&[], false).unwrap();
    let mut zone = ZoneSimulation::with_world_seed(sandbox::ZONE_ID, plain, 7).unwrap();
    zone.add_player(1).unwrap();
    assert!(zone.fight_tell(1).is_none() && zone.fight_hits(1).is_empty());
    assert!(zone.fight_statuses(EntityRef::Player(1)).is_empty());
}

#[test]
fn a_dagger_stab_aimed_down_hits_a_wolf_and_aimed_level_passes_over_it() {
    let stab = |pitch: i16| {
        let mut fighter = Fighter::new(fresh("Timber Wolf", 1, 110), WARDEN);
        fighter.hold(Some(WORN_DAGGERS), None);
        assert_eq!(fighter.arms(), arms("daggers", false));
        let aim = FightAim {
            yaw: sandbox::START_FACING,
            pitch,
        };
        fighter.fight_along(FightInput::Basic, aim);
        fighter.tick();
        fighter.fight_along(FightInput::BasicUp, aim);
        let mut lowest = f32::MAX;
        for _ in 0..30 {
            fighter.tick();
            for line in fighter.skeleton().swept {
                lowest = lowest.min(line[1][1]);
            }
        }
        (fighter.blows(ENEMY).len(), lowest)
    };
    let (level, high) = stab(0);
    let (down, low) = stab(-3_000);
    assert_eq!(level, 0, "the level stab passes over the wolf");
    assert_eq!(down, 1, "the stab aimed down lands");
    assert!(
        low < high - 15.0,
        "the strike follows the look down: {low} {high}"
    );
}

/// Looking at a rat brings every weapon down to it, from right at the feet to a step away: the
/// body bows and crouches as far as the strike needs, and the first chain lands.
#[test]
fn every_weapon_aimed_at_a_rat_lands_on_it_from_the_feet_out() {
    let mut missed = Vec::new();
    for item in [
        None,
        Some(WORN_DAGGER),
        Some(WORN_DAGGERS),
        Some(WORN_SHORTSWORD),
        Some(WORN_MACE),
        Some(MILITIA_SPEAR),
        Some(32),
        Some(34),
    ] {
        for distance in [45, 60, 75, 90, 110] {
            let mut fighter = Fighter::new(fresh("Grain Rat", 1, distance), WARDEN);
            fighter.hold(item, None);
            fighter.calm_enemy();
            for _ in 0..150 {
                // The reticle stays on the rat, as seen from the launch point.
                let state = fighter.zone.snapshot().unwrap();
                let Some(rat) = state.creatures.first().filter(|rat| rat.health > 0) else {
                    break;
                };
                let from = state.players[0].position;
                let rise = [0.0, mmorpg_core::LAUNCH_HEIGHT_UNITS, 0.0];
                let to = std::array::from_fn(|i| rat.position[i] - from[i] - rise[i]);
                let aim = FightAim::from_direction(to).expect("a direction");
                fighter.fight_along(FightInput::Basic, aim);
                fighter.tick();
                if !fighter.blows(ENEMY).is_empty() {
                    break;
                }
            }
            if fighter.blows(ENEMY).is_empty() {
                missed.push((item, distance));
            }
        }
    }
    assert!(missed.is_empty(), "{missed:?}");
}

#[test]
fn connected_placement_matches_the_zone_for_leaps_and_blasts() {
    for class in [WARDEN, RANGER, PlayerClass::Arcanist.code()] {
        let content = sandbox::content_with_clips(&[], true, true).unwrap();
        let mut predictor =
            mmorpg_core::MovementPredictor::new(sandbox::ZONE_ID, content.clone()).unwrap();
        let mut fighter = Fighter::new(content, class);
        fighter.fight(FightInput::Place(2));
        fighter.tick();
        let snapshot = fighter.zone.snapshot_for_player(1).unwrap();
        let own = &snapshot.entities[0];
        predictor
            .reset(
                snapshot.tick,
                own.position,
                snapshot.viewer.velocity,
                own.facing,
                snapshot.viewer.footing,
            )
            .unwrap();
        predictor.observe_placement(&snapshot);
        for aim in [
            level(),
            FightAim {
                pitch: -5200,
                ..level()
            },
        ] {
            let expected = fighter
                .zone
                .fight_aim_preview(1, FightInput::Place(2), aim)
                .unwrap()
                .ground
                .unwrap();
            let (point, radius, rays) = predictor.placement_preview(aim).unwrap();
            assert_eq!((point, radius), expected, "class {class}");
            assert!(radius > 0 && (1..=2).contains(&rays));
        }
        fighter.fight(FightInput::Cancel);
        fighter.tick();
        predictor.observe_placement(&fighter.zone.snapshot_for_player(1).unwrap());
        assert_eq!(predictor.placement_preview(level()), None);
    }
}

/// The ring of `fighter`'s third slot along `aim`: its ground point and radius.
fn ring(fighter: &Fighter, aim: FightAim) -> ([i32; 3], i32) {
    fighter
        .zone
        .fight_aim_preview(1, FightInput::Place(2), aim)
        .and_then(|preview| preview.ground)
        .expect("a placed slot")
}

/// The first creature's middle, and the look from the fighter's launch point to `above` it.
fn look_at_enemy(fighter: &Fighter, above: f32) -> ([i32; 3], FightAim) {
    let state = fighter.zone.snapshot().unwrap();
    let (at, mut from) = (state.creatures[0].position, state.players[0].position);
    from[1] += mmorpg_core::LAUNCH_HEIGHT_UNITS;
    let to = [at[0] - from[0], at[1] + above - from[1], at[2] - from[2]];
    #[allow(clippy::cast_possible_truncation)]
    let middle = at.map(|axis| axis.round() as i32);
    (middle, FightAim::from_direction(to).expect("a direction"))
}

/// A connected client's ring along `aim`, from `fighter`'s latest snapshot.
fn connected_ring(fighter: &Fighter, aim: FightAim) -> ([i32; 3], i32) {
    let snapshot = fighter.zone.snapshot_for_player(1).unwrap();
    let content = Arc::clone(fighter.zone.content());
    let mut predictor = mmorpg_core::MovementPredictor::new(sandbox::ZONE_ID, content).unwrap();
    let own = &snapshot.entities[0];
    let footing = snapshot.viewer.footing;
    predictor
        .reset(
            snapshot.tick,
            own.position,
            snapshot.viewer.velocity,
            own.facing,
            footing,
        )
        .unwrap();
    predictor.observe_placement(&snapshot);
    let (point, radius, _) = predictor.placement_preview(aim).expect("a held ring");
    (point, radius)
}

#[test]
fn a_placed_spell_aimed_at_an_enemy_lands_on_the_ground_under_it() {
    let arcanist = PlayerClass::Arcanist.code();
    for class in [arcanist, RANGER] {
        // Each enemy with the lowest and highest point the look rests on, from its middle.
        for (name, low, top) in [
            ("Redbrand Bandit", -80.0, 80.0),
            ("Timber Wolf", -30.0, 30.0),
            ("Grain Rat", -10.0, 40.0),
            ("Cave Bat", -40.0, 40.0),
        ] {
            for distance in [300, 480, 1000, 2000] {
                for above in [low, 0.0, top] {
                    let mut fighter = Fighter::new(fresh(name, 1, distance), class);
                    fighter.fight(FightInput::Place(2));
                    fighter.tick();
                    let (enemy, aim) = look_at_enemy(&fighter, above);
                    let case = format!("class {class}, {name} at {distance} cm, {above} above");
                    let (point, radius) = ring(&fighter, aim);
                    assert_eq!([point[0], point[2]], [enemy[0], enemy[2]], "{case}");
                    assert!(point[1].abs() <= 1, "{case}: {point:?}");
                    assert_eq!(connected_ring(&fighter, aim), (point, radius), "{case}");
                    fighter.fight_along(FightInput::Ability(2), aim);
                    for _ in 0..240 {
                        fighter.tick();
                        if !fighter.blows(ENEMY).is_empty() {
                            break;
                        }
                    }
                    assert!(!fighter.blows(ENEMY).is_empty(), "{case}");
                }
            }
        }
    }
}

#[test]
fn a_placed_spell_aimed_past_an_enemy_lands_as_if_it_were_not_there() {
    let arcanist = PlayerClass::Arcanist.code();
    for class in [arcanist, RANGER, WARDEN] {
        let empty = Fighter::new(sandbox::content_with(&[], true).unwrap(), class);
        let fighter = Fighter::new(fresh("Redbrand Bandit", 1, 800), class);
        let (_, at_it) = look_at_enemy(&fighter, 0.0);
        let turned = |degrees: i32| FightAim {
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            yaw: at_it.yaw.wrapping_add((degrees * 65_536 / 360) as u16),
            ..at_it
        };
        // Beside it, over its head, and on the ground before it.
        let over = look_at_enemy(&fighter, 110.0).1;
        let before = FightAim {
            pitch: at_it.pitch - 3000,
            ..at_it
        };
        for aim in [turned(5), turned(-5), over, before] {
            assert_eq!(ring(&fighter, aim), ring(&empty, aim), "{class} {aim:?}");
        }
        // A leap goes where it is pointed, whoever stands on the way.
        if class == WARDEN {
            assert_eq!(ring(&fighter, at_it), ring(&empty, at_it));
        }
    }

    // Out of reach, nobody draws the ring, and the limit holds.
    let empty = Fighter::new(sandbox::content_with(&[], true).unwrap(), arcanist);
    let far = Fighter::new(fresh("Redbrand Bandit", 1, 2600), arcanist);
    let (_, aim) = look_at_enemy(&far, 0.0);
    assert_eq!(ring(&far, aim), ring(&empty, aim));

    // Nor does a corpse.
    let mut fighter = Fighter::new(fresh("Redbrand Bandit", 1, 800), arcanist);
    let mut state = fighter.zone.snapshot().unwrap();
    state.creatures[0].health = 1;
    fighter.zone =
        ZoneSimulation::from_snapshot(state, Arc::clone(fighter.zone.content())).unwrap();
    let (_, aim) = look_at_enemy(&fighter, 0.0);
    fighter.fight_along(FightInput::Ability(2), aim);
    fighter.ticks(90);
    assert_eq!(fighter.zone.snapshot().unwrap().creatures[0].health, 0);
    let (corpse, aim) = look_at_enemy(&fighter, 0.0);
    assert_eq!(ring(&fighter, aim), ring(&empty, aim));
    assert_ne!(ring(&fighter, aim).0[2], corpse[2]);
}

#[test]
fn fire_blast_aimed_at_an_enemy_bursts_on_it() {
    for (name, distance) in [
        ("Redbrand Bandit", 480),
        ("Timber Wolf", 1000),
        ("Cave Bat", 800),
    ] {
        let mut fighter = Fighter::new(fresh(name, 1, distance), PlayerClass::Arcanist.code());
        let (_, aim) = look_at_enemy(&fighter, 0.0);
        fighter.fight_along(FightInput::Ability(1), aim);
        fighter.ticks(60);
        assert!(!fighter.blows(ENEMY).is_empty(), "{name}");
    }
}

#[test]
fn the_bows_magnet_helps_against_creatures_but_never_bends_to_a_player() {
    // At 16 m a 4 degree miss lies inside the bow's cone and outside the exact ray.
    let aim = FightAim {
        yaw: sandbox::START_FACING + 728,
        pitch: 0,
    };
    let pick = |fighter: &Fighter, look| {
        fighter
            .zone
            .fight_aim_preview(1, FightInput::Basic, look)
            .unwrap()
            .unit
    };
    let creature = Fighter::new(fresh("Redbrand Bandit", 1, 1600), RANGER);
    assert_eq!(pick(&creature, aim), Some(ENEMY));

    let mut duel = Fighter::new(sandbox::content_with(&[], true).unwrap(), RANGER);
    duel.zone.add_player(2).unwrap();
    let mut state = duel.zone.snapshot().unwrap();
    state.players[1].position = state.players[0].position;
    state.players[1].position[2] -= 1600.;
    duel.zone = ZoneSimulation::from_snapshot(state, Arc::clone(duel.zone.content())).unwrap();
    assert_eq!(pick(&duel, level()), Some(EntityRef::Player(2)));
    assert_eq!(pick(&duel, aim), None);
    // The camera is offset to the right. Reproject to the depth of the other
    // player, keeping the crosshair 25 units to their right, even in PvP.
    let view = duel.zone.snapshot_for_player(1).unwrap();
    #[allow(clippy::cast_precision_loss)]
    let [x, y, z] = view.entities[0].position.map(|n| n as f32);
    let eye = [x + 25., y + 20., z + 300.];
    let toward = [x + 25., y + 20., z - 1600.];
    assert_eq!(
        view.fight_reticle(eye, toward),
        FightAim::from_direction([25., 0., -1600.])
    );
}

#[test]
fn a_bow_shot_leaves_the_skeletons_bow_hand_and_lands() {
    let mut ranger = Fighter::new(fresh("Redbrand Bandit", 1, 800), RANGER);
    assert!(ranger.zone.fight_view(1).unwrap().ranged, "its bow");
    ranger.set_bar(0);
    ranger.tap();
    let shot = (0..30)
        .find_map(|_| {
            ranger.tick();
            ranger.zone.snapshot().unwrap().projectiles.first().copied()
        })
        .expect("the shot leaves");
    // The shot has flown its first tick: it left where the skeleton holds the bow.
    assert_eq!(shot.age, 1);
    let parts = ranger.skeleton().parts;
    let [x, y, z] = shot.velocity;
    let first = [x, y + shot.kind.gravity(), z];
    let origin = [0, 1, 2].map(|axis| shot.position[axis] - first[axis]);
    assert!(
        distance(parts.muzzle, parts.off) < 0.01,
        "a bow looses from its hand"
    );
    assert!(
        distance(origin, parts.muzzle) < 1.0,
        "{origin:?} {:?}",
        parts.muzzle
    );
    assert_ne!(shot.token, 0, "the shot carries its use's token");
    assert_eq!(ranger.used(), ["quick-shot"]);
    // It lands, and its hit fills the bar.
    ranger.ticks(40);
    assert_eq!(ranger.blows(ENEMY).len(), 1);
    assert_eq!(ranger.state().combat.abilities.resource, 6);
}

#[test]
fn an_opening_empowers_the_next_slot_and_every_slot_spends_the_bar() {
    let mut warden = Fighter::new(fresh("Redbrand Bandit", 1, 150), WARDEN);
    warden.calm_enemy();
    warden.set_bar(40);
    // The chain's finisher opens the window; its three hits fill the bar by 6, 6 and 10.
    warden.fight(FightInput::Basic);
    while warden.blows(ENEMY).len() < 3 {
        warden.tick();
        assert!(warden.zone.current_tick() < 130, "the chain lands");
    }
    warden.fight(FightInput::BasicUp);
    let view = warden
        .zone
        .snapshot_for_player(1)
        .unwrap()
        .fight_view()
        .unwrap();
    assert_eq!(Some(&view), warden.zone.fight_view(1).as_ref());
    assert!(view.opening > 0);
    assert_eq!(view.bar[0], 62, "each hit gives its share of the bar");
    // In the opening the first slot is its stronger version, landing where its limb touches.
    warden.fight(FightInput::Ability(0));
    warden.ticks(70);
    assert_eq!(warden.used(), ["shield-slam"]);
    let view = warden
        .zone
        .snapshot_for_player(1)
        .unwrap()
        .fight_view()
        .unwrap();
    assert_eq!(Some(&view), warden.zone.fight_view(1).as_ref());
    assert_eq!((view.opening, view.bar[0]), (0, 37));
    // Out of an opening a slot is its plain self; it spends the bar and starts its cooldown.
    warden.fight(FightInput::Ability(3));
    warden.ticks(30);
    assert_eq!(warden.used(), ["shield-slam", "rallying-cry"]);
    let view = warden
        .zone
        .snapshot_for_player(1)
        .unwrap()
        .fight_view()
        .unwrap();
    assert_eq!(Some(&view), warden.zone.fight_view(1).as_ref());
    assert_eq!(view.bar[0], 17);
    assert!(view.slots[3].cooldown > 0);
    // A slot that cannot be paid for is refused.
    warden.fight(FightInput::Ability(1));
    warden.ticks(2);
    assert!(warden.refusals().contains(&ErrorCode::NotEnoughResource));
}

#[test]
fn a_roll_pressed_in_a_wind_up_starts_when_the_cut_ends() {
    let mut warden = Fighter::new(fresh("Redbrand Bandit", 1, 150), WARDEN);
    let cut = kit("sword", PlayerClass::Warden).kit.weapon.chain[0]
        .motion
        .cut
        .unwrap();
    warden.tap();
    warden.ticks(2);
    warden.send(ZoneCommand::Roll);
    let rolling = |fighter: &Fighter| matches!(fighter.state().combat.roll, Roll::Rolling { .. });
    let mut last = 0;
    for _ in 0..40 {
        if let Some((_, tick)) = warden.act() {
            last = tick;
        }
        warden.tick();
        if rolling(&warden) {
            break;
        }
    }
    assert!(rolling(&warden), "the roll that waited starts");
    assert_eq!(last, cut.to, "it starts as the cut ends, not before");
    assert_eq!(warden.act(), None, "the roll ends the move");
}

#[test]
fn the_body_turns_toward_a_new_aim_only_as_fast_as_the_strike_allows() {
    let mut warden = Fighter::new(fresh("Redbrand Bandit", 1, 1_500), WARDEN);
    let cut = kit("sword", PlayerClass::Warden).kit.weapon.chain[0]
        .motion
        .cut
        .unwrap();
    warden.tap();
    assert_eq!(warden.state().facing, sandbox::START_FACING);
    // The reticle swings a quarter turn while the strike winds up. The movement command's
    // heading says nothing about it (#2098).
    let aside = FightAim {
        yaw: sandbox::START_FACING.wrapping_add(QUARTER),
        pitch: 0,
    };
    warden.fight_along(FightInput::Aim, aside);
    warden.look(sandbox::START_FACING);
    while warden.act().is_some_and(|(_, tick)| tick < cut.to) {
        warden.tick();
    }
    let turned = warden.state().facing.wrapping_sub(sandbox::START_FACING);
    let degrees = f32::from(turned) * 360.0 / 65_536.0;
    // The demo turns 29°: 150°/s through the wind-up, 30°/s through the cut.
    assert!((24.0..=33.0).contains(&degrees), "{degrees}");
    // Once the strike is over the body follows the aim, for as long as the chain may go on.
    warden.ticks(60);
    assert_eq!(warden.state().facing, aside.yaw);
    assert_eq!(warden.state().combat.fight.aim, Some(aside));
    // Then it attacks nothing: it forgets the aim and faces the way it walks.
    warden.ticks(120);
    assert_eq!(warden.state().combat.fight.aim, None);
    assert_eq!(warden.state().facing, sandbox::START_FACING);
}

#[test]
fn a_replay_from_a_snapshot_taken_mid_cut_continues_identically() {
    let content = fresh("Redbrand Bandit", 2, 150);
    let mut warden = Fighter::new(Arc::clone(&content), WARDEN);
    let sword = kit("sword", PlayerClass::Warden);
    warden.fight(FightInput::Basic);
    while !cutting(sword, warden.act()) {
        warden.tick();
    }
    warden.tick();
    assert!(cutting(sword, warden.act()), "mid-cut");
    let taken = warden.zone.snapshot().unwrap();
    assert!(taken.players[0].combat.fight.fighter.act.is_some());
    let mut replay = ZoneSimulation::from_snapshot(taken, content).unwrap();
    for tick in 0..120 {
        warden.zone.advance_tick().unwrap();
        replay.advance_tick().unwrap();
        assert!(
            warden.zone.snapshot().unwrap() == replay.snapshot().unwrap(),
            "the replay parts ways {tick} ticks on"
        );
    }
    let foes = &replay.snapshot().unwrap().creatures;
    assert!(
        foes.iter().any(|foe| foe.health < 101),
        "the chain went on landing"
    );
}

/// No fighting input takes a weapon in hand (#1908): the codes are the fighter's edges alone,
/// and every other code is no input.
#[test]
fn a_fight_input_is_an_edge_and_unknown_codes_fail_closed() {
    for code in 0..=u8::MAX {
        match FightInput::from_code(code) {
            Some(input) => assert_eq!(input.code(), code),
            None => assert!(code >= 13, "{code}"),
        }
    }
    assert_eq!(
        FightInput::from_code(16),
        None,
        "once a weapon taken in hand"
    );
}

#[test]
fn summoned_fighters_follow_the_owners_hit_without_a_selection() {
    for class in [PlayerClass::Necromancer, PlayerClass::Druid] {
        let mut fighter = Fighter::new(fresh("Redbrand Brute", 1, 1800), class.code());
        fighter.set_bar(class.resource().max(6));
        fighter.calm_enemy();
        fighter.fight(FightInput::Ability(3));
        fighter.ticks(80);
        let summoned = fighter.zone.snapshot().unwrap().minions;
        assert_eq!(summoned.len(), 1, "{class:?}");
        assert_eq!(summoned[0].minion.order, mmorpg_core::MinionOrder::Follow);
        fighter.fight(FightInput::Ability(0));
        for _ in 0..120 {
            fighter.tick();
            if fighter
                .zone
                .fight_hits(1)
                .iter()
                .any(|hit| hit.target == ENEMY)
            {
                break;
            }
        }
        let state = fighter.zone.snapshot().unwrap();
        assert_eq!(
            state.minions[0].minion.order,
            mmorpg_core::MinionOrder::Attack(ENEMY),
            "{class:?} {:?} {:?} {:?}",
            fighter.used(),
            fighter.refusals(),
            fighter.zone.fight_view(1)
        );
        assert_eq!(state.minions[0].minion.target, Some(ENEMY));
    }
}

/// Owner decision 2026-12-13 (#1908): a character fights with the weapon it has equipped, and
/// every class starts with one it can fight with. A new character of each class holds its
/// starter's fight weapon in a fresh zone, the Warden with its shield, and a basic press begins
/// that weapon's first move.
#[test]
fn every_class_starts_with_a_weapon_whose_basic_move_begins() {
    for (class, weapon, shield) in [
        (PlayerClass::Warden, "sword", true),
        (PlayerClass::Ranger, "bow", false),
        (PlayerClass::Arcanist, "wand", false),
        (PlayerClass::Necromancer, "wand", false),
        (PlayerClass::Rogue, "daggers", false),
        (PlayerClass::Cleric, "mace", false),
        (PlayerClass::Druid, "staff", false),
    ] {
        let mut fighter = Fighter::new(fresh("Redbrand Bandit", 1, 600), class.code());
        assert_eq!(fighter.arms(), arms(weapon, shield), "{class:?}");
        let tell = fighter.zone.fight_tell(1).unwrap();
        let played = mmorpg_core::fight_rules().kit(tell.arms, tell.class);
        assert_eq!(played.kit.weapon_name, weapon);
        assert_eq!(
            fighter.zone.fight_view(1).unwrap().slots.len(),
            4,
            "{class:?}"
        );
        let skeleton = fighter.skeleton();
        assert_eq!(skeleton.parts.shield.is_some(), shield, "{class:?}");
        let [base, tip] = skeleton.parts.weapon;
        assert!(distance(base, tip) > 20.0, "{class:?} holds its weapon");
        fighter.tap();
        assert_eq!(
            fighter.act().map(|(named, _)| named),
            Some(MoveRef::Chain(0)),
            "{class:?}"
        );
        assert_eq!(fighter.refusals(), [], "{class:?}");
    }
}

/// A fresh fighter holds the equipped item's own model (#1910): the skeleton names the model of
/// the main-hand item that is its fight weapon and of the shield it carries, as the item data
/// names them, and none for hands without a fight weapon or an arm without a shield.
#[test]
fn the_skeleton_names_the_models_of_the_items_in_hand() {
    let mut warden = Fighter::new(fresh("Redbrand Bandit", 1, 600), WARDEN);
    let models = |fighter: &Fighter| {
        let models = fighter.skeleton().models;
        (models.weapon, models.shield)
    };
    // The Warden's starters: the Worn Shortsword and the Worn Buckler.
    assert_eq!(
        models(&warden),
        (
            Some("equipment.sword.arming"),
            Some("equipment.shield.buckler")
        )
    );
    // A pair is one item, and so one model, for both hands; it leaves no arm for a shield.
    warden.hold(Some(WORN_DAGGERS), None);
    assert_eq!(models(&warden), (Some("equipment.dagger.blackened"), None));
    // Another item of the same fight weapon is another model.
    warden.hold(Some(WORN_DAGGER), Some(WORN_BUCKLER));
    assert_eq!(
        models(&warden),
        (
            Some("equipment.dagger.seax"),
            Some("equipment.shield.buckler")
        )
    );
    warden.hold(Some(WORN_MACE), None);
    assert_eq!(models(&warden), (Some("equipment.mace.ridged"), None));
    // A spear occupies both hands even when a buckler is equipped.
    warden.hold(Some(MILITIA_SPEAR), Some(WORN_BUCKLER));
    assert_eq!(models(&warden), (Some("equipment.spear.leaf"), None));
    // Every fight weapon and shield of the catalog names a model.
    for item in mmorpg_core::item_catalog() {
        if item.fight.is_some() || item.shield {
            assert!(item.model.is_some(), "{}", item.name);
        }
    }
}

#[test]
fn empty_main_hand_strikes_with_the_fists_and_no_equipment_model() {
    let mut fighter = Fighter::new(fresh("Redbrand Bandit", 1, 120), WARDEN);
    fighter.send(ZoneCommand::UnequipItem { equipment_slot: 0 });
    fighter.tick();
    fighter.calm_enemy();
    assert_eq!(fighter.arms(), arms("fists", false));
    let body = fighter.skeleton();
    assert_eq!(body.models.weapon, None);
    assert_eq!(body.parts.weapon, [body.parts.hand; 2]);
    assert_eq!(body.parts.weapon2, Some([body.parts.off; 2]));
    assert!(fighter.zone.fight_view(1).unwrap().slots.is_empty());
    fighter.fight(FightInput::Basic);
    fighter.ticks(60);
    assert!(!fighter.blows(ENEMY).is_empty());
    assert!(fighter.refusals().is_empty());
}

#[test]
fn spears_and_great_weapons_strike_with_the_equipped_model() {
    for (item, weapon, model) in [
        (23, "spear", "equipment.spear.leaf"),
        (26, "spear", "equipment.spear.leaf"),
        (30, "spear", "equipment.spear.hollowpine-hunter"),
        (32, "maul", "equipment.warhammer.maul"),
        (33, "maul", "equipment.hammer.great"),
        (34, "greataxe", "equipment.axe.great"),
    ] {
        let mut warden = Fighter::new(fresh("Redbrand Bandit", 1, 150), WARDEN);
        warden.hold(Some(item), None);
        warden.calm_enemy();
        assert_eq!(warden.arms(), arms(weapon, false));
        assert_eq!(warden.skeleton().models.weapon, Some(model));
        let view = warden.zone.fight_view(1).unwrap();
        assert_eq!(view.slots.len(), 4);
        assert_eq!(view.tiers.len(), 2);
        warden.fight(FightInput::Basic);
        warden.tick();
        warden.fight(FightInput::BasicUp);
        warden.ticks(120);
        assert!(!warden.blows(ENEMY).is_empty(), "{weapon}");
        assert!(warden.refusals().is_empty());
        warden.send(ZoneCommand::Roll);
        warden.ticks(3);
        assert!(matches!(warden.state().combat.roll, Roll::Rolling { .. }));
    }
}

/// A one-handed weapon keeps the class's Shield Bash with a shield on the off arm and bashes
/// with its own blow without one (#1908): the sword's pommel, the mace's head, the dagger's
/// point. The shield is the off-hand item, and only a shield counts.
#[test]
fn a_one_handed_weapon_bashes_with_the_shield_it_wears_or_with_its_own_blow() {
    let first_slot = |main_hand: u32, off_hand: Option<u32>| {
        let mut warden = Fighter::new(fresh("Redbrand Bandit", 1, 150), WARDEN);
        warden.hold(Some(main_hand), off_hand);
        let view = warden.zone.fight_view(1).unwrap();
        let slot = view.slots[0];
        let shown = (
            view.arms.shield,
            name(slot.ability),
            slot.empowered.map(name),
        );
        assert_eq!(warden.skeleton().parts.shield.is_some(), view.arms.shield);
        warden.fight(FightInput::Ability(0));
        warden.ticks(60);
        (shown, warden.used())
    };
    let shield = (true, "shield-bash", Some("shield-slam"));
    for (main_hand, own) in [
        (WORN_SHORTSWORD, ("pommel-strike", "pommel-smash")),
        (WORN_MACE, ("ram", "crushing-ram")),
        (WORN_DAGGER, ("gouge", "cripple")),
    ] {
        let (shown, used) = first_slot(main_hand, Some(WORN_BUCKLER));
        assert_eq!(shown, shield, "item {main_hand} with the buckler");
        assert!(used.contains(&"shield-bash"), "{used:?}");
        let (shown, used) = first_slot(main_hand, None);
        assert_eq!(shown, (false, own.0, Some(own.1)), "item {main_hand} alone");
        assert!(used.contains(&own.0), "{used:?}");
    }
    // The Redbrand Command Signet (17) is an off-hand item and no shield.
    let (shown, _) = first_slot(WORN_SHORTSWORD, Some(17));
    assert!(!shown.0, "the signet is carried, and is no shield");
    assert_eq!(shown.1, "pommel-strike");
}

/// Changing the equipped weapon in the middle of a move ends what the fighter did with the old
/// one (#1908): through the ordinary equip command the move in progress, the chain and the
/// recovery are gone, the fighter holds the new item's weapon, and its first move begins.
#[test]
fn equipping_another_weapon_mid_move_ends_what_the_fighter_did() {
    let mut warden = Fighter::new(fresh("Redbrand Bandit", 1, 600), WARDEN);
    warden.carry(WORN_MACE);
    warden.tap();
    warden.ticks(3);
    let before = warden.state().combat.fight.fighter;
    assert!(before.act.is_some() && before.recovery > 0 && before.chain == 1);
    warden.send(ZoneCommand::EquipItem { bag_slot: 0 });
    warden.tick();
    assert_eq!(warden.refusals(), []);
    assert_eq!(warden.arms(), arms("mace", true), "beside the buckler");
    let after = warden.state().combat.fight.fighter;
    assert_eq!(
        (
            after.act,
            after.chain,
            after.chain_window,
            after.recovery,
            after.lock
        ),
        (None, 0, 0, 0, 0)
    );
    // The mace's own first move begins at once.
    warden.fight(FightInput::Basic);
    warden.tick();
    assert_eq!(
        warden.act().map(|(named, _)| named),
        Some(MoveRef::Chain(0))
    );
    let mace = kit("mace", PlayerClass::Warden);
    assert_eq!(
        warden.zone.fight_tell(1).map(|tell| tell.arms),
        Some(mace.arms)
    );
    // An off-hand item changing does the same: taking the buckler off mid-move.
    warden.ticks(3);
    assert!(warden.act().is_some());
    warden.send(ZoneCommand::UnequipItem { equipment_slot: 1 });
    warden.tick();
    assert_eq!(warden.act(), None);
    assert_eq!(warden.arms(), arms("mace", false));
}

/// The owner's rule after the first integration (#1899) put new input rules over the old strike
/// code, so a fighter's body, hit and picture came from three sources: under the fresh rules the
/// fighter's `sim_fight::Fighter` is the one owner, and the adapter may reach only the zone's
/// shared services. Nothing in it may name the earlier strike, swing, guard, stance, combo, cast
/// or measured-pose code, so the two can never be married again without this test saying so.
#[test]
fn the_adapter_names_nothing_of_the_earlier_strike_code() {
    let source = concat!(
        include_str!("../../src/fight.rs"),
        include_str!("../../src/fight/exchange.rs"),
    );
    for earlier in [
        // The crate of the earlier combat rules, its traces, hurt tracks and strike tables.
        "sim_combat",
        "HurtTrack",
        "hurt_track",
        "action_track",
        "StrikeVariant",
        "StrikeRow",
        "PendingStrike",
        "MeleeState",
        "MeleeStance",
        "FamilyMelee",
        // The swing timer and queue, the strike in progress and their drivers.
        "swing_queued",
        "swing_aim",
        "swing_timer",
        "swing_coverage",
        "trace_coverage",
        "begin_strike",
        "advance_strike",
        "attack_unit",
        "strike_contact",
        "strike_sweep",
        "strike_victims",
        "player_swing",
        "directed_strike",
        "cleave_reaction",
        "lunge_velocity",
        "runs_forward",
        "roll_swing",
        "roll_blow",
        // Their modules and the player's state they own.
        "crate::melee",
        "crate::strike",
        "crate::swing",
        "crate::stance",
        "crate::guard",
        "crate::combo",
        "crate::cleave",
        "crate::flank",
        "crate::action",
        "crate::hurt_volume",
        ".melee.",
        ".guard",
        ".combo",
        ".stance",
        ".cast.",
        ".cast ",
        ".swing",
        // Cast times, the global cooldown and the old ability entry point.
        "global_cooldown",
        "use_ability",
        "CastState",
    ] {
        assert!(
            !source.contains(earlier),
            "src/fight.rs names `{earlier}`: the adapter reaches the earlier combat code"
        );
    }
}

#[test]
fn a_fresh_fight_raises_no_earlier_strike_event_and_leaves_the_earlier_state_at_rest() {
    let content = fresh("Redbrand Bandit", 1, 150);
    let mut warden = Fighter::new(Arc::clone(&content), WARDEN);
    let at_rest = |fighter: &Fighter, when: &str| {
        let combat = fighter.state().combat;
        assert!(
            !combat.swing_queued
                && combat.swing_aim.is_none()
                && combat.swing_timer == 0
                && combat.swing.is_none()
                && combat.melee == mmorpg_core::MeleeState::default()
                && combat.strike_recovery == 0
                && combat.combo.is_none()
                && combat.target.is_none()
                && combat.abilities.guard == mmorpg_core::GuardState::default()
                && combat.abilities.cast.is_none()
                && combat.abilities.global_cooldown == 0,
            "{when}: {combat:?}"
        );
    };
    let run = |fighter: &mut Fighter, ticks: u32, when: &str| {
        for _ in 0..ticks {
            fighter.tick();
            at_rest(fighter, when);
        }
    };
    // A full chain, a charged hit, a slot and a roll.
    warden.fight(FightInput::Basic);
    run(&mut warden, 110, "the chain");
    warden.fight(FightInput::BasicUp);
    warden.fight(FightInput::Hold);
    run(&mut warden, 40, "the charge");
    warden.fight(FightInput::Release);
    run(&mut warden, 60, "the charged hit");
    warden.fight(FightInput::Ability(0));
    run(&mut warden, 60, "the slot");
    warden.send(ZoneCommand::Roll);
    let mut rolled = false;
    for _ in 0..60 {
        run(&mut warden, 1, "the roll");
        rolled |= matches!(warden.state().combat.roll, Roll::Rolling { .. });
    }
    assert!(rolled, "the roll ran");
    assert!(
        warden.blows(ENEMY).len() >= 3,
        "the chain landed: {:?}",
        warden.blows(ENEMY)
    );
    assert!(!warden.used().is_empty(), "the slot was used");
    // Every command of the earlier combat is refused and starts nothing.
    let refusals = |fighter: &Fighter| {
        let codes = fighter.refusals();
        codes
            .iter()
            .filter(|&&code| code == ErrorCode::NotReady)
            .count()
    };
    let before = refusals(&warden);
    let facing = sandbox::START_FACING;
    let earlier = [
        ZoneCommand::Swing { facing, aim: None },
        ZoneCommand::UseAbility {
            ability: 1,
            target: None,
            facing: Some(facing),
        },
        ZoneCommand::Guard {
            lane: Some(mmorpg_core::StrikeHeight::Middle),
        },
        ZoneCommand::CancelCast,
        ZoneCommand::SelectTarget(Some(ENEMY)),
    ];
    let count = earlier.len();
    for command in earlier {
        warden.send(command);
    }
    run(&mut warden, 3, "the earlier commands");
    assert_eq!(refusals(&warden), before + count);
    for (tick, event) in &warden.events {
        let earlier = match *event {
            ZoneEvent::StrikeBegan { .. }
            | ZoneEvent::StrikeSwept { .. }
            | ZoneEvent::StrikeRewarded { .. }
            | ZoneEvent::SwingBegan { .. }
            | ZoneEvent::CastStarted { .. } => true,
            ZoneEvent::AttackPerformed { source, .. } | ZoneEvent::Miss { source, .. } => {
                source == EntityRef::Player(1)
            }
            _ => false,
        };
        assert!(!earlier, "tick {tick}: {event:?}");
    }
    // A saved world in which the earlier combat runs beside the fresh rules is refused.
    let mut saved = warden.zone.snapshot().unwrap();
    saved.players[0].combat.swing_timer = 5;
    assert!(ZoneSimulation::from_snapshot(saved, content).is_err());
}

#[test]
fn a_fresh_warden_has_no_melee_stance_standing_running_or_in_the_air() {
    // The earlier combat scaled a Warden's blows dealt and taken by a movement stance (#155) and
    // showed it; under the fresh rules the fighter's own moves answer its movement.
    let mut warden = Fighter::new(fresh("Redbrand Bandit", 1, 1_500), WARDEN);
    let stance = |fighter: &Fighter| fighter.zone.snapshot_for_player(1).unwrap().viewer.stance;
    assert_eq!(stance(&warden), None, "standing");
    let from = warden.state().position;
    warden.send(ZoneCommand::Move {
        forward: 1,
        strafe: 0,
        facing: sandbox::START_FACING,
    });
    for _ in 0..20 {
        warden.tick();
        assert_eq!(stance(&warden), None, "running");
    }
    assert!(
        distance(from, warden.state().position) > 100.0,
        "it ran: {:?}",
        warden.state().position
    );
    warden.send(ZoneCommand::Jump);
    let mut airborne = 0;
    for _ in 0..40 {
        warden.tick();
        airborne += u32::from(warden.state().combat.landing.airborne);
        assert_eq!(stance(&warden), None, "in the air and landing");
    }
    assert!(airborne > 5, "it jumped: {airborne} ticks in the air");
}

#[test]
fn a_hit_fills_a_faith_bar_by_its_share_alone() {
    // The earlier combat gave a Cleric faith for the damage it dealt (#303); under the fresh
    // rules every class bar is built by the hits' shares and nothing else.
    const CLERIC: u8 = 5;
    let first_hit = |class: u8| {
        let mut fighter = Fighter::new(fresh("Redbrand Bandit", 1, 150), class);
        // The same sword in both hands' place, whatever the class starts with.
        fighter.hold(Some(WORN_SHORTSWORD), None);
        fighter.set_bar(0);
        fighter.tap();
        fighter.ticks(40);
        assert_eq!(fighter.blows(ENEMY).len(), 1, "one cut lands");
        fighter.state().combat.abilities.resource
    };
    assert_eq!(first_hit(WARDEN), 6, "a Warden's rage");
    assert_eq!(first_hit(CLERIC), 6, "a Cleric's faith");
}

/// What a creature that fights as a foe (#1916) did to the fighter: the ticks it was hurt by
/// `unit`, and whether it ever heard of the earlier creature attack (a swing performed or a
/// beast's attack wound up).
fn foe_hits(fighter: &Fighter, unit: EntityRef) -> (Vec<u64>, bool) {
    let hurt = fighter
        .events
        .iter()
        .filter_map(|&(tick, ref event)| match *event {
            ZoneEvent::DamageTaken { source, amount, .. } if source == unit && amount > 0 => {
                Some(tick)
            }
            _ => None,
        })
        .collect();
    let earlier = fighter.events.iter().any(|(_, event)| {
        matches!(event,
            ZoneEvent::AttackPerformed { source, .. } | ZoneEvent::CreatureAttackBegan { source, .. }
                if *source == unit)
    });
    (hurt, earlier)
}

/// Runs `ticks` ticks of a foe's fight with the fighter standing still, checking every tick that
/// the creature holds none of the earlier attack's state, and gathers its skeleton.
fn watch_foe(fighter: &mut Fighter, ticks: u32) -> Vec<mmorpg_core::FoeSkeleton> {
    let mut seen = Vec::new();
    for _ in 0..ticks {
        fighter.tick();
        let state = fighter.zone.snapshot().unwrap();
        let creature = &state.creatures[0];
        assert!(
            creature.attack.is_none(),
            "a foe holds no beast's attack of the earlier rules: {:?}",
            creature.attack
        );
        if let Some((_, skeleton)) = fighter
            .zone
            .foe_skeletons()
            .into_iter()
            .find(|(id, _)| *id == CreatureId::new(1))
        {
            seen.push(skeleton);
        }
    }
    seen
}

#[test]
fn authored_creature_contacts_reach_a_fighter_on_their_contact_tick() {
    for name in ["Young Boar", "Brown Bear"] {
        let mut ranger = Fighter::new(fresh(name, 1, 500), RANGER);
        // The boar is neutral until the first arrow.
        ranger.fight(FightInput::Basic);
        ranger.tick();
        ranger.fight(FightInput::BasicUp);
        ranger.ticks(480);
        let (hurt, _) = foe_hits(&ranger, ENEMY);
        assert!(!hurt.is_empty(), "{name} did not connect");
        assert!(
            ranger.events.iter().any(|(tick, event)| {
                matches!(event, ZoneEvent::CreatureAttackBegan { source: ENEMY, contact, .. }
                    if tick + u64::from(*contact) == hurt[0])
            }),
            "{name} missed its announced contact tick"
        );
    }
}

#[test]
fn ordinary_humanoid_opponents_share_the_club_skeleton() {
    for name in [
        "Field Marauder",
        "Grave Robber",
        "Roadside Raider",
        "Redbrand Courier",
        "Redbrand Packbearer",
    ] {
        let mut warden = Fighter::new(fresh(name, 1, 600), WARDEN);
        let seen = watch_foe(&mut warden, 1);
        assert_eq!(seen.len(), 1, "{name}");
        assert_eq!(seen[0].foe, "bandit", "{name}");
        assert!(seen[0].weapon.is_some(), "{name}");
    }
}

#[test]
fn the_ogre_keeps_its_stomp_and_its_own_rigged_club_contact() {
    let mut fighter = Fighter::new(fresh("Hill Ogre", 1, 300), WARDEN);
    fighter.ticks(600);
    assert!(fighter.used().contains(&"stomp"));
    let (hurt, _) = foe_hits(&fighter, ENEMY);
    assert!(
        fighter.events.iter().any(|(tick, event)| match event {
            ZoneEvent::CreatureAttackBegan {
                source: ENEMY,
                contact,
                ..
            } => hurt.contains(&(tick + u64::from(*contact))),
            _ => false,
        }),
        "the measured ogre attack meets the fighter on its announced tick"
    );
}

#[test]
fn special_windups_and_melee_share_one_body() {
    for (opponent, key, distance) in [
        ("Redbrand Crossbowman", "crossbow-bolt", 650),
        ("Garrick Redbrand", "redbrand-whirl", 320),
        ("Redbrand Deserter", "overhead-smash", 160),
    ] {
        let mut fighter = Fighter::new(fresh(opponent, 1, distance), WARDEN);
        let mut tells = Vec::new();
        let released = |fighter: &Fighter| {
            fighter.events.iter().any(|(_, event)| match *event {
                ZoneEvent::AbilityUsed {
                    source: ENEMY,
                    ability,
                    ..
                } => name(ability) == key,
                _ => false,
            })
        };
        for _ in 0..600 {
            fighter.tick();
            let state = fighter.zone.snapshot().unwrap();
            let enemy = &state.creatures[0];
            assert!(enemy.attack.is_none());
            if enemy.abilities.cast.is_some() {
                assert!(state.foes.iter().all(|(_, state)| state.foe.act.is_none()));
                let local = &fighter.zone.foe_skeletons()[0].1;
                let view = fighter.zone.snapshot_for_player(1).unwrap();
                let projected = &view.foe_poses[0];
                assert_eq!(local.crossbow, key == "crossbow-bolt");
                assert_eq!(projected.crossbow(), local.crossbow);
                let (_, picture) = projected.skeleton(&view.entities).unwrap();
                for (a, b) in local
                    .weapon
                    .unwrap()
                    .into_iter()
                    .flatten()
                    .zip(picture.weapon.unwrap().into_iter().flatten())
                {
                    assert!((a - b).abs() < 2., "projected grip {a} versus {b}");
                }
                tells.push(local.weapon.unwrap());
            }
            if released(&fighter) {
                break;
            }
        }
        assert!(
            tells.windows(2).any(|lines| lines[0] != lines[1]),
            "{opponent} wound up"
        );
        assert!(released(&fighter), "{opponent} used {key}");
        assert!(!foe_hits(&fighter, ENEMY).1, "no instant melee");
    }
}

#[test]
fn a_bandit_closes_in_and_its_club_lands_where_its_line_passes_without_the_earlier_attack() {
    let mut warden = Fighter::new(fresh("Redbrand Bandit", 1, 600), WARDEN);
    let seen = watch_foe(&mut warden, 600);
    let (hurt, earlier) = foe_hits(&warden, ENEMY);
    assert!(!earlier, "the earlier creature attack never ran");
    assert!(!hurt.is_empty(), "the club landed");
    let skeleton = seen.last().expect("the bandit is drawn from its skeleton");
    assert_eq!(skeleton.foe, "bandit");
    assert_eq!(skeleton.capsules.len(), 10, "the fighter's skeleton");
    assert!(skeleton.weapon.is_some(), "it holds its club");
    assert!(
        seen.iter().any(|skeleton| !skeleton.swept.is_empty()),
        "its cut swept its club's line"
    );
    // A blow lands only within the swing's cut, a whole swing apart at least.
    let swing = 102_u64;
    assert!(
        hurt.windows(2).all(|pair| pair[1] - pair[0] >= swing),
        "one blow a swing: {hurt:?}"
    );
}

#[test]
fn a_brute_shows_its_ring_before_the_heavy_smash_lands() {
    let mut warden = Fighter::new(fresh("Redbrand Brute", 1, 600), WARDEN);
    let seen = watch_foe(&mut warden, 1_800);
    let (hurt, earlier) = foe_hits(&warden, ENEMY);
    assert!(!earlier, "the earlier creature attack never ran");
    assert!(!hurt.is_empty(), "the brute's blows landed");
    assert!(
        seen.iter().all(|skeleton| skeleton.foe == "brute"),
        "a brute's skeleton"
    );
    let rings: Vec<_> = seen.iter().filter_map(|skeleton| skeleton.ring).collect();
    assert!(!rings.is_empty(), "a heavy smash showed its ring");
    assert!(
        rings.iter().all(|ring| (ring.radius - 320.0).abs() < 1e-3),
        "the ring is the data's 3.2 m"
    );
    assert!(
        rings.windows(2).any(|pair| pair[1].fill > pair[0].fill),
        "the ring fills as the smash winds up"
    );
}

#[test]
fn a_wolf_crouches_then_lunges_and_bites_with_its_head() {
    let mut warden = Fighter::new(fresh("Timber Wolf", 1, 600), WARDEN);
    let seen = watch_foe(&mut warden, 600);
    let (hurt, earlier) = foe_hits(&warden, ENEMY);
    assert!(!earlier, "the earlier creature attack never ran");
    assert!(!hurt.is_empty(), "the bite landed");
    let skeleton = seen.first().expect("the wolf is drawn from its capsules");
    assert_eq!(skeleton.foe, "wolf");
    assert_eq!(
        skeleton.capsules.len(),
        8,
        "body, neck and head, four legs, tail"
    );
    assert!(skeleton.weapon.is_none());
    // The crouch lowers its body before the lunge throws its head forward.
    let body_height = |skeleton: &mmorpg_core::FoeSkeleton| skeleton.capsules[0].b[1];
    let lowest = seen.iter().map(body_height).fold(f32::INFINITY, f32::min);
    assert!(
        lowest < body_height(skeleton) - 10.0,
        "it crouched: {lowest} against {}",
        body_height(skeleton)
    );
}

#[test]
fn a_foe_mid_attack_continues_exactly_from_its_canonical_snapshot() {
    let content = fresh("Redbrand Brute", 1, 400);
    let mut warden = Fighter::new(Arc::clone(&content), WARDEN);
    // Into the brute's first attack.
    let mut ticks = 0;
    while warden.zone.snapshot().unwrap().foes.is_empty()
        || warden.zone.snapshot().unwrap().foes[0].1.foe.act.is_none()
    {
        warden.tick();
        ticks += 1;
        assert!(ticks < 900, "the brute attacks");
    }
    warden.ticks(20);
    let state = warden.zone.snapshot().unwrap();
    assert!(state.foes[0].1.foe.act.is_some(), "mid-attack");
    let mut restored = ZoneSimulation::from_snapshot(state, Arc::clone(&content)).unwrap();
    for _ in 0..200 {
        warden.zone.advance_tick().unwrap();
        restored.advance_tick().unwrap();
        assert_eq!(warden.zone.foe_skeletons(), restored.foe_skeletons());
    }
    assert_eq!(
        warden.zone.snapshot().unwrap(),
        restored.snapshot().unwrap(),
        "the replay ran alike"
    );
}

#[test]
fn a_foes_step_and_lunge_stop_at_the_body_they_meet() {
    for name in ["Timber Wolf", "Redbrand Bandit", "Redbrand Brute"] {
        let mut warden = Fighter::new(fresh(name, 1, 400), WARDEN);
        let mut nearest = f32::INFINITY;
        for _ in 0..900 {
            warden.tick();
            let state = warden.zone.snapshot().unwrap();
            let (foe, player) = (state.creatures[0].position, state.players[0].position);
            // The foe came from the north (-Z) and stays there: it never passes through.
            assert!(
                foe[2] < player[2],
                "{name} passed through the fighter: {foe:?} {player:?}"
            );
            nearest =
                nearest.min(((foe[0] - player[0]).powi(2) + (foe[2] - player[2]).powi(2)).sqrt());
        }
        assert!(nearest >= 50.0, "{name} came {nearest} units near");
        assert!(
            !foe_hits(&warden, ENEMY).0.is_empty(),
            "{name} still lands its blows"
        );
    }
}

#[test]
fn a_new_rangers_rapid_fire_survives_recovery_and_character_admission() {
    use mmorpg_core::{CharacterId, ClassChoice, Sex, ZoneId};
    use mmorpg_greyhaven::greyhaven_vale;

    let content = greyhaven_vale::content();
    let new_zone = || ZoneSimulation::with_content(ZoneId::new(1), Arc::clone(&content)).unwrap();
    let mut zone = new_zone();
    zone.create_character(
        1,
        ClassChoice {
            class: PlayerClass::Ranger,
            sex: Sex::Female,
        },
    )
    .unwrap();
    let rapid = zone.fight_view(1).unwrap().slots[3];
    zone.apply_command(
        1,
        1,
        ZoneCommand::Fight {
            input: FightInput::Ability(3),
            aim: level(),
        },
    )
    .unwrap();
    for _ in 0..45 {
        zone.advance_tick().unwrap();
    }
    let snapshot = zone.snapshot().unwrap();
    let cooldowns = &snapshot.players[0].combat.abilities.cooldowns;
    assert_eq!(cooldowns.len(), 1);
    assert_eq!(cooldowns[0].ability, rapid.ability);
    assert!(cooldowns[0].remaining > 0);
    let remaining = cooldowns[0].remaining;
    let restored = ZoneSimulation::from_snapshot(snapshot, Arc::clone(&content)).unwrap();
    let mut record = restored
        .capture_character(1, CharacterId::new("rapid-fire").unwrap())
        .unwrap();
    let mut admitted = new_zone();
    admitted.admit_character(1, &record).unwrap();
    assert_eq!(admitted.fight_view(1).unwrap().slots[3].cooldown, remaining);
    record.cooldowns[0].remaining = rapid.cooldown_total + 1;
    assert!(new_zone().admit_character(1, &record).is_err());
    record.cooldowns[0].remaining = 1;
    record.cooldowns[0].ability = kit("wand", PlayerClass::Arcanist)
        .ability(MoveRef::Slot {
            slot: 3,
            empowered: false,
        })
        .unwrap();
    assert!(new_zone().admit_character(1, &record).is_err());
}

#[test]
fn a_burst_on_the_ground_strikes_the_bodies_around_it() {
    // The placed Flamestrike's ring at the enemy's feet, and Fire Blast aimed at the ground short of it.
    for (slot, short, ability) in [(2, 0.0, "flamestrike"), (1, 150.0, "fire-blast")] {
        let mut mage = Fighter::new(
            fresh("Redbrand Brute", 1, 600),
            PlayerClass::Arcanist.code(),
        );
        let state = mage.zone.snapshot().unwrap();
        let (own, foe) = (state.players[0].position, state.creatures[0].position);
        let aim = mage
            .zone
            .fight_reticle(1, [own[0], 300.0, own[2]], [foe[0], 0.0, foe[2] + short])
            .expect("an aim at the ground");
        mage.fight_along(FightInput::Ability(slot), aim);
        mage.ticks(30);
        assert_eq!(mage.used(), [ability]);
        assert_eq!(mage.blows(ENEMY).len(), 1, "{ability}");
    }
}
