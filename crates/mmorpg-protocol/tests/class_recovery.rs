//! Recovery through the canonical wire format during a class fight
//! continues exactly: checkpoints mid-cast, mid-channel, during a creature
//! cast and while damage over time, heal over time, a root and an absorb
//! shield are active each restore a copy that runs beside the original,
//! compared by canonical and player-visible bytes every tick.
#[path = "support/recovery.rs"]
mod recovery;
#[path = "../../mmorpg-core/tests/support/mod.rs"]
mod support;

use std::sync::Arc;

use mmorpg_core::ability::ids;
use mmorpg_core::{
    AbilityId, CanonicalZoneSnapshot, EntityRef, ZoneCommand, ZoneContent, ZoneId, ZoneSimulation,
};
use recovery::{Checkpoint, Run, verify_checkpoints};
use support::arena::{self, WOLF};
use support::classes::{self, LURKER};

/// Every checkpoint's copy is compared for this many ticks.
const COMPARED_TICKS: u64 = mmorpg_core::golden::t30(200);
const ARCANIST: u32 = 1;
const WARDEN: u32 = 2;
const RANGER: u32 = 3;
const WEST: u16 = 49_152;

/// Two wolves within Frost Nova reach of the arcanist's spawn slot and a
/// lurker a little farther away.
fn den() -> Arc<ZoneContent> {
    classes::arena(
        vec![arena::wolf(400, [2, 3]), classes::lurker(400, [1, 2])],
        vec![
            arena::spawn(1, WOLF, [-250, 0]),
            arena::spawn(2, WOLF, [-350, 150]),
            arena::spawn(3, LURKER, [-300, -400]),
        ],
    )
}

fn ability(ability: AbilityId) -> ZoneCommand {
    ZoneCommand::UseAbility {
        ability: ability.get(),
        target: None,
        facing: None,
    }
}

/// Scripted inputs by tick for the arcanist, the warden and the ranger.
fn commands(tick: u64) -> Vec<(u32, ZoneCommand)> {
    // The script was written in 30 Hz ticks; it runs at the same moments at TICK_HZ.
    let scale = u64::from(mmorpg_core::TICK_HZ) / 30;
    if !tick.is_multiple_of(scale) {
        return Vec::new();
    }
    let tick = tick / scale;
    let wolf =
        ZoneCommand::SelectTarget(Some(EntityRef::Creature(mmorpg_core::CreatureId::new(1))));
    match tick {
        0 => vec![
            (ARCANIST, ZoneCommand::ChooseClass { class: 2, sex: 0 }),
            (ARCANIST, wolf),
            // Everyone faces the wolves to the west: abilities fire where they face (#517).
            (ARCANIST, arena::stand(WEST)),
            (WARDEN, ZoneCommand::ChooseClass { class: 0, sex: 1 }),
            (WARDEN, wolf),
            (WARDEN, arena::stand(WEST)),
            (RANGER, ZoneCommand::ChooseClass { class: 1, sex: 0 }),
            (RANGER, wolf),
            (RANGER, arena::stand(WEST)),
        ],
        1 => vec![
            (ARCANIST, ability(ids::FROST_NOVA)),
            (RANGER, ability(ids::SERPENT_STING)),
        ],
        50 => vec![(ARCANIST, ability(ids::ARCANE_BARRIER))],
        100 => vec![(ARCANIST, ability(ids::BLIZZARD))],
        120 | 220 | 320 | 420 => vec![(WARDEN, ability(ids::RALLYING_CRY))],
        300 => vec![(ARCANIST, ability(ids::FIREBOLT))],
        _ => Vec::new(),
    }
}

fn class_fight() -> Run {
    let mut zone = ZoneSimulation::with_content(ZoneId::new(4), den()).unwrap();
    for player in [ARCANIST, WARDEN, RANGER] {
        zone.add_player(player).unwrap();
        zone = classes::at_level(zone, player, 6);
    }
    Run::new(zone, script)
}

fn script(run: &mut Run) {
    for (player, command) in commands(run.zone.current_tick()) {
        run.apply(player, command);
    }
    // The Warden swings at the first wolf whenever it is in reach (#517).
    if let Some(swing) = arena::swing_at(
        &run.zone,
        WARDEN,
        EntityRef::Creature(mmorpg_core::CreatureId::new(1)),
    ) {
        run.apply(WARDEN, swing);
    }
}

fn player_has(state: &CanonicalZoneSnapshot, player: u32, aura: AbilityId) -> bool {
    state.players[usize::try_from(player).unwrap() - 1]
        .combat
        .abilities
        .auras
        .iter()
        .any(|candidate| candidate.ability == aura)
}

fn creature_has(state: &CanonicalZoneSnapshot, aura: AbilityId) -> bool {
    state.creatures.iter().any(|creature| {
        creature
            .abilities
            .auras
            .iter()
            .any(|candidate| candidate.ability == aura)
    })
}

fn casting(state: &CanonicalZoneSnapshot, ability: AbilityId) -> bool {
    state.players[0]
        .combat
        .abilities
        .cast
        .is_some_and(|cast| cast.ability == ability && cast.elapsed > 0)
}

const CHECKPOINTS: [Checkpoint; 7] = [
    ("root", |state| creature_has(state, ids::FROST_NOVA)),
    ("damage over time", |state| {
        creature_has(state, ids::SERPENT_STING)
    }),
    ("absorb", |state| {
        player_has(state, ARCANIST, ids::ARCANE_BARRIER)
    }),
    ("mid-channel", |state| casting(state, ids::BLIZZARD)),
    ("heal over time", |state| {
        player_has(state, WARDEN, ids::RALLYING_CRY)
    }),
    ("mid-cast", |state| casting(state, ids::FIREBOLT)),
    ("creature cast", |state| {
        state
            .creatures
            .iter()
            .any(|creature| creature.abilities.cast.is_some())
    }),
];

#[test]
fn recovery_during_a_class_fight_reproduces_every_following_tick() {
    mmorpg_greyhaven::install();
    verify_checkpoints(
        class_fight(),
        &CHECKPOINTS,
        COMPARED_TICKS,
        mmorpg_core::golden::t30(3_000),
    );
}
