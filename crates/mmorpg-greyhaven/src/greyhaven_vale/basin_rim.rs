//! The village basin's rim rock band (#1195 part 4, owner decision Q1 = A): one continuous
//! sculpted band of rock along the basin's outline, in closed segments of about 20 m. Each
//! segment collides as its own authored mesh and climbs by its authored `grip`: rough rock
//! climbs, and the cliff under Stillwater's terrace ([`super::SHEER_LAKE_CLIFF`]) is sheer.
//!
//! The terrain under the band only steps from the valley floor to the rim
//! ([`super::basin::rock_q10`]); the band stands over that step, so its face is the cliff the
//! player sees and climbs, with the six climbs' ledges, landings and cuttings left open as
//! terrain lanes cut into it. `content/greyhaven/authoring/basin_rim.py` generates
//! `content/collision/basin-rim.json` from the terrain and the lanes.

use mmorpg_core::{Grip, StaticCollider, StaticMesh};
use std::sync::LazyLock;

/// One persisted segment of the band.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Persisted {
    id: u32,
    position: [i32; 3],
    vertices: Vec<[i32; 3]>,
    triangles: Vec<[u32; 3]>,
    grip: RockGrip,
}

/// A segment's `grip`: rough rock climbs, sheer rock does not.
#[derive(Clone, Copy, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
enum RockGrip {
    Rock,
    Sheer,
}

static SEGMENTS: LazyLock<Vec<(StaticMesh, RockGrip, StaticCollider)>> = LazyLock::new(|| {
    let persisted: Vec<Persisted> =
        serde_json::from_str(include_str!("../../content/collision/basin-rim.json"))
            .expect("committed basin rim collision JSON is valid");
    persisted
        .into_iter()
        .map(|segment| {
            let mesh = StaticMesh {
                id: segment.id,
                position: segment.position,
                vertices: segment.vertices,
                triangles: segment.triangles,
            };
            let bounds = mesh
                .bounds()
                .expect("committed basin rim segments have bounds");
            (mesh, segment.grip, bounds)
        })
        .collect()
});

/// The band's segments, in order round the basin.
#[must_use]
pub fn collision_meshes() -> Vec<StaticMesh> {
    SEGMENTS.iter().map(|(mesh, ..)| mesh.clone()).collect()
}

/// The climbable segments: every one whose authored `grip` is `rock`.
#[must_use]
pub fn climbable_rock() -> Vec<(u32, Grip)> {
    SEGMENTS
        .iter()
        .filter_map(|(mesh, grip, _)| match grip {
            RockGrip::Rock => Some((mesh.id, Grip::Rock)),
            RockGrip::Sheer => None,
        })
        .collect()
}

/// Whether static mesh `id` is one of the band's segments.
#[must_use]
pub fn is_segment(id: u32) -> bool {
    super::ids::BASIN_RIM.contains(&id)
}

/// Whether the band's rock stands over any corner or the middle of the XZ rectangle
/// `[min, max]` (units): scenery keeps its scatter off it.
#[must_use]
pub fn covers(min: [i32; 2], max: [i32; 2]) -> bool {
    let near = |bounds: &StaticCollider| {
        min[0] <= bounds.position[0] + bounds.half_extents[0]
            && max[0] >= bounds.position[0] - bounds.half_extents[0]
            && min[1] <= bounds.position[2] + bounds.half_extents[2]
            && max[1] >= bounds.position[2] - bounds.half_extents[2]
    };
    if !SEGMENTS.iter().any(|(.., bounds)| near(bounds)) {
        return false;
    }
    let middle = [(min[0] + max[0]) / 2, (min[1] + max[1]) / 2];
    // Under the climbs' lanes the rock lies below the ground, which stays open.
    [min, max, [min[0], max[1]], [max[0], min[1]], middle]
        .into_iter()
        .any(|[x, z]| rock_top([x, z]).is_some_and(|top| top > super::TERRAIN.height_at(x, z)))
}

