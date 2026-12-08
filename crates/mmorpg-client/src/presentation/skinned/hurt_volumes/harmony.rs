//! The gameplay-geometry harmony audit (#1692), for review (`--ignored`), and the source of each
//! body plan's generated description and agreement ([`description`], which the checks in
//! `sim-combat`'s `hurt::body` read). It measures where the shapes the zone simulates disagree with
//! the skinned body both clients draw, through the same posing, zone driver and joint groups the
//! hurt-volume generator uses ([`super`]):
//!
//! - **Collision.** The movement capsule (`physics::capsule_dimensions` of the body's box, the
//!   posture trim of #1605 for a player) against the posed mesh: how far the mesh reaches past
//!   its radius across, past its top and below its bottom, how much air it leaves either side,
//!   and the share of vertices outside it.
//! - **Hurt.** The volumes the zone places for that tick (a player's from `hitbox_debug`, a
//!   beast's from its pose or track as the zone picks it) against the mesh: per part the share of
//!   the part's vertices outside every volume and how far, and the share of the volume outside
//!   the mesh's visual hull (its front, side and top silhouettes, so a lower bound of the volume
//!   where no body is).
//! - **Strikes.** Each basic strike's drawn weapon each tick around its contact against the
//!   slash frame the zone tests then, and the strike's reach and band against the drawn tip.
//! - **Bites.** Each beast's blow ball against its head's furthest reach over the attack clip.
//! - **Bounds.** Each plan's whole-body bound (#1653) against the mesh and the capsule.
//!
//! `MMORPG_HARMONY_OUT=DIR` also writes side and front views (SVG) of a few frames.
use super::*;
use mmorpg_core::hurt::{self, PoseBlend};
use mmorpg_core::physics::Vec3i;
use std::fmt::Write as _;

/// Centimetres a zone unit is.
const CM_PER_UNIT: f32 = 1.;
/// The player's height in centimetres.
const PLAYER_CM: f32 = 180.;

/// One posed mesh in a body frame, centimetres: feet at the origin, facing +Z.
struct Mesh {
    points: Vec<[f32; 3]>,
    joints: Vec<String>,
    triangles: Vec<[usize; 3]>,
}

/// `character` posed by `layers`, carried by `to_cm` into the body frame in centimetres.
fn pose_mesh(
    character: &Model,
    layers: &[Layer],
    hold: Option<&Hold>,
    to_cm: impl Fn([f32; 3]) -> [f32; 3],
) -> Mesh {
    let globals = character.globals_holding(layers, hold);
    let palette = character.palette(&globals);
    let mut mesh = Mesh {
        points: Vec::new(),
        joints: Vec::new(),
        triangles: Vec::new(),
    };
    for primitive in &character.primitives {
        let mut index = Vec::with_capacity(primitive.positions.len());
        for (position, influences) in primitive.positions.iter().zip(&primitive.influences) {
            let mut at = [0.; 3];
            let mut total = 0.;
            for &(slot, weight) in influences {
                if weight <= 0. {
                    continue;
                }
                let m = &palette[usize::from(slot)];
                for (r, axis) in at.iter_mut().enumerate() {
                    *axis += weight
                        * (m[r] * position[0]
                            + m[4 + r] * position[1]
                            + m[8 + r] * position[2]
                            + m[12 + r]);
                }
                total += weight;
            }
            if total <= 0. {
                index.push(None);
                continue;
            }
            let name = influences
                .iter()
                .max_by(|a, b| a.1.total_cmp(&b.1))
                .and_then(|&(slot, _)| {
                    character.names[character.slots[usize::from(slot)].0].clone()
                })
                .unwrap_or_default();
            index.push(Some(mesh.points.len()));
            mesh.points.push(to_cm(at.map(|axis| axis / total)));
            mesh.joints.push(name);
        }
        for t in primitive.indices.as_chunks::<3>().0 {
            if let (Some(a), Some(b), Some(c)) = (
                index[t[0] as usize],
                index[t[1] as usize],
                index[t[2] as usize],
            ) {
                mesh.triangles.push([a, b, c]);
            }
        }
    }
    mesh
}

/// A capsule in centimetres.
#[derive(Clone, Copy, Debug)]
struct Cap {
    part: BodyPart,
    a: [f32; 3],
    b: [f32; 3],
    r: f32,
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn segment_distance(p: [f32; 3], a: [f32; 3], b: [f32; 3]) -> f32 {
    let (d, ap) = (sub(b, a), sub(p, a));
    let length = dot(d, d);
    let t = if length <= 0. {
        0.
    } else {
        (dot(ap, d) / length).clamp(0., 1.)
    };
    let q = [a[0] + d[0] * t, a[1] + d[1] * t, a[2] + d[2] * t];
    dot(sub(p, q), sub(p, q)).sqrt()
}

/// How far `p` lies outside every capsule (0 inside one).
fn outside(p: [f32; 3], caps: &[Cap]) -> f32 {
    caps.iter()
        .map(|cap| segment_distance(p, cap.a, cap.b) - cap.r)
        .fold(f32::MAX, f32::min)
        .max(0.)
}

/// The mesh's front (x, y), side (z, y) and top (x, z) silhouettes on a grid.
struct Hull {
    cell: f32,
    min: [f32; 3],
    size: [usize; 3],
    views: [Vec<bool>; 3],
}

/// The axes of each view: front, side, top.
const VIEWS: [[usize; 2]; 3] = [[0, 1], [2, 1], [0, 2]];

impl Hull {
    fn of(mesh: &Mesh, cell: f32) -> Self {
        let mut min = [f32::MAX; 3];
        let mut max = [f32::MIN; 3];
        for p in &mesh.points {
            for axis in 0..3 {
                min[axis] = min[axis].min(p[axis]);
                max[axis] = max[axis].max(p[axis]);
            }
        }
        let min = min.map(|v| v - 2. * cell);
        let size: [usize; 3] =
            std::array::from_fn(|axis| ((max[axis] - min[axis]) / cell).ceil() as usize + 3);
        let mut views: [Vec<bool>; 3] = VIEWS.map(|[u, v]| vec![false; size[u] * size[v]]);
        for (view, [u, v]) in VIEWS.iter().enumerate() {
            let grid = &mut views[view];
            for t in &mesh.triangles {
                let q = t.map(|i| {
                    let p = mesh.points[i];
                    [(p[*u] - min[*u]) / cell, (p[*v] - min[*v]) / cell]
                });
                let lo = [0, 1].map(|k| {
                    q.iter()
                        .map(|p| p[k])
                        .fold(f32::MAX, f32::min)
                        .floor()
                        .max(0.) as usize
                });
                let hi =
                    [0, 1].map(|k| q.iter().map(|p| p[k]).fold(f32::MIN, f32::max).ceil() as usize);
                let edge = |a: [f32; 2], b: [f32; 2], p: [f32; 2]| {
                    (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])
                };
                let area = edge(q[0], q[1], q[2]);
                for j in lo[1]..=hi[1].min(size[*v] - 1) {
                    for i in lo[0]..=hi[0].min(size[*u] - 1) {
                        let p = [i as f32 + 0.5, j as f32 + 0.5];
                        let w = [
                            edge(q[1], q[2], p),
                            edge(q[2], q[0], p),
                            edge(q[0], q[1], p),
                        ];
                        let inside = if area.abs() < 1e-6 {
                            false
                        } else if area > 0. {
                            w.iter().all(|&w| w >= -0.5)
                        } else {
                            w.iter().all(|&w| w <= 0.5)
                        };
                        if inside {
                            grid[j * size[*u] + i] = true;
                        }
                    }
                }
            }
            // A vertex marks its own cell too, so a sliver triangle is never lost.
            for p in &mesh.points {
                let i = ((p[*u] - min[*u]) / cell) as usize;
                let j = ((p[*v] - min[*v]) / cell) as usize;
                if i < size[*u] && j < size[*v] {
                    grid[j * size[*u] + i] = true;
                }
            }
        }
        Self {
            cell,
            min,
            size,
            views,
        }
    }

    fn filled(&self, view: usize, p: [f32; 3]) -> bool {
        let [u, v] = VIEWS[view];
        let i = (p[u] - self.min[u]) / self.cell;
        let j = (p[v] - self.min[v]) / self.cell;
        if i < 0. || j < 0. {
            return false;
        }
        let (i, j) = (i as usize, j as usize);
        i < self.size[u] && j < self.size[v] && self.views[view][j * self.size[u] + i]
    }

    /// Whether `p` lies inside every silhouette: inside the visual hull.
    fn holds(&self, p: [f32; 3]) -> bool {
        (0..3).all(|view| self.filled(view, p))
    }
}

