//! The Outpost kit's buildings collide as they are drawn (#683, owner decision 2026-11-29): the
//! house, smithy and farmhouse compositions' collision is generated from the kit modules'
//! collision proxies by `content/greyhaven/authoring/collision.py` into the committed
//! `content/collision/outpost-buildings.json`, in each composition's frame (origin at the
//! footprint's floor centre, the door in the +Z wall). This places those parts at each
//! building's frame: the walls round the doorway, the corner posts, the triangular gables, the
//! roof's pitched prisms and the chimney, so nothing drawn can be walked through and nothing
//! invisible stands in the way.
//!
//! A walk-in cottage or farmhouse ([`super::cottages`]) leaves its doorway open: each part is
//! its own mesh, so no part's bounds cover the room. A closed Outpost house or the smithy keeps
//! its door shut: the parts within its footprint and the door leaf are one mesh with the house's
//! own collider ID, whose bounds are its footprint up to the ridge, and the corner posts, the
//! chimney and the verges outside it are meshes of their own ([`ids::OUTPOST_HOUSE_PARTS`]).

use std::collections::BTreeMap;
use std::sync::LazyLock;

use super::ids;
use mmorpg_core::{StaticCollider, StaticMesh};

/// The committed generated collision: its `generator` and `sources` (the descriptor and bundle
/// digests) are for review only.
#[derive(serde::Deserialize)]
struct Generated {
    templates: BTreeMap<String, Template>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Template {
    /// The composition's footprint half extents, units.
    half: [i32; 2],
    parts: Vec<Part>,
}

/// One module's collision in the composition's frame, units.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Part {
    /// The module's ID in the composition (`outpost-buildings.json`), for review.
    #[allow(dead_code)]
    module: String,
    part: Role,
    vertices: Vec<[i32; 3]>,
    triangles: Vec<[u32; 3]>,
}

/// Where a part stands: within the footprint, outside it, or the door leaf.
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
enum Role {
    Body,
    Outside,
    Door,
}

static TEMPLATES: LazyLock<BTreeMap<String, Template>> = LazyLock::new(|| {
    serde_json::from_str::<Generated>(include_str!(
        "../../content/collision/outpost-buildings.json"
    ))
    .expect("committed Outpost kit building collision is valid")
    .templates
});

fn template(name: &str) -> &'static Template {
    TEMPLATES
        .get(name)
        .unwrap_or_else(|| panic!("no generated collision for the {name} composition"))
}

/// Where a composition stands: its footprint's floor centre and its quarter turns about +Y
/// (+Z toward +X), as the Outpost layout's.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Frame {
    pub origin: [i32; 3],
    pub quarters: u8,
}

impl Frame {
    /// A frame point turned into the zone's axes, still relative to the origin.
    #[must_use]
    pub const fn turn(&self, [x, y, z]: [i32; 3]) -> [i32; 3] {
        let [x, z] = mmorpg_core::trig::turn_quarters([x, z], self.quarters);
        [x, y, z]
    }

    /// The parts as one mesh at this frame, its position the frame's origin.
    fn mesh<'a>(&self, id: u32, parts: impl IntoIterator<Item = &'a Part>) -> StaticMesh {
        let mut mesh = StaticMesh {
            id,
            position: self.origin,
            vertices: Vec::new(),
            triangles: Vec::new(),
        };
        for part in parts {
            let base = u32::try_from(mesh.vertices.len()).expect("a building's vertices fit");
            mesh.vertices
                .extend(part.vertices.iter().map(|&vertex| self.turn(vertex)));
            mesh.triangles.extend(
                part.triangles
                    .iter()
                    .map(|triangle| triangle.map(|index| base + index)),
            );
        }
        mesh
    }
}

/// The footprint half extents of the composition `template_name` in its frame, units; `None` for
/// a name the kit has no composition of.
#[must_use]
pub fn half(template_name: &str) -> Option<[i32; 2]> {
    TEMPLATES.get(template_name).map(|template| template.half)
}

/// A walk-in composition's parts but its door, each its own mesh with IDs from `first`, in the
/// composition's order.
#[must_use]
pub fn walk_in(template_name: &str, frame: Frame, first: u32) -> Vec<StaticMesh> {
    template(template_name)
        .parts
        .iter()
        .filter(|part| part.part != Role::Door)
        .zip(first..)
        .map(|(part, id)| frame.mesh(id, [part]))
        .collect()
}

/// A walk-in composition's parts' bounds `(min, max)` in its frame, its door left out: the
/// walls and the hearth a camera inside must not see through.
#[must_use]
pub fn walk_in_bounds(template_name: &str) -> Vec<([i32; 3], [i32; 3])> {
    template(template_name)
        .parts
        .iter()
        .filter(|part| part.part != Role::Door)
        .map(|part| super::settlement_props::corners(part.vertices.iter().copied()))
        .collect()
}

