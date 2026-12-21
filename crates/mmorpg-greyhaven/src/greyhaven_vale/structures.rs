//! Greyhaven's structures collide as they are drawn (#683, owner decision 2026-11-29): one
//! generator, `content/greyhaven/authoring/collision.py`, writes the committed
//! `content/collision/structures.json` from the art, and the zone only places it.
//!
//! - The authored fort bundle's bodies (the Outpost's keep, palisade, towers and gates,
//!   Millbrook's barn and windmill, the brook mill, the Hollow camp) are the convex hulls of the
//!   objects its art draws in each body's region (`content/greyhaven/fort-bodies.json`).
//!   The palisade is its stakes, so its top is their pointed crowns and nothing stands on it.
//! - The procedural structures (keeps and towers, barns, windmills, wells, tents, campfires,
//!   palisades, gate posts, gravestones, ruins, the mine entrances, the docks and the placed
//!   cliff rock) are the convex hulls of the parts their models draw (`mmorpg-presentation`'s
//!   `export-structure-parts`).
//! - The walk-in inn's and Elden's house's roofs are one hull of their bundles' roof entries in
//!   the building's frame, solid from the eaves to the ridge over the ceiling; their walls and
//!   furniture are their descriptors' collision boxes ([`walk_in_parts`]).
//!
//! Each such structure's hand-written box stays only as its placement ([`footprints`]): the
//! footprint scenery draws, levels and keeps clear, never a collider. Every structure here is
//! sheer: none climbs.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use super::settlement_props::Part;
use mmorpg_core::{StaticCollider, StaticMesh};

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct Generated {
    walk_in: BTreeMap<String, WalkIn>,
    meshes: Vec<Mesh>,
}

/// A walk-in building in its frame: its roof and its descriptor's walls and furniture.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct WalkIn {
    roof: Shape,
    door: DoorLeaf,
    parts: Vec<Part>,
}

/// A walk-in building's door leaf in its frame: its descriptor's leaf box swung closed and open.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct DoorLeaf {
    closed: Bounds,
    open: Bounds,
}

#[derive(Clone, Copy, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Bounds {
    min: [i32; 3],
    max: [i32; 3],
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Shape {
    vertices: Vec<[i32; 3]>,
    triangles: Vec<[u32; 3]>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Mesh {
    id: u32,
    position: [i32; 3],
    vertices: Vec<[i32; 3]>,
    triangles: Vec<[u32; 3]>,
    /// A climbing aid's grip: the procedural ladders and ropes.
    #[serde(default)]
    grip: Option<AidGrip>,
}

/// The grip of a structure that is a climbing aid (#490, #621, #683).
#[derive(Clone, Copy, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
enum AidGrip {
    Ladder,
    Rope,
}

/// Which drawn objects of the authored fort are which body: each body's region.
#[derive(serde::Deserialize)]
struct FortBodies {
    bodies: Vec<FortBody>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct FortBody {
    id: u32,
    min: [i32; 3],
    max: [i32; 3],
}

static GENERATED: LazyLock<Generated> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../content/collision/structures.json"))
        .expect("committed Greyhaven structure collision is valid")
});

static FORT_BODIES: LazyLock<Vec<StaticCollider>> = LazyLock::new(|| {
    serde_json::from_str::<FortBodies>(include_str!(
        "../../../../content/greyhaven/fort-bodies.json"
    ))
    .expect("committed fort bodies are valid")
    .bodies
    .into_iter()
    .map(|body| StaticCollider {
        id: body.id,
        position: std::array::from_fn(|axis| (body.min[axis] + body.max[axis]) / 2),
        half_extents: std::array::from_fn(|axis| (body.max[axis] - body.min[axis]) / 2),
    })
    .collect()
});