/// The share of `cap`'s volume outside the hull, sampled on a grid `step` apart.
fn volume_outside(cap: &Cap, hull: &Hull, step: f32) -> f32 {
    let lo: [f32; 3] = std::array::from_fn(|i| cap.a[i].min(cap.b[i]) - cap.r);
    let hi: [f32; 3] = std::array::from_fn(|i| cap.a[i].max(cap.b[i]) + cap.r);
    let (mut inside, mut out) = (0u32, 0u32);
    let count = |i: usize| ((hi[i] - lo[i]) / step).ceil() as usize + 1;
    for x in 0..count(0) {
        for y in 0..count(1) {
            for z in 0..count(2) {
                let p = [
                    lo[0] + x as f32 * step,
                    lo[1] + y as f32 * step,
                    lo[2] + z as f32 * step,
                ];
                if segment_distance(p, cap.a, cap.b) > cap.r {
                    continue;
                }
                inside += 1;
                if !hull.holds(p) {
                    out += 1;
                }
            }
        }
    }
    if inside == 0 {
        0.
    } else {
        out as f32 / inside as f32
    }
}

/// The collision capsule of one tick, centimetres about the body's axis: radius, bottom, top.
#[derive(Clone, Copy, Debug)]
struct Collider {
    r: f32,
    bottom: f32,
    top: f32,
    /// The trimmed box's top: the capsule's, but for a ball above its box (#1692).
    box_top: f32,
}

impl Collider {
    /// A box `half` units, trimmed `trim` (bottom, top, side) units, as the physics body's
    /// `Trim::capsule` makes it.
    fn of(half: [i32; 3], trim: [i32; 3]) -> Self {
        let [bottom, top, side] = trim.map(|units| u16::try_from(units).unwrap_or(0));
        let (_, r) = mmorpg_core::physics::Trim { bottom, top, side }
            .capsule(Vec3i::new(half[0], half[1], half[2]));
        let height = 2. * half[1] as f32;
        let bottom = trim[0] as f32;
        let box_top = height - trim[1] as f32;
        Self {
            r: r * CM_PER_UNIT,
            bottom: bottom * CM_PER_UNIT,
            // A body wider than tall is a ball on its feet, above its box (#1692).
            top: box_top.max(bottom + 2. * r) * CM_PER_UNIT,
            box_top: box_top * CM_PER_UNIT,
        }
    }

    fn outside(&self, p: [f32; 3]) -> f32 {
        let a = [0., self.bottom + self.r, 0.];
        let b = [0., (self.top - self.r).max(self.bottom + self.r), 0.];
        (segment_distance(p, a, b) - self.r).max(0.)
    }
}

/// The `share` quantile of `values` (0 when empty).
fn quantile_of(values: &mut [f32], share: f32) -> f32 {
    if values.is_empty() {
        return 0.;
    }
    values.sort_by(f32::total_cmp);
    values[((values.len() - 1) as f32 * share).round() as usize]
}

/// What one frame showed.
#[derive(Clone, Debug, Default)]
struct FrameStats {
    /// Per volume: its part, the share of its joints' vertices outside every volume, the 95th
    /// percentile of their distance outside (cm) and the share of the volume outside the hull.
    parts: Vec<(BodyPart, f32, f32, f32)>,
    /// Every vertex: share outside every volume, 95th percentile and largest distance (cm).
    body: [f32; 3],
    /// Collision: share of vertices outside the capsule, how far past its radius across (cm,
    /// within its height), past its top, below its bottom, and the air either side across and
    /// fore and aft (radius less the mesh's half width and half length).
    capsule: [f32; 6],
    /// The mesh's furthest reach from the vertical axis and its lowest and highest point (cm).
    extent: [f32; 3],
    /// The mesh's furthest reach across and fore and aft of the vertical axis (cm).
    half: [f32; 2],
    /// The zone placed volumes this frame.
    hurt: bool,
    /// How far the vertices of joints no volume lists lie outside every volume (cm).
    unlisted: f32,
}

/// Compares one posed mesh with the zone's `caps` and `collider`; `groups` lists the joints of
/// each volume, in the volumes' order.
fn compare(
    mesh: &Mesh,
    caps: &[Cap],
    collider: Collider,
    groups: &[Group],
    scale: f32,
) -> FrameStats {
    let mut stats = FrameStats {
        hurt: !caps.is_empty(),
        ..FrameStats::default()
    };
    // Collision.
    let mut out = 0usize;
    let (mut across, mut above, mut below) = (0f32, 0f32, 0f32);
    let (mut half_x, mut half_z, mut reach) = (0f32, 0f32, 0f32);
    let (mut low, mut high) = (f32::MAX, f32::MIN);
    // The body's width and length leave its wings out (owner decision 2026-12-08 on #1692): a
    // bat collides at its body's width, and its wings overhang like a wolf's muzzle.
    let wing = |joint: &str| {
        groups
            .iter()
            .any(|(part, joints)| *part == BodyPart::Wing && joints.contains(&joint))
    };
    for (p, joint) in mesh.points.iter().zip(&mesh.joints) {
        // A held weapon is no part of the body (#1724): the ogre's club over its head and the
        // skeleton's sword ahead overhang the body as a blade overhangs a player's.
        if super::manifest::HELD.contains(&joint.as_str()) {
            continue;
        }
        if collider.outside(*p) > 0.5 {
            out += 1;
        }
        let xz = p[0].hypot(p[2]);
        if p[1] >= collider.bottom && p[1] <= collider.top {
            across = across.max(xz - collider.r);
        }
        above = above.max(p[1] - collider.top);
        below = below.max(collider.bottom - p[1]);
        if !wing(joint) {
            half_x = half_x.max(p[0].abs());
            half_z = half_z.max(p[2].abs());
        }
        reach = reach.max(xz);
        low = low.min(p[1]);
        high = high.max(p[1]);
    }
    let n = mesh.points.len().max(1) as f32;
    stats.capsule = [
        out as f32 / n,
        across,
        above,
        below,
        collider.r - half_x,
        collider.r - half_z,
    ];
    stats.extent = [reach, low, high];
    stats.half = [half_x, half_z];
    if caps.is_empty() {
        return stats;
    }
    // Hurt: the mesh outside the volumes, the joints the volumes list apart from those they
    // leave out on purpose (a tail, ears' tips, a weapon).
    let listed = |joint: &str| groups.iter().any(|(_, joints)| joints.contains(&joint));
    let mut all = Vec::new();
    let mut unlisted = 0f32;
    for (&p, joint) in mesh.points.iter().zip(&mesh.joints) {
        let d = outside(p, caps);
        if listed(joint) {
            all.push(d);
        } else {
            unlisted = unlisted.max(d);
        }
    }
    let out_all = all.iter().filter(|&&d| d > 0.5).count() as f32 / all.len().max(1) as f32;
    let max_all = all.iter().copied().fold(0., f32::max);
    let p95_all = quantile_of(&mut all, 0.95);
    stats.body = [out_all, p95_all, max_all];
    stats.unlisted = unlisted;
    let hull = Hull::of(mesh, scale / 120.);
    for (cap, (_, joints)) in caps.iter().zip(groups) {
        let mut own: Vec<f32> = mesh
            .points
            .iter()
            .zip(&mesh.joints)
            .filter(|(_, joint)| joints.contains(&joint.as_str()))
            .map(|(&p, _)| outside(p, caps))
            .collect();
        let share = if own.is_empty() {
            0.
        } else {
            own.iter().filter(|&&d| d > 0.5).count() as f32 / own.len() as f32
        };
        let p95 = quantile_of(&mut own, 0.95);
        let empty = volume_outside(cap, &hull, scale / 90.);
        stats.parts.push((cap.part, share, p95, empty));
    }
    stats
}

/// The worst of each measure over a clip's frames, with the frame it was at.
#[derive(Clone, Debug, Default)]
struct Worst {
    frames: usize,
    hurt_frames: usize,
    /// (value, frame label) per measure.
    values: BTreeMap<String, (f32, String)>,
    /// The volume most outside the mesh's hull: its share (percent), frame and part.
    empty: Option<(f32, String, BodyPart)>,
    /// The first frame's mesh top and half width and length (cm).
    first: Option<[f32; 3]>,
}

impl Worst {
    fn see(&mut self, key: impl Into<String>, value: f32, at: &str) {
        let key = key.into();
        let entry = self.values.entry(key).or_insert((f32::MIN, String::new()));
        if value > entry.0 {
            *entry = (value, at.to_owned());
        }
    }

