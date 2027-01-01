//! The modelled pieces of the spell effects, from this game's `spell-effects` kit
//! (#894), placed for both clients: arrows, crossbow bolts and thrown knives in the air,
//! and the vines and ice that hold a unit's feet (#956). Everything that glows, burns or drifts
//! is particles and light instead ([`super::spell_fx`], [`super::effects`]).
//!
//! Clients draw each [`Instance`]: the entry `key` under `model`, its `clip` at `time` (a `Loop`
//! clip wraps). Nothing here feeds back into the zone.
use super::kit::{Frame, model, qa, qm};
use crate::geometry::V;
use mmorpg_core::ProjectileKind;
use std::f64::consts::TAU;

/// The effect kit (`kits/README.md`) under `web/public`.
pub const SPELL_BUNDLE: &str = "kits/spell.effects";

/// A root and a freeze at the held unit's feet (#956, asset-tooling #772): each loop holds
/// while the zone's aura does, and its end plays from the loop's resting pose once it breaks.
pub const ROOTS_HOLD: &str = "spell.effects.roots-hold-loop";
pub const ROOTS_HOLD_END: &str = "spell.effects.roots-hold-end";
pub const FROST_HOLD: &str = "spell.effects.frost-hold-loop";
pub const FROST_HOLD_END: &str = "spell.effects.frost-hold-end";

/// Every entry the clients load: its key, its clip and the clip's length in seconds (the
/// bundle descriptor's); a shot has no clip.
pub const ENTRIES: [(&str, Option<&str>, f64); 7] = [
    ("spell.effects.arrow", None, 0.),
    ("spell.effects.crossbow-bolt", None, 0.),
    ("spell.effects.throwing-knife", None, 0.),
    (ROOTS_HOLD, Some("Loop"), 1.2),
    (ROOTS_HOLD_END, Some("Play"), 0.35),
    (FROST_HOLD, Some("Loop"), 1.),
    (FROST_HOLD_END, Some("Play"), 0.35),
];

/// Offsets that keep the ids of shots and holds apart.
const SHOT_IDS: u64 = 1 << 48;
const HOLD_IDS: u64 = 3 << 48;

/// One effect to draw this frame.
#[derive(Clone, Debug, PartialEq)]
pub struct Instance {
    /// Stable while the effect lives.
    pub id: u64,
    pub key: &'static str,
    /// Column-major model matrix, metres.
    pub model: [f32; 16],
    /// The clip and seconds into it; a `Loop` clip's time wraps in the client.
    pub clip: Option<&'static str>,
    pub time: f32,
}

/// The flying mesh of a projectile kind; a spell's missile, a flask or a bomb has none.
#[must_use]
pub fn shot_key(kind: ProjectileKind) -> Option<&'static str> {
    Some(match kind {
        ProjectileKind::Arrow => "spell.effects.arrow",
        ProjectileKind::Bolt => "spell.effects.crossbow-bolt",
        ProjectileKind::Knife => "spell.effects.throwing-knife",
        _ => return None,
    })
}

/// A projected shot `id` of `kind` with its tip at `tip`; a thrown knife spins end over end.
#[must_use]
pub fn shot(id: u16, kind: ProjectileKind, tip: Frame, now: f64) -> Option<Instance> {
    let key = shot_key(kind)?;
    let tip = if kind == ProjectileKind::Knife {
        Frame {
            p: tip.p,
            q: qm(tip.q, qa(0, (now * 3.).fract() * TAU)),
        }
    } else {
        tip
    };
    Some(Instance {
        id: SHOT_IDS + u64::from(id),
        key,
        model: model(tip, [1.; 3]),
        clip: None,
        time: 0.,
    })
}

/// Effect `id`'s root or freeze (#956) at `feet`, facing `yaw`: its hold loop `age` seconds in
/// while the zone holds the unit, or its end `ended` seconds in once it broke.
#[must_use]
pub fn hold(id: u64, frost: bool, feet: V, yaw: f64, age: f64, ended: Option<f64>) -> Instance {
    let (key, clip, time) = match (frost, ended) {
        (false, None) => (ROOTS_HOLD, "Loop", age),
        (true, None) => (FROST_HOLD, "Loop", age),
        (false, Some(ended)) => (ROOTS_HOLD_END, "Play", ended),
        (true, Some(ended)) => (FROST_HOLD_END, "Play", ended),
    };
    let frame = Frame {
        p: feet,
        q: qa(1, yaw),
    };
    #[allow(clippy::cast_possible_truncation)]
    Instance {
        id: HOLD_IDS + id * 2 + u64::from(ended.is_some()),
        key,
        model: model(frame, [1.; 3]),
        clip: Some(clip),
        time: time as f32,
    }
}
