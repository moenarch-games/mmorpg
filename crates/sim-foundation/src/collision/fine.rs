//! Finer ground near water (#1625): blocks of the terrain grid's cells sampled at a fraction of
//! its step, so a stream a few metres wide can have a wet bed and dry banks.
//!
//! A [`TerrainPatch`] refines whole cells of a [`Terrain`]: each cell is cut into `subdivision`
//! × `subdivision` fine cells, and every fine sample holds a height offset in units over the
//! coarse grid's bilinear surface. Inside the patch the ground is bilinear between fine samples.
//! A patch's offsets are zero on its border (except along the grid's own edge, which has no
//! neighbour), so along the border the fine ground is exactly the coarse cell edge both sides
//! share: there is no seam and no step. With no patches, every height is the coarse grid's.
//!
//! The same patches are the ground for every reader: [`Terrain::height_at`] and
//! [`Terrain::low_within`], the physics backends (one fine heightfield per patch, the refined
//! coarse cells removed) and the clients' drawn terrain.

use super::{MAX_TERRAIN_HEIGHT_UNITS, Terrain};
use crate::ZoneError;

/// A patch cuts each cell into at most this many fine cells a side (1 m on the 4 m grid).
pub const MAX_SUBDIVISION: u8 = 4;

/// One block of refined terrain cells (#1625).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TerrainPatch {
    /// The first refined cell: its first sample's `[column, row]` in the terrain grid.
    pub cell: [u16; 2],
    /// Refined cells across (+X) and along (+Z).
    pub cells: [u16; 2],
    /// Fine cells per coarse cell side, 2 to [`MAX_SUBDIVISION`]; the terrain's step divides by it.
    pub subdivision: u8,
    /// Height offsets in units over the coarse bilinear surface, one per fine sample, row by row
    /// along +Z, each row along +X: [`Self::columns`] × [`Self::rows`] of them.
    pub offsets: Vec<i32>,
}

/// What one body's ground reads cost ([`Terrain::read_work`]).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct FineReadWork {
    /// Patches tested for a cell: the height's lookup and the low read's overlap tests.
    pub patch_tests: usize,
    /// Fine samples the low read visited.
    pub fine_samples: usize,
}

impl TerrainPatch {
    /// Fine samples across.
    #[must_use]
    pub fn columns(&self) -> usize {
        usize::from(self.cells[0]) * usize::from(self.subdivision) + 1
    }

    /// Fine samples along.
    #[must_use]
    pub fn rows(&self) -> usize {
        usize::from(self.cells[1]) * usize::from(self.subdivision) + 1
    }

    /// Whether the patch refines the terrain cell whose first sample is `(column, row)`.
    #[must_use]
    pub fn refines(&self, column: i64, row: i64) -> bool {
        let within = |value: i64, first: u16, count: u16| {
            i64::from(first) <= value && value < i64::from(first) + i64::from(count)
        };
        within(column, self.cell[0], self.cells[0]) && within(row, self.cell[1], self.cells[1])
    }

    fn overlaps(&self, other: &Self) -> bool {
        let apart = |axis: usize| {
            u32::from(self.cell[axis]) + u32::from(self.cells[axis]) <= u32::from(other.cell[axis])
                || u32::from(other.cell[axis]) + u32::from(other.cells[axis])
                    <= u32::from(self.cell[axis])
        };
        !apart(0) && !apart(1)
    }
}

impl Terrain {
    /// The patch refining the cell whose first sample is `(column, row)`, if any.
    #[must_use]
    pub fn patch_of(&self, column: i64, row: i64) -> Option<&TerrainPatch> {
        self.patches.iter().find(|patch| patch.refines(column, row))
    }

    /// The work of one body's ground reads at `(x, z)` (`fine-ground-reads` in
    /// `.performance/contract.json`): [`Self::height_at`]'s patch tests, then
    /// [`Self::low_within`]'s over `reach`, and the fine samples the latter reads.
    #[must_use]
    pub fn read_work(&self, x: i32, z: i32, reach: i32) -> FineReadWork {
        let ((column, _), (row, _)) = self.cell_of(x, z);
        let found = self
            .patches
            .iter()
            .position(|patch| patch.refines(column, row));
        let fine_samples = self.low_within_work(x, z, reach).1;
        FineReadWork {
            patch_tests: found.map_or(self.patches.len(), |index| index + 1) + self.patches.len(),
            fine_samples,
        }
    }

