//! The spell effects' own surfaces: marks that lie on the ground and bands of light in the air,
//! gathered into one mesh a frame.
//!
//! A mark follows the drawn terrain under it, or stays flat on the floor its unit stands on.
//! Every vertex carries its linear HDR colour and how much of it shows, so an edge is as soft or
//! as sharp as the shape needs it; the clients draw the whole mesh once, unlit and blended.
use crate::geometry::{V, add, cross, norm, sub};
use crate::terrain::surface;
use mmorpg_scenery::{Scenery, TerrainGrid};
use std::{cell::OnceCell, f64::consts::TAU, sync::Arc};

/// Linear red, green, blue (above 1 it glows) and alpha.
pub type Colour = [f32; 4];

/// Triangles in world space, metres.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EffectMesh {
    pub positions: Vec<[f32; 3]>,
    pub colors: Vec<Colour>,
    pub indices: Vec<u32>,
}

/// `rgb` showing `alpha`.
pub(super) fn show([r, g, b]: [f32; 3], alpha: f64) -> Colour {
    #[allow(clippy::cast_possible_truncation)]
    [r, g, b, alpha.clamp(0., 1.) as f32]
}

/// A stable pseudo-random number in `[0, 1)` for `index` of `salt`.
pub(super) fn scatter(index: u64, salt: u64) -> f64 {
    #[allow(clippy::cast_precision_loss)]
    let unit = (mmorpg_core::rng::splitmix64(index << 20 ^ salt) >> 11) as f64;
    unit / 9_007_199_254_740_992.
}

/// How far a mark lies over the ground, metres.
const LIFT: f64 = 0.05;
/// A mark's own vertices are no farther apart than this along its radius, metres.
const STEP: f64 = 0.5;
/// A unit standing this far off the terrain stands on a floor, and its marks lie flat on it.
const FLOOR_METRES: f64 = 0.35;

/// The ground one mark lies on.
#[derive(Clone, Copy, Debug)]
pub struct Site {
    pub at: V,
    /// Follows the terrain, otherwise flat at its own height.
    terrain: bool,
}

/// Draws the frame's shapes into its mesh.
pub struct Painter<'s> {
    pub mesh: EffectMesh,
    scenery: &'s Scenery,
    /// The drawn terrain's triangles, once something is painted on them: deriving them takes a
    /// quarter of a second in a browser, and a selection stage paints nothing (#1919).
    terrain: OnceCell<Arc<TerrainGrid>>,
}

impl<'s> Painter<'s> {
    #[must_use]
    pub fn new(scenery: &'s Scenery) -> Self {
        Self {
            mesh: EffectMesh::default(),
            scenery,
            terrain: OnceCell::new(),
        }
    }

    fn terrain(&self) -> &TerrainGrid {
        self.terrain
            .get_or_init(|| self.scenery.terrain_grid(crate::TERRAIN_STEP_UNITS))
    }

    /// The ground at `feet`: the terrain where they stand on it, else the floor under them.
    pub fn site(&self, feet: V) -> Site {
        let terrain = surface(self.terrain(), feet[0], feet[2]);
        Site {
            at: feet,
            terrain: (terrain - feet[1]).abs() < FLOOR_METRES,
        }
    }

    /// The ground under `at`, however far below: a place in the air's.
    pub fn below(&self, at: V) -> V {
        let y = surface(self.terrain(), at[0], at[2]);
        // Under a roof or on a bridge the terrain says nothing.
        if y <= at[1] + FLOOR_METRES && at[1] - y < 12. {
            [at[0], y, at[2]]
        } else {
            at
        }
    }

    /// The ground's height at `x`, `z` of `site`'s mark.
    pub fn height(&self, site: Site, x: f64, z: f64) -> f64 {
        if site.terrain {
            surface(self.terrain(), x, z)
        } else {
            site.at[1]
        }
    }

    fn vertex(&mut self, p: V, colour: Colour) -> u32 {
        #[allow(clippy::cast_possible_truncation)]
        self.mesh.positions.push(p.map(|axis| axis as f32));
        self.mesh.colors.push(colour);
        u32::try_from(self.mesh.positions.len() - 1).unwrap_or(0)
    }

