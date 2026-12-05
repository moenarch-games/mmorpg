//! The sun shadows' cost controls on render-engine (#1335), as the browser client sets them
//! through three-lighting (#1083): the scene-wide caster culling and staggered cascades, which
//! sun cascades small detail casts into (`web/src/world/scenery-nodes.ts`,
//! `unit-presenter.ts`) and the skinned units' simplified shadow proxies
//! (`web/src/world/shadow-lod.ts`). Shadow cost only: what a draw is and where it stands is
//! unchanged.
use mmorpg_presentation::lighting;
use render_engine::{
    mesh::MeshData,
    scene::MAX_CASCADES,
    world::{MeshId, World},
};

/// A caster whose box is under this many texels of a cascade casts nothing there
/// (`mmorpg_presentation::lighting`, as the browser).
pub const MIN_CASTER_TEXELS: f32 = lighting::MIN_CASTER_TEXELS;

/// The near cascade is redrawn every frame, the three far ones every other frame each, so a
/// frame draws three of the four; a kept cascade holds its map and matrices (no swimming) and is
/// redrawn early when the view leaves it (`mmorpg_presentation::lighting`, whose first three the
/// browser takes).
pub const CASCADE_UPDATE_INTERVALS: [u32; MAX_CASCADES] = lighting::CASCADE_UPDATE_INTERVALS;

/// Instanced detail (ground cover, handholds, repeated prop pieces) and breakable pieces cast
/// only into the two near cascades: in the far ones they cover less than a texel.
const NEAR_CASCADES: u8 = 2;
/// Brook turf's blades are a centimetre or two wide, under a texel of the second cascade, where
/// they would only add shimmer: the turf casts into the nearest cascade alone.
const NEAREST_CASCADE: u8 = 1;
/// Ground cover whose blades cast only into the nearest cascade.
const THIN_BLADED: [&str; 1] = ["greyhaven-brook-turf"];

/// How many sun cascades, nearest first, the draw `id` casts into. Instance draws are
/// `instances:<chunk>:<cull>[:fallback-<kit>]:<kind>:instance-geometry:<geometry>:<ordinal>`
/// (`mmorpg_presentation`'s `Batcher`); a breakable's pieces are `<breakable>-piece`.
pub fn sun_cascades(id: &str) -> u8 {
    if let Some(instance) = id.strip_prefix("instances:") {
        if instance
            .split(':')
            .any(|segment| THIN_BLADED.contains(&segment))
        {
            NEAREST_CASCADE
        } else {
            NEAR_CASCADES
        }
    } else if id.ends_with("-piece") {
        NEAR_CASCADES
    } else {
        MAX_CASCADES as u8
    }
}

/// A shadow level of detail: about `ratio` of the triangles, within `error` of the mesh's
/// extent (meshoptimizer's relative error).
#[derive(Clone, Copy, Debug)]
struct ShadowLevel {
    ratio: f32,
    error: f32,
}

/// Skinned units' proxies (the browser's `UNIT_SHADOW_LEVELS`): in the near cascade about a
/// third of the triangles (within 0.5 % of the body), in the far ones a tenth (2 %).
const UNIT_SHADOW_LEVELS: [ShadowLevel; 2] = [
    ShadowLevel {
        ratio: 0.3,
        error: 0.005,
    },
    ShadowLevel {
        ratio: 0.1,
        error: 0.02,
    },
];

/// The skinned bind pose `data`'s shadow proxies per sun cascade, uploaded into `world`: the
/// near cascade casts [`UNIT_SHADOW_LEVELS`]' first level, the others its second. A proxy keeps
/// every vertex stream (a skinned proxy needs the same joints and weights) and draws a shorter
/// index; a level that does not simplify casts the one before it, the first the mesh itself.
pub fn unit_proxies(world: &mut World, data: &MeshData) -> [Option<MeshId>; MAX_CASCADES] {
    let [near, far] = index_levels(&data.indices, &data.positions, &UNIT_SHADOW_LEVELS);
    let upload = |world: &mut World, indices: Vec<u32>| {
        world.add_mesh(&MeshData {
            indices,
            ..data.clone()
        })
    };
    let near = near.map(|indices| upload(world, indices));
    let far = far.map(|indices| upload(world, indices)).or(near);
    let mut proxies = [far; MAX_CASCADES];
    proxies[0] = near;
    proxies
}

/// Removes the uploaded `proxies` ([`unit_proxies`]); a mesh may stand in several cascades.
pub fn remove_proxies(world: &mut World, proxies: [Option<MeshId>; MAX_CASCADES]) {
    let mut removed: Vec<MeshId> = Vec::with_capacity(MAX_CASCADES);
    for mesh in proxies.into_iter().flatten() {
        if !removed.contains(&mesh) {
            world.remove_mesh(mesh);
            removed.push(mesh);
        }
    }
}

