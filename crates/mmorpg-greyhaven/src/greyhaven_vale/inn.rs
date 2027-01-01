//! The Greyhaven inn (#158): the `greyhaven-inn` kit (`kits/greyhaven-inn.md`), walk-in through a
//! hinged door. Its walls and furniture collide as the bundle descriptor's collision boxes, which
//! the one collision generator writes ([`meshes`], #683), while the solid gabled roof includes
//! its ceiling (`roofs`). The visual floor lies on the flat ground and adds
//! no collider. Coordinates are in the inn frame: origin at the
//! footprint's base centre, door on the +Z front. [`ORIGIN`] places the frame at the former
//! inn block's centre, unrotated, so the door faces the square.

use mmorpg_core::{Door, DoorBox, DoorId, StaticCollider, StaticMesh};

/// The inn frame's origin in the zone, in units.
pub const ORIGIN: [i32; 3] = [1_500, 0, 0];
/// The building's footprint half extents (14 × 6 × 10 m), for presentation and relief.
pub const FOOTPRINT_HALF_EXTENTS: [i32; 3] = [700, 300, 500];
/// The visible ceiling's underside, also the lower face of the authoritative solid roof.
pub const CEILING_UNDERSIDE: i32 = 300;
/// The inn's front door.
pub const DOOR: DoorId = DoorId::new(1);
/// Two chairs on the north side of the third table, facing it (−Z) (#619): `(id, chair x in the
/// inn's frame)`. A sitter's body stands clear behind the chair; its feet draw under the table.
pub const SEATS: [(u32, i32); 2] = [(3, -198), (4, -122)];
/// The chairs' body spot and drawn feet along Z, in the inn's frame.
pub const SEAT_STAND_Z: i32 = 10;
pub const SEAT_ROOT_Z: i32 = -84;

/// The inn bundle, whose descriptor's walls and furniture the generator writes (#683).
const BUNDLE: &str = "greyhaven.inn";

fn to_zone(min: [i32; 3], max: [i32; 3]) -> DoorBox {
    DoorBox {
        position: std::array::from_fn(|axis| ORIGIN[axis] + (min[axis] + max[axis]) / 2),
        half_extents: std::array::from_fn(|axis| (max[axis] - min[axis]) / 2),
    }
}

/// The inn's wall and furniture placements, with IDs from `first_id`: the boxes round its
/// descriptor's parts, which scenery keeps clear. They collide as [`meshes`].
pub(super) fn colliders(first_id: u32) -> Vec<StaticCollider> {
    super::structures::walk_in_parts(BUNDLE)
        .iter()
        .zip(first_id..)
        .map(|(part, id)| {
            let (min, max) = part.bounds();
            let leaf = to_zone(min, max);
            StaticCollider {
                id,
                position: leaf.position,
                half_extents: leaf.half_extents,
            }
        })
        .collect()
}

/// The inn's walls and furniture as they collide: its descriptor's collision boxes, generated
/// from the art (#683), with IDs from `first_id`.
#[must_use]
pub fn meshes(first_id: u32) -> Vec<StaticMesh> {
    super::structures::walk_in_parts(BUNDLE)
        .iter()
        .zip(first_id..)
        .map(|(part, id)| part.placed(id, ORIGIN, 0))
        .collect()
}

/// The front door: closed in the doorway, open swung inward against the left jamb, as its
/// descriptor's leaf (#683).
pub(super) fn door(body: u32) -> Door {
    let [(closed_min, closed_max), (open_min, open_max)] = super::structures::walk_in_door(BUNDLE);
    Door {
        id: DOOR,
        body,
        closed: to_zone(closed_min, closed_max),
        open: to_zone(open_min, open_max),
    }
}
