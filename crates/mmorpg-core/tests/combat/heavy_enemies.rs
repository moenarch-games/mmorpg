//! A foe that shrugs off light hits (#2115, Atlas 5.2.i2115): the first blows of a chain and the
//! running, backing and airborne moves leave the Redbrand Brute its attack and its place; a
//! finisher, a charged attack and a class ability end it as they end anybody's.
use std::sync::Arc;

use crate::support::classes;
use mmorpg_core::sim_fight::{MoveRef, foe::Way};
use mmorpg_core::{
    CreatureId, EntityRef, Equipment, FightAim, FightInput, HitReaction, ItemId, ZoneCommand,
    ZoneEvent, ZoneSimulation,
};
use mmorpg_greyhaven::sandbox;

const FOE: EntityRef = EntityRef::Creature(CreatureId::new(1));
const BRUTE: &str = "Redbrand Brute";
const BANDIT: &str = "Redbrand Bandit";

/// What a fighter holds: the main hand's item and the off hand's.
type Hands = (u32, Option<u32>);
const GREATSWORD: Hands = (35, None);
const SPEAR: Hands = (23, None);
const SWORD_AND_BUCKLER: Hands = (62, Some(66));
const WAND: Hands = (4, None);

/// One move of the fighter.
#[derive(Clone, Copy, Debug)]
enum Does {
    /// The chain's move at this step.
    Chain(u8),
    Running,
    Backing,
    Airborne,
    Charged,
    /// The first class ability.
    Ability,
}

/// One tick as the zone left it.
#[derive(Clone, Copy, Debug)]
struct Seen {
    /// The foe's attack in progress: which, and the tick it is at.
    act: Option<(u8, u16)>,
    /// A blow of the fighter reached the foe this tick.
    touched: bool,
    /// Ticks left of its flinch.
    flinch: u8,
    reaction: Option<HitReaction>,
    /// The foe took health from the fighter this tick.
    struck_back: bool,
}

/// What a blow that met the foe in its wind-up did.
#[derive(Clone, Copy, Debug)]
struct Met {
    /// The attack ran on, tick by tick, to the end of its cut.
    kept: bool,
    /// That attack hurt the fighter.
    landed: bool,
    flinching: bool,
    reaction: Option<HitReaction>,
}

struct Fight {
    zone: ZoneSimulation,
    sequence: u32,
    seen: Vec<Seen>,
    /// The move asked for is the one that began.
    began: bool,
}

impl Fight {
    /// A level 6 Warden holding `hands`, `foe` standing `distance` before it and about to attack.
    fn new(foe: &str, hands: Hands, (distance, seed): (u16, u64)) -> Self {
        let (template, _, [low, high]) = sandbox::opponent_templates()
            .into_iter()
            .find(|(_, other, _)| other == foe)
            .expect("a Greyhaven creature");
        let opponents = [sandbox::Opponent {
            template,
            level: 5_u8.clamp(low, high),
            count: 1,
            distance,
            bearing: 0,
        }];
        let content = sandbox::content_with(&opponents, true).unwrap();
        let mut zone = ZoneSimulation::with_world_seed(sandbox::ZONE_ID, content, seed).unwrap();
        zone.add_player(1).unwrap();
        let mut zone = classes::at_level(zone, 1, 6);
        let warden = ZoneCommand::ChooseClass { class: 0, sex: 0 };
        zone.apply_command(1, 1, warden).unwrap();
        zone.advance_tick().unwrap();
        let mut fight = Self {
            zone,
            sequence: 1,
            seen: Vec::new(),
            began: true,
        };
        fight.edit(|state| {
            let [x, z] = sandbox::START;
            let player = &mut state.players[0];
            player.position = [x as f32, 90.0, z as f32];
            player.facing = sandbox::START_FACING;
            player.combat.abilities.resource = 100;
            let mut slots = *player.equipment.slots();
            slots[0] = Some(ItemId::new(hands.0));
            slots[1] = hands.1.map(ItemId::new);
            player.equipment = Equipment::from_slots(slots).unwrap();
            state.creatures[0].swing_timer = 90;
        });
        fight
    }

