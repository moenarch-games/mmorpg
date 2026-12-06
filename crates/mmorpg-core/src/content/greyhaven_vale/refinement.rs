//! Adopted terrain refinements (#1395, `docs/TERRAIN_CANDIDATE.md`): reviewed, offline-baked height
//! offsets over a block of the zone's grid, committed under `content/greyhaven/terrain-refinements/`
//! and added to the authored ground. They are content: the zone's one terrain grid, and with it
//! the collider, footing, presentation and content revision, include them.
//!
//! Each refinement is the reviewed candidate file ([`candidate`]'s layout) beside its import
//! record. The record names the ground the offsets were baked over; when that ground has changed
//! since, or the file is not the recorded one, building the terrain fails instead of laying old
//! offsets over new ground.

use serde::Deserialize;

use super::{candidate, terrain};
use crate::Terrain;

/// The adopted refinements, in the order they are applied.
const ADOPTED: &[Source] = &[Source {
    name: "delving-heights",
    offsets: include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../content/greyhaven/terrain-refinements/delving-heights.bin"
    )),
    record: include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../content/greyhaven/terrain-refinements/delving-heights.json"
    )),
}];

struct Source {
    name: &'static str,
    offsets: &'static [u8],
    record: &'static str,
}

/// The part of an import record the build checks; the rest is provenance for people.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Record {
    /// [`fingerprint`] of the ground under the block before the refinement, as hexadecimal.
    base_ground: String,
    /// [`fingerprint`] of the offsets, as hexadecimal.
    offsets: String,
}

/// FNV-1a over little-endian values, the identity the import records hold.
fn fingerprint(values: impl Iterator<Item = i32>) -> String {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for value in values {
        for byte in value.to_le_bytes() {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    format!("{hash:016x}")
}

/// The names of the adopted refinements.
pub fn adopted() -> impl Iterator<Item = &'static str> {
    ADOPTED.iter().map(|source| source.name)
}

/// The offsets of the adopted refinement `name`.
#[must_use]
pub fn offsets(name: &str) -> Option<candidate::Candidate> {
    let source = ADOPTED.iter().find(|source| source.name == name)?;
    candidate::parse(source.offsets).ok().flatten()
}

/// Adds every adopted refinement to the zone grid `ground` (its heights row-major,
/// [`terrain::ZONE_COLUMNS`] wide).
///
/// # Panics
///
/// When a refinement's file or the ground under it is not what its record names.
pub(super) fn apply(ground: &mut Terrain) {
    for source in ADOPTED {
        if let Err(error) = add(ground, source) {
            panic!(
                "terrain refinement {}: {error} (docs/TERRAIN_CANDIDATE.md, \"Adopted refinements\")",
                source.name
            );
        }
    }
}

/// The fine patches every adopted refinement lays on the zone grid (#1625), in order.
pub(super) fn patches() -> Vec<crate::TerrainPatch> {
    let mut patches = Vec::new();
    for source in ADOPTED {
        if let Ok(Some(block)) = candidate::parse(source.offsets) {
            candidate::merge_patches(&mut patches, &block.patches);
        }
    }
    patches
}

fn add(ground: &mut Terrain, source: &Source) -> Result<(), String> {
    let record: Record = serde_json::from_str(source.record).map_err(|error| error.to_string())?;
    let block = candidate::parse(source.offsets)?.ok_or("the offsets file is empty")?;
    // A version 2 file's fine patches (#1625) follow the offsets: per patch its first cell,
    // size, subdivision and fine offsets.
    let fine = block.patches.iter().flat_map(|patch| {
        patch
            .cell
            .iter()
            .chain(&patch.cells)
            .map(|&word| i32::from(word))
            .chain([i32::from(patch.subdivision)])
            .chain(patch.offsets.iter().copied())
    });
    let found = fingerprint(
        block
            .offsets
            .iter()
            .map(|&offset| i32::from(offset))
            .chain(fine),
    );
    if found != record.offsets {
        return Err(format!(
            "the offsets are {found}, the record names {}",
            record.offsets
        ));
    }
    let across = usize::from(terrain::ZONE_COLUMNS);
    let (columns, rows) = (usize::from(block.columns), usize::from(block.rows));
    let first = [usize::from(block.cell[0]), usize::from(block.cell[1])];
    let under = (0..rows).flat_map(|row| {
        let start = (first[1] + row) * across + first[0];
        ground.heights[start..start + columns].iter().copied()
    });
    let found = fingerprint(under);
    if found != record.base_ground {
        return Err(format!(
            "the ground under it changed since it was baked ({found}, the record names {}): \
             bake and review it again, or remove it",
            record.base_ground
        ));
    }
    candidate::add(ground, Some(&block));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{ADOPTED, Source, add, adopted, offsets, terrain};
    use crate::content::greyhaven_vale;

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
        let error = add(&mut edited, source).unwrap_err();
        assert!(error.contains("changed since it was baked"), "{error}");

        let mut other = source.offsets.to_vec();
        let last = other.len() - 1;
        other[last] ^= 1;
        let swapped = Source {
            name: source.name,
            offsets: other.leak(),
            record: source.record,
        };
        let error = add(&mut base.clone(), &swapped).unwrap_err();
        assert!(error.contains("the record names"), "{error}");
    }
}
