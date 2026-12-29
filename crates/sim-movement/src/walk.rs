//! The walk (#749): the per-tick rule that turns a character's held intent into the horizontal
//! controller velocity it asks the physics world for.
//!
//! The forward and strafe signs pick one of eight directions around the yaw, moved at the forward
//! speed, the backward speed whenever the intent has a backward component, or the strafe speed for
//! pure sideways intent. No intent stands still. How the body gets to that velocity over ticks is
//! [`crate::feel`]'s (#1763).
//!
//! Every value is integer: speeds in subunits per tick ([`sim_foundation::subunits_per_tick`]),
//! yaw and directions in [`sim_foundation::trig`] steps. Games layer their own rules (auras,
//! surfaces, sprinting, air control) over [`walk_velocity`].

use sim_foundation::trig::{self, YAW_EIGHTH_TURN, YAW_QUARTER_TURN};

use crate::{BACKPEDAL_SPEED_SUBUNITS_PER_TICK, RUN_SPEED_SUBUNITS_PER_TICK};

/// What a character holds this tick.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Intent {
    /// Positive forward, negative backward (only the sign counts).
    pub forward: i8,
    /// Positive right, negative left (only the sign counts).
    pub strafe: i8,
    /// The yaw the character faces ([`trig`] steps; yaw 0 faces +Z).
    pub yaw: u16,
}

/// Speeds the walk moves at, in subunits per tick.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Speeds {
    /// Forward and forward-diagonal intent.
    pub forward: i32,
    /// Any intent with a backward component.
    pub backward: i32,
    /// Pure strafing: sideways intent without a forward or backward component (#1763).
    pub strafe: i32,
}

impl Speeds {
    /// The run and backpedal speeds this crate defines, strafing at the run speed.
    pub const RUN: Self = Self {
        forward: RUN_SPEED_SUBUNITS_PER_TICK,
        backward: BACKPEDAL_SPEED_SUBUNITS_PER_TICK,
        strafe: RUN_SPEED_SUBUNITS_PER_TICK,
    };
}

/// The yaw offset of a forward/strafe combination: one of eight multiples of 45°, or `None`
/// without intent. The character's right is `direction(yaw - 90°)`.
#[must_use]
pub const fn move_offset(forward: i8, strafe: i8) -> Option<u16> {
    const FORWARD: u16 = 0;
    const LEFT: u16 = YAW_QUARTER_TURN;
    const BACKWARD: u16 = 2 * YAW_QUARTER_TURN;
    const RIGHT: u16 = 3 * YAW_QUARTER_TURN;
    Some(match (forward.signum(), strafe.signum()) {
        (0, 0) => return None,
        (1, 0) => FORWARD,
        (1, -1) => FORWARD + YAW_EIGHTH_TURN,
        (0, -1) => LEFT,
        (-1, -1) => LEFT + YAW_EIGHTH_TURN,
        (-1, 0) => BACKWARD,
        (-1, 1) => BACKWARD + YAW_EIGHTH_TURN,
        (0, 1) => RIGHT,
        _ => RIGHT + YAW_EIGHTH_TURN,
    })
}

/// The yaw `intent` moves along: its yaw plus [`move_offset`], or `None` without intent.
#[must_use]
pub const fn move_yaw(intent: Intent) -> Option<u16> {
    match move_offset(intent.forward, intent.strafe) {
        Some(offset) => Some(intent.yaw.wrapping_add(offset)),
        None => None,
    }
}

/// The horizontal `[x, z]` velocity `intent` asks for: `speed × direction(move yaw)`, zero
/// without intent. `None` only when a speed scaled by the direction overflows `i32`.
#[must_use]
pub fn walk_velocity(intent: Intent, speeds: Speeds) -> Option<[i32; 2]> {
    let Some(yaw) = move_yaw(intent) else {
        return Some([0, 0]);
    };
    let speed = if intent.forward < 0 {
        speeds.backward
    } else if intent.forward == 0 {
        speeds.strafe
    } else {
        speeds.forward
    };
    let (x, z) = trig::direction(yaw);
    Some([
        trig::checked_scale(speed, x)?,
        trig::checked_scale(speed, z)?,
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn intent(forward: i8, strafe: i8) -> Intent {
        Intent {
            forward,
            strafe,
            yaw: 0,
        }
    }

    #[test]
    fn eight_directions_at_forward_or_backward_speed() {
        let speeds = Speeds::RUN;
        assert_eq!(walk_velocity(intent(0, 0), speeds), Some([0, 0]));
        // Yaw 0 faces +Z; the character's right is -X.
        assert_eq!(
            walk_velocity(intent(1, 0), speeds),
            Some([0, speeds.forward])
        );
        assert_eq!(
            walk_velocity(intent(0, 1), speeds),
            Some([-speeds.forward, 0])
        );
        assert_eq!(
            walk_velocity(intent(-1, 0), speeds),
            Some([0, -speeds.backward])
        );
        let [x, z] = walk_velocity(intent(-1, -1), speeds).unwrap();
        assert!(x > 0 && z < 0 && x == -z && x < speeds.backward);
        assert_eq!(move_offset(5, -3), move_offset(1, -1));
    }
}
