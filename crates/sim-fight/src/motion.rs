//! A motion: the body's poses over its ticks, with the span its limb strikes in or the tick
//! its shot leaves at.
//!
//! A motion names poses at keyed ticks; each key names only the channels it changes and the
//! rest is the fighter's stance, so one motion fits every stance. It begins and ends in the
//! stance. Time is whole 60 Hz ticks; a fraction samples between two ticks, which a cut uses
//! to trace its limb finely and a view to draw smoothly.

use crate::figure::{Channels, Ease, Limb, Patch, channel, mix};

/// One key of a motion: the pose reached `at` ticks in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Key {
    pub at: u16,
    pub ease: Ease,
    pub pose: Patch,
}

/// The ticks of a motion in which its limb strikes what it sweeps through: after `from`, up to
/// and including `to`.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct Cut {
    pub from: u16,
    pub to: u16,
    pub limb: Limb,
}

/// One motion.
#[derive(Clone, Debug, PartialEq)]
pub struct Motion {
    pub name: String,
    pub clip: Option<crate::clip::Clip>,
    pub ticks: u16,
    /// In time order.
    pub keys: Vec<Key>,
    pub cut: Option<Cut>,
    /// The tick its shot or spell leaves at; `Some(0)` looses it with the press.
    pub release: Option<u16>,
    /// Whether what is released leaves the main hand instead of the weapon: a throw.
    pub thrown: bool,
    /// How far the body is carried ahead (back, when negative) between the start and the end
    /// of the cut or the release, in metres on a body of the reference height.
    pub step: f32,
}

impl Motion {
    /// The pose `at` ticks in, over `stance`.
    #[must_use]
    pub fn pose(&self, stance: &Channels, at: f32) -> Channels {
        let at = at.clamp(0.0, f32::from(self.ticks));
        let mut from = (0.0, *stance);
        for key in &self.keys {
            let time = f32::from(key.at);
            let pose = key.pose.over(stance);
            if at <= time {
                return blend(&from, (time, &pose), key.ease, at);
            }
            from = (time, pose);
        }
        blend(&from, (f32::from(self.ticks), stance), Ease::Smooth, at)
    }

    /// The pose a charge winds up to: the motion's first key, over `stance`.
    #[must_use]
    pub fn wound(&self, stance: &Channels) -> Channels {
        self.keys
            .first()
            .map_or(*stance, |key| key.pose.over(stance))
    }

    /// The tick the wind-up ends at: the cut begins or the shot leaves.
    #[must_use]
    pub fn strikes_from(&self) -> Option<u16> {
        self.cut.map(|cut| cut.from).or(self.release)
    }

    /// The tick the motion stops committing its fighter at: the cut is over or the shot has
    /// left.
    #[must_use]
    pub fn strikes_to(&self) -> Option<u16> {
        self.cut.map(|cut| cut.to).or(self.release)
    }
}

/// The pose at `at` between two keyed ones. A spin that ended on whole turns starts the next
/// stretch from none, so the body does not unwind.
fn blend(from: &(f32, Channels), to: (f32, &Channels), ease: Ease, at: f32) -> Channels {
    let (start, mut pose) = *from;
    let (end, target) = to;
    if target[channel::SPIN] < pose[channel::SPIN] {
        pose[channel::SPIN] %= 360.0;
    }
    if end <= start {
        return *target;
    }
    mix(&pose, target, ease.of((at - start) / (end - start)))
}