    /// The cell holding `(x, z)` (clamped to the grid) and the offsets into it: `(column, fx)`,
    /// `(row, fz)`, as [`Self::height_at`] picks them.
    pub(super) fn cell_of(&self, x: i32, z: i32) -> ((i64, i64), (i64, i64)) {
        let step = i64::from(self.step);
        let local = |value: i32, origin: i32, count: u16| {
            let count = i64::from(count);
            let offset = (i64::from(value) - i64::from(origin)).clamp(0, (count - 1) * step);
            let cell = (offset / step).min(count - 2);
            (cell, offset - cell * step)
        };
        (
            local(x, self.origin[0], self.columns),
            local(z, self.origin[1], self.rows),
        )
    }

    /// The coarse bilinear surface in cell `(column, row)` at `(fx, fz)` units into it, times
    /// `step²`.
    pub(super) fn coarse_scaled(&self, column: i64, row: i64, fx: i64, fz: i64) -> i64 {
        let columns = i64::from(self.columns);
        let step = i64::from(self.step);
        let at =
            |c: i64, r: i64| i64::from(self.heights[usize::try_from(r * columns + c).unwrap_or(0)]);
        let top = at(column, row) * (step - fx) + at(column + 1, row) * fx;
        let bottom = at(column, row + 1) * (step - fx) + at(column + 1, row + 1) * fx;
        top * (step - fz) + bottom * fz
    }

    /// Fine sample `(i, j)` of `patch` times `step²`: the coarse surface there plus its offset.
    fn fine_scaled(&self, patch: &TerrainPatch, i: usize, j: usize) -> i128 {
        let step = i64::from(self.step);
        let fine = step / i64::from(patch.subdivision);
        let along = |first: u16, index: usize, count: u16| {
            let units = i64::from(first) * step + i64::try_from(index).unwrap_or(0) * fine;
            let cell = (units / step).min(i64::from(count) - 2);
            (cell, units - cell * step)
        };
        let (column, fx) = along(patch.cell[0], i, self.columns);
        let (row, fz) = along(patch.cell[1], j, self.rows);
        let offset = patch.offsets[j * patch.columns() + i];
        i128::from(self.coarse_scaled(column, row, fx, fz))
            + i128::from(offset) * i128::from(step * step)
    }

    /// Fine sample `(i, j)` of `patch` in units, exactly (a coarse surface between samples
    /// need not be a whole unit).
    #[must_use]
    #[allow(clippy::cast_precision_loss)]
    pub fn fine_height(&self, patch: &TerrainPatch, i: usize, j: usize) -> f64 {
        let step = f64::from(self.step);
        self.fine_scaled(patch, i, j) as f64 / (step * step)
    }

    /// Every fine sample of `patch` in units ([`Self::fine_height`]), row by row.
    #[must_use]
    pub fn fine_heights(&self, patch: &TerrainPatch) -> Vec<f64> {
        (0..patch.rows())
            .flat_map(|j| (0..patch.columns()).map(move |i| (i, j)))
            .map(|(i, j)| self.fine_height(patch, i, j))
            .collect()
    }

    /// The XZ position (units) of `patch`'s first fine sample and its fine step.
    #[must_use]
    pub fn fine_origin(&self, patch: &TerrainPatch) -> ([i32; 2], i32) {
        (
            [
                self.origin[0] + i32::from(patch.cell[0]) * self.step,
                self.origin[1] + i32::from(patch.cell[1]) * self.step,
            ],
            self.step / i32::from(patch.subdivision),
        )
    }

    /// The fine cell of `patch` holding the point `(fx, fz)` units into coarse cell
    /// `(column, row)`, and the offsets into that fine cell.
    fn fine_cell(
        &self,
        patch: &TerrainPatch,
        (column, fx): (i64, i64),
        (row, fz): (i64, i64),
    ) -> ((usize, i64), (usize, i64)) {
        let step = i64::from(self.step);
        let fine = step / i64::from(patch.subdivision);
        let local = |cell: i64, first: u16, offset: i64, count: usize| {
            let units = (cell - i64::from(first)) * step + offset;
            let index = (units / fine).min(i64::try_from(count).unwrap_or(2) - 2);
            (usize::try_from(index).unwrap_or(0), units - index * fine)
        };
        (
            local(column, patch.cell[0], fx, patch.columns()),
            local(row, patch.cell[1], fz, patch.rows()),
        )
    }

