//! Where each body is (#1539): the hurt volumes `sim-combat`'s `hurt` module tests every attack
//! against, measured here from the shipped models and clips so the zone hits the body it draws.
//!
//! Each body plan is its model posed by the clip both clients play for a pose, skinned on the
//! CPU. Its vertices fall to the joint that carries most of each, and each volume (head, torso,
//! a limb's upper or lower part) is the capsule fitted to the vertices of its joints: along their
//! principal axis between the 3rd and 97th percentile of their spread, as thick as three in four
//! of them lie from that axis. Joints a volume does not list (a tail, ears' tips, IK helpers)
//! hold no volume. Coordinates are the body's frame (feet at the origin, facing +Z) in
//! thousandths of its height, so any body of the plan scales them to its own.
//!
//! The humanoid is a joint-chain skeleton instead (#1718): a pictogram stick figure whose
//! segments run from rig joint to rig joint (pelvis, chest, neck, the head's ball, shoulders,
//! elbows, wrists, fingers, hips, knees, ankles, toes), so the thigh and the shin share the knee
//! exactly. Each segment keeps the radius it has standing, as thick as three in four of its
//! bones' vertices lie from it.
//!
//! A creature's blow strikes from the end of its declared striking part's volume (#1692: the
//! manifest's jaw, claw, paw or horns) reaching furthest ahead at its attack's contact frame.
use super::*;
use mmorpg_core::hurt::{BodyPart, BodyPlan, Gait, HurtLoop, HurtPose, HurtTrack, LoopMotion};
use mmorpg_core::{
    CreatureAttack, CreatureFamily, EntityRef, Equipment, GreatWeapon, HitReaction, ItemId,
    PlayerClass, PlayerCombatPolicy, SpawnGrid, StaticCollider, StrikeVariant, WeaponFamily,
    ZoneAreas, ZoneCommand, ZoneContent, ZoneDefinition, ZoneId, ZoneSimulation,
};
use mmorpg_presentation::units::imported::{GaitPace, creature_gait, melee_clips};
use mmorpg_presentation::units::{FrameInput, SampledUnit, UnitPresenter, Viewer};
use strum::VariantArray;

const TABLE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../sim-combat/src/hurt/shapes.rs"
);

/// The plan a model kind's bodies take.
const fn plan(kind: Kind) -> BodyPlan {
    kind.body_plan()
}

/// The creature family a beast model draws, for its attacks' contacts.
fn family(kind: Kind) -> Option<CreatureFamily> {
    CreatureFamily::VARIANTS
        .iter()
        .copied()
        .find(|&family| Kind::of_family(family) == Some(kind))
}

/// Each plan's authored manifest (#1692): its volumes' joints, striking parts, collision shape
/// kind and heights.
mod manifest;
use manifest::{Group, Joint, groups, whole_legs};

/// A pose's frame: its clip and seconds in, or `None` where the model has no such pose.
fn frame(kind: Kind, character: &Model, pose: HurtPose) -> Option<(&'static str, f32)> {
    let clips = kind.clips();
    let duration = |clip: &str| character.clips[clip].duration;
    let present = |clip: &&str| character.clips.contains_key(clip);
    match pose {
        HurtPose::Stand => Some((clips.idle, 0.)),
        HurtPose::Move => {
            let run = Some(clips.run).filter(present).unwrap_or(clips.walk);
            Some((run, duration(run) * 0.25))
        }
        HurtPose::Air => {
            let air = clips.jump.map(|jump| jump.airborne).filter(present)?;
            Some((air, duration(air) * 0.5))
        }
        HurtPose::JumpStrike(family) => {
            // The family's jumping strike at its touchdown, held through the flight (#900).
            (kind == Kind::Ranger).then_some(())?;
            let clip = melee_clips(family, StrikeVariant::Jumping)
                .into_iter()
                .find(present)?;
            let (_, contact) = super::blade_sweeps::contacts()
                .get(clip)
                .cloned()
                .unwrap_or_else(|| panic!("{clip} records no contact"));
            Some((clip, contact.clamp(0., duration(clip))))
        }
        HurtPose::Attack { heavy } => {
            let family = family(kind)?;
            let bites = clips.bites?;
            let attack = if heavy {
                CreatureAttack::Heavy
            } else {
                CreatureAttack::Quick
            };
            let contact = f32::from(mmorpg_core::contact_ticks(family, attack)?)
                / f32::from(mmorpg_core::TICK_HZ);
            let first = bites.attacks[usize::from(attack.code())];
            // A wind-up clip runs on into the strike clip whose contact is the zone's (#989), as a
            // flurry's claw runs on into its bite (#998).
            let next = bites
                .follow
                .map(|(next, _)| next)
                .filter(|_| contact > duration(first));
            Some(match next {
                Some(next) => (next, (contact - duration(first)).clamp(0., duration(next))),
                None => (first, contact.clamp(0., duration(first))),
            })
        }
    }
}

/// The zone's player body height in metres, which every humanoid's volumes are thousandths of.
const PLAYER_HEIGHT_METRES: f64 = 2. * mmorpg_core::PLAYER_HALF_EXTENTS_UNITS[1] as f64 / 100.;

/// From a model's space into the body frame (#1604) of the humanoid figure the presenter draws
/// at `root`, `height` metres tall, for a zone body standing on `feet` (metres) and facing
/// `yaw`: feet at the origin, that facing turned to +Z, thousandths of the zone body's height.
/// The figure's own scale and the clip's root motion stay in, so the volumes are where the
/// body is drawn.
fn figure_frame(
    character: &Model,
    root: Frame,
    height: f64,
    feet: [f64; 3],
    yaw: u16,
) -> impl Fn([f32; 3]) -> [f32; 3] + use<> {
    let m = character.placement(root, height).elements;
    let angle = f64::from(yaw) / 65_536. * std::f64::consts::TAU;
    let (s, c) = (angle.sin() as f32, angle.cos() as f32);
    let scale = (1_000. / PLAYER_HEIGHT_METRES) as f32;
    let feet = feet.map(|axis| axis as f32);
    move |p: [f32; 3]| {
        let w: [f32; 3] =
            std::array::from_fn(|r| m[r] * p[0] + m[4 + r] * p[1] + m[8 + r] * p[2] + m[12 + r]);
        let d = [w[0] - feet[0], w[1] - feet[1], w[2] - feet[2]];
        [
            (d[0] * c - d[2] * s) * scale,
            d[1] * scale,
            (d[0] * s + d[2] * c) * scale,
        ]
    }
}

/// The model's vertices posed by `clip` at `time`, in the body's frame and thousandths of its
/// height, each with the joint carrying most of it. A humanoid is the figure drawn standing on
/// the origin facing +Z at the zone's height; a beast its model fitted to its own height.
fn posed(kind: Kind, character: &Model, clip: &'static str, time: f32) -> Vec<([f32; 3], String)> {
    let layers = [Layer::single(clip, time)];
    if kind == Kind::Ranger {
        let rest = Frame {
            p: [0.; 3],
            q: [0., 0., 0., 1.],
        };
        return posed_by(
            character,
            &layers,
            figure_frame(character, rest, PLAYER_HEIGHT_METRES, [0.; 3], 0),
        );
    }
    let scale = 1_000. / character.height;
    let (centre, floor) = (character.centre, character.floor);
    posed_by(character, &layers, |at| {
        [
            (at[0] - centre[0]) * scale,
            (at[1] - floor) * scale,
            (at[2] - centre[1]) * scale,
        ]
    })
}

/// The model's vertices posed by `layers` and carried by `to_body` from its space into the
/// body's frame, each with the joint carrying most of it.
fn posed_by(
    character: &Model,
    layers: &[Layer],
    to_body: impl Fn([f32; 3]) -> [f32; 3],
) -> Vec<([f32; 3], String)> {
    let globals = character.globals(layers);
    let palette = character.palette(&globals);
    let mut points = Vec::new();
    for primitive in &character.primitives {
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
                continue;
            }
            let Some(&(slot, _)) = influences.iter().max_by(|a, b| a.1.total_cmp(&b.1)) else {
                continue;
            };
            let node = character.slots[usize::from(slot)].0;
            let Some(name) = character.names[node].clone() else {
                continue;
            };
            points.push((to_body(at.map(|axis| axis / total)), name));
        }
    }
    points
}

/// The `share` quantile of `values`.
fn quantile(values: &mut [f32], share: f32) -> f32 {
    values.sort_by(f32::total_cmp);
    let index = ((values.len() - 1) as f32 * share).round() as usize;
    values[index]
}

/// The capsule fitted to `points`: its axis's ends and its radius.
fn fit(points: &[[f32; 3]]) -> ([[f32; 3]; 2], f32) {
    let n = points.len() as f32;
    let centre: [f32; 3] =
        std::array::from_fn(|axis| points.iter().map(|p| p[axis]).sum::<f32>() / n);
    let mut covariance = [[0f32; 3]; 3];
    for p in points {
        let d: [f32; 3] = std::array::from_fn(|axis| p[axis] - centre[axis]);
        for (row, line) in covariance.iter_mut().enumerate() {
            for (column, cell) in line.iter_mut().enumerate() {
                *cell += d[row] * d[column] / n;
            }
        }
    }
    // The principal axis by power iteration, from up.
    let mut axis = [0.05f32, 1., 0.03];
    for _ in 0..64 {
        let next: [f32; 3] = std::array::from_fn(|row| {
            (0..3)
                .map(|column| covariance[row][column] * axis[column])
                .sum()
        });
        let length = next.iter().map(|v| v * v).sum::<f32>().sqrt();
        if length < 1e-9 {
            break;
        }
        axis = next.map(|v| v / length);
    }
    let mut along = Vec::with_capacity(points.len());
    let mut away = Vec::with_capacity(points.len());
    for p in points {
        let d: [f32; 3] = std::array::from_fn(|i| p[i] - centre[i]);
        let t = d[0] * axis[0] + d[1] * axis[1] + d[2] * axis[2];
        let off: [f32; 3] = std::array::from_fn(|i| d[i] - t * axis[i]);
        along.push(t);
        away.push(off.iter().map(|v| v * v).sum::<f32>().sqrt());
    }
    let radius = quantile(&mut away, 0.75).max(1.);
    let (low, high) = (quantile(&mut along, 0.03), quantile(&mut along, 0.97));
    let (low, high) = if high - low > 2. * radius {
        (low + radius, high - radius)
    } else {
        let middle = (low + high) / 2.;
        (middle, middle)
    };
    let end = |t: f32| std::array::from_fn(|i| centre[i] + axis[i] * t);
    ([end(low), end(high)], radius)
}

/// One measured volume, rounded.
#[derive(Clone, Copy, Debug)]
struct Volume {
    part: BodyPart,
    ends: [[i32; 3]; 2],
    radius: i32,
}

/// `kind`'s volumes posed by `clip` at `time`.
fn volumes_at(kind: Kind, character: &Model, clip: &'static str, time: f32) -> Vec<Volume> {
    if manifest::skeleton(kind).is_some() {
        return skeleton_by(
            kind,
            character,
            &[Layer::single(clip, time)],
            None,
            body_frame(kind, character),
        );
    }
    fitted(kind, &posed(kind, character, clip, time), clip)
}

/// From `kind`'s model space into its body's frame, as [`posed`] carries its vertices: a
/// humanoid the figure drawn standing on the origin facing +Z at the zone's height, a beast its
/// model fitted to its own height.
fn body_frame(kind: Kind, character: &Model) -> Box<dyn Fn([f32; 3]) -> [f32; 3]> {
    if kind == Kind::Ranger {
        let rest = Frame {
            p: [0.; 3],
            q: [0., 0., 0., 1.],
        };
        return Box::new(figure_frame(
            character,
            rest,
            PLAYER_HEIGHT_METRES,
            [0.; 3],
            0,
        ));
    }
    let scale = 1_000. / character.height;
    let (centre, floor) = (character.centre, character.floor);
    Box::new(move |at: [f32; 3]| {
        [
            (at[0] - centre[0]) * scale,
            (at[1] - floor) * scale,
            (at[2] - centre[1]) * scale,
        ]
    })
}

/// `kind`'s volumes fitted to its posed `points`; `label` names the pose in a failure.
fn fitted(kind: Kind, points: &[([f32; 3], String)], label: &str) -> Vec<Volume> {
    fitted_to(kind, points, label, groups(kind))
}

/// `kind`'s volumes of `groups` fitted to its posed `points`.
fn fitted_to<J: AsRef<[&'static str]> + std::fmt::Debug>(
    kind: Kind,
    points: &[([f32; 3], String)],
    label: &str,
    groups: Vec<(BodyPart, J)>,
) -> Vec<Volume> {
    groups
        .into_iter()
        .map(|(part, joints)| {
            let mine: Vec<[f32; 3]> = points
                .iter()
                .filter(|(_, joint)| joints.as_ref().contains(&joint.as_str()))
                .map(|(p, _)| *p)
                .collect();
            assert!(
                mine.len() >= 8,
                "{kind:?} {label}: {joints:?} carry {} vertices",
                mine.len()
            );
            let (ends, radius) = fit(&mine);
            Volume {
                part,
                ends: ends.map(|end| end.map(|axis| axis.round() as i32)),
                radius: radius.round() as i32,
            }
        })
        .collect()
}

// ---- The joint-chain skeletons (#1718): the humanoid's (slice 1) and the beasts' (slice 3) ----

/// The share of a segment's vertices its radius reaches, as a fitted volume's does.
const SEGMENT_SHARE: f32 = 0.75;

/// The share of a leaf bone's vertices its tip reaches along it ([`Joint::Tip`]).
const TIP_SHARE: f32 = 0.97;

/// What a body's skeleton takes from its rig once: each joint carried by a bone's vertices (a
/// ball's centre, a leaf bone's tip) as its bind-pose point and the palette slot that carries
/// it, and each segment's radius, measured standing.
struct Rig {
    carried: Vec<(Joint, usize, [f32; 3])>,
    radii: Vec<i32>,
}

/// The skinning palette's slot of `bone`.
fn slot_of(character: &Model, bone: &str) -> usize {
    let node = character
        .node(bone)
        .unwrap_or_else(|| panic!("the rig has no {bone}"));
    character
        .slots
        .iter()
        .position(|&(of, _)| of == node)
        .unwrap_or_else(|| panic!("{bone} carries no vertices"))
}

