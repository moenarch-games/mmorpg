//! Immutable authored frame for the shrine modules; these are local layout coordinates.
//! Use the parent shrine module for placed world collision, water and quest metadata.
//! The Sunken Shrine (#274 part 2, owner Q10/Q11): a ruined shrine on a sunken plaza at the
//! bottom of Stillwater Lake, and the flooded cave that runs east from its floor to the altar
//! that holds the Sunken Relic.
//!
//! The terrain is flattened to [`FLOOR_Y`] over the plaza and cave floor. The shrine kit's
//! modules keep their 4 m grid, while repository-authored static meshes form a joined rock cover
//! above them, closing the trench to the lake bed and dry shore. The cave is 64 m long, more
//! than one breath swims there and back, so an authored [`AirPocket`] halfway lets the round
//! trip breathe. Beyond the lake the cave lies under the eastern shore inside its own water
//! volume, whose surface is the shore's ground: on the shore nothing is wet.
//!
//! The shrine is asset-tooling's `shrine-kit` (#431): `content/greyhaven/dressing/sunken-shrine.json`
//! places its modules on this frame's 4 m grid (a 2.4 m round arch with 0.8 m jambs, 0.6 m broken
//! walls, fluted pillars, the carved altar, the cave's tunnel cells and an 8 × 8 m air-pocket room
//! halfway along the 4 m wide cave), and each collides as its kit's declared proxies, generated
//! from the art like every other dressing placement (#683).

use mmorpg_core::{AirPocket, AreaId, WaterVolume};

/// The shore over the cave: the lake terrace's ground (#423).
pub const SHORE_Y: i32 = super::super::basin::TERRACE_Y;
/// The plaza and cave floor height: the lake's 9 m deep centre.
pub const FLOOR_Y: i32 = SHORE_Y - 900;
/// Clear height of the cave under its roof (3 m).
pub const CLEAR: i32 = 300;
/// Clear height of the air-pocket room under its vault (5 m).
pub const ROOM_CLEAR: i32 = 500;
/// The 4 m terrain grid the plaza, the cave and the kit share.
pub const CELL: i32 = 400;

/// Yaws of the kit modules' fronts.
pub use mmorpg_core::trig::facing;

/// The open shrine plaza, `(min, max)` XZ, flattened but not roofed.
pub const PLAZA: ([i32; 2], [i32; 2]) = ([4_400, -6_000], [5_600, -4_800]);
/// The cave floor: from the plaza's east edge (the mouth) to the altar chamber's end wall.
pub const CAVE: ([i32; 2], [i32; 2]) = ([5_600, -5_600], [12_000, -5_200]);
/// The cave's centre line.
pub const CAVE_Z: i32 = -5_400;
/// The altar chamber, the cave's last 4 m: the relic's retrieve area.
pub const ALTAR_CHAMBER: ([i32; 2], [i32; 2]) = ([11_600, -5_600], [12_000, -5_200]);
/// The air-pocket room (asset-tooling#345, owner 2026-10-22): the kit's 8 × 8 m room over the
/// cave's 8th and 9th cells. Over its last 0.8 m at each end shoulders narrow it to the cave.
pub const ROOM: ([i32; 2], [i32; 2]) = ([8_400, -5_800], [9_200, -5_000]);
/// The ground under the room stays flat over the grid vertices around it.
const ROOM_FLOOR: ([i32; 2], [i32; 2]) = ([8_400, -6_000], [9_200, -4_800]);
/// The breathable box: the room's clear interior between its shoulders, up to its vault.
pub const AIR_POCKET: AirPocket = AirPocket {
    min: [8_550, FLOOR_Y, -5_800],
    max: [9_050, FLOOR_Y + ROOM_CLEAR, -5_000],
};

/// The sealed passage beyond the altar (#1019): the cave's former end wall, now the shrine's
/// seal at its start.
pub const PASSAGE: ([i32; 2], [i32; 2]) = ([12_000, -5_600], [12_400, -5_200]);
/// The guardian's vault (#1019): a second 8 × 8 m kit room beyond the passage, dry because the
/// seal held the lake back, then a last tunnel cell to its end wall.
pub const VAULT: ([i32; 2], [i32; 2]) = ([12_400, -5_800], [13_200, -5_000]);
pub const VAULT_END: ([i32; 2], [i32; 2]) = ([13_200, -5_600], [13_600, -5_200]);
/// The ground under the vault stays flat over the grid vertices around it, as under the room.
const VAULT_FLOOR: ([i32; 2], [i32; 2]) = ([12_400, -6_000], [13_200, -4_800]);
/// The seal's stone across the passage's start: 1 m thick, the cave's height and width.
pub const SEAL: ([i32; 3], [i32; 3]) =
    ([12_050, FLOOR_Y + CLEAR / 2, CAVE_Z], [50, CLEAR / 2, 200]);

/// Whether the terrain is flattened to [`FLOOR_Y`] at `(x, z)`: on the plaza, the cave floor,
/// under the air-pocket room, along the sealed passage or under the vault (#1019).
#[must_use]
pub fn flattens(x: i32, z: i32) -> bool {
    [PLAZA, CAVE, ROOM_FLOOR, PASSAGE, VAULT_FLOOR, VAULT_END]
        .iter()
        .any(|(min, max)| (min[0]..=max[0]).contains(&x) && (min[1]..=max[1]).contains(&z))
}

/// The flooded cave beyond the lake: an ellipse over the cave whose surface is the shore's
/// flat ground, with the air pocket. Listed after the lake, which covers the cave's west end.
#[must_use]
pub fn cave_water() -> WaterVolume {
    WaterVolume {
        channel: None,
        name: "Sunken Shrine Cave".to_owned(),
        centre: [8_800, CAVE_Z],
        radii: [3_600, 800],
        surface: SHORE_Y,
        air_pockets: vec![AIR_POCKET],
    }
}

/// The rock cover over the vault (#1019): the room's two cover cells, the cave's last tunnel cell
/// and its end cell, moved beyond the passage; IDs from `first_id`.
#[must_use]
pub fn vault_cover(first_id: u32) -> Vec<mmorpg_core::StaticMesh> {
    let meshes = collision_meshes();
    let cell = |from: i32| {
        meshes
            .iter()
            .find(|mesh| {
                mesh.vertices
                    .iter()
                    .map(|vertex| vertex[0] + mesh.position[0])
                    .min()
                    == Some(from)
            })
            .cloned()
            .expect("the rock cover has a cell there")
    };
    let [room0, room1] = [ROOM.0[0], ROOM.0[0] + CELL];
    let shift = VAULT.0[0] - ROOM.0[0];
    let tail = VAULT_END.0[0] - (CAVE.1[0] - CELL);
    [
        (cell(room0), shift),
        (cell(room1), shift),
        (cell(CAVE.1[0] - CELL), tail),
        (cell(CAVE.1[0]), tail),
    ]
    .into_iter()
    .zip(first_id..)
    .map(|((mut mesh, dx), id)| {
        mesh.id = id;
        mesh.position[0] += dx;
        mesh
    })
    .collect()
}

/// Repository-authored closed rock cover, with the former roof IDs and shared cell edges.
/// The underside keeps the tunnel's clearance and the higher air-room vault.
#[must_use]
pub fn collision_meshes() -> Vec<mmorpg_core::StaticMesh> {
    serde_json::from_str(include_str!("../../../content/collision/sunken-shore.json"))
        .expect("committed Sunken Shrine rock cover is valid")
}

/// The Sunken Shrine's altar chamber (#274), the relic's retrieve area.
pub const SUNKEN_SHRINE: AreaId = AreaId::new(10);
