//! Reset Character (#1525, Atlas 5.2.12.i1525): the way out for a player nothing else frees.
//!
//! A character wedged where no input moves it (a crease of steep faces, a hold it cannot leave)
//! asks the zone to return it to where a released spirit stands. The zone answers with the
//! ordinary respawn ([`ZoneSimulation::respawn`]): the graveyard, or a depths run's release
//! point inside the run, never a place the client names.
//!
//! - **Dead:** the reset is the spirit release itself, with its half health.
//! - **In combat** (a recent blow or a creature's threat): refused with `InCombat`, so a reset
//!   never escapes a fight. Combat ends on its own a few seconds after the last blow, and a
//!   player who dies instead releases as usual, so no character is ever left without a way
//!   out.
//! - **Cooling down** (#1588, Atlas 5.2.12.i1588): a living player who reset within the last
//!   two minutes ([`RESET_CHARACTER_COOLDOWN_TICKS`]) is refused with `ResetNotReady`; the
//!   viewer's projection carries the ticks left, so both clients say how long. The cooldown is
//!   canonical and part of the durable character record, so replay, recovery, a handoff and a
//!   logout all keep it running where it stood. A dead player's reset is the spirit release,
//!   which has no cooldown and neither checks nor starts this one.
//! - **Alive, out of combat and ready:** the player lets go of everything a body in place holds
//!   (held movement, a pending jump or roll, a climb, a seat, a repair, a guard, a strike, a
//!   cast, a practice session, a carried load, which is set down where it stood) and respawns
//!   with at most half its health: like a release, never a heal.
//!
//! Identity, level, experience, copper, bags, equipment, quests, discoveries, auras and every
//! cooldown are untouched: no death penalty, no reward and no cooldown bypass. A repeated or
//! replayed request is refused by the command sequence or by the reset's own cooldown.
use crate::casting::Refusal;
use crate::entity::body_id;
use crate::unit::{RELEASE_HEALTH_PERCENT, percent_of};
use crate::zone::{Axis, physics_error};
use crate::{EntityRef, ErrorCode, PlayerId, ZoneError, ZoneSimulation};

/// How long a living player waits between two Reset Characters (#1588): two minutes.
pub const RESET_CHARACTER_COOLDOWN_TICKS: u16 = crate::ticks_from_ms(120_000);

impl ZoneSimulation {
    /// The `ResetCharacter` intent: see the module documentation.
    pub(crate) fn reset_character(&mut self, player_id: PlayerId) -> Result<Refusal, ZoneError> {
        let Some(player) = self.players.get(&player_id) else {
            return Ok(None);
        };
        if !player.is_alive() {
            self.release_spirit(player_id)?;
            return Ok(None);
        }
        if self.player_in_combat(player_id) {
            return Ok(Some((ErrorCode::InCombat, None)));
        }
        if player.reset_cooldown > 0 {
            return Ok(Some((ErrorCode::ResetNotReady, None)));
        }
        // A carried load is set down where its carrier stood, footing allowing (#1077).
        self.release_load(player_id)?;
        self.end_training(player_id);
        self.cancel_cast(player_id);
        self.update_player(player_id, |player| {
            player.forward = Axis::Zero;
            player.strafe = Axis::Zero;
            player.rise = Axis::Zero;
            player.jump_pending = false;
            player.footing = sim_movement::Footing::STILL;
            // A roll under way ends into its cooldown; a running cooldown keeps running.
            player.roll = match player.roll {
                crate::Roll::Rolling { .. } => crate::Roll::Recovering { ticks: 0 },
                crate::Roll::Pending => crate::Roll::Ready,
                held => held,
            };
            player.traversal = crate::Traversal::Free;
            player.landing = crate::LandingState::default();
            player.sitting = crate::Sitting::No;
            player.repairing = None;
            player.guard = crate::GuardState::default();
            player.combo = None;
            player.strike_recovery = 0;
            player.swing = None;
            player.impulse = None;
            player.authored = None;
            player.reset_cooldown = RESET_CHARACTER_COOLDOWN_TICKS;
        });
        // A climb holds the body weightless; the respawned one stands under gravity again.
        self.world
            .set_weightless(body_id(EntityRef::Player(player_id)), false)
            .map_err(physics_error)?;
        self.respawn(player_id)?;
        self.update_player(player_id, |player| {
            player.health = player
                .health
                .min(percent_of(player.max_health(), RELEASE_HEALTH_PERCENT))
                .max(1);
        });
        Ok(None)
    }
}