/// The bind-pose positions of the vertices `slot` carries most of.
fn bind_points(character: &Model, slot: usize) -> Vec<[f32; 3]> {
    let mut points = Vec::new();
    for primitive in &character.primitives {
        for (position, influences) in primitive.positions.iter().zip(&primitive.influences) {
            let carrier = influences
                .iter()
                .filter(|(_, weight)| *weight > 0.)
                .max_by(|a, b| a.1.total_cmp(&b.1));
            if carrier.is_some_and(|&(of, _)| usize::from(of) == slot) {
                points.push(*position);
            }
        }
    }
    assert!(
        points.len() >= 8,
        "slot {slot} carries {} vertices",
        points.len()
    );
    points
}

/// The bind-pose middle of the vertices `slot` carries most of.
fn bind_centre(character: &Model, slot: usize) -> [f32; 3] {
    let points = bind_points(character, slot);
    let count = points.len() as f32;
    std::array::from_fn(|axis| points.iter().map(|p| p[axis]).sum::<f32>() / count)
}

/// The bind origin of the bone of `slot`: where its inverse bind matrix takes the origin from.
fn bind_origin(character: &Model, slot: usize) -> [f32; 3] {
    let m = &character.slots[slot].1;
    let det = m[0] * (m[5] * m[10] - m[9] * m[6]) - m[4] * (m[1] * m[10] - m[9] * m[2])
        + m[8] * (m[1] * m[6] - m[5] * m[2]);
    let inverse = |r: usize, c: usize| {
        let (r1, r2) = ((c + 1) % 3, (c + 2) % 3);
        let (c1, c2) = ((r + 1) % 3, (r + 2) % 3);
        (m[c1 * 4 + r1] * m[c2 * 4 + r2] - m[c2 * 4 + r1] * m[c1 * 4 + r2]) / det
    };
    std::array::from_fn(|r| -(0..3).map(|c| inverse(r, c) * m[12 + c]).sum::<f32>())
}

/// Where the bone of `slot` ends in its bind pose ([`Joint::Tip`]): from its origin through its
/// vertices' middle, as far as [`TIP_SHARE`] of them reach along that line.
fn bind_tip(character: &Model, slot: usize) -> [f32; 3] {
    let origin = bind_origin(character, slot);
    let points = bind_points(character, slot);
    let middle = bind_centre(character, slot);
    let along: [f32; 3] = std::array::from_fn(|i| middle[i] - origin[i]);
    let length = along.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-6);
    let along = along.map(|v| v / length);
    let mut reach: Vec<f32> = points
        .iter()
        .map(|p| (0..3).map(|i| (p[i] - origin[i]) * along[i]).sum())
        .collect();
    let far = quantile(&mut reach, TIP_SHARE).max(0.);
    std::array::from_fn(|i| origin[i] + along[i] * far)
}

/// Every joint `kind`'s skeleton names, once, in the order its segments first name them.
fn skeleton_joints(kind: Kind) -> Vec<Joint> {
    let mut joints: Vec<Joint> = Vec::new();
    for end in manifest::skeleton(kind)
        .unwrap_or_default()
        .iter()
        .flat_map(|segment| segment.ends)
    {
        if !joints.contains(&end) {
            joints.push(end);
        }
    }
    joints
}

/// `kind`'s skeleton joints posed by `layers` and carried by `to_body` into the body's frame
/// (thousandths of its height), in [`skeleton_joints`]' order.
fn joints_by(
    kind: Kind,
    character: &Model,
    carried: &[(Joint, usize, [f32; 3])],
    layers: &[Layer],
    hold: Option<&Hold>,
    to_body: impl Fn([f32; 3]) -> [f32; 3],
) -> Vec<(Joint, [f32; 3])> {
    let globals = character.globals_holding(layers, hold);
    let palette = character.palette(&globals);
    skeleton_joints(kind)
        .into_iter()
        .map(|joint| {
            let at = match joint {
                Joint::Bone(bone) => {
                    let node = character
                        .node(bone)
                        .unwrap_or_else(|| panic!("{kind:?} has no {bone}"));
                    let g = &globals[node];
                    [g[12], g[13], g[14]]
                }
                Joint::Centre(_) | Joint::Tip(_) => {
                    let &(_, slot, p) = carried
                        .iter()
                        .find(|(of, ..)| *of == joint)
                        .expect("a measured joint");
                    let m = &palette[slot];
                    std::array::from_fn(|r| {
                        m[r] * p[0] + m[4 + r] * p[1] + m[8 + r] * p[2] + m[12 + r]
                    })
                }
            };
            (joint, to_body(at))
        })
        .collect()
}

/// Whether `p` lies along the segment `a`–`b`: between the planes square to it at its ends. A
/// ball (both ends one) takes every point.
fn along(p: [f32; 3], a: [f32; 3], b: [f32; 3]) -> bool {
    let d: [f32; 3] = std::array::from_fn(|i| b[i] - a[i]);
    let length = d.iter().map(|v| v * v).sum::<f32>();
    if length <= 0. {
        return true;
    }
    let t = (0..3).map(|i| (p[i] - a[i]) * d[i]).sum::<f32>() / length;
    (0. ..=1.).contains(&t)
}

/// Distance from `p` to the segment `a`–`b`.
fn segment_distance(p: [f32; 3], a: [f32; 3], b: [f32; 3]) -> f32 {
    let d: [f32; 3] = std::array::from_fn(|i| b[i] - a[i]);
    let ap: [f32; 3] = std::array::from_fn(|i| p[i] - a[i]);
    let length = d.iter().map(|v| v * v).sum::<f32>();
    let t = if length <= 0. {
        0.
    } else {
        ((0..3).map(|i| ap[i] * d[i]).sum::<f32>() / length).clamp(0., 1.)
    };
    (0..3)
        .map(|i| (ap[i] - d[i] * t).powi(2))
        .sum::<f32>()
        .sqrt()
}

/// `kind`'s rig, measured once from its standing frame (the idle clip's first, as
/// [`HurtPose::Stand`]): each segment as thick as [`SEGMENT_SHARE`] of its bones' vertices lie
/// from it.
fn rig(kind: Kind) -> &'static Rig {
    static RIGS: std::sync::OnceLock<std::sync::Mutex<BTreeMap<Kind, &'static Rig>>> =
        std::sync::OnceLock::new();
    let rigs = RIGS.get_or_init(std::sync::Mutex::default);
    if let Some(&known) = rigs.lock().expect("the rigs are not poisoned").get(&kind) {
        return known;
    }
    let character = &asset(kind).model;
    let carried: Vec<_> = skeleton_joints(kind)
        .into_iter()
        .filter_map(|joint| match joint {
            Joint::Centre(bone) => {
                let slot = slot_of(character, bone);
                Some((joint, slot, bind_centre(character, slot)))
            }
            Joint::Tip(bone) => {
                let slot = slot_of(character, bone);
                Some((joint, slot, bind_tip(character, slot)))
            }
            Joint::Bone(_) => None,
        })
        .collect();
    let clip = kind.clips().idle;
    let points = posed(kind, character, clip, 0.);
    let joints = joints_by(
        kind,
        character,
        &carried,
        &[Layer::single(clip, 0.)],
        None,
        body_frame(kind, character),
    );
    let at = |joint: Joint| {
        joints
            .iter()
            .find(|(of, _)| *of == joint)
            .expect("a posed joint")
            .1
    };
    let radii: Vec<i32> = manifest::skeleton(kind)
        .unwrap_or_default()
        .iter()
        .map(|segment| {
            let [a, b] = segment.ends.map(at);
            let own: Vec<[f32; 3]> = points
                .iter()
                .filter(|(_, joint)| segment.joints.contains(&joint.as_str()))
                .map(|&(p, _)| p)
                .collect();
            // A beast's bone carries skin past its own segment (a bear's leg bone its flank): its
            // segment measures the vertices along it, between its ends' square planes, while it
            // has enough of them (#1718 slice 3).
            let spanned: Vec<f32> = own
                .iter()
                .filter(|&&p| kind == Kind::Ranger || along(p, a, b))
                .map(|&p| segment_distance(p, a, b))
                .collect();
            let mut away = if spanned.len() >= 8 {
                spanned
            } else {
                own.iter().map(|&p| segment_distance(p, a, b)).collect()
            };
            assert!(
                away.len() >= 8,
                "{kind:?}: {:?} carry {} vertices",
                segment.joints,
                away.len()
            );
            quantile(&mut away, SEGMENT_SHARE).max(1.).round() as i32
        })
        .collect();
    // A segment ending at a bone's tip ends its radius short of it, so its rounded end reaches
    // the drawn tip rather than a radius past it (a wolf's snout, a paw): measured with the
    // whole bone, then drawn back along it (#1718 slice 3).
    let to_body = body_frame(kind, character);
    let [o, x] = [[0., 0., 0.], [1., 0., 0.]].map(&to_body);
    let scale = segment_distance(o, x, x).max(1e-6);
    let segments = manifest::skeleton(kind).unwrap_or_default();
    let carried = carried
        .into_iter()
        .map(|(joint, slot, tip)| {
            let Some(index) = segments.iter().position(|segment| segment.ends[1] == joint) else {
                return (joint, slot, tip);
            };
            if !matches!(joint, Joint::Tip(_)) {
                return (joint, slot, tip);
            }
            let origin = bind_origin(character, slot);
            let span: [f32; 3] = std::array::from_fn(|i| tip[i] - origin[i]);
            let length = span.iter().map(|v| v * v).sum::<f32>().sqrt();
            if length <= 1e-6 {
                return (joint, slot, tip);
            }
            let back = (radii[index] as f32 / scale).min(length);
            let at = std::array::from_fn(|i| tip[i] - span[i] / length * back);
            (joint, slot, at)
        })
        .collect();
    let made: &'static Rig = Box::leak(Box::new(Rig { carried, radii }));
    rigs.lock()
        .expect("the rigs are not poisoned")
        .insert(kind, made);
    made
}

/// `kind`'s skeleton (#1718) posed by `layers` and carried by `to_body` into the body's frame:
/// each segment of its [`manifest::skeleton`] from joint to joint at its standing radius. Each
/// joint is rounded once, so two segments meeting at it share that end exactly.
fn skeleton_by(
    kind: Kind,
    character: &Model,
    layers: &[Layer],
    hold: Option<&Hold>,
    to_body: impl Fn([f32; 3]) -> [f32; 3],
) -> Vec<Volume> {
    let rig = rig(kind);
    let joints: Vec<(Joint, [i32; 3])> =
        joints_by(kind, character, &rig.carried, layers, hold, to_body)
            .into_iter()
            .map(|(joint, at)| (joint, at.map(|axis| axis.round() as i32)))
            .collect();
    let at = |joint: Joint| {
        joints
            .iter()
            .find(|(of, _)| *of == joint)
            .expect("a posed joint")
            .1
    };
    manifest::skeleton(kind)
        .unwrap_or_default()
        .iter()
        .zip(&rig.radii)
        .map(|(segment, &radius)| Volume {
            part: segment.part,
            ends: segment.ends.map(at),
            radius,
        })
        .collect()
}

// ---- The skeleton's joint limits (#1718) ----

/// The joints whose limits the skeleton measures: each bone, the child joint its own axis points
/// to, and, for a hinge, the bone before it. Shoulders, hips and wrists are balls; elbows and
/// knees hinges.
const LIMITED: [(&str, &str, Option<&str>); 10] = [
    ("upperarm_l", "lowerarm_l", None),
    ("lowerarm_l", "hand_l", Some("upperarm_l")),
    ("hand_l", "middle_01_l", None),
    ("upperarm_r", "lowerarm_r", None),
    ("lowerarm_r", "hand_r", Some("upperarm_r")),
    ("hand_r", "middle_01_r", None),
    ("thigh_l", "calf_l", None),
    ("calf_l", "foot_l", Some("thigh_l")),
    ("thigh_r", "calf_r", None),
    ("calf_r", "foot_r", Some("thigh_r")),
];

/// The joints whose limits `kind`'s skeleton measures: the humanoid's [`LIMITED`]; a beast's
/// legs, each leg's first bone a ball (hip or shoulder) and each bone after it a hinge (knee,
/// hock, wrist) where the rig hangs it from the one before. A paw riding an IK joint has no
/// limit of its own.
fn limited(kind: Kind) -> Vec<(&'static str, Joint, Option<&'static str>)> {
    if kind == Kind::Ranger {
        return LIMITED
            .iter()
            .map(|&(bone, child, before)| (bone, Joint::Bone(child), before))
            .collect();
    }
    let character = &asset(kind).model;
    let legs: Vec<&manifest::Segment> = manifest::skeleton(kind)
        .unwrap_or_default()
        .iter()
        .filter(|segment| segment.part == BodyPart::Leg)
        .collect();
    legs.iter()
        .filter_map(|segment| {
            let Joint::Bone(bone) = segment.ends[0] else {
                return None;
            };
            let before = legs.iter().find_map(|other| match other.ends {
                [Joint::Bone(from), end] if end == Joint::Bone(bone) => Some(from),
                _ => None,
            });
            match before {
                None => Some((bone, segment.ends[1], None)),
                Some(from) => {
                    let hung = character.parents[character.node(bone)?] == character.node(from);
                    hung.then_some((bone, segment.ends[1], Some(from)))
                }
            }
        })
        .collect()
}

/// How far past the clips' extremes a joint may turn (radians): 5°.
const LIMIT_MARGIN: f64 = 0.087;

/// Frames a second each clip is sampled at for the limits.
const LIMIT_SAMPLES_PER_SECOND: f32 = 30.;

/// A model-space joint transform as a frame.
fn frame_of(m: &M4) -> Frame {
    Frame {
        p: [m[12], m[13], m[14]].map(f64::from),
        q: rotation_of(m).map(f64::from),
    }
}

/// `v` in thousandths.
fn thousandths_of(v: [f64; 3]) -> [i32; 3] {
    v.map(|axis| (axis * 1_000.).round() as i32)
}

/// Milliradians.
fn milli(radians: f64) -> i32 {
    (radians * 1_000.).round() as i32
}

