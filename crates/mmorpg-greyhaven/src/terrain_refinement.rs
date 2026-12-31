//! Offline terrain refinements of any terrain zone (#1394, #1395, #2088,
//! `docs/TERRAIN_CANDIDATE.md`): reviewed, offline-baked height offsets over a block of a zone's
//! 4 m grid, and finer ground near water inside it (#1625).
//!
//! A zone lists its adopted refinements, committed under
//! `content/<zone>/terrain-refinements/`, as [`Refinements`]; its terrain adds them to the
//! authored ground in order. Each is the reviewed candidate file beside its import record. The
//! record names the ground the offsets were baked over; when that ground has changed since, or
//! the file is not the recorded one, building the terrain fails instead of laying old offsets
//! over new ground.
//!
//! A candidate under review is embedded only when the build names one
//! (`MMORPG_TERRAIN_CANDIDATE`, see `build.rs`), for the zone its `candidate.json` names
//! (Greyhaven when it names none). An ordinary build embeds nothing, and [`Refinements::apply`]
//! lays no candidate. A candidate build is for review alone: its ground, and so its content
//! revision, differ from the accepted content's.

use serde::Deserialize;

use mmorpg_core::rng::{FNV1A, fnv1a};
use mmorpg_core::{Terrain, TerrainPatch};

const CANDIDATE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/terrain-candidate.bin"));
include!(concat!(env!("OUT_DIR"), "/terrain-candidate-zone.rs"));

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

