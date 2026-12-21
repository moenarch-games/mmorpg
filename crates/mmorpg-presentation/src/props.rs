//! Greyhaven prop compositions: one low-poly model per scenery prop kind.
use super::{Animated, Draw, Kit, Motion, batching::*, colour::*, geometry::*, terrain::*};
use mmorpg_core::Grip;
use mmorpg_scenery::{Prop, PropKind, Scenery, TerrainGrid, TreeVariant};
use std::{
    collections::BTreeMap,
    f64::consts::{PI, TAU},
    sync::Arc,
};
const PLASTER: u32 = 0xe3d6b8;
const TIMBER: u32 = 0x5c3f28;
const THATCH: u32 = 0xc19a4f;
const SLATE: u32 = 0x55606f;
const ROOF_WOOD: u32 = 0x6d4a2d;
const STONE: u32 = 0xaaa396;
const STONE_DARK: u32 = 0x7c766c;
const STONE_LIGHT: u32 = 0xc7c0b0;
const WOOD: u32 = 0x8d6641;
const DARK: u32 = 0x5f4430;
const LIGHT: u32 = 0xb08a5b;
const IRON: u32 = 0x55585e;
const BARN: u32 = 0x9b3b2c;
const TRIM: u32 = 0xefe6d2;
const WINDOW: u32 = 0x2e3a4a;
const WINDOW_LIT: u32 = 0xf2c46a;
const DOOR: u32 = 0x4a3222;
const CANVAS: u32 = 0xd9cbad;
const BANNER: u32 = 0x2f5f8f;
const RUNE: u32 = 0x7fe6ff;
const GLOW: u32 = 0xffd98a;
const FIRE: u32 = 0xff8a2a;
const CORE: u32 = 0xffe27a;
const EMBER: u32 = 0x3b2a22;
const ROCK: u32 = 0x9a948a;
const ROCK_DARK: u32 = 0x77726a;
// Graybox level geometry (#552): sides darker than the walkable tops; towers darkest.
const GRAYBOX_WALL: u32 = 0x8e897f;
const GRAYBOX_WALL_TOP: u32 = 0xc4bdad;
const GRAYBOX_TOWER: u32 = 0x6f6a62;
const GRAYBOX_TOWER_TOP: u32 = 0xb3ab9a;
const GRAYBOX_WALKWAY: u32 = 0xa0978a;
const GRAYBOX_WALKWAY_TOP: u32 = 0xd6ccb6;
const GRAYBOX_RAMP: u32 = 0xb9ad94;
const MOSS: u32 = 0x62804a;
const CROP: u32 = 0xd8bd5a;
const STEM: u32 = 0x93a74b;
struct Part {
    c: u32,
    g: Geometry,
    a: Affine,
    cull: Cull,
    /// Trim: a door, window, banner or moulding on a face, drawn but not part of the structure's
    /// mass, which collides (#683).
    trim: bool,
}
struct Model {
    parts: Vec<Part>,
    /// Whether the parts put now are trim ([`Part::trim`]).
    trim: bool,
    /// Worn handhold pieces (#512): colour, shape and unit-cube transform, drawn in the shared
    /// handhold batch rather than with the prop's own (possibly instanced) parts.
    handholds: Vec<(u32, crate::handholds::Shape, Affine)>,
    cull: Cull,
}
impl Model {
    fn new(cull: Cull) -> Self {
        Self {
            parts: Vec::new(),
            handholds: Vec::new(),
            cull,
            trim: false,
        }
    }
    fn put(&mut self, c: u32, g: Geometry, a: Affine) {
        self.parts.push(Part {
            c,
            g,
            a,
            cull: self.cull,
            trim: self.trim,
        });
    }
    fn box_at(&mut self, c: u32, p: V, h: V) {
        self.rot_box(c, p, h, ID);
    }
    fn rot_box(&mut self, c: u32, p: V, h: V, r: Affine) {
        self.put(
            c,
            box_shape(),
            compose(&[translate(p[0], p[1], p[2]), r, scale(h[0], h[1], h[2])]),
        );
    }
    fn beam(&mut self, c: u32, a: V, b: V, r: f64, sides: usize) {
        let d = std::array::from_fn(|i| b[i] - a[i]);
        let l = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        self.put(
            c,
            frustum(sides, 1., true, true, 0.),
            compose(&[translate(a[0], a[1], a[2]), align_y(d), scale(r, l, r)]),
        );
    }
    fn cylinder(&mut self, c: u32, sides: usize, top: f64, a: Affine) {
        self.put(c, frustum(sides, top, true, true, 0.), a);
    }
}
/// One part of a prop's procedural model's mass, drawn as its final art (#683): a convex primitive
/// (box, frustum, prism, blob) as its world-space vertices, metres. Trim (doors, windows, banners,
/// mouldings) is drawn but no part of the mass. The offline collision generator
/// (`content/greyhaven/authoring/collision.py`) makes structures collide as these parts.
#[derive(Clone, Debug, PartialEq)]
pub struct DrawnPart {
    pub collider: u32,
    pub kind: PropKind,
    pub points: Vec<V>,
}

