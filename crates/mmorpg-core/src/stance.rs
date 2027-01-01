//! Movement-dependent Warden melee (#155, Atlas 5.2.28, 5.2.69–5.2.70).
//!
//! When a Warden melee action resolves, the zone reads the Warden's
//! movement context from its physics body and its landing state:
//!
//! | Stance | When | Damage dealt | Creature melee taken |
//! | --- | --- | --- | --- |
//! | Planted | grounded, standing still | 100% | 90% |
//! | Charging | grounded, running at the target | 120% | 100% |
//! | Moving | grounded, any other movement | 85% | 100% |
//! | Airborne | not grounded | 135% | 125% |
//! | Landing | the recovery window after touching down | — | 100% |
//!
//! Landing is recovery: auto-attack swings and queued melee abilities wait
//! and resolve when the window ends (Atlas 5.2.70), so no input fails. The
//! window lasts [`LANDING_RECOVERY_TICKS`], or [`OVERHEAD_LANDING_TICKS`]
//! after a melee action made while airborne. The melee actions are
//! the basic strike, Heroic Strike (ordinary and directed), Shield Bash and
//! Cleave; other classes and other abilities are unaffected. The values are
//! the owner's modest starting point, to be tuned after playtesting.
//!
//! Every class now strikes by its movement (#885, `melee.rs`): running and
//! jumping strikes are everyone's, and this stance stays the Warden's perk on
//! top. A basic strike reads it as it begins, so a jumping strike lands as an
//! airborne blow.

use crate::physics::RigidBody;

use crate::entity::body_id;
use crate::zone::{PlayerState, is_cradled};
use crate::{EntityRef, PlayerClass, PlayerId, ZoneError, ZoneSimulation, action};

/// Recovery after an ordinary landing: the action graph's `Landing`
/// recovery, 0.3 s.
pub const LANDING_RECOVERY_TICKS: u16 = action::recovery_ticks(action::ActionId::Landing);
/// Recovery after landing from a melee action made in the air: the graph's
/// `AttackedAirborne` landing modifier, 0.5 s.
pub const OVERHEAD_LANDING_TICKS: u16 = action::modified_recovery_ticks(
    action::ActionId::Landing,
    action::Condition::AttackedAirborne,
);
/// Horizontal speed (subunits per tick) from which a run at the target charges: about three
/// quarters of [`crate::RUN_SPEED_UNITS_PER_SECOND`] (4.5 m/s).
const CHARGE_SPEED_SUBUNITS_PER_TICK: i64 = crate::subunits_per_tick(450) as i64;
/// Below this horizontal speed (0.6 m/s, subunits per tick) a grounded Warden is planted.
const PLANTED_SPEED_SUBUNITS_PER_TICK: i64 = crate::subunits_per_tick(60) as i64;
/// A charge heads within acos(0.7) ≈ 45° of the target: cos² ≥ 49/100.
const CHARGE_COS_SQUARED: [i64; 2] = [49, 100];

/// Airborne and landing state of a player, as canonical snapshots carry it.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct LandingState {
    /// Not grounded after the last physics step.
    pub airborne: bool,
    /// Ticks of landing recovery left.
    pub recovery: u16,
    /// A melee action was made in the current airborne phase, or in the one
    /// the current landing recovery ends.
    pub attacked_airborne: bool,
}

impl LandingState {
    /// Consistent: recovery only on the ground, within the longest window,
    /// and an airborne attack only while airborne or during the lengthened
    /// recovery of the landing that followed it.
    #[must_use]
    pub const fn is_valid(self) -> bool {
        self.recovery <= OVERHEAD_LANDING_TICKS
            && !(self.airborne && self.recovery > 0)
            && (self.airborne || !self.attacked_airborne || self.recovery > 0)
    }
}

/// A Warden's movement context for melee.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MeleeStance {
    Planted,
    Charging,
    Moving,
    Airborne,
    Landing,
}

impl MeleeStance {
    /// Damage dealt by a melee action in this stance, in percent.
    #[must_use]
    pub const fn damage_percent(self) -> u32 {
        match self {
            Self::Planted | Self::Landing => 100,
            Self::Charging => 120,
            Self::Moving => 85,
            Self::Airborne => 135,
        }
    }

