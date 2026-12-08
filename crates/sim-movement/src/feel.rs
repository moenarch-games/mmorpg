//! Movement feel (#1763): how a character's held intent becomes motion over time, as data.
//!
//! - **Drive:** on the ground the walk's speed ramps instead of snapping: it reaches the run
//!   speed from rest in [`Feel::accelerate_ticks`] and stops in [`Feel::stop_ticks`], while its
//!   way follows the intent ([`crate::walk::walk_velocity`]): a turn of up to a quarter keeps the
//!   speed and takes the new way at once, a reversal starts again from rest. In the air the drive
//!   is a velocity with inertia: any change takes [`Feel::air_accelerate_ticks`] for a run
//!   speed's worth. `0` ticks snaps, as the walk did before #1763 ([`Feel::INSTANT`]).
//! - **Speeds:** backpedalling and pure strafing move at their percent of the run speed.
//! - **Jump forgiveness:** a jump pressed up to [`Feel::jump_buffer_ticks`] before the body can
//!   jump fires the tick it can, and a body that walked off an edge (not one that jumped or is
//!   rising) may still jump for [`Feel::coyote_ticks`] after it left.
//!
//! The state that carries this from tick to tick is a [`Footing`]: the drive, the ticks since
//! the body last stood and the buffered press. It is a game's canonical state, so a restored or
//! predicted body continues exactly. Every value is an integer.

use crate::walk::Speeds;

/// Movement feel in ticks and percent ([`crate::TICK_HZ`] ticks a second).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct Feel {
    /// Backpedalling speed: any intent with a backward component, percent of the run speed.
    pub backpedal_percent: u8,
    /// Pure strafing speed (no forward or backward intent), percent of the run speed.
    pub strafe_percent: u8,
    /// Ground: ticks from rest to the run speed.
    pub accelerate_ticks: u16,
    /// Ground: ticks from the run speed to rest, and the rate a slower target is braked to.
    pub stop_ticks: u16,
    /// Air: ticks for a run speed's worth of change in any direction.
    pub air_accelerate_ticks: u16,
    /// Ticks after walking off an edge during which a jump still fires.
    pub coyote_ticks: u8,
    /// Ticks a jump pressed while it cannot fire waits for the body to be able to.
    pub jump_buffer_ticks: u8,
    /// The ticks of a dodge roll, `[from, to)`, through which hostile damage misses the roller
    /// ([`crate::Roll::invulnerable`]); equal bounds for none.
    pub roll_invulnerable_ticks: [u16; 2],
    /// From this tick of a dodge roll a jump press ends it and jumps
    /// ([`crate::Roll::cancellable`]); [`crate::roll::ROLL_TICKS`] for never.
    pub roll_cancel_ticks: u16,
}

impl Feel {
    /// The walk before #1763: instant starts, stops and air control, the old backpedal speed,
    /// full-speed strafing, no jump forgiveness and a roll without invulnerability or cancel.
    /// The feel report's "before".
    pub const INSTANT: Self = Self {
        // 62 % of 630 units/s rounds down to the old 390.
        backpedal_percent: 62,
        strafe_percent: 100,
        accelerate_ticks: 0,
        stop_ticks: 0,
        air_accelerate_ticks: 0,
        coyote_ticks: 0,
        jump_buffer_ticks: 0,
        roll_invulnerable_ticks: [0, 0],
        roll_cancel_ticks: crate::roll::ROLL_TICKS,
    };

    /// The run and jump speeds this crate defines, backpedalling and strafing at this feel's
    /// percent of the run, rounded down to a whole 15 units a second (a whole number of
    /// subunits per tick).
    #[must_use]
    pub const fn speeds(self) -> Speeds {
        Speeds {
            forward: crate::RUN_SPEED_SUBUNITS_PER_TICK,
            backward: percent_of_run(self.backpedal_percent),
            strafe: percent_of_run(self.strafe_percent),
            jump: crate::JUMP_VELOCITY_SUBUNITS_PER_TICK,
        }
    }