/// Every part the props on `s` draw as procedural final art, in draw order, then the village
/// brook's culvert stones: not the kits' fallbacks or stand-ins, which the kits' own art
/// replaces. Offline tooling only.
#[must_use]
pub fn drawn_parts(s: &Scenery) -> Vec<DrawnPart> {
    let grid = s.terrain_grid(crate::TERRAIN_STEP_UNITS);
    let mut b = Batcher::default();
    b.drawn = Some(Vec::new());
    let mut props = PropBuild::default();
    let mut animations = Vec::new();
    while !build(&mut props, &mut b, s, &grid, &mut animations) {}
    if s.greyhaven() {
        crate::brook::culvert(&mut b);
    }
    let mut drawn = b.drawn.take().unwrap_or_default();
    drawn.extend(crate::cliffs::drawn_rocks(s));
    drawn
}
fn half(p: &Prop) -> V {
    p.half_extents.map(metres)
}
pub(crate) fn seed(p: &Prop) -> f64 {
    hash(&[
        f64::from(p.position[0]),
        f64::from(p.position[2]),
        f64::from(p.yaw),
    ])
}
fn yaw(p: &Prop) -> f64 {
    f64::from(p.yaw) / 65536. * TAU
}
fn frame(p: &Prop, g: &TerrainGrid, extra: f64) -> Affine {
    let x = metres(p.position[0]);
    let z = metres(p.position[2]);
    compose(&[translate(x, surface(g, x, z), z), ry(yaw(p) + extra)])
}
fn target(s: &Scenery, g: &TerrainGrid, p: &Prop) -> [f64; 2] {
    let mut plaza = [0.; 2];
    let mut count = 0.;
    for (i, b) in g.biomes.iter().enumerate() {
        if b.name() == "plaza" {
            let [x, z] = g.index_xz(i).map(metres);
            plaza[0] += x;
            plaza[1] += z;
            count += 1.;
        }
    }
    if count > 0. {
        plaza = plaza.map(|v| v / count);
    }
    if matches!(
        p.kind,
        PropKind::Keep
            | PropKind::Inn
            | PropKind::Smithy
            | PropKind::House
            | PropKind::Well
            | PropKind::Waystone
    ) {
        return plaza;
    }
    let (x, z) = (metres(p.position[0]), metres(p.position[2]));
    let mut best = plaza;
    let mut distance = f64::INFINITY;
    for road in &s.roads {
        for pair in road.points.windows(2) {
            let [ax, az] = pair[0].map(metres);
            let [bx, bz] = pair[1].map(metres);
            let (dx, dz) = (bx - ax, bz - az);
            let l = dx * dx + dz * dz;
            let t = if l == 0. {
                0.
            } else {
                (((x - ax) * dx + (z - az) * dz) / l).clamp(0., 1.)
            };
            let p = [ax + dx * t, az + dz * t];
            let d = (p[0] - x).hypot(p[1] - z);
            if d < distance {
                best = p;
                distance = d;
            }
        }
    }
    best
}
fn building(s: &Scenery, g: &TerrainGrid, p: &Prop) -> (Affine, f64, f64, f64, f64) {
    let [hx, hy, hz] = half(p);
    let [t_x, t_z] = target(s, g, p);
    let (dx, dz) = (t_x - metres(p.position[0]), t_z - metres(p.position[2]));
    let q = if dx.abs() > dz.abs() {
        if dx > 0. { 1 } else { 3 }
    } else if dz >= 0. {
        0
    } else {
        2
    };
    let extra = f64::from(q) * PI / 2.;
    let (w, d) = if q % 2 == 1 { (hz, hx) } else { (hx, hz) };
    (frame(p, g, extra), w, d, hy * 2., yaw(p) + extra)
}
fn roof(m: &mut Model, c: u32, w: f64, d: f64, base: f64, rise: f64, over: f64) {
    let (rw, rd, r) = if w >= d {
        (w, d, ID)
    } else {
        (d, w, ry(PI / 2.))
    };
    m.put(
        c,
        gable(),
        compose(&[
            translate(0., base, 0.),
            r,
            scale(rw + over, rise, rd + over),
        ]),
    );
    m.put(
        shade(c, 0.72),
        box_shape(),
        compose(&[
            translate(0., base + rise, 0.),
            r,
            scale(rw + over + 0.05, 0.09, 0.12),
        ]),
    );
}
fn windows(
    m: &mut Model,
    c: u32,
    span: f64,
    face: f64,
    y: f64,
    spacing: f64,
    skip: bool,
    rotation: Affine,
) {
    let trim = std::mem::replace(&mut m.trim, true);
    let count = (span * 2. / spacing).floor().max(1.) as usize;
    for i in 0..count {
        let offset =
            -span + spacing / 2. + i as f64 * ((span * 2. - spacing) / (count as f64 - 1.).max(1.));
        let x = if count == 1 { 0. } else { offset };
        if skip && x.abs() < 1.2 {
            continue;
        }
        let z = face + face.signum() * 0.04;
        for (c, p, h) in [
            (TIMBER, [x, y, z], [0.46, 0.52, 0.05]),
            (c, [x, y, z + face.signum() * 0.02], [0.34, 0.4, 0.05]),
        ] {
            m.put(
                c,
                box_shape(),
                compose(&[rotation, at(p[0], p[1], p[2], h[0], h[1], h[2])]),
            );
        }
    }
    m.trim = trim;
}
fn door(m: &mut Model, d: f64, w: f64, h: f64) {
    let trim = std::mem::replace(&mut m.trim, true);
    m.box_at(
        TIMBER,
        [0., h / 2. + 0.05, d + 0.05],
        [w / 2. + 0.14, h / 2. + 0.1, 0.06],
    );
    m.box_at(DOOR, [0., h / 2., d + 0.09], [w / 2., h / 2., 0.06]);
    m.trim = trim;
}
fn chimney(m: &mut Model, c: u32, x: f64, z: f64, base: f64, top: f64) {
    m.box_at(
        c,
        [x, (base + top) / 2., z],
        [0.42, (top - base) / 2., 0.42],
    );
    m.box_at(shade(c, 0.75), [x, top + 0.08, z], [0.5, 0.1, 0.5]);
}
fn timber(m: &mut Model, w: f64, d: f64, from: f64, to: f64) {
    for sx in [-1., 1.] {
        for sz in [-1., 1.] {
            m.box_at(
                TIMBER,
                [sx * (w - 0.08), (from + to) / 2., sz * (d - 0.08)],
                [0.16, (to - from) / 2., 0.16],
            );
        }
    }
    for y in [from + 0.1, to - 0.12] {
        m.box_at(TIMBER, [0., y, d + 0.02], [w, 0.1, 0.04]);
        m.box_at(TIMBER, [0., y, -d - 0.02], [w, 0.1, 0.04]);
        m.box_at(TIMBER, [w + 0.02, y, 0.], [0.04, 0.1, d]);
        m.box_at(TIMBER, [-w - 0.02, y, 0.], [0.04, 0.1, d]);
    }
}
fn house(m: &mut Model, w: f64, d: f64, h: f64, c: u32, lit: bool) {
    let skirt = 0.9f64.min(h * 0.18);
    m.box_at(STONE, [0., skirt / 2., 0.], [w, skirt / 2., d]);
    m.box_at(
        PLASTER,
        [0., (skirt + h) / 2., 0.],
        [w, (h - skirt) / 2., d],
    );
    timber(m, w, d, skirt, h);
    let rise = w.min(d) * 0.95;
    roof(m, c, w, d, h, rise, 0.55);
    chimney(m, STONE_DARK, w * 0.55, -d * 0.35, h * 0.6, h + rise * 0.85);
    door(m, d, 1.2, 2.2);
    let glass = if lit { WINDOW_LIT } else { WINDOW };
    windows(m, glass, w, d, h * 0.58, 2.6, true, ID);
    windows(m, glass, w, -d, h * 0.58, 2.6, false, ID);
    for side in [1., -1.] {
        windows(m, glass, d, w, h * 0.58, 3.2, false, ry(side * PI / 2.));
    }
}
/// Where the ladders (#490) and ropes (#621) against keep `p` drawn at `f` top out: their XZ in
/// the model's frame.
fn climbs_up(s: &Scenery, p: &Prop, f: Affine) -> Vec<[f64; 2]> {
    let [hx, _, hz] = p.half_extents;
    s.props
        .iter()
        .filter(|q| {
            matches!(q.kind, PropKind::Ladder | PropKind::Rope)
                && (q.position[0] - p.position[0]).abs() <= hx + 50
                && (q.position[2] - p.position[2]).abs() <= hz + 50
        })
        .map(|q| {
            // The frame turns about +Y only: its inverse is its transpose.
            let [dx, dz] = [
                metres(q.position[0]) - f.t[0],
                metres(q.position[2]) - f.t[2],
            ];
            [f.m[0] * dx + f.m[6] * dz, f.m[2] * dx + f.m[8] * dz]
        })
        .collect()
}
/// A keep or tower `w` × `d` (half extents) and `h` tall. Where a ladder or rope tops out
/// (`gaps`, in the model's XZ), its battlements leave a crenel, so the climber steps through onto
/// the top (#683).
fn keep(m: &mut Model, w: f64, d: f64, h: f64, gaps: &[[f64; 2]]) {
    let crenel = |x: f64, z: f64| gaps.iter().any(|[gx, gz]| (x - gx).hypot(z - gz) < 1.);
    m.box_at(STONE, [0., h / 2., 0.], [w, h / 2., d]);
    // Its plinth, string course and cornice are mouldings on its walls: trim, as its door,
    // windows and banners are, so a ladder up a face (#490) climbs clear of them.
    m.trim = true;
    m.box_at(STONE_DARK, [0., 0.35, 0.], [w + 0.08, 0.35, d + 0.08]);
    m.box_at(STONE_DARK, [0., h * 0.62, 0.], [w + 0.12, 0.14, d + 0.12]);
    m.box_at(STONE_DARK, [0., h + 0.25, 0.], [w + 0.3, 0.25, d + 0.3]);
    m.trim = false;
    let mut x = -w + 0.6;
    while x <= w - 0.5 {
        for z in [d + 0.02, -d - 0.02] {
            if !crenel(x, z) {
                m.box_at(STONE, [x, h + 0.95, z], [0.42, 0.45, 0.42]);
            }
        }
        x += 1.6;
    }
    let mut z = -d + 0.6;
    while z <= d - 0.5 {
        for x in [w + 0.02, -w - 0.02] {
            if !crenel(x, z) {
                m.box_at(STONE, [x, h + 0.95, z], [0.42, 0.45, 0.42]);
            }
        }
        z += 1.6;
    }
    // A small tower's corner turrets stay inside its walls, so a ladder or rope on a face (#621)
    // stands clear of them.
    let r = 2.3_f64.min(w.min(d) / 2.);
    let top = h + 3.2;
    for sx in [-1., 1.] {
        for sz in [-1., 1.] {
            let (x, z) = (sx * (w - r), sz * (d - r));
            m.put(
                STONE_LIGHT,
                frustum(8, 1., false, true, 0.5),
                at(x, 0., z, r, top, r),
            );
            m.put(
                STONE_DARK,
                frustum(8, 1., false, true, 0.5),
                at(x, top, z, r + 0.3, 0.4, r + 0.3),
            );
            m.put(
                SLATE,
                frustum(8, 0., false, true, 0.5),
                at(x, top + 0.4, z, r + 0.35, 3.6, r + 0.35),
            );
            m.box_at(
                WINDOW,
                [x + sx * 0.3, top - 1.6, z + sz * (r - 0.1)],
                [0.16, 0.5, 0.2],
            );
        }
    }
    m.trim = true;
    m.box_at(IRON, [w - r, top + 4.9, d - r], [0.05, 1.6, 0.05]);
    m.box_at(BANNER, [w - r + 0.75, top + 5.8, d - r], [0.7, 0.42, 0.03]);
    m.box_at(STONE_LIGHT, [0., 2.3, d + 0.08], [2.1, 2.3, 0.1]);
    m.box_at(DOOR, [0., 2., d + 0.14], [1.6, 2., 0.08]);
    m.box_at(IRON, [0., 2., d + 0.2], [1.6, 0.08, 0.04]);
    for sx in [-1., 1.] {
        m.box_at(BANNER, [sx * 3.6, 5.2, d + 0.06], [0.75, 1.8, 0.04]);
        m.box_at(GLOW, [sx * 3.6, 5.6, d + 0.1], [0.28, 0.28, 0.02]);
        m.put(
            BANNER,
            pyramid(),
            compose(&[
                translate(sx * 3.6, 3.4, d + 0.06),
                rx(PI),
                scale(0.75, 0.45, 0.04),
            ]),
        );
    }
    for x in [-w * 0.55, w * 0.55] {
        for z in [d + 0.05, -d - 0.05] {
            m.box_at(WINDOW, [x, h * 0.8, z], [0.14, 0.6, 0.05]);
        }
    }
    m.trim = false;
}
fn barn(m: &mut Model, w: f64, d: f64, h: f64) {
    m.box_at(BARN, [0., h / 2., 0.], [w, h / 2., d]);
    for sx in [-1., 1.] {
        for sz in [-1., 1.] {
            m.box_at(
                TRIM,
                [sx * (w - 0.1), h / 2., sz * (d - 0.1)],
                [0.14, h / 2., 0.14],
            );
        }
    }
    roof(m, ROOF_WOOD, w, d, h, w.min(d) * 0.85, 0.6);
    let dh = 2.2f64.min(w * 0.4);
    m.box_at(TRIM, [0., 2.1, d + 0.04], [dh + 0.15, 2.2, 0.04]);
    m.box_at(BARN, [0., 2., d + 0.08], [dh, 2., 0.04]);
    for sign in [1., -1.] {
        m.rot_box(
            TRIM,
            [0., 2., d + 0.12],
            [dh.hypot(2.), 0.1, 0.03],
            rz(4f64.atan2(dh * 2.) * sign),
        );
    }
    m.box_at(TRIM, [0., h - 0.9, d + 0.05], [0.8, 0.7, 0.04]);
    m.box_at(WINDOW, [0., h - 0.9, d + 0.08], [0.6, 0.5, 0.04]);
    m.box_at(CROP, [w - 1.2, 0.45, d + 1.], [0.8, 0.45, 0.55]);
    m.box_at(CROP, [w - 1.9, 0.45, d + 1.1], [0.8, 0.45, 0.55]);
    m.box_at(
        shade(CROP, 0.9),
        [w - 1.55, 1.3, d + 1.05],
        [0.8, 0.4, 0.55],
    );
}
fn animated(m: Model, name: impl Fn(usize) -> String, motion: Motion) -> Animated {
    let mut by = BTreeMap::<u32, Geometry>::new();
    for p in m.parts {
        by.entry(p.c).or_default().add(&p.g, p.a);
    }
    Animated {
        draws: by
            .into_iter()
            .enumerate()
            .map(|(i, (c, g))| {
                let id = name(i);
                Draw {
                    resource_key: format!("scenery:{id}"),
                    id,
                    geometry: Arc::new(g),
                    model: matrix(ID),
                    material: material(c, false),
                }
            })
            .collect(),
        motion,
    }
}
fn tree(m: &mut Model, p: &Prop, v: TreeVariant) {
    let [hx, hy, _] = half(p);
    let background = p.collider.is_none();
    m.cull = if background { Cull::Always } else { Cull::Far };
    let s = seed(p);
    let grow = if background {
        f64::from(p.scale_permille) / 1000.
    } else {
        0.85 + s * 0.4
    };
    let radius = hx.max(0.18);
    let detail = usize::from(!background);
    let vs = (s * 4.).floor();
    let trunk = |m: &mut Model, c, r, h, sides| {
        m.put(
            c,
            frustum(sides, 0.62, true, false, 0.),
            at(0., -0.3, 0., r, h + 0.3, r),
        )
    };
    match v {
        TreeVariant::Oak => {
            let h = if background { hy * 1.1 } else { hy * 2. * 0.72 };
            trunk(m, 0x6a4a30, radius, h + 0.6, if background { 5 } else { 7 });
            m.put(
                0x4e7d32,
                blob(detail, true, 0.18, vs),
                at(0., h + 1.5 * grow, 0., 2.5 * grow, 2. * grow, 2.5 * grow),
            );
            if !background {
                m.put(
                    0x6f9c3c,
                    blob(1, true, 0.2, vs + 4.),
                    at(
                        1.2 * grow,
                        h + grow,
                        0.7 * grow,
                        1.6 * grow,
                        1.4 * grow,
                        1.6 * grow,
                    ),
                );
                m.put(
                    0x4e7d32,
                    blob(1, true, 0.2, vs + 8.),
                    at(
                        -grow,
                        h + 0.9 * grow,
                        -0.9 * grow,
                        1.5 * grow,
                        1.3 * grow,
                        1.5 * grow,
                    ),
                );
                m.put(
                    0x6f9c3c,
                    blob(0, true, 0.15, vs + 12.),
                    at(
                        -0.3 * grow,
                        h + 2.9 * grow,
                        0.2 * grow,
                        1.3 * grow,
                        grow,
                        1.3 * grow,
                    ),
                );
            }
        }
        TreeVariant::Pine => {
            let h = if background { hy * 0.5 } else { hy * 2. * 0.3 };
            trunk(m, 0x6a4a30, radius * 0.9, h + 1.2 * grow, 5);
            let tiers = if background { 3 } else { 4 };
            for tier in 0..tiers {
                let t = tier as f64;
                let shrink = 1. - t / (tiers as f64 + 0.6);
                m.put(
                    if tier % 2 == 0 { 0x2e5a36 } else { 0x3e6e3f },
                    frustum(if background { 6 } else { 8 }, 0., true, true, t * 0.37),
                    at(
                        0.,
                        h + t * 1.35 * grow,
                        0.,
                        2.2 * grow * shrink,
                        2.5 * grow,
                        2.2 * grow * shrink,
                    ),
                );
            }
        }
        TreeVariant::Birch => {
            let h = if background { hy * 1.2 } else { hy * 2. * 0.78 };
            trunk(m, 0xe7e2d6, radius * 0.75, h + 0.8, 6);
            if !background {
                for mark in 0..4 {
                    let mark = mark as f64;
                    m.rot_box(
                        EMBER,
                        [0., 0.6 + mark * h * 0.22, radius * 0.62],
                        [radius * 0.35, 0.05, 0.03],
                        ry(mark * 1.7),
                    );
                }
            }
            m.put(
                0x8fb54e,
                blob(detail, true, 0.2, vs + 16.),
                at(0., h + 1.6 * grow, 0., 1.6 * grow, 2.4 * grow, 1.6 * grow),
            );
            if !background {
                m.put(
                    0x8fb54e,
                    blob(0, true, 0.2, vs + 20.),
                    at(
                        0.8 * grow,
                        h + 0.6 * grow,
                        0.3 * grow,
                        1.1 * grow,
                        1.4 * grow,
                        1.1 * grow,
                    ),
                );
            }
        }
    }
}
// Brook slice, in core centimetres. These are decorative roots, never collision bodies.
const BROOK_COVER_MIN: [i32; 2] = [-5400, 1200];
const BROOK_COVER_MAX: [i32; 2] = [4000, 6500];
fn in_brook_cover(x: i32, z: i32) -> bool {
    (BROOK_COVER_MIN[0]..BROOK_COVER_MAX[0]).contains(&x)
        && (BROOK_COVER_MIN[1]..BROOK_COVER_MAX[1]).contains(&z)
}

