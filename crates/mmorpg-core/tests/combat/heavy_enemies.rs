//! A foe that shrugs off light hits (#2115, Atlas 5.2.i2115): the first blows of a chain and the
//! running, backing and airborne moves leave the Redbrand Brute its attack and its place; a
//! charged attack and a class ability end it as they end anybody's. So does a finisher, but not
//! again before the Brute has carried an attack through (#2145, Atlas 5.2.i2145).
use std::sync::Arc;

use crate::support::classes;
use mmorpg_core::sim_fight::{MoveRef, foe::Way};
use mmorpg_core::{
    CanonicalZoneSnapshot, CreatureAi, CreatureId, EntityRef, Equipment, FightAim, FightInput,
    HitReaction, ItemId, ZoneCommand, ZoneEvent, ZoneSimulation,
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
    /// The health the fighter took from the foe this tick.
    dealt: u32,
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
    /// The health it cost the foe.
    dealt: u32,
}

/// What the foe went through before the two face each other.
#[derive(Clone, Copy, Debug)]
enum Before {
    /// The move staggers or throws it while it waits.
    Interrupted(Does),
    /// It begins an attack and the move ends it before its cut is over.
    CutShort(Does),
    /// It carries an attack through, and the fighter stands in its way or does not.
    Attacks { hits: bool },
    /// It gives up and is back at its place.
    GoesHome,
}

struct Fight {
    /// The zone as the two first faced each other.
    stage: CanonicalZoneSnapshot,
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
            stage: zone.snapshot().unwrap(),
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
        fight.stage = fight.zone.snapshot().unwrap();
        fight
    }

    /// The same fight, its zone restored from a snapshot.
    fn restored(&self) -> Self {
        let state = self.zone.snapshot().unwrap();
        Self {
            stage: self.stage.clone(),
            zone: ZoneSimulation::from_snapshot(state, Arc::clone(self.zone.content())).unwrap(),
            sequence: self.sequence,
            seen: self.seen.clone(),
            began: self.began,
        }
    }

    /// The two face each other as at first, whole and rested, with what the foe itself keeps.
    fn face_off(&mut self) {
        let stage = self.stage.clone();
        self.edit(|state| {
            let (player, first) = (&mut state.players[0], &stage.players[0]);
            player.position = first.position;
            player.velocity = first.velocity;
            player.facing = first.facing;
            player.combat.health = first.combat.health;
            player.combat.abilities = first.combat.abilities.clone();
            player.combat.fight = first.combat.fight.clone();
            let (foe, first) = (&mut state.creatures[0], &stage.creatures[0]);
            foe.position = first.position;
            foe.velocity = first.velocity;
            foe.facing = first.facing;
            foe.health = first.health;
            foe.swing_timer = first.swing_timer;
            foe.abilities = first.abilities.clone();
        });
        self.seen.clear();
    }

    fn wait_for_attack(&mut self) {
        self.edit(|state| state.creatures[0].swing_timer = 1);
        while self.seen.last().is_none_or(|seen| seen.act.is_none()) {
            assert!(self.seen.len() < 300, "it attacks");
            self.tick();
        }
    }

    /// The foe goes through `before`, and the two face each other again. `false` if the fighter's
    /// move did not reach it as meant.
    fn goes_through(&mut self, before: Before) -> bool {
        let interrupted = |fight: &Self| fight.seen.iter().any(|seen| interrupts(seen.reaction));
        let done = match before {
            Before::Interrupted(what) => {
                self.edit(|state| state.creatures[0].swing_timer = 600);
                self.does(what);
                self.ticks(200);
                interrupted(self)
            }
            Before::CutShort(what) => {
                self.wait_for_attack();
                self.ticks(4);
                self.does(what);
                self.edit(|state| state.creatures[0].swing_timer = 600);
                self.ticks(200);
                // Its swing, the shorter of the two attacks, cuts from its 57th tick on.
                let attack = self.seen.iter().rev().find_map(|seen| seen.act).unwrap();
                interrupted(self) && attack.1 < 57
            }
            Before::Attacks { hits } => {
                self.wait_for_attack();
                if !hits {
                    let away =
                        mmorpg_core::trig::point_along(sandbox::START, sandbox::START_FACING, -900);
                    self.edit(|state| {
                        state.players[0].position = [away[0] as f32, 90.0, away[1] as f32];
                    });
                }
                while self.seen.last().unwrap().act.is_some() {
                    self.tick();
                }
                assert_eq!(self.seen.iter().any(|seen| seen.struck_back), hits);
                true
            }
            // The fighter is off its threat table and far away, so it gives up.
            Before::GoesHome => {
                let ai = |fight: &Self| fight.zone.snapshot().unwrap().creatures[0].ai;
                assert_eq!(ai(self), CreatureAi::Engaged);
                self.edit(|state| {
                    state.creatures[0].threat.clear();
                    state.players[0].position = [3_500.0, 90.0, -3_500.0];
                });
                while !matches!(ai(self), CreatureAi::Idle { .. }) {
                    assert!(self.seen.len() < 300, "it is home");
                    self.tick();
                }
                assert!(self.seen.iter().all(|seen| seen.act.is_none()));
                true
            }
        };
        self.face_off();
        done
    }

    fn edit(&mut self, change: impl FnOnce(&mut CanonicalZoneSnapshot)) {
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
            dealt: self.zone.fight_hits(1).iter().map(|hit| hit.amount).sum(),
        });
    }

    fn ticks(&mut self, count: usize) {
        for _ in 0..count {
            self.tick();
        }
    }
}