    fn laid(&mut self, site: Site, x: f64, z: f64, colour: Colour) -> u32 {
        let y = self.height(site, x, z) + LIFT;
        self.vertex([x, y, z], colour)
    }

    /// A grid of `rows` × `columns` vertices as quads, `first` its first vertex.
    fn grid(&mut self, first: u32, rows: u32, columns: u32) {
        for row in 0..rows - 1 {
            for column in 0..columns - 1 {
                let a = first + row * columns + column;
                let (b, c, d) = (a + 1, a + columns, a + columns + 1);
                self.mesh.indices.extend([a, c, b, b, c, d]);
            }
        }
    }

    /// The ground from `angles.0` to `angles.1` round `site`, coloured by distance: `stops` are
    /// metres and colours, in order; two at one distance make a sharp edge. `shape` scales the
    /// distances by angle (1 for a circle).
    pub fn band(
        &mut self,
        site: Site,
        angles: (f64, f64),
        stops: &[(f64, Colour)],
        shape: impl Fn(f64) -> f64,
    ) {
        let Some(&(outer, _)) = stops.last() else {
            return;
        };
        let turn = angles.1 - angles.0;
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let segments = ((turn * outer / 0.35).ceil() as u32).clamp(8, 128);
        // The stops, with steps between far ones so the mark bends with the ground.
        let mut rings = Vec::new();
        for pair in stops.windows(2) {
            let [(from, a), (to, b)] = [pair[0], pair[1]];
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let steps = ((to - from) / STEP).ceil().max(1.) as u32;
            for step in 0..steps {
                let t = f64::from(step) / f64::from(steps);
                rings.push((from + (to - from) * t, blend(a, b, t)));
            }
            rings.push((to, b));
        }
        let first = u32::try_from(self.mesh.positions.len()).unwrap_or(0);
        for &(radius, colour) in &rings {
            for segment in 0..=segments {
                let angle = angles.0 + turn * f64::from(segment) / f64::from(segments);
                let reach = radius * shape(angle);
                self.laid(
                    site,
                    site.at[0] + angle.sin() * reach,
                    site.at[2] + angle.cos() * reach,
                    colour,
                );
            }
        }
        self.grid(first, u32::try_from(rings.len()).unwrap_or(0), segments + 1);
    }

    /// A whole circle's [`Self::band`].
    pub fn disc(&mut self, site: Site, stops: &[(f64, Colour)]) {
        self.band(site, (0., TAU), stops, |_| 1.);
    }

    /// A stain with a ragged edge: `inner` colour fading out at about `radius`; `seed` gives it
    /// its outline and `turn` turns it.
    pub fn stain(
        &mut self,
        site: Site,
        radius: f64,
        inner: Colour,
        outer: Colour,
        seed: u64,
        turn: f64,
    ) {
        let [a, b, c] = [1, 2, 3].map(|salt| scatter(seed, salt) * TAU);
        let edge = move |angle: f64| {
            let angle = angle + turn;
            0.84 + 0.09 * (angle * 3. + a).sin()
                + 0.06 * (angle * 5. + b).sin()
                + 0.05 * (angle * 11. + c).sin()
        };
        let gone = [outer[0], outer[1], outer[2], 0.];
        self.band(
            site,
            (0., TAU),
            &[
                (0., inner),
                (radius * 0.55, blend(inner, outer, 0.5)),
                (radius * 0.8, outer),
                (radius, gone),
            ],
            edge,
        );
    }

    /// A straight line on the ground `width` wide from `from` to `to`, soft at its sides when
    /// `soft`.
    pub fn line(
        &mut self,
        site: Site,
        from: [f64; 2],
        to: [f64; 2],
        width: f64,
        colour: Colour,
        soft: bool,
    ) {
        let along = [to[0] - from[0], to[1] - from[1]];
        let length = along[0].hypot(along[1]);
        if length < 1e-3 {
            return;
        }
        let side = [
            along[1] / length * width / 2.,
            -along[0] / length * width / 2.,
        ];
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let steps = (length / STEP).ceil().max(1.) as u32;
        let gone = [
            colour[0],
            colour[1],
            colour[2],
            if soft { 0. } else { colour[3] },
        ];
        let first = u32::try_from(self.mesh.positions.len()).unwrap_or(0);
        for step in 0..=steps {
            let t = f64::from(step) / f64::from(steps);
            let at = [from[0] + along[0] * t, from[1] + along[1] * t];
            for (across, colour) in [(-1., gone), (0., colour), (1., gone)] {
                self.laid(
                    site,
                    at[0] + side[0] * across,
                    at[1] + side[1] * across,
                    colour,
                );
            }
        }
        self.grid(first, steps + 1, 3);
    }

