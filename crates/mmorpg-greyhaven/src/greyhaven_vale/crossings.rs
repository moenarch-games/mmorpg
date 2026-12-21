//! Footbridges over the region's streams (#828): asset-tooling's `settlement.props.footbridge`
//! (a 9 m plank bridge, its level 6.6 m deck 0.55 m above its ends, 1.2 m sloped ends and
//! post-and-rail sides) where the Delving Track crosses the Delving Run, east of the lookout. The
//! world dressing (`content/greyhaven/dressing/crossings.json`) draws the art, and the bridge
//! collides as the art's own collision (#683): the one collision generator writes the kit's deck,
//! its two sloped ends and its rails into `content/collision/greyhaven-dressing.json` with the
//! placement's collider, the first of [`ids::CROSSINGS`]. Here is only the bridge's placement:
//! the box round it, which scenery keeps clear and never collides.
//!
//! Each bridge runs along X or Z. Its foot height is chosen between its two banks' ground: the
//! higher end sinks a little into the bank and the lower end's starts at most a small step above
//! it.

use super::{Road, ids};
use mmorpg_core::{AreaId, StaticCollider, XzBounds};

/// One footbridge: its centre (XZ), the height its ends stand at and whether it runs along X.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Bridge {
    pub centre: [i32; 2],
    pub foot: i32,
    pub along_x: bool,
}

/// The crossings, in body order.
pub const BRIDGES: [Bridge; 1] = [
    // The Delving Track over the Delving Run, east of the lookout.
    Bridge {
        centre: [70_156, -61_400],
        foot: 4_780,
        along_x: true,
    },
];

/// Half the bridge's length and width and its height to the rails' tops (units), as the kit
/// draws it.
const HALF_LENGTH: i32 = 450;
const HALF_WIDTH: i32 = 115;
const HEIGHT: i32 = 157;

/// Each bridge's placement, one per bridge from [`ids::CROSSINGS`]' start: the box round it,
/// from its foot to its rails' tops. It collides as its art's generated collision.
fn colliders() -> Vec<StaticCollider> {
    (*ids::CROSSINGS.start()..)
        .zip(BRIDGES)
        .map(|(id, bridge)| {
            let [x, z] = bridge.centre;
            StaticCollider {
                id,
                position: [x, bridge.foot + HEIGHT / 2, z],
                half_extents: if bridge.along_x {
                    [HALF_LENGTH, HEIGHT / 2, HALF_WIDTH]
                } else {
                    [HALF_WIDTH, HEIGHT / 2, HALF_LENGTH]
                },
            }
        })
        .collect()
}

/// Whether collider `id` is a footbridge's body, which the bridge's art draws.
#[must_use]
pub fn is_crossing(id: u32) -> bool {
    ids::CROSSINGS.contains(&id)
}

pub const AREAS: &[(AreaId, &str, XzBounds)] = &[];
pub const ROADS: &[Road] = &[];

pub(super) const REGION: super::Region = super::Region {
    areas: AREAS,
    roads: ROADS,
    colliders,
};
