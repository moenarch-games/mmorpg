//! The fresh fighting rules (#1896, #1897): no enemy selection, weapon moves, build and spend,
//! the opening.
use crate::support;

use std::sync::Arc;

use mmorpg_core::{
    AbilityId, CreatureId, EntityRef, ErrorCode, FightAim, FightInput, ZoneCommand, ZoneContent,
    ZoneEvent, ZoneId, ZoneSimulation,
};
use support::arena::{self, NORTHWARD, WOLF};
use support::classes;

const WARDEN: u8 = 0;
const RANGER: u8 = 1;
const ARCANIST: u8 = 2;
const WOLF_ONE: EntityRef = EntityRef::Creature(CreatureId::new(1));
const LEVEL: AimAt = AimAt { yaw: NORTHWARD };

#[derive(Clone, Copy)]
struct AimAt {
    yaw: u16,
}

impl AimAt {
    fn aim(self) -> FightAim {
        FightAim {
            yaw: self.yaw,
            pitch: 0,
        }
    }
}

/// Where the fighter stands: west of the arena's player spawn slots, which no unit may stand on.
const WEST: i32 = -2_000;

/// An arena played by the fresh rules, with `wolves` standing at these offsets from the fighter
/// (east, north).
fn fresh(wolves: &[[i32; 2]]) -> Arc<ZoneContent> {
    let spawns = wolves
        .iter()
        .zip(1..)
        .map(|(&[east, north], id)| arena::spawn(id, WOLF, [WEST + east, north]))
        .collect();
    let content = classes::arena(vec![arena::wolf(2_000, [1, 1])], spawns);
    Arc::new(Arc::unwrap_or_clone(content).with_fight_rules(mmorpg_core::fight_rules()))
}

struct Fighter {
    zone: ZoneSimulation,
    sequence: u32,
    events: Vec<ZoneEvent>,
}

impl Fighter {
    fn new(content: Arc<ZoneContent>, class: u8) -> Self {
        let mut zone = ZoneSimulation::with_content(ZoneId::new(9), content).unwrap();
        zone.add_player(1).unwrap();
        let zone = classes::at_level(zone, 1, 6);
        let mut state = zone.snapshot().unwrap();
        state.players[0].position = [WEST as f32, 90.0, 0.0];
        let zone = ZoneSimulation::from_snapshot(state, Arc::clone(zone.content())).unwrap();
        let mut fighter = Self {
            zone,
            sequence: 0,
            events: Vec::new(),
        };
        fighter.send(ZoneCommand::ChooseClass { class, sex: 0 });
        fighter.send(arena::stand(NORTHWARD));
        fighter.tick();
        fighter
    }

    fn send(&mut self, command: ZoneCommand) {
        self.sequence += 1;
        self.zone.apply_command(1, self.sequence, command).unwrap();
    }

    fn fight(&mut self, input: FightInput) {
        self.send(ZoneCommand::Fight {
            input,
            aim: LEVEL.aim(),
        });
    }

    fn tick(&mut self) {
        self.zone.advance_tick().unwrap();
        let events = self.zone.snapshot_for_player(1).unwrap().events;
        self.events.extend(events);
    }

    fn ticks(&mut self, count: u32) {
        for _ in 0..count {
            self.tick();
        }
    }

    fn used(&self) -> Vec<&'static str> {
        self.events
            .iter()
            .filter_map(|event| match *event {
                ZoneEvent::AbilityUsed { ability, .. } => Some(name(ability)),
                _ => None,
            })
            .collect()
    }

    fn damage_to(&self, unit: EntityRef) -> u32 {
        self.events
            .iter()
            .filter_map(|event| match *event {
                ZoneEvent::DamageDealt { target, amount, .. } if target == unit => {
                    Some(u32::from(amount))
                }
                _ => None,
            })
            .sum()
    }

    fn refused(&self, code: ErrorCode) -> bool {
        self.events.iter().any(
            |event| matches!(*event, ZoneEvent::Error { code: refused, .. } if refused == code),
        )
    }

    fn view(&self) -> mmorpg_core::FightView {
        self.zone
            .fight_view(1)
            .expect("a fighter under the fresh rules")
    }

    /// Empties the class bar, so what hits give it shows.
    fn drain(&mut self) {
        let mut state = self.zone.snapshot().unwrap();
        state.players[0].combat.abilities.resource = 0;
        self.zone = ZoneSimulation::from_snapshot(state, Arc::clone(self.zone.content())).unwrap();
    }
}

fn name(ability: AbilityId) -> &'static str {
    mmorpg_core::ABILITY_CATALOG
        .key(ability)
        .expect("a catalog ability")
}