/// Deterministic Poisson-disc roots for this small presentation patch. Each 49 cm
/// cell can contain at most one root with the 70 cm exclusion radius. The scratch
/// cells are discarded after scene construction; no runtime query/index is added.
fn brook_cover_points() -> Vec<[i32; 2]> {
    const CELL: i32 = 49;
    const RADIUS: i32 = 70;
    let columns = (BROOK_COVER_MAX[0] - BROOK_COVER_MIN[0] + CELL - 1) / CELL;
    let rows = (BROOK_COVER_MAX[1] - BROOK_COVER_MIN[1] + CELL - 1) / CELL;
    let mut cells = vec![None; (columns * rows) as usize];
    let mut points: Vec<[i32; 2]> = Vec::new();
    for candidate in 0..40000 {
        let point = std::array::from_fn(|axis| {
            BROOK_COVER_MIN[axis]
                + (hash(&[candidate as f64, axis as f64, 51391.])
                    * f64::from(BROOK_COVER_MAX[axis] - BROOK_COVER_MIN[axis]))
                    as i32
        });
        let [column, row] =
            std::array::from_fn(|axis| (point[axis] - BROOK_COVER_MIN[axis]) / CELL);
        let mut close = false;
        for r in (row - 2).max(0)..=(row + 2).min(rows - 1) {
            for c in (column - 2).max(0)..=(column + 2).min(columns - 1) {
                if let Some(index) = cells[(r * columns + c) as usize] {
                    let other: [i32; 2] = points[index];
                    close |= (point[0] - other[0]).pow(2) + (point[1] - other[1]).pow(2)
                        < RADIUS * RADIUS;
                }
            }
        }
        if !close {
            cells[(row * columns + column) as usize] = Some(points.len());
            points.push(point);
        }
    }
    points
}

/// Short turf spreads roots across a patch instead of converging into a tall tuft.
/// One opaque mesh is instanced throughout the brook slice; no alpha cards or renderer.
fn brook_turf() -> Geometry {
    let mut turf = Geometry::default();
    for leaf in 0..40 {
        let seed = leaf as f64;
        let root_angle = seed * 2.399963229728653;
        let radius = ((seed + 0.5) / 40.).sqrt() * 0.62;
        let root = [root_angle.sin() * radius, root_angle.cos() * radius];
        let angle = hash(&[seed, 51430.]) * TAU;
        let (dx, dz) = (angle.sin(), angle.cos());
        let height = 0.12 + hash(&[seed, 51431.]) * 0.12;
        let bend = 0.06 + hash(&[seed, 51432.]) * 0.12;
        let width = 0.012 + hash(&[seed, 51433.]) * 0.008;
        let point = |step: usize, side: f64| {
            let t = step as f64 / 2.;
            let reach = bend * t * t;
            let w = width * (1. - t).sqrt() * side;
            [
                root[0] + dx * reach - dz * w,
                -0.025 + height * t - 0.025 * t * t,
                root[1] + dz * reach + dx * w,
            ]
        };
        let q = [point(0, -1.), point(1, -1.), point(1, 1.), point(0, 1.)];
        turf.face(&q);
        turf.face(&[q[3], q[2], q[1], q[0]]);
        let q = [point(1, -1.), point(2, 0.), point(1, 1.)];
        turf.face(&q);
        turf.face(&[q[2], q[1], q[0]]);
    }
    turf
}

