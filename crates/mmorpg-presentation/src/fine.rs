//! Finer ground near water (#1625) in the drawn terrain.
//!
//! A grid cell a fine patch refines ([`TerrainGrid::patches`]) is drawn as its patch's fine
//! cells: each fine sample lies on the cell's bilinear drawn surface plus the patch's offset,
//! as the ground does under the physics. A patch's offsets are zero on its border, so the fine
//! samples there lie on the coarse cell edges the neighbouring cells draw: no crack and no seam.
//! Shading follows the coarse normals plus the slope of the offsets, and equals the coarse
//! normals on the border; colours blend the cell's corner colours.
use mmorpg_core::TerrainPatch;
use mmorpg_scenery::TerrainGrid;

use crate::colour::mix;
use crate::geometry::{V, metres, norm};
use crate::terrain::{height, smooth_normal};

/// The fine patch refining grid cell `(c, r)`, if any.
pub(crate) fn patch(g: &TerrainGrid, c: usize, r: usize) -> Option<&TerrainPatch> {
    if g.patches.is_empty() {
        return None;
    }
    g.patches
        .iter()
        .find(|patch| patch.refines(c as i64, r as i64))
}

/// One fine sample of a refined cell.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Sample {
    /// Position in metres.
    pub p: V,
    /// Shading normal.
    pub n: V,
    /// Where it lies in its grid cell, `0..=1` along +X and +Z.
    pub u: f64,
    pub v: f64,
}

/// Grid cell `(c, r)`, refined by `patch`: its fine samples and triangles.
pub(crate) struct Cell<'a> {
    g: &'a TerrainGrid,
    patch: &'a TerrainPatch,
    c: usize,
    r: usize,
    /// The cell's corner heights and shading normals, `(0, 0)`, `(1, 0)`, `(0, 1)`, `(1, 1)`.
    corners: [f64; 4],
    normals: [V; 4],
}

impl<'a> Cell<'a> {
    pub(crate) fn new(g: &'a TerrainGrid, patch: &'a TerrainPatch, c: usize, r: usize) -> Self {
        let (ci, ri) = (c as isize, r as isize);
        Self {
            g,
            patch,
            c,
            r,
            corners: [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(dc, dr)| height(g, ci + dc, ri + dr)),
            normals: [(0, 0), (1, 0), (0, 1), (1, 1)]
                .map(|(dc, dr)| smooth_normal(g, ci + dc, ri + dr, 1)),
        }
    }

    /// Fine cells along each side of the grid cell.
    pub(crate) fn subdivision(&self) -> usize {
        usize::from(self.patch.subdivision)
    }

    /// The patch's offset (metres) at its fine sample `(i, j)`.
    fn offset(&self, i: usize, j: usize) -> f64 {
        metres(self.patch.offsets[j * self.patch.columns() + i])
    }

    /// Fine sample `(k, l)` of the cell, `0..=subdivision` along +X and +Z.
    pub(crate) fn sample(&self, k: usize, l: usize) -> Sample {
        let sub = self.subdivision();
        let (u, v) = (k as f64 / sub as f64, l as f64 / sub as f64);
        let i = (self.c - usize::from(self.patch.cell[0])) * sub + k;
        let j = (self.r - usize::from(self.patch.cell[1])) * sub + l;
        let bilinear = |values: [f64; 4]| {
            (values[0] * (1. - u) + values[1] * u) * (1. - v)
                + (values[2] * (1. - u) + values[3] * u) * v
        };
        let [x0, z0] = self.g.sample_xz(self.c, self.r).map(metres);
        let step = metres(self.g.step);
        let y = bilinear(self.corners) + self.offset(i, j);
        let coarse: V = std::array::from_fn(|axis| bilinear(self.normals.map(|n| n[axis])));
        let border =
            i == 0 || j == 0 || i + 1 == self.patch.columns() || j + 1 == self.patch.rows();
        let n = if border {
            norm(coarse)
        } else {
            // The coarse slope plus the offsets' own, by central differences over fine samples.
            let fine = step / sub as f64;
            let dx = (self.offset(i + 1, j) - self.offset(i - 1, j)) / (2. * fine);
            let dz = (self.offset(i, j + 1) - self.offset(i, j - 1)) / (2. * fine);
            let up = coarse[1].max(1e-6);
            norm([coarse[0] / up - dx, 1., coarse[2] / up - dz])
        };
        Sample {
            p: [x0 + u * step, y, z0 + v * step],
            n,
            u,
            v,
        }
    }

    /// The fine triangles over the cell as fine-sample coordinates, split like the coarse cells
    /// (from `(k + 1, l)` to `(k, l + 1)`).
    pub(crate) fn triangles(&self) -> impl Iterator<Item = [(usize, usize); 3]> + use<> {
        let sub = self.subdivision();
        (0..sub).flat_map(move |l| {
            (0..sub).flat_map(move |k| {
                [
                    [(k, l), (k, l + 1), (k + 1, l)],
                    [(k + 1, l), (k, l + 1), (k + 1, l + 1)],
                ]
            })
        })
    }

    /// The drawn surface (metres) at `(x, z)` metres inside the cell, on the fine triangles.
    pub(crate) fn surface(&self, x: f64, z: f64) -> f64 {
        let sub = self.subdivision() as f64;
        let [x0, z0] = self.g.sample_xz(self.c, self.r).map(metres);
        let step = metres(self.g.step);
        let gx = ((x - x0) / step * sub).clamp(0., sub);
        let gz = ((z - z0) / step * sub).clamp(0., sub);
        let (k, l) = (gx.floor().min(sub - 1.), gz.floor().min(sub - 1.));
        let (fx, fz) = (gx - k, gz - l);
        let (k, l) = (k as usize, l as usize);
        let h = |dk: usize, dl: usize| self.sample(k + dk, l + dl).p[1];
        if fx + fz <= 1. {
            h(0, 0) + (h(1, 0) - h(0, 0)) * fx + (h(0, 1) - h(0, 0)) * fz
        } else {
            h(1, 1) + (h(0, 1) - h(1, 1)) * (1. - fx) + (h(1, 0) - h(1, 1)) * (1. - fz)
        }
    }
}