/// The humanoid's joint limits (#1718), as the body description's source: over every frame of
/// every clip of the rig, each ball's directions and twists and each hinge's bends and axes,
/// widened by [`LIMIT_MARGIN`].
pub(super) fn joint_limits_source(kind: Kind) -> String {
    use mmorpg_presentation::units::grip::{ball_turn, hinge_bend, hinge_turn};
    use mmorpg_presentation::units::kit::{qm, qr};
    let character = &asset(kind).model;
    let limited = limited(kind);
    let node = |name: &str| character.node(name).unwrap_or_else(|| panic!("no {name}"));
    let conj = |q: [f64; 4]| [-q[0], -q[1], -q[2], q[3]];
    let norm = |v: [f64; 3]| {
        let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1e-12);
        v.map(|x| x / l)
    };
    let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let angle = |a: [f64; 3], b: [f64; 3]| dot(norm(a), norm(b)).clamp(-1., 1.).acos();
    let pi = std::f64::consts::PI;
    let wrapped = |a: f64| (a + pi).rem_euclid(2. * pi) - pi;
    // Each bone's own axis, from the rig standing.
    let rest = character.globals(&[Layer::single(kind.clips().idle, 0.)]);
    let rest_palette = character.palette(&rest);
    let axis_of = |bone: &str, child: Joint| {
        let b = frame_of(&rest[node(bone)]);
        let c: [f64; 3] = match child {
            Joint::Tip(of) | Joint::Centre(of) => {
                let slot = slot_of(character, of);
                let p = if matches!(child, Joint::Tip(_)) {
                    bind_tip(character, slot)
                } else {
                    bind_centre(character, slot)
                };
                let m = &rest_palette[slot];
                std::array::from_fn(|r| {
                    f64::from(m[r] * p[0] + m[4 + r] * p[1] + m[8 + r] * p[2] + m[12 + r])
                })
            }
            Joint::Bone(of) => frame_of(&rest[node(of)]).p,
        };
        norm(qr(conj(b.q), [c[0] - b.p[0], c[1] - b.p[1], c[2] - b.p[2]]))
    };
    let axes: Vec<[f64; 3]> = limited
        .iter()
        .map(|&(bone, child, _)| axis_of(bone, child))
        .collect();
    let index_of = |bone: &str| {
        limited
            .iter()
            .position(|&(of, ..)| of == bone)
            .expect("a limited bone")
    };
    // Every frame's local rotation of each limited bone, in its parent bone's frame.
    let mut locals: Vec<Vec<[f64; 4]>> = vec![Vec::new(); limited.len()];
    let mut clips: Vec<(String, f32)> = character.clip_durations().collect();
    clips.sort_by(|a, b| a.0.cmp(&b.0));
    for (clip, duration) in clips {
        let samples = (duration * LIMIT_SAMPLES_PER_SECOND).ceil().max(1.) as u32;
        let clip: &'static str = Box::leak(clip.into_boxed_str());
        for sample in 0..=samples {
            let time = duration * sample as f32 / samples as f32;
            let globals = character.globals(&[Layer::single(clip, time)]);
            for (index, &(bone, ..)) in limited.iter().enumerate() {
                let n = node(bone);
                let parent = character.parents[n].expect("a limited bone has a parent");
                locals[index].push(qm(
                    conj(frame_of(&globals[parent]).q),
                    frame_of(&globals[n]).q,
                ));
            }
        }
    }
    let point = |v: [f64; 3]| {
        let [x, y, z] = thousandths_of(v);
        format!("[{x}, {y}, {z}]")
    };
    let span = |values: &[f64]| {
        let low = values.iter().copied().fold(f64::MAX, f64::min);
        let high = values.iter().copied().fold(f64::MIN, f64::max);
        (low, high)
    };
    let mean = |vectors: &[[f64; 3]]| {
        let mut sum = [0f64; 3];
        for v in vectors {
            for (s, x) in sum.iter_mut().zip(v) {
                *s += x;
            }
        }
        norm(sum)
    };
    let mut source = String::new();
    for (index, &(bone, _, before)) in limited.iter().enumerate() {
        let axis = axes[index];
        let kind = match before {
            None => {
                let turns: Vec<([f64; 3], f64)> = locals[index]
                    .iter()
                    .map(|&local| ball_turn(local, axis))
                    .collect();
                let directions: Vec<[f64; 3]> = turns.iter().map(|t| t.0).collect();
                let centre = mean(&directions);
                let cone = directions
                    .iter()
                    .map(|&v| angle(v, centre))
                    .fold(0., f64::max);
                // The twist as an arc about its circular mean, which may run past ±π.
                let (s, c) = turns
                    .iter()
                    .fold((0., 0.), |(s, c), t| (s + t.1.sin(), c + t.1.cos()));
                let middle = f64::atan2(s, c);
                let offs: Vec<f64> = turns.iter().map(|t| wrapped(t.1 - middle)).collect();
                let (low, high) = span(&offs);
                let (low, high) = if high - low + 2. * LIMIT_MARGIN >= 2. * pi {
                    (-pi, pi)
                } else {
                    (middle + low - LIMIT_MARGIN, middle + high + LIMIT_MARGIN)
                };
                format!(
                    "JointKind::Ball {{ centre: {}, cone: {}, twist: [{}, {}] }}",
                    point(centre),
                    milli((cone + LIMIT_MARGIN).min(pi)),
                    milli(low),
                    milli(high),
                )
            }
            Some(before) => {
                let from = axes[index_of(before)];
                // The hinge's axis from its bent frames, each turned to agree with the first.
                let bent: Vec<[f64; 3]> = locals[index]
                    .iter()
                    .filter_map(|&local| hinge_turn(from, local, axis).1)
                    .collect();
                let first = bent.first().copied().unwrap_or([1., 0., 0.]);
                let aligned: Vec<[f64; 3]> = bent
                    .iter()
                    .map(|&v| if dot(v, first) < 0. { v.map(|x| -x) } else { v })
                    .collect();
                let hinge = mean(&aligned);
                let turns: Vec<(f64, Option<f64>)> = locals[index]
                    .iter()
                    .map(|&local| hinge_bend(from, local, axis, hinge))
                    .collect();
                let bends: Vec<f64> = turns.iter().map(|t| t.0).collect();
                let (low, high) = span(&bends);
                let wobble = turns.iter().filter_map(|t| t.1).fold(0., f64::max);
                format!(
                    "JointKind::Hinge {{ from: {}, axis: {}, wobble: {}, bend: [{}, {}] }}",
                    point(from),
                    point(hinge),
                    milli((wobble + LIMIT_MARGIN).min(pi)),
                    milli((low - LIMIT_MARGIN).max(-pi)),
                    milli((high + LIMIT_MARGIN).min(pi)),
                )
            }
        };
        source += &format!(
            "JointLimit {{ bone: {bone:?}, axis: {}, kind: {kind} }}, ",
            point(axis)
        );
    }
    source
}

/// Prints the humanoid's measured joint limits (#1718), for review.
#[test]
#[ignore = "a review print"]
fn print_joint_limits() {
    for &kind in Kind::VARIANTS
        .iter()
        .filter(|&&kind| manifest::skeleton(kind).is_some())
    {
        println!("== {kind:?}");
        for limit in joint_limits_source(kind).split("JointLimit ").skip(1) {
            println!("{limit}");
        }
    }
}

/// How far a pose's legs reach fore and aft of the body's centre.
fn stride(volumes: &[Volume]) -> i32 {
    let legs = volumes
        .iter()
        .filter(|volume| volume.part == BodyPart::Leg)
        .flat_map(|volume| volume.ends.map(|end| end[2]));
    legs.clone().max().unwrap_or(0) - legs.min().unwrap_or(0)
}

/// Frames of a run's cycle searched for its passing stride.
const STRIDE_SAMPLES: u16 = 24;

/// `kind`'s volumes in `pose` and the frame measured, if it has that pose. A run's stride is its
/// passing frame, the legs closest together, so a runner is no larger than a body standing.
fn measure(kind: Kind, pose: HurtPose) -> Option<(String, Vec<Volume>)> {
    let character = &asset(kind).model;
    let (clip, time) = frame(kind, character, pose)?;
    let (time, volumes) = if pose == HurtPose::Move {
        let duration = character.clips[clip].duration;
        (0..STRIDE_SAMPLES)
            .map(|step| {
                let time = duration * f32::from(step) / f32::from(STRIDE_SAMPLES);
                (time, volumes_at(kind, character, clip, time))
            })
            .min_by_key(|(_, volumes)| stride(volumes))
            .expect("a sample")
    } else {
        (time, volumes_at(kind, character, clip, time))
    };
    Some((format!("{clip} at {time:.3} s"), volumes))
}

/// `kind`'s volumes in `pose` with each two-joint leg one volume ([`whole_legs`]), as before
/// the legs were split (#1692).
fn whole_legs_at(kind: Kind, pose: HurtPose) -> Vec<Volume> {
    let character = &asset(kind).model;
    let (clip, time) = frame(kind, character, pose).expect("a measured pose");
    fitted_to(
        kind,
        &posed(kind, character, clip, time),
        clip,
        whole_legs(kind),
    )
}

/// The end of the volume reaching furthest ahead, with its radius.
fn blow(volumes: &[Volume]) -> (BodyPart, [i32; 3], i32) {
    volumes
        .iter()
        .flat_map(|volume| volume.ends.map(|end| (volume.part, end, volume.radius)))
        .max_by_key(|&(_, end, radius)| end[2] + radius)
        .expect("a volume")
}

/// The monsters descriptor's (#1704) record of `kind`'s attack `clip`, for a monster.
fn monster_clip(kind: Kind, clip: &str) -> Option<serde_json::Value> {
    use mmorpg_presentation::units::imported::MONSTERS_BUNDLE;
    let key = kind
        .entry_key()
        .filter(|_| kind.bundle() == Some(MONSTERS_BUNDLE))?;
    let descriptor: serde_json::Value =
        serde_json::from_str(super::monster_descriptor::DESCRIPTOR).ok()?;
    let entry = descriptor["assets"]
        .as_array()?
        .iter()
        .find(|entry| entry["key"] == key)?;
    Some(entry["clips"][clip].clone()).filter(|record| !record.is_null())
}

/// The joint a monster's attack `clip` strikes with (#1724): the monsters descriptor's
/// `strike`, a claw, the jaw, a hand or the club's head.
fn strike_joint(kind: Kind, clip: &str) -> Option<String> {
    monster_clip(kind, clip)?["strike"]
        .as_str()
        .map(str::to_owned)
}

/// Where the point a monster's attack `struck` records its strike at (`strikeAtContact`, the
/// tip of its striking joint) is when `clip` poses the model at `time` (#1724): carried by that
/// joint from the clip's recorded contact, in the body's frame and thousandths of its height, as
/// [`posed`] carries a monster's vertices.
fn strike_tip_at(
    kind: Kind,
    character: &Model,
    struck: &'static str,
    clip: &'static str,
    time: f32,
) -> Option<[f32; 3]> {
    let record = monster_clip(kind, struck)?;
    let joint = record["strike"].as_str()?;
    let node = character
        .node(joint)
        .unwrap_or_else(|| panic!("{kind:?} has no {joint}"));
    let mut tip = [0f32; 3];
    for (axis, value) in tip.iter_mut().zip(record["strikeAtContact"].as_array()?) {
        *axis = value.as_f64()? as f32;
    }
    let contact = record["contactSeconds"].as_f64()? as f32;
    let apply = |m: &M4, p: [f32; 3]| -> [f32; 3] {
        std::array::from_fn(|r| m[r] * p[0] + m[4 + r] * p[1] + m[8 + r] * p[2] + m[12 + r])
    };
    // The tip in the joint's own frame at the recorded contact, then where the joint is now.
    let mut at_contact = three_d_animation::Mat4::IDENTITY;
    at_contact.elements = character.globals(&[Layer::single(struck, contact)])[node];
    let local = apply(&at_contact.inverse()?.elements, tip);
    let now = apply(
        &character.globals(&[Layer::single(clip, time)])[node],
        local,
    );
    let scale = 1_000. / character.height;
    Some([
        (now[0] - character.centre[0]) * scale,
        (now[1] - character.floor) * scale,
        (now[2] - character.centre[1]) * scale,
    ])
}

/// Where a monster's attack `clip` strikes (#1704): the monsters descriptor's
/// `strikeAtContact`, the tip of its striking joint (a claw, the jaw, a hand, the club's head)
/// at the clip's contact, in the body's frame and thousandths of its height. The monsters stand
/// on their origin, fitted by their body ([`Kind::fit_height`]).
fn recorded_strike(kind: Kind, clip: &str) -> Option<[f32; 3]> {
    let height = kind.fit_height()?;
    let record = monster_clip(kind, clip)?;
    let at = record["strikeAtContact"].as_array()?;
    let mut point = [0.; 3];
    for (axis, value) in point.iter_mut().zip(at) {
        *axis = (value.as_f64()? * 1_000. / height) as f32;
    }
    Some(point)
}

/// Where `kind`'s quick or `heavy` attack strikes from: for a monster (#1704) its recorded
/// strike position, as thick as the volume nearest it; for a beast the end of the volume
/// reaching furthest ahead ([`blow`]).
fn blow_of(kind: Kind, heavy: bool, volumes: &[Volume]) -> (BodyPart, [i32; 3], i32) {
    let character = &asset(kind).model;
    let struck = frame(kind, character, HurtPose::Attack { heavy })
        .and_then(|(clip, _)| recorded_strike(kind, clip));
    let Some(at) = struck else {
        // A beast strikes from its declared part (#1692): the furthest-ahead end of those
        // volumes, a spider's fangs and not a front leg, a bat's jaw and not a wing.
        let declared = manifest::striking_part(plan(kind), heavy)
            .expect("a beast declares what it strikes with")
            .part();
        let own: Vec<Volume> = volumes
            .iter()
            .filter(|volume| volume.part == declared)
            .copied()
            .collect();
        return blow(&own);
    };
    let gap = |volume: &Volume| {
        let [a, b] = volume.ends.map(|end| end.map(|axis| axis as f32));
        let ab: [f32; 3] = std::array::from_fn(|i| b[i] - a[i]);
        let ap: [f32; 3] = std::array::from_fn(|i| at[i] - a[i]);
        let length = ab.iter().map(|v| v * v).sum::<f32>();
        let t = if length > 0. {
            (ab.iter().zip(&ap).map(|(x, y)| x * y).sum::<f32>() / length).clamp(0., 1.)
        } else {
            0.
        };
        (0..3)
            .map(|i| (ap[i] - t * ab[i]).powi(2))
            .sum::<f32>()
            .sqrt()
    };
    let nearest = volumes
        .iter()
        .min_by(|a, b| gap(a).total_cmp(&gap(b)))
        .expect("a volume");
    (
        nearest.part,
        at.map(|axis| axis.round() as i32),
        nearest.radius,
    )
}

