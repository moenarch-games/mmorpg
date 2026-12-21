//! A terrain candidate under review (#1394, `docs/TERRAIN_CANDIDATE.md`): height offsets over a
//! block of the zone's grid, and finer ground near water inside it (#1625), embedded only when
//! the build names a candidate file (`MMORPG_TERRAIN_CANDIDATE`, see `build.rs`). An ordinary
//! build embeds nothing and [`apply`] leaves the accepted ground untouched.
//!
//! A candidate build is for review alone. Its ground, and so its content revision, differ from
//! the accepted content's, and a host refuses a world saved under another revision.
//!
//! A candidate may also change the world on the ground (#1598): the files beside its
//! `candidate.bin` ([`WORLD`], [`DRESSING`], [`COLLISION`]), which
//! [`super::world_changes`] applies after the adopted refinements' own. An ordinary build embeds
//! none of them.

use mmorpg_core::{Terrain, TerrainPatch};

include!(concat!(env!("OUT_DIR"), "/terrain-candidate-consts.rs"));

/// The candidate's `world.json`: the brook's level and course, moves, re-placed spawns and
/// evidence, removed dressing. Empty in an ordinary build.
pub(super) const WORLD: &str =
    include_str!(concat!(env!("OUT_DIR"), "/terrain-candidate-world.json"));
/// The candidate's added dressing (`dressing.json`). Empty in an ordinary build.
pub(super) const DRESSING: &str =
    include_str!(concat!(env!("OUT_DIR"), "/terrain-candidate-dressing.json"));
/// The added dressing's generated collision (`collision.json`). Empty in an ordinary build.
pub(super) const COLLISION: &str = include_str!(concat!(
    env!("OUT_DIR"),
    "/terrain-candidate-collision.json"
));

use super::terrain;

const SOURCE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/terrain-candidate.bin"));
/// Version 1 starts with this, then the block's first zone cell and its size as four
/// little-endian `u16` (column, row, columns, rows), then one little-endian `i16` offset in
/// units per sample, row-major.
pub const MAGIC: &[u8; 8] = b"MMTC\x01\0\0\0";
/// Version 2 (#1625) starts with this and the same header and offsets, then the fine patches: a
/// little-endian `u16` count, and per patch its first refined zone cell and its size in cells as
/// four `u16` (column, row, columns, rows), its subdivision as one byte, and one `i16` offset
/// in units per fine sample, row-major, over the coarse ground's bilinear surface
/// ([`TerrainPatch`]). The patches lie inside the block.
pub const MAGIC_FINE: &[u8; 8] = b"MMTC\x02\0\0\0";
const HEADER: usize = MAGIC.len() + 8;

/// Height offsets over the zone-grid block `[column, row]` + `columns` × `rows`, and finer
/// ground over parts of it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Candidate {
    pub cell: [u16; 2],
    pub columns: u16,
    pub rows: u16,
    pub offsets: Vec<i16>,
    /// In zone-grid cells; none in a version 1 file.
    pub patches: Vec<TerrainPatch>,
}

/// Reads little-endian words off the front of a byte slice.
struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn bytes<const N: usize>(&mut self) -> Result<[u8; N], String> {
        let (head, rest) = self
            .0
            .split_first_chunk::<N>()
            .ok_or("the file ends early")?;
        self.0 = rest;
        Ok(*head)
    }

    fn u16(&mut self) -> Result<u16, String> {
        self.bytes().map(u16::from_le_bytes)
    }

    fn i16s(&mut self, count: usize) -> Result<Vec<i16>, String> {
        (0..count)
            .map(|_| self.bytes().map(i16::from_le_bytes))
            .collect()
    }
}

