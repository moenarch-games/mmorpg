//! The Outpost market square (#421): where both clients draw asset-tooling's
//! `settlement-props`.
//!
//! Shared world dressing supplies each prop's committed transform, including its surface
//! height. The props are static:
//! clients place them once. While a client does not draw them (its bundle has not loaded or
//! failed), the static scene draws [`fallback`] boxes in their place
//! ([`crate::Motion::Fallback`] for [`crate::Kit::SettlementProps`]). Presentation only.
use mmorpg_scenery::Scenery;

use crate::{
    Kit,
    geometry::Affine,
    geometry::matrix,
    geometry::metres,
    lod::EntryLods,
    props::{CANVAS, DARK, IRON, WOOD},
    world_dressing,
};

/// One drawn prop.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Part {
    /// The bundle entry, `settlement.props.<prop>`.
    pub entry: &'static str,
    /// Column-major entry-to-world matrix, metres.
    pub model: [f32; 16],
}

/// The prop entries the clients load, sorted and once each.
#[must_use]
pub fn entries() -> Vec<&'static str> {
    world_dressing::with_prefix("settlement.props.")
        .map(|p| p.asset.as_str())
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect()
}

/// Every placed prop's entry and entry-to-world frame on `scenery`'s drawn surface.
pub(crate) fn frames(scenery: &Scenery) -> Vec<(&'static str, Affine)> {
    world_dressing::placed(scenery)
        .iter()
        .filter(|placed| placed.kit() == Some(Kit::SettlementProps))
        .map(|placed| (placed.asset.as_str(), placed.frame()))
        .collect()
}

/// The props that stand as their [`fallback`] boxes while the client does not draw them: every
/// one but a stand-in (#851) over a procedural structure, which draws itself then.
pub(crate) fn fallback_frames(scenery: &Scenery) -> Vec<(&'static str, Affine)> {
    world_dressing::placed(scenery)
        .iter()
        .filter(|placed| {
            placed.kit() == Some(Kit::SettlementProps) && placed.fallback_collider.is_none()
        })
        .map(|placed| (placed.asset.as_str(), placed.frame()))
        .collect()
}

/// Every placed prop on `scenery`.
#[must_use]
pub fn parts(scenery: &Scenery) -> Vec<Part> {
    frames(scenery)
        .into_iter()
        .map(|(entry, frame)| Part {
            entry,
            model: matrix(frame),
        })
        .collect()
}

/// The authored figure that dresses the three live training targets.
pub const SCARECROW: &str = "settlement.props.scarecrow";

/// The private target dressed by this placement. Decorative scarecrows have no target.
#[must_use]
pub fn training_target(entry: &str, model: &[f32; 16]) -> Option<mmorpg_core::CreatureId> {
    if entry != SCARECROW {
        return None;
    }
    let xz = [model[12], model[14]];
    // Greyhaven's yard and Tarnwick's (#2118), whose dummies stand nowhere near each other's.
    let yards = [
        mmorpg_greyhaven::greyhaven_vale::practice_yard::practice_yard(),
        mmorpg_greyhaven::isendale::practice_yard(),
    ];
    yards
        .iter()
        .flat_map(|yard| &yard.dummies)
        .find_map(|dummy| {
            xz.into_iter()
                .zip(dummy.position)
                .all(|(metres, units)| {
                    (f64::from(metres) * f64::from(mmorpg_core::UNITS_PER_METRE) - f64::from(units))
                        .abs()
                        < 0.5
                })
                .then_some(dummy.id)
        })
}

/// Each prop's one level (the bundle ships only `default`) and its bounds, from the
/// `settlement-descriptor`, which has no `lodSelection`.
///
/// # Errors
///
/// When the descriptor is not JSON or an asset lacks a key or bounds.
pub fn descriptor_lods(descriptor: &str) -> Result<Vec<EntryLods>, String> {
    let descriptor: serde_json::Value =
        serde_json::from_str(descriptor).map_err(|error| error.to_string())?;
    crate::lod::single_level_lods(&descriptor)
}

