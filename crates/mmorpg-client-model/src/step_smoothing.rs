//! Smooth drawn height over steps and kerbs (#1640), for both clients.
//!
//! The zone lifts a walking body onto a step, or snaps it down one, within a tick: up to
//! [`mmorpg_core::STEP_UP_HEIGHT_UNITS`] at once. Drawn as is, the body and the camera that
//! follows it would pop at every riser. [`StepSmoothing`] draws a grounded unit's height
//! changing no faster than it could on a 45° slope (one unit up or down per unit across) plus
//! a slow settle, so a flight reads as a ramp and a kerb as a short rise. Walkable ground is
//! never steeper than that, so on slopes and flat ground the drawn height is the projected
//! one exactly; only the excess of a step is held back and caught up over the next tread.
//! A unit off the ground (jumping, falling) is drawn at its height, any held-back step
//! settling at a faster rate, and a unit that jumps across the map is placed at once.
//!
//! Presentation only: it reads interpolated or predicted poses and never feeds back into
//! prediction, reconciliation or any command.

use std::collections::BTreeMap;

use mmorpg_core::EntityRef;

/// How steeply (rise per unit across) a grounded unit's drawn height may follow its body.
const SLOPE: f64 = 1.0;
/// The drawn height of a grounded unit standing still settles at this rate (units/s).
const SETTLE_UNITS_PER_SECOND: f64 = 150.;
/// A unit off the ground settles any held-back step at this rate (units/s).
const AIRBORNE_SETTLE_UNITS_PER_SECOND: f64 = 400.;
/// Never held back further than a step and a half.
const MAX_OFFSET_UNITS: f64 = 1.5 * mmorpg_core::STEP_UP_HEIGHT_UNITS as f64;
/// A unit moving further than this within a frame was placed, not walked: drawn at once.
const PLACED_UNITS: f64 = 300.;
/// A unit not drawn for this long starts afresh.
const FORGET_SECONDS: f64 = 1.;

#[derive(Clone, Copy, Debug)]
struct Track {
    /// The unit's last undrawn position, units.
    position: [f64; 3],
    /// Drawn height less the position's, units.
    offset: f64,
    seconds: f64,
}

/// Per-unit drawn height offsets; see the module docs.
#[derive(Clone, Debug, Default)]
pub struct StepSmoothing {
    tracks: BTreeMap<EntityRef, Track>,
    /// When stale tracks were last dropped.
    swept: f64,
}

impl StepSmoothing {
    /// Forgets every unit: call with the interpolation history's reset.
    pub fn reset(&mut self) {
        self.tracks.clear();
    }

    /// Units it holds a height for: those drawn within the last second or so
    /// (`client-interpolate`'s `step_tracks`, #1640).
    #[must_use]
    pub fn tracked(&self) -> usize {
        self.tracks.len()
    }

    /// Where `entity`, whose body is at `position` (units) at time `seconds`, is drawn: the
    /// same position with its height smoothed over steps. `airborne` is the projection's (or
    /// the prediction's) off-the-ground state. Asking again for the same time and position
    /// answers the same, so a client may ask several times per frame.
    pub fn smooth(
        &mut self,
        entity: EntityRef,
        position: [f64; 3],
        airborne: bool,
        seconds: f64,
    ) -> [f64; 3] {
        if seconds - self.swept > FORGET_SECONDS {
            self.tracks
                .retain(|_, track| seconds - track.seconds <= FORGET_SECONDS);
            self.swept = seconds;
        }
        let Some(track) = self.tracks.get_mut(&entity) else {
            self.tracks.insert(
                entity,
                Track {
                    position,
                    offset: 0.,
                    seconds,
                },
            );
            return position;
        };
        let elapsed = seconds - track.seconds;
        let across = (position[0] - track.position[0]).hypot(position[2] - track.position[2]);
        if !(0.0..=FORGET_SECONDS).contains(&elapsed) || across > PLACED_UNITS {
            track.offset = 0.;
        } else if airborne {
            track.offset = settled(track.offset, AIRBORNE_SETTLE_UNITS_PER_SECOND * elapsed);
        } else {
            let held = track.offset - (position[1] - track.position[1]);
            track.offset = settled(held, SLOPE * across + SETTLE_UNITS_PER_SECOND * elapsed);
        }
        track.offset = track.offset.clamp(-MAX_OFFSET_UNITS, MAX_OFFSET_UNITS);
        track.position = position;
        track.seconds = seconds;
        [position[0], position[1] + track.offset, position[2]]
    }
}