/// Parses a candidate file for a zone grid of `[columns, rows]` samples; `Ok(None)` for the
/// empty file of an ordinary build.
///
/// # Errors
///
/// When the file is not a terrain candidate or its block or patches lie off the grid.
pub fn parse(source: &[u8], grid: [u16; 2]) -> Result<Option<Candidate>, String> {
    if source.is_empty() {
        return Ok(None);
    }
    let fine = match source.get(..MAGIC.len()) {
        Some(magic) if magic == MAGIC => false,
        Some(magic) if magic == MAGIC_FINE => true,
        _ => return Err("not a terrain candidate (MMTC version 1 or 2)".to_owned()),
    };
    let mut read = Reader(&source[MAGIC.len()..]);
    let (cell, columns, rows) = ([read.u16()?, read.u16()?], read.u16()?, read.u16()?);
    let fits = |first: u16, count: u16, limit: u16| {
        count > 0 && u32::from(first) + u32::from(count) <= u32::from(limit)
    };
    if !fits(cell[0], columns, grid[0]) || !fits(cell[1], rows, grid[1]) {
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

/// Adds `candidate` to a zone's `ground`: its offsets to the grid's heights, its fine patches to
/// the grid's.
pub fn add(ground: &mut Terrain, candidate: Option<&Candidate>) {
    let Some(candidate) = candidate else {
        return;
    };
    let across = usize::from(ground.columns);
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
pub fn merge_patches(patches: &mut Vec<TerrainPatch>, new: &[TerrainPatch]) {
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

/// Whether this build embeds a candidate for the zone named `zone` (its directory under
/// `content/`).
#[must_use]
pub fn candidate_embedded(zone: &str) -> bool {
    !CANDIDATE.is_empty() && CANDIDATE_ZONE == zone
}

/// The zone a candidate build's candidate is for; none in an ordinary build.
#[must_use]
pub fn candidate_zone() -> Option<&'static str> {
    (!CANDIDATE.is_empty()).then_some(CANDIDATE_ZONE)
}

/// An adopted refinement's world files, as the reviewed candidate's folder held them (#1598):
/// `world.json` (the brook's level and course, moves, re-placed spawns and evidence, removed
/// dressing), `dressing.json` (added dressing) and `collision.json` (its generated collision).
/// Only Greyhaven's refinements have any so far.
pub struct WorldFiles {
    pub world: &'static str,
    pub dressing: &'static str,
    pub collision: &'static str,
}

/// One adopted refinement: its name, the reviewed candidate file and its import record.
pub struct Refinement {
    pub name: &'static str,
    pub offsets: &'static [u8],
    pub record: &'static str,
    /// The refinement's changes to the world on its ground, from its folder of the same name; a
    /// refinement of the ground alone has none.
    pub world: Option<WorldFiles>,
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
    let hash = values.fold(FNV1A, |hash, value| fnv1a(hash, &value.to_le_bytes()));
    format!("{hash:016x}")
}

/// A zone's adopted refinements, in the order they are applied, over its grid of `grid`
/// samples, and the candidate a candidate build lays on them when it is for this zone.
pub struct Refinements {
    /// The zone's directory under `content/`, as a candidate's `candidate.json` names it.
    pub zone: &'static str,
    pub grid: [u16; 2],
    pub adopted: &'static [Refinement],
}

impl Refinements {
    /// The names of the adopted refinements.
    pub fn names(&self) -> impl Iterator<Item = &'static str> {
        self.adopted.iter().map(|source| source.name)
    }

    /// How many refinements are adopted.
    #[must_use]
    pub const fn count(&self) -> usize {
        self.adopted.len()
    }

    /// Where the adopted refinement `name` stands in the order they are applied.
    #[must_use]
    pub fn position(&self, name: &str) -> Option<usize> {
        self.adopted.iter().position(|source| source.name == name)
    }

    /// The offsets of the adopted refinement `name`.
    #[must_use]
    pub fn offsets(&self, name: &str) -> Option<Candidate> {
        let source = self.adopted.iter().find(|source| source.name == name)?;
        parse(source.offsets, self.grid).ok().flatten()
    }

    /// Every adopted refinement's world files, in the order the refinements are applied, each
    /// with the number of refinements applied before it: the ground its moves were authored on.
    pub fn world_files(&self) -> impl Iterator<Item = (usize, &'static WorldFiles)> {
        self.adopted
            .iter()
            .enumerate()
            .filter_map(|(index, source)| Some((index, source.world.as_ref()?)))
    }

    /// Adds every adopted refinement to the zone grid `ground`, then a candidate build's
    /// candidate for this zone.
    ///
    /// # Panics
    ///
    /// When a refinement's file or the ground under it is not what its record names, or the
    /// embedded candidate is not a valid file for this zone's grid.
    pub fn apply(&self, ground: &mut Terrain) {
        self.apply_up_to(ground, self.adopted.len());
        add(ground, self.embedded_candidate().as_ref());
    }

    /// Adds the first `count` adopted refinements to `ground`, in order.
    ///
    /// # Panics
    ///
    /// As [`Self::apply`].
    pub fn apply_up_to(&self, ground: &mut Terrain, count: usize) {
        for source in &self.adopted[..count] {
            if let Err(error) = self.add(ground, source) {
                panic!(
                    "terrain refinement {}/{}: {error} (docs/TERRAIN_CANDIDATE.md, \"Adopted refinements\")",
                    self.zone, source.name
                );
            }
        }
    }

    /// The fine patches every adopted refinement lays on the zone grid (#1625), in order, then
    /// a candidate build's.
    #[must_use]
    pub fn patches(&self) -> Vec<TerrainPatch> {
        let mut patches = Vec::new();
        for source in self.adopted {
            if let Ok(Some(block)) = parse(source.offsets, self.grid) {
                merge_patches(&mut patches, &block.patches);
            }
        }
        if let Some(candidate) = self.embedded_candidate() {
            merge_patches(&mut patches, &candidate.patches);
        }
        patches
    }

    /// The candidate a candidate build embeds for this zone.
    ///
    /// # Panics
    ///
    /// When the embedded candidate is not a valid file for this zone's grid.
    #[must_use]
    pub fn embedded_candidate(&self) -> Option<Candidate> {
        if !candidate_embedded(self.zone) {
            return None;
        }
        parse(CANDIDATE, self.grid).expect("the embedded terrain candidate is valid")
    }

    /// Adds the adopted refinement `source` to `ground`, after checking its file and the ground
    /// under its block against its record.
    ///
    /// # Errors
    ///
    /// When the file or the ground under the block is not what the record names.
    pub fn add(&self, ground: &mut Terrain, source: &Refinement) -> Result<(), String> {
        let record: Record =
            serde_json::from_str(source.record).map_err(|error| error.to_string())?;
        let block = parse(source.offsets, self.grid)?.ok_or("the offsets file is empty")?;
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
        let across = usize::from(ground.columns);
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
        add(ground, Some(&block));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{Candidate, MAGIC, MAGIC_FINE, TerrainPatch, add, parse};
    use mmorpg_core::Terrain;

    const GRID: [u16; 2] = [40, 30];
    const STEP: i32 = 400;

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
        Terrain {
            origin: [-8_000, -6_000],
            step: STEP,
            columns: GRID[0],
            rows: GRID[1],
            heights: vec![100; usize::from(GRID[0]) * usize::from(GRID[1])],
            patches: Vec::new(),
        }
    }

    #[test]
    fn an_ordinary_build_embeds_no_candidate() {
        // CI never sets the variable: the accepted content must be what it tests.
        if std::env::var_os("MMORPG_TERRAIN_CANDIDATE").is_none() {
            assert_eq!(super::candidate_zone(), None);
        }
        assert_eq!(parse(&[], GRID), Ok(None));
    }

    #[test]
    fn offsets_land_on_their_zone_cells_and_bad_files_are_refused() {
        let candidate = parse(&file([3, 2], 2, 2, &[-40, 0, 7, 120]), GRID)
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
        let across = usize::from(GRID[0]);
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
            file([GRID[0] - 1, 0], 2, 1, &[1, 2]),
            file([0, 0], 2, 2, &[1, 2, 3]),
        ] {
            assert!(parse(&bad, GRID).is_err(), "{bad:?}");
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
        let candidate = parse(&fine_file(&base, std::slice::from_ref(&patch)), GRID)
            .unwrap()
            .unwrap();
        assert_eq!(candidate.patches, vec![patch.clone()]);
        let mut ground = zone();
        add(&mut ground, Some(&candidate));
        ground.validate().unwrap();
        let [x, z] = [11, 21].map(|cell| cell * STEP + STEP / 2);
        let (x, z) = (x + ground.origin[0], z + ground.origin[1]);
        assert_eq!(ground.height_at(x, z), 70);
        assert_eq!(ground.height_at(x - STEP / 2, z), 100);

        let mut outside = patch.clone();
        outside.cell = [12, 21];
        let mut short = fine_file(&base, &[patch]);
        short.pop();
        for bad in [fine_file(&base, &[outside]), short] {
            assert!(parse(&bad, GRID).is_err());
        }
    }
}