    /// The ground at `(fx, fz)` into coarse cell `(column, row)` of a refined cell, in units
    /// (truncated like the coarse surface, which it equals where the offsets are zero).
    pub(super) fn fine_height_at(&self, patch: &TerrainPatch, x: (i64, i64), z: (i64, i64)) -> i32 {
        let ((i, fx), (j, fz)) = self.fine_cell(patch, x, z);
        let step = i128::from(self.step);
        let fine = step / i128::from(patch.subdivision);
        let (fx, fz) = (i128::from(fx), i128::from(fz));
        let at = |di: usize, dj: usize| self.fine_scaled(patch, i + di, j + dj);
        let top = at(0, 0) * (fine - fx) + at(1, 0) * fx;
        let bottom = at(0, 1) * (fine - fx) + at(1, 1) * fx;
        let scaled = top * (fine - fz) + bottom * fz;
        i32::try_from(scaled / (step * step * fine * fine)).unwrap_or(0)
    }

    /// The heights (units) of the corners of the grid cell holding `(x, z)`, the fine cell where
    /// a patch refines it: its ground, triangulated or bilinear, lies between their extremes.
    #[must_use]
    #[allow(clippy::cast_precision_loss)]
    pub fn cell_corners(&self, x: i32, z: i32) -> [f64; 4] {
        let (column, row) = self.cell_of(x, z);
        if let Some(patch) = self.patch_of(column.0, row.0) {
            let ((i, _), (j, _)) = self.fine_cell(patch, column, row);
            return [(0, 0), (1, 0), (0, 1), (1, 1)]
                .map(|(di, dj)| self.fine_height(patch, i + di, j + dj));
        }
        let columns = i64::from(self.columns);
        [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(dc, dr)| {
            let index = (row.0 + dr) * columns + column.0 + dc;
            f64::from(self.heights[usize::try_from(index).unwrap_or(0)])
        })
    }

    /// The lowest fine sample (floored to a unit) of the refined cells among coarse cells
    /// `columns` × `rows`, if any is refined, and how many fine samples it read.
    pub(super) fn fine_low(
        &self,
        columns: std::ops::RangeInclusive<i64>,
        rows: std::ops::RangeInclusive<i64>,
    ) -> (Option<i32>, usize) {
        let step = i128::from(self.step) * i128::from(self.step);
        let (mut low, mut visited) = (None::<i32>, 0);
        for patch in &self.patches {
            let clip = |range: &std::ops::RangeInclusive<i64>, first: u16, count: u16| {
                let lo = (*range.start()).max(i64::from(first));
                let hi = (*range.end()).min(i64::from(first) + i64::from(count) - 1);
                (lo <= hi).then_some((lo, hi))
            };
            let (Some((c0, c1)), Some((r0, r1))) = (
                clip(&columns, patch.cell[0], patch.cells[0]),
                clip(&rows, patch.cell[1], patch.cells[1]),
            ) else {
                continue;
            };
            let sub = i64::from(patch.subdivision);
            let fine = |cell: i64, first: u16| usize::try_from((cell - i64::from(first)) * sub);
            let (Ok(i0), Ok(i1), Ok(j0), Ok(j1)) = (
                fine(c0, patch.cell[0]),
                fine(c1 + 1, patch.cell[0]),
                fine(r0, patch.cell[1]),
                fine(r1 + 1, patch.cell[1]),
            ) else {
                continue;
            };
            for j in j0..=j1 {
                for i in i0..=i1 {
                    let height = self.fine_scaled(patch, i, j).div_euclid(step);
                    let height = i32::try_from(height).unwrap_or(i32::MIN);
                    low = Some(low.map_or(height, |low| low.min(height)));
                    visited += 1;
                }
            }
        }
        (low, visited)
    }

