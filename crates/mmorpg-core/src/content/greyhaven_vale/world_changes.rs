//! Changes a terrain refinement makes to the world on its ground (#1598): the brook's level and
//! course, moved structures, re-placed spawns and evidence spots, and world dressing taken away
//! or added with its collision. Each adopted refinement may carry them beside its offsets
//! (`content/greyhaven/terrain-refinements/<name>/`, [`super::refinement`]); a candidate build
//! adds its candidate's (`world.json`, `dressing.json` and `collision.json` beside
//! `candidate.bin`, [`super::candidate`]). They apply in that order: adopted refinements in
//! theirs, then the candidate. Moves add up; a later re-placement, course or level replaces an
//! earlier one; removals and added dressing accumulate.
//!
//! The dressing's collision is what the one collision generator
//! (`content/greyhaven/authoring/collision.py`) wrote from the art.

use std::sync::LazyLock;

use crate::{StaticCollider, StaticMesh};

/// One refinement's changes to the world on its ground (`world.json`).
#[derive(Debug, Default, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct World {
    /// For review only: what the refinement is.
    #[serde(default)]
    #[allow(dead_code)]
    note: String,
    /// The brook's level, read at build time (`build.rs`), and its course ([`brook_course`]).
    #[serde(default)]
    brook: serde_json::Value,
    /// Colliders the refinement moves, with everything placed by them.
    #[serde(default)]
    moves: Vec<Move>,
    /// Dressing placements (by ID) the refinement takes away.
    #[serde(default)]
    remove: Vec<String>,
    /// Authored spawns the refinement stands somewhere else (`content/greyhaven/spawns/`).
    #[serde(default)]
    spawns: Vec<SpawnMove>,
    /// Quests' evidence spots the refinement re-places (`content/greyhaven/quests/`).
    #[serde(default)]
    evidence: Vec<EvidenceMove>,
    /// How many adopted refinements lie under the ground these changes were authored on: the
    /// refinements before this one (not read from the file).
    #[serde(skip)]
    base: usize,
}

/// One re-placed evidence spot: the quest spot `spot` (by name), now at `at`.
#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct EvidenceMove {
    spot: String,
    at: [i32; 3],
    /// For review only: why it moves.
    #[serde(default)]
    #[allow(dead_code)]
    note: String,
}

/// One re-placed spawn: a creature or prop (`creature`) or a person (`npc`) by ID, now at `at`.
#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct SpawnMove {
    #[serde(default)]
    creature: Option<u32>,
    #[serde(default)]
    npc: Option<u32>,
    at: [i32; 2],
    /// For review only: why it moves.
    #[serde(default)]
    #[allow(dead_code)]
    note: String,
}

/// One move: the colliders and generated meshes with the `collider` ID, the dressing placed
/// over it, the parts a closed building derives from it and the dressing placements named in
/// `dressing` move by `by` (units).
#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Move {
    #[serde(default)]
    collider: Option<u32>,
    /// Dressing placements (by ID) that move with it and name no collider of their own.
    #[serde(default)]
    dressing: Vec<String>,
    by: [i32; 3],
    /// For review only: why it moves.
    #[serde(default)]
    #[allow(dead_code)]
    note: String,
}

/// A new course for the Greyhaven Brook (`brook.course` in `world.json`, #1598 candidate 4):
/// its authored points with a waterline half width and centre depth at each, as
/// `landscape.json`'s `villageBed`, and where the stepping stones cross it (`brook.ford`).
#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct BrookCourse {
    pub points: Vec<[i32; 2]>,
    pub bed: Vec<[i32; 2]>,
    #[serde(default)]
    pub ford: Option<[i32; 2]>,
    /// The reach above the course's first point at its own level (`millRace`), if any.
    #[serde(default)]
    pub mill_race: Option<MillRace>,
}