    /// A triangle on the ground.
    pub fn tooth(&mut self, site: Site, corners: [[f64; 2]; 3], colour: Colour) {
        let [a, b, c] = corners.map(|[x, z]| self.laid(site, x, z, colour));
        self.mesh.indices.extend([a, b, c]);
    }

    /// A low curtain of light standing on an edge of the ground: `points` along it, fading out
    /// `height` up. It shows an edge that grass or a slope hides.
    pub fn curtain(&mut self, site: Site, points: &[[f64; 2]], height: f64, colour: Colour) {
        let gone = [colour[0], colour[1], colour[2], 0.];
        let first = u32::try_from(self.mesh.positions.len()).unwrap_or(0);
        for &[x, z] in points {
            let y = self.height(site, x, z);
            self.vertex([x, y, z], colour);
            self.vertex([x, y + height * 0.35, z], blend(colour, gone, 0.55));
            self.vertex([x, y + height, z], gone);
        }
        if points.len() > 1 {
            self.grid(first, u32::try_from(points.len()).unwrap_or(0), 3);
        }
    }

    /// A band of light along `points`, seen from every side: two crossed strips, bright in the
    /// middle and gone at their edges. Each point has its width and colour.
    pub fn streak(&mut self, points: &[(V, f64, Colour)]) {
        if points.len() < 2 {
            return;
        }
        let count = u32::try_from(points.len()).unwrap_or(0);
        for turned in [false, true] {
            let first = u32::try_from(self.mesh.positions.len()).unwrap_or(0);
            for (index, &(at, width, colour)) in points.iter().enumerate() {
                let before = points[index.saturating_sub(1)].0;
                let after = points[(index + 1).min(points.len() - 1)].0;
                let along = norm(sub(after, before));
                let reference = if along[1].abs() < 0.9 {
                    [0., 1., 0.]
                } else {
                    [1., 0., 0.]
                };
                let side = norm(cross(along, reference));
                let side = if turned {
                    norm(cross(along, side))
                } else {
                    side
                };
                let gone = [colour[0], colour[1], colour[2], 0.];
                for (across, colour) in [(-0.5, gone), (0., colour), (0.5, gone)] {
                    self.vertex(add(at, side.map(|axis| axis * width * across)), colour);
                }
            }
            self.grid(first, count, 3);
        }
    }

    /// A hoop's part round `centre`: a belt `width` wide at `radius` in the plane whose normal is
    /// `axis`, from `angles.0` to `angles.1`, fading in along it from nothing to `colour`.
    pub fn hoop(
        &mut self,
        centre: V,
        axis: V,
        radius: f64,
        angles: (f64, f64),
        width: f64,
        colour: Colour,
    ) {
        let axis = norm(axis);
        let reference = if axis[1].abs() < 0.9 {
            [0., 1., 0.]
        } else {
            [1., 0., 0.]
        };
        let u = norm(cross(reference, axis));
        let v = cross(axis, u);
        const STEPS: u32 = 24;
        let first = u32::try_from(self.mesh.positions.len()).unwrap_or(0);
        for step in 0..=STEPS {
            let t = f64::from(step) / f64::from(STEPS);
            let (s, c) = (angles.0 + (angles.1 - angles.0) * t).sin_cos();
            let at: V = std::array::from_fn(|k| centre[k] + (u[k] * c + v[k] * s) * radius);
            // It swells to its leading end and closes there in a short point.
            let shown = t * t * (1. - ((t - 0.9) / 0.1).clamp(0., 1.).powi(2));
            let lit = [colour[0], colour[1], colour[2], colour[3] * shown as f32];
            let gone = [colour[0], colour[1], colour[2], 0.];
            for (across, colour) in [(-0.5, gone), (0., lit), (0.5, gone)] {
                self.vertex(add(at, axis.map(|k| k * width * across)), colour);
            }
        }
        self.grid(first, STEPS + 1, 3);
    }