const SOIL: u32 = 0x6b5a3e;
const STRAW: u32 = 0xc9a94e;

/// The fallback boxes of `entry` in its own frame: the descriptor's solid collision proxies
/// the zone collides with (`mmorpg_greyhaven::greyhaven_vale::market`), as
/// `(centre, half extents, colour)` in metres.
pub(crate) fn fallback(entry: &str) -> Vec<([f64; 3], [f64; 3], u32)> {
    use mmorpg_greyhaven::greyhaven_vale::village_props::proxies;
    // The footbridge (#828) stands in as its deck, end ramps and rails, in its own frame.
    if entry == "settlement.props.footbridge" {
        return vec![
            ([0., 0.51, 0.], [1.1, 0.04, 3.3], WOOD),
            ([0., 0.285, -3.9], [1.1, 0.265, 0.6], WOOD),
            ([0., 0.285, 3.9], [1.1, 0.265, 0.6], WOOD),
            ([-1.05, 0.795, 0.], [0.06, 0.775, 4.5], DARK),
            ([1.05, 0.795, 0.], [0.06, 0.775, 4.5], DARK),
        ];
    }
    // The cottages' furniture (#843), as the boxes of its descriptor's collision proxies.
    let furniture = match entry {
        "settlement.props.bed" => Some(vec![
            ([0., 0.275, 0.], [0.5, 0.275, 1.], WOOD),
            ([0., 0.475, -0.965], [0.5, 0.475, 0.035], DARK),
        ]),
        "settlement.props.table" => Some(vec![([0., 0.38, 0.], [0.7, 0.38, 0.4], WOOD)]),
        "settlement.props.chair" => Some(vec![([0., 0.225, 0.], [0.225, 0.225, 0.225], WOOD)]),
        "settlement.props.chest" => Some(vec![([0., 0.275, 0.], [0.46, 0.275, 0.26], DARK)]),
        // A rug (#891) is walked over and collides not at all: its stand-in is its cloth.
        "settlement.props.rug" => Some(vec![([0., 0.01, 0.], [1., 0.01, 0.65], CANVAS)]),
        "settlement.props.hearth" => Some(vec![
            ([0., 0.565, -0.175], [0.9, 0.565, 0.425], IRON),
            ([0., 1.865, -0.34], [0.7, 0.735, 0.26], IRON),
        ]),
        // The smith's bench (#917): its anvil, quench bucket and tool rack.
        "settlement.props.smith-bench" => Some(vec![
            ([0.075, 0.4, 0.], [0.345, 0.4, 0.27], IRON),
            ([0.58, 0.2, 0.1], [0.21, 0.2, 0.21], WOOD),
            ([-0.87, 0.555, -0.12], [0.43, 0.555, 0.22], WOOD),
        ]),
        _ => None,
    };
    if let Some(boxes) = furniture {
        return boxes;
    }
    let name = entry.strip_prefix("settlement.props.").unwrap_or(entry);
    let colour = match name {
        // These stand in over structures that draw themselves then (#851).
        "well" | "standing-stone" => return Vec::new(),
        "haystack" | "hay-bale" | "scarecrow" | "beehive-skeps" => STRAW,
        "vegetable-bed" | "planter" => SOIL,
        "grain-sacks" | "washing-line" | "stall-awning" | "cloth-bolts" | "bunting"
        | "banner-village" | "pennant-village" | "fishing-nets" => CANVAS,
        "forge" | "well-windlass" | "weather-vane" | "candelabra" | "spit-roast" => IRON,
        "fence" | "signpost" => DARK,
        _ => WOOD,
    };
    proxies(name)
        .iter()
        .map(|(centre, half)| (centre.map(metres), half.map(metres), colour))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_prop_has_a_fallback() {
        let keys = entries();
        let stand_ins = ["settlement.props.well", "settlement.props.standing-stone"];
        assert!(
            keys.iter()
                .all(|key| stand_ins.contains(key) != !fallback(key).is_empty()),
            "{keys:?}"
        );
    }
}