/// Parses a candidate file; `Ok(None)` for the empty file of an ordinary build.
pub fn parse(source: &[u8]) -> Result<Option<Candidate>, String> {
    if source.is_empty() {
        return Ok(None);
    }
    let fine = match source.get(..MAGIC.len()) {
        Some(magic) if magic == MAGIC => false,
        Some(magic) if magic == MAGIC_FINE => true,
        _ => return Err("not a terrain candidate (MMTC version 1 or 2)".to_owned()),
    };
    if source.len() < HEADER {
        return Err("not a terrain candidate (MMTC version 1 or 2)".to_owned());
    }
    let mut read = Reader(&source[MAGIC.len()..]);
    let (cell, columns, rows) = ([read.u16()?, read.u16()?], read.u16()?, read.u16()?);
    let fits = |first: u16, count: u16, limit: u16| {
        count > 0 && u32::from(first) + u32::from(count) <= u32::from(limit)
    };
    if !fits(cell[0], columns, terrain::ZONE_COLUMNS) || !fits(cell[1], rows, terrain::ZONE_ROWS) {
        return Err(format!(
            "block {cell:?} + {columns} × {rows} lies off the zone grid"
        ));
    }
    let samples = usize::from(columns) * usize::from(rows);
    if !fine && read.0.len() != 2 * samples {
        return Err(format!(
            "{} offset bytes for {columns} × {rows} samples",
            read.0.len()
        ));
    }
    let offsets = read.i16s(samples)?;
    let mut patches = Vec::new();
    if fine {
        for _ in 0..read.u16()? {
            let first = [read.u16()?, read.u16()?];
            let cells = [read.u16()?, read.u16()?];
            let [subdivision] = read.bytes::<1>()?;
            // Inside the block: its cells are the block's samples less the last row and column.
            let inside = |axis: usize, start: u16, count: u16| {
                first[axis] >= start
                    && u32::from(first[axis]) + u32::from(cells[axis])
                        < u32::from(start) + u32::from(count)
            };
            if !inside(0, cell[0], columns) || !inside(1, cell[1], rows) || subdivision == 0 {
                return Err(format!(
                    "fine patch {first:?} + {cells:?} lies outside the block"
                ));
            }
            let fine_samples = (usize::from(cells[0]) * usize::from(subdivision) + 1)
                * (usize::from(cells[1]) * usize::from(subdivision) + 1);
            patches.push(TerrainPatch {
                cell: first,
                cells,
                subdivision,
                offsets: read
                    .i16s(fine_samples)?
                    .into_iter()
                    .map(i32::from)
                    .collect(),
            });
        }
        if !read.0.is_empty() {
            return Err(format!("{} bytes after the fine patches", read.0.len()));
        }
    }
    Ok(Some(Candidate {
        cell,
        columns,
        rows,
        offsets,
        patches,
    }))
}

/// Whether this build embeds a candidate.
#[must_use]
pub const fn embedded() -> bool {
    !SOURCE.is_empty()
}

/// Adds the embedded candidate to the zone's `ground`: its offsets to the grid's heights, its
/// fine patches to the grid's.
pub(super) fn apply(ground: &mut Terrain) {
    let candidate = parse(SOURCE).expect("the embedded terrain candidate is valid");
    add(ground, candidate.as_ref());
}

pub(super) fn add(ground: &mut Terrain, candidate: Option<&Candidate>) {
    let Some(candidate) = candidate else {
        return;
    };
    let across = usize::from(terrain::ZONE_COLUMNS);
    let block = usize::from(candidate.columns);
    for (index, &offset) in candidate.offsets.iter().enumerate() {
        let column = usize::from(candidate.cell[0]) + index % block;
        let row = usize::from(candidate.cell[1]) + index / block;
        ground.heights[row * across + column] += i32::from(offset);
    }
    merge_patches(&mut ground.patches, &candidate.patches);
}

/// Lays `new` fine patches over `patches`: a later candidate's fine ground replaces an earlier
/// one's over the same cells, in the grid's order.
pub(super) fn merge_patches(patches: &mut Vec<TerrainPatch>, new: &[TerrainPatch]) {
    if new.is_empty() {
        return;
    }
    patches.retain(|patch| {
        !new.iter().any(|new| {
            (0..2).all(|axis| {
                patch.cell[axis] < new.cell[axis] + new.cells[axis]
                    && new.cell[axis] < patch.cell[axis] + patch.cells[axis]
            })
        })
    });
    patches.extend(new.iter().cloned());
    patches.sort_by_key(|patch| (patch.cell[1], patch.cell[0]));
}