    /// A blade's sweep: the band between `radii` over `angles` (yaws) at `centre`, brightest at
    /// its leading (last) edge and its outer rim.
    pub fn crescent(
        &mut self,
        centre: V,
        radii: (f64, f64),
        angles: (f64, f64),
        rise: f64,
        colour: Colour,
    ) {
        const STEPS: u32 = 18;
        let first = u32::try_from(self.mesh.positions.len()).unwrap_or(0);
        for step in 0..=STEPS {
            let t = f64::from(step) / f64::from(STEPS);
            let angle = angles.0 + (angles.1 - angles.0) * t;
            for (share, alpha) in [(0., 0.), (0.55, 0.35), (0.88, 1.), (1., 0.)] {
                let reach = radii.0 + (radii.1 - radii.0) * share;
                let p = [
                    centre[0] + angle.sin() * reach,
                    centre[1] + rise * (t - 0.5),
                    centre[2] + angle.cos() * reach,
                ];
                self.vertex(
                    p,
                    [
                        colour[0],
                        colour[1],
                        colour[2],
                        colour[3] * (alpha * t * t) as f32,
                    ],
                );
            }
        }
        self.grid(first, STEPS + 1, 4);
    }

    /// A curved plate of light standing before `centre` toward `yaw`: strongest at its rim.
    pub fn plate(&mut self, centre: V, yaw: f64, reach: f64, half: [f64; 2], colour: Colour) {
        const SIDE: u32 = 6;
        let first = u32::try_from(self.mesh.positions.len()).unwrap_or(0);
        for row in 0..=SIDE {
            for column in 0..=SIDE {
                let [across, up] = [column, row].map(|k| f64::from(k) / f64::from(SIDE) * 2. - 1.);
                let angle = yaw + across * half[0] / reach;
                let round = (across * across + up * up).sqrt();
                let rim = 1. - ((round - 0.8) / 0.22).powi(2);
                let shown = if round > 1.02 {
                    0.
                } else {
                    rim.clamp(0., 1.).max(0.22)
                };
                let p = [
                    centre[0] + angle.sin() * reach,
                    centre[1] + up * half[1],
                    centre[2] + angle.cos() * reach,
                ];
                self.vertex(
                    p,
                    [colour[0], colour[1], colour[2], colour[3] * shown as f32],
                );
            }
        }
        self.grid(first, SIDE + 1, SIDE + 1);
    }

    /// A shaft of light standing on `foot`, fading out `height` up.
    pub fn shaft(&mut self, foot: V, width: f64, height: f64, colour: Colour) {
        let point = |t: f64, share: f32, narrow: f64| {
            (
                [foot[0], foot[1] + height * t, foot[2]],
                width * narrow,
                [colour[0], colour[1], colour[2], colour[3] * share],
            )
        };
        self.streak(&[
            point(0., 0.2, 1.15),
            point(0.08, 1., 1.05),
            point(0.45, 0.6, 1.),
            point(1., 0., 0.85),
        ]);
    }
}

fn blend(a: Colour, b: Colour, t: f64) -> Colour {
    #[allow(clippy::cast_possible_truncation)]
    let t = t as f32;
    std::array::from_fn(|k| a[k] + (b[k] - a[k]) * t)
}