/// A mill race (candidate 4): the brook from the rim's cascade to the western mill's wheel at
/// `surface`, the accepted level, so the brook drops at the wheel instead of lying lower beside
/// the rim's buried rock; `points` with a `bed` each, as [`BrookCourse`]'s.
#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MillRace {
    pub points: Vec<[i32; 2]>,
    pub bed: Vec<[i32; 2]>,
    pub surface: i32,
    /// For review only: why the race keeps its level.
    #[serde(default)]
    #[allow(dead_code)]
    note: String,
}

/// Every refinement's `world.json`, adopted ones first, then the candidate's, each with the
/// number of adopted refinements under the ground it was authored on.
fn world_sources() -> impl Iterator<Item = (usize, &'static str)> {
    super::refinement::world_files()
        .map(|(base, files)| (base, files.world))
        .chain([(super::refinement::count(), super::candidate::WORLD)])
        .filter(|(_, text)| !text.trim().is_empty())
}

static CHANGES: LazyLock<Vec<World>> = LazyLock::new(|| {
    world_sources()
        .map(|(base, text)| World {
            base,
            ..serde_json::from_str(text).expect("an embedded world.json is valid")
        })
        .collect()
});

/// How far the refinements move collider `id`, if any moves it.
#[must_use]
pub fn moved(id: u32) -> Option<[i32; 3]> {
    total(|change| change.collider == Some(id))
}

/// How many adopted refinements lay under the ground where collider `id` stood before the first
/// refinement that moves it, if one does: a moved structure keeps the footing it had there
/// (its art and the foundations laid under it stand at that height).
#[must_use]
pub fn moved_from(id: u32) -> Option<usize> {
    CHANGES
        .iter()
        .find(|world| world.moves.iter().any(|change| change.collider == Some(id)))
        .map(|world| world.base)
}

/// How far the refinements move dressing placement `id` by name, if any does.
#[must_use]
pub fn moved_dressing(id: &str) -> Option<[i32; 3]> {
    total(|change| change.dressing.iter().any(|name| name == id))
}

/// The sum of the moves that `matches`, if any does.
fn total(matches: impl Fn(&Move) -> bool) -> Option<[i32; 3]> {
    CHANGES
        .iter()
        .flat_map(|world| &world.moves)
        .filter(|change| matches(change))
        .map(|change| change.by)
        .reduce(|sum, by| [0, 1, 2].map(|axis| sum[axis] + by[axis]))
}

/// Moves the refinements' moved colliders among `colliders`.
pub(super) fn move_colliders(colliders: &mut [StaticCollider]) {
    for collider in colliders {
        if let Some(by) = moved(collider.id) {
            collider.position = [0, 1, 2].map(|axis| collider.position[axis] + by[axis]);
        }
    }
}

/// Moves the refinements' moved meshes among `meshes`.
pub(super) fn move_meshes(meshes: &mut [StaticMesh]) {
    for mesh in meshes {
        if let Some(by) = moved(mesh.id) {
            mesh.position = [0, 1, 2].map(|axis| mesh.position[axis] + by[axis]);
        }
    }
}

/// The dressing placement IDs the refinements take away.
pub fn removed_dressing() -> impl Iterator<Item = &'static str> {
    CHANGES
        .iter()
        .flat_map(|world| &world.remove)
        .map(String::as_str)
}

/// Where the refinements stand creature or prop spawn `id`, if one re-places it.
#[must_use]
pub fn creature_at(id: u32) -> Option<[i32; 2]> {
    CHANGES
        .iter()
        .flat_map(|world| &world.spawns)
        .filter(|spawn| spawn.creature == Some(id))
        .map(|spawn| spawn.at)
        .last()
}

/// Where the refinements stand person `id`, if one re-places them.
#[must_use]
pub fn npc_at(id: u32) -> Option<[i32; 2]> {
    CHANGES
        .iter()
        .flat_map(|world| &world.spawns)
        .filter(|spawn| spawn.npc == Some(id))
        .map(|spawn| spawn.at)
        .last()
}