    fn edit(&mut self, change: impl FnOnce(&mut mmorpg_core::CanonicalZoneSnapshot)) {
        let mut state = self.zone.snapshot().unwrap();
        change(&mut state);
        self.zone = ZoneSimulation::from_snapshot(state, Arc::clone(self.zone.content())).unwrap();
    }

    fn send(&mut self, command: ZoneCommand) {
        self.sequence += 1;
        self.zone.apply_command(1, self.sequence, command).unwrap();
    }

    fn walk(&mut self, forward: i8) {
        self.send(ZoneCommand::Move {
            forward,
            strafe: 0,
            facing: sandbox::START_FACING,
        });
    }

    fn press(&mut self, input: FightInput) {
        let aim = FightAim {
            yaw: sandbox::START_FACING,
            pitch: 0,
        };
        self.send(ZoneCommand::Fight { input, aim });
    }

    /// The basic input pressed and let go, which begins `mv`.
    fn tap(&mut self, mv: MoveRef) {
        self.press(FightInput::Basic);
        self.press(FightInput::BasicUp);
        self.tick();
        let act = self.zone.snapshot().unwrap().players[0]
            .combat
            .fight
            .fighter
            .act;
        self.began = act.is_some_and(|act| act.mv == mv);
    }

    fn fighter(&mut self, change: impl FnOnce(&mut mmorpg_core::sim_fight::Fighter)) {
        self.edit(|state| change(&mut state.players[0].combat.fight.fighter));
    }

    fn does(&mut self, what: Does) {
        match what {
            Does::Chain(step) => {
                self.fighter(|fighter| {
                    fighter.chain = step;
                    fighter.chain_window = 30;
                });
                self.tap(MoveRef::Chain(step));
            }
            // Under way long enough for the move of that way to begin.
            Does::Running => {
                self.fighter(|fighter| fighter.run_ticks = 60);
                self.walk(1);
                self.tap(MoveRef::Running);
                self.walk(0);
            }
            Does::Backing => {
                self.fighter(|fighter| fighter.back_ticks = 60);
                self.walk(-1);
                self.tap(MoveRef::Backing);
                self.walk(0);
            }
            Does::Airborne => {
                self.walk(1);
                self.send(ZoneCommand::Jump);
                self.ticks(8);
                self.tap(MoveRef::Airborne);
                self.walk(0);
            }
            Does::Charged => {
                self.press(FightInput::Hold);
                self.ticks(40);
                self.press(FightInput::Release);
                self.tick();
            }
            Does::Ability => {
                self.press(FightInput::Ability(0));
                self.tick();
            }
        }
    }

    fn tick(&mut self) {
        self.zone.advance_tick().unwrap();
        let state = self.zone.snapshot().unwrap();
        let foe = state
            .foes
            .iter()
            .find(|(id, _)| EntityRef::Creature(*id) == FOE)
            .map(|(_, state)| state.foe);
        let stunned = !state.creatures[0].abilities.auras.is_empty();
        // A flinch counts down, so one longer than the last tick's is new.
        let flinch = foe.map_or(0, |foe| foe.flinch);
        let flinched = flinch > self.seen.last().map_or(0, |seen| seen.flinch);
        self.seen.push(Seen {
            act: foe
                .and_then(|foe| foe.act)
                .map(|act| (act.attack, act.tick)),
            touched: flinched || stunned || !self.zone.fight_hits(1).is_empty(),
            flinch,
            reaction: self.zone.reaction(FOE).map(|state| state.reaction),
            struck_back: self
                .zone
                .snapshot_for_player(1)
                .unwrap()
                .events
                .iter()
                .any(|event| {
                    matches!(event, ZoneEvent::DamageTaken { source, amount, .. }
                        if *source == FOE && *amount > 0)
                }),
        });
    }

    fn ticks(&mut self, count: usize) {
        for _ in 0..count {
            self.tick();
        }
    }
}