/// Short brook turf and woodland ferns are shared instanced, walk-through scenery.
/// The isolated six-blade pyramid clumps elsewhere in Greyhaven are intentionally
/// omitted; saved Outpost grass placements and gameplay collision are unchanged.
pub(crate) fn ground_cover(b: &mut Batcher, s: &Scenery, g: &TerrainGrid) {
    if !s.greyhaven() {
        return;
    }
    use mmorpg_greyhaven::greyhaven_vale::{SPAWN_PLAZA, VALE_BOUNDS};

    let blade = blade();
    let bank_grass = brook_turf();
    let mut fern = Geometry::default();
    for i in 0..8 {
        let angle = i as f64 * TAU / 8.;
        let reach = 0.55 + 0.05 * f64::from(i % 3);
        let spine = |t: f64| [0., 0.48 * (t * PI * 0.9).sin(), reach * t];
        // Small paired leaflets follow an arched stem rather than one broad spike.
        // Reuse the existing blade primitive and one shared mesh for every plant.
        for segment in 0..5 {
            let a = spine(f64::from(segment) / 5.);
            let z = spine(f64::from(segment + 1) / 5.);
            let delta: V = std::array::from_fn(|axis| z[axis] - a[axis]);
            let length = delta.iter().map(|v| v * v).sum::<f64>().sqrt();
            fern.add(
                &blade,
                compose(&[
                    ry(angle),
                    translate(a[0], a[1], a[2]),
                    align_y(delta),
                    scale(0.025, length, 0.025),
                ]),
            );
        }
        for pair in 1..6 {
            let t = f64::from(pair) / 6.;
            let [x, y, z] = spine(t);
            for side in [-1., 1.] {
                fern.add(
                    &blade,
                    compose(&[
                        ry(angle),
                        translate(x, y, z),
                        rx(-0.5),
                        rz(-side * 1.1),
                        scale(0.16, 0.28 * (1. - t * 0.65), 0.045),
                    ]),
                );
            }
        }
    }

    let mut blockers: Vec<_> = s
        .props
        .iter()
        .filter(|prop| prop.collider.is_some())
        .map(Prop::footprint)
        .collect();

    blockers.extend(
        s.collision_surfaces
            .iter()
            .filter(|mesh| {
                // The mill and the world dressing's rocks (#683) stand on the bank.
                mmorpg_greyhaven::greyhaven_vale::fort::BROOK_MILL.contains(&mesh.id)
                    || crate::world_dressing::stand_in(s, mesh.id).is_some()
                    || crate::world_dressing::own_collider(s, mesh.id)
            })
            .map(|mesh| mmorpg_scenery::Rect {
                min: [0, 2].map(|axis| {
                    mesh.vertices
                        .iter()
                        .map(|p| p[axis] + mesh.position[axis])
                        .min()
                        .unwrap_or(0)
                }),
                max: [0, 2].map(|axis| {
                    mesh.vertices
                        .iter()
                        .map(|p| p[axis] + mesh.position[axis])
                        .max()
                        .unwrap_or(0)
                }),
            }),
    );

    let bank_channels: Vec<_> = mmorpg_greyhaven::greyhaven_vale::brook::waters()
        .into_iter()
        .filter_map(|water| water.channel)
        .map(|mut channel| {
            channel.half_width += 100;
            channel
        })
        .collect();

    const CELL: i32 = 360;
    let mut roots = Vec::new();
    for row in VALE_BOUNDS.min[1].div_euclid(CELL)..VALE_BOUNDS.max[1].div_euclid(CELL) {
        for column in VALE_BOUNDS.min[0].div_euclid(CELL)..VALE_BOUNDS.max[0].div_euclid(CELL) {
            let seed = [f64::from(column), f64::from(row)];
            let x =
                column * CELL + (hash(&[seed[0], seed[1], 171.]) * f64::from(CELL)).round() as i32;
            let z = row * CELL + (hash(&[seed[0], seed[1], 173.]) * f64::from(CELL)).round() as i32;
            if !in_brook_cover(x, z) {
                roots.push(([x, z], seed));
            }
        }
    }
    roots.extend(
        brook_cover_points()
            .into_iter()
            .map(|p| (p, p.map(f64::from))),
    );
    for ([x, z], seed) in roots {
        if !VALE_BOUNDS.contains(x, z)
            || mmorpg_greyhaven::greyhaven_vale::beyond_core(x, z) > 0
            || (SPAWN_PLAZA.contains(x, z) && !in_brook_cover(x, z))
            || s.road_distance([x, z]) < if in_brook_cover(x, z) { 35 } else { 240 }
            || s.water_distance_within([x, z], 230) < if in_brook_cover(x, z) { 100 } else { 230 }
            || if in_brook_cover(x, z) {
                bank_channels.iter().any(|channel| channel.contains(x, z))
            } else {
                mmorpg_greyhaven::greyhaven_vale::brook::wet_ground(x, z)
            }
            || s.farmland().iter().any(|field| field.distance([x, z]) == 0)
            || s.terrain_holes
                .iter()
                .any(|hole| hole.distance([x, z]) < 110)
        {
            continue;
        }

        let c = ((x - g.origin[0]).div_euclid(g.step) as usize).min(g.columns - 1);
        let r = ((z - g.origin[1]).div_euclid(g.step) as usize).min(g.rows - 1);
        let (density, wooded) = match g.biomes[r * g.columns + c].name() {
            "woods" => (0.92, true),
            "meadow" => (0.56, false),
            "hub" => (0.42, false),
            "hollow" => (0.34, false),
            "shore" | "foothills" | "plaza" if in_brook_cover(x, z) => (0.8, false),
            _ => continue,
        };
        let density = if in_brook_cover(x, z) {
            // Broad glades and smaller clumps, rather than one evenly occupied field.
            let patch = noise(metres(x), metres(z), 4.2, 51392.);
            let glade = noise(metres(x), metres(z), 15., 51393.);
            ((patch - 0.22) * 3.5).clamp(0., 1.) * (0.75 + glade * 0.25)
        } else if wooded {
            density
        } else {
            // Open ground gathers its turf in patches over about 12 m (#816).
            let patch = noise(metres(x), metres(z), 12., 51394.);
            density * ((patch - 0.35) * 2.5).clamp(0., 1.)
        };
        if hash(&[seed[0], seed[1], 179.]) > density {
            continue;
        }
        // Only visual support is sampled. Avoid clumps across a cliff, path landing,
        // structure or water bank; their authoritative collision is unchanged.
        let (mx, mz) = (metres(x), metres(z));
        let y = surface(g, mx, mz);
        let rise_x = surface(g, mx + 0.7, mz) - surface(g, mx - 0.7, mz);
        let rise_z = surface(g, mx, mz + 0.7) - surface(g, mx, mz - 0.7);
        if rise_x * rise_x + rise_z * rise_z > 0.24
            || blockers.iter().any(|foot| {
                x >= foot.min[0] - 110
                    && x <= foot.max[0] + 110
                    && z >= foot.min[1] - 110
                    && z <= foot.max[1] + 110
            })
        {
            continue;
        }

        let variation = hash(&[seed[0], seed[1], 181.]);
        let pick = ((variation * 3.).floor() as usize).min(2);
        let is_fern = (wooded && hash(&[seed[0], seed[1], 187.]) < 0.70)
            || (in_brook_cover(x, z) && hash(&[seed[0], seed[1], 189.]) < 0.08);
        let turf = in_brook_cover(x, z) && !is_fern;
        if !is_fern && !turf {
            continue;
        }
        let support = if turf {
            // Fit distributed roots to the local ground plane; reject a sharp crease
            // rather than allowing a patch to bridge a ditch or float above a bank.
            let (sx, sz) = (rise_x / 1.4, rise_z / 1.4);
            if [[-0.8, -0.8], [-0.8, 0.8], [0.8, -0.8], [0.8, 0.8]]
                .iter()
                .any(|[dx, dz]| {
                    (surface(g, mx + dx, mz + dz) - (y + sx * dx + sz * dz)).abs() > 0.04
                })
            {
                continue;
            }
            align_y(norm([-sx, 1., -sz]))
        } else {
            ID
        };
        let color = if is_fern {
            [0x405c32, 0x53723c, 0x6b7942][pick]
        } else {
            [0x667c47, 0x73834d, 0x81905a][pick]
        };
        let size = 0.8 + 0.45 * hash(&[seed[0], seed[1], 183.]);
        b.instance(
            if is_fern {
                "greyhaven-fern-understory"
            } else {
                "greyhaven-brook-turf"
            },
            color,
            if is_fern { &fern } else { &bank_grass },
            compose(&[
                translate(mx, y, mz),
                support,
                ry(TAU * hash(&[seed[0], seed[1], 185.])),
                scale(size, size, size),
            ]),
            [mx, mz],
            Cull::Detail,
        );
    }
}
/// Climbable cliffs wear handhold routes fitted to their rock surfaces (#512).
fn cliff(m: &mut Model, p: &Prop, climbable: bool, scenery: &Scenery, frame: Affine) {
    // The rock skin belongs to cliffs. Climbing cues follow its authored facets, rather
    // than the conservative bounds, which may extend metres beyond a sculpted crown.
    if !climbable {
        return;
    }
    let [hx, hy, hz] = half(p);
    let mut put = |c, shape, a| m.handholds.push((c, shape, a));
    if let Some(mesh) = scenery
        .collision_surfaces
        .iter()
        .find(|mesh| Some(mesh.id) == p.collider)
    {
        let mut geometry = Geometry::default();
        for triangle in &mesh.triangles {
            geometry.face(&triangle.map(|index| {
                std::array::from_fn(|axis| {
                    metres(mesh.vertices[index as usize][axis] + mesh.position[axis])
                        - frame.t[axis]
                })
            }));
        }
        // Authored cliffs are already in world axes; their prop frame only translates them.
        crate::handholds::cliff(&geometry, seed(p), &mut put);
    } else {
        crate::handholds::block(&[([hx, hz], 0., hy * 2.)], seed(p), &mut put);
    }
}

