//! Feedback carried to the next projection (#1449). A zone keeps each tick's events and heard
//! chat lines only until the next tick starts (`mmorpg_core::events`), and a projection
//! carries the current tick's. A durable host publishes only the ticks that end a commit
//! batch (game-server ADR 0016), so the feedback of the ticks between would never reach its
//! players. Before a tick advances, the adapter keeps the feedback of every player that tick
//! was not projected for; the player's next projection carries it first, oldest first, within
//! the protocol's per-projection bounds, and keeps the rest for the one after.
//!
//! Transport state like the sheet encodings: never canonical, never replayed, dropped with the
//! player and on restore. A host that projects every tick keeps nothing here.
use std::collections::{BTreeMap, VecDeque};

use game_server::PlayerId;
use mmorpg_core::{
    ChatLine, MAX_CHAT_PER_TICK, MAX_EVENTS_PER_PLAYER, PlayerProjection, ZoneEvent, ZoneSimulation,
};

/// Feedback kept per player at most: a few projections' worth; the oldest goes first.
const KEPT_EVENTS: usize = 4 * MAX_EVENTS_PER_PLAYER;
const KEPT_CHAT: usize = 4 * MAX_CHAT_PER_TICK;

#[derive(Default)]
struct Pending {
    /// The last tick a projection was built at for this player.
    projected: Option<u64>,
    events: VecDeque<ZoneEvent>,
    chat: VecDeque<ChatLine>,
}

#[derive(Default)]
pub(crate) struct Feedback {
    players: BTreeMap<PlayerId, Pending>,
}

impl Feedback {
    /// Before `zone` advances: keeps the current tick's feedback of every player it was not
    /// projected for. One look per player.
    pub(crate) fn keep_unprojected(&mut self, zone: &ZoneSimulation) {
        let tick = zone.current_tick();
        for player in zone.player_ids() {
            let Some((events, chat)) = zone.player_feedback(player) else {
                continue;
            };
            if events.is_empty() && chat.is_empty() {
                continue;
            }
            let pending = self.players.entry(player).or_default();
            if pending.projected == Some(tick) {
                continue;
            }
            pending.events.extend(events.iter().copied());
            pending.chat.extend(chat.iter().cloned());
            let excess = pending.events.len().saturating_sub(KEPT_EVENTS);
            pending.events.drain(..excess);
            let excess = pending.chat.len().saturating_sub(KEPT_CHAT);
            pending.chat.drain(..excess);
        }
    }

    /// Puts the player's kept feedback ahead of `projection`'s own, as much as fits; an event
    /// naming a unit the projection does not show is dropped, as the zone's own are.
    pub(crate) fn carry(&mut self, player: PlayerId, projection: &mut PlayerProjection) {
        let pending = self.players.entry(player).or_default();
        pending.projected = Some(projection.snapshot.tick);
        if pending.events.is_empty() && pending.chat.is_empty() {
            return;
        }
        let snapshot = &mut projection.snapshot;
        let shown = |event: &ZoneEvent| {
            event.observation_refs(player).is_none_or(|refs| {
                refs.into_iter().flatten().all(|entity| {
                    snapshot
                        .entities
                        .iter()
                        .any(|projected| projected.entity() == entity)
                })
            })
        };
        let mut events = Vec::new();
        let room = MAX_EVENTS_PER_PLAYER.saturating_sub(snapshot.events.len());
        while events.len() < room {
            let Some(event) = pending.events.pop_front() else {
                break;
            };
            if shown(&event) {
                events.push(event);
            }
        }
        events.append(&mut snapshot.events);
        snapshot.events = events;
        let room = MAX_CHAT_PER_TICK.saturating_sub(snapshot.chat.len());
        let take = room.min(pending.chat.len());
        let mut chat: Vec<_> = pending.chat.drain(..take).collect();
        chat.append(&mut snapshot.chat);
        snapshot.chat = chat;
    }

    pub(crate) fn remove(&mut self, player: PlayerId) {
        self.players.remove(&player);
    }

    pub(crate) fn clear(&mut self) {
        self.players.clear();
    }
}