fn volume_source(volume: &Volume) -> String {
    let [[ax, ay, az], [bx, by, bz]] = volume.ends;
    format!(
        "v({:?}, [{ax}, {ay}, {az}], [{bx}, {by}, {bz}], {})",
        volume.part, volume.radius
    )
}

fn pose_source(pose: HurtPose) -> String {
    match pose {
        HurtPose::Stand => "Stand".into(),
        HurtPose::Move => "Move".into(),
        HurtPose::Air => "Air".into(),
        HurtPose::JumpStrike(family) => format!("JumpStrike(WeaponFamily::{family:?})"),
        HurtPose::Attack { heavy } => format!("Attack {{ heavy: {heavy} }}"),
    }
}

/// The generated table.
fn table() -> String {
    let mut arms = String::new();
    let mut blows = String::new();
    for &kind in Kind::VARIANTS {
        let plan = plan(kind);
        for pose in HurtPose::ALL {
            let Some((frame, volumes)) = measure(kind, pose) else {
                continue;
            };
            let list = volumes
                .iter()
                .map(volume_source)
                .collect::<Vec<_>>()
                .join(", ");
            arms += &format!(
                "        // {frame}\n        ({plan:?}, {}) => {{ const V: &[HurtVolume] = &[{list}]; V }},\n",
                pose_source(pose)
            );
            if let HurtPose::Attack { heavy } = pose {
                // A beast strikes from its declared part, a paw from the whole leg (#1692); a
                // monster from its recorded strike position (#1704).
                let (part, [x, y, z], radius) = blow_of(kind, heavy, &whole_legs_at(kind, pose));
                blows += &format!(
                    "        ({plan:?}, {heavy}) => BlowPoint {{ part: {part:?}, at: [{x}, {y}, {z}], radius: {radius} }},\n"
                );
            }
        }
    }
    format!(
        "//! Each body plan's hurt volumes by pose (#1539), measured from its model posed by the clip
//! both clients play for it, and where each creature's attack strikes from. Generated:
//! `MMORPG_UPDATE_FIXTURES=1 cargo test -p mmorpg-client hurt_volumes` measures the models again;
//! do not edit by hand.

use super::BodyPart::{{self, Arm, Head, Leg, Tail, Torso, Wing}};
use super::{{BlowPoint, BodyPlan, HurtPose, HurtVolume}};
use crate::melee::WeaponFamily;

const fn v(part: BodyPart, a: [i16; 3], b: [i16; 3], radius: i16) -> HurtVolume {{
    HurtVolume::new(part, [a, b], radius)
}}

/// The measured volumes of `plan` in `pose`, if its model has that pose.
#[must_use]
#[rustfmt::skip]
pub const fn measured_volumes(plan: BodyPlan, pose: HurtPose) -> Option<&'static [HurtVolume]> {{
    use BodyPlan::{{Adder, Badger, Bat, Bear, Boar, Crayfish, Humanoid, Lurker, Lynx, Mirefin, Ogre, Ram, Rat, Skeleton, Spider, Stag, Toad, Wolf}};
    use HurtPose::{{Air, Attack, JumpStrike, Move, Stand}};
    Some(match (plan, pose) {{
{arms}        _ => return None,
    }})
}}

/// Where `plan`'s attack (its `heavy` one or its quick one) strikes from at its contact frame.
#[must_use]
#[rustfmt::skip]
pub const fn blow_point(plan: BodyPlan, heavy: bool) -> Option<BlowPoint> {{
    use BodyPlan::{{Adder, Badger, Bat, Bear, Boar, Crayfish, Lurker, Lynx, Mirefin, Ogre, Ram, Rat, Spider, Stag, Toad, Wolf}};
    Some(match (plan, heavy) {{
{blows}        _ => return None,
    }})
}}
"
    )
}

// ---- The tracks (#1604, #1645): the body the shared presenter draws at each tick ----

const TRACKS: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../sim-combat/src/hurt/tracks.rs"
);

/// Ticks between two keys of a track.
const TRACK_STEP_TICKS: u16 = 3;

/// The driven player.
const SUBJECT: u32 = 1;
/// A second player: the foe a hostile cast aims at, or whose snare slows the subject.
const FOE: u32 = 2;

/// A flat stage: one ground box, no creatures, every player fair game.
fn stage() -> Arc<ZoneContent> {
    let definition = ZoneDefinition::with_spawn_grid(
        mmorpg_core::STANDARD_GRAVITY,
        SpawnGrid {
            origin: [0, 0],
            columns: 4,
            spacing: 100,
        },
        vec![StaticCollider {
            id: 1,
            position: [0, -50, 0],
            half_extents: [10_000, 50, 10_000],
        }],
    )
    .expect("the stage");
    Arc::new(
        ZoneContent::new(
            definition,
            ZoneAreas::default(),
            vec![],
            vec![],
            vec![],
            [0, -3_000],
        )
        .and_then(|content| content.with_creature_abilities(vec![]))
        .expect("the stage")
        .with_player_combat(PlayerCombatPolicy::FreeForAll),
    )
}

/// The weapon a body strikes `family` strikes with: the first item of that family, the maul
/// for the great weapons (whose clips the family's strikes play), none bare-handed.
fn item_of(family: WeaponFamily) -> Option<ItemId> {
    match family {
        WeaponFamily::Unarmed => None,
        WeaponFamily::TwoHanded => Some(GreatWeapon::Maul.item()),
        _ => (1..=1_000).map(ItemId::new).find(|&item| {
            mmorpg_core::item_template(item).and_then(|template| template.weapon) == Some(family)
        }),
    }
}

/// How a driven body starts.
#[derive(Clone, Copy, Debug)]
struct Setup {
    /// Its class; `None` a classless body.
    class: Option<PlayerClass>,
    /// The weapon family it holds; `None` keeps the class's own.
    family: Option<WeaponFamily>,
    /// Its weapon drawn.
    drawn: bool,
    /// A foe ([`FOE`]) stands this far before it (units), facing it; behind it when negative.
    foe: Option<i32>,
}

impl Setup {
    /// A body holding a `family` weapon, `drawn` or not: a classless body bare-handed, a Ranger
    /// for the bow (every class has a weapon family), else a Warden.
    const fn holding(family: WeaponFamily, drawn: bool) -> Self {
        let class = match family {
            WeaponFamily::Unarmed => None,
            WeaponFamily::Bow => Some(PlayerClass::Ranger),
            _ => Some(PlayerClass::Warden),
        };
        Self {
            class,
            family: Some(family),
            drawn,
            foe: None,
        }
    }

    /// A `class` body with its own weapon drawn and a foe before it, to cast at.
    const fn casting(class: PlayerClass) -> Self {
        Self {
            class: Some(class),
            family: None,
            drawn: true,
            foe: Some(600),
        }
    }
}

/// What one tick showed.
struct Shown {
    /// The zone's track for the subject and the tick it is at.
    track: Option<(HurtTrack, u64)>,
    /// The drawn body, fitted, when skinned.
    volumes: Option<Vec<Volume>>,
    /// The clips the presenter plays, by weight.
    clips: Vec<&'static str>,
    /// The legs' target clip and its time.
    lower: (&'static str, f32),
    /// The zone's events for the subject this tick.
    events: Vec<mmorpg_core::ZoneEvent>,
    /// The drawn heading off the facing (the body's attitude), in the zone's yaw units.
    heading: i32,
}

/// One humanoid on the stage, driven through the zone and drawn by the shared presenter at 60
/// frames a second, as a client draws it.
struct Driver {
    zone: ZoneSimulation,
    presenter: UnitPresenter,
    sequence: u32,
    /// Fit the drawn body in the frame of its drawn heading (the facing turned by the body's
    /// attitude, as after a roll) instead of the zone track's yaw.
    drawn_heading: bool,
}

impl Driver {
    /// The subject set up as `setup` says, at the stage's origin facing +Z.
    fn new(setup: Setup) -> Self {
        let content = stage();
        let mut zone = ZoneSimulation::with_content(ZoneId::new(1), Arc::clone(&content))
            .expect("the stage starts");
        zone.add_player(SUBJECT).expect("the subject joins");
        if setup.foe.is_some() {
            // A Ranger, whose Concussive Shot a snare is.
            zone.add_player(FOE).expect("the foe joins");
            zone.apply_command(
                FOE,
                1,
                ZoneCommand::ChooseClass {
                    class: PlayerClass::Ranger.code(),
                    sex: 1,
                },
            )
            .expect("the foe's class");
        }
        let mut sequence = 0;
        if let Some(class) = setup.class {
            sequence += 1;
            zone.apply_command(
                SUBJECT,
                sequence,
                ZoneCommand::ChooseClass {
                    class: class.code(),
                    sex: 1,
                },
            )
            .expect("a class");
        }
        zone.advance_tick().expect("a tick");
        let mut state = zone.snapshot().expect("a snapshot");
        for player in &mut state.players {
            let foe = player.player_id == FOE;
            player.combat.level = 10;
            // A full pool, as a fighter's faith or rage is after a while.
            if let Some(choice) = player.combat.abilities.class {
                player.combat.abilities.resource = choice.class.resource().max(10);
            }
            player.position = mmorpg_core::physics::from_units([
                0,
                mmorpg_core::PLAYER_HALF_EXTENTS_UNITS[1],
                if foe { setup.foe.unwrap_or(0) } else { 0 },
            ]);
            player.velocity = [0.; 3];
            player.facing = match setup.foe {
                Some(at) if foe && at > 0 => 32_768,
                _ => 0,
            };
            if foe {
                continue;
            }
            if let Some(family) = setup.family {
                let mut slots = *player.equipment.slots();
                slots[0] = item_of(family);
                if family == WeaponFamily::TwoHanded {
                    slots[1] = None;
                }
                player.equipment = Equipment::from_slots(slots).expect("the weapon fits");
            }
        }
        let zone = ZoneSimulation::from_snapshot(state, Arc::clone(&content)).expect("restored");
        let scenery = Arc::new(mmorpg_scenery::Scenery::flat(content.revision()));
        let mut presenter = UnitPresenter::new(SUBJECT, content, scenery);
        presenter.model_ready(Kind::Ranger, asset(Kind::Ranger).model.clip_durations());
        presenter.model_motions(Kind::Ranger, ranger_motions());
        let mut driver = Self {
            zone,
            presenter,
            sequence,
            drawn_heading: false,
        };
        if setup.drawn && setup.family != Some(WeaponFamily::Unarmed) {
            driver.command(ZoneCommand::SetWeaponDrawn(true));
        }
        for _ in 0..90 {
            driver.tick(false);
        }
        driver
    }

    fn command(&mut self, command: ZoneCommand) {
        self.sequence += 1;
        self.zone
            .apply_command(SUBJECT, self.sequence, command)
            .expect("the zone takes the command");
    }

    /// Slows the subject to a walk: half its speed, as the foe's Concussive Shot snares it, for
    /// longer than any measurement.
    fn slow(&mut self) {
        let mut state = self.zone.snapshot().expect("a snapshot");
        let player = state
            .players
            .iter_mut()
            .find(|player| player.player_id == SUBJECT)
            .expect("the subject");
        let snare = mmorpg_core::ability::ids::CONCUSSIVE_SHOT;
        player
            .combat
            .abilities
            .auras
            .retain(|aura| aura.ability != snare);
        let spec = mmorpg_core::ability::ability_by_id(snare)
            .and_then(|ability| ability.aura())
            .expect("the snare's aura");
        player.combat.abilities.auras.push(mmorpg_core::Aura {
            ability: snare,
            caster: EntityRef::Player(FOE),
            remaining: spec.duration,
            amount: 50,
        });
        let content = Arc::clone(self.zone.content());
        self.zone = ZoneSimulation::from_snapshot(state, content).expect("restored");
    }

    /// The subject struck now (#1627): the zone's state restored with `reaction` begun this
    /// tick, as a blow would begin it.
    fn react(&mut self, reaction: HitReaction) {
        let mut state = self.zone.snapshot().expect("a snapshot");
        state.reactions = vec![(
            EntityRef::Player(SUBJECT),
            mmorpg_core::ReactionState {
                reaction,
                elapsed: 0,
            },
        )];
        let content = Arc::clone(self.zone.content());
        self.zone = ZoneSimulation::from_snapshot(state, content).expect("restored");
    }

    /// One tick: the zone's track for the subject then and the body drawn, fitted when `skin`.
    fn tick(&mut self, skin: bool) -> Shown {
        self.zone.advance_tick().expect("a tick");
        self.look(skin)
    }

