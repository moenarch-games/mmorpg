//! Decaying contact marks and material-specific fragments over the shared unit draw path.
use std::collections::VecDeque;

use mmorpg_core::{
    CreatureTemplateId, EntityRef, Equipment, EquipmentSlot, PLAYER_HALF_EXTENTS_UNITS, StrikeAim,
    StrikeVariant, WeaponFamily, WeaponLook, ZoneContent, ZoneEvent, ZoneSnapshot,
    physics::Vec3i,
    trace::{PlacedTrace, TraceScale, aim_pitch, place},
};
use mmorpg_scenery::Scenery;

mod static_contacts;
use static_contacts::StaticContacts;

use super::kit::{Frame, Resources, child, from_axes, model, qa, qr};
use crate::{
    Draw, Material,
    colour::rgb,
    geometry::{Geometry, V, add, cross, dot, length, norm, sub},
};

const MAX_MARKS: usize = 32;
const MAX_CONTACTS: usize = 8;
const MAX_SEGMENTS: usize = 64;
const LIFETIME: f64 = 3.2;
const BURST: f64 = 0.26;
const CULL_METRES: f64 = 26.;
const TELEPORT_METRES: f64 = 4.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Surface {
    Straw,
    Hide,
    Wood,
    Metal,
    Stone,
    Earth,
}

impl Surface {
    fn colours(self) -> (u32, u32) {
        match self {
            Self::Straw => (0x4c2917, 0xffc777),
            Self::Hide => (0x592524, 0xca7770),
            Self::Wood => (0x482819, 0xd79c56),
            Self::Metal => (0xcfd9e0, 0xffe6aa),
            Self::Stone => (0xad9f89, 0xc3b9a7),
            Self::Earth => (0x483221, 0xa5845b),
        }
    }

