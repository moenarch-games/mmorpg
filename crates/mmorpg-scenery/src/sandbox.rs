//! Scenery of the combat sandbox (#1783): flat ground and palisades along its walls, nothing
//! else, so the fight stays in view.

use mmorpg_core::sandbox;
use mmorpg_greyhaven::content_for_zone;

use crate::{Prop, PropKind, Scenery};

const WALL_HALF_HEIGHT: i32 = 200;

/// The sandbox's scenery: a palisade on each of its walls.
#[must_use]
pub fn sandbox_scenery() -> Scenery {
    let mut props: Vec<Prop> = sandbox::walls()
        .into_iter()
        .map(|(centre, half)| Prop {
            kind: PropKind::PalisadeSegment,
            position: [centre[0], 0, centre[1]],
            yaw: 0,
            scale_permille: 1_000,
            collider: None,
            half_extents: [half[0], WALL_HALF_HEIGHT, half[1]],
        })
        .collect();
    props.sort_by_key(|prop| (prop.position[0], prop.position[2]));
    let mut scenery = Scenery::flat(content_for_zone(sandbox::ZONE_ID).revision());
    scenery.props = props;
    scenery
}
