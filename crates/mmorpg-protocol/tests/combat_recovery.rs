//! Recovery through the canonical wire format during a fight continues
//! exactly: checkpoints mid-chase, mid-swing, after a death and during an
//! evade each restore a copy that runs beside the original for 300 ticks,
//! compared by canonical and player-visible bytes every tick.
#[path = "../../mmorpg-core/tests/support/arena.rs"]
mod arena;
#[path = "support/recovery.rs"]
mod recovery;

use std::sync::Arc;

use arena::{NORTHWARD, WOLF};
use mmorpg_core::{
    CanonicalCreatureSnapshot, CanonicalZoneSnapshot, CreatureAi, CreatureId, CreatureLife,
    EntityRef, ZoneCommand, ZoneContent, ZoneId, ZoneSimulation,
};
use recovery::{Checkpoint, Run, verify_checkpoints};

/// Every checkpoint's copy is compared for this many ticks.
const COMPARED_TICKS: u64 = mmorpg_core::golden::t30(300);

/// Two wolves 6.7 m apart (packmates) and an NPC.
fn pack() -> Arc<ZoneContent> {
    let mut wolf = arena::wolf(80, [20, 30]);
    wolf.respawn_ticks = mmorpg_core::golden::t30(900) as _;
    arena::arena(
        vec![wolf],
        vec![
            arena::spawn(1, WOLF, [0, 2_000]),
            arena::spawn(2, WOLF, [600, 2_300]),
        ],
        vec![arena::npc(9, [-500, 300])],
    )
}

/// One weak wolf that dies quickly, then corpses, despawns and respawns.
fn lone_wolf() -> Arc<ZoneContent> {
    let mut wolf = arena::wolf(6, [1, 1]);
    // Longer than the corpse's 900 ticks, so it rests despawned for a while.
    wolf.respawn_ticks = mmorpg_core::golden::t30(1_200) as _;
    arena::arena(vec![wolf], vec![arena::spawn(1, WOLF, [0, 2_000])], vec![])
}

/// Scripted inputs by tick: walk into aggro range, fight, die, release, then
/// walk back in; a second player watches from the spawn row.
fn commands(tick: u64) -> Vec<(u32, ZoneCommand)> {
    // The script was written in 30 Hz ticks; it runs at the same moments at TICK_HZ.
    let scale = u64::from(mmorpg_core::TICK_HZ) / 30;
    if !tick.is_multiple_of(scale) {
        return Vec::new();
    }
    let tick = tick / scale;
    let target = ZoneCommand::SelectTarget(Some(EntityRef::Creature(CreatureId::new(1))));
    match tick {
        0 => vec![(1, arena::walk(NORTHWARD)), (2, arena::stand(NORTHWARD))],
        60 => vec![(1, arena::stand(NORTHWARD)), (1, target)],
        61 => vec![(2, ZoneCommand::SelectTarget(Some(EntityRef::Player(1))))],
        500 => vec![(1, ZoneCommand::ReleaseSpirit)],
        530 => vec![(1, arena::walk(NORTHWARD))],
        _ => Vec::new(),
    }
}

fn verify(content: Arc<ZoneContent>, checkpoints: &[Checkpoint]) {
    let mut zone = ZoneSimulation::with_content(ZoneId::new(3), content).unwrap();
    zone.add_player(1).unwrap();
    zone.add_player(2).unwrap();
    verify_checkpoints(
        Run::new(zone, script),
        checkpoints,
        COMPARED_TICKS,
        mmorpg_core::golden::t30(5_000),
    );
}

fn script(run: &mut Run) {
    for (player, command) in commands(run.zone.current_tick()) {
        run.apply(player, command);
    }
    // From the stand to the release, player 1 swings at the wolf whenever it is in reach (#517).
    let scale = u64::from(mmorpg_core::TICK_HZ) / 30;
    if (60 * scale..500 * scale).contains(&run.zone.current_tick())
        && let Some(swing) = arena::swing_at(&run.zone, 1, EntityRef::Creature(CreatureId::new(1)))
    {
        run.apply(1, swing);
    }
}

fn first_wolf(state: &CanonicalZoneSnapshot) -> &CanonicalCreatureSnapshot {
    &state.creatures[0]
}

#[test]
fn recovery_during_a_fight_reproduces_every_following_tick() {
    mmorpg_greyhaven::install();
    verify(
        pack(),
        &[
            ("mid-chase", |state| {
                first_wolf(state).ai == CreatureAi::Engaged
                    && first_wolf(state).velocity != [0.0; 3]
            }),
            ("mid-swing", |state| {
                first_wolf(state).swing_timer > 0
                    && state.players[0].combat.swing_timer > 0
                    && !state.players[0].combat.events.is_empty()
            }),
            ("after a death", |state| state.players[0].combat.health == 0),
            (
                "during evade",
                |state| matches!(first_wolf(state).ai, CreatureAi::Evading { ticks } if ticks > 3),
            ),
            ("released", |state| {
                state.players[0].combat.health > 0 && state.tick > mmorpg_core::golden::t30(500)
            }),
        ],
    );
}

#[test]
fn recovery_around_a_corpse_reproduces_despawn_and_respawn() {
    mmorpg_greyhaven::install();
    verify(
        lone_wolf(),
        &[
            ("corpse", |state| {
                matches!(first_wolf(state).life, CreatureLife::Corpse { .. })
            }),
            ("despawned", |state| {
                matches!(first_wolf(state).life, CreatureLife::Despawned { .. })
            }),
            ("respawned", |state| {
                first_wolf(state).life == CreatureLife::Alive
                    && state.tick > mmorpg_core::golden::t30(900)
            }),
        ],
    );
}
