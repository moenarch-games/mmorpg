//! Sword → Shield Bash combo (#157, Atlas 5.2.39–5.2.51): a directed Heroic
//! Strike that damages a creature lets an early Shield Bash wait out the
//! impact, then bash exactly that creature despite another selection and
//! despite the slash's global cooldown; misses and late requests do not.
use crate::support;

use std::sync::Arc;

use mmorpg_core::ability::ids;
use mmorpg_core::{
    COMBO_IMPACT_TICKS, COMBO_WINDOW_TICKS, ComboPhase, CreatureId, EntityRef, ErrorCode,
    GLOBAL_COOLDOWN_TICKS, StrikeAim, StrikeHeight, StrikeSide, ZoneCommand, ZoneContent,
    ZoneEvent, ZoneSimulation,
};
use support::arena;
use support::errors;
use support::solo::{Solo, solo};

/// Spawn slots grow north, so the creatures stand to the south.
const SOUTH: u16 = 32_768;
const STRUCK: EntityRef = EntityRef::Creature(CreatureId::new(1));
const OTHER: EntityRef = EntityRef::Creature(CreatureId::new(2));

/// Two sturdy neutral wolves south of the spawn, both within reach.
fn content() -> Arc<ZoneContent> {
    Arc::new(arena::neutral_wolves(5_000, &[[0, -150], [150, -150]]))
}

solo!(Warden);

impl Warden {
    /// A level-2 Warden (Shield Bash learned) at the origin with full Rage.
    fn new() -> Self {
        Self(Solo::level_two(content(), 0, SOUTH))
    }

    fn slash(&mut self, side: StrikeSide) -> Vec<ZoneEvent> {
        self.slash_at(StrikeAim::new(side, StrikeHeight::Low))
    }

    fn slash_at(&mut self, aim: StrikeAim) -> Vec<ZoneEvent> {
        self.send(ZoneCommand::DirectedStrike {
            ability: ids::HEROIC_STRIKE.get(),
            facing: SOUTH,
            aim,
        });
        self.tick()
    }

    fn bash(&mut self) {
        self.use_ability(ids::SHIELD_BASH, None);
    }

    fn combo(&self) -> Option<ComboPhase> {
        self.zone.snapshot_for_player(1).unwrap().viewer.combo
    }
}

fn bash_target(events: &[ZoneEvent]) -> Option<Option<EntityRef>> {
    events.iter().find_map(|event| match *event {
        ZoneEvent::AbilityUsed {
            ability, target, ..
        } if ability == ids::SHIELD_BASH => Some(target),
        _ => None,
    })
}

#[test]
fn a_confirmed_slash_lets_an_early_bash_follow_up_on_the_struck_creature() {
    let mut warden = Warden::new();
    let events = warden.slash(StrikeSide::Centre);
    assert!(events.iter().any(|event| matches!(
        event,
        ZoneEvent::DamageDealt { target: STRUCK, amount, .. } if *amount > 0
    )));
    assert_eq!(warden.combo(), Some(ComboPhase::Impact));
    // Select another creature, then request the Bash during the impact.
    warden.send(ZoneCommand::SelectTarget(Some(OTHER)));
    warden.bash();
    let mut waited = 0;
    let target = loop {
        let events = warden.tick();
        if let Some(target) = bash_target(&events) {
            break target;
        }
        assert_eq!(errors(&events), [], "the early Bash waits, not refused");
        waited += 1;
        assert!(
            waited <= COMBO_IMPACT_TICKS,
            "the Bash resolves when the window opens"
        );
    };
    // The slash's global cooldown is still running, yet the Bash lands on
    // the struck creature, not the selection, and starts its own cooldown.
    assert!(u32::from(waited) < u32::from(GLOBAL_COOLDOWN_TICKS));
    assert_eq!(target, Some(STRUCK));
    assert_eq!(warden.combo(), None);
    let viewer = warden.zone.snapshot_for_player(1).unwrap().viewer;
    assert_eq!(viewer.global_cooldown, GLOBAL_COOLDOWN_TICKS - 1);
    assert_eq!(viewer.target, Some(OTHER));
}

#[test]
fn a_whiff_opens_nothing_and_the_slash_cooldown_still_applies() {
    let mut warden = Warden::new();
    // A high slash passes over both wolves.
    let events = warden.slash_at(StrikeAim::new(StrikeSide::Left, StrikeHeight::High));
    assert!(
        events
            .iter()
            .any(|event| matches!(event, ZoneEvent::StrikeSwept { target: None, .. }))
    );
    assert_eq!(warden.combo(), None);
    warden.bash();
    assert_eq!(errors(&warden.tick()), [ErrorCode::NotReady]);
}

#[test]
fn the_window_closes_and_a_late_bash_obeys_the_cooldown() {
    let mut warden = Warden::new();
    warden.slash(StrikeSide::Centre);
    for _ in 0..COMBO_IMPACT_TICKS + COMBO_WINDOW_TICKS {
        warden.tick();
    }
    assert_eq!(warden.combo(), None);
    warden.bash();
    assert_eq!(errors(&warden.tick()), [ErrorCode::NotReady]);
}

#[test]
fn the_opening_survives_a_checkpoint() {
    let mut warden = Warden::new();
    warden.slash(StrikeSide::Centre);
    let state = warden.zone.snapshot().unwrap();
    let restored =
        ZoneSimulation::from_snapshot(state.clone(), Arc::clone(warden.zone.content())).unwrap();
    assert_eq!(restored.snapshot().unwrap(), state);
    assert_eq!(
        restored.snapshot_for_player(1).unwrap().viewer.combo,
        Some(ComboPhase::Impact)
    );
}
