//! The region's new sub-regions round the first ones (#816): their named areas and their
//! creatures on the existing templates, tougher the further they lie from the Vale. Wolf packs
//! and boars roam Westmere Woods, Southwood and the Crown Foothills, Brown Bears (#889) the
//! deep woods of the first two, with lurkers in Westmere Tarn; Redbrand outriders camp on the
//! Greyfang Approach and hold the Delving Heights' old workings with hill ogres about them;
//! field marauders camp by the Fenwater's ford and on the King's Road Downs among boars and
//! rats. The creatures stand in their areas' files, `content/greyhaven/spawns/<area>.json`
//! (#1575).

use mmorpg_core::{AreaId, StaticCollider, XzBounds};

pub const WESTMERE_WOODS: AreaId = AreaId::new(21);
pub const SOUTHWOOD: AreaId = AreaId::new(22);
pub const CROWN_FOOTHILLS: AreaId = AreaId::new(23);
pub const GREYFANG_APPROACH: AreaId = AreaId::new(24);
pub const DELVING_HEIGHTS: AreaId = AreaId::new(25);
pub const FENWATER_CROSSING: AreaId = AreaId::new(26);
pub const KINGS_ROAD_DOWNS: AreaId = AreaId::new(27);
/// The wild sub-regions' creature spawn IDs.
pub const SPAWN_IDS: std::ops::RangeInclusive<u32> = 1_200..=1_399;

const fn bounds(min: [i32; 2], max: [i32; 2]) -> XzBounds {
    XzBounds { min, max }
}

/// The sub-regions' named areas: each the heart of its sub-region, clear of the first regions'.
pub const AREAS: &[(AreaId, &str, XzBounds)] = &[
    (
        WESTMERE_WOODS,
        "Westmere Woods",
        bounds([-100_000, -20_000], [-42_000, 30_000]),
    ),
    (
        SOUTHWOOD,
        "Southwood",
        bounds([-76_000, 42_000], [-23_000, 96_000]),
    ),
    (
        CROWN_FOOTHILLS,
        "Crown Foothills",
        bounds([-140_000, -90_000], [-56_000, -30_000]),
    ),
    (
        GREYFANG_APPROACH,
        "Greyfang Approach",
        bounds([-35_000, -110_000], [40_000, -64_000]),
    ),
    (
        DELVING_HEIGHTS,
        "Delving Heights",
        bounds([56_000, -115_000], [150_000, -42_000]),
    ),
    (
        FENWATER_CROSSING,
        "Fenwater Crossing",
        bounds([64_000, -20_000], [125_000, 42_000]),
    ),
    (
        KINGS_ROAD_DOWNS,
        "King's Road Downs",
        bounds([22_000, 42_000], [105_000, 100_000]),
    ),
];

pub(super) const REGION: super::Region = super::Region {
    areas: AREAS,
    roads: &[],
    colliders: no_colliders,
};

fn no_colliders() -> Vec<StaticCollider> {
    Vec::new()
}