/// The embedded candidate's fine patches (#1625); none in an ordinary build.
#[must_use]
pub(super) fn embedded_patches() -> Vec<TerrainPatch> {
    parse(SOURCE)
        .expect("the embedded terrain candidate is valid")
        .map(|candidate| candidate.patches)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::{Candidate, MAGIC, MAGIC_FINE, TerrainPatch, add, parse, terrain};
    use mmorpg_core::Terrain;

    fn file(cell: [u16; 2], columns: u16, rows: u16, offsets: &[i16]) -> Vec<u8> {
        let mut bytes = MAGIC.to_vec();
        for word in [cell[0], cell[1], columns, rows] {
            bytes.extend(word.to_le_bytes());
        }
        for offset in offsets {
            bytes.extend(offset.to_le_bytes());
        }
        bytes
    }

    fn fine_file(base: &[u8], patches: &[TerrainPatch]) -> Vec<u8> {
        let mut bytes = MAGIC_FINE.to_vec();
        bytes.extend(&base[MAGIC.len()..]);
        bytes.extend(u16::try_from(patches.len()).unwrap().to_le_bytes());
        for patch in patches {
            for word in patch.cell.iter().chain(&patch.cells) {
                bytes.extend(word.to_le_bytes());
            }
            bytes.push(patch.subdivision);
            for &offset in &patch.offsets {
                bytes.extend(i16::try_from(offset).unwrap().to_le_bytes());
            }
        }
        bytes
    }

    fn zone() -> Terrain {
        let across = usize::from(terrain::ZONE_COLUMNS);
        Terrain {
            origin: terrain::ZONE_ORIGIN,
            step: terrain::STEP,
            columns: terrain::ZONE_COLUMNS,
            rows: terrain::ZONE_ROWS,
            heights: vec![100; across * usize::from(terrain::ZONE_ROWS)],
            patches: Vec::new(),
        }
    }

    #[test]
    fn an_ordinary_build_embeds_no_candidate() {
        // CI never sets the variable: the accepted content must be what it tests.
        if std::env::var_os("MMORPG_TERRAIN_CANDIDATE").is_none() {
            assert!(!super::embedded());
        }
        assert_eq!(parse(&[]), Ok(None));
    }

    #[test]
    fn offsets_land_on_their_zone_cells_and_bad_files_are_refused() {
        let candidate = parse(&file([3, 2], 2, 2, &[-40, 0, 7, 120]))
            .unwrap()
            .unwrap();
        assert_eq!(
            candidate,
            Candidate {
                cell: [3, 2],
                columns: 2,
                rows: 2,
                offsets: vec![-40, 0, 7, 120],
                patches: Vec::new(),
            }
        );
        let across = usize::from(terrain::ZONE_COLUMNS);
        let mut ground = zone();
        add(&mut ground, Some(&candidate));
        let heights = &ground.heights;
        assert_eq!(heights[2 * across + 3], 60);
        assert_eq!(heights[2 * across + 4], 100);
        assert_eq!(heights[3 * across + 3], 107);
        assert_eq!(heights[3 * across + 4], 220);
        assert_eq!(heights.iter().filter(|&&height| height != 100).count(), 3);

        for bad in [
            b"MMTC".to_vec(),
            file([0, 0], 0, 1, &[]),
            file([terrain::ZONE_COLUMNS - 1, 0], 2, 1, &[1, 2]),
            file([0, 0], 2, 2, &[1, 2, 3]),
        ] {
            assert!(parse(&bad).is_err(), "{bad:?}");
        }
    }

    /// Version 2 (#1625): a 2 m channel cut 30 cm deep through one 4 m cell inside the block.
    #[test]
    fn fine_patches_join_the_ground_and_patches_off_the_block_are_refused() {
        let base = file([10, 20], 3, 3, &[0; 9]);
        let mut offsets = vec![0; 9];
        offsets[4] = -30;
        let patch = TerrainPatch {
            cell: [11, 21],
            cells: [1, 1],
            subdivision: 2,
            offsets,
        };
        let candidate = parse(&fine_file(&base, std::slice::from_ref(&patch)))
            .unwrap()
            .unwrap();
        assert_eq!(candidate.patches, vec![patch.clone()]);
        let mut ground = zone();
        add(&mut ground, Some(&candidate));
        ground.validate().unwrap();
        let [x, z] = [11, 21].map(|cell| cell * terrain::STEP + terrain::STEP / 2);
        let (x, z) = (x + ground.origin[0], z + ground.origin[1]);
        assert_eq!(ground.height_at(x, z), 70);
        assert_eq!(ground.height_at(x - terrain::STEP / 2, z), 100);

        let mut outside = patch.clone();
        outside.cell = [12, 21];
        let mut short = fine_file(&base, &[patch]);
        short.pop();
        for bad in [fine_file(&base, &[outside]), short] {
            assert!(parse(&bad).is_err());
        }
    }
}
