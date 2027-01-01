//! Greyhaven's adopted terrain refinements (#1395, `docs/TERRAIN_CANDIDATE.md`): reviewed,
//! offline-baked height offsets over a block of the zone's grid, committed under
//! `content/greyhaven/terrain-refinements/` and added to the authored ground through the shared
//! [`crate::terrain_refinement`] code every terrain zone uses. They are content: the zone's one
//! terrain grid, and with it the collider, footing, presentation and content revision, include
//! them.

use super::{candidate, terrain};
use crate::terrain_refinement::{Refinement, Refinements, WorldFiles};
use mmorpg_core::Terrain;

/// Greyhaven's directory under `content/`, as a candidate's `candidate.json` names its zone.
pub const ZONE_DIRECTORY: &str = "greyhaven";

/// An adopted refinement's file under `content/greyhaven/terrain-refinements/`.
macro_rules! refinement_file {
    ($file:literal) => {
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../content/greyhaven/terrain-refinements/",
            $file
        )
    };
}

/// The adopted refinements, in the order they are applied.
const ADOPTED: &[Refinement] = &[
    Refinement {
        name: "delving-heights",
        offsets: include_bytes!(refinement_file!("delving-heights.bin")),
        record: include_str!(refinement_file!("delving-heights.json")),
        world: None,
    },
    // Greyhaven ground 4 (#1598): the whole zone's ground, baked over Delving Heights', with the
    // brook's new course and the world on it (the owner's approval of 2026-12-06).
    Refinement {
        name: "greyhaven-ground-4",
        offsets: include_bytes!(refinement_file!("greyhaven-ground-4.bin")),
        record: include_str!(refinement_file!("greyhaven-ground-4.json")),
        world: Some(WorldFiles {
            world: include_str!(refinement_file!("greyhaven-ground-4/world.json")),
            dressing: include_str!(refinement_file!("greyhaven-ground-4/dressing.json")),
            collision: include_str!(refinement_file!("greyhaven-ground-4/collision.json")),
        }),
    },
    // Delving Heights candidate 2 (#1394, the owner's adoption of 2026-12-07): eroded from the
    // ground before `delving-heights` with a 10 m incision cap and fine ground at 1 m, its
    // offsets over the ground with it. It stacks after Greyhaven ground 4, whose banks in the
    // window it leaves as they are.
    Refinement {
        name: "delving-heights-2",
        offsets: include_bytes!(refinement_file!("delving-heights-2.bin")),
        record: include_str!(refinement_file!("delving-heights-2.json")),
        world: None,
    },
];

/// Greyhaven's refinements over its zone grid.
pub static REFINEMENTS: Refinements = Refinements {
    zone: ZONE_DIRECTORY,
    grid: [terrain::ZONE_COLUMNS, terrain::ZONE_ROWS],
    adopted: ADOPTED,
};

/// Every adopted refinement's world files, in the order the refinements are applied, each with
/// the number of refinements applied before it: the ground its moves were authored on.
pub(super) fn world_files() -> impl Iterator<Item = (usize, &'static WorldFiles)> {
    REFINEMENTS.world_files()
}

/// How many refinements are adopted.
pub(super) const fn count() -> usize {
    REFINEMENTS.count()
}

/// The names of the adopted refinements.
pub fn adopted() -> impl Iterator<Item = &'static str> {
    REFINEMENTS.names()
}

/// The offsets of the adopted refinement `name`.
#[must_use]
pub fn offsets(name: &str) -> Option<candidate::Candidate> {
    REFINEMENTS.offsets(name)
}

/// Adds every adopted refinement to the zone grid `ground`, then a candidate build's candidate
/// for Greyhaven.
///
/// # Panics
///
/// When a refinement's file or the ground under it is not what its record names.
pub(super) fn apply(ground: &mut Terrain) {
    REFINEMENTS.apply(ground);
}

/// Adds the first `count` adopted refinements to `ground`, in order.
///
/// # Panics
///
/// As [`apply`].
pub(super) fn apply_up_to(ground: &mut Terrain, count: usize) {
    REFINEMENTS.apply_up_to(ground, count);
}

/// Where the adopted refinement `name` stands in the order they are applied.
#[must_use]
pub fn position(name: &str) -> Option<usize> {
    REFINEMENTS.position(name)
}

