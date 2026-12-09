//! A basic strike's high or low aim, drawn (#1315). The zone aims each strike's slash at the
//! body it meets (`mmorpg_core::trace::aim_pitch`), bending the upper body about its pivot; both
//! clients bend the drawn swing the same way about `spine_01`, toward the unit they show it
//! striking: the camera aim it was pressed with (#1319), or without one the nearest living unit
//! ahead within the strike's reach when it begins. The bend
//! eases in over the wind-up, holds through the contact and eases out after it.

use mmorpg_core::{EntityRef, EntitySnapshot, StrikeVariant, WeaponFamily, ZoneSnapshot, trace};

/// How long the bend holds after the contact, in seconds.
const HOLD_SECONDS: f64 = 0.12;
/// How long it then takes to straighten, in seconds.
const RELEASE_SECONDS: f64 = 0.3;
/// How far past the strike's reach a unit may stand and still draw its aim, in units: a large
/// creature's half width.
const AIM_MARGIN_UNITS: i64 = 150;

/// One strike's drawn bend.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StrikeAim {
    /// Radians, positive up.
    pitch: f64,
    start: f64,
    contact: f64,
}

fn smooth(t: f64) -> f64 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

impl StrikeAim {
    #[must_use]
    pub const fn new(pitch: f64, start: f64, contact: f64) -> Self {
        Self {
            pitch,
            start,
            contact,
        }
    }

    /// The full bend, radians up: what the slash is aimed at.
    #[must_use]
    pub const fn pitch(&self) -> f64 {
        self.pitch
    }

    /// The bend at `seconds`, radians up.
    #[must_use]
    pub fn at(&self, seconds: f64) -> f64 {
        let rise = smooth((seconds - self.start) / (self.contact - self.start).max(0.05));
        let fall = 1. - smooth((seconds - self.contact - HOLD_SECONDS) / RELEASE_SECONDS);
        self.pitch * rise.min(fall)
    }

    /// Whether the bend has straightened.
    #[must_use]
    pub fn done(&self, seconds: f64) -> bool {
        seconds >= self.contact + HOLD_SECONDS + RELEASE_SECONDS
    }
}

/// A strike aim in yaw units (positive up) as radians.
#[must_use]
pub fn radians(aim: i16) -> f64 {
    f64::from(aim) / 65_536. * std::f64::consts::TAU
}

/// The pitch in radians `source` aims its `family` `variant` strike at: toward the nearest
/// other living unit ahead of it within reach, whose body spans `half(unit)[1]` units either
/// side of its centre; level with none, and for a jumping strike, which slams.
#[must_use]
pub fn aim_of(
    snapshot: &ZoneSnapshot,
    source: EntityRef,
    (family, variant): (WeaponFamily, StrikeVariant),
    half: impl Fn(&EntitySnapshot) -> i32,
) -> f64 {
    if variant == StrikeVariant::Jumping {
        return 0.;
    }
    let Some(striker) = snapshot
        .entities
        .iter()
        .find(|unit| unit.entity() == source)
    else {
        return 0.;
    };
    // The slash of the weapon it draws (#1378): a named or great weapon's own.
    let look = mmorpg_core::WeaponLook::of(striker.flags.named_weapon, striker.flags.great_weapon);
    let (sweep, strike) = mmorpg_core::strike_geometry(family, variant, look);
    let reach = i64::from(sweep.reach_units()) + AIM_MARGIN_UNITS;
    let feet = striker.position[1] - mmorpg_core::PLAYER_HALF_EXTENTS_UNITS[1];
    let (dx, dz) = mmorpg_core::trig::direction(striker.facing);
    let target = snapshot
        .entities
        .iter()
        .filter(|unit| unit.entity() != source && !unit.flags.dead)
        .filter_map(|unit| {
            let x = i64::from(unit.position[0] - striker.position[0]);
            let z = i64::from(unit.position[2] - striker.position[2]);
            let distance = x * x + z * z;
            let ahead = x * i64::from(dx) + z * i64::from(dz) > 0;
            (ahead && distance <= reach * reach).then_some((distance, unit))
        })
        .min_by_key(|&(distance, unit)| (distance, unit.entity()));
    target.map_or(0., |(_, unit)| {
        let half = half(unit);
        let pitch = trace::aim_pitch(
            &strike,
            unit.position[1] - half - feet,
            unit.position[1] + half - feet,
        );
        radians(pitch)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bend_eases_in_to_the_contact_holds_and_straightens() {
        let aim = StrikeAim::new(-0.6, 1.0, 1.4);
        assert_eq!(aim.at(1.0), 0.);
        assert!((aim.at(1.4) + 0.6).abs() < 1e-9);
        assert!((aim.at(1.5) + 0.6).abs() < 1e-9);
        assert!(aim.at(1.6) > -0.6 && aim.at(1.6) < 0.);
        assert!(aim.at(2.0).abs() < 1e-9 && aim.done(2.0));
    }
}