    /// Checks the patches against this grid: sizes, order, overlap, border and range.
    pub(super) fn validate_patches(&self) -> Result<(), ZoneError> {
        let refuse = |why: &str| Err(ZoneError::new(format!("terrain patch {why}")));
        for (index, patch) in self.patches.iter().enumerate() {
            let fits = |axis: usize, count: u16| {
                patch.cells[axis] > 0
                    && u32::from(patch.cell[axis]) + u32::from(patch.cells[axis]) < u32::from(count)
            };
            if !(2..=MAX_SUBDIVISION).contains(&patch.subdivision)
                || self.step % i32::from(patch.subdivision) != 0
            {
                return refuse("subdivision must be 2 to 4 and divide the grid step");
            }
            if !fits(0, self.columns) || !fits(1, self.rows) {
                return refuse("lies off the grid");
            }
            if patch.offsets.len() != patch.columns() * patch.rows() {
                return refuse("offset count does not match its size");
            }
            if let Some(before) = index.checked_sub(1).map(|before| &self.patches[before])
                && (before.cell[1], before.cell[0]) >= (patch.cell[1], patch.cell[0])
            {
                return refuse("list is not ordered by first cell (row, then column)");
            }
            if self.patches[..index]
                .iter()
                .any(|other| other.overlaps(patch))
            {
                return refuse("overlaps another");
            }
            // Zero on the border, so the fine ground meets the coarse cells beside it along
            // their shared edges; the grid's own edge has no neighbour.
            let (columns, rows) = (patch.columns(), patch.rows());
            let free = [
                patch.cell[0] == 0,
                u32::from(patch.cell[0]) + u32::from(patch.cells[0]) == u32::from(self.columns) - 1,
                patch.cell[1] == 0,
                u32::from(patch.cell[1]) + u32::from(patch.cells[1]) == u32::from(self.rows) - 1,
            ];
            for j in 0..rows {
                for i in 0..columns {
                    let border = [i == 0, i == columns - 1, j == 0, j == rows - 1];
                    let fixed = border.iter().zip(free).any(|(&on, free)| on && !free);
                    let offset = patch.offsets[j * columns + i];
                    if fixed && offset != 0 {
                        return refuse("moves a sample on its border");
                    }
                    if offset.abs() > 2 * MAX_TERRAIN_HEIGHT_UNITS
                        || self.fine_height(patch, i, j).abs() > f64::from(MAX_TERRAIN_HEIGHT_UNITS)
                    {
                        return refuse("height is out of range");
                    }
                }
            }
        }
        Ok(())
    }

