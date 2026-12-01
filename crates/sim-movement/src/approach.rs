//! How a runner closes on a point it means to stand a set distance from, such as a scripted
//! fighter stepping in to the unit it swings at (#1249). Forward intent moves a whole run step
//! a tick, so a last step that would pass the stand-off is turned aside, where it covers only
//! the distance left (#1391).

use sim_foundation::{physics::SUBUNITS_PER_UNIT, trig};

use crate::RUN_SPEED_SUBUNITS_PER_TICK;

/// How far inside its stand-off a turned last step aims, in units: positions are seen in whole
/// units, so the runner ends within the stand-off rather than a fraction beyond it.
pub const STEP_IN_SLACK_UNITS: i32 = 2;

/// The facing a runner at `from` holds forward for the next tick to close on `to`, or `None`
/// once it stands within `stand_off` (XZ, in units) and stops. Straight at `to` while a whole
/// run step stays [`STEP_IN_SLACK_UNITS`] short of the stand-off or farther; otherwise turned
/// aside just enough that the step ends there, so a step never carries the runner nearer than
/// that (#1391).
#[must_use]
pub fn step_in_facing(from: [i32; 2], to: [i32; 2], stand_off: i32) -> Option<u16> {
    let [dx, dz] = [to[0] - from[0], to[1] - from[1]];
    let distance_squared = i128::from(dx).pow(2) + i128::from(dz).pow(2);
    let stand = i128::from(stand_off.max(0));
    if distance_squared <= stand * stand {
        return None;
    }
    let toward = trig::yaw_from_vector(dx, dz)?;
    let scale = i128::from(SUBUNITS_PER_UNIT);
    let step = i128::from(RUN_SPEED_SUBUNITS_PER_TICK);
    let land = (stand - i128::from(STEP_IN_SLACK_UNITS)).max(0) * scale;
    let distance = trig::isqrt_wide(distance_squared.unsigned_abs() * scale.unsigned_abs().pow(2))
        .cast_signed();
    if distance - step >= land {
        return Some(toward);
    }
    // Turned by `turn`, the step ends `d² + s² − 2·d·s·cos(turn)` squared from `to`; the
    // smallest turn that keeps that at `land²` or more. A quarter turn always does: `d > land`.
    let limit = (distance * distance + step * step - land * land) * i128::from(trig::TRIG_ONE);
    let (mut low, mut high) = (0_u16, trig::YAW_QUARTER_TURN);
    while low < high {
        let middle = low + (high - low) / 2;
        if 2 * distance * step * i128::from(trig::cos(middle)) <= limit {
            high = middle;
        } else {
            low = middle + 1;
        }
    }
    Some(toward.wrapping_add(low))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Where one tick's run step along `facing` from `from` ends, in subunits.
    fn stepped(from: [i32; 2], facing: u16) -> [i64; 2] {
        let (x, z) = trig::direction(facing);
        let scale = i64::from(SUBUNITS_PER_UNIT);
        let along =
            |unit: i32| i64::from(trig::checked_scale(RUN_SPEED_SUBUNITS_PER_TICK, unit).unwrap());
        [
            i64::from(from[0]) * scale + along(x),
            i64::from(from[1]) * scale + along(z),
        ]
    }

    #[test]
    fn a_runner_within_its_stand_off_stops() {
        assert_eq!(step_in_facing([0, 0], [0, 77], 77), None);
        assert_eq!(step_in_facing([0, 0], [40, 40], 77), None);
    }

    #[test]
    fn a_far_runner_steps_straight_at_its_mark() {
        assert_eq!(step_in_facing([0, 0], [0, 200], 77), Some(0));
        assert_eq!(
            step_in_facing([0, 0], [200, 0], 77),
            Some(trig::YAW_QUARTER_TURN)
        );
    }

    #[test]
    fn no_step_carries_a_runner_inside_its_slack() {
        let stand = 77;
        let scale = f64::from(SUBUNITS_PER_UNIT);
        for start in stand + 1..stand + 40 {
            for (mark, from) in [([0, start], [0, 0]), ([start, 3], [0, 3])] {
                let facing = step_in_facing(from, mark, stand).unwrap();
                let [x, z] = stepped(from, facing);
                let ended = (f64::from(mark[0]) - x as f64 / scale)
                    .hypot(f64::from(mark[1]) - z as f64 / scale);
                let nearest = f64::from(stand - STEP_IN_SLACK_UNITS) - 0.05;
                assert!(ended >= nearest, "from {start}: ended {ended}");
                // A step covers the whole distance left when that is less than one step.
                let full = f64::from(RUN_SPEED_SUBUNITS_PER_TICK) / scale;
                let reaches = f64::from(start) - full <= f64::from(stand - STEP_IN_SLACK_UNITS);
                if reaches {
                    assert!(ended <= f64::from(stand), "from {start}: ended {ended}");
                }
            }
        }
    }
}
