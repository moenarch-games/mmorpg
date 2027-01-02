//! Worn handholds on climbable rock (#512, Atlas 5.1.40): pale, scuffed streaks with small
//! ledge notches running up a face, like a well-used climbing route. Both clients draw them
//! wherever the content's [`mmorpg_core::ClimbSurfaces`] mark rock props, so
//! what looks climbable is exactly what climbs. Sheer rock stays smooth.
use super::batching::{Batcher, Cull};
use super::geometry::{Affine, Geometry, V, box_shape, cross, dot, hash, norm, on_face, point};
use std::f64::consts::TAU;
use std::sync::LazyLock;

/// The worn streak, in two tones so it reads scuffed rather than painted, close to the rock's
/// own grey (#1195): on long faces a pale stripe read as paint, so the wear stays subtle.
pub const STREAK: u32 = 0xa39d8f;
pub const SCUFF: u32 = 0xafa898;
/// A notch's pale, worn lip and the dark hollow under it.
pub const NOTCH: u32 = 0xdcd5c4;
pub const NOTCH_SHADOW: u32 = 0x4f4b44;

/// The streak is cut into pieces about this long (m).
const PIECE: f64 = 0.7;
/// A notch every this far up the route (m).
const NOTCH_STEP: f64 = 0.7;
/// The streak stands this far proud of the face (m), clear of depth fighting.
const LIFT: f64 = 0.03;
/// About one route every this far along a face (m).
pub const ROUTE_SPACING: f64 = 4.;

/// A handhold piece's shape, in the unit cube (-1..1 on every axis; local +Z faces out of
/// the rock, +Y up the face). Only the faces a climber can see are built, to keep the many
/// pieces cheap.
#[derive(Clone, Copy, Debug)]
pub enum Shape {
    /// The front face alone, at z = 1: a streak piece or a notch's shadow.
    Quad,
    /// The front, top and sides: a notch's protruding lip.
    Ledge,
}

impl Shape {
    #[must_use]
    pub fn geometry(self) -> &'static Geometry {
        static QUAD: LazyLock<Geometry> = LazyLock::new(|| faces(|n| n[2] > 0.5));
        static LEDGE: LazyLock<Geometry> = LazyLock::new(|| faces(|n| n[2] > -0.5 && n[1] > -0.5));
        match self {
            Self::Quad => &QUAD,
            Self::Ledge => &LEDGE,
        }
    }
}

/// Draws one piece as an instance of its shape (#520): the thousands of pieces across the
/// world share two tiny meshes instead of each adding its own vertices to the static scene,
/// and like other small detail they fade out of a frame at mid distance.
pub fn draw(b: &mut Batcher, c: u32, shape: Shape, a: Affine) {
    b.instance(
        "handholds",
        c,
        shape.geometry(),
        a,
        [a.t[0], a.t[2]],
        Cull::Mid,
    );
}

/// The unit box's faces (four corners each) whose outward normal passes `keep`.
fn faces(keep: impl Fn(V) -> bool) -> Geometry {
    let cube = box_shape();
    let mut out = Geometry::default();
    for (corners, normals) in cube.p.chunks(4).zip(cube.n.chunks(4)) {
        if keep(normals[0]) {
            out.face(corners);
        }
    }
    out
}