    fn add(&mut self, stats: &FrameStats, at: &str) {
        self.frames += 1;
        self.first
            .get_or_insert([stats.extent[2], stats.half[0], stats.half[1]]);
        let [share, across, above, below, air_x, air_z] = stats.capsule;
        self.see("capsule.out%", share * 100., at);
        self.see("capsule.across", across, at);
        self.see("capsule.above", above, at);
        self.see("capsule.below", below, at);
        // Air is reported as its largest (the capsule widest past the mesh).
        self.see("capsule.air_x", air_x, at);
        self.see("capsule.air_z", air_z, at);
        self.see("mesh.reach", stats.extent[0], at);
        self.see("mesh.high", stats.extent[2], at);
        self.see("mesh.-low", -stats.extent[1], at);
        if !stats.hurt {
            return;
        }
        self.hurt_frames += 1;
        self.see("body.out%", stats.body[0] * 100., at);
        self.see("body.p95", stats.body[1], at);
        self.see("body.max", stats.body[2], at);
        self.see("unlisted.max", stats.unlisted, at);
        for (index, &(part, share, p95, empty)) in stats.parts.iter().enumerate() {
            let name = format!("{part:?}{index}");
            self.see(format!("part.{name}.out%"), share * 100., at);
            self.see(format!("part.{name}.p95"), p95, at);
            self.see(format!("part.{name}.empty%"), empty * 100., at);
            if self
                .empty
                .as_ref()
                .is_none_or(|worst| empty * 100. > worst.0)
            {
                self.empty = Some((empty * 100., at.to_owned(), part));
            }
        }
    }

    fn get(&self, key: &str) -> Option<&(f32, String)> {
        self.values.get(key)
    }
}

/// `volumes` (thousandths of a body's height, feet at the origin, facing +Z) in centimetres.
fn caps_of(blend: PoseBlend, height_cm: f32) -> Vec<Cap> {
    let placed = hurt::place(blend, Vec3i::ZERO, 0, 100_000);
    let k = height_cm / 100_000.;
    placed
        .volumes()
        .map(|volume| Cap {
            part: volume.part,
            a: volume.capsule.ends[0].map(|v| v as f32 * k),
            b: volume.capsule.ends[1].map(|v| v as f32 * k),
            r: volume.capsule.radius as f32 * k,
        })
        .collect()
}

/// A representative template's name, its box half extents (units) and every template's name
/// and height (cm).
type Shipped = (String, [i32; 3], Vec<(String, i32)>);

/// The shipped body of a beast `kind`.
fn shipped(kind: Kind) -> Option<Shipped> {
    let content = mmorpg_core::greyhaven_vale::content();
    let templates: Vec<_> = content
        .creature_templates()
        .iter()
        .filter(|template| {
            template.prop().is_none() && Kind::of_family(template.family) == Some(kind)
        })
        .collect();
    let first = templates.first()?;
    let others = templates
        .iter()
        .map(|template| (template.name.clone(), 2 * template.half_extents[1]))
        .collect();
    Some((first.name.clone(), first.half_extents, others))
}

/// A clip a beast is audited through and how the zone poses its body over it.
enum Shape {
    /// One fixed pose.
    Pose(HurtPose),
    /// A track from the clip's start.
    Track(HurtTrack),
    /// A beast's walk or run loop (#1692), the clip drawn at the zone's phase of each tick.
    Gait(hurt::Gait),
    /// No volumes (a dead body).
    None,
}

/// What one beast clip is: a label, the clip timeline (clips in order with their durations),
/// how many ticks to sample and the zone's shape over it.
struct BeastClip {
    label: String,
    timeline: Vec<&'static str>,
    ticks: u64,
    shape: Shape,
}

/// `phased`: the zone keys the body's idle and rest by its gait clock (#1762), else it stands
/// in one pose through them.
fn beast_clips(kind: Kind, character: &Model, phased: bool) -> Vec<BeastClip> {
    let clips = kind.clips();
    let plan = kind.body_plan();
    let duration = |clip: &str| character.clips.get(clip).map_or(0., |clip| clip.duration);
    let ticks = |seconds: f32| ((seconds * 60.).round() as u64).clamp(1, 240);
    let mut list = Vec::new();
    let mut add = |label: &str, timeline: Vec<&'static str>, ticks: u64, shape: Shape| {
        if timeline.iter().all(|clip| duration(clip) > 0.) {
            list.push(BeastClip {
                label: label.to_owned(),
                timeline,
                ticks,
                shape,
            });
        }
    };
    let available = |clip: &str| duration(clip) > 0.;
    // Standing still (#1762): the idle over one cycle at the zone's phase, and out of a fight
    // the rest where the model has one; a body the zone stands in one pose, the idle clip.
    for (label, gait) in [("idle", hurt::Gait::Idle), ("rest", hurt::Gait::Rest)] {
        let (clip, rate) = creature_gait(clips, &available, gait, GaitPace::of_phased(plan));
        let measured = hurt::gait_track(plan, gait).filter(|_| phased);
        match measured {
            Some(track) => {
                let ticks = u64::from(track.cycle.div_ceil(u32::from(rate.max(1)))).clamp(1, 240);
                add(label, vec![clip], ticks, Shape::Gait(gait));
            }
            None if gait == hurt::Gait::Idle => add(
                label,
                vec![clips.idle],
                ticks(duration(clips.idle)),
                Shape::Pose(HurtPose::Stand),
            ),
            None => {}
        }
    }
    // A gait over one cycle of its loop at the rate the presenter plays it.
    for (label, gait) in [("walk", hurt::Gait::Walk), ("run", hurt::Gait::Run)] {
        let (clip, rate) = creature_gait(clips, &available, gait, GaitPace::of_phased(plan));
        if gait == hurt::Gait::Walk && clips.walk == clips.run {
            continue;
        }
        let cycle = hurt::loop_cycle(duration(clip));
        let ticks = u64::from(cycle.div_ceil(u32::from(rate.max(1)))).clamp(1, 240);
        let shape = if hurt::gait_track(plan, gait).is_some() {
            Shape::Gait(gait)
        } else {
            Shape::Pose(HurtPose::Move)
        };
        add(label, vec![clip], ticks, shape);
    }
    if let (Some(family), Some(bites)) = (family(kind), clips.bites) {
        for heavy in [false, true] {
            let attack = if heavy {
                CreatureAttack::Heavy
            } else {
                CreatureAttack::Quick
            };
            let Some(contact) = mmorpg_core::contact_ticks(family, attack) else {
                continue;
            };
            let first = bites.attacks[usize::from(attack.code())];
            let mut timeline = vec![first];
            if let Some((next, _)) = bites.follow {
                timeline.push(next);
            }
            add(
                if heavy { "bite-heavy" } else { "bite-quick" },
                timeline,
                u64::from(contact) + 1,
                Shape::Track(HurtTrack::Bite(plan, heavy)),
            );
        }
    }
    if reacting_beasts().contains(&kind) {
        for &reaction in <HitReaction as strum::VariantArray>::VARIANTS {
            let clip = reaction_clip(kind, reaction);
            add(
                &format!("react-{reaction:?}"),
                vec![clip],
                u64::from(hurt::reaction_ticks(plan, reaction)),
                Shape::Track(HurtTrack::Reaction(plan, reaction)),
            );
        }
    }
    let death = clips.deaths.map_or(clips.death, |deaths| deaths[0]);
    add("death", vec![death], ticks(duration(death)), Shape::None);
    list
}