    /// The zone's track for the subject now and the body drawn, fitted when `skin`.
    fn look(&mut self, skin: bool) -> Shown {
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
        let track = self.zone.hurt_track(EntityRef::Player(SUBJECT));
        let facing = projection
            .entities
            .iter()
            .find(|record| record.entity() == EntityRef::Player(SUBJECT))
            .map_or(0, |record| record.facing);
        // The drawn heading off the facing, in the zone's yaw units: the presenter turns the
        // figure by its attitude about the vertical through its feet.
        #[allow(clippy::cast_possible_truncation)]
        let heading =
            (unit.animation.attitude.heading / std::f64::consts::TAU * 65_536.).round() as i32;
        let volumes = skin.then(|| {
            let body = self
                .zone
                .hitbox_debug()
                .bodies
                .into_iter()
                .find(|body| body.entity == EntityRef::Player(SUBJECT))
                .expect("a body");
            let feet = [
                body.centre[0],
                body.centre[1] - body.half[1],
                body.centre[2],
            ]
            .map(|axis| f64::from(axis) / 100.);
            let yaw = if self.drawn_heading {
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                facing.wrapping_add(heading as u16)
            } else {
                track.map_or(0, |(_, _, yaw)| yaw)
            };
            let character = &asset(Kind::Ranger).model;
            let to_body = figure_frame(character, unit.root, unit.height, feet, yaw);
            // The off hand on a two-handed haft, as the clients draw it (#1718).
            let hold = unit
                .loadout
                .and_then(|loadout| super::Equipment::loadout(loadout).hold());
            skeleton_by(
                Kind::Ranger,
                character,
                &unit.animation.layers,
                hold.as_ref(),
                to_body,
            )
        });
        let clips = unit
            .animation
            .layers
            .iter()
            .filter(|layer| layer.weight > 0.01)
            .map(|layer| layer.clip)
            .collect();
        Shown {
            track: track.map(|(track, tick, _)| (track, tick)),
            volumes,
            clips,
            lower: unit.animation.lower,
            events: projection.events.clone(),
            heading,
        }
    }
}

/// Keys every [`TRACK_STEP_TICKS`] ticks from a track's first, each the sample nearest it.
fn keys_of(samples: &BTreeMap<u64, Vec<Volume>>) -> Vec<Vec<Volume>> {
    keys_every(samples, TRACK_STEP_TICKS)
}

/// Keys every `step` ticks from a track's first, each the sample nearest it.
fn keys_every(samples: &BTreeMap<u64, Vec<Volume>>, step: u16) -> Vec<Vec<Volume>> {
    let last = *samples.keys().last().expect("a sample");
    let step = u64::from(step);
    (0..=last / step)
        .map(|key| {
            let tick = key * step;
            let (_, volumes) = samples
                .iter()
                .min_by_key(|(at, _)| at.abs_diff(tick))
                .expect("a sample");
            volumes.clone()
        })
        .collect()
}

/// A strike `track`'s keys: the drawn body every `track_step` ticks from its press for as long
/// as the zone follows the track, on through the clip's blend out into the weapon's stance
/// (#1692); with the clip it plays.
fn measure_track(track: HurtTrack) -> (&'static str, Vec<Vec<Volume>>) {
    let character = &asset(Kind::Ranger).model;
    let has = |clip: &str| character.clips.contains_key(clip);
    let (family, clip) = match track {
        HurtTrack::Strike(family, variant) => (
            family,
            Kind::Ranger
                .melee_strike(family, variant, has)
                .expect("a strike clip")
                .0,
        ),
        _ => unreachable!("{track:?} is measured with its own script"),
    };
    let mut driver = Driver::new(Setup::holding(family, true));
    let swing = ZoneCommand::Swing {
        facing: 0,
        aim: None,
    };
    // The strikes before it in the chain, each pressed once the one before has begun.
    let before = match track {
        HurtTrack::Strike(_, StrikeVariant::Second) => 1,
        HurtTrack::Strike(_, StrikeVariant::Finisher) => 2,
        _ => 0,
    };
    match track {
        HurtTrack::Strike(_, StrikeVariant::Running) => {
            driver.command(ZoneCommand::Move {
                forward: 1,
                strafe: 0,
                facing: 0,
            });
            for _ in 0..40 {
                driver.tick(false);
            }
            driver.command(swing);
        }
        _ => driver.command(swing),
    }
    let mut pressed = 0;
    let mut samples: BTreeMap<u64, Vec<Volume>> = BTreeMap::new();
    let mut started = false;
    for _ in 0..600 {
        let shown = driver.tick(true);
        if matches!(track, HurtTrack::Strike(_, StrikeVariant::Running)) && samples.len() == 1 {
            driver.command(ZoneCommand::Move {
                forward: 0,
                strafe: 0,
                facing: 0,
            });
        }
        let current = shown.track.filter(|&(at, _)| at == track);
        if pressed < before
            && let Some((HurtTrack::Strike(_, variant), _)) = shown.track
            && variant.is_chain()
            && usize::from(variant.next_chain()) == pressed + 1
        {
            driver.command(swing);
            pressed += 1;
        }
        match current {
            Some((_, tick)) => {
                started = true;
                samples
                    .entry(tick)
                    .or_insert(shown.volumes.expect("skinned"));
            }
            _ if started => break,
            _ => {}
        }
    }
    assert!(!samples.is_empty(), "{track:?} never ran");
    (
        clip,
        keys_every(&samples, mmorpg_core::hurt::track_step(track)),
    )
}

/// The clip the presenter draws for the zone's `reaction` on a `kind` body (#1627, #1672).
fn reaction_clip(kind: Kind, reaction: HitReaction) -> &'static str {
    let clips = kind.clips().reactions.expect("reactions");
    match reaction {
        HitReaction::FlinchLeft => clips.light[0],
        HitReaction::FlinchRight => clips.light[1],
        HitReaction::Stagger => clips.heavy,
        HitReaction::Knockback => clips.knockback,
        HitReaction::Shove => clips.shove,
    }
}

/// `reaction`'s keys (#1627): the drawn body every tick from the blow, while the zone runs the
/// reaction and the presenter still shows its clip; with the clip and the ticks it shows.
fn measure_reaction(reaction: HitReaction) -> (&'static str, Vec<Vec<Volume>>, u64) {
    let clip = reaction_clip(Kind::Ranger, reaction);
    let track = HurtTrack::Reaction(BodyPlan::Humanoid, reaction);
    let mut driver = Driver::new(Setup::holding(WeaponFamily::Sword, true));
    // Struck on this tick, which it is seen on first.
    driver.react(reaction);
    let mut first = Some(driver.look(true));
    let mut samples: BTreeMap<u64, Vec<Volume>> = BTreeMap::new();
    let mut started = false;
    for _ in 0..600 {
        let shown = first.take().unwrap_or_else(|| driver.tick(true));
        match shown.track.filter(|&(at, _)| at == track) {
            Some((_, tick)) if !started || shown.clips.contains(&clip) => {
                started = true;
                samples
                    .entry(tick)
                    .or_insert(shown.volumes.expect("skinned"));
            }
            _ if started => break,
            _ => {}
        }
    }
    let last = *samples
        .keys()
        .last()
        .unwrap_or_else(|| panic!("{track:?} never ran"));
    (clip, keys_every(&samples, 1), last + 1)
}

/// The beasts with hit reactions of their own (#1672, asset-tooling #945): their light and
/// heavy hits are different clips, where the others play one `Hit` for every blow. One a body
/// plan.
fn reacting_beasts() -> Vec<Kind> {
    let mut seen = std::collections::BTreeSet::new();
    Kind::VARIANTS
        .iter()
        .copied()
        .filter(|&kind| kind != Kind::Ranger)
        .filter(|&kind| {
            kind.clips()
                .reactions
                .is_some_and(|clips| clips.light[0] != clips.heavy)
        })
        .filter(|&kind| seen.insert(plan(kind)))
        .collect()
}

/// A beast's `reaction` (#1672): its body every tick from the blow, posed by the clip both
/// clients play from the blow's tick at its own speed, the zone's reaction running the clip's
/// length; with the clip and that length.
fn measure_beast_reaction(
    kind: Kind,
    reaction: HitReaction,
) -> (&'static str, Vec<Vec<Volume>>, u64) {
    let clip = reaction_clip(kind, reaction);
    let character = &asset(kind).model;
    let duration = character
        .clips
        .get(clip)
        .map(|clip| clip.duration)
        .filter(|&duration| duration > 0.)
        .unwrap_or_else(|| panic!("{kind:?} has no {clip}"));
    let hz = f32::from(mmorpg_core::TICK_HZ);
    // Within a tick of its length, so a u64.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let ticks = (duration * hz).round().max(1.) as u64;
    let keys = (0..ticks)
        .map(|tick| {
            #[allow(clippy::cast_precision_loss)]
            let seconds = (tick as f32 / hz).min(duration);
            volumes_at(kind, character, clip, seconds)
        })
        .collect();
    (clip, keys, ticks)
}

/// The top of the head in `key` (thousandths of the body's height).
fn head_top(key: &[Volume]) -> i32 {
    key.iter()
        .filter(|volume| volume.part == BodyPart::Head)
        .map(|volume| volume.ends[0][1].max(volume.ends[1][1]) + volume.radius)
        .max()
        .unwrap_or(0)
}

/// The height of the trunk's middle in `key` (thousandths of the body's height): its torso
/// volumes' centres, averaged.
fn trunk_height(key: &[Volume]) -> i32 {
    let heights: Vec<i32> = key
        .iter()
        .filter(|volume| volume.part == BodyPart::Torso)
        .map(|volume| (volume.ends[0][1] + volume.ends[1][1]) / 2)
        .collect();
    let count = i32::try_from(heights.len()).unwrap_or(i32::MAX).max(1);
    heights.iter().sum::<i32>() / count
}

/// The key (one a tick) a reaction's body is back up at (#1627): the first after the head's
/// lowest at which the head stands nine tenths as high as at the blow; 0 when it never falls
/// that low, the keys' length when it stays down.
fn get_up(keys: &[Vec<Volume>]) -> usize {
    let Some(first) = keys.first() else {
        return 0;
    };
    let standing = head_top(first);
    let up = |key: &Vec<Volume>| head_top(key) * 10 >= standing * 9;
    let Some((lowest, _)) = keys.iter().enumerate().min_by_key(|(_, key)| head_top(key)) else {
        return 0;
    };
    if up(&keys[lowest]) {
        return 0;
    }
    keys.iter()
        .enumerate()
        .skip(lowest)
        .find(|(_, key)| up(key))
        .map_or(keys.len(), |(tick, _)| tick)
}

/// The key a beast thrown down (#1672) is back up at: the first from which its trunk stands
/// within a tenth of its height at the blow to the clip's end. A beast lies on its trunk
/// wherever its head is (a flipped spider's fangs point up), and one flipped back over leaps
/// past its height before it stands, so it is up once its trunk has settled. 0 when it never
/// leaves its height, the keys' length when it never settles.
fn beast_get_up(keys: &[Vec<Volume>]) -> usize {
    let Some(first) = keys.first() else {
        return 0;
    };
    let standing = trunk_height(first);
    keys.iter()
        .rposition(|key| (trunk_height(key) - standing).abs() * 10 > standing)
        .map_or(0, |last| last + 1)
}

/// The jump and its landing (#1645): a standing Warden jumps and lands, every tick of both
/// the zone reads from the body's flight and its landing recovery, then on through the tail
/// the clients still draw the landing after its recovery (#1692) until its clip has blended
/// out; with the clip each begins.
fn measure_jump() -> Vec<(HurtTrack, &'static str, Vec<Vec<Volume>>)> {
    let land = Kind::Ranger.clips().jump.expect("a jump").land;
    let recovery = u64::from(mmorpg_core::LANDING_RECOVERY_TICKS);
    let mut driver = Driver::new(Setup::holding(WeaponFamily::Sword, true));
    driver.command(ZoneCommand::Jump);
    let mut samples: BTreeMap<HurtTrack, (&'static str, BTreeMap<u64, Vec<Volume>>)> =
        BTreeMap::new();
    let mut landed = false;
    // Ticks of the landing's tail so far, once the zone has ended its recovery.
    let mut tail = None;
    for _ in 0..360 {
        let shown = driver.tick(true);
        let recovering = matches!(shown.track, Some((HurtTrack::Land, tick)) if tick < recovery);
        if landed && !recovering {
            if !shown.clips.contains(&land) {
                break;
            }
            let since = tail.map_or(0, |since| since + 1);
            tail = Some(since);
            if let Some((_, samples)) = samples.get_mut(&HurtTrack::Land) {
                samples.insert(recovery + since, shown.volumes.expect("skinned"));
            }
            continue;
        }
        if let Some((track @ (HurtTrack::Jump | HurtTrack::Land), tick)) = shown.track {
            landed |= track == HurtTrack::Land;
            samples
                .entry(track)
                .or_insert((shown.lower.0, BTreeMap::new()))
                .1
                .entry(tick)
                .or_insert(shown.volumes.expect("skinned"));
        }
    }
    assert!(landed, "the jump never landed");
    assert!(tail.is_some(), "the landing outlasts its recovery");
    samples
        .into_iter()
        .map(|(track, (clip, samples))| (track, clip, keys_of(&samples)))
        .collect()
}

/// How near the facing a roll's drawn heading has to be back before its tail ends: 3°, in the
/// zone's yaw units.
const SETTLED_HEADING: i32 = 546;

/// The dodge roll (#516) and its tail (#1692): a standing Warden rolls (straight back), every
/// tick of the roll in the frame of its travel, as the zone reads it; then, once the zone has
/// ended the roll, every tick the clients still draw it, in the frame of the drawn heading as
/// it eases back to the facing, until the roll clip has blended out and the heading is within
/// [`SETTLED_HEADING`] of the facing. With the clip, and the drawn heading's share of the turn
/// it had as the roll ended, in thousandths, each tick of the tail.
fn measure_roll() -> (&'static str, Vec<Vec<Volume>>, Vec<u16>) {
    let clip = Kind::Ranger.clips().roll.expect("a roll");
    let rolled = u64::from(mmorpg_core::roll::ROLL_TICKS);
    let mut driver = Driver::new(Setup::holding(WeaponFamily::Sword, true));
    driver.command(ZoneCommand::Roll);
    let mut samples = BTreeMap::new();
    let mut turn = Vec::new();
    // The drawn heading as the roll ended.
    let mut ended = None;
    for _ in 0..360 {
        let shown = driver.tick(true);
        if let Some(end) = ended {
            if !shown.clips.contains(&clip) && shown.heading.abs() <= SETTLED_HEADING {
                break;
            }
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let share = (f64::from(shown.heading) * 1_000. / f64::from(end))
                .round()
                .clamp(0., 1_000.) as u16;
            samples.insert(rolled + turn.len() as u64, shown.volumes.expect("skinned"));
            turn.push(share);
            continue;
        }
        if let Some((HurtTrack::Roll, tick)) = shown.track
            && tick < rolled
        {
            samples.insert(tick, shown.volumes.expect("skinned"));
            if tick + 1 == rolled {
                assert!(
                    shown.heading.abs() > 16_384,
                    "a standing roll turns the drawn body round: {}",
                    shown.heading
                );
                ended = Some(shown.heading);
                driver.drawn_heading = true;
            }
        }
    }
    assert!(!turn.is_empty(), "the roll never ended");
    (
        clip,
        keys_every(&samples, mmorpg_core::hurt::track_step(HurtTrack::Roll)),
        turn,
    )
}

/// Every cast and channel a class has (#1645): each cast at the foe (or, aimed at no one, along
/// the facing) from its first tick to its last; with the clip the presenter plays over it.
fn measure_casts() -> Vec<(HurtTrack, &'static str, Vec<Vec<Volume>>)> {
    let mut measured = Vec::new();
    for id in 1..=255 {
        let Some(ability) = mmorpg_core::ability::ability_by_id(mmorpg_core::AbilityId::new(id))
        else {
            continue;
        };
        let mmorpg_core::ability::AbilityUser::Class(class) = ability.user else {
            continue;
        };
        if ability.cast == mmorpg_core::CastTime::Instant {
            continue;
        }
        let mut driver = Driver::new(Setup::casting(class));
        let target =
            (ability.needs_target() && !ability.is_friendly()).then_some(EntityRef::Player(FOE));
        driver.command(ZoneCommand::UseAbility {
            ability: id,
            target,
            facing: Some(0),
        });
        let mut samples: BTreeMap<u64, Vec<Volume>> = BTreeMap::new();
        let mut cast = None;
        let mut clip = None;
        let mut events = Vec::new();
        for _ in 0..600 {
            let shown = driver.tick(true);
            if events.len() < 8 {
                events.extend(shown.events.iter().cloned());
            }
            match shown.track {
                Some((track @ HurtTrack::Cast(at, _), tick)) if at == id => {
                    cast = Some(track);
                    // The upper body's clip, when the cast plays on it alone.
                    clip = clip.or_else(|| shown.clips.last().copied());
                    samples
                        .entry(tick)
                        .or_insert(shown.volumes.expect("skinned"));
                }
                _ if cast.is_some() => break,
                _ => {}
            }
        }
        let track = cast.unwrap_or_else(|| panic!("{} never cast: {events:?}", ability.name));
        measured.push((track, clip.unwrap_or(""), keys_of(&samples)));
    }
    measured
}

/// Every creature's quick and heavy attack (#1645): its body every [`TRACK_STEP_TICKS`] ticks
/// from the first tick of the wind-up to its contact, posed by the clip both clients play from
/// the wind-up's start (the wind-up clip running on into its strike clip), as its contact pose
/// is ([`frame`]); one track a body plan.
fn measure_bites() -> Vec<(HurtTrack, &'static str, Vec<Vec<Volume>>)> {
    let mut measured = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for &kind in Kind::VARIANTS {
        let (Some(family), Some(bites)) = (family(kind), kind.clips().bites) else {
            continue;
        };
        if !seen.insert(plan(kind)) {
            continue;
        }
        let character = &asset(kind).model;
        let duration = |clip: &str| character.clips.get(clip).map_or(0., |clip| clip.duration);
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
            if duration(first) <= 0. {
                continue;
            }
            let next = bites.follow.map(|(next, _)| next);
            let step = mmorpg_core::hurt::track_step(HurtTrack::Bite(plan(kind), heavy));
            let keys = (0..=contact / step + 1)
                .map(|key| {
                    let seconds =
                        f32::from((key * step).min(contact)) / f32::from(mmorpg_core::TICK_HZ);
                    let (clip, time) = match next {
                        Some(next) if seconds > duration(first) => {
                            (next, (seconds - duration(first)).clamp(0., duration(next)))
                        }
                        _ => (first, seconds.clamp(0., duration(first))),
                    };
                    volumes_at(kind, character, clip, time)
                })
                .collect();
            measured.push((HurtTrack::Bite(plan(kind), heavy), first, keys));
        }
    }
    measured
}