/// One route up a planar face. `base` is the foot of the route on the face, `up` the unit
/// direction up along the face, `out` the face's outward unit normal and `length` how far
/// the route runs (m). `put` receives each piece as a colour, a [`Shape`] and the transform
/// of its unit cube.
pub fn route(
    base: V,
    up: V,
    out: V,
    length: f64,
    seed: f64,
    put: &mut impl FnMut(u32, Shape, Affine),
) {
    if length < 0.2 {
        return;
    }
    let side = cross(up, out);
    let along = |s: f64, x: f64, o: f64| -> V {
        std::array::from_fn(|i| base[i] + up[i] * s + side[i] * x + out[i] * o)
    };
    let frame = |centre: V, half: V| on_face(centre, up, out, half);
    // The streak wanders a little side to side and leaves bare gaps where the rock shows:
    // about a third of it, so it reads as wear rather than a painted line.
    let pieces = (length / PIECE).round().max(1.);
    let piece = length / pieces;
    for k in 0..pieces as usize {
        let h = |n: f64| hash(&[seed, k as f64, n]);
        if h(1.) < 0.3 {
            continue;
        }
        let s = (k as f64 + 0.5) * piece;
        let width = 0.06 + h(2.) * 0.06;
        let drift = (h(3.) - 0.5) * 0.08;
        put(
            if h(4.) < 0.5 { STREAK } else { SCUFF },
            Shape::Quad,
            frame(
                along(s, drift, LIFT * 0.5),
                [width, piece * 0.48, LIFT * 0.5],
            ),
        );
    }
    // Ledge notches, alternating left and right of the streak like hand and foot holds.
    let notches = (length / NOTCH_STEP).floor().max(1.);
    let step = length / notches;
    for k in 0..notches as usize {
        let h = |n: f64| hash(&[seed, k as f64, n + 10.]);
        let s = (k as f64 + 0.35 + h(1.) * 0.3) * step;
        let left = (k + (seed * 1e3) as usize).is_multiple_of(2);
        let x = if left { -0.14 } else { 0.14 } + (h(2.) - 0.5) * 0.06;
        let width = 0.08 + h(3.) * 0.05;
        put(
            NOTCH,
            Shape::Ledge,
            frame(along(s, x, LIFT + 0.04), [width, 0.035, 0.05]),
        );
        put(
            NOTCH_SHADOW,
            Shape::Quad,
            frame(along(s - 0.05, x, LIFT + 0.01), [width * 0.9, 0.018, 0.02]),
        );
    }
}

/// Routes up a rounded rock: the mesh `g` placed by `a`, round `centre` with `radii` (m).
/// Each route follows the mesh's facets from just above the ground (y = 0) toward the top.
pub fn boulder(
    g: &Geometry,
    a: Affine,
    centre: V,
    radii: V,
    seed: f64,
    put: &mut impl FnMut(u32, Shape, Affine),
) {
    let routes = ((radii[0] + radii[2]) * 2. / ROUTE_SPACING)
        .round()
        .clamp(2., 5.);
    let low = ((0.1 - centre[1]) / radii[1]).clamp(-0.9, 0.5).asin();
    let high = 1.15;
    let steps = (((high - low) * radii[1]) / 0.5).round().max(2.) as usize;
    let placed = facets(g, a);
    for r in 0..routes as usize {
        let yaw = TAU * (r as f64 + hash(&[seed, r as f64]) * 0.6) / routes;
        let ahead = crossing(
            &placed,
            centre,
            [yaw.sin() * radii[0], yaw.cos() * radii[2]],
        );
        let hit_at = |k: usize| {
            let pitch = low + (high - low) * k as f64 / steps as f64;
            let dir = [
                pitch.cos() * yaw.sin() * radii[0],
                pitch.sin() * radii[1],
                pitch.cos() * yaw.cos() * radii[2],
            ];
            hit(&ahead, centre, dir)
        };
        let hits: Vec<_> = (0..=steps).map(hit_at).collect();
        join(&hits, f64::INFINITY, |k| hash(&[seed, r as f64, k]), put);
    }
}