    /// Whether every value is within the range a game accepts: speeds 10–100 % and every
    /// window under a second.
    #[must_use]
    pub const fn is_valid(self) -> bool {
        const SECOND: u16 = crate::TICK_HZ;
        self.backpedal_percent >= 10
            && self.backpedal_percent <= 100
            && self.strafe_percent >= 10
            && self.strafe_percent <= 100
            && self.accelerate_ticks <= SECOND
            && self.stop_ticks <= SECOND
            && self.air_accelerate_ticks <= SECOND
            && (self.coyote_ticks as u16) < SECOND
            && (self.jump_buffer_ticks as u16) < SECOND
            && self.roll_invulnerable_ticks[0] <= self.roll_invulnerable_ticks[1]
            && self.roll_invulnerable_ticks[1] <= crate::roll::ROLL_TICKS
            && self.roll_cancel_ticks <= crate::roll::ROLL_TICKS
    }
}

const fn percent_of_run(percent: u8) -> i32 {
    let units = crate::RUN_SPEED_UNITS_PER_SECOND * percent as i32 / 100;
    crate::subunits_per_tick(units - units % 15)
}

/// A body's movement-feel state between ticks. [`Footing::STILL`] (the default) is a body that
/// stands still: what a spawned body has.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
pub struct Footing {
    /// The horizontal velocity the walk asked for last tick, in subunits per tick.
    pub drive: [i32; 2],
    /// Ticks off the ground since the body last stood: 0 while it stands, and
    /// [`Footing::SPENT`] once it jumped or rose (no coyote jump until it stands again).
    pub air: u8,
    /// Ticks a buffered jump press still waits; 0 for none.
    pub jump_buffer: u8,
}

impl Footing {
    /// [`Footing::air`] of a body that jumped, rose or was put in the air since it last stood.
    pub const SPENT: u8 = u8::MAX;

    /// A body standing still: no drive, on the ground, no buffered press.
    pub const STILL: Self = Self {
        drive: [0, 0],
        air: 0,
        jump_buffer: 0,
    };

    /// A body put in the air with no grace: a teleport's or a test's.
    pub const ALOFT: Self = Self {
        air: Self::SPENT,
        ..Self::STILL
    };
}
/// `drive` moved toward `target` by at most a run speed (`run`) over `ticks` (rounded up, so it
/// arrives in `ticks`); `0` ticks arrives at once. Integer and order-free.
#[must_use]
pub fn approach(drive: [i32; 2], target: [i32; 2], run: i32, ticks: u16) -> [i32; 2] {
    if ticks == 0 || drive == target {
        return target;
    }
    let step = (i64::from(run.max(1)) + i64::from(ticks) - 1) / i64::from(ticks);
    let delta = [
        i64::from(target[0]) - i64::from(drive[0]),
        i64::from(target[1]) - i64::from(drive[1]),
    ];
    let squared = delta[0] * delta[0] + delta[1] * delta[1];
    let length = i64::try_from(u64::try_from(squared).unwrap_or(0).isqrt()).unwrap_or(i64::MAX);
    if length <= step {
        return target;
    }
    let moved = |axis: usize| {
        let along = delta[axis] * step / length;
        i32::try_from(i64::from(drive[axis]) + along).unwrap_or(target[axis])
    };
    [moved(0), moved(1)]
}