/// Per level its index over `positions`, each simplified from the one before (cheaper than
/// from the full index); `None` where a level does not simplify (the browser's `indexLevels`).
fn index_levels<const N: usize>(
    indices: &[u32],
    positions: &[render_engine::glam::Vec3],
    levels: &[ShadowLevel; N],
) -> [Option<Vec<u32>>; N] {
    let full = indices.len() / 3;
    let mut from = indices.to_vec();
    levels.map(|level| {
        let ratio = level.ratio * full as f32 / (from.len() / 3).max(1) as f32;
        let simplified = simplified(&from, positions, ratio, level.error);
        if let Some(simplified) = &simplified {
            from.clone_from(simplified);
        }
        simplified
    })
}

/// `indices` simplified to about `ratio` of its triangles within `error`, or `None` when that
/// removes less than a tenth of them (the browser's `simplifiedIndex`).
fn simplified(
    indices: &[u32],
    positions: &[render_engine::glam::Vec3],
    ratio: f32,
    error: f32,
) -> Option<Vec<u32>> {
    if indices.len() < 3 || !indices.len().is_multiple_of(3) {
        return None;
    }
    let target = ((indices.len() as f32 * ratio / 3.) as usize * 3).clamp(3, indices.len());
    let points: Vec<[f32; 3]> = positions.iter().map(|p| p.to_array()).collect();
    let out = simplify(indices, &points, target, error);
    (!out.is_empty() && out.len() * 10 <= indices.len() * 9).then_some(out)
}

/// meshoptimizer's `meshopt_simplify` (default options, relative error).
#[cfg(not(target_arch = "wasm32"))]
fn simplify(indices: &[u32], points: &[[f32; 3]], target: usize, error: f32) -> Vec<u32> {
    let adapter = meshopt::VertexDataAdapter::new(bytemuck::cast_slice(points), 12, 0)
        .expect("tightly packed positions");
    meshopt::simplify(
        indices,
        &adapter,
        target,
        error,
        meshopt::SimplifyOptions::None,
        None,
    )
}

/// Its Rust port in the browser spike (#1291): the C++ library does not build for wasm32.
#[cfg(target_arch = "wasm32")]
fn simplify(indices: &[u32], points: &[[f32; 3]], target: usize, error: f32) -> Vec<u32> {
    let mut out = vec![0; indices.len()];
    let count = meshopt_rs::simplify::simplify(&mut out, indices, points, target, error);
    out.truncate(count);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_detail_casts_into_the_near_cascades_only() {
        let instance = |kind: &str| format!("instances:8m1_-2:detail:{kind}:instance-geometry:3:7");
        assert_eq!(sun_cascades(&instance("handholds")), NEAR_CASCADES);
        assert_eq!(sun_cascades(&instance("greyhaven-fern-understory")), 2);
        assert_eq!(sun_cascades(&instance("greyhaven-brook-turf")), 1);
        assert_eq!(
            sun_cascades("instances:8m0_0:near:fallback-outpost:scenery:instance-geometry:1:0"),
            2
        );
        assert_eq!(sun_cascades("crate-3-piece"), 2);
        assert_eq!(sun_cascades("static-scenery:rev:hash:near"), 4);
        assert_eq!(sun_cascades("player-1-mesh-4"), 4);
    }

    #[test]
    fn a_dense_sphere_simplifies_to_a_third_then_a_tenth() {
        let sphere = MeshData::shape(render_engine::mesh::Shape::Sphere {
            radius: 0.5,
            sectors: 64,
            stacks: 32,
        });
        let [near, far] = index_levels(&sphere.indices, &sphere.positions, &UNIT_SHADOW_LEVELS);
        let triangles = |indices: &Vec<u32>| indices.len() / 3;
        let full = sphere.indices.len() / 3;
        let near = near.expect("the near level simplifies");
        let far = far.expect("the far level simplifies");
        assert!(
            triangles(&near) <= full * 35 / 100,
            "{} of {full}",
            triangles(&near)
        );
        assert!(triangles(&far) < triangles(&near));
        assert!(
            near.iter()
                .chain(&far)
                .all(|&i| (i as usize) < sphere.positions.len())
        );
    }

    #[test]
    fn a_mesh_too_coarse_to_simplify_casts_itself() {
        let cube = MeshData::shape(render_engine::mesh::Shape::Cuboid(
            render_engine::glam::Vec3::new(0.5, 1.0, 1.5),
        ));
        assert!(
            index_levels(&cube.indices, &cube.positions, &UNIT_SHADOW_LEVELS)
                .iter()
                .all(Option::is_none)
        );
    }
}