/// The clip and its time `seconds` into `timeline`.
fn at_time(character: &Model, timeline: &[&'static str], seconds: f32) -> (&'static str, f32) {
    let mut left = seconds;
    for (index, &clip) in timeline.iter().enumerate() {
        let duration = character.clips[clip].duration;
        if left <= duration || index + 1 == timeline.len() {
            return (clip, left.clamp(0., duration));
        }
        left -= duration;
    }
    unreachable!("a timeline has a clip")
}

/// One body plan's audit: its clips' worst values.
struct Audited {
    name: String,
    height_cm: f32,
    collider: Collider,
    clips: Vec<(String, Worst)>,
    notes: Vec<String>,
    /// The body's name in the checks, its plan and the manifest height it should have.
    body: String,
    plan: BodyPlan,
    height_of: String,
    /// The heights it is drawn, struck and boxed at (cm).
    sizes: [f32; 3],
}

/// A beast's body as the zone and the clients size it: drawn `drawn_cm` tall (the presenter
/// fits the model to it), its volumes scaled to `hurt_cm`, colliding as `collider`.
#[derive(Clone, Copy)]
struct Sizes {
    drawn_cm: f32,
    hurt_cm: f32,
    collider: Collider,
    /// Whether the zone keys its idle and rest by its gait clock, as a beast creature's or a
    /// raised skeleton's (#1762); a Druid's wolf form and companion stand in one pose.
    phased: bool,
}

fn audit_beast(kind: Kind, out: Option<&std::path::Path>) -> Option<Audited> {
    let (name, half, others) = shipped(kind)?;
    let height_cm = 2. * half[1] as f32;
    let sizes = Sizes {
        drawn_cm: height_cm,
        hurt_cm: height_cm,
        collider: Collider::of(half, [0, 0, 0]),
        phased: true,
    };
    let mut notes = vec![format!(
        "{name}, box {half:?} units; shipped heights {}",
        others
            .iter()
            .map(|(name, h)| format!("{name} {h} cm"))
            .collect::<Vec<_>>()
            .join(", ")
    )];
    if !reacting_beasts().contains(&kind) {
        notes.push("no hit reactions of its own: its reaction clips are not audited".into());
    }
    let plan = kind.body_plan();
    Some(audit_sized(
        kind,
        [format!("{kind:?} ({plan:?})"), format!("{plan:?}"), name],
        sizes,
        notes,
        out,
        true,
    ))
}

/// `names`: the report's title, the body's name in the checks and its manifest height's.
fn audit_sized(
    kind: Kind,
    names: [String; 3],
    sizes: Sizes,
    notes: Vec<String>,
    out: Option<&std::path::Path>,
    views: bool,
) -> Audited {
    let [title, body, height_of] = names;
    let character = &asset(kind).model;
    let plan = kind.body_plan();
    let Sizes {
        drawn_cm,
        hurt_cm,
        collider,
        phased,
    } = sizes;
    let height_cm = drawn_cm;
    let groups = groups(kind);
    let scale = height_cm / 1_000.;
    let mut clips = Vec::new();
    for clip in beast_clips(kind, character, phased) {
        let mut worst = Worst::default();
        for tick in 0..clip.ticks {
            let seconds = tick as f32 / 60.;
            let (name, time) = match &clip.shape {
                // The clip at the zone's phase, as the presenter pins it (gait clock offset 0).
                &Shape::Gait(gait) => {
                    let track = hurt::gait_track(plan, gait).expect("a measured gait");
                    #[allow(clippy::cast_possible_truncation)]
                    let time = hurt::loop_seconds(tick as f64, track.rate, track.cycle) as f32;
                    (clip.timeline[0], time)
                }
                _ => at_time(character, &clip.timeline, seconds),
            };
            // Posed as `posed` poses a beast: its model fitted to its height, here the body's.
            let full = pose_mesh(character, &[Layer::single(name, time)], None, |at| {
                [
                    (at[0] - character.centre[0]) * 1_000. / character.height * scale,
                    (at[1] - character.floor) * 1_000. / character.height * scale,
                    (at[2] - character.centre[1]) * 1_000. / character.height * scale,
                ]
            });
            let blend = match &clip.shape {
                &Shape::Pose(pose) => Some(PoseBlend::at(plan, pose)),
                &Shape::Track(track) => PoseBlend::along(track, tick)
                    .or_else(|| Some(PoseBlend::at(plan, HurtPose::Stand))),
                &Shape::Gait(gait) => PoseBlend::along(HurtTrack::Gait(plan, gait), tick),
                Shape::None => None,
            };
            let caps = blend.map_or_else(Vec::new, |blend| caps_of(blend, hurt_cm));
            let label = format!("t{tick}");
            let stats = compare(&full, &caps, collider, &groups, height_cm);
            worst.add(&stats, &label);
            if let Some(dir) = out
                && (if views {
                    wanted_view(kind, &clip.label, tick, clip.ticks)
                } else {
                    title.starts_with("Druid wolf form") && clip.label == "idle" && tick == 0
                })
            {
                let name = if views {
                    format!("{kind:?}-{}-t{tick}", clip.label).to_lowercase()
                } else {
                    format!("druid-wolf-form-{}-t{tick}", clip.label)
                };
                write_view(dir, &name, &full, &caps, collider, None, &[]);
            }
        }
        clips.push((clip.label, worst));
    }
    Audited {
        name: title,
        height_cm,
        collider,
        clips,
        notes,
        body,
        plan,
        height_of,
        sizes: [drawn_cm, hurt_cm, collider.box_top - collider.bottom],
    }
}

/// The frames written as views.
fn wanted_view(kind: Kind, clip: &str, tick: u64, ticks: u64) -> bool {
    matches!(
        (kind, clip),
        (Kind::Wolf, "idle" | "run" | "bite-quick")
            | (Kind::Boar, "idle" | "bite-heavy")
            | (Kind::Bear, "idle" | "bite-heavy")
            | (Kind::Spider, "idle")
            | (Kind::Lurker, "idle" | "bite-quick")
            | (Kind::Rat, "idle")
    ) && (tick == 0
        || (clip.starts_with("bite") && tick + 1 == ticks)
        || (clip == "run" && tick == ticks / 4))
}

// ---- The humanoid, driven through the zone ----

/// What one tick of the driven humanoid showed, in its body frame (feet, facing), centimetres.
struct Seen {
    mesh: Mesh,
    caps: Vec<Cap>,
    collider: Collider,
    /// The zone's slash frames while a strike winds up, with ticks to contact.
    slash: Option<(u16, Vec<[[f32; 3]; 2]>)>,
    /// The drawn weapon's segment (grip, far end), when it holds one that strikes.
    blade: Option<[[f32; 3]; 2]>,
    /// The track the zone follows for the body this tick, short.
    track: String,
    /// The winding strike's reach and band (units), as the zone tests it.
    sector: Option<(i32, [i32; 2])>,
    tick: u64,
    /// The height the presenter draws the figure at (cm).
    drawn_cm: f32,
}

/// A short name of the zone's track for a body.
fn track_name(track: Option<(HurtTrack, u64, u16)>) -> String {
    match track {
        None => "pose".into(),
        Some((HurtTrack::Loop(key), tick, _)) => format!("loop {:?} @{tick}", key.motion),
        Some((HurtTrack::Strike(_, variant), tick, _)) => format!("strike {variant:?} @{tick}"),
        Some((HurtTrack::Reaction(_, reaction), tick, _)) => format!("{reaction:?} @{tick}"),
        Some((track, tick, _)) => format!("{track:?} @{tick}"),
    }
}

impl Driver {
    /// The subject's body this tick, drawn and simulated, in its frame.
    fn seen(&mut self, striker: Option<&str>) -> Seen {
        let projection = self
            .zone
            .snapshot_for_player(SUBJECT)
            .expect("a projection");
        let seconds = projection.tick as f64 / f64::from(mmorpg_core::TICK_HZ);
        self.presenter.push(&projection, seconds);
        let units: Vec<_> = projection
            .entities
            .iter()
            .map(|record| SampledUnit {
                record: record.clone(),
                centre: self.presenter.rendered(record.position),
                yaw: (f64::from(record.facing) / 65_536. * std::f64::consts::TAU) as f32,
            })
            .collect();
        let frame = self.presenter.frame(&FrameInput {
            snapshot: &projection,
            units: &units,
            viewer: Viewer::default(),
            seconds,
            dt: 1. / f64::from(mmorpg_core::TICK_HZ),
            reduced_motion: false,
            bar_yaw: 0.,
        });
        let unit = frame
            .imported
            .iter()
            .find(|unit| unit.entity == EntityRef::Player(SUBJECT))
            .expect("the presenter draws the subject");
        let debug = self.zone.hitbox_debug();
        let body = debug
            .bodies
            .iter()
            .find(|body| body.entity == EntityRef::Player(SUBJECT))
            .expect("a body");
        let facing = projection
            .entities
            .iter()
            .find(|record| record.id == SUBJECT && record.kind == mmorpg_core::EntityKind::Player)
            .map_or(0, |record| record.facing);
        let feet_units = [
            body.centre[0],
            body.centre[1] - body.half[1],
            body.centre[2],
        ];
        let feet = feet_units.map(|axis| f64::from(axis) / 100.);
        let character = &asset(Kind::Ranger).model;
        let to_body = figure_frame(character, unit.root, unit.height, feet, facing);
        let k = PLAYER_CM / 1_000.;
        // The off hand on a two-handed haft, as the clients draw it (#1718).
        let hold = unit
            .loadout
            .and_then(|loadout| super::super::Equipment::loadout(loadout).hold());
        let mesh = pose_mesh(character, &unit.animation.layers, hold.as_ref(), |at| {
            to_body(at).map(|v| v * k)
        });
        let angle = f64::from(facing) / 65_536. * std::f64::consts::TAU;
        let (s, c) = (angle.sin() as f32, angle.cos() as f32);
        let local = |p: [i32; 3]| {
            let d = [
                (p[0] - feet_units[0]) as f32,
                (p[1] - feet_units[1]) as f32,
                (p[2] - feet_units[2]) as f32,
            ];
            [d[0] * c - d[2] * s, d[1], d[0] * s + d[2] * c]
        };
        let caps = body
            .volumes
            .iter()
            .map(|volume| Cap {
                part: volume.part,
                a: local(volume.ends[0]),
                b: local(volume.ends[1]),
                r: volume.radius as f32,
            })
            .collect();
        let collider = Collider::of(body.half, body.trim);
        let slash = debug
            .strikes
            .iter()
            .find(|strike| strike.player == SUBJECT)
            .filter(|strike| !strike.slash.segments.is_empty())
            .map(|strike| {
                (
                    strike.contact,
                    strike
                        .slash
                        .segments
                        .iter()
                        .map(|[a, b]| [local(*a), local(*b)])
                        .collect(),
                )
            });
        let blade = striker.and_then(|striker| {
            let (joint, frame, ends) = striking(unit.loadout, striker)?;
            let held = mul(
                &character.joint(joint, &unit.animation.layers)?.elements,
                &frame,
            );
            Some(ends.map(|y| {
                let m = mul(&held, &trs([0., y, 0.], [0., 0., 0., 1.], [1.; 3]));
                to_body([m[12], m[13], m[14]]).map(|v| v * k)
            }))
        });
        let sector = debug
            .strikes
            .iter()
            .find(|strike| strike.player == SUBJECT)
            .map(|strike| (strike.reach, strike.band));
        let track = track_name(self.zone.hurt_track(EntityRef::Player(SUBJECT)));
        Seen {
            mesh,
            caps,
            collider,
            slash,
            blade,
            track,
            sector,
            tick: projection.tick,
            drawn_cm: (unit.height * 100.) as f32,
        }
    }

    fn step_seen(&mut self, striker: Option<&str>) -> Seen {
        self.zone.advance_tick().expect("a tick");
        self.seen(striker)
    }
}

/// What strikes for `striker` (a joint the clip records) with `loadout` in hand: the joint, the
/// frame along which the weapon lies and its two ends (metres), as the blade sweeps measure it.
fn striking(loadout: Option<Loadout>, striker: &str) -> Option<(&'static str, M4, [f32; 2])> {
    let descriptor: serde_json::Value =
        serde_json::from_slice(ranger_file(ranger_bundle::SOCKETS)).expect("sockets");
    let item = loadout.and_then(|loadout| {
        let items = &super::super::Equipment::loadout(loadout).items;
        if loadout == Loadout::BowAndQuiver {
            let (joint, socket) = socket(&descriptor, BOW_HAND_SOCKET);
            return (joint == striker)
                .then(|| (items[0].0.floor, items[0].0.height, joint, socket));
        }
        items
            .iter()
            .find(|(_, joint, _)| *joint == striker)
            .map(|(item, joint, socket)| (item.floor, item.height, *joint, *socket))
    });
    match (item, striker) {
        (Some((floor, height, joint, socket)), _) => {
            Some((joint, socket.elements, [floor, floor + height]))
        }
        (None, "hand_r" | "hand_l") => {
            let (joint, socket) = socket(&descriptor, &format!("{striker}.weapon"));
            Some((joint, socket.elements, [0., 0.08]))
        }
        _ => None,
    }
}

/// One humanoid action audited: the frames it showed, labelled by ticks since the first and the
/// zone's track then. With `timeline`, every third frame is also listed there.
fn audit_frames(
    frames: &[Seen],
    worst: &mut Worst,
    groups: &[Group],
    mut timeline: Option<&mut String>,
) {
    let start = frames.first().map_or(0, |seen| seen.tick);
    for seen in frames {
        let stats = compare(&seen.mesh, &seen.caps, seen.collider, groups, PLAYER_CM);
        let label = format!("t+{} {}", seen.tick - start, seen.track);
        worst.add(&stats, &label);
        if let Some(timeline) = timeline.as_deref_mut()
            && (seen.tick - start).is_multiple_of(3)
        {
            let worst_part = stats
                .parts
                .iter()
                .max_by(|a, b| a.2.total_cmp(&b.2))
                .map_or_else(String::new, |(part, _, p95, _)| {
                    format!("{p95:.0} {part:?}")
                });
            let _ = writeln!(
                timeline,
                "| +{} | {} | {:.0}–{:.0} | {:.0}–{:.0} | {:.0} | {:.0} | {:.0} | {worst_part} |",
                seen.tick - start,
                seen.track,
                seen.collider.bottom,
                seen.collider.top,
                stats.extent[1],
                stats.extent[2],
                stats.capsule[1],
                stats.body[0] * 100.,
                stats.body[1],
            );
        }
    }
}

/// The humanoid holding `family`: idle, walk, run, its four basic strikes, and (sword only) the
/// roll, jump, landing and hit reactions. Also each strike's blade check, its line in `strikes`
/// and its row in `rows`. Returns the clips and the height the figure is drawn at (cm).
fn audit_humanoid(
    family: WeaponFamily,
    strikes: &mut Vec<String>,
    rows: &mut Vec<StrikeRow>,
    timelines: &mut String,
    out: Option<&std::path::Path>,
) -> (Vec<(String, Worst)>, f32) {
    let groups = groups(Kind::Ranger);
    let mut clips = Vec::new();
    let mut drawn_cm = f32::NAN;
    let contacts = super::super::blade_sweeps::contacts();
    // Idle and the loops.
    for (label, command, slowed) in [
        ("idle", None, false),
        ("run", Some((1, 0)), false),
        ("walk", Some((1, 0)), true),
    ] {
        let mut setup = Setup::holding(family, family != WeaponFamily::Unarmed);
        if slowed {
            if setup.class.is_none() {
                continue;
            }
            setup.foe = Some(-1_500);
        }
        let mut driver = Driver::new(setup);
        if slowed {
            driver.slow();
        }
        if let Some((forward, strafe)) = command {
            driver.command(ZoneCommand::Move {
                forward,
                strafe,
                facing: 0,
            });
        }
        for _ in 0..45 {
            driver.tick(false);
        }
        let frames: Vec<Seen> = (0..48).map(|_| driver.step_seen(None)).collect();
        if label == "idle" {
            drawn_cm = frames[0].drawn_cm;
        }
        let mut worst = Worst::default();
        audit_frames(&frames, &mut worst, &groups, None);
        if let Some(dir) = out
            && family == WeaponFamily::Sword
        {
            let seen = &frames[if label == "run" { 7 } else { 0 }];
            write_view(
                dir,
                &format!("humanoid-sword-{label}"),
                &seen.mesh,
                &seen.caps,
                seen.collider,
                None,
                &[],
            );
        }
        clips.push((label.to_owned(), worst));
    }
    // The basic strikes.
    for variant in [
        StrikeVariant::First,
        StrikeVariant::Second,
        StrikeVariant::Finisher,
        StrikeVariant::Running,
    ] {
        let has = |clip: &str| asset(Kind::Ranger).model.clips.contains_key(clip);
        let Some((clip, _)) = Kind::Ranger.melee_strike(family, variant, has) else {
            continue;
        };
        let striker = contacts.get(clip).map(|(joint, _)| joint.clone());
        // A class that wields the family, so the presenter dresses its own loadout.
        let mut setup = Setup::holding(family, true);
        setup.class = setup.class.and_then(|class| {
            Some(class)
                .filter(|&class| family.wielded_by(Some(class)))
                .or_else(|| {
                    PlayerClass::VARIANTS
                        .iter()
                        .copied()
                        .find(|&class| family.wielded_by(Some(class)))
                })
        });
        let mut driver = Driver::new(setup);
        let swing = ZoneCommand::Swing {
            facing: 0,
            aim: None,
        };
        let before = match variant {
            StrikeVariant::Second => 1,
            StrikeVariant::Finisher => 2,
            _ => 0,
        };
        if variant == StrikeVariant::Running {
            driver.command(ZoneCommand::Move {
                forward: 1,
                strafe: 0,
                facing: 0,
            });
            for _ in 0..40 {
                driver.tick(false);
            }
        }
        driver.command(swing);
        let mut pressed = 0;
        let mut frames = Vec::new();
        let mut started = false;
        // The slash frames last seen while the strike wound up.
        let mut segments = Vec::new();
        let mut contact_tick = None;
        for step in 0..600 {
            let seen = driver.step_seen(striker.as_deref());
            if variant == StrikeVariant::Running && step == 1 {
                driver.command(ZoneCommand::Move {
                    forward: 0,
                    strafe: 0,
                    facing: 0,
                });
            }
            let track = driver.zone.hurt_track(EntityRef::Player(SUBJECT));
            if pressed < before
                && let Some((HurtTrack::Strike(_, current), _, _)) = track
                && current.is_chain()
                && usize::from(current.next_chain()) == pressed + 1
            {
                driver.command(swing);
                pressed += 1;
            }
            let ours = matches!(track, Some((HurtTrack::Strike(f, v), _, _)) if f == family && v == variant);
            if ours {
                if let Some((ticks, slash)) = &seen.slash {
                    contact_tick.get_or_insert(seen.tick + u64::from(*ticks));
                    segments.clone_from(slash);
                }
                started = true;
                frames.push(seen);
            } else if started {
                break;
            }
        }
        let label = format!("strike-{variant:?}");
        let mut worst = Worst::default();
        audit_frames(&frames, &mut worst, &groups, None);
        clips.push((label.clone(), worst));
        // The drawn blade each tick around the contact against the frame the zone tests then.
        let Some(contact_tick) = contact_tick else {
            strikes.push(format!(
                "| {family:?} | {variant:?} | `{clip}` | no slash seen | | | | |"
            ));
            continue;
        };
        let profile = mmorpg_core::FamilyMelee::of(family).strike(variant);
        // The reach and band the zone tests the strike with (its weapon's look's, if any).
        let (reach, band) = frames.iter().find_map(|seen| seen.sector).unwrap_or((
            profile.reach_units,
            mmorpg_core::FamilyMelee::of(family).band,
        ));
        let mut gaps = Vec::new();
        let mut tip_reach = 0f32;
        let (mut tip_low, mut tip_high) = (f32::MAX, f32::MIN);
        for seen in &frames {
            let Some([grip, far]) = seen.blade else {
                continue;
            };
            let offset = seen.tick as i64 - contact_tick as i64;
            if !(-4..=2).contains(&offset) {
                continue;
            }
            tip_reach = tip_reach.max(far[0].hypot(far[2]));
            tip_low = tip_low.min(far[1].min(grip[1]));
            tip_high = tip_high.max(far[1].max(grip[1]));
            let frame = (8 + 2 * offset) as usize;
            if let Some([zone_grip, zone_far]) = segments.get(frame) {
                let d = |p: [f32; 3], q: [f32; 3]| dot(sub(p, q), sub(p, q)).sqrt();
                // The trace lists the end nearer the body's axis first: pair the ends either way.
                let gap = d(far, *zone_far)
                    .max(d(grip, *zone_grip))
                    .min(d(far, *zone_grip).max(d(grip, *zone_far)));
                gaps.push((offset, gap));
            }
        }
        let start = frames.first().map_or(contact_tick, |seen| seen.tick);
        rows.push(StrikeRow {
            family,
            variant,
            clip,
            gaps: std::array::from_fn(|index| {
                let offset = index as i64 - 4;
                gaps.iter()
                    .find(|(at, _)| *at == offset)
                    .map(|(_, gap)| *gap)
            }),
            blade: frames.iter().map(|seen| seen.blade).collect::<Option<_>>(),
            contact: contact_tick.saturating_sub(start),
        });
        let worst_gap =
            gaps.iter().copied().fold(
                (0, 0f32),
                |worst, gap| if gap.1 > worst.1 { gap } else { worst },
            );
        let at_contact = gaps
            .iter()
            .find(|(offset, _)| *offset == 0)
            .map_or(f32::NAN, |g| g.1);
        let rate = contacts.get(clip).map_or(f32::NAN, |(_, seconds)| {
            seconds / (f32::from(profile.contact_ticks) / 60.)
        });
        if gaps.is_empty() {
            strikes.push(format!(
                "| {family:?} | {variant:?} | `{clip}` | {rate:.2} | – | – (strikes with `{}`, no weapon) | {reach} | [{}, {}] |",
                striker.as_deref().unwrap_or("?"),
                band[0],
                band[1],
            ));
        } else {
            strikes.push(format!(
                "| {family:?} | {variant:?} | `{clip}` | {rate:.2} | {at_contact:.0} | {:.0} (tick {:+}) | {reach} vs {:.0}+30 | [{}, {}] vs [{:.0}, {:.0}] |",
                worst_gap.1,
                worst_gap.0,
                tip_reach,
                band[0],
                band[1],
                tip_low,
                tip_high,
            ));
        }
        if let Some(dir) = out
            && family == WeaponFamily::Sword
            && variant == StrikeVariant::Finisher
            && let Some(seen) = frames.iter().find(|seen| seen.tick == contact_tick)
        {
            write_view(
                dir,
                "humanoid-sword-finisher-contact",
                &seen.mesh,
                &seen.caps,
                seen.collider,
                seen.blade,
                &segments,
            );
        }
    }
    if family != WeaponFamily::Sword {
        return (clips, drawn_cm);
    }
    // The roll, the jump and its landing, and the hit reactions.
    for (label, command) in [("roll", ZoneCommand::Roll), ("jump", ZoneCommand::Jump)] {
        let mut driver = Driver::new(Setup::holding(family, true));
        driver.command(command);
        let mut frames = Vec::new();
        for _ in 0..160 {
            frames.push(driver.step_seen(None));
        }
        let mut worst = Worst::default();
        let _ = writeln!(
            timelines,
            "\n#### {label}\n\n| Tick | Zone track | Capsule cm | Mesh cm | Mesh past capsule across cm | Mesh outside volumes % | p95 cm | Worst part p95 cm |\n|---|---|---|---|---|---|---|---|"
        );
        audit_frames(&frames, &mut worst, &groups, Some(timelines));
        if let Some(dir) = out {
            let picks: &[usize] = if label == "roll" { &[9, 45] } else { &[15, 81] };
            for &pick in picks {
                let seen = &frames[pick];
                write_view(
                    dir,
                    &format!("humanoid-sword-{label}-t{pick}"),
                    &seen.mesh,
                    &seen.caps,
                    seen.collider,
                    None,
                    &[],
                );
            }
        }
        clips.push((label.to_owned(), worst));
    }
    for &reaction in <HitReaction as strum::VariantArray>::VARIANTS {
        let mut driver = Driver::new(Setup::holding(family, true));
        driver.react(reaction);
        let ticks = hurt::reaction_ticks(BodyPlan::Humanoid, reaction);
        let mut frames = vec![driver.seen(None)];
        for _ in 1..ticks {
            frames.push(driver.step_seen(None));
        }
        let mut worst = Worst::default();
        let label = format!("react-{reaction:?}");
        audit_frames(&frames, &mut worst, &groups, None);
        if let Some(dir) = out
            && reaction == HitReaction::Knockback
        {
            let seen = &frames[frames.len() / 3];
            write_view(
                dir,
                "humanoid-knockback-third",
                &seen.mesh,
                &seen.caps,
                seen.collider,
                None,
                &[],
            );
        }
        clips.push((label, worst));
    }
    // Death: the clip at its end, standing on the figure's feet; the zone has no volumes for a
    // dead body and keeps its upright capsule.
    let character = &asset(Kind::Ranger).model;
    let death = Kind::Ranger.clips().death;
    let duration = character.clips[death].duration;
    let rest = Frame {
        p: [0.; 3],
        q: [0., 0., 0., 1.],
    };
    let to_body = figure_frame(character, rest, f64::from(PLAYER_CM) / 100., [0.; 3], 0);
    let mut worst = Worst::default();
    for step in 0..=12 {
        let time = duration * step as f32 / 12.;
        let mesh = pose_mesh(character, &[Layer::single(death, time)], None, |at| {
            to_body(at).map(|v| v * PLAYER_CM / 1_000.)
        });
        let collider = Collider::of(mmorpg_core::PLAYER_HALF_EXTENTS_UNITS, [0, 0, 0]);
        let stats = compare(&mesh, &[], collider, &groups, PLAYER_CM);
        worst.add(&stats, &format!("death {time:.2}s"));
    }
    clips.push(("death".to_owned(), worst));
    (clips, drawn_cm)
}

// ---- Views ----

/// Writes the side (z, y) and front (x, y) views of one frame as an SVG.
fn write_view(
    dir: &std::path::Path,
    name: &str,
    mesh: &Mesh,
    caps: &[Cap],
    collider: Collider,
    blade: Option<[[f32; 3]; 2]>,
    slash: &[[[f32; 3]; 2]],
) {
    let height = mesh
        .points
        .iter()
        .map(|p| p[1])
        .fold(collider.top, f32::max)
        + 10.;
    let cell = (height / 160.).max(0.25);
    let hull = Hull::of(mesh, cell);
    let half = mesh
        .points
        .iter()
        .map(|p| p[0].abs().max(p[2].abs()))
        .fold(collider.r, f32::max)
        + 10.;
    let half = slash
        .iter()
        .flatten()
        .map(|p| p[0].abs().max(p[2].abs()))
        .fold(half, f32::max)
        + 5.;
    let low = mesh.points.iter().map(|p| p[1]).fold(0., f32::min) - 5.;
    let width = 2. * half;
    let tall = height - low;
    let mut svg = String::new();
    let gap = width * 0.1;
    let _ = write!(
        svg,
        "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 {} {}' width='640'>\n<rect width='100%' height='100%' fill='white'/>\n",
        2. * width + gap,
        tall + 12.
    );
    for (panel, (view, [u, _])) in [(1usize, [2usize, 1usize]), (0, [0, 1])]
        .into_iter()
        .enumerate()
    {
        let ox = panel as f32 * (width + gap) + half;
        let x = |p: [f32; 3]| ox + p[u];
        let y = |p: [f32; 3]| height - p[1];
        // The silhouette, as runs of filled cells.
        let [hu, hv] = VIEWS[view];
        for j in 0..hull.size[hv] {
            let mut i = 0;
            while i < hull.size[hu] {
                if !hull.views[view][j * hull.size[hu] + i] {
                    i += 1;
                    continue;
                }
                let start = i;
                while i < hull.size[hu] && hull.views[view][j * hull.size[hu] + i] {
                    i += 1;
                }
                let x0 = ox + hull.min[hu] + start as f32 * cell;
                let y0 = height - (hull.min[hv] + (j + 1) as f32 * cell);
                let _ = writeln!(
                    svg,
                    "<rect x='{x0:.1}' y='{y0:.1}' width='{:.1}' height='{:.2}' fill='#b8b8b8'/>",
                    (i - start) as f32 * cell,
                    cell + 0.05
                );
            }
        }
        // The collision capsule.
        let _ = writeln!(
            svg,
            "<rect x='{:.1}' y='{:.1}' width='{:.1}' height='{:.1}' rx='{:.1}' fill='none' stroke='#1f6feb' stroke-width='{:.2}' stroke-dasharray='4 3'/>",
            ox - collider.r,
            height - collider.top,
            2. * collider.r,
            collider.top - collider.bottom,
            collider.r,
            height / 300.
        );
        // The hurt volumes.
        for cap in caps {
            let colour = match cap.part {
                BodyPart::Head => "#d1242f",
                BodyPart::Torso => "#bf8700",
                BodyPart::Arm | BodyPart::Wing => "#8250df",
                BodyPart::Leg => "#1a7f37",
                BodyPart::Tail => "#0969da",
            };
            let _ = writeln!(
                svg,
                "<line x1='{:.1}' y1='{:.1}' x2='{:.1}' y2='{:.1}' stroke='{colour}' stroke-opacity='0.35' stroke-width='{:.1}' stroke-linecap='round'/>",
                x(cap.a),
                y(cap.a),
                x(cap.b),
                y(cap.b),
                2. * cap.r
            );
        }
        // The zone's slash frames and the drawn blade.
        for [a, b] in slash {
            let _ = writeln!(
                svg,
                "<line x1='{:.1}' y1='{:.1}' x2='{:.1}' y2='{:.1}' stroke='#cf222e' stroke-width='{:.2}'/>",
                x(*a),
                y(*a),
                x(*b),
                y(*b),
                height / 250.
            );
        }
        if let Some([a, b]) = blade {
            let _ = writeln!(
                svg,
                "<line x1='{:.1}' y1='{:.1}' x2='{:.1}' y2='{:.1}' stroke='black' stroke-width='{:.2}'/>",
                x(a),
                y(a),
                x(b),
                y(b),
                height / 120.
            );
        }
        let _ = writeln!(
            svg,
            "<line x1='{:.1}' y1='{height:.1}' x2='{:.1}' y2='{height:.1}' stroke='black' stroke-width='{:.2}'/>",
            ox - half,
            ox + half,
            height / 400.
        );
        let _ = writeln!(
            svg,
            "<text x='{:.1}' y='{:.1}' font-size='{:.1}' font-family='sans-serif'>{}</text>",
            ox - half + 2.,
            tall + 10.,
            (tall / 30.).max(4.),
            if panel == 0 {
                "side (+Z right)"
            } else {
                "front (+X right)"
            }
        );
    }
    svg += "</svg>\n";
    std::fs::create_dir_all(dir).expect("the view directory");
    std::fs::write(dir.join(format!("{name}.svg")), svg).expect("a view");
}

// ---- The report ----

fn value(worst: &Worst, key: &str) -> String {
    worst
        .get(key)
        .map_or_else(|| "–".into(), |(value, at)| format!("{value:.0} ({at})"))
}

/// The worst part of `worst` by `suffix` (`out%`, `p95`, `empty%`).
fn worst_part(worst: &Worst, suffix: &str) -> String {
    worst
        .values
        .iter()
        .filter(|(key, _)| key.starts_with("part.") && key.ends_with(suffix))
        .max_by(|a, b| a.1.0.total_cmp(&b.1.0))
        .map_or_else(
            || "–".into(),
            |(key, (value, at))| {
                let part = key
                    .trim_start_matches("part.")
                    .trim_end_matches(suffix)
                    .trim_end_matches('.');
                format!("{value:.0} {part} ({at})")
            },
        )
}

fn report_body(report: &mut String, audited: &Audited) {
    let c = audited.collider;
    let _ = writeln!(
        report,
        "\n### {}\n\nHeight {:.0} cm; capsule radius {:.0} cm, {:.0}–{:.0} cm.{}\n",
        audited.name,
        audited.height_cm,
        c.r,
        c.bottom,
        c.top,
        audited
            .notes
            .iter()
            .map(|note| format!(" {note}."))
            .collect::<String>()
    );
    let _ = writeln!(
        report,
        "| Clip | Frames (hurt) | Mesh past capsule across cm | above cm | Capsule air across cm | fore-aft cm | Mesh outside capsule % | Mesh outside every volume % | p95 cm | max cm | Worst part outside % | Worst part p95 cm | Worst volume outside hull % | Unlisted joints outside cm |"
    );
    let _ = writeln!(
        report,
        "|---|---|---|---|---|---|---|---|---|---|---|---|---|---|"
    );
    for (clip, worst) in &audited.clips {
        let _ = writeln!(
            report,
            "| {clip} | {} ({}) | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} |",
            worst.frames,
            worst.hurt_frames,
            value(worst, "capsule.across"),
            value(worst, "capsule.above"),
            value(worst, "capsule.air_x"),
            value(worst, "capsule.air_z"),
            value(worst, "capsule.out%"),
            value(worst, "body.out%"),
            value(worst, "body.p95"),
            value(worst, "body.max"),
            worst_part(worst, ".out%"),
            worst_part(worst, ".p95"),
            worst_part(worst, ".empty%"),
            value(worst, "unlisted.max"),
        );
    }
}

/// The bound against the mesh: its reach and span against the furthest any audited living
/// frame reaches.
fn report_bound(report: &mut String, plan: BodyPlan, height_cm: f32, audited: &Audited) {
    let bound = hurt::plan_bound(plan);
    let k = height_cm / 1_000.;
    let living = audited.clips.iter().filter(|(clip, _)| clip != "death");
    let reach = living
        .clone()
        .filter_map(|(clip, worst)| {
            worst
                .get("mesh.reach")
                .map(|(v, at)| (*v, format!("{clip}: {at}")))
        })
        .fold((0f32, String::new()), |a, b| if b.0 > a.0 { b } else { a });
    let high = living
        .filter_map(|(_, worst)| worst.get("mesh.high").map(|(v, _)| *v))
        .fold(0f32, f32::max);
    let _ = writeln!(
        report,
        "| {plan:?} | {:.0} | {:.0}–{:.0} | {:.0} ({}) | {:.0} | {:.0} | {:+.0} |",
        bound.reach as f32 * k,
        bound.span[0] as f32 * k,
        bound.span[1] as f32 * k,
        reach.0,
        reach.1,
        high,
        audited.collider.r,
        bound.reach as f32 * k - reach.0,
    );
}

/// Each beast's bite: the blow ball against the head's furthest reach over its attack clip.
fn report_bites(report: &mut String, kind: Kind, height_cm: f32) {
    let character = &asset(kind).model;
    let plan = kind.body_plan();
    let (Some(family), Some(bites)) = (family(kind), kind.clips().bites) else {
        return;
    };
    let k = height_cm / 1_000.;
    let joints_of = |part: BodyPart| -> Vec<&'static str> {
        groups(kind)
            .into_iter()
            .filter(|(of, _)| *of == part)
            .flat_map(|(_, joints)| joints.iter().copied())
            .collect()
    };
    // The jaw: the head's joints, or a crayfish's claws.
    let head = Some(joints_of(BodyPart::Head))
        .filter(|joints| !joints.is_empty())
        .unwrap_or_else(|| joints_of(BodyPart::Arm));
    for heavy in [false, true] {
        let attack = if heavy {
            CreatureAttack::Heavy
        } else {
            CreatureAttack::Quick
        };
        let (Some(contact), Some(blow)) = (
            mmorpg_core::contact_ticks(family, attack),
            hurt::blow_point(plan, heavy),
        ) else {
            continue;
        };
        let first = bites.attacks[usize::from(attack.code())];
        let mut timeline = vec![first];
        if let Some((next, _)) = bites.follow {
            timeline.push(next);
        }
        let total: f32 = timeline
            .iter()
            .map(|clip| character.clips[*clip].duration)
            .sum();
        let ticks = (total * 60.).round() as u64;
        let (mut best, mut best_tick, mut at_contact) = (f32::MIN, 0, f32::MIN);
        for tick in 0..=ticks {
            let (clip, time) = at_time(character, &timeline, tick as f32 / 60.);
            let front = posed(kind, character, clip, time)
                .into_iter()
                .filter(|(_, joint)| head.contains(&joint.as_str()))
                .map(|(p, _)| p[2] * k)
                .fold(f32::MIN, f32::max);
            if front > best {
                (best, best_tick) = (front, tick);
            }
            if tick == u64::from(contact) {
                at_contact = front;
            }
        }
        let ball = (f32::from(blow.at[2]) + f32::from(blow.radius)) * k
            + mmorpg_core::hurt_volume::BLOW_SLACK_UNITS as f32;
        let begin = mmorpg_core::hurt_volume::blow_reach(plan, height_cm as i32) as f32;
        let _ = writeln!(
            report,
            "| {kind:?} | {} | {contact} | {:?} | {:.0} @ {:.0} high | {:.0} | {at_contact:.0} | {best:.0} (tick {best_tick}, {:+} from contact) | {:+.0} | {begin:.0} |",
            if heavy { "heavy" } else { "quick" },
            blow.part,
            f32::from(blow.at[2]) * k,
            f32::from(blow.at[1]) * k,
            ball,
            best_tick as i64 - i64::from(contact),
            ball - best,
        );
    }
}