/// Routes on an authored cliff's steep faces (#1195): the Redbrand quarry's walls and the
/// village basin's rim rock band, long faces where a route every few metres reads as stripes.
/// A route starts about every [`CLIFF_ROUTE_SPACING`] along the rock (owner Q3: subtle cues)
/// and climbs its actual facets: from in front of a steep facet, level rays every half metre
/// up find the face, and the hits join into the route. The mesh's winding gives each facet's
/// outward side, so a route always lies on the face it climbs.
pub fn cliff(g: &Geometry, seed: f64, put: &mut impl FnMut(u32, Shape, Affine)) {
    let mut sites: Vec<(V, V)> = Vec::new();
    for tri in g.indices.as_chunks::<3>().0 {
        let [p0, p1, p2] = tri.map(|i| g.p[i as usize]);
        let n = norm(cross(
            std::array::from_fn(|i| p1[i] - p0[i]),
            std::array::from_fn(|i| p2[i] - p0[i]),
        ));
        if n[1].abs() > 0.45 {
            continue;
        }
        let centre: V = std::array::from_fn(|i| (p0[i] + p1[i] + p2[i]) / 3.);
        let near = |(other, _): &(V, V)| {
            (other[0] - centre[0]).hypot(other[2] - centre[2]) < CLIFF_ROUTE_SPACING
        };
        if sites.iter().any(near) {
            continue;
        }
        let flat = n[0].hypot(n[2]);
        sites.push((centre, [n[0] / flat, 0., n[2] / flat]));
    }
    let placed = facets(g, super::geometry::ID);
    for (index, (centre, out)) in sites.into_iter().enumerate() {
        let seed = hash(&[seed, index as f64]);
        // Skip some sites so the routes do not fall into a rhythm.
        if seed < 0.25 {
            continue;
        }
        let into = out.map(|v| -v);
        let ahead = crossing(
            &placed,
            [centre[0] + out[0] * 2., 0., centre[2] + out[2] * 2.],
            [into[0], into[2]],
        );
        let hit_at = |y: f64| {
            let origin = [centre[0] + out[0] * 2., y, centre[2] + out[2] * 2.];
            // `hit` turns the facet's normal along the ray, into the rock.
            hit(&ahead, origin, into)
                .filter(|(_, n)| n[1].abs() < 0.75 && dot(*n, into) > 0.3)
                .map(|(p, n)| (p, n.map(|v| -v)))
        };
        let hits: Vec<_> = (-24..=30)
            .map(|k| hit_at(centre[1] + f64::from(k) * 0.5))
            .collect();
        join(&hits, 1.5, |k| hash(&[seed, k]), put);
    }
}

/// About one route on an authored cliff every this far along its rock (m).
pub const CLIFF_ROUTE_SPACING: f64 = 9.;

/// Joins neighbouring `hits` (a point on the rock and its outward normal) into the pieces of one
/// route, leaving out pieces longer than `longest`; `seed` gives each piece its own.
fn join(
    hits: &[Option<(V, V)>],
    longest: f64,
    seed: impl Fn(f64) -> f64,
    put: &mut impl FnMut(u32, Shape, Affine),
) {
    for (k, pair) in hits.windows(2).enumerate() {
        let [Some((p, n)), Some((q, _))] = [pair[0], pair[1]] else {
            continue;
        };
        let d: V = std::array::from_fn(|i| q[i] - p[i]);
        let length = dot(d, d).sqrt();
        if length < 1e-6 || length > longest {
            continue;
        }
        let up = d.map(|v| v / length);
        let along = dot(n, up);
        let out = norm(std::array::from_fn(|i| n[i] - up[i] * along));
        // The chord between facets runs a little inside the rock; lift it clear.
        let base = std::array::from_fn(|i| p[i] + out[i] * 0.02);
        route(base, up, out, length, seed(k as f64), put);
    }
}

/// The triangles of the mesh `g` placed by `a`, placed once for every ray [`hit`] casts at them
/// (#855: placing them again for each ray was most of the cliffs' routing time).
fn facets(g: &Geometry, a: Affine) -> Vec<[V; 3]> {
    g.indices
        .as_chunks::<3>()
        .0
        .iter()
        .map(|tri| tri.map(|i| point(a, g.p[i as usize])))
        .collect()
}

