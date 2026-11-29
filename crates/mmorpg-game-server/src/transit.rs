//! How a durable zone's character bindings move through a cross-zone
//! transfer, one committed tick at a time (#1139, ADR 0007).
//!
//! A durable zone's storage worker holds one binding per character its zone
//! holds: the character's lease and last committed record. Each tick it
//! writes the record of every live character and releases a parked one. A
//! transfer takes a character out of the live zone without parking it, so
//! the worker must not mistake a departing character for a lost session:
//!
//! - **Frozen.** The tick's journal applied the freeze host input to the
//!   player, who is gone from the zone. The binding is held: neither written
//!   nor released, since the source's lease must stay current until the
//!   store records the handoff. A frozen player put back live
//!   (the handoff never began) is resident again.
//! - **Departing.** The store's pending handoff committed with a tick. The
//!   binding is held until the source retires it (dropped without a write)
//!   or takes the transfer back.
//! - **Returning.** The handoff was cancelled with a tick; the binding is
//!   held until the zone has its player live again, and its next record
//!   write commits after the cancellation.
//!
//! [`step`] is that rule for one binding; [`freezes`] reads the freezes a
//! tick's journal applied. Both are pure: the worker commits what they
//! decide in the tick's own fenced transaction. Work per tick is one step
//! per binding and one look per journal record ([`TransitWork`]).

use std::collections::BTreeMap;
use std::fmt;

use game_server::ReplayRecord;
use mmorpg_core::{PlayerId, TransferId};

/// Where a bound character stands in a transfer.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Transit {
    /// Claimed by, or live in, this zone.
    #[default]
    Resident,
    /// Frozen toward `TransferId`; the store has no pending handoff yet.
    Frozen(TransferId),
    /// Its pending handoff is committed: it leaves unless taken back.
    Departing(TransferId),
    /// Its handoff was taken back; waiting to be live again.
    Returning(TransferId),
}

impl Transit {
    /// The transfer the character is in, if any.
    #[must_use]
    pub const fn transfer(self) -> Option<TransferId> {
        match self {
            Self::Resident => None,
            Self::Frozen(transfer) | Self::Departing(transfer) | Self::Returning(transfer) => {
                Some(transfer)
            }
        }
    }
}

/// Where the tick's stored characters have a bound character.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Presence {
    Absent,
    Live,
    Parked,
}

/// What the tick commits for one binding.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Action {
    /// Write its record (when it changed or carries grants).
    Store,
    /// Write its record and return the character to the store.
    Release,
    /// Neither: the character is between zones.
    Hold,
}

/// A binding the zone holds in a way no transfer allows.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TransitError(&'static str);

impl fmt::Display for TransitError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.0)
    }
}

impl std::error::Error for TransitError {}

/// Deterministic work of one tick's transit bookkeeping.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct TransitWork {
    /// Bindings stepped.
    pub bindings_visited: u64,
    /// Journal records looked at for freezes.
    pub replay_records_scanned: u64,
}

/// One binding's next transit state and what the tick commits for it.
/// `seen` is whether an earlier tick had the character live; `frozen` is
/// the transfer this tick's journal froze its player toward.
pub fn step(
    transit: Transit,
    seen: bool,
    presence: Presence,
    frozen: Option<TransferId>,
    work: &mut TransitWork,
) -> Result<(Transit, Action), TransitError> {
    work.bindings_visited += 1;
    Ok(match (transit, presence) {
        (Transit::Departing(_), Presence::Live | Presence::Parked) => {
            return Err(TransitError(
                "a departing character is live again before its handoff was taken back",
            ));
        }
        (Transit::Departing(_) | Transit::Returning(_), Presence::Absent) => {
            (transit, Action::Hold)
        }
        (_, Presence::Live) => (Transit::Resident, Action::Store),
        (_, Presence::Parked) => (Transit::Resident, Action::Release),
        (Transit::Frozen(transfer), Presence::Absent) => (Transit::Frozen(transfer), Action::Hold),
        (Transit::Resident, Presence::Absent) => match frozen {
            Some(transfer) => (Transit::Frozen(transfer), Action::Hold),
            // A session that ended without parking: the last record stays.
            None if seen => (Transit::Resident, Action::Release),
            // Claimed and not admitted yet.
            None => (Transit::Resident, Action::Store),
        },
    })
}

/// The players a tick's journal records froze, with the transfer of each.
pub fn freezes(journal: &[ReplayRecord], work: &mut TransitWork) -> BTreeMap<PlayerId, TransferId> {
    let mut frozen = BTreeMap::new();
    for record in journal {
        work.replay_records_scanned += 1;
        if let ReplayRecord::HostInputApplied {
            player_id, payload, ..
        } = record
            && let Some(transfer) = crate::departures::frozen_transfer(payload)
        {
            frozen.insert(*player_id, transfer);
        }
    }
    frozen
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(
        transit: Transit,
        seen: bool,
        presence: Presence,
        frozen: Option<TransferId>,
    ) -> Result<(Transit, Action), TransitError> {
        super::step(transit, seen, presence, frozen, &mut TransitWork::default())
    }

    fn transfer() -> TransferId {
        TransferId::new(7).unwrap()
    }

    #[test]
    fn a_frozen_player_is_held_until_its_handoff_settles() {
        let t = transfer();
        assert_eq!(
            step(Transit::Resident, true, Presence::Absent, Some(t)),
            Ok((Transit::Frozen(t), Action::Hold))
        );
        assert_eq!(
            step(Transit::Frozen(t), true, Presence::Absent, None),
            Ok((Transit::Frozen(t), Action::Hold))
        );
        assert_eq!(
            step(Transit::Departing(t), true, Presence::Absent, None),
            Ok((Transit::Departing(t), Action::Hold))
        );
        assert!(step(Transit::Departing(t), true, Presence::Live, None).is_err());
    }

    #[test]
    fn a_player_put_back_live_is_written_again() {
        let t = transfer();
        for transit in [Transit::Frozen(t), Transit::Returning(t)] {
            assert_eq!(
                step(transit, true, Presence::Live, None),
                Ok((Transit::Resident, Action::Store))
            );
        }
        assert_eq!(
            step(Transit::Returning(t), true, Presence::Absent, None),
            Ok((Transit::Returning(t), Action::Hold))
        );
    }

    #[test]
    fn a_session_lost_without_a_freeze_still_releases_its_character() {
        assert_eq!(
            step(Transit::Resident, true, Presence::Absent, None),
            Ok((Transit::Resident, Action::Release))
        );
        assert_eq!(
            step(Transit::Resident, false, Presence::Absent, None),
            Ok((Transit::Resident, Action::Store))
        );
        assert_eq!(
            step(Transit::Resident, true, Presence::Parked, None),
            Ok((Transit::Resident, Action::Release))
        );
    }
}