/// The fine patches every adopted refinement and a candidate build's candidate lay on the zone
/// grid (#1625), in order.
pub(super) fn patches() -> Vec<mmorpg_core::TerrainPatch> {
    REFINEMENTS.patches()
}

#[cfg(test)]
mod tests {
    use super::{ADOPTED, REFINEMENTS, adopted, offsets, terrain};
    use crate::greyhaven_vale;
    use crate::terrain_refinement::Refinement;

    #[test]
    fn adopted_refinements_join_the_ground_around_them_without_a_seam() {
        for name in adopted() {
            let block = offsets(name).expect("an adopted refinement parses");
            let (columns, rows) = (usize::from(block.columns), usize::from(block.rows));
            for (index, &offset) in block.offsets.iter().enumerate() {
                let (column, row) = (index % columns, index / columns);
                if column == 0 || row == 0 || column == columns - 1 || row == rows - 1 {
                    assert_eq!(offset, 0, "{name}: edge sample {column}, {row}");
                }
            }
        }
    }

    #[test]
    fn the_terrain_is_the_unrefined_ground_plus_the_adopted_offsets() {
        let (refined, base) = (
            greyhaven_vale::terrain(),
            greyhaven_vale::unrefined_terrain(),
        );
        let across = usize::from(terrain::ZONE_COLUMNS);
        let mut expected = base.heights.clone();
        for name in adopted() {
            let block = offsets(name).unwrap();
            for (index, &offset) in block.offsets.iter().enumerate() {
                let column = usize::from(block.cell[0]) + index % usize::from(block.columns);
                let row = usize::from(block.cell[1]) + index / usize::from(block.columns);
                expected[row * across + column] += i32::from(offset);
            }
        }
        // A candidate build lays its offsets under review on top.
        if !greyhaven_vale::candidate::embedded() {
            assert_eq!(refined.heights, expected);
        }
        assert_ne!(base.heights, expected);
    }

    /// The brook's level `build.rs` reads from the refinements' folders is the one the last
    /// adopted refinement that sets one gives (#1598), and every world folder is an adopted
    /// refinement's.
    #[test]
    fn the_adopted_brook_level_is_the_last_adopted_world_s() {
        let set = ADOPTED
            .iter()
            .rev()
            .filter_map(|source| source.world.as_ref())
            .find_map(|files| {
                let world: serde_json::Value = serde_json::from_str(files.world).unwrap();
                world.pointer("/brook/surface")?.as_i64()
            })
            .map(|surface| i32::try_from(surface).unwrap());
        assert_eq!(greyhaven_vale::candidate::ADOPTED_BROOK_SURFACE, set);
        let folders = std::fs::read_dir(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../content/greyhaven/terrain-refinements"
        ))
        .unwrap()
        .filter_map(Result::ok)
        .filter(|entry| entry.path().is_dir())
        .map(|entry| entry.file_name().into_string().unwrap())
        .collect::<std::collections::BTreeSet<_>>();
        let with_world = ADOPTED
            .iter()
            .filter(|source| source.world.is_some())
            .map(|source| source.name.to_owned())
            .collect();
        assert_eq!(folders, with_world);
        if !greyhaven_vale::candidate::embedded() {
            assert_eq!(greyhaven_vale::brook::SURFACE, set.unwrap_or(-5));
        }
    }

    #[test]
    fn a_refinement_over_changed_ground_or_with_another_file_is_refused() {
        let source = &ADOPTED[0];
        let base = greyhaven_vale::unrefined_terrain();

        let mut edited = base.clone();
        let block = offsets(source.name).unwrap();
        let inside = (usize::from(block.cell[1]) + 5) * usize::from(terrain::ZONE_COLUMNS)
            + usize::from(block.cell[0])
            + 5;
        edited.heights[inside] += 1;
        let error = REFINEMENTS.add(&mut edited, source).unwrap_err();
        assert!(error.contains("changed since it was baked"), "{error}");

        let mut other = source.offsets.to_vec();
        let last = other.len() - 1;
        other[last] ^= 1;
        let swapped = Refinement {
            name: source.name,
            offsets: other.leak(),
            record: source.record,
            world: None,
        };
        let error = REFINEMENTS.add(&mut base.clone(), &swapped).unwrap_err();
        assert!(error.contains("the record names"), "{error}");
    }
}