/// Where the refinements put evidence spot `name`, if one re-places it.
#[must_use]
pub fn evidence_at(name: &str) -> Option<[i32; 3]> {
    CHANGES
        .iter()
        .flat_map(|world| &world.evidence)
        .filter(|spot| spot.spot == name)
        .map(|spot| spot.at)
        .last()
}

static COURSE: LazyLock<Option<BrookCourse>> = LazyLock::new(|| {
    let course = CHANGES
        .iter()
        .filter_map(|world| world.brook.get("course"))
        .last()?;
    let course: BrookCourse =
        serde_json::from_value(course.clone()).expect("an embedded brook.course is valid");
    let valid = |points: &[[i32; 2]], bed: &[[i32; 2]]| {
        points.len() >= 2 && bed.len() == points.len() && points.windows(2).all(|p| p[0] != p[1])
    };
    assert!(
        valid(&course.points, &course.bed)
            && course
                .mill_race
                .as_ref()
                .is_none_or(|race| valid(&race.points, &race.bed)),
        "a brook course needs connected points with a bed each"
    );
    Some(course)
});

/// The brook's course as the refinements give it, if one moves it; `None` keeps
/// `landscape.json`'s.
#[must_use]
pub fn brook_course() -> Option<&'static BrookCourse> {
    COURSE.as_ref()
}

/// The refinements' added dressing, each a dressing file (`content/greyhaven/dressing/*.json`'s
/// format), adopted ones first.
pub fn dressing_sources() -> impl Iterator<Item = &'static str> {
    super::refinement::world_files()
        .map(|(_, files)| files.dressing)
        .chain([super::candidate::DRESSING])
        .filter(|text| !text.trim().is_empty())
}

/// Whether collider `id` is the collision of dressing the refinements add (#1598: Greyhaven
/// ground 4's walls, flights, fences, abutments and limestone).
#[must_use]
pub fn adds(id: u32) -> bool {
    static IDS: LazyLock<std::collections::BTreeSet<u32>> = LazyLock::new(|| {
        #[derive(serde::Deserialize)]
        struct Mesh {
            id: u32,
        }
        #[derive(serde::Deserialize)]
        struct Generated {
            meshes: Vec<Mesh>,
        }
        collision_sources()
            .flat_map(|source| {
                serde_json::from_str::<Generated>(source)
                    .expect("an embedded refinement's dressing collision is valid")
                    .meshes
            })
            .map(|mesh| mesh.id)
            .collect()
    });
    IDS.contains(&id)
}

/// Whether collider `id` is a house foundation the refinements lay (#1598: the masonry kit's
/// foundations under Greyhaven ground 4's houses 104–106), which a house stands on.
#[must_use]
pub fn is_foundation(id: u32) -> bool {
    static IDS: LazyLock<std::collections::BTreeSet<u32>> = LazyLock::new(|| {
        #[derive(serde::Deserialize)]
        struct Placement {
            asset: String,
            #[serde(default)]
            collider: Option<u32>,
        }
        #[derive(serde::Deserialize)]
        struct Dressing {
            placements: Vec<Placement>,
        }
        dressing_sources()
            .flat_map(|source| {
                serde_json::from_str::<Dressing>(source)
                    .expect("an embedded refinement's dressing is valid")
                    .placements
            })
            .filter(|placed| placed.asset.contains(".kit.foundation"))
            .filter_map(|placed| placed.collider)
            .collect()
    });
    IDS.contains(&id)
}

/// The added dressing's generated collision, each in `content/collision/greyhaven-dressing.json`'s
/// format, adopted ones first.
pub fn collision_sources() -> impl Iterator<Item = &'static str> {
    super::refinement::world_files()
        .map(|(_, files)| files.collision)
        .chain([super::candidate::COLLISION])
        .filter(|text| !text.trim().is_empty())
}
