//! Authored Greyhaven architecture and camp geometry, independent of visual detail.
use mmorpg_core::{StaticCollider, StaticMesh};

/// Small north-entrance hideout: fire, stockade and canvas shelters.
pub const REDBRAND_FIRE: u32 = 65111;
pub const REDBRAND_PALISADES: std::ops::RangeInclusive<u32> = 65112..=65117;
pub const REDBRAND_SHELTERS: std::ops::RangeInclusive<u32> = 65118..=65120;

/// Western watermill, wheel envelope and bank crossing.
pub const BROOK_MILL: std::ops::RangeInclusive<u32> = 65121..=65127;

pub const TOWERS: [[i32; 2]; 4] = [[-2700, -700], [2700, -700], [-3000, 4000], [3100, 4000]];
pub const TOWER_BODIES: std::ops::RangeInclusive<u32> = 65040..=65043;
/// Low talus clusters that break Stillwater's bank silhouette without closing its routes:
/// world dressing whose collision is generated from its art ([`dressing_meshes`], #683).
pub const SHORE_ROCKS: std::ops::RangeInclusive<u32> = 65070..=65093;
/// The mill's walk-off gallery, outside the hoist shaft and clear of the axle housing.
pub const MILL_GALLERY: std::ops::RangeInclusive<u32> = 65103..=65110;

/// The sandstone steading in the Highland Stones (#683.Q1): one collider per placed module of its
/// sandstone cottage and workshop, then its crag-kit rock scar; world dressing whose collision is
/// generated from its art ([`dressing_meshes`]).
pub const SANDSTONE_STEADING: std::ops::RangeInclusive<u32> = 65200..=65258;

/// Leaning rock slabs and their smaller talus pieces at the basin cliff feet: world dressing
/// whose collision is generated from its art ([`dressing_meshes`], #683).
pub const BASIN_ROCKS: std::ops::RangeInclusive<u32> = 65094..=65102;

/// The three climbable crags on the basin rim: world dressing whose collision is generated
/// from its art ([`dressing_meshes`], #683), climbable by their placements' grip
/// ([`dressing_grips`], #1195).
pub const BASIN_CRAGS: std::ops::RangeInclusive<u32> = 65030..=65032;

/// The committed collision generated from the world dressing's art (#683): each placed asset's
/// collision mesh, scaled and turned by its placement by `content/greyhaven/authoring/collision.py`,
/// the one generator. The zone reads only this reviewed output, never the art, so a new art
/// release changes no collision until it is regenerated. Its `generator` and `sources` (the
/// descriptor and bundle digests) are for review only.
#[derive(serde::Deserialize)]
struct Generated {
    meshes: Vec<GeneratedMesh>,
}

/// One generated mesh with its placement's or asset's grip (#1195, #683).
#[derive(Clone, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct GeneratedMesh {
    id: u32,
    position: [i32; 3],
    vertices: Vec<[i32; 3]>,
    triangles: Vec<[u32; 3]>,
    #[serde(default)]
    grip: Option<GripName>,
}

impl GeneratedMesh {
    pub(super) fn into_static(self) -> StaticMesh {
        StaticMesh {
            id: self.id,
            position: self.position,
            vertices: self.vertices,
            triangles: self.triangles,
        }
    }

    /// Its body and grip, if it climbs.
    pub(super) fn climbable(&self) -> Option<(u32, mmorpg_core::Grip)> {
        Some((self.id, self.grip?.climbs()?))
    }
}

/// A generated collider's grip (#1195, #683): sheer does not climb.
#[derive(Clone, Copy, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
enum GripName {
    Rock,
    Timber,
    Ladder,
    Rope,
    Sheer,
}

impl GripName {
    const fn climbs(self) -> Option<mmorpg_core::Grip> {
        match self {
            Self::Rock => Some(mmorpg_core::Grip::Rock),
            Self::Timber => Some(mmorpg_core::Grip::Timber),
            Self::Ladder => Some(mmorpg_core::Grip::Ladder),
            Self::Rope => Some(mmorpg_core::Grip::Rope),
            Self::Sheer => None,
        }
    }
}

static KIT_ROOMS: std::sync::LazyLock<Generated> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!("../../content/collision/kit-rooms.json"))
        .expect("committed walk-in kit collision is valid")
});

/// Walk-in kit interiors draw their own parts over a single generated mesh.
#[must_use]
pub fn is_kit_room(id: u32) -> bool {
    KIT_ROOMS.meshes.iter().any(|room| room.id == id)
}