    fn width(self) -> f64 {
        match self {
            Self::Straw => 0.095,
            Self::Wood | Self::Hide | Self::Earth => 0.055,
            Self::Metal | Self::Stone => 0.032,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Contact {
    point: V,
    normal: V,
    motion: V,
    length: f64,
    gap: f64,
}

impl Contact {
    fn frame(self) -> Frame {
        let n = self.normal;
        let slide = sub(self.motion, mul(n, dot(n, self.motion)));
        let x = if length(slide) > 0.0001 {
            norm(slide)
        } else {
            norm(cross(
                if n[1].abs() < 0.9 {
                    [0., 1., 0.]
                } else {
                    [1., 0., 0.]
                },
                n,
            ))
        };
        Frame {
            p: add(self.point, mul(n, 0.009)),
            q: from_axes(x, cross(n, x), n),
        }
    }
}

/// Where the zone says a blow landed on its target (#1817, `ZoneEvent::StrikeContact`): the
/// offset from the body's centre in units and the blade's yaw and rise there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Landed {
    pub offset: [i16; 3],
    pub yaw: u16,
    pub rise: i8,
}

/// How far a contact's marks sit outside the struck hurt volume, metres: about the drawn body's
/// armour and cloth over it.
const SKIN: f64 = 0.08;

impl Landed {
    /// The blade's direction of travel at the contact, a unit vector.
    pub fn cut(self) -> V {
        let yaw = f64::from(self.yaw) / 1024. * std::f64::consts::TAU;
        let rise = f64::from(self.rise) / 64. * std::f64::consts::PI;
        [yaw.sin() * rise.cos(), rise.sin(), yaw.cos() * rise.cos()]
    }

    /// The contact point for a body centred at `centre` (metres).
    pub fn point(self, centre: V) -> V {
        add(centre, self.offset.map(|v| f64::from(v) / 100.))
    }

    /// Where a mark of the contact shows: the point pushed [`SKIN`] out from the body's upright
    /// axis, so it sits on the drawn armour over the hurt volume instead of inside it.
    pub fn shown(self, centre: V) -> V {
        let point = self.point(centre);
        let out = [point[0] - centre[0], 0., point[2] - centre[2]];
        if length(out) < 1e-3 {
            return point;
        }
        add(point, norm(out).map(|v| v * SKIN))
    }

    /// The announced blow as a short path of a blade `thick` metres to each side through the
    /// contact, for a body drawn with surfaces of its own: from the contact in to the body's
    /// upright axis at `centre`, carried along the cut.
    fn path(self, centre: V, thick: f32) -> PlacedTrace {
        let point = self.point(centre);
        let axis = [centre[0], point[1], centre[2]];
        #[allow(clippy::cast_possible_truncation)]
        let units = |p: V| p.map(|v| (v * 100.).round() as i32);
        #[allow(clippy::cast_possible_truncation)]
        PlacedTrace {
            segments: [-0.08, -0.04, 0., 0.04, 0.08]
                .map(|along| [point, axis].map(|p| units(add(p, mul(self.cut(), along)))))
                .into(),
            radius: (thick * 100.).round() as i32,
        }
    }

    /// The mark's contact on `record`'s body: at the point, facing out of the body, running along
    /// the cut.
    fn contact(self, record: &mmorpg_core::EntitySnapshot, source: V) -> Contact {
        let centre = metres(record.position);
        let point = self.point(centre);
        let out = [
            f64::from(self.offset[0]),
            f64::from(self.offset[1]) * 0.3,
            f64::from(self.offset[2]),
        ];
        let normal = if length(out) > 1. {
            norm(out)
        } else {
            norm(sub(source, centre))
        };
        Contact {
            point,
            normal,
            motion: self.cut(),
            length: 0.32,
            gap: 0.,
        }
    }
}

/// The contact the zone announced for `viewer`'s blow on `target` in this projection (#1817).
pub(super) fn landed(
    snapshot: &ZoneSnapshot,
    viewer: EntityRef,
    target: EntityRef,
) -> Option<Landed> {
    snapshot.events.iter().find_map(|event| match *event {
        ZoneEvent::StrikeContact {
            source,
            target: struck,
            offset,
            yaw,
            rise,
            ..
        } if source == viewer && struck == target => Some(Landed { offset, yaw, rise }),
        _ => None,
    })
}

#[derive(Clone, Copy)]
struct Attachment {
    target: EntityRef,
    last_position: V,
}

struct Mark {
    id: u32,
    attached: Option<Attachment>,
    surface: Surface,
    frame: Frame,
    length: f64,
    born: f64,
}

/// Ticks before its contact from which a basic strike's blade may meet a unit (#1618): its
/// slash's approach, two frames a tick.
const STRIKE_APPROACH_TICKS: u64 =
    (mmorpg_core::trace::CONTACT_FRAME / mmorpg_core::trace::FRAMES_PER_TICK as usize) as u64;

#[derive(Clone, Copy)]
struct Swing {
    family: WeaponFamily,
    variant: StrikeVariant,
    aim: Option<i16>,
    due: u64,
    directed: Option<(u16, StrikeAim)>,
    item: Option<mmorpg_core::ItemId>,
    training: Option<(mmorpg_core::training::TrainingStrike, u16)>,
}

/// Deterministic work of the most recent combat mark update and frame.
#[derive(Clone, Copy, Debug, Default)]
pub struct Work {
    pub box_samples: usize,
    pub surface_queries: usize,
    pub static_candidates_indexed: usize,
    pub static_bodies_built: usize,
    pub terrain_samples_built: usize,
    pub marks_visited: usize,
    pub draws: usize,
}

#[derive(Default)]
pub(super) struct Marks {
    pub work: Work,
    pub confirmed: [Option<EntityRef>; MAX_CONTACTS],
    swing: Option<Swing>,
    directed_facing: Option<(u16, u64)>,
    marks: VecDeque<Mark>,
    training_started: Option<u64>,
    last_tick: Option<u64>,
    environment: Option<StaticContacts>,
    /// The fresh fighter's weapon line in the last projection, zone units, and its tick.
    blade: Option<(u64, [[f32; 3]; 2])>,
    /// Its stroke has left its mark: a unit's or the surroundings', one of either a stroke.
    marked: bool,
}

/// How far a weapon's tip travels in a tick of a cut, in units: slower is a guard, a wind-up or a
/// recovery, which marks nothing it brushes.
const CUT_UNITS_PER_TICK: f32 = 9.0;
/// Steps the weapon's path is drawn in between two projections.
const BLADE_STEPS: u8 = 6;

fn mul(v: V, n: f64) -> V {
    v.map(|a| a * n)
}

/// What a weapon sweeps from the line `before` to the line `now`: the drawn blade itself, not the
/// wider path it strikes a body along, so a cut close over the ground leaves no mark there.
fn blade_path(before: [[f32; 3]; 2], now: [[f32; 3]; 2]) -> PlacedTrace {
    #[allow(clippy::cast_possible_truncation)]
    let segment = |share: f32| -> [[i32; 3]; 2] {
        std::array::from_fn(|end| {
            std::array::from_fn(|i| {
                (before[end][i] + (now[end][i] - before[end][i]) * share).round() as i32
            })
        })
    };
    PlacedTrace {
        segments: (1..=BLADE_STEPS)
            .map(|step| segment(f32::from(step) / f32::from(BLADE_STEPS)))
            .collect(),
        radius: 2,
    }
}

fn metres(p: [i32; 3]) -> V {
    p.map(|a| f64::from(a) / 100.)
}

fn yaw(facing: u16) -> f64 {
    f64::from(facing) * std::f64::consts::TAU / 65536.
}

impl Swing {
    fn trace(
        self,
        source: &mmorpg_core::EntitySnapshot,
        target: Option<([i32; 3], [i32; 3])>,
    ) -> PlacedTrace {
        let [x, y, z] = source.position;
        let y = y - PLAYER_HALF_EXTENTS_UNITS[1];
        // A directed strike's mark is its own measured slash (#1802), the one the zone traced;
        // a basic strike's its family's or its weapon look's.
        let trace = match self.directed {
            Some((_, aim)) => mmorpg_core::directed_trace(mmorpg_core::strike_cell(aim)),
            None => {
                mmorpg_core::strike_geometry(
                    self.family,
                    self.variant,
                    WeaponLook::of_item(self.item),
                )
                .1
            }
        };
        // A directed slash at its clip's own height, a basic one aimed at the target as the zone
        // aims each body, or at the camera's aim.
        let pitch = match self.directed {
            Some(_) => Some(mmorpg_core::DIRECTED_PITCH),
            None => self.aim,
        };
        let pitch = pitch.unwrap_or_else(|| {
            target.map_or(0, |(centre, half)| {
                aim_pitch(&trace, centre[1] - half[1] - y, centre[1] + half[1] - y)
            })
        });
        let scale = self
            .training
            .map_or(TraceScale::ONE, |(strike, _)| TraceScale {
                reach_permille: strike.stretch.into(),
                radius_permille: strike.thickness.into(),
            });
        let current_facing = self.training.map_or(source.facing, |(_, facing)| facing);
        let facing = self.directed.map_or(current_facing, |(facing, _)| facing);
        place(Vec3i::new(x, y, z), facing, &trace, pitch, scale)
    }
}

/// Nearest blade point on its segment to the confirmed target box. The squared
/// gap is convex. Snap the result onto a face and use the motion of that same
/// point on adjacent blade samples to orient the slash.
fn against_box(
    trace: &PlacedTrace,
    centre: V,
    half: V,
    source: V,
    work: &mut Work,
) -> Option<Contact> {
    let lower = sub(centre, half);
    let upper = add(centre, half);
    let clamp = |p: V| -> V { std::array::from_fn(|i| p[i].clamp(lower[i], upper[i])) };
    let delta = sub(source, centre);
    let mut best: Option<(f64, usize, f64, V)> = None;
    for (index, ends) in trace.segments.iter().take(MAX_SEGMENTS).enumerate() {
        work.box_samples += 1;
        let [a, b] = ends.map(metres);
        let ray = sub(b, a);
        let point = |t| add(a, mul(ray, t));
        let gap = |t| {
            let at = point(t);
            let d = sub(at, clamp(at));
            dot(d, d)
        };
        let (mut lo, mut hi) = (0., 1.);
        for _ in 0..16 {
            let left = (2. * lo + hi) / 3.;
            let right = (lo + 2. * hi) / 3.;
            if gap(left) <= gap(right) {
                hi = right;
            } else {
                lo = left;
            }
        }
        let t = (lo + hi) / 2.;
        let score = gap(t);
        if best.is_none_or(|(old, ..)| score < old) {
            best = Some((score, index, t, point(t)));
        }
        if score < 0.000001 {
            break;
        }
    }
    let (score, index, t, at) = best?;
    if score > (f64::from(trace.radius) / 100. + 0.015).powi(2) {
        return None;
    }
    let at = clamp(at);
    let (axis, sign) = (0..3)
        .flat_map(|axis| [-1., 1.].map(move |sign| (axis, sign)))
        .min_by(|&(a, sa), &(b, sb)| {
            let priority = |axis: usize, sign: f64| {
                (at[axis] - (centre[axis] + sign * half[axis])).abs() - 0.002 * sign * delta[axis]
            };
            f64::total_cmp(&priority(a, sa), &priority(b, sb))
        })?;
    let mut point = at;
    point[axis] = centre[axis] + sign * half[axis];
    let mut normal = [0.; 3];
    normal[axis] = sign;
    let along = |index: usize| {
        let [a, b] = trace.segments[index].map(metres);
        add(a, mul(sub(b, a), t))
    };
    let motion = sub(
        along((index + 2).min(trace.segments.len() - 1)),
        along(index.saturating_sub(2)),
    );
    let mark_length = if axis == 1 {
        half[0].min(half[2])
    } else {
        half[1].min(half[2 - axis])
    };
    Some(Contact {
        point,
        normal,
        motion,
        length: (mark_length * 1.5).clamp(0.18, 0.64),
        gap: score,
    })
}

/// Keep the entire slash inside its fitted face. Shift only within that face;
/// the blade contact remains under the ribbon, including near its ends.
fn fit_slash(hit: &mut Contact, centre: V, half: V, surface: Surface) {
    let frame = hit.frame();
    let tangent = qr(frame.q, [1., 0., 0.]);
    let across = qr(frame.q, [0., 1., 0.]);
    let width = surface.width();
    for axis in 0..3 {
        if hit.normal[axis].abs() < 0.5 && tangent[axis].abs() > 0.001 {
            let space = (half[axis] * 0.86 - across[axis].abs() * width * 0.5).max(0.01);
            hit.length = hit.length.min(2. * space / tangent[axis].abs());
        }
    }
    for axis in 0..3 {
        if hit.normal[axis].abs() < 0.5 {
            let margin = (tangent[axis].abs() * hit.length + across[axis].abs() * width) * 0.5;
            let space = (half[axis] * 0.93 - margin).max(0.);
            hit.point[axis] = hit.point[axis].clamp(centre[axis] - space, centre[axis] + space);
        }
    }
}

/// The painted roundel protrudes ahead of the chest plates and straw. Contacts
/// within its front face continue to the visible surface and end inside its rim.
fn fit_roundel(hit: &mut Contact, height: f64, surface: Surface) {
    use super::breakables::{ROUNDEL_FACE, ROUNDEL_HEIGHT, ROUNDEL_RADIUS};

    if hit.normal[2] < 0.99 {
        return;
    }
    let from_centre = [hit.point[0], hit.point[1] - height * ROUNDEL_HEIGHT, 0.];
    let radius = height * ROUNDEL_RADIUS - surface.width() * 0.5;
    let distance = dot(from_centre, from_centre);
    if distance >= radius * radius {
        return;
    }
    let tangent = qr(hit.frame().q, [1., 0., 0.]);
    let along = dot(from_centre, tangent);
    let extent = (radius * radius - distance + along * along).sqrt();
    let left = (-extent - along).max(-hit.length * 0.5);
    let right = (extent - along).min(hit.length * 0.5);
    hit.length = right - left;
    hit.point = add(hit.point, mul(tangent, (left + right) * 0.5));
    hit.point[2] = height * ROUNDEL_FACE;
}

/// Surface proxies from the settlement scarecrow's authored torso, hat, sleeves
/// and support, in its foot frame. The wide practice collision body is still
/// the hit oracle. A blade that touched only that broad box leaves no mark.
fn against_dummy(
    trace: &PlacedTrace,
    source: V,
    record: &mmorpg_core::EntitySnapshot,
    dummy: mmorpg_core::training::Dummy,
    half_height: f64,
    work: &mut Work,
) -> Option<(Contact, Surface)> {
    let scale = f64::from(dummy.scale) / 1000.;
    let turn = qa(1, yaw(record.facing));
    let inverse = qa(1, -yaw(record.facing));
    let mut feet = metres(record.position);
    feet[1] -= half_height;
    // Do the slab fit in the art's local space, with the same (centimetre) quantisation
    // as the original weapon samples.
    #[allow(clippy::cast_possible_truncation)]
    let local = |p: [i32; 3]| qr(inverse, sub(metres(p), feet)).map(|a| (a * 100.).round() as i32);
    let local_trace = PlacedTrace {
        radius: trace.radius,
        segments: trace
            .segments
            .iter()
            .take(MAX_SEGMENTS)
            .map(|ends| ends.map(local))
            .collect(),
    };
    let armed = dummy.template == mmorpg_greyhaven::greyhaven_vale::units::templates::ARMORED_DUMMY;
    let h = 2. * half_height;
    let mut best: Option<(Contact, Surface)> = None;
    for (centre, half, surface) in [
        (
            [0., h * 0.63, 0.],
            [h * 0.145, h * 0.135, h * 0.13],
            Surface::Metal,
        ),
        (
            [0., h * 0.88, 0.],
            [h * 0.136, h * 0.07, h * 0.136],
            Surface::Metal,
        ),
        (
            [0., 1.96 * scale, 0.],
            mul([0.29, 0.13, 0.29], scale),
            Surface::Straw,
        ),
        (
            [0., 1.21 * scale, 0.],
            mul([0.30, 0.40, 0.29], scale),
            Surface::Straw,
        ),
        (
            [-0.45 * scale, 1.49 * scale, 0.],
            mul([0.33, 0.12, 0.13], scale),
            Surface::Straw,
        ),
        (
            [0.45 * scale, 1.55 * scale, 0.],
            mul([0.33, 0.12, 0.13], scale),
            Surface::Straw,
        ),
        (
            [0., 1.0 * scale, 0.],
            mul([0.05, 1., 0.05], scale),
            Surface::Wood,
        ),
    ] {
        if surface == Surface::Metal && !armed {
            continue;
        }
        let Some(mut hit) = against_box(
            &local_trace,
            centre,
            half,
            qr(inverse, sub(source, feet)),
            work,
        ) else {
            continue;
        };
        // The parts are listed from the outside in: a blade through several marks the outer one.
        if best.is_none_or(|(old, _)| hit.gap + 0.001 < old.gap) {
            fit_slash(&mut hit, centre, half, surface);
            best = Some((hit, surface));
        }
    }
    let (mut hit, material) = best?;
    fit_roundel(&mut hit, h, material);
    hit.point = add(feet, qr(turn, hit.point));
    hit.motion = qr(turn, hit.motion);
    hit.normal = qr(turn, hit.normal);
    Some((hit, material))
}

impl Marks {
    fn admit(
        &mut self,
        hit: Contact,
        surface: Surface,
        attached: Option<(EntityRef, V, f64)>,
        now: f64,
    ) {
        let mut frame = hit.frame();
        let attached = attached.map(|(target, position, yaw)| {
            let inverse = qa(1, -yaw);
            frame = child(
                Frame {
                    p: qr(inverse, mul(position, -1.)),
                    q: inverse,
                },
                frame.p,
                frame.q,
            );
            Attachment {
                target,
                last_position: position,
            }
        });
        if self.marks.len() == MAX_MARKS {
            self.marks.pop_front();
        }
        // Instance names are interned by the renderer. Reuse an expired slot so
        // repeated fights never grow the retained name table.
        let used = self
            .marks
            .iter()
            .fold(0_u32, |mask, mark| mask | (1 << mark.id));
        self.marks.push_back(Mark {
            id: used.trailing_ones(),
            attached,
            surface,
            frame,
            length: hit.length,
            born: now,
        });
    }

    pub(super) fn observe(
        &mut self,
        snapshot: &ZoneSnapshot,
        content: &ZoneContent,
        scenery: &Scenery,
        equipment: Option<Equipment>,
        now: f64,
    ) {
        if self.last_tick.is_some_and(|last| snapshot.tick <= last) {
            return;
        }
        self.last_tick = Some(snapshot.tick);
        self.confirmed.fill(None);
        self.work.box_samples = 0;
        self.work.surface_queries = 0;
        self.work.static_candidates_indexed = 0;
        self.work.static_bodies_built = 0;
        self.work.terrain_samples_built = 0;
        let started = snapshot.viewer.training.as_ref().map(|view| view.started);
        if started != self.training_started {
            self.training_started = started;
            let yard = content.training_yard();
            self.marks.retain(|mark| {
                !mark
                    .attached
                    .is_some_and(|a| yard.is_some_and(|yard| yard.holds(a.target)))
            });
        }
        let viewer = EntityRef::Player(snapshot.viewer_id);
        let Some(source) = snapshot.entities.iter().find(|e| e.entity() == viewer) else {
            return;
        };
        if content.fight_rules().is_some() {
            self.observe_fight(snapshot, source, content, scenery, now);
            return;
        }
        let item = equipment.and_then(|e| e.item(EquipmentSlot::MainHand));
        let mut covered: Option<(Option<EntityRef>, Swing)> = None;
        let mut contacts = 0;
        let mut checked_environment = false;
        let basic = self
            .swing
            .filter(|swing| snapshot.tick <= swing.due.saturating_add(8));
        self.swing = basic;
        for event in &snapshot.events {
            let attack = match *event {
                ZoneEvent::SwingBegan {
                    source,
                    facing,
                    startup,
                    active,
                    ..
                } if source == viewer => {
                    self.directed_facing = Some((
                        facing,
                        snapshot.tick + u64::from(startup) + u64::from(active),
                    ));
                    continue;
                }
                ZoneEvent::StrikeSwept {
                    source: attacker,
                    target,
                    aim,
                    ..
                } if attacker == viewer => {
                    let facing = self
                        .directed_facing
                        .filter(|&(_, end)| snapshot.tick <= end.saturating_add(1))
                        .map_or(source.facing, |(facing, _)| facing);
                    let family = item
                        .and_then(mmorpg_core::item_template)
                        .and_then(|item| item.weapon)
                        .unwrap_or(WeaponFamily::Sword);
                    // Its mark follows its own measured slash (`Swing::trace`, #1802), never a
                    // chain strike's stand-in.
                    Some((
                        target,
                        Swing {
                            family,
                            variant: StrikeVariant::First,
                            item,
                            aim: None,
                            due: snapshot.tick,
                            directed: Some((facing, aim)),
                            training: None,
                        },
                    ))
                }
                ZoneEvent::AttackPerformed {
                    source: attacker,
                    target,
                } if attacker == viewer => {
                    // The blade strikes a unit on the first tick it meets it, from its approach
                    // on (#1618); the strike ends at its contact, which a whiff reports.
                    basic
                        .filter(|swing| snapshot.tick + STRIKE_APPROACH_TICKS >= swing.due)
                        .map(|swing| {
                            if target.is_none() || snapshot.tick >= swing.due {
                                self.swing = None;
                            }
                            (target, swing)
                        })
                }
                ZoneEvent::DamageDealt {
                    source: attacker,
                    target,
                    ..
                }
                | ZoneEvent::Blocked {
                    source: attacker,
                    target,
                    ..
                } if attacker == viewer && contacts < MAX_CONTACTS => {
                    let Some((Some(covered_target), motion)) = covered.take() else {
                        continue;
                    };
                    if covered_target == target {
                        contacts += 1;
                        let Some(record) = snapshot.entities.iter().find(|e| e.entity() == target)
                        else {
                            continue;
                        };
                        let impact = self.unit_contact(
                            |body| motion.trace(source, Some(body)),
                            source,
                            record,
                            content,
                            matches!(event, ZoneEvent::Blocked { .. }),
                            landed(snapshot, viewer, target),
                        );
                        if let Some(impact) = impact {
                            self.confirmed[contacts - 1] = Some(target);
                            self.admit_on(record, impact, scenery, now);
                        }
                    }
                    continue;
                }
                _ => continue,
            };
            covered = attack;
            if let Some((None, swing)) = attack
                && !checked_environment
            {
                checked_environment = true;
                self.environment_contact(&swing.trace(source, None), content, scenery, now);
            }
        }
        self.begin(snapshot, source, equipment);
    }

    /// Marks `record`'s body, which carries the mark along.
    fn admit_on(
        &mut self,
        record: &mmorpg_core::EntitySnapshot,
        (mut contact, surface): (Contact, Surface),
        scenery: &Scenery,
        now: f64,
    ) {
        let pos = super::rendered_on(scenery, record.position).map(f64::from);
        contact.point[1] += pos[1] - metres(record.position)[1];
        let on = (record.entity(), pos, yaw(record.facing));
        self.admit(contact, surface, Some(on), now);
    }

    /// The marks of a fresh fighter (#1896): the zone announces where its blade met a body, and
    /// its weapon's own line, from one projected pose to the next, marks what surrounds it.
    fn observe_fight(
        &mut self,
        snapshot: &ZoneSnapshot,
        source: &mmorpg_core::EntitySnapshot,
        content: &ZoneContent,
        scenery: &Scenery,
        now: f64,
    ) {
        let viewer = source.entity();
        let mut poses = snapshot.fight_poses.iter();
        let body = poses
            .find(|pose| pose.player == snapshot.viewer_id)
            .and_then(|pose| pose.skeleton(source));
        let kit = body
            .as_ref()
            .map(|body| &mmorpg_core::fight_rules().kit(body.arms, None).kit.weapon);
        let (Some(body), Some(weapon)) = (body, kit.filter(|weapon| !weapon.ranged)) else {
            self.blade = None;
            return;
        };
        let line = body.parts.weapon;
        let before = self
            .blade
            .replace((snapshot.tick, line))
            .filter(|&(tick, _)| snapshot.tick <= tick + 3)
            .map_or(line, |(_, line)| line);
        let path = blade_path(before, line);
        let struck = snapshot.events.iter().filter_map(|event| match *event {
            ZoneEvent::StrikeContact { source, target, .. } if source == viewer => Some(target),
            _ => None,
        });
        for (index, target) in struck.take(MAX_CONTACTS).enumerate() {
            let mut units = snapshot.entities.iter();
            let Some(record) = units.find(|unit| unit.entity() == target) else {
                continue;
            };
            let Some(at) = landed(snapshot, viewer, target) else {
                continue;
            };
            let path = at.path(metres(record.position), weapon.gear.thick);
            if let Some(impact) =
                self.unit_contact(|_| path, source, record, content, false, Some(at))
            {
                self.confirmed[index] = Some(target);
                self.marked = true;
                self.admit_on(record, impact, scenery, now);
            }
        }
        let far: f32 = (0..3).map(|i| (line[1][i] - before[1][i]).powi(2)).sum();
        if body.at_rest || far.sqrt() < CUT_UNITS_PER_TICK {
            self.marked = false;
        } else if !self.marked {
            let last = self.marks.back().map(|mark| (mark.id, mark.born));
            self.environment_contact(&path, content, scenery, now);
            self.marked = self.marks.back().map(|mark| (mark.id, mark.born)) != last;
        }
    }

    fn unit_contact(
        &mut self,
        trace: impl FnOnce(([i32; 3], [i32; 3])) -> PlacedTrace,
        source: &mmorpg_core::EntitySnapshot,
        record: &mmorpg_core::EntitySnapshot,
        content: &ZoneContent,
        blocked: bool,
        landed: Option<Landed>,
    ) -> Option<(Contact, Surface)> {
        let template = (record.kind == mmorpg_core::EntityKind::Creature)
            .then(|| content.creature_template(CreatureTemplateId::new(record.appearance)))
            .flatten();
        let half = template.map_or(PLAYER_HALF_EXTENTS_UNITS, |t| {
            t.body_half_extents(record.facing)
        });
        let trace = trace((record.position, half));
        let dummy = content.training_yard().and_then(|yard| {
            yard.dummy_index(record.entity())
                .map(|index| yard.dummies[index])
        });
        if let Some(dummy) = dummy {
            return against_dummy(
                &trace,
                metres(source.position),
                record,
                dummy,
                f64::from(half[1]) / 100.,
                &mut self.work,
            );
        }
        let surface = if blocked {
            Surface::Metal
        } else {
            surface_of(record, content)
        };
        // Where the zone says the blade met the body (#1817), on its struck volume: the mark sits
        // there, along the cut, never on the collision box's face.
        if let Some(landed) = landed {
            return Some((landed.contact(record, metres(source.position)), surface));
        }
        against_box(
            &trace,
            metres(record.position),
            metres(half),
            metres(source.position),
            &mut self.work,
        )
        .map(|hit| (hit, surface))
    }

    fn begin(
        &mut self,
        snapshot: &ZoneSnapshot,
        player: &mmorpg_core::EntitySnapshot,
        equipment: Option<Equipment>,
    ) {
        let viewer = player.entity();
        for event in &snapshot.events {
            if let ZoneEvent::StrikeBegan {
                source,
                family,
                variant,
                contact,
                aim,
            } = *event
                && source == viewer
            {
                self.swing = (variant != StrikeVariant::Jumping).then_some(Swing {
                    family,
                    variant,
                    aim,
                    due: snapshot.tick.saturating_add(u64::from(contact)),
                    directed: None,
                    item: equipment.and_then(|e| e.item(EquipmentSlot::MainHand)),
                    training: snapshot
                        .viewer
                        .training
                        .as_ref()
                        .and_then(|view| view.strike)
                        .map(|strike| (strike, player.facing)),
                });
            }
        }
    }

    fn environment_contact(
        &mut self,
        trace: &PlacedTrace,
        content: &ZoneContent,
        scenery: &Scenery,
        now: f64,
    ) {
        if trace.segments.is_empty() {
            return;
        }
        let environment = self.environment.get_or_insert_with(|| {
            self.work.static_candidates_indexed = content.definition().colliders().len();
            StaticContacts::new(content, scenery)
        });
        if environment
            .prepare(trace, content, &mut self.work)
            .is_none()
        {
            return;
        }
        let Some(world) = environment.world() else {
            return;
        };
        for (index, ends) in trace.segments.iter().take(MAX_SEGMENTS).enumerate() {
            #[allow(clippy::cast_precision_loss)]
            let [from, to] = ends.map(|p| p.map(|v| v as f32));
            let ray = std::array::from_fn(|i| to[i] - from[i]);
            self.work.surface_queries += 1;
            let (hit, mut point) = if let Some(hit) = world.cast_ray(from, ray, |_| true) {
                (
                    hit,
                    std::array::from_fn(|i| f64::from(from[i] + ray[i] * hit.fraction) / 100.),
                )
            } else {
                // A blade edge can touch while its centreline clears the surface. The shared
                // strike radius is the same tolerance that qualifies a unit contact.
                let radius = trace.radius.max(1);
                self.work.surface_queries += 1;
                let Some(edge) =
                    world.cast_shape(from, Vec3i::new(radius, radius, radius), ray, |_| true)
                else {
                    continue;
                };
                #[allow(clippy::cast_precision_loss)]
                let back = edge.normal.map(|axis| -axis * (radius as f32 + 3.));
                let at = std::array::from_fn(|i| from[i] + ray[i] * edge.fraction);
                self.work.surface_queries += 1;
                let Some(hit) = world.cast_ray(at, back, |body| body == edge.body) else {
                    continue;
                };
                (
                    hit,
                    std::array::from_fn(|i| f64::from(at[i] + back[i] * hit.fraction) / 100.),
                )
            };
            let Some(surface) = environment.material(hit.body, point) else {
                break;
            };
            if surface == Surface::Earth {
                #[allow(clippy::cast_possible_truncation)]
                {
                    point[1] = f64::from(scenery.surface_at(
                        (point[0] * 100.).round() as i32,
                        (point[2] * 100.).round() as i32,
                    )) / 100.;
                }
            }
            let at = |i: usize| {
                let [a, b] = trace.segments[i].map(metres);
                add(a, mul(sub(b, a), f64::from(hit.fraction)))
            };
            let motion = sub(
                at((index + 2).min(trace.segments.len() - 1)),
                at(index.saturating_sub(2)),
            );
            self.admit(
                Contact {
                    point,
                    normal: norm(hit.normal.map(f64::from)),
                    motion,
                    length: 0.42,
                    gap: 0.,
                },
                surface,
                None,
                now,
            );
            break;
        }
    }

    pub(super) fn draw(
        &mut self,
        resources: &mut Resources,
        root: impl Fn(EntityRef) -> Option<Frame>,
        eye: Option<[f32; 3]>,
        seconds: f64,
        reduced: bool,
        out: &mut Vec<Draw>,
    ) {
        self.work.marks_visited = self.marks.len();
        let before = out.len();
        self.marks.retain_mut(|mark| {
            let elapsed = (seconds - mark.born).max(0.);
            if elapsed >= LIFETIME {
                return false;
            }
            let frame = if let Some(attached) = &mut mark.attached {
                let Some(root) = root(attached.target) else {
                    return false;
                };
                if length(sub(root.p, attached.last_position)) > TELEPORT_METRES {
                    return false;
                }
                attached.last_position = root.p;
                child(root, mark.frame.p, mark.frame.q)
            } else {
                mark.frame
            };
            if eye.is_some_and(|eye| length(sub(eye.map(f64::from), frame.p)) > CULL_METRES) {
                return true;
            }
            let (colour, burst) = mark.surface.colours();
            #[allow(clippy::cast_possible_truncation)]
            let opacity = ((1. - elapsed / LIFETIME).powi(2) * 0.96) as f32;
            out.push(slash(
                resources,
                format!("fx-combat-mark-{}", mark.id),
                frame,
                [mark.length, mark.surface.width(), 1.],
                colour,
                opacity,
            ));
            if elapsed < BURST && !reduced {
                let progress = elapsed / BURST;
                for particle in 0..4 {
                    let i = f64::from(particle);
                    let flight = [
                        (i - 1.5) * 0.15 * progress,
                        (0.18 + i * 0.035) * progress,
                        0.22 * progress,
                    ];
                    let fragment = child(frame, flight, qa(2, 0.65 * i));
                    #[allow(clippy::cast_possible_truncation)]
                    let opacity = (1. - progress) as f32;
                    let shape = match mark.surface {
                        Surface::Metal => [0.14, 0.016, 1.],
                        Surface::Straw | Surface::Wood => [0.1, 0.028, 1.],
                        Surface::Stone => [0.045, 0.035, 1.],
                        Surface::Earth | Surface::Hide => [0.055, 0.052, 1.],
                    };
                    out.push(slash(
                        resources,
                        format!("fx-combat-fragment-{}-{particle}", mark.id),
                        fragment,
                        shape,
                        burst,
                        opacity,
                    ));
                }
            }
            true
        });
        self.work.draws = out.len() - before;
    }
}

fn slash(
    resources: &mut Resources,
    id: String,
    frame: Frame,
    size: V,
    colour: u32,
    opacity: f32,
) -> Draw {
    const KEY: &str = "combat-slash";
    let geometry = resources.mesh(KEY, || Geometry {
        p: vec![
            [-0.5, 0., 0.],
            [-0.24, -0.5, 0.],
            [0.5, 0., 0.],
            [0.10, 0.5, 0.],
        ],
        n: vec![[0., 0., 1.]; 4],
        indices: vec![0, 1, 2, 0, 2, 3],
        ..Geometry::default()
    });
    Draw {
        id,
        resource_key: KEY.to_owned(),
        geometry,
        model: model(frame, size),
        material: Material {
            color: rgb(colour),
            emissive: [0.; 3],
            opacity,
            unlit: true,
            double_sided: true,
            ground: None,
            water: None,
        },
    }
}

#[cfg(test)]
mod tests;

/// What a unit's body is made of, by what flies off it when it is struck.
pub(super) fn surface_of(record: &mmorpg_core::EntitySnapshot, content: &ZoneContent) -> Surface {
    let prop = (record.kind == mmorpg_core::EntityKind::Creature)
        .then(|| content.creature_template(CreatureTemplateId::new(record.appearance)))
        .flatten()
        .and_then(mmorpg_core::CreatureTemplate::prop);
    match prop {
        Some(mmorpg_core::PropKind::Boulder) => Surface::Stone,
        Some(mmorpg_core::PropKind::TrainingDummy) => Surface::Straw,
        Some(_) => Surface::Wood,
        None => Surface::Hide,
    }
}