/// `foe` winds up its first attack and the fighter's move reaches it before the club cuts: the
/// fighter begins at each tick in turn until it does.
fn meets(foe: &str, hands: Hands, what: Does) -> Met {
    let rules = mmorpg_core::fight_rules();
    let kind = rules.foe(if foe == BRUTE { "brute" } else { "bandit" });
    let kind = kind.expect("a foe of the data");
    // The seed picks the first attack: a swing, or the brute's longer smash.
    let places = [180, 130]
        .into_iter()
        .flat_map(|far| (1..=4).map(move |seed| (far, seed)));
    let tries = places.flat_map(|place| (0..160).step_by(2).map(move |wait| (place, wait)));
    for (place, wait) in tries {
        let mut fight = Fight::new(foe, hands, place);
        fight.ticks(wait);
        fight.does(what);
        if !fight.began {
            // The foe's own blow was in the way.
            continue;
        }
        fight.ticks(160);
        let Some(at) = fight.seen.iter().position(|seen| seen.touched) else {
            continue;
        };
        // A shot lands before the foe's own tick and a blade after it.
        let Some((attack, tick)) = at.checked_sub(1).and_then(|last| fight.seen[last].act) else {
            continue;
        };
        let Way::Motion(motion) = &kind.attack(attack).unwrap().way else {
            panic!("a humanoid's attack is a motion");
        };
        let cut = motion.cut.expect("an attack cuts");
        if tick < 4 || tick + 4 > cut.from {
            continue;
        }
        let rest = &fight.seen[at..at + usize::from(cut.to - tick)];
        return Met {
            kept: rest
                .iter()
                .zip(tick + 1..)
                .all(|(seen, tick)| seen.act == Some((attack, tick))),
            landed: rest.iter().any(|seen| seen.struck_back),
            flinching: fight.seen[at].flinch > 0,
            reaction: fight.seen[at].reaction,
        };
    }
    panic!("no tick to begin at brings {hands:?} {what:?} to a {foe} winding up");
}

fn interrupts(reaction: Option<HitReaction>) -> bool {
    matches!(
        reaction,
        Some(HitReaction::Stagger | HitReaction::Knockback)
    )
}

#[test]
fn a_brute_keeps_and_lands_its_attack_through_the_first_blows_of_a_chain() {
    for (hands, step) in [(GREATSWORD, 0), (GREATSWORD, 1), (SPEAR, 1)] {
        let met = meets(BRUTE, hands, Does::Chain(step));
        assert!(met.kept && met.landed, "{hands:?} blow {step}: {met:?}");
        assert!(met.flinching, "it shows the hit: {met:?}");
        assert!(!interrupts(met.reaction), "{met:?}");
    }
}

#[test]
fn a_brute_keeps_its_attack_through_running_backing_and_airborne_moves() {
    for (hands, what) in [
        (GREATSWORD, Does::Running),
        (GREATSWORD, Does::Airborne),
        // A weapon that shoots: its bolts throw by the ability they carry.
        (WAND, Does::Backing),
        (WAND, Does::Airborne),
    ] {
        let met = meets(BRUTE, hands, what);
        assert!(met.kept, "{hands:?} {what:?}: {met:?}");
        assert!(met.flinching, "{hands:?} {what:?} shows: {met:?}");
        assert!(!interrupts(met.reaction), "{hands:?} {what:?}: {met:?}");
    }
}

#[test]
fn a_finisher_a_charged_attack_and_an_ability_still_end_a_brutes_attack() {
    for (hands, what) in [
        (GREATSWORD, Does::Chain(2)),
        (SWORD_AND_BUCKLER, Does::Chain(2)),
        (WAND, Does::Chain(2)),
        (GREATSWORD, Does::Charged),
        (SWORD_AND_BUCKLER, Does::Ability),
    ] {
        let met = meets(BRUTE, hands, what);
        assert!(!met.kept && !met.landed, "{hands:?} {what:?}: {met:?}");
        assert!(interrupts(met.reaction), "{hands:?} {what:?}: {met:?}");
    }
}

#[test]
fn a_bandit_loses_its_attack_to_an_ordinary_blow_as_before() {
    for (hands, what) in [
        (GREATSWORD, Does::Chain(0)),
        (SPEAR, Does::Chain(1)),
        (WAND, Does::Backing),
    ] {
        let met = meets(BANDIT, hands, what);
        assert!(!met.kept && !met.landed, "{hands:?} {what:?}: {met:?}");
        assert!(interrupts(met.reaction), "{hands:?} {what:?}: {met:?}");
    }
}