#[test]
fn a_bow_looses_its_chain_at_an_unselected_wolf_and_fills_the_bar() {
    let mut ranger = Fighter::new(fresh(&[[0, 1_500]]), RANGER);
    ranger.drain();
    assert!(ranger.view().ranged);
    assert_eq!(ranger.view().bar[0], 0);
    // Three presses in a row: the second and third wait out the recovery before them.
    for _ in 0..3 {
        ranger.fight(FightInput::Basic);
        ranger.ticks(40);
    }
    assert_eq!(ranger.used(), ["quick-shot", "quick-shot", "split-shot"]);
    ranger.ticks(60);
    assert!(
        ranger
            .zone
            .snapshot_for_player(1)
            .unwrap()
            .viewer
            .target
            .is_none(),
        "nothing was selected"
    );
    assert!(ranger.damage_to(WOLF_ONE) > 0, "the arrows struck the wolf");
    let view = ranger.view();
    assert!(view.bar[0] > 0, "basic hits fill the class bar");
    assert_eq!(view.chain, 0, "the finisher starts the chain over");
}

#[test]
fn a_held_press_waits_for_the_recovery_and_a_newer_one_replaces_it() {
    let mut ranger = Fighter::new(fresh(&[[0, 1_500]]), RANGER);
    ranger.fight(FightInput::Basic);
    ranger.tick();
    // Two more presses inside the first shot's recovery: one waits, the newer replaces it.
    ranger.fight(FightInput::Basic);
    ranger.fight(FightInput::Basic);
    ranger.ticks(4);
    assert_eq!(ranger.used(), ["quick-shot"]);
    ranger.ticks(40);
    assert_eq!(ranger.used(), ["quick-shot", "quick-shot"]);
    ranger.ticks(120);
    assert_eq!(ranger.used().len(), 2, "one waiting press, not two");
}

#[test]
fn a_finisher_that_lands_opens_the_window_that_empowers_the_next_ability() {
    let mut ranger = Fighter::new(fresh(&[[0, 1_200]]), RANGER);
    for _ in 0..3 {
        ranger.fight(FightInput::Basic);
        ranger.ticks(34);
    }
    assert!(
        ranger.view().opening > 0,
        "the split shot landed and opened"
    );
    let before = ranger.view().bar[0];
    ranger.fight(FightInput::Ability(0));
    ranger.ticks(2);
    assert_eq!(ranger.used().last(), Some(&"pinning-shot"));
    assert_eq!(ranger.view().opening, 0, "the opening is spent");
    assert!(
        ranger.view().bar[0] < before,
        "the slot spent the class bar"
    );
    // Without an opening the same slot is its ordinary self.
    ranger.ticks(120);
    ranger.fight(FightInput::Ability(0));
    ranger.ticks(2);
    assert_eq!(ranger.used().last(), Some(&"concussive-shot"));
}

#[test]
fn an_empty_bar_refuses_a_slot_and_a_cooldown_holds_it() {
    let mut ranger = Fighter::new(fresh(&[[0, 1_500]]), RANGER);
    // Rapid Fire has a cooldown: a second press right away is refused.
    ranger.fight(FightInput::Ability(3));
    ranger.ticks(30);
    assert_eq!(ranger.used(), ["rapid-fire"]);
    ranger.fight(FightInput::Ability(3));
    ranger.ticks(2);
    assert!(ranger.refused(ErrorCode::NotReady));
    assert!(ranger.view().slots[3].cooldown > 0);
    ranger.drain();
    ranger.fight(FightInput::Ability(0));
    ranger.ticks(2);
    assert!(ranger.refused(ErrorCode::NotEnoughResource));
}

#[test]
fn a_charge_strikes_with_the_tier_its_hold_reached() {
    let mut ranger = Fighter::new(fresh(&[[0, 1_500]]), RANGER);
    // Too short a hold strikes with nothing.
    ranger.fight(FightInput::Hold);
    ranger.ticks(5);
    ranger.fight(FightInput::Release);
    ranger.ticks(2);
    assert!(ranger.used().is_empty());
    // Past the first tier: the lighter charged move.
    ranger.fight(FightInput::Hold);
    ranger.ticks(30);
    assert!(ranger.view().charge > 0);
    ranger.fight(FightInput::Release);
    ranger.ticks(2);
    assert_eq!(ranger.used(), ["aimed-shot"]);
    assert_eq!(ranger.view().charge, 0);
    // A full hold: the heavier one. A dropped charge strikes with nothing.
    ranger.ticks(60);
    ranger.fight(FightInput::Hold);
    ranger.ticks(70);
    ranger.fight(FightInput::Release);
    ranger.ticks(2);
    assert_eq!(ranger.used(), ["aimed-shot", "piercing-shot"]);
    ranger.ticks(60);
    ranger.fight(FightInput::Hold);
    ranger.ticks(70);
    ranger.fight(FightInput::Cancel);
    ranger.fight(FightInput::Release);
    ranger.ticks(2);
    assert_eq!(ranger.used().len(), 2);
}