fn campfire(m: &mut Model, p: &Prop, index: usize, f: Affine) -> Animated {
    m.cull = Cull::Mid;
    let [hx, _, hz] = half(p);
    let r = hx.min(hz) * 0.85;
    for i in 0..9 {
        let a = i as f64 / 9. * TAU;
        m.put(
            if i % 2 == 0 { STONE_DARK } else { STONE },
            blob(0, false, 0.25, i as f64),
            at(a.sin() * r, 0.05, a.cos() * r, 0.16, 0.12, 0.16),
        );
    }
    for i in 0..3 {
        let a = i as f64 / 3. * PI;
        let (dx, dz) = (a.sin() * r * 0.8, a.cos() * r * 0.8);
        m.beam(DARK, [-dx, 0.05, -dz], [dx, 0.18, dz], 0.07, 5);
    }
    m.put(EMBER, disc(8), at(0., 0.03, 0., r * 0.7, 1., r * 0.7));
    let mut flame = Geometry::default();
    flame.add(
        &frustum(6, 0., true, true, 0.),
        at(0., 0., 0., 0.32, 0.9, 0.32),
    );
    flame.add(
        &frustum(5, 0., true, true, 0.),
        at(0.12, 0., 0.05, 0.18, 0.62, 0.18),
    );
    let mut core = Geometry::default();
    core.add(
        &frustum(5, 0., true, true, 0.),
        at(-0.04, 0., -0.03, 0.18, 0.55, 0.18),
    );
    let draws = [
        (format!("campfire-{index}-flame"), FIRE, flame),
        (format!("campfire-{index}-core"), CORE, core),
    ]
    .into_iter()
    .map(|(id, c, g)| Draw {
        resource_key: format!("scenery:{id}"),
        id,
        geometry: Arc::new(g),
        model: matrix(ID),
        // Flames glow: they are their own light source (#529).
        material: material(c, true),
    })
    .collect();
    Animated {
        draws,
        motion: Motion::Flame {
            base: [f.t[0], f.t[1] + 0.12, f.t[2]],
            seed: index as f64,
        },
    }
}
/// A cave's roof slab (#159): rock with a mossy cap, drawn as its own part so clients can
/// cut it away while the viewer stands under it.
fn cave_roof(p: &Prop, index: usize, scenery: &Scenery) -> Animated {
    if let Some(mesh) = scenery
        .collision_surfaces
        .iter()
        .find(|mesh| Some(mesh.id) == p.collider)
    {
        let [cx, cy, cz] = p.position.map(metres);
        let mut geometry = Geometry::default();
        // The Sunken Shrine's cave cover lies in Stillwater's bed and under its shore (#1343):
        // its top takes the bed's colour under the water and the meadow's grass ashore, so it
        // reads as the ground it closes, not as a slab laid on it.
        let lake = mmorpg_greyhaven::greyhaven_vale::ids::SHRINE_CAVE_ROOF
            .contains(&mesh.id)
            .then(mmorpg_greyhaven::greyhaven_vale::stillwater_lake);
        // The top faces that show the ground they stand for, by its layer: turf ashore, the
        // bed's sand, gravel and silt under the water.
        let mut tops: std::collections::BTreeMap<crate::ground::Layer, Geometry> =
            std::collections::BTreeMap::new();
        for triangle in &mesh.triangles {
            let points = triangle.map(|i| {
                let v = mesh.vertices[i as usize];
                [
                    metres(v[0] + mesh.position[0]) - cx,
                    metres(v[1] + mesh.position[1]) - cy,
                    metres(v[2] + mesh.position[2]) - cz,
                ]
            });
            // The textured underside is a one-sided static surface in cliffs, visible to
            // interior cameras even while the outer mound is cut away for an overhead view.
            if crate::cliffs::ceiling_face(points) {
                continue;
            }
            let world = points.map(|v| [v[0] + cx, v[1] + cy, v[2] + cz]);
            // The stone's tone and moss vary in world space, so adjacent shrine cells' joined
            // shore has no per-cell colour seams.
            let mut color = crate::cliffs::landscape_color(world);
            if let Some(lake) = &lake {
                let centre: V =
                    std::array::from_fn(|axis| world.iter().map(|v| v[axis]).sum::<f64>() / 3.);
                let [ux, uz] = [centre[0], centre[2]].map(|v| (v * 100.).round() as i32);
                let level = metres(lake.surface);
                let u: V = std::array::from_fn(|i| world[1][i] - world[0][i]);
                let v: V = std::array::from_fn(|i| world[2][i] - world[0][i]);
                let up = norm([
                    u[1] * v[2] - u[2] * v[1],
                    u[2] * v[0] - u[0] * v[2],
                    u[0] * v[1] - u[1] * v[0],
                ])[1]
                    > 0.6;
                let wet = lake.contains(ux, uz);
                if !wet && up && centre[1] > level - 0.5 {
                    let land = tops.entry(crate::ground::Layer::Grass).or_default();
                    land.face(&world);
                    // Per corner, so neighbouring faces blend like the terrain's own grass; the
                    // trench the cover closes reads as cliff rock, which its top is not.
                    land.colors.extend(world.iter().map(|&[x, _, z]| {
                        let biome = match scenery
                            .biome_of((x * 100.).round() as i32, (z * 100.).round() as i32)
                        {
                            mmorpg_scenery::Biome::Rock => mmorpg_scenery::Biome::Meadow,
                            biome => biome,
                        };
                        rgb(tone(biome, x, z)).map(f64::from)
                    }));
                    continue;
                }
                if wet && world.iter().all(|v| v[1] < level - 0.02) {
                    let (layer, bed_color) =
                        crate::ground::lake_bed_ground(level - centre[1], centre[0], centre[2]);
                    if up {
                        // Sand, gravel or silt as the bed round it lays them there.
                        let top = tops.entry(layer).or_default();
                        top.face(&world);
                        top.colors.extend(world.iter().map(|&[x, y, z]| {
                            let (_, color) = crate::ground::lake_bed_ground(level - y, x, z);
                            rgb(color).map(f64::from)
                        }));
                        continue;
                    }
                    color = bed_color;
                }
            }
            let first = geometry.p.len();
            geometry.face(&points);
            geometry.colors.extend(std::iter::repeat_n(
                rgb(color).map(f64::from),
                geometry.p.len() - first,
            ));
        }
        crate::ground::project_rock(&mut geometry);
        let mut rock_material = material(0xffffff, false);
        rock_material.ground = Some(crate::ground::Ground::near(
            crate::ground::Layer::Rock,
            false,
        ));
        let mut draws = vec![Draw {
            id: format!("authored-cave-roof-{index}"),
            resource_key: format!("scenery:authored-cave-roof-{index}"),
            geometry: Arc::new(geometry),
            model: matrix(ID),
            material: rock_material,
        }];
        for (layer, mut top) in tops {
            // Projected in world space like the terrain's own ground, then moved into the
            // roof's frame.
            crate::ground::project_top(&mut top, layer);
            for v in &mut top.p {
                *v = [v[0] - cx, v[1] - cy, v[2] - cz];
            }
            let mut top_material = material(0xffffff, false);
            top_material.ground = Some(crate::ground::Ground::near(layer, false));
            let name = layer.name();
            draws.push(Draw {
                id: format!("authored-cave-roof-{index}-{name}"),
                resource_key: format!("scenery:authored-cave-roof-{index}-{name}"),
                geometry: Arc::new(top),
                model: matrix(ID),
                material: top_material,
            });
        }
        let [hx, _, hz] = p.half_extents.map(metres);
        return Animated {
            draws,
            motion: Motion::Roof {
                at: [cx, cy, cz],
                min: [cx - hx, cz - hz],
                max: [cx + hx, cz + hz],
            },
        };
    }
    let [hx, hy, hz] = half(p);
    let t = hy * 2.;
    let s = seed(p);
    let mut m = Model::new(Cull::Always);
    m.box_at(ROCK_DARK, [0., t * 0.3, 0.], [hx, t * 0.3, hz]);
    m.box_at(ROCK, [0., t * 0.8, 0.], [hx - 0.2, t * 0.2, hz - 0.2]);
    m.box_at(MOSS, [0., t + 0.06, 0.], [hx - 0.8, 0.08, hz - 0.8]);
    for i in 0..((hx * hz / 8.).round().clamp(4., 24.) as usize) {
        let j = i as f64;
        let size = 0.8 + hash(&[s * 1e6, j, 3.]) * 1.4;
        let x = (hash(&[s * 1e6, j, 1.]) * 2. - 1.) * (hx - size);
        let z = (hash(&[s * 1e6, j, 2.]) * 2. - 1.) * (hz - size);
        m.put(
            if i % 2 == 0 { ROCK } else { ROCK_DARK },
            blob(0, false, 0.3, s + j),
            at(x, t, z, size, size * 0.5, size * 0.9),
        );
    }
    let at = [
        metres(p.position[0]),
        metres(p.position[1]),
        metres(p.position[2]),
    ];
    animated(
        m,
        |part| format!("cave-roof-{index}-{part}"),
        Motion::Roof {
            at,
            min: [at[0] - hx, at[2] - hz],
            max: [at[0] + hx, at[2] + hz],
        },
    )
}
fn sails(index: usize, hub: V, yaw: f64) -> Animated {
    let mut m = Model::new(Cull::Always);
    m.box_at(DARK, [0.; 3], [0.32, 0.32, 0.22]);
    for arm in 0..4 {
        let r = rz(arm as f64 * PI / 2.);
        m.put(
            WOOD,
            box_shape(),
            compose(&[r, at(0., 3.1, 0.05, 0.1, 3.1, 0.1)]),
        );
        m.put(
            CANVAS,
            box_shape(),
            compose(&[r, at(0.62, 3.6, 0.08, 0.5, 2.3, 0.03)]),
        );
        for y in [1.6, 2.8, 4., 5.2] {
            m.put(
                LIGHT,
                box_shape(),
                compose(&[r, at(0.62, y, 0.12, 0.56, 0.04, 0.03)]),
            );
        }
    }
    animated(
        m,
        |part| format!("windmill-{index}-sails-{part}"),
        Motion::Sail { hub, yaw },
    )
}
/// A lamp's glowing glass in its own frame, for a lamp `h` metres tall.
fn lamp_glass(h: f64) -> V {
    [0.48, h - 0.42, 0.]
}

/// Where each lamp prop's glass hangs in the world (metres): its light (#529). A lamp a
/// settlement lantern post stands over (#683) is lit as that post instead.
pub(crate) fn lamp_lights(s: &Scenery, g: &TerrainGrid) -> Vec<V> {
    s.props
        .iter()
        .filter(|p| p.kind == PropKind::Lamp)
        .filter(|p| {
            p.collider
                .and_then(|id| crate::world_dressing::stand_in(s, id))
                != Some(Kit::SettlementProps)
        })
        .map(|p| {
            let f = if p.kind.graybox() {
                compose(&[
                    translate(
                        metres(p.position[0]),
                        metres(p.position[1]),
                        metres(p.position[2]),
                    ),
                    ry(yaw(p)),
                ])
            } else {
                frame(p, g, 0.)
            };
            point(f, lamp_glass(half(p)[1] * 2.))
        })
        .collect()
}

#[derive(Default)]
pub(crate) struct PropBuild {
    next: usize,
    reeds: BTreeMap<usize, Model>,
    windmills: usize,
    fires: usize,
    roofs: usize,
}