/// One basic strike's drawn weapon against the zone's slash frames.
struct StrikeRow {
    family: WeaponFamily,
    variant: StrikeVariant,
    clip: &'static str,
    /// The gap each tick from −4 to +2 around contact (cm).
    gaps: [Option<f32>; 7],
    /// The drawn weapon (grip, far end) each tick from the strike's first, in its frame (cm),
    /// if it holds one every tick.
    blade: Option<Vec<[[f32; 3]; 2]>>,
    /// Ticks from the strike's first to its contact.
    contact: u64,
}

/// The whole audit: the report's parts and what the body description is generated from.
struct All {
    report: String,
    bounds: String,
    bites: String,
    strike_lines: Vec<String>,
    timelines: String,
    bodies: Vec<Audited>,
    strikes: Vec<StrikeRow>,
}

/// The beasts audited, in the report's order.
const BEASTS: [Kind; 16] = [
    Kind::Wolf,
    Kind::Rat,
    Kind::Boar,
    Kind::Bear,
    Kind::Spider,
    Kind::Lurker,
    Kind::Lynx,
    Kind::Adder,
    Kind::Bat,
    Kind::Crayfish,
    Kind::Stag,
    Kind::Badger,
    Kind::Ram,
    Kind::Toad,
    Kind::Mirefin,
    Kind::Ogre,
];

