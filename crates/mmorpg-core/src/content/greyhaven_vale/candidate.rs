//! A terrain candidate under review (#1394, `docs/TERRAIN_CANDIDATE.md`): height offsets over a
//! block of the zone's grid, embedded only when the build names a candidate file
//! (`MMORPG_TERRAIN_CANDIDATE`, see `build.rs`). An ordinary build embeds nothing and
//! [`apply`] leaves the accepted ground untouched.
//!
//! A candidate build is for review alone. Its ground, and so its content revision, differ from
//! the accepted content's, and a host refuses a world saved under another revision.

use super::terrain;

const SOURCE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/terrain-candidate.bin"));
/// The file starts with this, then the block's first zone cell and its size as four
/// little-endian `u16` (column, row, columns, rows), then one little-endian `i16` offset in
/// units per sample, row-major.
pub const MAGIC: &[u8; 8] = b"MMTC\x01\0\0\0";
const HEADER: usize = MAGIC.len() + 8;

/// Height offsets over the zone-grid block `[column, row]` + `columns` × `rows`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Candidate {
    pub cell: [u16; 2],
    pub columns: u16,
    pub rows: u16,
    pub offsets: Vec<i16>,
}

/// Parses a candidate file; `Ok(None)` for the empty file of an ordinary build.
pub fn parse(source: &[u8]) -> Result<Option<Candidate>, String> {
    if source.is_empty() {
        return Ok(None);
    }
    if source.len() < HEADER || &source[..MAGIC.len()] != MAGIC {
        return Err("not a terrain candidate (MMTC version 1)".to_owned());
    }
    let word = |index: usize| {
        let at = MAGIC.len() + 2 * index;
        u16::from_le_bytes([source[at], source[at + 1]])
    };
    let (cell, columns, rows) = ([word(0), word(1)], word(2), word(3));
    let fits = |first: u16, count: u16, limit: u16| {
        count > 0 && u32::from(first) + u32::from(count) <= u32::from(limit)
    };
    if !fits(cell[0], columns, terrain::ZONE_COLUMNS) || !fits(cell[1], rows, terrain::ZONE_ROWS) {
        return Err(format!(
            "block {cell:?} + {columns} × {rows} lies off the zone grid"
        ));
    }
    let body = &source[HEADER..];
    if body.len() != 2 * usize::from(columns) * usize::from(rows) {
        return Err(format!(
            "{} offset bytes for {columns} × {rows} samples",
            body.len()
        ));
    }
    let offsets = body
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| i16::from_le_bytes(*pair))
        .collect();
    Ok(Some(Candidate {
        cell,
        columns,
        rows,
        offsets,
    }))
}

/// Whether this build embeds a candidate.
#[must_use]
pub const fn embedded() -> bool {
    !SOURCE.is_empty()
}

/// Adds the embedded candidate's offsets to the zone grid's `heights` (row-major,
/// [`terrain::ZONE_COLUMNS`] wide).
pub(super) fn apply(heights: &mut [i32]) {
    let candidate = parse(SOURCE).expect("the embedded terrain candidate is valid");
    add(heights, candidate.as_ref());
}

pub(super) fn add(heights: &mut [i32], candidate: Option<&Candidate>) {
    let Some(candidate) = candidate else {
        return;
    };
    let across = usize::from(terrain::ZONE_COLUMNS);
    let block = usize::from(candidate.columns);
    for (index, &offset) in candidate.offsets.iter().enumerate() {
        let column = usize::from(candidate.cell[0]) + index % block;
        let row = usize::from(candidate.cell[1]) + index / block;
        heights[row * across + column] += i32::from(offset);
    }
}

#[cfg(test)]
mod tests {
    use super::{Candidate, MAGIC, add, parse, terrain};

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
            }
        );
        let across = usize::from(terrain::ZONE_COLUMNS);
        let mut heights = vec![100; across * usize::from(terrain::ZONE_ROWS)];
        add(&mut heights, Some(&candidate));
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
}