/// Continue in scenery order, preserving the batcher's resource identities and the indices of
/// animated parts between slices.
pub(crate) fn build(
    state: &mut PropBuild,
    b: &mut Batcher,
    s: &Scenery,
    g: &TerrainGrid,
    animations: &mut Vec<Animated>,
) -> bool {
    let end = (state.next + 128).min(s.props.len());
    for index in state.next..end {
        let p = &s.props[index];
        // Trees and rocks are the nature bundle's (#49), ladders and ropes the climbing kit's
        // (#621), the box crags and cliffs (with their worn handholds) the crag kit's (#668);
        // these are their fallback.
        // The nature-drawn rocks are the limestone bundle's blocks, a bundle of their own (#1011).
        b.fallback = if crate::nature::draws(s, p) {
            Some(if matches!(p.kind, PropKind::Rock(_)) {
                Kit::Limestone
            } else {
                Kit::Nature
            })
        } else {
            crate::climbing::draws(p).then_some(Kit::Climbing)
        };
        // The inn is asset-tooling's walk-in bundle (`crate::buildings`), not a procedural block.
        // The shrine (#431) is asset-tooling's kit, an ordinary placed kit (`crate::world_dressing`).
        // Elden's house (#158) is its walk-in bundle too.
        if matches!(p.kind, PropKind::Inn | PropKind::ShrineKit)
            || p.collider == Some(mmorpg_greyhaven::greyhaven_vale::ids::MARSHAL_HOUSE)
            || p.collider
                .is_some_and(|id| mmorpg_greyhaven::greyhaven_vale::ids::PALISADE.contains(&id))
        {
            continue;
        }
        let [hx, hy, hz] = half(p);
        // Rock the content marks climbable wears worn handholds (#512).
        let climbable = p
            .collider
            .and_then(|id| s.climbing().collider(id))
            .is_some_and(|grip| grip == Grip::Rock);
        let mut m = Model::new(Cull::Always);
        // A rope faces out of the face it hangs down (#621).
        let mut f = frame(
            p,
            g,
            if p.kind == PropKind::Rope {
                crate::climbing::face_yaw(p)
            } else {
                0.
            },
        );
        if p.kind.graybox() {
            // Graybox geometry stands exactly at its collider box, whatever the terrain.
            f = compose(&[
                translate(
                    metres(p.position[0]),
                    metres(p.position[1]),
                    metres(p.position[2]),
                ),
                ry(yaw(p)),
            ]);
        }
        let (mut w, mut d, mut h, mut door_yaw) = (hx, hz, hy * 2., yaw(p));
        if matches!(
            p.kind,
            PropKind::Keep
                | PropKind::Inn
                | PropKind::House
                | PropKind::Farmhouse
                | PropKind::Smithy
                | PropKind::Barn
                | PropKind::Windmill
                | PropKind::Tent
                | PropKind::MineEntrance
        ) {
            (f, w, d, h, door_yaw) = building(s, g, p);
        }
        match p.kind {
            PropKind::Keep => keep(&mut m, w, d, h, &climbs_up(s, p, f)),
            PropKind::Inn | PropKind::ShrineKit => {
                unreachable!("the inn and the shrine are drawn from their bundles")
            }
            PropKind::House | PropKind::Farmhouse => {
                house(&mut m, w, d, h, THATCH, p.kind == PropKind::Farmhouse)
            }
            PropKind::Smithy => {
                m.box_at(STONE_DARK, [0., h / 2., 0.], [w, h / 2., d]);
                m.box_at(STONE, [0., 0.3, 0.], [w + 0.02, 0.3, d + 0.02]);
                let rise = w.min(d) * 0.8;
                roof(&mut m, SLATE, w, d, h, rise, 0.5);
                chimney(&mut m, STONE, -w * 0.5, -d * 0.4, h * 0.5, h + rise + 1.4);
                door(&mut m, d, 1.8, 2.6);
                m.box_at(FIRE, [0., 1.3, d + 0.12], [0.7, 0.35, 0.04]);
                m.cylinder(DARK, 7, 1., at(w * 0.55, 0., d + 1.3, 0.32, 0.55, 0.32));
                m.box_at(IRON, [w * 0.55, 0.68, d + 1.3], [0.34, 0.12, 0.16]);
                m.box_at(IRON, [w * 0.55 + 0.4, 0.72, d + 1.3], [0.12, 0.07, 0.1]);
            }
            PropKind::Barn => barn(&mut m, w, d, h),
            PropKind::Windmill => {
                let r = w.min(d);
                m.put(
                    STONE_LIGHT,
                    frustum(8, 0.78, false, true, 0.5),
                    at(0., 0., 0., r, h, r),
                );
                m.put(
                    STONE_DARK,
                    frustum(8, 1., false, true, 0.5),
                    at(0., 0., 0., r + 0.04, 0.5, r + 0.04),
                );
                let top = r * 0.78;
                m.put(
                    ROOF_WOOD,
                    frustum(8, 0., false, true, 0.5),
                    at(0., h, 0., top + 0.35, 2.6, top + 0.35),
                );
                door(&mut m, r * 0.92, 1., 2.);
                m.box_at(WINDOW, [0., h * 0.6, r * 0.86], [0.3, 0.4, 0.06]);
                m.box_at(DARK, [0., h + 0.9, top + 0.45], [0.18, 0.18, 0.5]);
                let anchor = frame(p, g, 0.).t;
                let hub = [
                    anchor[0] + (top + 0.9) * door_yaw.sin(),
                    anchor[1] + h + 0.9,
                    anchor[2] + (top + 0.9) * door_yaw.cos(),
                ];
                animations.push(sails(state.windmills, hub, door_yaw));
                state.windmills += 1;
            }
            PropKind::Well => {
                let r = hx.min(hz);
                m.put(
                    STONE,
                    frustum(16, 1., false, true, 0.5),
                    at(0., 0., 0., r, 1., r),
                );
                m.put(
                    STONE_DARK,
                    frustum(16, 1., false, true, 0.5),
                    at(0., 0.90, 0., r, 0.10, r),
                );
                m.put(
                    0x23384a,
                    disc(16),
                    at(0., 1.005, 0., r * 0.68, 1., r * 0.68),
                );
                for sx in [-1., 1.] {
                    m.box_at(WOOD, [sx * r * 0.84, 1.8, 0.], [0.105, 1., 0.105]);
                }
                m.box_at(DARK, [0., 1.88, 0.], [r + 0.1, 0.06, 0.06]);
                m.box_at(IRON, [0., 1.75, 0.], [0.12, 0.16, 0.12]);
                roof(&mut m, 0x37404a, r + 0.25, r * 0.95, 2.78, 0.62, 0.);
            }
            PropKind::Tree(v) => tree(&mut m, p, v),
            PropKind::Rock(_) => {
                m.cull = if p.collider.is_some() {
                    Cull::Always
                } else {
                    Cull::Mid
                };
                let s = seed(p);
                let body = blob(0, false, 0.25, (s * 7.).floor() + 60.);
                let place = at(0., hy * 0.7, 0., hx, hy * 1.4, hz);
                if climbable {
                    crate::handholds::boulder(
                        &body,
                        place,
                        [0., hy * 0.7, 0.],
                        [hx, hy * 1.4, hz],
                        s,
                        &mut |c, shape, a| m.handholds.push((c, shape, a)),
                    );
                }
                m.put(if s > 0.5 { ROCK } else { ROCK_DARK }, body, place);
                if p.collider.is_some() {
                    m.put(
                        MOSS,
                        blob(0, false, 0.2, 70.),
                        at(hx * 0.2, hy * 1.75, 0., hx * 0.6, hy * 0.3, hz * 0.6),
                    );
                }
            }
            PropKind::Bush => {
                m.cull = Cull::Mid;
                let s = (seed(p) * 6.).floor();
                for (c, seed, p, h) in [
                    (0x4b7a34, s + 30., [0., hy * 0.7, 0.], [hx, hy * 1.1, hx]),
                    (
                        0x5f8f3a,
                        s + 40.,
                        [hx * 0.55, hy * 0.55, hx * 0.3],
                        [hx * 0.7, hy * 0.85, hx * 0.7],
                    ),
                    (
                        0x4b7a34,
                        s + 50.,
                        [-hx * 0.5, hy * 0.45, -hx * 0.35],
                        [hx * 0.62, hy * 0.75, hx * 0.62],
                    ),
                ] {
                    m.put(
                        c,
                        blob(0, true, 0.22, seed),
                        at(p[0], p[1], p[2], h[0], h[1], h[2]),
                    );
                }
            }
            // The clients' grass fields grow the turf (`crate::grass`); a tuft draws nothing.
            PropKind::GrassTuft => {}
            PropKind::Flowers => {
                m.cull = Cull::Near;
                let c = [0xf2d64b, 0xb98ae0, 0xf4f1ea, 0xe5675c][usize::from(p.yaw) % 4];
                m.put(
                    0x5b8a39,
                    blade(),
                    at(0., -0.02, 0., hx * 0.5, hy * 1.4, hx * 0.5),
                );
                for i in 0..3 {
                    let a = i as f64 / 3. * TAU;
                    let h = hy * (1.5 + hash(&[f64::from(p.position[0]), i as f64]) * 0.8);
                    m.put(
                        c,
                        blob(0, true, 0., 90.),
                        at(
                            a.sin() * hx * 0.45,
                            h,
                            a.cos() * hx * 0.45,
                            0.07,
                            0.05,
                            0.07,
                        ),
                    );
                }
            }
            PropKind::Cliff => cliff(&mut m, p, climbable, s, f),
            PropKind::CaveRoof => {
                animations.push(cave_roof(p, state.roofs, s));
                state.roofs += 1;
            }
            PropKind::Campfire => {
                animations.push(campfire(&mut m, p, state.fires, f));
                state.fires += 1;
            }
            PropKind::PalisadeSegment => {
                let along = hx >= hz;
                let l = if along { hx } else { hz } * 2.;
                let r = if along { hz } else { hx };
                let count = (l / (r * 2.)).round().max(1.) as usize;
                let spacing = l / count as f64;
                for i in 0..count {
                    let offset = -l / 2. + spacing * (i as f64 + 0.5);
                    let (x, z) = if along { (offset, 0.) } else { (0., offset) };
                    let j = hash(&[f64::from(p.position[0]), f64::from(p.position[2]), i as f64]);
                    let h = hy * 2. - 0.25 + j * 0.4;
                    let c = if j > 0.5 { WOOD } else { DARK };
                    m.cylinder(c, 6, 1., at(x, 0., z, r, h, r));
                    m.cylinder(c, 6, 0., at(x, h, z, r, 0.55, r));
                }
                for y in [0.9, hy * 2. - 0.7] {
                    m.box_at(
                        TIMBER,
                        [0., y, 0.],
                        if along {
                            [hx, 0.08, r + 0.06]
                        } else {
                            [r + 0.06, 0.08, hz]
                        },
                    );
                }
            }
            PropKind::GatePost => {
                let r = hx.min(hz);
                m.cylinder(DARK, 7, 1., at(0., 0., 0., r, h, r));
                m.cylinder(DARK, 7, 0., at(0., h, 0., r, 0.7, r));
                m.box_at(IRON, [0., h * 0.45, 0.], [r + 0.03, 0.08, r + 0.03]);
                let (x, z) = (metres(p.position[0]), metres(p.position[2]));
                let mut best = None;
                let mut dist = 7.;
                for q in &s.props {
                    if q.kind != PropKind::GatePost {
                        continue;
                    }
                    let other = [metres(q.position[0]), metres(q.position[2])];
                    let d = (other[0] - x).hypot(other[1] - z);
                    if d > 0.01 && d < dist {
                        best = Some(other);
                        dist = d;
                    }
                }
                if let Some(q) = best
                    && (x < q[0] - 1e-6 || ((x - q[0]).abs() < 1e-6 && z < q[1]))
                {
                    let y = h - 0.35;
                    m.beam(TIMBER, [0., y, 0.], [q[0] - x, y, q[1] - z], 0.22, 6);
                    let mid = [(q[0] - x) / 2., y - 0.6, (q[1] - z) / 2.];
                    m.box_at(IRON, [mid[0], y - 0.3, mid[2]], [0.03, 0.25, 0.03]);
                    m.box_at(GLOW, mid, [0.16, 0.2, 0.16]);
                }
            }
            PropKind::Fence => {
                m.cull = Cull::Mid;
                let along = hx >= hz;
                let l = if along { hx } else { hz } * 2.;
                let posts = (l / 2.).round().max(1.) as usize + 1;
                for i in 0..posts {
                    let offset = -l / 2. + l * i as f64 / (posts - 1) as f64;
                    let (x, z) = if along { (offset, 0.) } else { (0., offset) };
                    m.box_at(DARK, [x, hy, z], [0.09, hy, 0.09]);
                }
                for y in [hy * 0.8, hy * 1.6] {
                    m.box_at(
                        WOOD,
                        [0., y, 0.],
                        if along {
                            [hx, 0.05, 0.04]
                        } else {
                            [0.04, 0.05, hz]
                        },
                    );
                }
            }
            PropKind::Tent => {
                m.put(CANVAS, gable(), compose(&[ry(PI / 2.), scale(d, h, w)]));
                m.put(
                    0xa8472f,
                    gable(),
                    compose(&[
                        translate(0., h * 0.02, 0.),
                        ry(PI / 2.),
                        scale(d + 0.02, h * 0.35, w + 0.02),
                    ]),
                );
                m.put(
                    EMBER,
                    pyramid(),
                    compose(&[translate(0., 0., d + 0.02), scale(w * 0.35, h * 0.62, 0.02)]),
                );
                for z in [d, -d] {
                    m.box_at(DARK, [0., h / 2. + 0.15, z], [0.05, h / 2. + 0.15, 0.05]);
                }
            }
            PropKind::Crate => {
                m.cull = Cull::Mid;
                m.box_at(LIGHT, [0., hy, 0.], [hx, hy, hz]);
                for y in [hy * 0.45, hy * 1.55] {
                    m.box_at(DARK, [0., y, 0.], [hx + 0.02, 0.05, hz + 0.02]);
                }
            }
            PropKind::Barrel => {
                m.cull = Cull::Mid;
                m.put(
                    WOOD,
                    frustum(9, 1.12, true, false, 0.),
                    at(0., 0., 0., hx * 0.88, h / 2., hx * 0.88),
                );
                m.cylinder(
                    WOOD,
                    9,
                    1. / 1.12,
                    at(0., h / 2., 0., hx * 0.98, h / 2., hx * 0.98),
                );
                for y in [h * 0.18, h * 0.8] {
                    m.put(
                        IRON,
                        frustum(9, 1., true, false, 0.),
                        at(0., y, 0., hx * 0.96, 0.05, hx * 0.96),
                    );
                }
            }
            PropKind::Cart => {
                m.cull = Cull::Mid;
                m.box_at(WOOD, [0., 0.62, 0.], [hx * 0.8, 0.08, hz]);
                m.box_at(LIGHT, [0., 0.9, hz - 0.04], [hx * 0.8, 0.22, 0.04]);
                m.box_at(LIGHT, [0., 0.9, -hz + 0.04], [hx * 0.8, 0.22, 0.04]);
                m.box_at(LIGHT, [hx * 0.8 - 0.04, 0.9, 0.], [0.04, 0.22, hz]);
                for side in [1., -1.] {
                    m.put(
                        DARK,
                        frustum(10, 1., true, true, 0.),
                        compose(&[
                            translate(hx * 0.25, 0.45, side * (hz + 0.08)),
                            rx(PI / 2.),
                            scale(0.45, 0.1, 0.45),
                        ]),
                    );
                    m.beam(
                        DARK,
                        [-hx * 0.8, 0.6, side * hz * 0.6],
                        [-hx * 1.7, 0.08, side * hz * 0.45],
                        0.05,
                        5,
                    );
                }
                m.box_at(CROP, [0.1, 0.95, 0.], [hx * 0.55, 0.2, hz * 0.7]);
            }
            PropKind::Signpost => {
                m.cull = Cull::Mid;
                m.box_at(WOOD, [0., h / 2., 0.], [0.07, h / 2., 0.07]);
                for (y, turn, l) in [(h - 0.25, 0., 0.55), (h - 0.6, PI * 0.6, 0.5)] {
                    m.rot_box(
                        LIGHT,
                        [0., y, 0.],
                        [l, 0.12, 0.03],
                        compose(&[ry(turn), translate(l * 0.55, 0., 0.)]),
                    );
                }
            }
            PropKind::Lamp => {
                m.cull = Cull::Mid;
                m.box_at(STONE_DARK, [0., 0.15, 0.], [0.18, 0.15, 0.18]);
                m.cylinder(IRON, 6, 0.7, at(0., 0., 0., 0.08, h, 0.08));
                m.box_at(IRON, [0.25, h - 0.05, 0.], [0.3, 0.035, 0.035]);
                m.box_at(GLOW, lamp_glass(h), [0.13, 0.18, 0.13]);
                m.put(IRON, pyramid(), at(0.48, h - 0.24, 0., 0.18, 0.18, 0.18));
            }
            PropKind::MineEntrance => {
                m.box_at(
                    0x141414,
                    [0., h * 0.45, -d * 0.2],
                    [w * 0.72, h * 0.45, d * 0.6],
                );
                for sx in [-1., 1.] {
                    m.box_at(WOOD, [sx * w * 0.78, h / 2., d * 0.4], [0.28, h / 2., 0.28]);
                    m.put(
                        ROCK_DARK,
                        blob(0, false, 0.3, sx + 5.),
                        at(sx * (w + 0.4), 0.3, d * 0.5, 0.9, 0.7, 0.8),
                    );
                }
                m.box_at(DARK, [0., h - 0.25, d * 0.4], [w * 0.95, 0.3, 0.32]);
                m.box_at(DARK, [0., h * 0.72, d * 0.4], [w * 0.78, 0.12, 0.2]);
                // The old mine's timbering (#1195): a second set of posts and a cap in front,
                // braces down to the floor, lagging boards over the cap and two boards that
                // once nailed the mouth shut, one half torn away.
                let front = d + 0.45;
                for sx in [-1., 1.] {
                    m.box_at(
                        DARK,
                        [sx * w * 0.7, h * 0.42, front],
                        [0.16, h * 0.42, 0.16],
                    );
                    m.beam(
                        DARK,
                        [sx * (w + 0.5), 0., front + 0.35],
                        [sx * w * 0.74, h * 0.6, front],
                        0.09,
                        4,
                    );
                }
                m.box_at(DARK, [0., h * 0.86, front], [w * 0.82, 0.16, 0.18]);
                for i in 0..4 {
                    let y = h * 0.86 + 0.25 + i as f64 * 0.21;
                    m.box_at(
                        WOOD,
                        [0., y, d * 0.5],
                        [w * (0.86 - 0.04 * i as f64), 0.09, 0.05],
                    );
                }
                m.beam(
                    LIGHT,
                    [-w * 0.6, h * 0.55, front + 0.2],
                    [w * 0.6, h * 0.62, front + 0.2],
                    0.07,
                    4,
                );
                m.beam(
                    LIGHT,
                    [-w * 0.6, h * 0.12, front + 0.22],
                    [w * 0.05, h * 0.35, front + 0.24],
                    0.07,
                    4,
                );
                for sx in [-0.45, 0.45] {
                    m.box_at(IRON, [sx, 0.05, d + 2.4], [0.04, 0.04, 2.8]);
                }
                for i in 0..6 {
                    m.box_at(
                        DARK,
                        [0., 0.02, d + 0.2 + i as f64 * 0.9],
                        [0.7, 0.04, 0.12],
                    );
                }
            }
            // A ladder (#490): two rails up its collider and a rung every 30 cm, across its
            // wider side.
            PropKind::Ladder => {
                let along = hx >= hz;
                let (w, d) = if along { (hx, hz) } else { (hz, hx) };
                let flip = |x: f64, z: f64| if along { [x, z] } else { [z, x] };
                for side in [-1., 1.] {
                    let [x, z] = flip(side * (w - 0.04), 0.);
                    m.box_at(DARK, [x, hy, z], {
                        let [hx, hz] = flip(0.04, d);
                        [hx, hy, hz]
                    });
                }
                let rungs = (hy * 2. / 0.3).floor() as usize;
                for i in 1..rungs {
                    let [hx, hz] = flip(w - 0.06, d * 0.6);
                    m.box_at(WOOD, [0., i as f64 * 0.3, 0.], [hx, 0.025, hz]);
                }
            }
            // A rope (#621): a cord down the front of its column, 0.3 m off the face (local
            // −Z), from a beam stub under the face's top.
            PropKind::Rope => {
                m.box_at(LIGHT, [0., hy, hz], [0.025, hy, 0.025]);
                m.box_at(DARK, [0., hy * 2. - 0.2, 0.], [0.08, 0.08, hz + 0.05]);
            }
            // A loading dock (#59): a stone block with a plank deck.
            PropKind::LoadingDock => {
                m.box_at(STONE, [0., hy - 0.03, 0.], [hx, hy - 0.03, hz]);
                m.box_at(WOOD, [0., hy * 2. - 0.03, 0.], [hx, 0.03, hz]);
            }
            // A ramp (#59): planks over a stone wedge, rising toward local +Z. The planks are a
            // veneer on its walked slope: trim, so the ramp collides as its wedge (#683).
            PropKind::Ramp => {
                m.put(STONE, wedge(), at(0., 0., 0., hx, hy * 2., hz));
                m.trim = true;
                m.put(WOOD, wedge(), at(0., 0.03, 0., hx * 0.9, hy * 2., hz));
                m.trim = false;
            }
            // Graybox level geometry (#552): the collider box with a lighter walkable top, and
            // plain wedges for ramps. Seen across a whole arena: never culled, in the largest batches.
            PropKind::GrayboxWall | PropKind::GrayboxTower | PropKind::GrayboxWalkway => {
                m.cull = Cull::Always;
                let (side, top) = match p.kind {
                    PropKind::GrayboxWall => (GRAYBOX_WALL, GRAYBOX_WALL_TOP),
                    PropKind::GrayboxTower => (GRAYBOX_TOWER, GRAYBOX_TOWER_TOP),
                    _ => (GRAYBOX_WALKWAY, GRAYBOX_WALKWAY_TOP),
                };
                let cap = (hy * 0.5).min(0.04);
                m.box_at(side, [0., hy - cap, 0.], [hx, hy - cap, hz]);
                m.box_at(top, [0., hy * 2. - cap, 0.], [hx, cap, hz]);
            }
            PropKind::GrayboxRamp => {
                m.cull = Cull::Always;
                m.put(GRAYBOX_RAMP, wedge(), at(0., 0., 0., hx, hy * 2., hz));
            }
            PropKind::Dock => {
                m.cull = Cull::Mid;
                let deck = 0.34;
                let planks = (hx * 2. / 0.5).round() as usize;
                for i in 0..planks {
                    m.box_at(
                        if i % 2 == 0 { LIGHT } else { WOOD },
                        [-hx + 0.25 + i as f64 * 0.5, deck, 0.],
                        [0.24, 0.05, hz],
                    );
                }
                for x in [-hx + 0.3, 0., hx - 0.3] {
                    for z in [hz - 0.1, -hz + 0.1] {
                        m.cylinder(DARK, 6, 1., at(x, -0.4, z, 0.1, deck + 0.75, 0.1));
                    }
                }
            }
            PropKind::CropRow => {
                m.cull = Cull::Far;
                m.box_at(shade(0x6e4d32, 0.9), [0., 0.06, 0.], [hx, 0.08, hz * 0.8]);
                m.cull = Cull::Near;
                let count = (hx * 2. / 0.7).floor() as usize;
                for i in 0..count {
                    let x = -hx + 0.35 + i as f64 * 0.7;
                    let j = hash(&[f64::from(p.position[2]), i as f64]);
                    let h = 0.55 + j * 0.25;
                    m.put(
                        STEM,
                        blade(),
                        compose(&[
                            translate(x, 0.08, 0.),
                            ry(j * 6.),
                            scale(0.12, h * 0.8, 0.12),
                        ]),
                    );
                    m.put(
                        CROP,
                        blade(),
                        compose(&[
                            translate(x + 0.12, 0.08, 0.05),
                            ry(j * 9. + 1.),
                            scale(0.13, h, 0.13),
                        ]),
                    );
                }
                m.cull = Cull::Far;
                m.box_at(mix(STEM, CROP, 0.5), [0., 0.3, 0.], [hx - 0.2, 0.12, 0.16]);
            }
            PropKind::Waystone => {
                m.box_at(STONE_DARK, [0., 0.12, 0.], [hx + 0.05, 0.12, hz + 0.05]);
                m.put(
                    0x8e98a6,
                    frustum(4, 0.7, false, true, 0.5),
                    at(0., 0.24, 0., hx * 1.25, h - 0.6, hz * 1.25),
                );
                m.put(
                    0x8e98a6,
                    frustum(4, 0., false, true, 0.5),
                    at(0., h - 0.36, 0., hx * 0.88, 0.5, hz * 0.88),
                );
                for (x, z, r) in [
                    (0., 1., 0.),
                    (0., -1., PI),
                    (1., 0., PI / 2.),
                    (-1., 0., -PI / 2.),
                ] {
                    m.rot_box(
                        RUNE,
                        [x * hx * 1.02, h * 0.55, z * hz * 1.02],
                        [0.12, 0.28, 0.03],
                        ry(r),
                    );
                }
            }
            PropKind::Gravestone => {
                m.cull = Cull::Mid;
                let top = hy * 2. - hx;
                m.box_at(STONE_DARK, [0., top / 2., 0.], [hx, top / 2., hz]);
                m.put(
                    STONE_DARK,
                    frustum(8, 1., true, true, 0.),
                    compose(&[translate(0., top, -hz), rx(PI / 2.), scale(hx, hz * 2., hx)]),
                );
                m.box_at(0x6e4d32, [0., 0.06, hz + 0.55], [hx * 0.9, 0.08, 0.5]);
            }
            PropKind::Reeds => {
                let group = (seed(p) * 3.).floor() as usize;
                let target = state
                    .reeds
                    .entry(group)
                    .or_insert_with(|| Model::new(Cull::Always));
                for i in 0..5 {
                    let a = i as f64 / 5. * TAU;
                    let h = hy
                        * 2.
                        * (0.8
                            + hash(&[
                                f64::from(p.position[0]),
                                f64::from(p.position[2]),
                                i as f64,
                            ]) * 0.45);
                    let mut local = Model::new(Cull::Always);
                    local.put(
                        0x8e9a52,
                        blade(),
                        compose(&[
                            translate(a.sin() * hx * 1.2, -0.05, a.cos() * hx * 1.2),
                            ry(a),
                            rx(-0.08),
                            scale(0.06, h, 0.06),
                        ]),
                    );
                    if i % 2 == 0 {
                        local.cylinder(
                            0x6b4a2e,
                            5,
                            1.,
                            at(
                                a.sin() * hx * 1.2,
                                h * 0.78,
                                a.cos() * hx * 1.2,
                                0.045,
                                0.2,
                                0.045,
                            ),
                        );
                    }
                    for mut part in local.parts {
                        part.a = compose(&[f, part.a]);
                        target.parts.push(part);
                    }
                }
            }
        }
        // An Outpost kit building (#420) keeps its blockout as the fallback while the kit is
        // not drawn.
        let stand_in = p
            .collider
            .and_then(|id| crate::world_dressing::stand_in(s, id));
        if let Some(id) = p.collider.filter(|&id| {
            mmorpg_greyhaven::greyhaven_vale::fort::dresses(id) || stand_in == Some(Kit::Outpost)
        }) {
            animations.push(animated(
                m,
                |part| format!("outpost-fallback-{id}-{part}"),
                Motion::Fallback {
                    frame: f,
                    kit: Kit::Outpost,
                },
            ));
            continue;
        }
        // A settlement prop placed over this prop's collider (#851, #683) replaces its procedural
        // model, which stays only as the stand-in while the props are not drawn.
        if let (Some(id), Some(Kit::SettlementProps)) = (p.collider, stand_in) {
            animations.push(animated(
                m,
                |part| format!("settlement-stand-in-{id}-{part}"),
                Motion::Fallback {
                    frame: f,
                    kit: Kit::SettlementProps,
                },
            ));
            continue;
        }
        // Graybox level geometry is the fallback for a composition kit's piece over its body
        // (the fortress kit, #591), hidden once the client draws that piece.
        if p.kind.graybox() {
            animations.push(animated(
                m,
                |part| format!("graybox-{index}-{part}"),
                Motion::Fallback {
                    frame: f,
                    kit: Kit::Graybox(index),
                },
            ));
            continue;
        }
        let instance = matches!(
            p.kind,
            PropKind::Tree(_) | PropKind::Rock(_) | PropKind::GrassTuft
        );
        for (c, shape, a) in m.handholds {
            crate::handholds::draw(b, c, shape, compose(&[f, a]));
        }
        if let (Some(drawn), Some(collider)) = (b.drawn.as_mut(), p.collider) {
            drawn.extend(m.parts.iter().filter(|part| !part.trim).map(|part| {
                let a = compose(&[f, part.a]);
                DrawnPart {
                    collider,
                    kind: p.kind,
                    points: part.g.p.iter().map(|&v| point(a, v)).collect(),
                }
            }));
        }
        for part in m.parts {
            b.put(
                part.c,
                &part.g,
                compose(&[f, part.a]),
                metres(p.position[0]),
                metres(p.position[2]),
                part.cull,
                instance,
            );
        }
    }
    state.next = end;
    if end < s.props.len() {
        return false;
    }
    b.fallback = None;
    for (group, m) in std::mem::take(&mut state.reeds) {
        animations.push(animated(
            m,
            |part| format!("reeds-{group}-{part}"),
            Motion::Reed {
                phase: group as f64 * 2.1,
                ground_y: 0.,
            },
        ));
    }
    // A well windlass (#891) is only its frame and drum: the bare stone curb under it, which
    // collides as the well's curb (`village_props::curb`, #683), is drawn here.
    for (entry, f) in crate::settlement_props::frames(s) {
        if entry != "settlement.props.well-windlass" {
            continue;
        }
        let (_, [r, h, _]) = mmorpg_greyhaven::greyhaven_vale::village_props::curb();
        let (r, h) = (metres(r), metres(h) * 2.);
        let mut m = Model::new(Cull::Always);
        m.put(
            STONE,
            frustum(16, 1., false, true, 0.5),
            at(0., 0., 0., r, h, r),
        );
        m.put(
            STONE_DARK,
            frustum(16, 1., false, true, 0.5),
            at(0., h - 0.1, 0., r, 0.1, r),
        );
        m.put(
            0x23384a,
            disc(16),
            at(0., h + 0.005, 0., r * 0.68, 1., r * 0.68),
        );
        for part in m.parts {
            b.instance(
                "settlement-curb",
                part.c,
                &part.g,
                compose(&[f, part.a]),
                [f.t[0], f.t[2]],
                part.cull,
            );
        }
    }
    // The market square's settlement props (#421) stand as boxes of their collision proxies
    // while the client does not draw the props.
    let square = crate::settlement_props::fallback_frames(s);
    if !square.is_empty() {
        let mut m = Model::new(Cull::Always);
        for (entry, frame) in square {
            for ([x, y, z], [hx, hy, hz], colour) in crate::settlement_props::fallback(entry) {
                m.put(
                    colour,
                    box_shape(),
                    compose(&[frame, translate(x, y, z), scale(hx, hy, hz)]),
                );
            }
        }
        animations.push(animated(
            m,
            |part| format!("settlement-fallback-{part}"),
            Motion::Fallback {
                frame: ID,
                kit: Kit::SettlementProps,
            },
        ));
    }
    true
}