/// The drive one tick on, toward `target` (the intent's velocity, already scaled by whatever
/// slows the body).
///
/// - On the ground the drive's speed ramps and its way follows the intent: a turn of up to a
///   quarter keeps the speed and takes the new way at once, a sharper one (a reversal) starts
///   again from rest, and the speed then approaches the target's at the acceleration rate, or
///   at the stop rate where it slows. No intent stops along the current way at the stop rate.
/// - In the air the drive is a velocity with inertia: any change takes the air rate.
#[must_use]
pub fn drive(feel: Feel, run: i32, drive: [i32; 2], target: [i32; 2], supported: bool) -> [i32; 2] {
    if !supported {
        return approach(drive, target, run, feel.air_accelerate_ticks);
    }
    let length = |v: [i32; 2]| {
        let squared = i64::from(v[0]).pow(2) + i64::from(v[1]).pow(2);
        i64::try_from(u64::try_from(squared).unwrap_or(0).isqrt()).unwrap_or(i64::MAX)
    };
    let step = |ticks: u16| {
        if ticks == 0 {
            i64::MAX
        } else {
            (i64::from(run.max(1)) + i64::from(ticks) - 1) / i64::from(ticks)
        }
    };
    let speed = length(drive);
    let goal = length(target);
    // Along `way` at `speed`, rounded toward zero.
    let along = |way: [i32; 2], way_length: i64, speed: i64| {
        way.map(|axis| i32::try_from(i64::from(axis) * speed / way_length.max(1)).unwrap_or(axis))
    };
    if goal == 0 {
        let left = speed.saturating_sub(step(feel.stop_ticks)).max(0);
        return along(drive, speed, left);
    }
    let dot =
        i64::from(drive[0]) * i64::from(target[0]) + i64::from(drive[1]) * i64::from(target[1]);
    let from = if dot >= 0 { speed } else { 0 };
    let speed = if from < goal {
        from.saturating_add(step(feel.accelerate_ticks)).min(goal)
    } else {
        from.saturating_sub(step(feel.stop_ticks)).max(goal)
    };
    if speed == goal {
        target
    } else {
        along(target, goal, speed)
    }
}
/// The jump this tick and the footing after it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Jump {
    /// A jump fires this tick.
    pub fires: bool,
    /// The footing's air ticks and buffer after this tick; its drive is the caller's.
    pub footing: Footing,
}

