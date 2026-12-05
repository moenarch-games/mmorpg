//! Static collision geometry shared by the physics world and authored content.

use crate::ZoneError;

/// Every collider bound and every spawned body lies within `±` this many units
/// on each axis. `ZoneSimulation` closes this cube with fixed world-limit
/// bodies, so no body admitted at a spawn slot leaves it, whatever the
/// content's walls or gravity (4 km: the whole Greyhaven Vale region, #424,
/// #810). Player projections carry positions as full `i32` units.
pub const MAX_CONTENT_COORDINATE_UNITS: i32 = 400_000;

pub const fn within_content_range(value: i32) -> bool {
    -MAX_CONTENT_COORDINATE_UNITS <= value && value <= MAX_CONTENT_COORDINATE_UNITS
}

mod fine;

pub use fine::{FineReadWork, MAX_SUBDIVISION, TerrainPatch};

/// Authored ground heights on a square grid (#159): `heights[row * columns + column]` is the
/// ground's height in units at `(origin[0] + column × step, origin[1] + row × step)`. The zone's
/// physics walks units on it; between samples the ground is bilinear. `patches` refine blocks of
/// its cells near water to 1–2 m ([`TerrainPatch`], #1625).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Terrain {
    pub origin: [i32; 2],
    pub step: i32,
    pub columns: u16,
    pub rows: u16,
    pub heights: Vec<i32>,
    /// Finer ground over blocks of cells, ordered by first cell (row, then column), apart.
    pub patches: Vec<TerrainPatch>,
}

/// Terrain heights stay within ±this many units (1 km: the mountains round a region, #810).
pub const MAX_TERRAIN_HEIGHT_UNITS: i32 = 100_000;

impl Terrain {
    /// The ground height at `(x, z)` in units: bilinear between samples (the fine ones where a
    /// patch refines the cell), clamped to the edge outside the grid.
    #[must_use]
    pub fn height_at(&self, x: i32, z: i32) -> i32 {
        let ((column, fx), (row, fz)) = self.cell_of(x, z);
        if let Some(patch) = self.patch_of(column, row) {
            return self.fine_height_at(patch, (column, fx), (row, fz));
        }
        let step = i64::from(self.step);
        i32::try_from(self.coarse_scaled(column, row, fx, fz) / (step * step)).unwrap_or(0)
    }

    /// The lowest sample of the grid cells within `reach` units of `(x, z)` (a square), fine
    /// samples included where a patch refines them: their ground, triangulated or bilinear,
    /// never dips below it.
    #[must_use]
    pub fn low_within(&self, x: i32, z: i32, reach: i32) -> i32 {
        self.low_within_work(x, z, reach).0
    }

    /// [`Self::low_within`] and the fine samples it read.
    fn low_within_work(&self, x: i32, z: i32, reach: i32) -> (i32, usize) {
        let columns = i64::from(self.columns);
        let rows = i64::from(self.rows);
        let step = i64::from(self.step);
        let cell = |value: i64, origin: i32, count: i64| {
            ((value - i64::from(origin)).clamp(0, (count - 1) * step) / step).min(count - 2)
        };
        let span = |value: i32, origin: i32, count: i64| {
            let (value, reach) = (i64::from(value), i64::from(reach.max(0)));
            cell(value - reach, origin, count)..=cell(value + reach, origin, count) + 1
        };
        let mut low = i32::MAX;
        let (row_samples, column_samples) = (
            span(z, self.origin[1], rows),
            span(x, self.origin[0], columns),
        );
        for row in row_samples.clone() {
            for column in column_samples.clone() {
                let index = usize::try_from(row * columns + column).unwrap_or(0);
                low = low.min(self.heights[index]);
            }
        }
        if self.patches.is_empty() {
            return (low, 0);
        }
        // The cells are the samples' range less its last one.
        let cells = |samples: std::ops::RangeInclusive<i64>| *samples.start()..=*samples.end() - 1;
        let (fine, read) = self.fine_low(cells(column_samples), cells(row_samples));
        (fine.map_or(low, |fine| low.min(fine)), read)
    }

    pub fn validate(&self) -> Result<(), ZoneError> {
        let samples = usize::from(self.columns) * usize::from(self.rows);
        let far = |origin: i32, count: u16| {
            i64::from(origin) + i64::from(count.saturating_sub(1)) * i64::from(self.step)
        };
        if self.columns < 2
            || self.rows < 2
            || self.step <= 0
            || self.heights.len() != samples
            || self
                .heights
                .iter()
                .any(|height| height.abs() > MAX_TERRAIN_HEIGHT_UNITS)
            || !within_content_range(self.origin[0])
            || !within_content_range(self.origin[1])
            || far(self.origin[0], self.columns) > i64::from(MAX_CONTENT_COORDINATE_UNITS)
            || far(self.origin[1], self.rows) > i64::from(MAX_CONTENT_COORDINATE_UNITS)
        {
            return Err(ZoneError::new(
                "terrain grid is empty, inconsistent or out of range",
            ));
        }
        self.validate_patches()
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StaticCollider {
    pub id: u32,
    pub position: [i32; 3],
    pub half_extents: [i32; 3],
}

impl StaticCollider {
    /// A box over the XZ footprint `min`..`max` (units) from height `base` up `height` (#1271):
    /// walls, thresholds, standing stones and module blocks are authored this way.
    #[must_use]
    pub const fn over_footprint(
        id: u32,
        min: [i32; 2],
        max: [i32; 2],
        base: i32,
        height: i32,
    ) -> Self {
        let half = [(max[0] - min[0]) / 2, height / 2, (max[1] - min[1]) / 2];
        Self {
            id,
            position: [min[0] + half[0], base + half[1], min[1] + half[2]],
            half_extents: half,
        }
    }
}

/// At most this many static colliders per zone: room for a whole region's forests (#816).
pub const MAX_STATIC_COLLIDERS: usize = 16_384;

/// Half-open XZ rectangle `[min, max)` in units.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct XzBounds {
    pub min: [i32; 2],
    pub max: [i32; 2],
}

impl XzBounds {
    #[must_use]
    pub const fn contains(self, x: i32, z: i32) -> bool {
        self.min[0] <= x && x < self.max[0] && self.min[1] <= z && z < self.max[1]
    }

    #[must_use]
    pub const fn overlaps(self, other: Self) -> bool {
        self.min[0] < other.max[0]
            && other.min[0] < self.max[0]
            && self.min[1] < other.max[1]
            && other.min[1] < self.max[1]
    }
}