/// `offset` brought toward zero by `by`, not past it.
fn settled(offset: f64, by: f64) -> f64 {
    offset.signum() * (offset.abs() - by).max(0.)
}

#[cfg(test)]
mod tests {
    use super::*;

    const UNIT: EntityRef = EntityRef::Player(1);
    const FRAME: f64 = 1. / 60.;

    /// Drawn heights of a body running at `speed` (units/s) up the kit's flight (25-unit
    /// risers, 32-unit treads), the body lifted a whole riser in the frame it reaches one.
    fn up_the_flight(speed: f64) -> Vec<(f64, f64)> {
        let mut steps = StepSmoothing::default();
        (0..120)
            .map(|frame| {
                let x = speed * FRAME * f64::from(frame);
                let y = 25. * (x / 32.).floor().clamp(0., 7.);
                (
                    y,
                    steps.smooth(UNIT, [x, y, 0.], false, FRAME * f64::from(frame))[1],
                )
            })
            .collect()
    }

    #[test]
    fn a_flight_is_drawn_without_pops() {
        for speed in [390., 630.] {
            let drawn = up_the_flight(speed);
            for pair in drawn.windows(2) {
                // Never more than a 45° rise per frame's run plus the settle: no riser pops.
                let rise = pair[1].1 - pair[0].1;
                assert!(rise <= speed * FRAME + 150. * FRAME + 1e-9, "popped {rise}");
                assert!(rise >= -1e-9, "sank on the way up: {rise}");
                // Never above the body, and never held back more than a step and a half.
                assert!(pair[1].1 <= pair[1].0 + 1e-9);
                assert!(pair[1].0 - pair[1].1 <= MAX_OFFSET_UNITS + 1e-9);
            }
            // It arrives: on the landing the drawn height is the body's.
            let (body, drawn) = drawn.last().copied().unwrap();
            assert!((body - 175.).abs() < 1e-9 && (drawn - body).abs() < 1e-9);
        }
    }

    #[test]
    fn a_slope_and_a_jump_are_drawn_exactly() {
        let mut steps = StepSmoothing::default();
        for frame in 0..60 {
            let x = 10. * f64::from(frame);
            // A 40° slope: drawn where the body is.
            let at = [x, 0.8 * x, 0.];
            assert_eq!(steps.smooth(UNIT, at, false, FRAME * f64::from(frame)), at);
        }
        let mut steps = StepSmoothing::default();
        for frame in 0..30 {
            let t = FRAME * f64::from(frame);
            let at = [0., 480. * t - 490. * t * t, 0.];
            assert_eq!(steps.smooth(UNIT, at, frame > 0, t), at);
        }
    }

    #[test]
    fn asking_twice_answers_the_same() {
        let mut steps = StepSmoothing::default();
        steps.smooth(UNIT, [0., 0., 0.], false, 0.);
        let first = steps.smooth(UNIT, [10., 25., 0.], false, FRAME);
        assert_eq!(steps.smooth(UNIT, [10., 25., 0.], false, FRAME), first);
        assert!(first[1] < 25.);
    }

    #[test]
    fn a_placed_unit_is_drawn_at_once() {
        let mut steps = StepSmoothing::default();
        steps.smooth(UNIT, [0., 0., 0.], false, 0.);
        assert_eq!(
            steps.smooth(UNIT, [5_000., 25., 0.], false, FRAME),
            [5_000., 25., 0.]
        );
    }
}