/// The points of a lightning bolt from `from` to `to`, jagged anew for every `seed`.
pub(super) fn jagged(from: V, to: V, seed: u64, wild: f64) -> Vec<V> {
    let along = sub(to, from);
    let length = along.iter().map(|axis| axis * axis).sum::<f64>().sqrt();
    let direction = norm(along);
    let reference = if direction[1].abs() < 0.9 {
        [0., 1., 0.]
    } else {
        [1., 0., 0.]
    };
    let side = norm(cross(direction, reference));
    let up = cross(direction, side);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let steps = (length / 0.45).ceil().clamp(3., 40.) as u64;
    (0..=steps)
        .map(|step| {
            #[allow(clippy::cast_precision_loss)]
            let t = step as f64 / steps as f64;
            // Held at both ends.
            let reach = wild * (t * (1. - t) * 4.).sqrt();
            let [a, b] = [1, 2].map(|salt| (scatter(seed << 8 | step, salt) - 0.5) * 2. * reach);
            std::array::from_fn(|k| from[k] + along[k] * t + side[k] * a + up[k] * b)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn valid(mesh: &EffectMesh) {
        assert_eq!(mesh.positions.len(), mesh.colors.len());
        assert!(mesh.indices.len().is_multiple_of(3) && !mesh.indices.is_empty());
        assert!(
            mesh.indices
                .iter()
                .all(|&i| (i as usize) < mesh.positions.len())
        );
        assert!(mesh.positions.iter().flatten().all(|v| v.is_finite()));
        assert!(mesh.colors.iter().all(|c| (0. ..=1.).contains(&c[3])));
    }

    #[test]
    fn a_mark_follows_the_slope_and_stays_flat_on_a_floor() {
        mmorpg_greyhaven::install();
        let scenery = mmorpg_scenery::greyhaven_vale_scenery();
        let mut painter = Painter::new(&scenery);
        // Millbrook's slope.
        let (x, z) = (72.5, 32.5);
        let grid = scenery.terrain_grid(crate::TERRAIN_STEP_UNITS);
        let ground = surface(&grid, x, z);
        let site = painter.site([x, ground, z]);
        let red = [1., 0., 0., 1.];
        painter.disc(site, &[(0., red), (7., red)]);
        valid(&painter.mesh);
        let off = |p: &[f32; 3]| f64::from(p[1]) - surface(&grid, f64::from(p[0]), f64::from(p[2]));
        let worst = painter
            .mesh
            .positions
            .iter()
            .map(|p| (off(p) - LIFT).abs())
            .fold(0., f64::max);
        assert!(worst < 1e-4, "{worst} m off the ground");
        let low = painter
            .mesh
            .positions
            .iter()
            .map(|p| p[1])
            .fold(f32::MAX, f32::min);
        let high = painter
            .mesh
            .positions
            .iter()
            .map(|p| p[1])
            .fold(f32::MIN, f32::max);
        assert!(high - low > 0.2, "a slope: {low} to {high}");
        // A platform a metre up: flat.
        painter.mesh = EffectMesh::default();
        let floor = painter.site([x, ground + 1., z]);
        painter.disc(floor, &[(0., red), (3., red)]);
        #[allow(clippy::cast_possible_truncation)]
        let flat = (ground + 1. + LIFT) as f32;
        assert!(
            painter
                .mesh
                .positions
                .iter()
                .all(|p| (p[1] - flat).abs() < 1e-4)
        );
    }

    #[test]
    fn every_shape_is_whole() {
        let scenery = mmorpg_scenery::greyhaven_vale_scenery();
        let mut p = Painter::new(&scenery);
        let site = p.site([0., 50., 0.]);
        let c = [2., 1., 0.5, 0.8];
        p.stain(site, 1., c, c, 3, 0.2);
        p.line(site, [0., 0.], [3., 1.], 0.2, c, true);
        p.tooth(site, [[0., 0.], [1., 0.], [0., 1.]], c);
        p.curtain(site, &[[0., 0.], [1., 0.], [1., 1.]], 0.4, c);
        let bolt = jagged([0., 1., 0.], [4., 2., 1.], 7, 0.3);
        p.streak(&bolt.iter().map(|&at| (at, 0.2, c)).collect::<Vec<_>>());
        p.hoop([0., 1., 0.], [0.2, 1., 0.], 1., (0., 3.), 0.2, c);
        p.crescent([0., 1., 0.], (0.5, 1.6), (0., 2.), 0.2, c);
        p.plate([0., 1., 0.], 1., 0.7, [0.4, 0.5], c);
        p.shaft([0., 0., 0.], 0.5, 3., c);
        valid(&p.mesh);
    }
}