fn audit_all(out: Option<&std::path::Path>) -> All {
    let mut all = All {
        report: String::new(),
        bounds: String::new(),
        bites: String::new(),
        strike_lines: Vec::new(),
        timelines: String::new(),
        bodies: Vec::new(),
        strikes: Vec::new(),
    };
    let _ = writeln!(
        all.report,
        "## Humanoid (players, humanoid creatures and NPCs)"
    );
    let player = Collider::of(mmorpg_core::PLAYER_HALF_EXTENTS_UNITS, [0, 0, 0]);
    for family in WeaponFamily::ALL {
        let (clips, drawn_cm) = audit_humanoid(
            family,
            &mut all.strike_lines,
            &mut all.strikes,
            &mut all.timelines,
            out,
        );
        let audited = Audited {
            name: format!("Humanoid holding {family:?}"),
            height_cm: PLAYER_CM,
            collider: player,
            clips,
            notes: Vec::new(),
            body: format!("Humanoid holding {family:?}"),
            plan: BodyPlan::Humanoid,
            height_of: "Player".into(),
            sizes: [drawn_cm, PLAYER_CM, player.box_top - player.bottom],
        };
        report_body(&mut all.report, &audited);
        if family == WeaponFamily::Sword {
            report_bound(&mut all.bounds, BodyPlan::Humanoid, PLAYER_CM, &audited);
        }
        all.bodies.push(audited);
    }
    let _ = writeln!(all.report, "\n## Beasts");
    for kind in BEASTS {
        let Some(audited) = audit_beast(kind, out) else {
            continue;
        };
        report_body(&mut all.report, &audited);
        report_bound(
            &mut all.bounds,
            kind.body_plan(),
            audited.height_cm,
            &audited,
        );
        report_bites(&mut all.bites, kind, audited.height_cm);
        all.bodies.push(audited);
    }
    // The wolf's model in its other bodies, each at its one size (#1692): a Druid in wolf form
    // keeps the player's box with its capsule trimmed to the wolf form's height and width, and
    // the companion is drawn, struck and collides at its own box.
    let companion = mmorpg_core::COMPANION_HALF_EXTENTS_UNITS;
    let companion_cm = 2. * companion[1] as f32;
    let wolf_form = mmorpg_core::WOLF_FORM_HALF_EXTENTS_UNITS;
    let wolf_form_cm = 2. * wolf_form[1] as f32;
    let trim = mmorpg_core::WOLF_FORM_TRIM;
    let trim = [trim.bottom, trim.top, trim.side].map(i32::from);
    for (title, body, sizes, note) in [
        (
            "Druid wolf form (Wolf)",
            "Druid wolf form",
            Sizes {
                drawn_cm: wolf_form_cm,
                hurt_cm: wolf_form_cm,
                collider: Collider::of(mmorpg_core::PLAYER_HALF_EXTENTS_UNITS, trim),
                phased: false,
            },
            format!(
                "drawn and struck {wolf_form_cm:.0} cm tall, the player's box trimmed {trim:?} units (bottom, top, side) to the wolf form's {wolf_form:?}"
            ),
        ),
        (
            "Druid companion wolf (Wolf)",
            "Druid companion wolf",
            Sizes {
                drawn_cm: companion_cm,
                hurt_cm: companion_cm,
                collider: Collider::of(companion, [0, 0, 0]),
                phased: false,
            },
            format!("box {companion:?} units"),
        ),
    ] {
        let names = [title.into(), body.into(), body.into()];
        let audited = audit_sized(Kind::Wolf, names, sizes, vec![note], out, false);
        report_body(&mut all.report, &audited);
        all.bodies.push(audited);
    }
    // A Necromancer's raised skeleton (#1704), drawn and struck at its minion box.
    let minion = mmorpg_core::MINION_HALF_EXTENTS_UNITS;
    let minion_cm = 2. * minion[1] as f32;
    let audited = audit_sized(
        Kind::Skeleton,
        [
            "Raised skeleton (Skeleton)".into(),
            "Raised skeleton".into(),
            "Raised skeleton".into(),
        ],
        Sizes {
            drawn_cm: minion_cm,
            hurt_cm: minion_cm,
            collider: Collider::of(minion, [0, 0, 0]),
            phased: true,
        },
        vec![format!("box {minion:?} units")],
        out,
        true,
    );
    report_body(&mut all.report, &audited);
    report_bound(&mut all.bounds, BodyPlan::Skeleton, minion_cm, &audited);
    all.bodies.push(audited);
    all
}

