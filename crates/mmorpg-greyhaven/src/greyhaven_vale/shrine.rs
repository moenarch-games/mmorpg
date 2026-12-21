//! Stillwater's Sunken Shrine, placed with its lake northwest of Greyhaven.
//! The authored module grid stays immutable; one core-owned half-turn places its rock cover,
//! water and areas on the western shore with stable IDs. Its kit modules are world dressing
//! placed there, which collides as generated from the art (#683).

pub mod authored;
pub mod vault;
use super::{ids, lake};
pub use authored::{CELL, CLEAR, FLOOR_Y, ROOM_CLEAR, SHORE_Y, SUNKEN_SHRINE, facing};
use mmorpg_core::{AirPocket, WaterVolume, XzBounds};

pub const PLAZA: ([i32; 2], [i32; 2]) = lake::place_bounds(authored::PLAZA);
pub const CAVE: ([i32; 2], [i32; 2]) = lake::place_bounds(authored::CAVE);
pub const CAVE_Z: i32 = lake::place([0, authored::CAVE_Z])[1];
pub const ALTAR_CHAMBER: ([i32; 2], [i32; 2]) = lake::place_bounds(authored::ALTAR_CHAMBER);
pub const ROOM: ([i32; 2], [i32; 2]) = lake::place_bounds(authored::ROOM);
pub const AIR_POCKET: AirPocket = {
    let (min, max) = lake::place_bounds((
        [authored::AIR_POCKET.min[0], authored::AIR_POCKET.min[2]],
        [authored::AIR_POCKET.max[0], authored::AIR_POCKET.max[2]],
    ));
    AirPocket {
        min: [min[0], authored::AIR_POCKET.min[1], min[1]],
        max: [max[0], authored::AIR_POCKET.max[1], max[1]],
    }
};

#[must_use]
pub fn flattens(x: i32, z: i32) -> bool {
    let [x, z] = lake::place([x, z]);
    authored::flattens(x, z)
}

#[must_use]
pub fn cave_water() -> WaterVolume {
    let mut water = authored::cave_water();
    water.centre = lake::place(water.centre);
    water.air_pockets = vec![AIR_POCKET];
    water
}

/// Whether collider `id` is one of the shrine kit's placed modules (#683): its ruins and altar,
/// its cave's cells and air-pocket room, and the sealed vault's passage, room and end. Each
/// collides as its kit's declared proxies, generated from the art
/// (`content/greyhaven/dressing/sunken-shrine.json`).
#[must_use]
pub fn is_kit_module(id: u32) -> bool {
    ids::SHRINE_RUINS.contains(&id)
        || ids::SHRINE_CAVE_WALLS.contains(&id)
        || ids::SHRINE_VAULT_WALLS.contains(&id)
}

#[must_use]
pub fn collision_meshes() -> Vec<mmorpg_core::StaticMesh> {
    authored::collision_meshes()
        .into_iter()
        .chain(authored::vault_cover(*ids::SHRINE_VAULT_COVER.start()))
        .map(lake::place_mesh)
        .collect()
}

/// The shrine's region adds no colliders: its kit modules collide as the art generates them
/// (#683, [`is_kit_module`]).
pub(super) const REGION: super::Region = super::Region {
    areas: AREAS,
    roads: &[],
    colliders: Vec::new,
};
pub const AREAS: &[(mmorpg_core::AreaId, &str, XzBounds)] = &[(
    SUNKEN_SHRINE,
    "Sunken Shrine",
    XzBounds {
        min: ALTAR_CHAMBER.0,
        max: ALTAR_CHAMBER.1,
    },
)];