/// The top of the band over `(x, z)` (units), if it stands there: the highest upward face of
/// its segments. Scenery keeps its scatter off it, and tests find its faces with it.
#[must_use]
pub fn rock_top([x, z]: [i32; 2]) -> Option<i32> {
    SEGMENTS
        .iter()
        .zip(FACES.iter())
        .filter(|((.., bounds), _)| {
            (x - bounds.position[0]).abs() <= bounds.half_extents[0]
                && (z - bounds.position[2]).abs() <= bounds.half_extents[2]
        })
        .filter_map(|(_, faces)| top_of(faces, [x, z]))
        .max()
}

/// One upward face of a segment in absolute units, with its XZ bounds (see [`FACES`]).
struct Face {
    min: [i64; 2],
    max: [i64; 2],
    corners: [[i64; 3]; 3],
    /// Twice the face's signed area on XZ: negative, since the face looks up.
    area: i64,
}

/// Per segment, its upward faces as `super::surface_at` finds them in its mesh, so
/// [`rock_top`] skips a face whose XZ bounds miss the point before testing it exactly (#855:
/// scenery asks for five points of each prop it scatters near the band, about 50 ms in the
/// browser). A point inside a face lies inside its bounds, so the result stays the same.
static FACES: LazyLock<Vec<Vec<Face>>> = LazyLock::new(|| {
    SEGMENTS
        .iter()
        .map(|(mesh, ..)| {
            let point = |index: u32| {
                let v = mesh.vertices[index as usize];
                [
                    i64::from(mesh.position[0] + v[0]),
                    i64::from(mesh.position[1] + v[1]),
                    i64::from(mesh.position[2] + v[2]),
                ]
            };
            mesh.triangles
                .iter()
                .filter_map(|&[a, b, c]| {
                    let [a, b, c] = [point(a), point(b), point(c)];
                    let area = (b[0] - a[0]) * (c[2] - a[2]) - (b[2] - a[2]) * (c[0] - a[0]);
                    (area < 0).then(|| Face {
                        min: [a[0].min(b[0]).min(c[0]), a[2].min(b[2]).min(c[2])],
                        max: [a[0].max(b[0]).max(c[0]), a[2].max(b[2]).max(c[2])],
                        corners: [a, b, c],
                        area,
                    })
                })
                .collect()
        })
        .collect()
});

/// The highest of `faces` over `(x, z)`: `super::surface_at` over the segment they came from.
fn top_of(faces: &[Face], [x, z]: [i32; 2]) -> Option<i32> {
    let (x, z) = (i64::from(x), i64::from(z));
    faces
        .iter()
        .filter(|face| face.min[0] <= x && x <= face.max[0] && face.min[1] <= z && z <= face.max[1])
        .filter_map(|face| {
            let [a, b, c] = face.corners;
            let wa = (b[0] - x) * (c[2] - z) - (b[2] - z) * (c[0] - x);
            let wb = (c[0] - x) * (a[2] - z) - (c[2] - z) * (a[0] - x);
            let wc = face.area - wa - wb;
            if wa > 0 || wb > 0 || wc > 0 {
                return None;
            }
            let y = (wa * a[1] + wb * b[1] + wc * c[1]) / face.area;
            i32::try_from(y).ok()
        })
        .max()
}

#[cfg(test)]
mod tests {
    use super::{SEGMENTS, rock_top};

    /// The indexed faces give the band's top exactly where the plain mesh walk does (#855).
    #[test]
    fn rock_top_matches_the_segments_surface() {
        for (mesh, _, bounds) in SEGMENTS.iter() {
            let [cx, _, cz] = bounds.position;
            let [hx, _, hz] = bounds.half_extents;
            for x in (cx - hx - 7..=cx + hx + 7).step_by(41) {
                for z in (cz - hz - 7..=cz + hz + 7).step_by(41) {
                    let plain = SEGMENTS
                        .iter()
                        .filter(|(.., bounds)| {
                            (x - bounds.position[0]).abs() <= bounds.half_extents[0]
                                && (z - bounds.position[2]).abs() <= bounds.half_extents[2]
                        })
                        .filter_map(|(mesh, ..)| super::super::surface_at(mesh, [x, z]))
                        .max();
                    assert_eq!(rock_top([x, z]), plain, "segment {} at ({x}, {z})", mesh.id);
                }
            }
        }
    }
}