#[test]
#[ignore = "a review audit (#1692): prints the report, writes views to MMORPG_HARMONY_OUT"]
fn print_geometry_harmony() {
    let out = std::env::var_os("MMORPG_HARMONY_OUT").map(std::path::PathBuf::from);
    let all = audit_all(out.as_deref());
    println!("{}", all.report);
    println!(
        "\n## Strikes\n\n| Family | Variant | Clip | Clip rate | Drawn vs zone frame at contact cm | Worst over −4…+2 ticks cm | Reach vs drawn tip cm | Band vs drawn blade cm |\n|---|---|---|---|---|---|---|---|"
    );
    for line in all.strike_lines {
        println!("{line}");
    }
    println!("\n## Roll and jump, tick by tick\n{}", all.timelines);
    println!(
        "\n## Bites\n\n| Beast | Attack | Contact tick | Striking part | Blow point ahead @ height cm | Ball front cm | Jaw front at contact cm | Jaw front furthest cm | Ball − furthest cm | Begins at cm |\n|---|---|---|---|---|---|---|---|---|---|"
    );
    println!("{}", all.bites);
    println!(
        "\n## Bounds\n\n| Plan | Bound reach cm | Span cm | Mesh reach cm (where) | Mesh top cm | Capsule radius cm | Bound − mesh reach cm |\n|---|---|---|---|---|---|---|"
    );
    println!("{}", all.bounds);
}

/// The body description and agreement generated from the audit (#1692).
mod description;