/// A colour blended over a cell from its corners' colours, `(0, 0)`, `(1, 0)`, `(0, 1)`, `(1, 1)`.
pub(crate) fn blend(corners: [u32; 4], u: f64, v: f64) -> u32 {
    mix(
        mix(corners[0], corners[1], u),
        mix(corners[2], corners[3], u),
        v,
    )
}

/// The lowest and highest fine sample (metres) of the patches over the grid cells `cells`
/// (`[first column, first row, end column, end row]`), if any lies there.
pub(crate) fn range(g: &TerrainGrid, cells: [usize; 4]) -> Option<(f64, f64)> {
    let mut range = None::<(f64, f64)>;
    for patch in &g.patches {
        let (c0, r0) = (usize::from(patch.cell[0]), usize::from(patch.cell[1]));
        let (c1, r1) = (
            c0 + usize::from(patch.cells[0]),
            r0 + usize::from(patch.cells[1]),
        );
        for r in r0.max(cells[1])..r1.min(cells[3]) {
            for c in c0.max(cells[0])..c1.min(cells[2]) {
                let cell = Cell::new(g, patch, c, r);
                let sub = cell.subdivision();
                for l in 0..=sub {
                    for k in 0..=sub {
                        let y = cell.sample(k, l).p[1];
                        range = Some(range.map_or((y, y), |(lo, hi)| (lo.min(y), hi.max(y))));
                    }
                }
            }
        }
    }
    range
}

#[cfg(test)]
mod tests {
    use mmorpg_core::TerrainPatch;
    use mmorpg_scenery::{Biome, TerrainGrid};

    use crate::geometry::{Geometry, metres};
    use crate::terrain::{grid, surface};

    /// A 4 m grid of 5 × 4 samples on a slope, its middle cells refined to 1 m with a 2 m
    /// channel cut 60 cm deep, as the ground would hand it to the drawn grid.
    fn channel() -> TerrainGrid {
        let (columns, rows) = (5, 4);
        let sub = 4;
        let offsets = (0..=sub)
            .flat_map(|j| {
                (0..=3 * sub).map(move |i| match (j, i) {
                    (1..=3, 5..=7) => -60,
                    (1..=3, 4 | 8) => -30,
                    _ => 0,
                })
            })
            .collect();
        TerrainGrid {
            origin: [-800, -400],
            step: 400,
            columns,
            rows,
            heights: (0..columns * rows)
                .map(|i| (i % columns) as i32 * 25 + (i / columns) as i32 * 10)
                .collect(),
            biomes: vec![Biome::Meadow; columns * rows],
            colors: vec![[90, 120, 60]; columns * rows],
            patches: vec![TerrainPatch {
                cell: [1, 1],
                cells: [3, 1],
                subdivision: 4,
                offsets,
            }],
        }
    }

    fn drawn(g: &TerrainGrid) -> Geometry {
        let mut out = Geometry::default();
        let biomes = g.biomes.clone();
        grid(
            &mut out,
            g,
            &biomes,
            false,
            [0.; 4],
            &[],
            &|_| false,
            [0, 0, 4, 3],
        );
        out
    }

    #[test]
    fn the_drawn_channel_is_cut_inside_and_meets_the_coarse_cells_on_its_border() {
        let fine = channel();
        let coarse = TerrainGrid {
            patches: Vec::new(),
            ..fine.clone()
        };
        // Inside: the coarse surface less the cut.
        let (x, z) = (metres(200), metres(200));
        assert!((surface(&fine, x, z) - (surface(&coarse, x, z) - 0.6)).abs() < 1e-9);
        // Along the patch's border and outside it, the coarse surface.
        for step in 0..=160 {
            let along = -8. + f64::from(step) * 0.1;
            for (x, z) in [
                (along, 0.),
                (along, 4.),
                (-4., along / 2. + 2.),
                (8., along / 2. + 2.),
            ] {
                assert!(
                    (surface(&fine, x, z) - surface(&coarse, x, z)).abs() < 1e-9,
                    "({x}, {z})"
                );
            }
        }
        // The mesh: every vertex on the surface, three cells of 16 fine cells for three coarse.
        let mesh = drawn(&fine);
        for p in &mesh.p {
            assert!((p[1] - surface(&fine, p[0], p[2])).abs() < 1e-9, "{p:?}");
        }
        assert_eq!(mesh.indices.len() / 3, 2 * (12 - 3) + 2 * 3 * 16);
        assert_eq!(drawn(&coarse).indices.len() / 3, 2 * 12);
        // No crack: each fine border vertex lies on the coarse edge its neighbour draws.
        let coarse_mesh = drawn(&coarse);
        let on_coarse_edge = |p: [f64; 3]| (p[1] - surface(&coarse, p[0], p[2])).abs() < 1e-9;
        let border = |p: &&[f64; 3]| p[0] == -4. || p[0] == 8. || p[2] == 0. || p[2] == 4.;
        assert!(mesh.p.iter().filter(border).all(|p| on_coarse_edge(*p)));
        assert!(coarse_mesh.p.iter().all(|p| on_coarse_edge(*p)));
    }
}