/// The `facets` that reach the upright plane through `origin` along the level direction `along`,
/// in their order: every other one is missed by all the rays of a route, which stay in that
/// plane (#1919: casting each at the whole rock was most of the props' build).
fn crossing(facets: &[[V; 3]], origin: V, along: [f64; 2]) -> Vec<[V; 3]> {
    /// Keeps a facet whose edge the plane only touches (m), whatever the rounding.
    const MARGIN: f64 = 1e-6;
    let length = along[0].hypot(along[1]);
    let side = |p: &V| ((p[0] - origin[0]) * along[1] - (p[2] - origin[2]) * along[0]) / length;
    facets
        .iter()
        .filter(|facet| {
            let sides = [side(&facet[0]), side(&facet[1]), side(&facet[2])];
            !(sides.iter().all(|&s| s > MARGIN) || sides.iter().all(|&s| s < -MARGIN))
        })
        .copied()
        .collect()
}

/// The nearest point where the ray from `origin` along `dir` leaves the placed `facets`, with
/// that facet's outward normal.
fn hit(facets: &[[V; 3]], origin: V, dir: V) -> Option<(V, V)> {
    let mut best: Option<(f64, V)> = None;
    for &[p0, p1, p2] in facets {
        let e1: V = std::array::from_fn(|i| p1[i] - p0[i]);
        let e2: V = std::array::from_fn(|i| p2[i] - p0[i]);
        let h = cross(dir, e2);
        let det = dot(e1, h);
        if det.abs() < 1e-12 {
            continue;
        }
        let s: V = std::array::from_fn(|i| origin[i] - p0[i]);
        // Most facets miss here already.
        let u = dot(s, h) / det;
        if !(0. ..=1.).contains(&u) {
            continue;
        }
        let q = cross(s, e1);
        let v = dot(dir, q) / det;
        let t = dot(e2, q) / det;
        if v < 0. || u + v > 1. || t <= 0. || best.is_some_and(|(b, _)| b <= t) {
            continue;
        }
        let mut n = norm(cross(e1, e2));
        if dot(n, dir) < 0. {
            n = n.map(|v| -v);
        }
        best = Some((t, n));
    }
    best.map(|(t, n)| (std::array::from_fn(|i| origin[i] + dir[i] * t), n))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The facets [`crossing`] leaves out are ones no ray in the plane hits.
    #[test]
    fn a_route_finds_the_same_points_on_the_facets_its_plane_crosses() {
        let placed = facets(
            &crate::geometry::blob(2, false, 0.1, 0.3),
            Affine {
                t: [3., 1., -2.],
                ..crate::geometry::ID
            },
        );
        let centre = [3., 1., -2.];
        let mut found = 0;
        for step in 0..40 {
            let yaw = TAU * f64::from(step) / 40.;
            let ahead = crossing(&placed, centre, [yaw.sin(), yaw.cos()]);
            assert!(ahead.len() < placed.len());
            for pitch in [-0.9_f64, -0.3, 0., 0.4, 1.1] {
                let dir = [
                    pitch.cos() * yaw.sin(),
                    pitch.sin(),
                    pitch.cos() * yaw.cos(),
                ];
                let hit_ahead = hit(&ahead, centre, dir);
                assert_eq!(hit_ahead, hit(&placed, centre, dir));
                found += usize::from(hit_ahead.is_some());
            }
        }
        assert!(found > 190, "{found}");
    }

    #[test]
    fn a_route_runs_up_the_face_and_stands_proud_of_it() {
        let mut pieces = Vec::new();
        route(
            [0., 0., 1.],
            [0., 1., 0.],
            [0., 0., 1.],
            4.,
            0.3,
            &mut |c, _, a| pieces.push((c, a)),
        );
        assert!(pieces.iter().any(|&(c, _)| c == NOTCH));
        assert!(pieces.iter().any(|&(c, _)| c == STREAK || c == SCUFF));
        for (_, a) in &pieces {
            let low = point(*a, [0., -1., -1.]);
            let high = point(*a, [0., 1., -1.]);
            assert!(low[1] < high[1] && high[1] <= 4.01);
            // Every piece's back stays on or in front of the face.
            assert!(low[2] >= 1. - 1e-9, "{low:?}");
        }
    }
}
