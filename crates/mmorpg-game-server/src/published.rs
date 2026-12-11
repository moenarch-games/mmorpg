//! The hosted zone with the publication round its projections share (#1883).
//!
//! A round's projections reuse each unit's record while the zone is unchanged
//! ([`PublicationRound`]). The zone is reached mutably only through [`PublishedZone`]'s
//! `DerefMut`, which forgets the round, so no projection can show a record older than the
//! zone's last change.

use std::ops::{Deref, DerefMut};
use std::sync::{Mutex, PoisonError};

use mmorpg_core::{
    PlayerId, PlayerProjection, PublicationRound, SheetStamps, ZoneError, ZoneSimulation,
};

/// A zone and what its viewers' projections share since it last changed.
pub(crate) struct PublishedZone {
    zone: ZoneSimulation,
    round: Mutex<PublicationRound>,
}

impl PublishedZone {
    /// [`ZoneSimulation::project_for_publish`], sharing the units' records with the other
    /// projections made since the zone last changed.
    pub(crate) fn project(
        &self,
        player: PlayerId,
        held: &SheetStamps,
    ) -> Result<PlayerProjection, ZoneError> {
        let mut round = self.round.lock().unwrap_or_else(PoisonError::into_inner);
        self.zone.project_in_round(&mut round, player, held)
    }
}

impl From<ZoneSimulation> for PublishedZone {
    fn from(zone: ZoneSimulation) -> Self {
        Self {
            zone,
            round: Mutex::default(),
        }
    }
}

impl Deref for PublishedZone {
    type Target = ZoneSimulation;

    fn deref(&self) -> &ZoneSimulation {
        &self.zone
    }
}

impl DerefMut for PublishedZone {
    /// Any change of the zone ends the round.
    fn deref_mut(&mut self) -> &mut ZoneSimulation {
        self.round
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
        &mut self.zone
    }
}

impl PublishedZone {
    /// The zone alone.
    pub(crate) fn into_zone(self) -> ZoneSimulation {
        self.zone
    }
}
