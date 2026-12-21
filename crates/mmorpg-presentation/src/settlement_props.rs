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
    lod::{EntryLods, Placement},
    world_dressing,
};

/// The bundle entries the clients draw, sorted; [`entries`] derives the same list from the
/// square's content.
pub const ENTRIES: [&str; 74] = [
    "settlement.props.apple-crate",
    "settlement.props.banner-village",
    "settlement.props.bar-counter",
    "settlement.props.barrel",
    "settlement.props.barrel-group",
    "settlement.props.bed",
    "settlement.props.beehive-skeps",
    "settlement.props.bench",
    "settlement.props.bread-basket",
    "settlement.props.bunting",
    "settlement.props.butter-churn",
    "settlement.props.candelabra",
    "settlement.props.candles",
    "settlement.props.cart",
    "settlement.props.cask-rack",
    "settlement.props.chair",
    "settlement.props.cheese-board",
    "settlement.props.chest",
    "settlement.props.chopping-block",
    "settlement.props.cloth-bolts",
    "settlement.props.crate",
    "settlement.props.crate-stack",
    "settlement.props.dresser",
    "settlement.props.feed-trough",
    "settlement.props.fence",
    "settlement.props.firewood",
    "settlement.props.fish-crate",
    "settlement.props.fishing-nets",
    "settlement.props.footbridge",
    "settlement.props.forge",
    "settlement.props.grain-sacks",
    "settlement.props.hanging-meats",
    "settlement.props.hay-bale",
    "settlement.props.haystack",
    "settlement.props.hearth",
    "settlement.props.hen-coop",
    "settlement.props.hide-frame",
    "settlement.props.inn-sign",
    "settlement.props.jar-shelf",
    "settlement.props.jetty",
    "settlement.props.kennel",
    "settlement.props.lantern-post",
    "settlement.props.loom",
    "settlement.props.merchant-scale",
    "settlement.props.pennant-village",
    "settlement.props.planter",
    "settlement.props.plough",
    "settlement.props.potters-wheel",
    "settlement.props.pottery",
    "settlement.props.rowing-boat",
    "settlement.props.rug",
    SCARECROW,
    "settlement.props.settle",
    "settlement.props.shop-sign-baker",
    "settlement.props.shop-sign-smith",
    "settlement.props.shop-sign-tailor",
    "settlement.props.signpost",
    "settlement.props.smith-bench",
    "settlement.props.spit-roast",
    "settlement.props.stall",
    "settlement.props.stall-awning",
    "settlement.props.standing-stone",
    "settlement.props.table",
    "settlement.props.vegetable-bed",
    "settlement.props.wall-shield",
    "settlement.props.washing-line",
    "settlement.props.water-trough",
    "settlement.props.water-wheel",
    "settlement.props.watermill",
    "settlement.props.weather-vane",
    "settlement.props.well",
    "settlement.props.well-windlass",
    "settlement.props.wheelbarrow",
    "settlement.props.windmill",
];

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

/// Every placed prop on `scenery` as the native client's placed-kit library takes it: the
/// props' packaged textures, drawn at their own single level.
#[must_use]
pub fn placements(scenery: &Scenery) -> Vec<Placement> {
    world_dressing::placements(scenery, Kit::SettlementProps)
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
    let yard = mmorpg_greyhaven::greyhaven_vale::practice_yard::practice_yard();
    yard.dummies.iter().find_map(|dummy| {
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

const WOOD: u32 = 0x8d6641;
const DARK: u32 = 0x5f4430;
const CANVAS: u32 = 0xd9cbad;
const IRON: u32 = 0x55585e;
const SOIL: u32 = 0x6b5a3e;
const STRAW: u32 = 0xc9a94e;

/// The fallback boxes of `entry` in its own frame: the descriptor's solid collision proxies
/// the zone collides with (`mmorpg_greyhaven::greyhaven_vale::market`), as
/// `(centre, half extents, colour)` in metres.
pub(crate) fn fallback(entry: &str) -> Vec<([f64; 3], [f64; 3], u32)> {
    use mmorpg_greyhaven::greyhaven_vale::market::Item;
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
    // The villages' clutter (#851), as its proxies in the zone.
    let name = entry.strip_prefix("settlement.props.").unwrap_or(entry);
    let village = {
        use mmorpg_greyhaven::greyhaven_vale::village_props::{PROPS, SETTLEMENT_PROPS, proxies};
        if PROPS
            .iter()
            .chain(&SETTLEMENT_PROPS)
            .any(|prop| prop.name == name)
        {
            proxies(name)
        } else {
            Vec::new()
        }
    };
    if !village.is_empty() {
        let colour = match name {
            "haystack" | "hay-bale" | "scarecrow" | "beehive-skeps" => STRAW,
            "vegetable-bed" => SOIL,
            "grain-sacks" | "washing-line" | "stall-awning" | "cloth-bolts" | "bunting"
            | "banner-village" | "pennant-village" | "fishing-nets" | "rug" => CANVAS,
            "forge" | "well-windlass" | "weather-vane" | "candelabra" | "spit-roast" => IRON,
            _ => WOOD,
        };
        return village
            .iter()
            .map(|(centre, half)| (centre.map(metres), half.map(metres), colour))
            .collect();
    }
    let Some(item) = mmorpg_greyhaven::greyhaven_vale::market::SQUARE
        .iter()
        .map(|(item, ..)| *item)
        .find(|item| entry.strip_prefix("settlement.props.") == Some(item.name()))
    else {
        return Vec::new();
    };
    let colour = match item {
        Item::Fence | Item::Signpost => DARK,
        Item::LanternPost => IRON,
        Item::Planter => SOIL,
        _ => WOOD,
    };
    item.proxies()
        .iter()
        .enumerate()
        .map(|(index, (centre, half))| {
            // A stall's second proxy is its canvas awning.
            let colour = if item == Item::Stall && index == 1 {
                CANVAS
            } else {
                colour
            };
            (centre.map(metres), half.map(metres), colour)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_prop_has_a_fallback() {
        let keys = entries();
        // The market square's ten, the region's footbridge (#828), the cottages' furniture
        // (#843), and the villages' clutter and the wells and stones standing in over the
        // structures (#851), which draw themselves while the props are not drawn, and the second
        // batch (#891), and the smith's bench (#917).
        assert_eq!(keys.len(), 74, "{keys:?}");
        let stand_ins = ["settlement.props.well", "settlement.props.standing-stone"];
        assert!(
            keys.iter()
                .all(|key| stand_ins.contains(key) != !fallback(key).is_empty()),
            "{keys:?}"
        );
    }

    #[test]
    fn entries_match_the_square() {
        assert_eq!(entries(), ENTRIES);
    }
}