#[test]
fn a_magnet_shot_bends_to_a_wolf_beside_the_aim_and_an_exact_one_does_not() {
    // The wolf stands about four degrees right of the aim line: inside the magnet cone.
    let beside = [[105, 1_500]];
    let mut ranger = Fighter::new(fresh(&beside), RANGER);
    ranger.fight(FightInput::Basic);
    ranger.ticks(60);
    assert!(
        ranger.damage_to(WOLF_ONE) > 0,
        "the quick shot bent to the wolf"
    );
    // The charged move aims exactly: along the same line it passes the wolf.
    let mut ranger = Fighter::new(fresh(&beside), RANGER);
    ranger.fight(FightInput::Hold);
    ranger.ticks(30);
    ranger.fight(FightInput::Release);
    ranger.ticks(60);
    assert_eq!(ranger.used(), ["aimed-shot"]);
    assert_eq!(ranger.damage_to(WOLF_ONE), 0, "the exact shot flew past");
}

#[test]
fn a_staff_looses_bolts_and_a_blast_lands_where_the_aim_ends() {
    let mut arcanist = Fighter::new(fresh(&[[0, 1_200]]), ARCANIST);
    for _ in 0..3 {
        arcanist.fight(FightInput::Basic);
        arcanist.ticks(60);
    }
    assert_eq!(arcanist.used(), ["arc-bolt", "arc-bolt", "arc-burst"]);
    let chain = arcanist.damage_to(WOLF_ONE);
    assert!(chain > 0);
    // Frost Breath chills the wolf; Fire Blast on the aim line then shatters it.
    arcanist.fight(FightInput::Ability(0));
    arcanist.ticks(24);
    arcanist.fight(FightInput::Ability(1));
    arcanist.ticks(4);
    let used = arcanist.used();
    assert!(
        used.ends_with(&["fire-blast"]) || used.ends_with(&["inferno"]),
        "{used:?}"
    );
    assert!(
        arcanist.damage_to(WOLF_ONE) > chain,
        "the blast struck the wolf"
    );
}

#[test]
fn a_sword_keeps_its_strikes_and_an_ability_cuts_into_the_chain() {
    let mut warden = Fighter::new(fresh(&[[0, 150]]), WARDEN);
    assert!(!warden.view().ranged);
    warden.drain();
    warden.fight(FightInput::Basic);
    warden.ticks(20);
    assert!(
        warden
            .events
            .iter()
            .any(|event| matches!(event, ZoneEvent::StrikeBegan { .. })),
        "the press began a basic strike"
    );
    assert!(warden.damage_to(WOLF_ONE) > 0, "the blade met the wolf");
    assert!(warden.view().bar[0] > 0, "the hit gave rage");
    // Every blow that connects lands: no miss in a long chain.
    for _ in 0..12 {
        warden.fight(FightInput::Basic);
        warden.ticks(60);
    }
    assert!(
        !warden
            .events
            .iter()
            .any(|event| matches!(event, ZoneEvent::Miss { .. })),
        "a blow that connects always lands"
    );
    // Shield Bash right after a strike's contact: no global cooldown holds it.
    warden.fight(FightInput::Basic);
    warden.ticks(14);
    warden.fight(FightInput::Ability(0));
    warden.ticks(3);
    let used = warden.used();
    assert!(
        used.ends_with(&["shield-bash"]) || used.ends_with(&["shield-slam"]),
        "{used:?}"
    );
}

#[test]
fn only_a_zone_that_binds_the_rules_answers_a_fight() {
    let content = classes::arena(
        vec![arena::wolf(2_000, [1, 1])],
        vec![arena::spawn(1, WOLF, [WEST, 1_500])],
    );
    let mut ranger = Fighter::new(content, RANGER);
    assert!(ranger.zone.fight_view(1).is_none());
    ranger.fight(FightInput::Basic);
    ranger.ticks(3);
    assert!(ranger.refused(ErrorCode::NotReady));
    assert!(ranger.used().is_empty());
}

#[test]
fn a_fight_replays_from_its_canonical_snapshot_mid_chain() {
    let mut ranger = Fighter::new(fresh(&[[0, 1_500]]), RANGER);
    ranger.fight(FightInput::Basic);
    ranger.ticks(3);
    ranger.fight(FightInput::Hold);
    ranger.ticks(2);
    let state = ranger.zone.snapshot().unwrap();
    assert!(!state.players[0].combat.fight.is_quiet());
    let mut restored =
        ZoneSimulation::from_snapshot(state, Arc::clone(ranger.zone.content())).unwrap();
    for _ in 0..40 {
        ranger.zone.advance_tick().unwrap();
        restored.advance_tick().unwrap();
    }
    assert_eq!(
        ranger.zone.snapshot().unwrap(),
        restored.snapshot().unwrap()
    );
}