/// Decides this tick's jump (#1763): one fires when one is `pressed` or buffered, the body
/// `may` jump (alive, free to act), and it stands (`supported`) or walked off an edge under
/// [`Feel::coyote_ticks`] ago and is not `rising`. A press that cannot fire is buffered for
/// [`Feel::jump_buffer_ticks`].
#[must_use]
pub const fn jump(
    feel: Feel,
    footing: Footing,
    supported: bool,
    rising: bool,
    pressed: bool,
    may: bool,
) -> Jump {
    let graced =
        !supported && !rising && footing.air != Footing::SPENT && footing.air < feel.coyote_ticks;
    let wants = pressed || footing.jump_buffer > 0;
    let fires = may && wants && (supported || graced);
    let air = if fires || (!supported && (rising || footing.air == Footing::SPENT)) {
        Footing::SPENT
    } else if supported {
        0
    } else if footing.air < Footing::SPENT - 1 {
        footing.air + 1
    } else {
        footing.air
    };
    let jump_buffer = if fires {
        0
    } else if pressed {
        feel.jump_buffer_ticks
    } else {
        footing.jump_buffer.saturating_sub(1)
    };
    Jump {
        fires,
        footing: Footing {
            drive: footing.drive,
            air,
            jump_buffer,
        },
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::RUN_SPEED_SUBUNITS_PER_TICK;

    const RUN: i32 = RUN_SPEED_SUBUNITS_PER_TICK;

    fn feel() -> Feel {
        Feel {
            accelerate_ticks: 6,
            stop_ticks: 4,
            air_accelerate_ticks: 20,
            coyote_ticks: 5,
            jump_buffer_ticks: 6,
            ..Feel::INSTANT
        }
    }

    #[test]
    fn the_instant_feel_is_the_old_walk() {
        let speeds = Feel::INSTANT.speeds();
        assert_eq!(speeds, Speeds::RUN);
        assert_eq!(drive(Feel::INSTANT, RUN, [0, 0], [0, RUN], true), [0, RUN]);
        assert!(Feel::INSTANT.is_valid());
        // Every accepted percent is a whole number of subunits per tick.
        for percent in 10..=100 {
            let feel = Feel {
                strafe_percent: percent,
                ..Feel::INSTANT
            };
            assert!(feel.is_valid() && feel.speeds().strafe <= RUN);
        }
    }

    #[test]
    fn the_drive_reaches_the_run_in_its_ticks_and_stops_in_its_own() {
        let feel = feel();
        let mut current = [0, 0];
        let mut ticks = 0;
        while current != [0, RUN] {
            current = drive(feel, RUN, current, [0, RUN], true);
            ticks += 1;
        }
        assert_eq!(ticks, feel.accelerate_ticks);
        let mut ticks = 0;
        while current != [0, 0] {
            current = drive(feel, RUN, current, [0, 0], true);
            ticks += 1;
        }
        assert_eq!(ticks, feel.stop_ticks);
    }

    #[test]
    fn a_turn_keeps_its_speed_a_reversal_restarts_and_the_air_changes_slowly() {
        let feel = feel();
        let step = (RUN + 6 - 1) / 6;
        // A quarter turn at a run takes the new way at once, at speed.
        assert_eq!(drive(feel, RUN, [0, RUN], [RUN, 0], true), [RUN, 0]);
        let diagonal = drive(feel, RUN, [0, RUN], [1_900, 1_900], true);
        assert_eq!(diagonal, [1_900, 1_900]);
        // A reversal starts from rest; a slower target is braked to.
        assert_eq!(drive(feel, RUN, [0, RUN], [0, -RUN], true), [0, -step]);
        let slower = drive(feel, RUN, [0, RUN], [0, RUN / 2], true);
        assert_eq!(slower, [0, (RUN - (RUN + 4 - 1) / 4).max(RUN / 2)]);
        // In the air the velocity changes only at the air rate.
        let aloft = drive(feel, RUN, [0, RUN], [0, -RUN], false);
        assert_eq!(aloft, [0, RUN - (RUN + 20 - 1) / 20]);
        let turned = approach([0, RUN], [RUN, 0], RUN, 6);
        let moved = [turned[0], turned[1] - RUN];
        let length = f64::from(moved[0]).hypot(f64::from(moved[1]));
        assert!(length <= f64::from(step) + 1.0, "{turned:?}");
        assert!(turned[0] > 0 && turned[1] < RUN);
    }

    #[test]
    fn a_buffered_press_fires_on_landing_and_a_late_one_after_an_edge() {
        let feel = feel();
        // In the air without grace: a press buffers and fires on landing.
        let pressed = jump(feel, Footing::ALOFT, false, false, true, true);
        assert!(!pressed.fires);
        assert_eq!(pressed.footing.jump_buffer, feel.jump_buffer_ticks);
        let mut footing = pressed.footing;
        for _ in 0..3 {
            footing = jump(feel, footing, false, false, false, true).footing;
        }
        let landed = jump(feel, footing, true, false, false, true);
        assert!(landed.fires, "the buffered press fires on landing");
        assert_eq!(landed.footing.air, Footing::SPENT);

        // Off an edge: a press within the grace fires, one after it buffers.
        let standing = jump(feel, Footing::STILL, true, false, false, true).footing;
        assert_eq!(
            standing,
            Footing::STILL,
            "a body standing still carries nothing"
        );
        let mut footing = standing;
        for _ in 0..feel.coyote_ticks {
            assert!(jump(feel, footing, false, false, true, true).fires);
            footing = jump(feel, footing, false, false, false, true).footing;
        }
        assert!(!jump(feel, footing, false, false, true, true).fires);
        // Never a second jump off a jump, nor while rising, nor for a body put in the air.
        let jumped = jump(feel, standing, true, false, true, true);
        assert!(jumped.fires);
        assert!(!jump(feel, jumped.footing, false, false, true, true).fires);
        assert!(!jump(feel, standing, false, true, true, true).fires);
        assert!(!jump(feel, Footing::ALOFT, false, false, true, true).fires);
        // Without a buffer or coyote ticks, the instant feel is the old jump.
        let old = jump(Feel::INSTANT, standing, false, false, true, true);
        assert!(!old.fires && old.footing.jump_buffer == 0);
    }
}
