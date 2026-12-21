//! Marshal Elden Greywatch's private home (#158, Atlas 5.1.48): asset-tooling's rolling
//! `greyhaven-marshal-house` building on house 103's 8 × 6 m footprint, entered through a
//! hinged door. Its walls and furniture collide as the bundle descriptor's collision boxes, which
//! the one collision generator writes ([`meshes`], #683); `roofs` supplies a solid roof/ceiling
//! above the room. The visual floor lies on flat ground and adds no collider.
//! Coordinates are in the house frame: origin at the
//! footprint's base centre, door on the +Z front. [`ORIGIN`] places the frame at collider 103's
//! centre, turned half a turn so the door faces the square to the north (−Z).

use mmorpg_core::{Door, DoorBox, DoorId, NpcId, PrivateHome, StaticCollider, StaticMesh};

/// The house frame's origin in the zone, in units.
pub const ORIGIN: [i32; 3] = [-2_400, 0, 3_600];
/// The footprint's half extents (8 × 5 × 6 m), for presentation and relief.
pub const FOOTPRINT_HALF_EXTENTS: [i32; 3] = [400, 250, 300];
/// The visible ceiling's underside, also the lower face of the authoritative solid roof.
pub const CEILING_UNDERSIDE: i32 = 295;
/// The house's front door.
pub const DOOR: DoorId = DoorId::new(2);
/// Its resident.
pub const RESIDENT: NpcId = NpcId::new(1);

/// The house bundle, whose descriptor's walls and furniture the generator writes (#683).
const BUNDLE: &str = "greyhaven.marshal-house";

/// A house-frame XZ point in the zone: the frame is turned half a turn about +Y.
const fn spot([x, z]: [i32; 2]) -> [i32; 2] {
    [ORIGIN[0] - x, ORIGIN[2] - z]
}

fn to_zone(min: [i32; 3], max: [i32; 3]) -> DoorBox {
    let [x0, z0] = spot([max[0], max[2]]);
    let [x1, z1] = spot([min[0], min[2]]);
    let (min, max) = ([x0, ORIGIN[1] + min[1], z0], [x1, ORIGIN[1] + max[1], z1]);
    DoorBox {
        position: std::array::from_fn(|axis| (min[axis] + max[axis]) / 2),
        half_extents: std::array::from_fn(|axis| (max[axis] - min[axis]) / 2),
    }
}

/// The house's wall and furniture placements, with IDs from `first_id`: the boxes round its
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

/// The house's walls and furniture as they collide: its descriptor's collision boxes, generated
/// from the art (#683), turned half a turn into the zone, with IDs from `first_id`.
#[must_use]
pub fn meshes(first_id: u32) -> Vec<StaticMesh> {
    super::structures::walk_in_parts(BUNDLE)
        .iter()
        .zip(first_id..)
        .map(|(part, id)| part.placed(id, ORIGIN, 2 * mmorpg_core::trig::YAW_QUARTER_TURN))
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

/// Outside the door, facing it: where a knock is heard (the descriptor's doorstep spot).
pub const DOORSTEP: [i32; 2] = spot([0, 360]);
/// Just inside the doorway, where Elden answers a knock (the descriptor's doorway spot).
pub const DOORWAY: [i32; 2] = spot([0, 218]);
/// Beside the bed, where Elden sleeps (the descriptor's bedside spot).
pub const BEDSIDE: [i32; 2] = spot([-210, -160]);
/// The middle of the mattress (the descriptor's bed collider): the bed clips (#619) lay Elden on
/// it. Presentation only; the zone keeps him beside the bed.
pub const BED_CENTRE: [i32; 2] = spot([-309, -159]);
/// One step in from the doorway, clear of the open leaf.
const HALL: [i32; 2] = spot([0, 120]);

/// Elden's walk home at dusk from his post south of the keep: down past the tannery to his
/// doorstep, through the door and to his bed (#158, Atlas 5.1.45).
pub(super) fn path() -> Vec<[i32; 2]> {
    // The new western cottage leaves the alley east of it clear.
    vec![
        [-1800, 900],
        [-1800, 2000],
        [-2200, 3100],
        DOORSTEP,
        DOORWAY,
        HALL,
        BEDSIDE,
    ]
}

/// Facing the bed (house −X, zone +X).
pub(super) const BEDSIDE_FACING: u16 = 16_384;

/// Elden's home: a knock wakes him to the doorway, facing out through the door (zone −Z).
pub(super) fn home() -> PrivateHome {
    PrivateHome {
        npc: RESIDENT,
        door: DOOR,
        wake_path: vec![HALL, DOORWAY],
        doorway_facing: 32_768,
        woken_line: "Mm? Who's hammering at this hour... Ah, it's you. If it's news, out with it, \
                     and quickly. An old soldier needs his sleep."
            .into(),
    }
}