#[cfg(test)]
mod ground_cover_tests {
    use super::*;

    #[test]
    fn short_turf_reaches_the_settlement_and_its_roots_follow_the_ground() {
        mmorpg_greyhaven::install();
        let scenery = mmorpg_scenery::greyhaven_vale_scenery();
        let grid = scenery.terrain_grid(crate::TERRAIN_STEP_UNITS);
        let mut batcher = Batcher::default();
        ground_cover(&mut batcher, &scenery, &grid);
        let groups = batcher.finish();
        let turf: Vec<_> = groups
            .iter()
            .flat_map(|group| &group.draws)
            .filter(|draw| draw.id.contains("greyhaven-brook-turf"))
            .collect();
        assert!(!turf.is_empty());
        assert!(turf.iter().any(
            |draw| mmorpg_greyhaven::greyhaven_vale::SPAWN_PLAZA.contains(
                (draw.model[12] * 100.) as i32,
                (draw.model[14] * 100.) as i32
            )
        ));
        let water = mmorpg_greyhaven::greyhaven_vale::brook::channel();
        for draw in turf {
            let m = draw.model.map(f64::from);
            for p in draw
                .geometry
                .p
                .iter()
                .filter(|p| (p[1] + 0.025).abs() < 1e-8)
            {
                let world: [f64; 3] = std::array::from_fn(|axis| {
                    m[axis] * p[0] + m[4 + axis] * p[1] + m[8 + axis] * p[2] + m[12 + axis]
                });
                let height = world[1] - surface(&grid, world[0], world[2]);
                assert!(
                    (-0.08..=0.02).contains(&height),
                    "floating turf root {world:?}, height {height}"
                );
                assert!(!water.contains((world[0] * 100.) as i32, (world[2] * 100.) as i32));
            }
        }
    }

    #[test]
    fn brook_roots_are_deterministic_and_leave_seventy_centimetres_between_plants() {
        let points = brook_cover_points();
        assert!(!points.is_empty());
        assert_eq!(points, brook_cover_points());
        for (i, point) in points.iter().enumerate() {
            assert!(in_brook_cover(point[0], point[1]));
            for other in &points[i + 1..] {
                assert!((point[0] - other[0]).pow(2) + (point[1] - other[1]).pow(2) >= 70 * 70);
            }
        }
    }
}
