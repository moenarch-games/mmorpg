//! Game-specific procedural shapes in metres: positions, normals and optional linear vertex colours.
use std::f64::consts::{PI, TAU};
pub type V = [f64; 3];
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Geometry {
    pub p: Vec<V>,
    pub n: Vec<V>,
    pub colors: Vec<V>,
    /// `TEXCOORD_0` per vertex, or empty: textured ground layers ([`crate::ground`]).
    pub uv: Vec<[f64; 2]>,
    /// MikkTSpace-style tangents (xyz, w the bitangent sign) per vertex, or empty.
    pub tangents: Vec<[f64; 4]>,
    /// Vertex colour alpha per vertex, or empty for opaque: a ground overlay's weight over
    /// [`crate::ground::OVERLAY_ALPHA`].
    pub alpha: Vec<f64>,
    /// A water surface's per-vertex inputs, or empty: its local current factor and the foam
    /// it allows ([`crate::water::stream_inputs`], #1530).
    pub water: Vec<[f64; 2]>,
    pub indices: Vec<u32>,
}
#[derive(Clone, Copy, Debug, serde::Deserialize, serde::Serialize)]
pub struct Affine {
    pub m: [f64; 9],
    pub t: V,
}
pub const ID: Affine = Affine {
    m: [1., 0., 0., 0., 1., 0., 0., 0., 1.],
    t: [0.; 3],
};
pub fn translate(x: f64, y: f64, z: f64) -> Affine {
    Affine { t: [x, y, z], ..ID }
}
pub fn scale(x: f64, y: f64, z: f64) -> Affine {
    Affine {
        m: [x, 0., 0., 0., y, 0., 0., 0., z],
        ..ID
    }
}
pub fn ry(a: f64) -> Affine {
    let (c, s) = (a.cos(), a.sin());
    Affine {
        m: [c, 0., s, 0., 1., 0., -s, 0., c],
        ..ID
    }
}
pub fn rx(a: f64) -> Affine {
    let (c, s) = (a.cos(), a.sin());
    Affine {
        m: [1., 0., 0., 0., c, -s, 0., s, c],
        ..ID
    }
}
pub fn rz(a: f64) -> Affine {
    let (c, s) = (a.cos(), a.sin());
    Affine {
        m: [c, -s, 0., s, c, 0., 0., 0., 1.],
        ..ID
    }
}
pub fn point(a: Affine, p: V) -> V {
    std::array::from_fn(|i| {
        a.m[i * 3] * p[0] + a.m[i * 3 + 1] * p[1] + a.m[i * 3 + 2] * p[2] + a.t[i]
    })
}
pub fn compose(ts: &[Affine]) -> Affine {
    ts.iter().fold(ID, |a, b| {
        let m = std::array::from_fn(|i| {
            let (r, c) = (i / 3, i % 3);
            a.m[r * 3] * b.m[c] + a.m[r * 3 + 1] * b.m[c + 3] + a.m[r * 3 + 2] * b.m[c + 6]
        });
        Affine {
            m,
            t: point(a, b.t),
        }
    })
}
pub fn at(x: f64, y: f64, z: f64, sx: f64, sy: f64, sz: f64) -> Affine {
    compose(&[translate(x, y, z), scale(sx, sy, sz)])
}
/// `p` scaled to unit length; a zero vector is up (+Y).
pub fn norm(p: V) -> V {
    let l = (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt();
    if l > 0. {
        p.map(|v| v / l)
    } else {
        [0., 1., 0.]
    }
}
#[must_use]
pub fn add(a: V, b: V) -> V {
    std::array::from_fn(|i| a[i] + b[i])
}
#[must_use]
pub fn sub(a: V, b: V) -> V {
    std::array::from_fn(|i| a[i] - b[i])
}
#[must_use]
pub fn dot(a: V, b: V) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
#[must_use]
pub fn length(v: V) -> f64 {
    dot(v, v).sqrt()
}
#[must_use]
pub fn cross(a: V, b: V) -> V {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
/// The frame whose +X, +Y and +Z are `cross(up, out)`, `up` and `out` (unit vectors), each
/// stretched by `scale`, its origin at `base`: a part laid on a face.
#[must_use]
pub fn on_face(base: V, up: V, out: V, scale: V) -> Affine {
    let side = cross(up, out);
    Affine {
        m: std::array::from_fn(|i| {
            let (r, c) = (i / 3, i % 3);
            [side, up, out][c][r] * scale[c]
        }),
        t: base,
    }
}
/// The outward normal of a strip running `up` a slope (a unit vector) across the level
/// `across` axis, turned to face the sky.
#[must_use]
pub fn slope_out(across: V, up: V) -> V {
    let out = norm(cross(across, up));
    if out[1] < 0. { out.map(|v| -v) } else { out }
}
/// Whether the open rectangles `a` and `b` (`[min x, min z, max x, max z]`) overlap.
#[must_use]
pub fn overlaps(a: [f64; 4], b: [f64; 4]) -> bool {
    a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3]
}
/// `a` as a column-major 4×4 model matrix.
#[must_use]
pub fn matrix(a: Affine) -> [f32; 16] {
    let m = a.m;
    [
        m[0] as f32,
        m[3] as f32,
        m[6] as f32,
        0.,
        m[1] as f32,
        m[4] as f32,
        m[7] as f32,
        0.,
        m[2] as f32,
        m[5] as f32,
        m[8] as f32,
        0.,
        a.t[0] as f32,
        a.t[1] as f32,
        a.t[2] as f32,
        1.,
    ]
}
/// Metres of `units` zone units ([`mmorpg_core::UNITS_PER_METRE`]).
#[must_use]
pub const fn metres(units: i32) -> f64 {
    units as f64 / mmorpg_core::UNITS_PER_METRE as f64
}
/// [`metres`] of a fractional or wide unit count.
#[must_use]
pub const fn metres_of(units: f64) -> f64 {
    units / mmorpg_core::UNITS_PER_METRE as f64
}
/// [`metres`] in single precision, as the renderers take positions.
#[must_use]
pub const fn metres_f32(units: i32) -> f32 {
    units as f32 / mmorpg_core::UNITS_PER_METRE as f32
}
/// A zone position in metres, single precision.
#[must_use]
pub fn position_f32(units: [i32; 3]) -> [f32; 3] {
    units.map(metres_f32)
}
impl Geometry {
    pub fn add(&mut self, s: &Self, a: Affine) {
        let [aa, b, c, d, e, f, g, h, i] = a.m;
        let co = [
            e * i - f * h,
            f * g - d * i,
            d * h - e * g,
            c * h - b * i,
            aa * i - c * g,
            b * g - aa * h,
            b * f - c * e,
            c * d - aa * f,
            aa * e - b * d,
        ];
        let det = aa * co[0] + b * co[1] + c * co[2];
        let inv = if det == 0. { 0. } else { 1. / det };
        let base = self.p.len() as u32;
        self.p.extend(s.p.iter().map(|p| point(a, *p)));
        self.n.extend(s.n.iter().map(|n| {
            norm(std::array::from_fn(|r| {
                (co[r * 3] * n[0] + co[r * 3 + 1] * n[1] + co[r * 3 + 2] * n[2]) * inv
            }))
        }));
        for tri in s.indices.as_chunks::<3>().0 {
            self.indices.extend(if det < 0. {
                [base + tri[0], base + tri[2], base + tri[1]]
            } else {
                [base + tri[0], base + tri[1], base + tri[2]]
            });
        }
    }
    pub fn face(&mut self, c: &[V]) {
        let base = self.p.len() as u32;
        let u = std::array::from_fn::<_, 3, _>(|i| c[1][i] - c[0][i]);
        let v = std::array::from_fn::<_, 3, _>(|i| c[2][i] - c[0][i]);
        let n = norm([
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ]);
        self.p.extend_from_slice(c);
        self.n.extend(std::iter::repeat_n(n, c.len()));
        for i in 1..c.len() - 1 {
            self.indices
                .extend([base, base + i as u32, base + i as u32 + 1]);
        }
    }
}
pub fn box_shape() -> Geometry {
    let mut g = Geometry::default();
    for c in [
        [[1., -1., -1.], [1., 1., -1.], [1., 1., 1.], [1., -1., 1.]],
        [
            [-1., -1., 1.],
            [-1., 1., 1.],
            [-1., 1., -1.],
            [-1., -1., -1.],
        ],
        [[-1., 1., -1.], [-1., 1., 1.], [1., 1., 1.], [1., 1., -1.]],
        [
            [-1., -1., 1.],
            [-1., -1., -1.],
            [1., -1., -1.],
            [1., -1., 1.],
        ],
        [[-1., -1., 1.], [1., -1., 1.], [1., 1., 1.], [-1., 1., 1.]],
        [
            [1., -1., -1.],
            [-1., -1., -1.],
            [-1., 1., -1.],
            [1., 1., -1.],
        ],
    ] {
        g.face(&c);
    }
    g
}
pub fn gable() -> Geometry {
    let mut g = Geometry::default();
    g.face(&[[-1., 0., 1.], [1., 0., 1.], [1., 1., 0.], [-1., 1., 0.]]);
    g.face(&[[1., 0., -1.], [-1., 0., -1.], [-1., 1., 0.], [1., 1., 0.]]);
    g.face(&[[1., 0., 1.], [1., 0., -1.], [1., 1., 0.]]);
    g.face(&[[-1., 0., -1.], [-1., 0., 1.], [-1., 1., 0.]]);
    g
}
/// A ramp's wedge (#59) in the box x, z ∈ [-1, 1], y ∈ [0, 1]: a flat bottom, a vertical
/// back face at z = 1 and a top rising from z = -1 at the ground to z = 1 at full height.
pub fn wedge() -> Geometry {
    let mut g = Geometry::default();
    g.face(&[[-1., 0., -1.], [-1., 1., 1.], [1., 1., 1.], [1., 0., -1.]]);
    g.face(&[[-1., 0., 1.], [1., 0., 1.], [1., 1., 1.], [-1., 1., 1.]]);
    g.face(&[[-1., 0., -1.], [1., 0., -1.], [1., 0., 1.], [-1., 0., 1.]]);
    g.face(&[[1., 0., -1.], [1., 1., 1.], [1., 0., 1.]]);
    g.face(&[[-1., 0., -1.], [-1., 0., 1.], [-1., 1., 1.]]);
    g
}
pub fn pyramid() -> Geometry {
    let mut g = Geometry::default();
    let c = [[-1., 0., -1.], [-1., 0., 1.], [1., 0., 1.], [1., 0., -1.]];
    for i in 0..4 {
        g.face(&[c[i], c[(i + 1) % 4], [0., 1., 0.]]);
    }
    g
}
pub fn blade() -> Geometry {
    let p = vec![
        [0.35, 0., 0.],
        [-0.2, 0., 0.3],
        [-0.2, 0., -0.3],
        [0., 1., 0.],
    ];
    let n = p
        .iter()
        .take(3)
        .map(|v| norm([v[0], 1.4, v[2]]))
        .chain([[0., 1., 0.]])
        .collect();
    Geometry {
        p,
        n,
        indices: vec![1, 0, 3, 2, 1, 3, 0, 2, 3],
        ..Default::default()
    }
}
/// A `sides`-sided frustum, memoized ([`memo`]).
pub fn frustum(sides: usize, top: f64, smooth: bool, caps: bool, offset: f64) -> Geometry {
    let key = [
        sides as u64,
        top.to_bits(),
        u64::from(smooth) | u64::from(caps) << 1,
        offset.to_bits(),
    ];
    memo(Shape::Frustum, key, || {
        build_frustum(sides, top, smooth, caps, offset)
    })
}
fn build_frustum(sides: usize, top: f64, smooth: bool, caps: bool, offset: f64) -> Geometry {
    let mut g = Geometry::default();
    let ring = |r: f64, y: f64| -> Vec<V> {
        (0..sides)
            .map(|i| {
                let a = (i as f64 + offset) / sides as f64 * TAU;
                [a.sin() * r, y, a.cos() * r]
            })
            .collect()
    };
    let b = ring(1., 0.);
    let t = ring(top, 1.);
    if smooth {
        for i in 0..sides {
            let a = (i as f64 + offset) / sides as f64 * TAU;
            let n = norm([a.sin(), 1. - top, a.cos()]);
            g.p.extend([b[i], t[i]]);
            g.n.extend([n, n]);
        }
        for i in 0..sides {
            let a = i as u32 * 2;
            let b = ((i + 1) % sides) as u32 * 2;
            g.indices.extend([a, b, a + 1, a + 1, b, b + 1]);
        }
    } else {
        for i in 0..sides {
            let j = (i + 1) % sides;
            if top == 0. {
                g.face(&[b[i], b[j], t[i]]);
            } else {
                g.face(&[b[i], b[j], t[j], t[i]]);
            }
        }
    }
    if caps {
        g.face(&b.into_iter().rev().collect::<Vec<_>>());
        if top > 0. {
            g.face(&t);
        }
    }
    g
}
pub fn disc(n: usize) -> Geometry {
    let mut g = Geometry {
        p: vec![[0.; 3]],
        n: vec![[0., 1., 0.]],
        ..Default::default()
    };
    for i in 0..n {
        let a = i as f64 / n as f64 * TAU;
        g.p.push([a.sin(), 0., a.cos()]);
        g.n.push([0., 1., 0.]);
        g.indices
            .extend([0, 1 + i as u32, 1 + ((i + 1) % n) as u32]);
    }
    g
}
pub fn hash(values: &[f64]) -> f64 {
    hashed(
        values
            .iter()
            .fold(HASH_START, |s, &v| hash_step(s, hash_word(v))),
    )
}
/// [`hash`]'s state before its first value.
pub(crate) const HASH_START: u32 = 0x9e3779b9;
/// The word [`hash`] mixes in for `v`: `v` rounded half up, wrapped to 32 bits.
pub(crate) fn hash_word(v: f64) -> u32 {
    (v + 0.5).floor() as i64 as u32
}
/// [`hash`]'s state after mixing `word` into `s`.
pub(crate) const fn hash_step(s: u32, word: u32) -> u32 {
    let mut s = (s ^ word).wrapping_mul(0x85ebca6b);
    s ^= s >> 13;
    s = s.wrapping_mul(0xc2b2ae35);
    s ^ (s >> 16)
}
/// [`hash`]'s value for the final state `s`.
pub(crate) fn hashed(s: u32) -> f64 {
    f64::from(s) / 4294967296.
}
/// A jittered icosphere, memoized ([`memo`]).
pub fn blob(detail: usize, smooth: bool, jitter: f64, seed: f64) -> Geometry {
    let key = [
        detail as u64,
        u64::from(smooth),
        jitter.to_bits(),
        seed.to_bits(),
    ];
    memo(Shape::Blob, key, || {
        build_blob(detail, smooth, jitter, seed)
    })
}
fn build_blob(detail: usize, smooth: bool, jitter: f64, seed: f64) -> Geometry {
    let t = (1. + 5f64.sqrt()) / 2.;
    let mut v = vec![
        [-1., t, 0.],
        [1., t, 0.],
        [-1., -t, 0.],
        [1., -t, 0.],
        [0., -1., t],
        [0., 1., t],
        [0., -1., -t],
        [0., 1., -t],
        [t, 0., -1.],
        [t, 0., 1.],
        [-t, 0., -1.],
        [-t, 0., 1.],
    ]
    .into_iter()
    .map(norm)
    .collect::<Vec<_>>();
    let mut faces = vec![
        [0, 11, 5],
        [0, 5, 1],
        [0, 1, 7],
        [0, 7, 10],
        [0, 10, 11],
        [1, 5, 9],
        [5, 11, 4],
        [11, 10, 2],
        [10, 7, 6],
        [7, 1, 8],
        [3, 9, 4],
        [3, 4, 2],
        [3, 2, 6],
        [3, 6, 8],
        [3, 8, 9],
        [4, 9, 5],
        [2, 4, 11],
        [6, 2, 10],
        [8, 6, 7],
        [9, 8, 1],
    ];
    if detail == 1 {
        let mut mids = std::collections::BTreeMap::new();
        let mut mid = |a: usize, b: usize| {
            let key = (a.min(b), a.max(b));
            *mids.entry(key).or_insert_with(|| {
                let p = norm(std::array::from_fn(|i| (v[a][i] + v[b][i]) / 2.));
                v.push(p);
                v.len() - 1
            })
        };
        faces = faces
            .into_iter()
            .flat_map(|[a, b, c]| {
                let (ab, bc, ca) = (mid(a, b), mid(b, c), mid(c, a));
                [[a, ab, ca], [b, bc, ab], [c, ca, bc], [ab, bc, ca]]
            })
            .collect();
    }
    let p: Vec<_> = v
        .iter()
        .enumerate()
        .map(|(i, p)| p.map(|x| x * (1. + (hash(&[seed, i as f64]) * 2. - 1.) * jitter)))
        .collect();
    if smooth {
        Geometry {
            p,
            n: v,
            indices: faces.iter().flatten().map(|i| *i as u32).collect(),
            ..Default::default()
        }
    } else {
        let mut g = Geometry::default();
        for [a, b, c] in faces {
            g.face(&[p[a], p[b], p[c]]);
        }
        g
    }
}
pub fn align_y(d: V) -> Affine {
    let l = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    if l == 0. {
        return ID;
    }
    let [x, y, z] = d.map(|v| v / l);
    let s = x.hypot(z);
    if s < 1e-9 {
        return if y > 0. { ID } else { rx(PI) };
    }
    let (ax, az) = (z / s, -x / s);
    let t = 1. - y;
    Affine {
        m: [
            t * ax * ax + y,
            -s * az,
            t * ax * az,
            s * az,
            y,
            -s * ax,
            t * ax * az,
            s * ax,
            t * az * az + y,
        ],
        ..ID
    }
}
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Shape {
    Blob,
    Frustum,
}
/// Shapes built at most this many times each before [`memo`] stops remembering new ones.
const MEMO_LIMIT: usize = 4096;
/// `build`'s shape for `key`, built once per thread (#855): the static scene asks for the same
/// few blobs and frusta for every one of ~30 000 trees and bushes, and building them each time
/// was a fifth of its props' cost. Bounded by [`MEMO_LIMIT`].
fn memo(shape: Shape, key: [u64; 4], build: impl FnOnce() -> Geometry) -> Geometry {
    use std::cell::RefCell;
    use std::collections::BTreeMap;
    thread_local! {
        static SHAPES: RefCell<BTreeMap<(Shape, [u64; 4]), Geometry>> =
            const { RefCell::new(BTreeMap::new()) };
    }
    if let Some(geometry) = SHAPES.with_borrow(|shapes| shapes.get(&(shape, key)).cloned()) {
        return geometry;
    }
    let geometry = build();
    SHAPES.with_borrow_mut(|shapes| {
        if shapes.len() < MEMO_LIMIT {
            shapes.insert((shape, key), geometry.clone());
        }
    });
    geometry
}