/// Every generated structure's collision, by collider ID.
#[must_use]
pub fn meshes() -> Vec<StaticMesh> {
    GENERATED
        .meshes
        .iter()
        .map(|mesh| StaticMesh {
            id: mesh.id,
            position: mesh.position,
            vertices: mesh.vertices.clone(),
            triangles: mesh.triangles.clone(),
        })
        .collect()
}

/// The generated structures that are climbing aids, with their grips (#683): the ladders and
/// ropes, climbed as what they draw.
#[must_use]
pub fn grips() -> Vec<(u32, mmorpg_core::Grip)> {
    GENERATED
        .meshes
        .iter()
        .filter_map(|mesh| {
            Some((
                mesh.id,
                match mesh.grip? {
                    AidGrip::Ladder => mmorpg_core::Grip::Ladder,
                    AidGrip::Rope => mmorpg_core::Grip::Rope,
                },
            ))
        })
        .collect()
}

/// Whether collider `id` is a generated structure.
#[must_use]
pub fn contains(id: u32) -> bool {
    GENERATED
        .meshes
        .binary_search_by_key(&id, |mesh| mesh.id)
        .is_ok()
}

/// The authored fort's bodies' regions, which their footprints are.
#[must_use]
pub fn fort_bodies() -> &'static [StaticCollider] {
    &FORT_BODIES
}

/// The placements of the generated structures among `boxes`: each structure's footprint, the
/// fort's bodies' regions for theirs, and the box each world dressing placement with its own
/// collision stands at, in ID order. Scenery draws, levels and keeps clear of these; they collide
/// as their generated meshes.
#[must_use]
pub fn footprints(boxes: &[StaticCollider]) -> Vec<StaticCollider> {
    let mut footprints: Vec<_> = boxes
        .iter()
        .filter(|collider| contains(collider.id) || super::fort::is_dressing_mesh(collider.id))
        .filter(|collider| !FORT_BODIES.iter().any(|body| body.id == collider.id))
        .chain(FORT_BODIES.iter())
        .cloned()
        .collect();
    footprints.sort_by_key(|collider| collider.id);
    footprints.dedup_by_key(|collider| collider.id);
    footprints
}

/// A walk-in building's generated roof in its frame at `origin`, turned half a turn about +Y
/// when `half_turn`, as collider `id`.
///
/// # Panics
///
/// When the generated collision has no roof for `bundle`.
#[must_use]
pub fn roof(bundle: &str, id: u32, origin: [i32; 3], half_turn: bool) -> StaticMesh {
    let roof = &GENERATED
        .walk_in
        .get(bundle)
        .unwrap_or_else(|| panic!("no generated roof for {bundle}"))
        .roof;
    StaticMesh {
        id,
        position: origin,
        vertices: roof
            .vertices
            .iter()
            .map(|&[x, y, z]| if half_turn { [-x, y, -z] } else { [x, y, z] })
            .collect(),
        triangles: roof.triangles.clone(),
    }
}

/// A walk-in building's door leaf in its frame, `(closed, open)` as `(min, max)` boxes: its
/// descriptor's leaf, generated from the art (#683).
///
/// # Panics
///
/// When the generated collision has no walk-in building `bundle`.
#[must_use]
pub fn walk_in_door(bundle: &str) -> [([i32; 3], [i32; 3]); 2] {
    let door = &GENERATED
        .walk_in
        .get(bundle)
        .unwrap_or_else(|| panic!("no generated walk-in building {bundle}"))
        .door;
    [door.closed, door.open].map(|bounds| (bounds.min, bounds.max))
}

/// A walk-in building's walls and furniture in its frame (origin at the footprint's base centre,
/// door in the +Z front): its descriptor's collision boxes as the one generator writes them, one
/// part each in the descriptor's order (#683).
///
/// # Panics
///
/// When the generated collision has no walk-in building `bundle`.
#[must_use]
pub fn walk_in_parts(bundle: &str) -> &'static [Part] {
    &GENERATED
        .walk_in
        .get(bundle)
        .unwrap_or_else(|| panic!("no generated walk-in building {bundle}"))
        .parts
}