    /// The cells `[first column, first row]` to `[last column, last row]` (inclusive, clamped to
    /// the grid) as a terrain of their own, with the parts of the patches that refine them.
    #[must_use]
    pub fn window(&self, first: [i32; 2], last: [i32; 2]) -> Self {
        let clamp = |value: i32, count: u16| value.clamp(0, i32::from(count) - 2);
        let (c0, r0) = (clamp(first[0], self.columns), clamp(first[1], self.rows));
        let (c1, r1) = (
            clamp(last[0], self.columns).max(c0),
            clamp(last[1], self.rows).max(r0),
        );
        let width = usize::from(self.columns);
        let index = |value: i32| usize::try_from(value).unwrap_or(0);
        let heights = (index(r0)..=index(r1) + 1)
            .flat_map(|row| {
                let start = row * width + index(c0);
                self.heights[start..=start + index(c1 - c0) + 1]
                    .iter()
                    .copied()
            })
            .collect();
        let patches = self
            .patches
            .iter()
            .filter_map(|patch| {
                let clip = |axis: usize, lo: i32, hi: i32| {
                    let start = i32::from(patch.cell[axis]).max(lo);
                    let end =
                        (i32::from(patch.cell[axis]) + i32::from(patch.cells[axis]) - 1).min(hi);
                    (start <= end).then_some((start, end))
                };
                let ((pc0, pc1), (pr0, pr1)) = (clip(0, c0, c1)?, clip(1, r0, r1)?);
                let sub = usize::from(patch.subdivision);
                let fine = |cell: i32, first: u16| index(cell - i32::from(first)) * sub;
                let (i0, j0) = (fine(pc0, patch.cell[0]), fine(pr0, patch.cell[1]));
                let across = index(pc1 - pc0 + 1) * sub + 1;
                let along = index(pr1 - pr0 + 1) * sub + 1;
                let offsets = (j0..j0 + along)
                    .flat_map(|j| {
                        let start = j * patch.columns() + i0;
                        patch.offsets[start..start + across].iter().copied()
                    })
                    .collect();
                let count = |value: i32| u16::try_from(value).unwrap_or(0);
                Some(TerrainPatch {
                    cell: [count(pc0 - c0), count(pr0 - r0)],
                    cells: [count(pc1 - pc0 + 1), count(pr1 - pr0 + 1)],
                    subdivision: patch.subdivision,
                    offsets,
                })
            })
            .collect();
        let count = |cells: i32| u16::try_from(cells + 2).unwrap_or(2);
        Self {
            origin: [
                self.origin[0] + c0 * self.step,
                self.origin[1] + r0 * self.step,
            ],
            step: self.step,
            columns: count(c1 - c0),
            rows: count(r1 - r0),
            heights,
            patches,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Terrain, TerrainPatch};

    /// A 4 × 3-cell grid at 4 m, sloping along +X, with its middle two cells refined to 1 m and
    /// a 40 cm deep, 2 m wide channel cut along +Z through them.
    fn channel() -> Terrain {
        let heights = (0..4)
            .flat_map(|_| (0..5).map(|column| column * 30))
            .collect();
        let sub = 4;
        let patch_columns = 2 * sub + 1;
        let patch_rows = sub + 1;
        let offsets = (0..patch_rows)
            .flat_map(|j| {
                (0..patch_columns).map(move |i| {
                    let inner = 0 < j && j < patch_rows - 1;
                    if inner && (3..=5).contains(&i) {
                        -40
                    } else {
                        0
                    }
                })
            })
            .collect();
        Terrain {
            origin: [-800, -400],
            step: 400,
            columns: 5,
            rows: 4,
            heights,
            patches: vec![TerrainPatch {
                cell: [1, 1],
                cells: [2, 1],
                subdivision: 4,
                offsets,
            }],
        }
    }

    fn coarse(terrain: &Terrain) -> Terrain {
        Terrain {
            patches: Vec::new(),
            ..terrain.clone()
        }
    }

    #[test]
    fn a_patch_with_zero_offsets_is_the_coarse_ground_exactly() {
        let mut flat = channel();
        flat.patches[0].offsets.fill(0);
        flat.heights = (0..20).map(|i| (i * 37) % 91 - 45).collect();
        flat.validate().unwrap();
        let coarse = coarse(&flat);
        for z in (-500..1300).step_by(7) {
            for x in (-900..900).step_by(11) {
                assert_eq!(flat.height_at(x, z), coarse.height_at(x, z), "({x}, {z})");
            }
        }
    }

    #[test]
    fn the_channel_is_cut_inside_and_meets_the_coarse_ground_on_its_border() {
        let terrain = channel();
        terrain.validate().unwrap();
        let coarse = coarse(&terrain);
        // The bed, 2 m wide, lies 40 cm under the slope; the banks a metre beside it do not.
        assert_eq!(terrain.height_at(0, 200), coarse.height_at(0, 200) - 40);
        assert_eq!(
            terrain.height_at(-100, 200),
            coarse.height_at(-100, 200) - 40
        );
        assert_eq!(terrain.height_at(-200, 200), coarse.height_at(-200, 200));
        assert_eq!(terrain.height_at(200, 200), coarse.height_at(200, 200));
        // Halfway between bank and bed, halfway down.
        assert_eq!(
            terrain.height_at(-150, 200),
            coarse.height_at(-150, 200) - 20
        );
        // Along the patch's border and outside it, the coarse ground.
        for x in -900..900 {
            for z in [-400, 0, 400, 800] {
                assert_eq!(
                    terrain.height_at(x, z),
                    coarse.height_at(x, z),
                    "({x}, {z})"
                );
            }
        }
        // The lowest fine sample near the bed: 52.5 up the slope less the 40 cut, floored.
        assert_eq!(coarse.low_within(0, 200, 10), 30);
        assert_eq!(terrain.low_within(0, 200, 10), 12);
        assert_eq!(
            terrain.low_within(0, 700, 10),
            coarse.low_within(0, 700, 10)
        );
        let [a, b, c, d] = terrain.cell_corners(10, 210);
        assert_eq!([a, b, c, d], [20.0, 27.5, 20.0, 27.5]);
    }

    #[test]
    fn bad_patches_are_refused() {
        let good = channel();
        let mut moved_border = good.clone();
        moved_border.patches[0].offsets[0] = 5;
        let mut off_grid = good.clone();
        off_grid.patches[0].cell = [3, 1];
        let mut coarse_sub = good.clone();
        coarse_sub.patches[0].subdivision = 3;
        let mut short = good.clone();
        short.patches[0].offsets.pop();
        let mut overlapping = good.clone();
        overlapping.patches.push(overlapping.patches[0].clone());
        for bad in [moved_border, off_grid, coarse_sub, short, overlapping] {
            assert!(bad.validate().is_err(), "{:?}", bad.patches);
        }
        // On the grid's own edge the border may move: nothing lies beyond it.
        let mut edge = good.clone();
        edge.patches[0].cell = [2, 1];
        let row = edge.patches[0].columns();
        edge.patches[0].offsets[2 * row - 1] = -15;
        edge.validate().unwrap();
    }

    #[test]
    fn a_window_keeps_the_fine_ground_it_covers() {
        let terrain = channel();
        let window = terrain.window([2, 0], [3, 2]);
        window.validate().unwrap();
        assert_eq!(window.patches.len(), 1);
        assert_eq!(window.patches[0].cell, [0, 1]);
        for z in (-400..800).step_by(13) {
            for x in (0..800).step_by(9) {
                assert_eq!(
                    window.height_at(x, z),
                    terrain.height_at(x, z),
                    "({x}, {z})"
                );
            }
        }
    }
}