/// The world dressing's collision, parsed once: its meshes, grips and IDs are read apart.
static GENERATED: std::sync::LazyLock<Generated> = std::sync::LazyLock::new(|| {
    let mut generated: Generated = serde_json::from_str(include_str!(
        "../../content/collision/greyhaven-dressing.json"
    ))
    .expect("committed Greyhaven dressing collision is valid");
    generated.meshes.extend(KIT_ROOMS.meshes.iter().cloned());
    // The terrain refinements' moved placements and added dressing (#1598): the adopted ones'
    // and a candidate's.
    for mesh in &mut generated.meshes {
        if let Some(by) = super::world_changes::moved(mesh.id) {
            mesh.position = [0, 1, 2].map(|axis| mesh.position[axis] + by[axis]);
        }
    }
    for source in super::world_changes::collision_sources() {
        let added: Generated = serde_json::from_str(source)
            .expect("an embedded refinement's dressing collision is valid");
        generated.meshes.extend(added.meshes);
    }
    generated
});

/// Parses the dressing's collision file ahead of its first use.
pub(super) fn load() {
    std::sync::LazyLock::force(&GENERATED);
}

/// The world dressing's generated collision meshes, by collider ID (#683).
#[must_use]
pub fn dressing_meshes() -> Vec<StaticMesh> {
    GENERATED
        .meshes
        .iter()
        .cloned()
        .map(GeneratedMesh::into_static)
        .collect()
}

/// The climbable world dressing (#1195, #683): every generated collider that climbs by its
/// placement's grip or its asset's, with that grip. The setting lives with the art's data, not
/// in a collider-ID range, so what climbs is reviewed with the art and its layout.
#[must_use]
pub fn dressing_grips() -> Vec<(u32, mmorpg_core::Grip)> {
    GENERATED
        .meshes
        .iter()
        .filter_map(GeneratedMesh::climbable)
        .collect()
}

/// Whether collider `id` is a world dressing placement's generated collision (#683): a box with
/// its ID is only that placement's footprint.
#[must_use]
pub fn is_dressing_mesh(id: u32) -> bool {
    static IDS: std::sync::LazyLock<Vec<u32>> = std::sync::LazyLock::new(|| {
        let mut ids: Vec<u32> = GENERATED.meshes.iter().map(|mesh| mesh.id).collect();
        ids.sort_unstable();
        ids
    });
    IDS.binary_search(&id).is_ok()
}

/// Every generated collision mesh but the walk-in roofs: the world dressing's and the
/// structures' (#683).
#[must_use]
pub fn meshes() -> Vec<StaticMesh> {
    // A terrain candidate's moved structures (#1598); the dressing's meshes moved in
    // [`dressing_meshes`].
    let mut structures = super::structures::meshes();
    super::world_changes::move_meshes(&mut structures);
    dressing_meshes().into_iter().chain(structures).collect()
}

/// The art kit dresses these bodies; rock outcrops retain the shared rock material.
#[must_use]
pub fn dresses(id: u32) -> bool {
    id == super::ids::KEEP
        || id == super::ids::WELL
        || id == super::ids::CAVE_THRESHOLD
        || super::ids::PALISADE.contains(&id)
        || super::ids::GATE_POSTS.contains(&id)
        || (65000..=65023).contains(&id)
        || TOWER_BODIES.contains(&id)
        || MILL_GALLERY.contains(&id)
        || BROOK_MILL.contains(&id)
        || REDBRAND_PALISADES.contains(&id)
        || REDBRAND_SHELTERS.contains(&id)
        || (65050..=65069).contains(&id)
        || super::ids::TENTS.contains(&id)
        || super::ids::CRATES.contains(&id)
        || [
            super::ids::BARN,
            super::ids::FARMHOUSE,
            super::ids::WINDMILL,
        ]
        .contains(&id)
}

/// The Redbrand camp's fire pit (#305): its placement, which clients draw and the zone makes
/// collide as drawn ([`super::structures`]).
pub const REDBRAND_FIRE_FOOTPRINT: StaticCollider = StaticCollider {
    id: REDBRAND_FIRE,
    position: [6_900, 1_105, -16_200],
    half_extents: [65, 10, 65],
};

/// The fort's structure boxes as their placements: the palisade, windmill, well and tents are
/// the authored fort's bodies ([`super::structures::footprints`]), so they keep no box; the keep
/// stands on the ground, and the four watchtowers and the camp's fire pit join it. Every one
/// collides as its art draws it ([`super::structures`]), never as these boxes.
pub(super) fn apply(colliders: &mut Vec<StaticCollider>) {
    colliders.retain(|c| {
        !super::ids::PALISADE.contains(&c.id)
            && c.id != super::ids::WINDMILL
            && c.id != super::ids::WELL
            && !super::ids::TENTS.contains(&c.id)
    });
    if let Some(keep) = colliders.iter_mut().find(|c| c.id == super::ids::KEEP) {
        keep.position[1] = keep.half_extents[1];
    }
    colliders.extend(
        TOWERS
            .into_iter()
            .zip(TOWER_BODIES)
            .map(|([x, z], id)| StaticCollider {
                id,
                position: [x, 275, z],
                half_extents: [140, 275, 140],
            }),
    );
    colliders.push(REDBRAND_FIRE_FOOTPRINT);
}