/// The closed Outpost houses and the smithy: house 103 is Elden's walk-in home (#158), the
/// layout's houses (60 000 on) are its house prefab.
#[must_use]
pub fn is_closed(id: u32) -> bool {
    id == ids::SMITHY || (104..=106).contains(&id) || (60_000..65_000).contains(&id)
}

/// A closed building's composition: the smithy's own, a house's otherwise.
#[must_use]
pub const fn closed_template(id: u32) -> &'static str {
    if id == ids::SMITHY { "smithy" } else { "house" }
}

/// A closed building's quarter turns: the smithy's door faces the square to the south (+Z), the
/// houses' along the Outpost's north row face it to the north, and a layout house faces north
/// on the row's line (z 28 m) or south of it, south before it.
#[must_use]
pub const fn closed_quarters(id: u32, z: i32) -> u8 {
    let layout_south = id >= 60_000 && id < 65_000 && z < 2_800;
    if id == ids::SMITHY || layout_south {
        0
    } else {
        2
    }
}

/// The first of the eight IDs a closed building's outside parts take.
fn outside_ids(id: u32) -> Option<u32> {
    let slot = match id {
        ids::SMITHY => 0,
        104..=106 => id - 103,
        _ => 4 + id.checked_sub(60_000)?,
    };
    let first = ids::OUTPOST_HOUSE_PARTS.start() + slot * 8;
    (first + 7 <= *ids::OUTPOST_HOUSE_PARTS.end()).then_some(first)
}

/// The frame a closed building's box stands for: its footprint's centre on its bottom.
#[must_use]
pub const fn closed_frame(house: &StaticCollider) -> Frame {
    Frame {
        origin: [
            house.position[0],
            house.position[1] - house.half_extents[1],
            house.position[2],
        ],
        quarters: closed_quarters(house.id, house.position[2]),
    }
}

/// A closed building's collision at `frame`: its footprint's walls, gables, roof and shut door
/// as one mesh with the building's ID, then its corner posts, chimney and verges.
///
/// # Panics
///
/// When `id` is a layout house beyond the reserved [`ids::OUTPOST_HOUSE_PARTS`].
#[must_use]
pub fn closed(id: u32, frame: Frame) -> Vec<StaticMesh> {
    let first = outside_ids(id).expect("the closed building's outside parts have IDs");
    closed_as(closed_template(id), frame, id, first)
}

/// The closed composition `template_name` at `frame` ([`closed`]): one mesh with `id`, then its
/// at most eight outside parts with IDs from `first`.
#[must_use]
pub fn closed_as(template_name: &str, frame: Frame, id: u32, first: u32) -> Vec<StaticMesh> {
    let parts = &template(template_name).parts;
    std::iter::once(frame.mesh(id, parts.iter().filter(|part| part.part != Role::Outside)))
        .chain(
            parts
                .iter()
                .filter(|part| part.part == Role::Outside)
                .zip(first..)
                .map(|(part, id)| frame.mesh(id, [part])),
        )
        .collect()
}

/// Replaces every closed building's box among `colliders` with its collision ([`closed`]).
///
/// # Errors
///
/// When a box's footprint is not its composition's or a layout house has no reserved IDs.
pub fn replace_closed(
    colliders: &mut Vec<StaticCollider>,
) -> Result<Vec<StaticMesh>, mmorpg_core::ZoneError> {
    let mut meshes = Vec::new();
    for house in colliders.iter().filter(|collider| is_closed(collider.id)) {
        let frame = closed_frame(house);
        let [hx, hz] = template(closed_template(house.id)).half;
        let turned = frame.turn([hx, 0, hz]);
        if [house.half_extents[0], house.half_extents[2]] != [turned[0].abs(), turned[2].abs()] {
            return Err(mmorpg_core::ZoneError::new(
                "a closed building's footprint differs from its composition",
            ));
        }
        if outside_ids(house.id).is_none() {
            return Err(mmorpg_core::ZoneError::new(
                "layout house ID beyond the Outpost houses' reserved part IDs",
            ));
        }
        meshes.extend(closed(house.id, frame));
    }
    colliders.retain(|collider| !is_closed(collider.id));
    Ok(meshes)
}

/// Whether collider `id` is an Outpost kit building's part: a closed building's own mesh or
/// its outside parts, or a walk-in house's module ([`ids::COTTAGE_MODULES`]). The kit draws
/// them all; their collision is no surface of its own.
#[must_use]
pub fn is_part(id: u32) -> bool {
    is_closed_part(id) || ids::COTTAGE_MODULES.contains(&id)
}

/// Whether collider `id` is a closed building's own mesh or one of its outside parts.
#[must_use]
pub fn is_closed_part(id: u32) -> bool {
    is_closed(id) || ids::OUTPOST_HOUSE_PARTS.contains(&id)
}