/// A measured loop (#1645): its clip, its keys evenly over the cycle, its cycle in thousandths
/// of a tick and its rate in thousandths.
struct MeasuredLoop {
    clip: &'static str,
    keys: Vec<Vec<Volume>>,
    cycle: u32,
    rate: u16,
}

/// The loop the subject holding `family` (drawn or not) plays standing, or travelling as
/// `command` moves it (slowed to a walk when `slowed`), measured under the zone's key for it:
/// the drawn body at the tick whose phase stands nearest each key's.
fn measure_loop(
    driver: &mut Driver,
    family: WeaponFamily,
    drawn: bool,
    command: Option<(i8, i8)>,
    slowed: bool,
) -> Option<(HurtLoop, MeasuredLoop)> {
    if slowed {
        driver.slow();
    }
    let (forward, strafe) = command.unwrap_or((0, 0));
    driver.command(ZoneCommand::Move {
        forward,
        strafe,
        facing: 0,
    });
    // Into the loop: the crossfade out of standing done.
    for _ in 0..45 {
        driver.tick(false);
    }
    let first = driver.tick(false);
    let second = driver.tick(false);
    let Some((HurtTrack::Loop(key), now)) = second.track else {
        panic!("{family:?} {command:?}: no loop but {:?}", second.track);
    };
    if key.family != family || key.drawn != drawn {
        return None;
    }
    let (clip, at) = second.lower;
    assert_eq!(first.lower.0, clip, "{key:?} settles into its loop");
    let duration = asset(Kind::Ranger).model.clips[clip].duration;
    let step = f64::from(at - first.lower.1).rem_euclid(f64::from(duration));
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let rate = (step * f64::from(mmorpg_core::TICK_HZ) * 1_000.).round() as u16;
    let cycle = mmorpg_core::hurt::loop_cycle(duration);
    // Keys about every 2 ticks of play, at least 6 and at most 24 over the cycle.
    let ticks = f64::from(cycle) / f64::from(rate);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let count = ((ticks / 2.).round() as u32).clamp(6, 24);
    let window = (2. * ticks).ceil() as u64 + 2;
    let distance = |a: u32, b: u32| {
        let d = a.abs_diff(b);
        d.min(cycle - d)
    };
    // The window's tick nearest each key's phase.
    let mut best: Vec<(u64, u32)> = (0..count).map(|_| (0, u32::MAX)).collect();
    for tick in now + 1..=now + window {
        let phase = mmorpg_core::hurt::loop_phase(tick, rate, cycle);
        for (key, best) in best.iter_mut().enumerate() {
            #[allow(clippy::cast_possible_truncation)]
            let target = (u64::from(cycle) * key as u64 / u64::from(count)) as u32;
            if distance(phase, target) < best.1 {
                *best = (tick, distance(phase, target));
            }
        }
    }
    let wanted: std::collections::BTreeSet<u64> = best.iter().map(|&(tick, _)| tick).collect();
    let mut volumes = BTreeMap::new();
    for _ in 0..window {
        let skin = wanted.contains(&(driver.zone.current_tick() + 1));
        let shown = driver.tick(skin);
        let Some((track, tick)) = shown.track else {
            panic!("{key:?} left its loop");
        };
        assert_eq!(track, HurtTrack::Loop(key), "{key:?} keeps its loop");
        assert_eq!(shown.lower.0, clip, "{key:?} keeps its clip");
        // The presenter pins the clip to the zone's phase.
        let zone = mmorpg_core::hurt::loop_seconds(tick as f64, rate, cycle);
        let drawn = f64::from(shown.lower.1);
        let off = (drawn - zone)
            .abs()
            .min(f64::from(duration) - (drawn - zone).abs());
        assert!(
            off < 1e-3,
            "{key:?} {clip}: drawn at {drawn}, the zone's phase {zone}"
        );
        if let Some(fitted) = shown.volumes {
            volumes.insert(tick, fitted);
        }
    }
    let keys = best.iter().map(|(tick, _)| volumes[tick].clone()).collect();
    Some((
        key,
        MeasuredLoop {
            clip,
            keys,
            cycle,
            rate,
        },
    ))
}

/// Every loop the subject plays (#1645): standing, the run and the walk each way, holding each
/// weapon family drawn and sheathed, under the zone's keys.
fn measure_loops() -> BTreeMap<HurtLoop, MeasuredLoop> {
    let mut loops = BTreeMap::new();
    for family in WeaponFamily::ALL {
        for drawn in [false, true] {
            // A bare-handed body has nothing to draw.
            if drawn && family == WeaponFamily::Unarmed {
                continue;
            }
            for slowed in [false, true] {
                // A classless body (the bare-handed one) holds no auras, so no snare.
                if slowed && Setup::holding(family, drawn).class.is_none() {
                    continue;
                }
                let commands = [
                    None,
                    Some((1, 0)),
                    Some((-1, 0)),
                    Some((0, 1)),
                    Some((0, -1)),
                ];
                let mut setup = Setup::holding(family, drawn);
                if slowed {
                    // The snare's caster, out of the way behind.
                    setup.foe = Some(-1_500);
                }
                let mut driver = Driver::new(setup);
                for command in commands {
                    if slowed && command.is_none() {
                        continue;
                    }
                    if let Some((key, measured)) =
                        measure_loop(&mut driver, family, drawn, command, slowed)
                    {
                        loops.insert(key, measured);
                    }
                }
            }
        }
    }
    loops
}

/// Every beast plan's walk and run (#1692), and the raised skeleton's (#1724): the clip and rate
/// the presenter plays a beast creature's or a skeleton minion's gait at ([`creature_gait`]), its
/// keys evenly over the clip's cycle, each the model posed at that phase, which the presenter
/// pins the drawn gait to by the body's gait clock.
fn measure_gaits() -> BTreeMap<(BodyPlan, Gait), MeasuredLoop> {
    let mut gaits = BTreeMap::new();
    for &kind in Kind::VARIANTS {
        let plan = plan(kind);
        let phased = family(kind).is_some() || plan == BodyPlan::Skeleton;
        if !phased || plan == BodyPlan::Humanoid {
            continue;
        }
        let character = &asset(kind).model;
        let duration = |clip: &str| character.clips.get(clip).map_or(0., |clip| clip.duration);
        for gait in Gait::ALL {
            if gaits.contains_key(&(plan, gait)) {
                continue;
            }
            let (clip, rate) = creature_gait(
                kind.clips(),
                &|clip| duration(clip) > 0.,
                gait,
                GaitPace::of_phased(plan),
            );
            if duration(clip) <= 0. {
                continue;
            }
            let cycle = mmorpg_core::hurt::loop_cycle(duration(clip));
            // Keys about every 2 ticks of play, at least 6 and at most 24 over the cycle.
            let ticks = f64::from(cycle) / f64::from(rate);
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let count = ((ticks / 2.).round() as u32).clamp(6, 24);
            let keys = (0..count)
                .map(|key| {
                    let phase = u64::from(cycle) * u64::from(key) / u64::from(count);
                    #[allow(clippy::cast_precision_loss)]
                    let seconds = phase as f32 / 1_000. / f32::from(mmorpg_core::TICK_HZ);
                    volumes_at(kind, character, clip, seconds)
                })
                .collect();
            gaits.insert(
                (plan, gait),
                MeasuredLoop {
                    clip,
                    keys,
                    cycle,
                    rate,
                },
            );
        }
    }
    gaits
}

/// Every strike and roll track the zone follows.
fn tracks() -> Vec<HurtTrack> {
    let mut tracks = Vec::new();
    for family in WeaponFamily::ALL {
        for variant in [
            StrikeVariant::First,
            StrikeVariant::Second,
            StrikeVariant::Finisher,
            StrikeVariant::Running,
        ] {
            tracks.push(HurtTrack::Strike(family, variant));
        }
    }
    tracks
}

fn family_source(family: WeaponFamily) -> String {
    format!("WeaponFamily::{family:?}")
}

fn track_source(track: HurtTrack) -> String {
    match track {
        HurtTrack::Roll => "HurtTrack::Roll".into(),
        HurtTrack::Jump => "HurtTrack::Jump".into(),
        HurtTrack::Land => "HurtTrack::Land".into(),
        HurtTrack::Strike(family, variant) => format!(
            "HurtTrack::Strike({}, StrikeVariant::{variant:?})",
            family_source(family)
        ),
        HurtTrack::Cast(id, family) => {
            format!("HurtTrack::Cast({id}, {})", family_source(family))
        }
        HurtTrack::Bite(plan, heavy) => format!("HurtTrack::Bite(BodyPlan::{plan:?}, {heavy})"),
        HurtTrack::Loop(_) => unreachable!("a loop is listed by loop_track"),
        HurtTrack::Gait(..) => unreachable!("a gait is listed by gait_track"),
        HurtTrack::Reaction(plan, reaction) => {
            format!("HurtTrack::Reaction(BodyPlan::{plan:?}, HitReaction::{reaction:?})")
        }
    }
}

fn motion_source(motion: LoopMotion) -> String {
    match motion {
        LoopMotion::Idle => "LoopMotion::Idle".into(),
        LoopMotion::Walk(heading) => format!("LoopMotion::Walk(Heading::{heading:?})"),
        LoopMotion::Run(heading) => format!("LoopMotion::Run(Heading::{heading:?})"),
    }
}

