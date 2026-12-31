//! Shared builders for core integration tests.
pub mod arena;
pub mod capture;
pub mod classes;
pub mod props;
pub mod route;
pub mod solo;

/// `content` with players on the instant walk (#1763): for tests whose scripted moves are about
/// other rules than the movement feel's ramps.
#[allow(dead_code)]
pub fn instant(
    content: &std::sync::Arc<mmorpg_core::ZoneContent>,
) -> std::sync::Arc<mmorpg_core::ZoneContent> {
    std::sync::Arc::new(
        (**content)
            .clone()
            .with_movement_feel(mmorpg_core::WalkFeel::INSTANT),
    )
}

/// `content` by the earlier combat, timed swings and all, as Greyhaven played it before the fresh
/// fighting rules (#1896): for tactics whose abilities no four-slot kit holds. Battle Royale still
/// plays them, so they stay covered until that code is deleted.
#[allow(dead_code)]
pub fn earlier(
    content: &std::sync::Arc<mmorpg_core::ZoneContent>,
) -> std::sync::Arc<mmorpg_core::ZoneContent> {
    std::sync::Arc::new(
        (**content)
            .clone()
            .without_fight_rules()
            .with_timed_combat(mmorpg_core::TimedCombat::ARENA)
            .unwrap(),
    )
}

/// `creature`'s record in the zone's canonical snapshot.
#[allow(dead_code)]
pub fn creature(
    zone: &mmorpg_core::ZoneSimulation,
    creature: mmorpg_core::CreatureId,
) -> mmorpg_core::CanonicalCreatureSnapshot {
    zone.snapshot()
        .unwrap()
        .creatures
        .into_iter()
        .find(|record| record.creature_id == creature)
        .unwrap()
}

/// `zone` restored from its canonical snapshot changed by `edit`, as recovery would.
#[allow(dead_code)]
pub fn restored(
    zone: &mmorpg_core::ZoneSimulation,
    edit: impl FnOnce(&mut mmorpg_core::CanonicalZoneSnapshot),
) -> mmorpg_core::ZoneSimulation {
    let mut state = zone.snapshot().unwrap();
    edit(&mut state);
    mmorpg_core::ZoneSimulation::from_snapshot(state, std::sync::Arc::clone(zone.content()))
        .unwrap()
}

/// The refusal codes among `events`.
#[allow(dead_code)]
pub fn errors(events: &[mmorpg_core::ZoneEvent]) -> Vec<mmorpg_core::ErrorCode> {
    events
        .iter()
        .filter_map(|event| match event {
            mmorpg_core::ZoneEvent::Error { code, .. } => Some(*code),
            _ => None,
        })
        .collect()
}

/// The refusals `player` got this tick.
#[allow(dead_code)]
pub fn refusals(zone: &mmorpg_core::ZoneSimulation, player: u32) -> Vec<mmorpg_core::ErrorCode> {
    errors(&zone.snapshot_for_player(player).unwrap().events)
}

/// The damage player 1 dealt to `unit` among `events`.
#[allow(dead_code)]
pub fn damage_to(events: &[mmorpg_core::ZoneEvent], unit: mmorpg_core::EntityRef) -> u32 {
    events
        .iter()
        .filter_map(|event| match *event {
            mmorpg_core::ZoneEvent::DamageDealt { target, amount, .. } if target == unit => {
                Some(u32::from(amount))
            }
            _ => None,
        })
        .sum()
}

/// Applies `command` to `player` under its next sequence.
#[allow(dead_code)]
pub fn command(
    zone: &mut mmorpg_core::ZoneSimulation,
    player: u32,
    command: mmorpg_core::ZoneCommand,
) {
    let state = zone.snapshot().unwrap();
    let mut players = state.players.iter();
    let record = players.find(|record| record.player_id == player).unwrap();
    zone.apply_command(player, record.last_sequence + 1, command)
        .unwrap();
}

/// Player 1 selects creature `id` and swings at it whenever it is in reach (#517), through any
/// misses, until it dies; its corpse's claim.
#[allow(dead_code)]
pub fn kill(zone: &mut mmorpg_core::ZoneSimulation, id: u32) -> mmorpg_core::LootClaim {
    let id = mmorpg_core::CreatureId::new(id);
    let target = mmorpg_core::EntityRef::Creature(id);
    command(
        zone,
        1,
        mmorpg_core::ZoneCommand::SelectTarget(Some(target)),
    );
    for _ in 0..600 {
        if let Some(swing) = arena::swing_at(zone, 1, target) {
            command(zone, 1, swing);
        }
        zone.advance_tick().unwrap();
        if let mmorpg_core::CreatureLife::Corpse { died_at } = creature(zone, id).life {
            return mmorpg_core::LootClaim {
                creature: id,
                died_at,
            };
        }
    }
    panic!("creature did not die");
}

/// Restores `zone` in place from its canonical snapshot changed by `edit`.
#[allow(dead_code)]
pub fn restore(
    zone: &mut mmorpg_core::ZoneSimulation,
    edit: impl FnOnce(&mut mmorpg_core::CanonicalZoneSnapshot),
) {
    *zone = restored(zone, edit);
}

/// `content`'s zone with player 1's body centred at `centre`.
#[allow(dead_code)]
pub fn placed(
    content: std::sync::Arc<mmorpg_core::ZoneContent>,
    centre: [f32; 3],
) -> mmorpg_core::ZoneSimulation {
    let id = mmorpg_core::ZoneId::new(1);
    let mut zone = mmorpg_core::ZoneSimulation::with_content(id, content).unwrap();
    zone.add_player(1).unwrap();
    restored(&zone, |state| state.players[0].position = centre)
}