    /// Creature melee damage taken in this stance, in percent.
    #[must_use]
    pub const fn taken_percent(self) -> u32 {
        match self {
            Self::Planted => 90,
            Self::Charging | Self::Moving | Self::Landing => 100,
            Self::Airborne => 125,
        }
    }

    /// Wire code; 0 means no stance.
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::Planted => 1,
            Self::Charging => 2,
            Self::Moving => 3,
            Self::Airborne => 4,
            Self::Landing => 5,
        }
    }

    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            1 => Some(Self::Planted),
            2 => Some(Self::Charging),
            3 => Some(Self::Moving),
            4 => Some(Self::Airborne),
            5 => Some(Self::Landing),
            _ => None,
        }
    }
}

/// Scales `amount` by `percent`, rounding down, keeping a hit at least 1.
pub(crate) fn scale(amount: u32, percent: u32) -> u32 {
    if amount == 0 {
        return 0;
    }
    (u64::from(amount) * u64::from(percent) / 100)
        .clamp(1, u64::from(u32::MAX))
        .try_into()
        .unwrap_or(u32::MAX)
}

fn is_warden(state: &PlayerState) -> bool {
    state
        .class
        .is_some_and(|choice| choice.class == PlayerClass::Warden)
}

/// Whether `velocity` heads at a target `offset` away, within the charge's angle. A target left
/// behind by a waystone is still selected kilometres away, where the products pass `i64` (#1949).
fn charges_at(velocity: [i64; 2], offset: [i64; 2]) -> bool {
    let dot = |a: [i64; 2], b: [i64; 2]| {
        i128::from(a[0]) * i128::from(b[0]) + i128::from(a[1]) * i128::from(b[1])
    };
    let along = dot(velocity, offset);
    let [numerator, denominator] = CHARGE_COS_SQUARED.map(i128::from);
    along > 0
        && along * along * denominator >= numerator * dot(velocity, velocity) * dot(offset, offset)
}

impl ZoneSimulation {
    /// The living Warden's melee stance toward `target`; `None` for other
    /// players, and for everyone under the fresh fighting rules (#1904): there
    /// the fighter's own moves say what running, backing off or the air
    /// change, and no stance scales a blow dealt or taken beside them.
    pub(crate) fn melee_stance(
        &self,
        player_id: PlayerId,
        target: Option<EntityRef>,
    ) -> Result<Option<MeleeStance>, ZoneError> {
        if self.content.fight_rules().is_some() {
            return Ok(None);
        }
        let Some(state) = self.players.get(&player_id) else {
            return Ok(None);
        };
        if !is_warden(state) || !state.is_alive() {
            return Ok(None);
        }
        if state.landing.airborne {
            return Ok(Some(MeleeStance::Airborne));
        }
        if state.landing.recovery > 0 {
            return Ok(Some(MeleeStance::Landing));
        }
        let body = self.player_body(player_id)?;
        let velocity = body.velocity();
        let (vx, vz) = (i64::from(velocity.x), i64::from(velocity.z));
        let speed_squared = vx * vx + vz * vz;
        if speed_squared <= PLANTED_SPEED_SUBUNITS_PER_TICK.pow(2) {
            return Ok(Some(MeleeStance::Planted));
        }
        let toward = match target {
            Some(target) if speed_squared >= CHARGE_SPEED_SUBUNITS_PER_TICK.pow(2) => {
                let from = body.position();
                let to = self
                    .world
                    .body(body_id(target))
                    .map(RigidBody::position)
                    .unwrap_or(from);
                let offset = [(to.x, from.x), (to.z, from.z)]
                    .map(|(to, from)| i64::from(to) - i64::from(from));
                charges_at([vx, vz], offset)
            }
            _ => false,
        };
        Ok(Some(if toward {
            MeleeStance::Charging
        } else {
            MeleeStance::Moving
        }))
    }