/// One key's volumes as source.
fn key_source(key: &[Volume]) -> String {
    let list = key
        .iter()
        .map(|volume| {
            let [[ax, ay, az], [bx, by, bz]] = volume.ends;
            format!(
                "v({:?},[{ax},{ay},{az}],[{bx},{by},{bz}],{})",
                volume.part, volume.radius
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    format!("&[{list}]")
}

/// Whether two keys' volumes lie within a few thousandths of the body's height of each other:
/// a grip's fingers, not a different motion.
fn alike(a: &[Vec<Volume>], b: &[Vec<Volume>]) -> bool {
    const SLACK: i32 = 4;
    a.len() == b.len()
        && a.iter().zip(b).all(|(a, b)| {
            a.len() == b.len()
                && a.iter().zip(b).all(|(a, b)| {
                    a.part == b.part
                        && (a.radius - b.radius).abs() <= SLACK
                        && a.ends
                            .iter()
                            .flatten()
                            .zip(b.ends.iter().flatten())
                            .all(|(a, b)| (a - b).abs() <= SLACK)
                })
        })
}

/// The tables' key lists, each listed once: a list alike to one before it reuses that one.
#[derive(Default)]
struct KeyLists {
    lists: Vec<(Vec<Vec<Volume>>, Vec<String>)>,
}

impl KeyLists {
    /// The name of `keys`' list, used by `user`.
    fn name(&mut self, keys: Vec<Vec<Volume>>, user: String) -> String {
        let index = match self.lists.iter().position(|(list, _)| alike(list, &keys)) {
            Some(index) => index,
            None => {
                self.lists.push((keys, Vec::new()));
                self.lists.len() - 1
            }
        };
        self.lists[index].1.push(user);
        format!("K{index}")
    }

    /// The body parts the lists name, sorted, as an import list.
    fn parts(&self) -> String {
        let parts: std::collections::BTreeSet<String> = self
            .lists
            .iter()
            .flat_map(|(keys, _)| keys.iter().flatten())
            .map(|volume| format!("{:?}", volume.part))
            .collect();
        parts.into_iter().collect::<Vec<_>>().join(", ")
    }

    fn source(&self) -> String {
        let mut out = String::new();
        for (index, (keys, users)) in self.lists.iter().enumerate() {
            out += &format!(
                "// {}, {} keys\n#[rustfmt::skip]\nconst K{index}: &[&[HurtVolume]] = &[\n",
                users.join("; "),
                keys.len()
            );
            for key in keys {
                out += &format!("    {},\n", key_source(key));
            }
            out += "];\n";
        }
        out
    }
}

/// The generated tracks.
fn track_table() -> String {
    let mut lists = KeyLists::default();
    let mut arms = String::new();
    let mut add = |track: HurtTrack, clip: &str, keys: Vec<Vec<Volume>>, arms: &mut String| {
        let source = track_source(track);
        let name = lists.name(keys, format!("{source}: {clip}"));
        *arms += &format!("        {source} => {name},\n");
    };
    let (clip, keys, roll_turn) = measure_roll();
    add(HurtTrack::Roll, clip, keys, &mut arms);
    for track in tracks() {
        let (clip, keys) = measure_track(track);
        add(track, clip, keys, &mut arms);
    }
    for (track, clip, keys) in measure_jump() {
        add(track, clip, keys, &mut arms);
    }
    for (track, clip, keys) in measure_casts() {
        add(track, clip, keys, &mut arms);
    }
    for (track, clip, keys) in measure_bites() {
        add(track, clip, keys, &mut arms);
    }
    // Each hit reaction (#1627): its keys every tick, how long the presenter shows it and
    // the tick its body is back up from a fall; each beast's own (#1672) before the
    // humanoid's, which every other plan runs.
    let mut lengths = String::new();
    let mut get_ups = String::new();
    for kind in reacting_beasts() {
        let plan = plan(kind);
        for &reaction in <HitReaction as strum::VariantArray>::VARIANTS {
            let (clip, keys, ticks) = measure_beast_reaction(kind, reaction);
            let pattern = format!("(BodyPlan::{plan:?}, HitReaction::{reaction:?})");
            lengths += &format!("        {pattern} => {ticks},\n");
            get_ups += &format!(
                "        {pattern} => {},\n",
                if reaction.throws() {
                    beast_get_up(&keys)
                } else {
                    0
                }
            );
            add(HurtTrack::Reaction(plan, reaction), clip, keys, &mut arms);
        }
    }
    for &reaction in <HitReaction as strum::VariantArray>::VARIANTS {
        let (clip, keys, ticks) = measure_reaction(reaction);
        lengths += &format!("        (_, HitReaction::{reaction:?}) => {ticks},\n");
        get_ups += &format!(
            "        (_, HitReaction::{reaction:?}) => {},\n",
            get_up(&keys)
        );
        add(
            HurtTrack::Reaction(BodyPlan::Humanoid, reaction),
            clip,
            keys,
            &mut arms,
        );
    }
    let mut loops = String::new();
    for (key, measured) in measure_loops() {
        let pattern = format!(
            "({}, {}, {})",
            motion_source(key.motion),
            family_source(key.family),
            key.drawn
        );
        let name = lists.name(measured.keys, format!("{pattern}: {}", measured.clip));
        loops += &format!(
            "        {pattern} => ({name}, {}, {}),\n",
            measured.cycle, measured.rate
        );
    }
    let mut gaits = String::new();
    for ((plan, gait), measured) in measure_gaits() {
        let pattern = format!("(BodyPlan::{plan:?}, Gait::{gait:?})");
        let name = lists.name(measured.keys, format!("{pattern}: {}", measured.clip));
        gaits += &format!(
            "        {pattern} => ({name}, {}, {}),\n",
            measured.cycle, measured.rate
        );
    }
    let parts = lists.parts();
    let lists = lists.source();
    let roll_turn = roll_turn
        .iter()
        .map(u16::to_string)
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "//! The hurt tracks (#1604, #1645): a body's volumes through its actions and loops, measured
//! from the body the shared presenter draws at each tick of the zone's action (`hurt_track`):
//! every [`TRACK_STEP_TICKS`] ticks of a humanoid's dodge roll, each basic strike from its
//! press, its jump from take-off, its landing and each class cast and channel from its first
//! tick, the roll and the landing on through the tail the clients still draw after the zone
//! has ended them (#1692); evenly over the cycle of each loop a humanoid stands, walks or runs
//! in, phased by the zone tick, and of each beast's walk and run, phased by its gait clock
//! (#1692); every tick of each creature's attack from its wind-up to its contact (#1692) and of
//! each hit reaction from its blow, the humanoid's and each fighting beast's own (#1672),
//! with how long it runs and when its body is back up
//! (#1627). A list alike to one before it within a few thousandths reuses it. Generated: `MMORPG_UPDATE_FIXTURES=1 cargo test -p mmorpg-client hurt_volumes` measures
//! them again; do not edit by hand.

use super::BodyPart::{{self, {parts}}};
use super::{{BodyPlan, Gait, Heading, HurtLoop, HurtTrack, HurtVolume, LoopMotion, LoopTrack}};
use crate::melee::{{StrikeVariant, WeaponFamily}};
use crate::reaction::HitReaction;

/// Ticks between two keys of a track.
pub const TRACK_STEP_TICKS: u16 = {TRACK_STEP_TICKS};

/// The share of the turn off its facing a dodge roll ended with that the drawn body still
/// holds, in thousandths, each tick from the roll's end on (#1692): both clients ease the
/// drawn heading back to the facing after a roll.
#[rustfmt::skip]
pub const ROLL_TURN: &[u16] = &[{roll_turn}];

const fn v(part: BodyPart, a: [i16; 3], b: [i16; 3], radius: i16) -> HurtVolume {{
    HurtVolume::new(part, [a, b], radius)
}}

{lists}
/// The keys of `track`, from its first tick; none for a loop or an action not measured.
#[must_use]
#[rustfmt::skip]
pub const fn track_keys(track: HurtTrack) -> &'static [&'static [HurtVolume]] {{
    match track {{
{arms}        _ => &[],
    }}
}}

/// The measured loop of `track`, if any: its keys, cycle (thousandths of a tick) and rate
/// (thousandths).
#[must_use]
#[rustfmt::skip]
pub const fn loop_track(track: HurtLoop) -> Option<LoopTrack> {{
    let (keys, cycle, rate) = match (track.motion, track.family, track.drawn) {{
{loops}        _ => return None,
    }};
    Some(LoopTrack {{ keys, cycle, rate }})
}}

/// The measured walk or run of a `plan` beast (#1692), if any: its keys, cycle (thousandths of
/// a tick) and rate (thousandths), phased by its gait clock.
#[must_use]
#[rustfmt::skip]
pub const fn gait_track(plan: BodyPlan, gait: Gait) -> Option<LoopTrack> {{
    let (keys, cycle, rate) = match (plan, gait) {{
{gaits}        _ => return None,
    }};
    Some(LoopTrack {{ keys, cycle, rate }})
}}

/// How many ticks `reaction` runs on a `plan` body: its clip's length as the shared presenter
/// draws it; a plan without reactions of its own runs the humanoid's.
#[must_use]
pub const fn reaction_ticks(plan: BodyPlan, reaction: HitReaction) -> u16 {{
    match (plan, reaction) {{
{lengths}    }}
}}

/// The tick `reaction`'s `plan` body is back up from a fall: the first after its lowest at which
/// it stands nine tenths as high again by its head; a beast thrown down (#1672) the first from
/// which its trunk stays within a tenth of its height at the blow; 0 for one that never goes
/// down, the whole reaction for one that stays down; a plan without reactions of its own the
/// humanoid's.
#[must_use]
pub const fn get_up_ticks(plan: BodyPlan, reaction: HitReaction) -> u16 {{
    match (plan, reaction) {{
{get_ups}    }}
}}
"
    )
}

/// The bear and the boar walk and run at the ground speeds their release states (#1979), to the
/// centimetre per second.
#[test]
fn travel_speeds_are_the_wildlife_descriptors() {
    let descriptor: serde_json::Value =
        serde_json::from_str(wild_descriptor::DESCRIPTOR).expect("the wildlife descriptor is JSON");
    for kind in [Kind::Bear, Kind::Boar] {
        let entry = descriptor["assets"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|entry| entry["key"].as_str() == kind.entry_key())
            .expect("the release has the beast");
        let clips = kind.clips();
        for clip in [clips.walk, clips.run] {
            let stated = entry["clips"][clip]["travelSpeed"]
                .as_f64()
                .expect("the gait states its speed");
            let ours = clips.travel_speed(clip).expect("the gait has a speed");
            assert!(
                (ours - stated).abs() < 0.01,
                "{kind:?} {clip}: {ours} m/s, the descriptor's {stated}"
            );
        }
    }
}

#[test]
fn hurt_volumes_follow_the_models() {
    mmorpg_greyhaven::install();
    let generated = table();
    let tracks = track_table();
    if std::env::var_os("MMORPG_UPDATE_FIXTURES").is_some() {
        std::fs::write(TABLE, generated).expect("the generated table is writable");
        std::fs::write(TRACKS, tracks).expect("the generated tracks are writable");
        return;
    }
    let committed = std::fs::read_to_string(TABLE).expect("the generated table");
    assert_eq!(
        committed, generated,
        "the models or clips moved: MMORPG_UPDATE_FIXTURES=1 re-measures {TABLE}"
    );
    let committed = std::fs::read_to_string(TRACKS).expect("the generated tracks");
    assert_eq!(
        committed, tracks,
        "the models, clips or presenter moved: MMORPG_UPDATE_FIXTURES=1 re-measures {TRACKS}"
    );
}

/// Prints how far each hit reaction the clients play (#538) carries the humanoid's volumes from
/// its standing ones at its furthest frame, for review (`--ignored`, #1604): the zone has no
/// state for a reaction, so its volumes stand through it.
#[test]
#[ignore = "a review print"]
fn print_reaction_drift() {
    let character = &asset(Kind::Ranger).model;
    let stand = measure(Kind::Ranger, HurtPose::Stand).expect("a stance").1;
    let reactions = Kind::Ranger.clips().reactions.expect("reactions");
    let mut clips = vec![
        reactions.chest,
        reactions.head,
        reactions.knockback,
        reactions.heavy,
    ];
    clips.extend(reactions.light);
    for clip in clips {
        let Some(length) = character.clips.get(clip).map(|clip| clip.duration) else {
            continue;
        };
        let (mut worst, mut at, mut part) = (0, 0., BodyPart::Torso);
        for step in 0..=30 {
            let time = length * step as f32 / 30.;
            for (posed, still) in volumes_at(Kind::Ranger, character, clip, time)
                .iter()
                .zip(&stand)
            {
                for (a, b) in posed.ends.iter().zip(&still.ends) {
                    let d = ((a[0] - b[0]).pow(2) + (a[1] - b[1]).pow(2) + (a[2] - b[2]).pow(2))
                        .isqrt();
                    if d > worst {
                        (worst, at, part) = (d, time, posed.part);
                    }
                }
            }
        }
        println!(
            "{clip} ({length:.2} s): at most {} cm, the {part:?} at {at:.2} s",
            worst * 18 / 100
        );
    }
}

/// Prints every plan's poses and its root joint's travel, for review (`--ignored`).
#[test]
#[ignore = "a review print"]
fn print_hurt_volumes() {
    for &kind in Kind::VARIANTS {
        for pose in HurtPose::ALL {
            if let Some((frame, volumes)) = measure(kind, pose) {
                println!("{kind:?} {} {frame}", pose.name());
                for volume in volumes {
                    println!("   {}", volume_source(&volume));
                }
            }
        }
    }
}

/// The gameplay-geometry harmony audit (#1692), for review.
mod harmony;

/// Two-handed holds on the skeleton (#1718 slice 2): the off hand on the haft and no arm through
/// the trunk, through every two-handed clip, each item held with both hands' grips.
#[cfg(test)]
mod two_handed {
    use super::*;
    use mmorpg_presentation::units::imported::{Hand, Held, Mask};

    /// Distance between segments `a`–`b` and `c`–`d` (sampled along the first).
    fn segments(a: [f32; 3], b: [f32; 3], c: [f32; 3], d: [f32; 3]) -> f32 {
        (0..=16)
            .map(|step| {
                let t = step as f32 / 16.;
                let p = std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t);
                segment_distance(p, c, d)
            })
            .fold(f32::MAX, f32::min)
    }

    /// For each two-handed loadout and clip frame: how far the off hand's grip is from the item's
    /// off-hand point (cm), and how deep the deepest arm segment's axis reaches into a trunk
    /// capsule (cm, 0 outside), with and without the fit.
    fn measure(fit: bool) -> Vec<(String, f32, f32, f32)> {
        let character = &asset(Kind::Ranger).model;
        let rest = Frame {
            p: [0.; 3],
            q: [0., 0., 0., 1.],
        };
        let to_body = figure_frame(character, rest, PLAYER_HEIGHT_METRES, [0.; 3], 0);
        let cm = PLAYER_HEIGHT_METRES as f32 * 100. / 1_000.;
        let mut rows = Vec::new();
        for loadout in [
            Loadout::GreatAxe,
            Loadout::Maul,
            Loadout::Greatsword,
            Loadout::Spear,
        ] {
            let hold = hold(loadout).expect("a two-handed hold");
            let prefixes: &[&str] = if loadout == Loadout::Spear {
                &["Spear_"]
            } else {
                &["TwoHand_"]
            };
            let mut clips: Vec<(String, f32)> = character
                .clip_durations()
                .filter(|(clip, _)| prefixes.iter().any(|prefix| clip.starts_with(prefix)))
                .collect();
            clips.sort_by(|a, b| a.0.cmp(&b.0));
            for (clip, duration) in clips {
                let clip: &'static str = Box::leak(clip.into_boxed_str());
                let (mut grip_off, mut deepest, mut which, mut over) = (0f32, 0f32, 0usize, 0f32);
                for step in 0..=12u8 {
                    let time = duration * f32::from(step) / 12.;
                    let mut pose = vec![Layer::single(clip, time)];
                    for hand in Hand::BOTH {
                        pose.push(Layer {
                            clip: Held::Staff.grip(hand),
                            time: 0.,
                            weight: 1.,
                            mask: Mask::Fingers(hand),
                        });
                    }
                    let hold = fit.then_some(&hold);
                    let globals = character.globals_holding(&pose, hold);
                    let node = |name: &str| character.node(name).expect("a Ranger joint");
                    let origin = |m: &M4| to_body([m[12], m[13], m[14]]);
                    let main = mul(&globals[node("hand_r")], &hold_of(loadout).1);
                    let target = mul(&main, &trs(hold_of(loadout).2, [0., 0., 0., 1.], [1.; 3]));
                    let grip = mul(&globals[node("hand_l")], &hold_of(loadout).3);
                    let (g, t) = (origin(&grip), origin(&target));
                    let on_haft = segment_distance(g, origin(&main), t) * cm;
                    let off = if fit {
                        on_haft
                    } else {
                        (0..3).map(|i| (g[i] - t[i]).powi(2)).sum::<f32>().sqrt() * cm
                    };
                    grip_off = grip_off.max(off);
                    over = over.max(limit_excess(character, &globals));
                    let volumes = skeleton_by(Kind::Ranger, character, &pose, hold, &to_body);
                    let trunk = &volumes[..2];
                    for arm in [5, 6, 9, 10] {
                        let [a, b] = volumes[arm].ends.map(|end| end.map(|v| v as f32));
                        for capsule in trunk {
                            let [c, d] = capsule.ends.map(|end| end.map(|v| v as f32));
                            let depth = capsule.radius as f32 - segments(a, b, c, d);
                            if depth * cm > deepest {
                                (deepest, which) = (depth * cm, arm);
                            }
                        }
                    }
                }
                rows.push((
                    format!("{loadout:?} {clip} [{which}]"),
                    grip_off,
                    deepest,
                    over,
                ));
            }
        }
        rows
    }

    /// How far the pose `globals` turns any measured joint past its limit (#1718), degrees: the
    /// info check of the skeleton's joint limits.
    fn limit_excess(character: &Model, globals: &[M4]) -> f32 {
        use mmorpg_core::hurt::{BodyPlan, body::skeleton};
        use mmorpg_presentation::units::grip::excess;
        use mmorpg_presentation::units::kit::qm;
        let limits = skeleton(BodyPlan::Humanoid).map_or(&[][..], |skeleton| skeleton.limits);
        limits
            .iter()
            .filter_map(|limit| {
                let node = character.node(limit.bone)?;
                let parent = character.parents[node]?;
                let q = frame_of(&globals[parent]).q;
                let local = qm([-q[0], -q[1], -q[2], q[3]], frame_of(&globals[node]).q);
                Some(excess(limit, local).to_degrees() as f32)
            })
            .fold(0., f32::max)
    }

    fn hold_of(loadout: Loadout) -> (&'static str, M4, [f32; 3], M4) {
        let Some(Hold::TwoHanded {
            joint,
            socket,
            point,
            offhand,
        }) = hold(loadout)
        else {
            panic!("{loadout:?} holds no two-handed item");
        };
        (joint, socket, point, offhand)
    }

    fn hold(loadout: Loadout) -> Option<Hold> {
        super::super::Equipment::loadout(loadout).hold()
    }

    /// The off hand holds the haft within 3 cm through the two-handed stances and strikes the
    /// zone plays (#1718), where the clips alone held it up to 32 cm off.
    #[test]
    fn two_handed_holds_keep_the_off_hand_on_the_haft() {
        const HELD: [&str; 9] = [
            "TwoHand_Idle_Loop",
            "TwoHand_Guard_Loop",
            "TwoHand_Run_Loop",
            "TwoHand_Swing_A",
            "TwoHand_Swing_B",
            "TwoHand_Swing_C",
            "Spear_Idle_Loop",
            "Spear_Guard_Loop",
            "Spear_Thrust_A",
        ];
        for (name, off, ..) in measure(true) {
            if HELD.iter().any(|clip| name.contains(&format!(" {clip} "))) {
                assert!(
                    off <= 3.,
                    "{name}: the off hand is {off:.1} cm off the haft"
                );
            }
        }
    }
    /// The clips' own right arm against the trunk (#1718, for asset-tooling #988): per two-handed
    /// clip, how deep the right upper arm's and forearm's axes reach into the skeleton's trunk
    /// capsules (cm) and at which share of the clip, unfitted.
    #[test]
    #[ignore = "a review print"]
    fn print_right_arm_crossings() {
        use mmorpg_presentation::units::imported::{Hand, Held, Mask};
        let character = &asset(Kind::Ranger).model;
        let rest = Frame {
            p: [0.; 3],
            q: [0., 0., 0., 1.],
        };
        let to_body = figure_frame(character, rest, PLAYER_HEIGHT_METRES, [0.; 3], 0);
        let cm = PLAYER_HEIGHT_METRES as f32 * 100. / 1_000.;
        let mut clips: Vec<(String, f32)> = character
            .clip_durations()
            .filter(|(clip, _)| clip.starts_with("TwoHand_") || clip.starts_with("Spear_"))
            .collect();
        clips.sort_by(|a, b| a.0.cmp(&b.0));
        for (clip, duration) in clips {
            let clip: &'static str = Box::leak(clip.into_boxed_str());
            let mut worst = (0f32, 0f32, "");
            for step in 0..=24u8 {
                let time = duration * f32::from(step) / 24.;
                let mut pose = vec![Layer::single(clip, time)];
                for hand in Hand::BOTH {
                    pose.push(Layer {
                        clip: Held::Staff.grip(hand),
                        time: 0.,
                        weight: 1.,
                        mask: Mask::Fingers(hand),
                    });
                }
                let volumes = skeleton_by(Kind::Ranger, character, &pose, None, &to_body);
                for (arm, name) in [(9, "upper arm"), (10, "forearm")] {
                    let [a, b] = volumes[arm].ends.map(|end| end.map(|v| v as f32));
                    for capsule in &volumes[..2] {
                        let [c, d] = capsule.ends.map(|end| end.map(|v| v as f32));
                        let depth = (capsule.radius as f32 - segments(a, b, c, d)) * cm;
                        if depth > worst.0 {
                            worst = (depth, f32::from(step) / 24., name);
                        }
                    }
                }
            }
            println!(
                "{clip:<28} right {} {:.1} cm into the trunk at {:.0} % of the clip",
                worst.2,
                worst.0,
                worst.1 * 100.
            );
        }
    }

    #[test]
    #[ignore = "a review print"]
    fn print_two_handed_holds() {
        for (
            (name, before_off, before_deep, before_over),
            (_, after_off, after_deep, after_over),
        ) in measure(false).into_iter().zip(measure(true))
        {
            println!(
                "{name:<40} grip off {before_off:5.1} -> {after_off:5.1} cm, arm into trunk {before_deep:5.1} -> {after_deep:5.1} cm, past a joint limit {before_over:4.0} -> {after_over:4.0}°"
            );
        }
    }
}

