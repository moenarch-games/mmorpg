//! Per-player turns for a zone's character control (#1449).
//!
//! A claim or logout runs, durability wait included, while it holds its player's turn,
//! so one player's requests run strictly one after another. Other players' requests
//! do not wait for it: before #1449 one zone-wide turn made every join and logout wait
//! for the previous one's commits.
use std::{
    collections::BTreeSet,
    sync::{Condvar, Mutex},
};

#[derive(Default)]
pub(super) struct PlayerTurns {
    busy: Mutex<BTreeSet<u32>>,
    freed: Condvar,
}

/// Held for a player's whole request; dropping it lets the player's next request run.
pub(super) struct PlayerTurn<'a> {
    turns: &'a PlayerTurns,
    player: u32,
}

impl PlayerTurns {
    /// Blocks until `player` has no other request in progress in this zone.
    pub(super) fn take(&self, player: u32) -> Result<PlayerTurn<'_>, String> {
        let mut busy = self.busy.lock().map_err(|cause| cause.to_string())?;
        while busy.contains(&player) {
            busy = self.freed.wait(busy).map_err(|cause| cause.to_string())?;
        }
        busy.insert(player);
        Ok(PlayerTurn {
            turns: self,
            player,
        })
    }
}

impl Drop for PlayerTurn<'_> {
    fn drop(&mut self) {
        let mut busy = self
            .turns
            .busy
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        busy.remove(&self.player);
        drop(busy);
        self.turns.freed.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        },
        thread,
        time::Duration,
    };

    #[test]
    fn one_player_waits_for_its_own_turn_while_others_run() {
        let turns = Arc::new(PlayerTurns::default());
        let first = turns.take(7).unwrap();
        // Another player is not held up by player 7's turn.
        drop(turns.take(8).unwrap());
        let entered = Arc::new(AtomicUsize::new(0));
        let second = {
            let (turns, entered) = (Arc::clone(&turns), Arc::clone(&entered));
            thread::spawn(move || {
                let _turn = turns.take(7).unwrap();
                entered.fetch_add(1, Ordering::SeqCst);
            })
        };
        thread::sleep(Duration::from_millis(50));
        assert_eq!(entered.load(Ordering::SeqCst), 0);
        drop(first);
        second.join().unwrap();
        assert_eq!(entered.load(Ordering::SeqCst), 1);
        assert!(turns.busy.lock().unwrap().is_empty());
    }
}