    /// Scales melee damage dealt by the Warden's stance toward `target` and
    /// remembers an airborne action for the landing that follows.
    pub(crate) fn stance_damage(
        &mut self,
        player_id: PlayerId,
        target: Option<EntityRef>,
        amount: u32,
    ) -> Result<u32, ZoneError> {
        let Some(stance) = self.melee_stance(player_id, target)? else {
            return Ok(amount);
        };
        if stance == MeleeStance::Airborne {
            self.update_player(player_id, |player| player.landing.attacked_airborne = true);
        }
        Ok(scale(amount, stance.damage_percent()))
    }

    /// Scales creature melee damage taken by the Warden's stance.
    pub(crate) fn stance_exposure(
        &self,
        player_id: PlayerId,
        amount: u32,
    ) -> Result<u32, ZoneError> {
        Ok(match self.melee_stance(player_id, None)? {
            Some(stance) => scale(amount, stance.taken_percent()),
            None => amount,
        })
    }

    /// After the physics step: track every player's airborne state and
    /// landing recovery, the action graph's movement region (#413). Only
    /// Wardens' melee waits the recovery out; other classes' landings hold
    /// nothing unless an experimental graph authors it.
    pub(crate) fn update_landings(&mut self) -> Result<(), ZoneError> {
        let ids: Vec<_> = self.players.keys().copied().collect();
        for player_id in ids {
            // A climber or mantler (#490) holds on, and a body cradled in a crease of faces too
            // steep to stand on rests on them (#1526): supported, not airborne.
            let holds = self
                .players
                .get(&player_id)
                .is_some_and(|player| player.traversal.holds());
            let body = self.player_body(player_id)?;
            let grounded = holds || self.world.grounded(body.id()) || is_cradled(&self.world, body);
            self.update_player(player_id, |player| {
                let state = &mut player.landing;
                let was = state.recovery;
                // A new airborne phase forgets the last one's attack.
                if !grounded && !state.airborne {
                    state.attacked_airborne = false;
                }
                state.recovery = if grounded && state.airborne {
                    if state.attacked_airborne {
                        OVERHEAD_LANDING_TICKS
                    } else {
                        LANDING_RECOVERY_TICKS
                    }
                } else if grounded {
                    state.recovery.saturating_sub(1)
                } else {
                    0
                };
                let recovered = grounded && !state.airborne && was == 1 && state.recovery == 0;
                state.airborne = !grounded;
                // A plain landing's clip plays on after its recovery (#1692).
                if recovered && !state.attacked_airborne {
                    player.tail = crate::hurt_volume::TrackTail::land();
                }
                // The airborne attack is remembered through the landing it
                // lengthened, for the edges out of that landing.
                if grounded && player.landing.recovery == 0 {
                    player.landing.attacked_airborne = false;
                }
            });
        }
        self.track_swimming()
    }

    /// Whether each player swims where the last physics step left it: the
    /// movement region's swim (#413). Derived state, so a restored zone
    /// calls it too.
    pub(crate) fn track_swimming(&mut self) -> Result<(), ZoneError> {
        let ids: Vec<_> = self.players.keys().copied().collect();
        for player_id in ids {
            let centre = self.player_body(player_id)?.position();
            let swims = self.player_water_mode(centre).swims();
            if let Some(player) = self.players.get_mut(&player_id) {
                player.swimming = swims;
            }
        }
        Ok(())
    }

    pub(crate) fn player_body(&self, player_id: PlayerId) -> Result<&RigidBody, ZoneError> {
        self.world
            .body(body_id(EntityRef::Player(player_id)))
            .ok_or_else(|| ZoneError::new("player physics body is missing"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_charge_heads_at_its_target_however_far_off_it_stands() {
        let run = CHARGE_SPEED_SUBUNITS_PER_TICK;
        for far in [1_000, i64::from(i32::MAX)] {
            assert!(charges_at([run, 0], [far, 0]));
            assert!(charges_at([run, run], [far, 0]), "45 degrees off");
            assert!(!charges_at([run, 2 * run], [far, 0]), "63 degrees off");
            assert!(!charges_at([-run, 0], [far, 0]));
        }
    }
}