/// `foe` winds up its first attack and the fighter's move reaches it before the club cuts.
fn meets(foe: &str, hands: Hands, what: Does) -> Met {
    meets_after(foe, hands, &[], what)
}

/// `foe` went through each of `before`, then winds up an attack, and the fighter's move reaches it
/// before the club cuts: the fighter begins at each tick in turn until it does.
fn meets_after(foe: &str, hands: Hands, before: &[Before], what: Does) -> Met {
    let rules = mmorpg_core::fight_rules();
    let kind = rules.foe(if foe == BRUTE { "brute" } else { "bandit" });
    let kind = kind.expect("a foe of the data");
    // The seed picks the first attack: a swing, or the brute's longer smash.
    let places = [180, 130]
        .into_iter()
        .flat_map(|far| (1..=4).map(move |seed| (far, seed)));
    let ready = places.filter_map(|place| {
        let mut fight = Fight::new(foe, hands, place);
        before
            .iter()
            .all(|&before| fight.goes_through(before))
            .then_some(fight)
    });
    let tries = ready.flat_map(|fight| {
        (0..160)
            .step_by(2)
            .map(move |wait| (fight.restored(), wait))
    });
    for (mut fight, wait) in tries {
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
            dealt: fight.seen[at].dealt,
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

/// Heavy foes finish an attack between two finishers (#2145, Atlas 5.2.i2145).
#[test]
fn a_brute_interrupted_once_keeps_and_lands_its_next_attack_through_a_finisher() {
    let finisher = Does::Chain(2);
    for (hands, by) in [
        (GREATSWORD, finisher),
        (SWORD_AND_BUCKLER, finisher),
        // Its finisher throws by the ability it looses.
        (WAND, finisher),
        // Whatever interrupted it counts, not a finisher alone.
        (GREATSWORD, Does::Charged),
        (SWORD_AND_BUCKLER, Does::Ability),
    ] {
        let met = meets_after(BRUTE, hands, &[Before::Interrupted(by)], finisher);
        assert!(met.kept, "{hands:?} after {by:?}: {met:?}");
        // The wand's bolt meets it before it came within reach.
        assert!(met.landed || hands == WAND, "{hands:?}: {met:?}");
        assert!(met.flinching && met.dealt > 0, "{hands:?}: {met:?}");
        assert!(!interrupts(met.reaction), "{hands:?}: {met:?}");
    }
}

#[test]
fn a_finisher_works_again_once_the_brute_carried_an_attack_through() {
    let interrupted = Before::Interrupted(Does::Chain(2));
    for before in [
        Before::Attacks { hits: true },
        // A miss counts as well.
        Before::Attacks { hits: false },
        Before::GoesHome,
    ] {
        let met = meets_after(BRUTE, GREATSWORD, &[interrupted, before], Does::Chain(2));
        assert!(!met.kept && !met.landed, "{before:?}: {met:?}");
        assert!(interrupts(met.reaction), "{before:?}: {met:?}");
    }
}

#[test]
fn a_charged_attack_and_an_ability_end_a_brutes_attack_even_right_after_an_interruption() {
    let interrupted = Before::Interrupted(Does::Chain(2));
    for (hands, what) in [
        (GREATSWORD, Does::Charged),
        (SWORD_AND_BUCKLER, Does::Ability),
    ] {
        let met = meets_after(BRUTE, hands, &[interrupted], what);
        assert!(!met.kept && !met.landed, "{hands:?} {what:?}: {met:?}");
        assert!(interrupts(met.reaction), "{hands:?} {what:?}: {met:?}");
    }
    // The attack they end was not carried through.
    let before = [interrupted, Before::CutShort(Does::Ability)];
    let met = meets_after(BRUTE, SWORD_AND_BUCKLER, &before, Does::Chain(2));
    assert!(met.kept && !interrupts(met.reaction), "{met:?}");
}

#[test]
fn a_brute_interrupted_before_a_snapshot_goes_on_from_it_exactly() {
    let play = |restored: bool| {
        let mut fight = Fight::new(BRUTE, GREATSWORD, (180, 1));
        assert!(fight.goes_through(Before::Interrupted(Does::Chain(2))));
        fight.ticks(20);
        if restored {
            fight = fight.restored();
        }
        fight.does(Does::Chain(2));
        let after: Vec<_> = (0..240)
            .map(|_| {
                fight.tick();
                fight.zone.snapshot().unwrap()
            })
            .collect();
        (fight.seen, after)
    };
    let (seen, unbroken) = play(false);
    assert!(seen.iter().any(|seen| seen.touched));
    assert!(!seen.iter().any(|seen| interrupts(seen.reaction)));
    assert!(unbroken == play(true).1);
}

#[test]
fn a_bandit_loses_its_attack_to_every_finisher() {
    let before = [Before::Interrupted(Does::Chain(2))];
    let met = meets_after(BANDIT, GREATSWORD, &before, Does::Chain(2));
    assert!(!met.kept && !met.landed, "{met:?}");
    assert!(interrupts(met.reaction), "{met:?}");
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