/// Items on the body's surface (#1718 slice 2b): every back, hip and belt item of every loadout
/// rests on the skeleton's surface on the Ranger figure, and the tome resting on the Arcanist's
/// left hand stays out of the body through the stances the zone plays with it.
#[cfg(test)]
mod surface_items {
    use super::*;
    use mmorpg_presentation::units::imported::{Hand, Held, Mask};
    use mmorpg_presentation::units::surface;

    /// `points` (an item's own frame) placed by `matrix` on `joint` in the pose `globals`.
    fn placed(globals: &[M4], node: usize, matrix: &M4, points: &[[f32; 3]]) -> Vec<[f64; 3]> {
        let m = mul(&globals[node], matrix);
        points
            .iter()
            .map(|p| {
                std::array::from_fn(|r| {
                    f64::from(m[r] * p[0] + m[4 + r] * p[1] + m[8 + r] * p[2] + m[12 + r])
                })
            })
            .collect()
    }

    /// How far each loadout's back, hip and belt items stand off the body they touch (cm,
    /// negative into it) before and after seating, on the Ranger figure and the Warden dressed
    /// in his class outfit: along the body's outward normal at the item, against the body's own
    /// vertices in line with it (`surface::contact_shift`), else against the skeleton's surface.
    fn seats() -> Vec<(String, f64, f64)> {
        use mmorpg_presentation::units::{appearance::PlayerLook, garments::items::Wearer};
        let warden = super::super::garments::dressed(
            Wearer::Class(Some(PlayerClass::Warden)),
            [None; 4],
            None,
            PlayerLook::resolve(mmorpg_core::Sex::Male, None),
        )
        .expect("the Warden's look (scripts/fetch-bundles.sh)")
        .model;
        let mut rows = Vec::new();
        for (figure, character) in [("Ranger", &asset(Kind::Ranger).model), ("Warden", warden)] {
            let rest = character.globals(&[]);
            let body = character.surface_of(&rest).expect("a body");
            let contact = &character.rest_body().expect("a rest body").points;
            let seating = surface::Seating {
                body: &body,
                contact,
                diagonal: None,
            };
            for &loadout in Loadout::VARIANTS {
                let equipment = super::super::Equipment::loadout(loadout);
                for (index, (model, joint, matrix)) in equipment.items.iter().enumerate() {
                    let points = model.rest_points(SEAT_POINTS);
                    let mut places = Vec::new();
                    if equipment.surface.get(index).copied().unwrap_or(false) {
                        places.push((false, *joint, *matrix));
                    }
                    if let Some(Some((stowed, at))) = equipment.stowed.get(index) {
                        places.push((true, *stowed, *at));
                    }
                    for (stowed, joint, matrix) in places {
                        let node = character.node(joint).expect("a socket joint");
                        let before = surface::touch(
                            &placed(&rest, node, &matrix.elements, &points),
                            &seating,
                            None,
                        );
                        let seated = equipment.seated(character, index, stowed, joint, &matrix);
                        // An item across the back touches behind its grip.
                        let item: Vec<[f64; 3]> = points.iter().map(|p| p.map(f64::from)).collect();
                        let grip =
                            (stowed && joint == "spine_03" && surface::long_and_narrow(&item))
                                .then(|| placed(&rest, node, &seated.elements, &[[0.; 3]])[0]);
                        let after = surface::touch(
                            &placed(&rest, node, &seated.elements, &points),
                            &seating,
                            grip,
                        );
                        let place = if stowed { "stowed" } else { "worn" };
                        rows.push((
                            format!("{figure} {loadout:?} item {index} {place} on {joint}"),
                            before * 100.,
                            after * 100.,
                        ));
                    }
                }
            }
        }
        rows
    }

    /// Every back, hip and belt item touches the body (#1718 slice 2b): its contact within 1 cm.
    #[test]
    fn back_hip_and_belt_items_rest_on_the_body() {
        for (name, before, after) in seats() {
            assert!(
                after.abs() < 1.,
                "{name}: {after:.1} cm off the body after seating ({before:.1} cm before)"
            );
        }
    }

    /// The deepest any tome vertex lies in the body (cm, negative inside) over the Arcanist's
    /// stance clips, without and with its hand kept clear.
    fn tome_depths() -> Vec<(&'static str, f64, f64)> {
        use mmorpg_presentation::units::{appearance::PlayerLook, garments::items::Wearer};
        // The Arcanist in his robe, as the clients dress him.
        let character = super::super::garments::dressed(
            Wearer::Class(Some(PlayerClass::Arcanist)),
            [None; 4],
            None,
            PlayerLook::resolve(mmorpg_core::Sex::Male, None),
        )
        .expect("the Arcanist's look (scripts/fetch-bundles.sh)")
        .model;
        let equipment = super::super::Equipment::loadout(Loadout::CrystalStaffAndTome);
        let hold = equipment.hold().expect("the tome's hold");
        let Hold::Clear { socket, points } = hold else {
            panic!("the tome is no two-handed item");
        };
        let hand = character.node("hand_l").expect("a left hand");
        ["Idle_Loop", "Jog_Fwd_Loop", "Walk_Fwd_Loop"]
            .into_iter()
            .filter(|clip| character.clips.contains_key(clip))
            .map(|clip| {
                let duration = character.clips[clip].duration;
                let deepest = |kept: bool| {
                    (0..=24u8)
                        .map(|step| {
                            let time = duration * f32::from(step) / 24.;
                            let pose = [
                                Layer::single(clip, time),
                                Layer {
                                    clip: Held::Book.grip(Hand::Left),
                                    time: 0.,
                                    weight: 1.,
                                    mask: Mask::Fingers(Hand::Left),
                                },
                            ];
                            let globals = character.globals_holding(&pose, kept.then_some(&hold));
                            let body = character.surface_of(&globals).expect("a body");
                            surface::gap(&placed(&globals, hand, &socket, points), &body)
                        })
                        .fold(f64::MAX, f64::min)
                        * 100.
                };
                (clip, deepest(false), deepest(true))
            })
            .collect()
    }

    #[test]
    fn the_tome_on_a_relaxed_hand_stays_out_of_the_body() {
        for (clip, before, after) in tome_depths() {
            println!("tome in {clip}: {before:.1} -> {after:.1} cm off the body");
            assert!(
                after > -0.5,
                "{clip}: the tome lies {after:.1} cm in the body"
            );
        }
    }

    #[test]
    #[ignore = "a review print"]
    fn print_surface_items() {
        for (name, before, after) in seats() {
            println!("{name:<48} {before:6.1} -> {after:5.1} cm");
        }
        for (clip, before, after) in tome_depths() {
            println!("tome in {clip:<16} {before:6.1} -> {after:5.1} cm");
        }
    }
}
