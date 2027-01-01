//! Draws the lasting spell visuals ([`super::Effects`]): channels, wards, conditions, telegraphs
//! and the marks round a unit's feet, as particles, light and glowing shapes on a
//! [`Stage`](super::super::spell_fx::Stage).
use super::{
    Anchor, CONDITION_END_SECONDS, Condition, Effect, Effects, GuardState, Visual, facing,
    lane_height, part_colour, pitch_units, slash_draw,
};
use crate::{
    Draw,
    geometry::V,
    spell_particles::Kind,
    units::{
        effect_mesh::{scatter, show},
        kit::*,
        kit_effects::{self, Instance},
        spell_fx::{Area, School, Stage, between, due, quake, tick},
        sword,
    },
};
use mmorpg_core::{AbilityEffect, AbilityId, EntityRef};
use std::{
    collections::BTreeMap,
    f64::consts::{PI, TAU},
};

/// Call Companion's leaf green marks the quarry; a hit minion pulses red.
const QUARRY: [f32; 3] = [0.5, 1.5, 0.3];
const THREATENED: [f32; 3] = [2.4, 0.3, 0.16];
/// The zone's guard coverage is centred 30° toward the shield (left) side of the facing.
const GUARD_SIDE: f64 = PI / 6.;
/// A beam's reach without a victim, metres (the zone's 20 m).
const BEAM_METRES: f64 = 20.;

/// `metres` round `at` on the ground plane, toward `angle`.
fn toward(at: V, angle: f64, metres: f64) -> V {
    [
        at[0] + angle.sin() * metres,
        at[1],
        at[2] + angle.cos() * metres,
    ]
}

impl Effects {
    /// Draws every live effect at `now` on `stage` and returns the blades' trails and the
    /// sandbox's kept marks. The bundles' roots and ice go to `kit` while the client draws them.
    /// Under reduced motion only the telegraphs, blocks and contacts show.
    pub fn paint(
        &mut self,
        stage: &mut Stage,
        r: &mut Resources,
        now: f64,
        anchors: &BTreeMap<EntityRef, Anchor>,
        mut kit: Option<&mut Vec<Instance>>,
    ) -> Vec<Draw> {
        self.casts
            .retain(|_, cast| cast.projected || now - cast.start < cast.duration);
        let casts = &self.casts;
        self.effects.retain(|e| match e.duration {
            Some(d) => now - e.start < d,
            None => {
                casts.get(&e.source).is_some_and(|c| c.ability == e.ability)
                    || matches!(e.visual, Visual::Bubble | Visual::Guard { .. })
            }
        });
        let mut trails = Vec::new();
        for index in 0..self.effects.len() {
            let e = &self.effects[index];
            let still = matches!(
                e.visual,
                Visual::Danger { .. } | Visual::Block { .. } | Visual::Contact { .. }
            );
            if !stage.moving && !still {
                continue;
            }
            let age = (now - e.start).max(0.);
            let live = Live {
                e,
                age,
                before: e.seen.unwrap_or(0.),
                first: e.seen.is_none(),
                t: e.duration.map_or(0., |d| (age / d).clamp(0., 1.)),
                source: anchors.get(&e.source),
                target: e.target.and_then(|t| anchors.get(&t)),
            };
            match e.visual {
                Visual::Sweep { aim, hit } => {
                    // A timed swing draws its own trail as its blade passes (#679, #1802).
                    let timed = self
                        .timed
                        .get(&e.source)
                        .is_some_and(|&until| e.start <= until);
                    if let Some(s) = live.source.filter(|_| !timed) {
                        let trace = sword::striking(aim);
                        let placed = sword::placed(
                            &trace,
                            s.feet,
                            facing(s.yaw),
                            mmorpg_core::DIRECTED_PITCH,
                        );
                        #[allow(clippy::cast_possible_truncation)]
                        let opacity = (0.6 * (1. - live.t)) as f32;
                        trails.push(slash_draw(
                            &format!("fx-{}", e.id),
                            sword::ribbon(&placed, 0..usize::MAX),
                            if hit { 0xffd36b } else { 0x9fb4c8 },
                            opacity,
                        ));
                    }
                }
                Visual::Slash {
                    family,
                    variant,
                    contact,
                    aim,
                } => {
                    if let Some(s) = live.source {
                        let trace = mmorpg_core::trace::strike_trace(family, variant);
                        trails.extend(sword::trail(
                            &format!("fx-{}", e.id),
                            &trace,
                            (
                                s.feet,
                                facing(s.yaw),
                                aim.unwrap_or_else(|| pitch_units(s.strike_pitch.unwrap_or(0.))),
                            ),
                            e.start + contact,
                            now,
                            0xe6efff,
                        ));
                    }
                }
                _ => live.draw(stage, now, anchors, kit.as_deref_mut()),
            }
            self.effects[index].seen = Some(age);
        }
        // The sandbox keeps every landed blow's contact on its target (#1817): a dot in its struck
        // part's colour and a short line along the cut.
        for (index, kept) in self.kept.iter().enumerate() {
            let Some(d) = anchors.get(&kept.target) else {
                continue;
            };
            let point = kept.landed.shown([d.feet[0], d.centre, d.feet[2]]);
            let along = sword::between([0., 0., 1.], kept.landed.cut());
            let colour = part_colour(kept.part);
            for (suffix, shape, q) in [
                ("dot", Primitive::Ball(0.06), IQ),
                ("cut", Primitive::Box([0.025, 0.025, 0.36]), along),
            ] {
                let mut draw = r.primitive(
                    format!("fx-hit-{index}-{suffix}"),
                    shape,
                    colour,
                    Frame { p: point, q },
                );
                draw.material.unlit = true;
                trails.push(draw);
            }
        }
        trails
    }
}

/// One effect this frame.
struct Live<'a> {
    e: &'a Effect,
    age: f64,
    /// Its age when it was drawn last.
    before: f64,
    first: bool,
    /// The share of its time gone, 0 for one without an end.
    t: f64,
    source: Option<&'a Anchor>,
    target: Option<&'a Anchor>,
}

impl Live<'_> {
    fn due(&self, per_second: f64) -> u32 {
        due(per_second, self.before, self.age)
    }

    fn salt(&self) -> u64 {
        self.e.id.wrapping_mul(0x9E37) ^ tick(self.age)
    }

    #[allow(clippy::too_many_lines)]
    fn draw(
        &self,
        stage: &mut Stage,
        now: f64,
        anchors: &BTreeMap<EntityRef, Anchor>,
        kit: Option<&mut Vec<Instance>>,
    ) {
        let &Self {
            e,
            age,
            first,
            t,
            source,
            target,
            ..
        } = self;
        let salt = self.salt();
        let school = School::of(AbilityId::new(e.ability));
        let faded = 1. - t;
        match e.visual {
            Visual::Thrown => {
                if let (Some(s), Some(d)) = (source, target) {
                    let (from, to) = (s.spell(), [d.feet[0], d.centre, d.feet[2]]);
                    let at = |t: f64| {
                        let p = between(from, to, t);
                        [p[0], p[1] + (PI * t).sin() * 0.5, p[2]]
                    };
                    if e.ability == mmorpg_core::ability::ids::GRAPPLING_HOOK.get() {
                        // The line pays out to the hook, then stays taut while it pulls.
                        let head = between(from, to, (t * 2.5).min(1.));
                        let line = |width, alpha| {
                            [0., 0.25, 0.5, 0.75, 1.].map(|k| {
                                (
                                    between(from, head, k),
                                    width,
                                    show([0.32, 0.25, 0.16], alpha),
                                )
                            })
                        };
                        stage.paint.streak(&line(0.07, 1.));
                        if first {
                            stage.emit(Kind::HitDust, 2, from);
                        }
                    } else {
                        let before = at((self.before / e.duration.unwrap_or(1.)).min(1.));
                        stage.missile(school, before, at(t), now, salt);
                    }
                }
            }
            Visual::Swing => {
                if let Some(s) = source {
                    let lead = s.yaw + 1.4 - 2.8 * (1. - faded.powi(2));
                    let tint = if school == School::Poison {
                        [0.7, 1.7, 0.4]
                    } else {
                        [1.6, 1.5, 1.4]
                    };
                    let centre = [s.feet[0], s.centre + 0.25, s.feet[2]];
                    stage.paint.crescent(
                        centre,
                        (0.55, 1.75),
                        (lead + 1.5, lead),
                        -0.3,
                        show(tint, 0.75 * faded),
                    );
                }
            }
            Visual::Bubble => {
                if let Some(s) = source {
                    self.ward(stage, s, school, now);
                }
            }
            Visual::Shards => {
                if let Some(ground) = e.ground {
                    self.blizzard(stage, ground);
                }
            }
            Visual::Beam => {
                if let Some(s) = source {
                    self.beam(stage, s, school, anchors);
                }
            }
            Visual::Chain => {
                if let Some(s) = source {
                    let mut from = s.spell();
                    let strength = faded.powf(0.6);
                    for (link, victim) in e.chain.iter().enumerate() {
                        let Some(v) = anchors.get(victim) else {
                            continue;
                        };
                        let to = [v.feet[0], v.centre + 0.15, v.feet[2]];
                        #[allow(clippy::cast_precision_loss)]
                        let since = age - link as f64 * 0.06;
                        // Each leap follows the last.
                        if since < 0. {
                            break;
                        }
                        stage.bolt(from, to, age, strength, e.id << 4 | link as u64);
                        stage.emit(Kind::Arc, self.due(26.), to);
                        stage.emit(Kind::ArcSpark, self.due(60.), to);
                        if first {
                            stage.along(Kind::Arc, 4, from, to, salt ^ link as u64);
                        }
                        stage.light(School::Storm, to, 3_200. * strength, 9.);
                        from = to;
                    }
                }
            }
            Visual::Drain => {
                if let (Some(s), Some(v)) = (source, target) {
                    let from = [v.feet[0], v.centre + 0.1, v.feet[2]];
                    let to = s.spell();
                    // Green motes stream home along a dark thread.
                    let away = [to[0] - from[0], to[1] - from[1], to[2] - from[2]];
                    let length = away.iter().map(|k| k * k).sum::<f64>().sqrt().max(0.1);
                    let yaw = away[0].atan2(away[2]);
                    let pitch = (away[1] / length).asin();
                    let q = qm(qa(1, yaw), qa(0, -pitch));
                    stage.emit_in(
                        Kind::SoulMote,
                        self.due(70.),
                        Frame { p: from, q },
                        [1., 1., length],
                    );
                    let thread = |width: f64, wild: f64, colour| {
                        (0..=12)
                            .map(|step| {
                                let k = f64::from(step) / 12.;
                                let sway = (k * 9. - age * 7. + wild).sin() * 0.14 * (PI * k).sin();
                                let p = between(from, to, k);
                                (
                                    [
                                        p[0] + sway * yaw.cos(),
                                        p[1] + sway * 0.7,
                                        p[2] - sway * yaw.sin(),
                                    ],
                                    width,
                                    colour,
                                )
                            })
                            .collect::<Vec<_>>()
                    };
                    stage
                        .paint
                        .streak(&thread(0.4, 0., show([0.05, 0.02, 0.09], 0.55)));
                    stage
                        .paint
                        .streak(&thread(0.13, 0.6, show([0.3, 1.5, 0.25], 0.9)));
                    stage
                        .paint
                        .streak(&thread(0.1, 2.8, show([0.5, 0.14, 1.4], 0.8)));
                    stage.emit(Kind::ShadowSmoke, self.due(14.), from);
                    stage.light(School::Nature, between(from, to, 0.5), 700., 6.);
                }
            }
            Visual::Condition(condition) => {
                if let Some(v) = target {
                    self.condition(stage, v, condition, kit);
                }
            }
            Visual::Danger { footprint, burst } => {
                if let Some(s) = source {
                    let area = footprint.area(s.yaw);
                    let at = e.ground.unwrap_or(s.feet);
                    let site = stage.paint.site(at);
                    if burst {
                        resolve(stage, site, area, first, faded, e.id);
                    } else {
                        stage.danger(site, area, t, age);
                    }
                }
            }
            Visual::WindUp { strong } => {
                if let Some(s) = source {
                    // A glint on the beast and dust kicked up at its feet: larger and longer for a
                    // heavy attack or a charge.
                    let size = if strong { 1. } else { 0.6 };
                    let site = stage.paint.site(s.feet);
                    if first {
                        let at = [s.feet[0], s.centre + 0.35 * size, s.feet[2]];
                        stage.emit(Kind::WarnGlint, if strong { 2 } else { 1 }, at);
                        stage.around(
                            Kind::DustWisp,
                            if strong { 6 } else { 2 },
                            site,
                            0.4,
                            0.05,
                            1.,
                            salt,
                        );
                    }
                    let reach = (0.45 + 0.8 * t) * size;
                    stage.halo(site, reach, 0.25, show([2.4, 1.9, 1.1], 0.65 * faded));
                }
            }
            Visual::Winded => {
                if let Some(s) = source {
                    // Stars circle over its head while the punish window lasts.
                    let height = s.centre + (s.centre - s.feet[1]).max(0.3) + 0.25;
                    let count = self.due(40.);
                    for star in 0..3 {
                        let angle = age * 4.5 + f64::from(star) / 3. * TAU;
                        let at = toward([s.feet[0], height, s.feet[2]], angle, 0.36);
                        stage.emit(Kind::DizzyStar, count.min(1), at);
                    }
                    let hoop = age * 4.5;
                    stage.paint.hoop(
                        [s.feet[0], height, s.feet[2]],
                        [0.1, 1., 0.],
                        0.36,
                        (hoop - 4.5, hoop),
                        0.05,
                        show([1.8, 1.4, 0.4], 0.5),
                    );
                }
            }
            Visual::Quarry => {
                if let Some(v) = target {
                    // Four chevrons round the quarry's feet point in at it and turn slowly.
                    let left = e.duration.unwrap_or(age) - age;
                    let colour = show(QUARRY, 0.9 * (left / 0.5).clamp(0., 1.));
                    let site = stage.paint.site(v.feet);
                    for quarter in 0..4 {
                        let angle = f64::from(quarter) / 4. * TAU + age * 0.6;
                        chevron(stage, site, angle, 0.78, 0.2, colour);
                    }
                }
            }
            Visual::Threatened => {
                if let Some(s) = source {
                    let site = stage.paint.site(s.feet);
                    stage.halo(site, 0.55 + 0.3 * t, 0.22, show(THREATENED, 0.9 * faded));
                }
            }
            Visual::Reward { follow_up } => {
                if let Some(s) = source {
                    let site = stage.paint.site(s.feet);
                    if follow_up {
                        // A pale ring holds tight round the feet until the window closes.
                        let pulse = 0.5 + 0.25 * (age * 14.).sin();
                        stage.halo(site, 0.72, 0.16, show([1.5, 1.8, 2.2], pulse));
                    } else {
                        if first {
                            stage.around(Kind::DustWisp, 10, site, 0.45, 0.08, 2.2, salt);
                            stage.around(Kind::Clod, 6, site, 0.3, 0.05, 0.5, salt ^ 1);
                        }
                        stage.halo(site, 0.4 + 1.4 * t, 0.4, show([2., 1.5, 0.6], 0.6 * faded));
                    }
                }
            }
            // Where the blade met the body (#1817): a flash and a bright line along the cut.
            Visual::Contact { landed } => {
                if let Some(d) = target {
                    let point = landed.shown([d.feet[0], d.centre, d.feet[2]]);
                    let cut = landed.cut();
                    if first {
                        stage.emit(Kind::HitFlash, 1, point);
                    }
                    let reach = 0.18 + 0.5 * (1. - faded.powi(3));
                    let end = |side: f64| -> V {
                        std::array::from_fn(|k| point[k] + cut[k] * reach * side)
                    };
                    let colour = show([5., 4.4, 3.4], faded.powi(2));
                    stage.paint.streak(&[
                        (end(-0.5), 0.01, colour),
                        (point, 0.075 * faded, colour),
                        (end(1.), 0.01, colour),
                    ]);
                }
            }
            Visual::Guard { lane, state } => {
                if let Some(s) = source {
                    // The shield covers the front and the shield (left) side.
                    let (tint, alpha) = match state {
                        GuardState::Protecting => ([0.75, 1.1, 1.7], 0.55),
                        GuardState::Broken => ([1.9, 0.45, 0.25], 0.32),
                        GuardState::Suspended => ([0.5, 0.58, 0.66], 0.22),
                    };
                    let centre = [s.feet[0], s.feet[1] + lane_height(lane), s.feet[2]];
                    stage.paint.plate(
                        centre,
                        s.yaw + GUARD_SIDE,
                        0.62,
                        [0.42, 0.34],
                        show(tint, alpha),
                    );
                }
            }
            Visual::Block { lane, broken } => {
                if let (Some(s), Some(d)) = (source, target) {
                    let angle = (d.feet[0] - s.feet[0]).atan2(d.feet[2] - s.feet[2]);
                    let centre = [s.feet[0], s.feet[1] + lane_height(lane), s.feet[2]];
                    if first {
                        let at = toward(centre, angle, 0.62);
                        stage.emit_in(
                            Kind::MetalSpark,
                            if broken { 34 } else { 20 },
                            Frame {
                                p: at,
                                q: qa(1, angle),
                            },
                            [1.; 3],
                        );
                        stage.emit(Kind::HitFlash, if broken { 2 } else { 1 }, at);
                    }
                    // A block rings outward; a broken guard flares red and drops away.
                    let sunk = if broken { 0.5 * t * t } else { 0. };
                    let tint = if broken {
                        [3., 0.6, 0.3]
                    } else {
                        [1.9, 2.3, 2.9]
                    };
                    stage.paint.plate(
                        [centre[0], centre[1] - sunk, centre[2]],
                        angle,
                        0.64,
                        [0.36 + 0.3 * t, 0.32 + 0.25 * t],
                        show(tint, 0.85 * faded.powi(2)),
                    );
                }
            }
            Visual::Sweep { .. } | Visual::Slash { .. } => {}
        }
    }

    /// A ward round its bearer, in its school's own shape, from its first gathering to its end.
    fn ward(&self, stage: &mut Stage, s: &Anchor, school: School, now: f64) {
        let age = self.age;
        let site = stage.paint.site(s.feet);
        let middle = [s.feet[0], s.centre, s.feet[2]];
        let open = 1. - (1. - (age / 0.4).clamp(0., 1.)).powi(3);
        let breath = 0.85 + 0.15 * (now * 2.4).sin();
        let salt = self.salt();
        match school {
            School::Holy => {
                // Six shafts of light stand round the bearer and turn slowly; glints ride up them.
                for shaft in 0..6 {
                    let angle = age * 0.7 + f64::from(shaft) / 6. * TAU;
                    let foot = toward(site.at, angle, 0.85 * open);
                    stage
                        .paint
                        .shaft(foot, 0.32, 2.3 * open, show([2.8, 2.1, 0.8], 0.5 * breath));
                }
                stage.halo(site, 0.95 * open, 0.35, school.glow(2.4, 0.75 * breath));
                stage.around(Kind::HolyMote, self.due(9.), site, 0.8, 0.2, 0.7, salt);
                stage.around(
                    Kind::HolyStar,
                    self.due(2.5),
                    site,
                    0.75,
                    1.5,
                    0.3,
                    salt ^ 1,
                );
            }
            School::Bone => {
                // Bones circle at two heights, each leaving a pale wake.
                for bone in 0..7 {
                    let direction = if bone % 2 == 0 { 1. } else { -1. };
                    let angle = age * 3.1 * direction + f64::from(bone) / 7. * TAU;
                    let lift = middle[1] - 0.35
                        + 0.22 * f64::from(bone % 4)
                        + 0.05 * (age * 3. + f64::from(bone)).sin();
                    let at = toward([middle[0], lift, middle[2]], angle, 0.82 * open);
                    // Turned along its way round, so the splinter lies along its circle.
                    let q = qa(1, angle + direction * PI / 2.);
                    if self.due(34.) > 0 {
                        stage.emit_in(Kind::BoneChip, 1, Frame { p: at, q }, [0.6, 0.4, 1.]);
                    }
                    stage.paint.hoop(
                        [middle[0], lift, middle[2]],
                        [0., 1., 0.],
                        0.82 * open,
                        wake(angle, direction, 0.9),
                        0.16,
                        show([0.8, 0.72, 0.55], 0.45),
                    );
                }
                stage.halo(site, 0.85 * open, 0.25, show([0.8, 0.7, 0.5], 0.4));
                stage.around(Kind::DustWisp, self.due(3.), site, 0.7, 0.1, 1., salt);
            }
            School::Nature => {
                // Bands of bark-brown and leaf-green wind round the body, and leaves with them.
                for band in 0..4 {
                    let direction = if band % 2 == 0 { 1. } else { -1. };
                    let angle = age * 1.6 * direction + f64::from(band) * 1.7;
                    let lift = s.feet[1] + 0.3 + 0.42 * f64::from(band);
                    let tint = if band % 2 == 0 {
                        show([0.42, 0.24, 0.1], 0.9)
                    } else {
                        show([0.5, 1.5, 0.25], 0.75 * breath)
                    };
                    let tilt = [0.25 * direction, 1., 0.18];
                    stage.paint.hoop(
                        [middle[0], lift, middle[2]],
                        tilt,
                        0.62 * open,
                        wake(angle, direction, 3.6),
                        0.36,
                        tint,
                    );
                }
                stage.around(Kind::Leaf, self.due(18.), site, 0.65, 0.9, 0.5, salt);
                stage.around(
                    Kind::NatureMote,
                    self.due(6.),
                    site,
                    0.6,
                    0.4,
                    0.6,
                    salt ^ 1,
                );
                stage.halo(site, 0.75 * open, 0.3, school.glow(1.4, 0.55 * breath));
            }
            _ => {
                // Four violet hoops spin about a hollow globe, glints where they cross.
                for hoop in 0..4 {
                    let lean = f64::from(hoop) / 4. * TAU;
                    let tilt = [lean.sin() * 0.85, 1., lean.cos() * 0.85];
                    let angle = age * (2.3 + 0.5 * f64::from(hoop)) + lean;
                    stage.paint.hoop(
                        middle,
                        tilt,
                        1.08 * open,
                        (angle - 4.2, angle),
                        0.17,
                        school.glow(3.2, 0.95 * breath),
                    );
                    stage.paint.hoop(
                        middle,
                        tilt,
                        1.05 * open,
                        (angle - 3., angle),
                        0.9,
                        school.glow(1.2, 0.36 * breath),
                    );
                }
                stage.halo(site, 1. * open, 0.4, school.glow(2., 0.6 * breath));
                stage.around(Kind::ArcaneMote, self.due(12.), site, 0.95, 0.9, 0.5, salt);
                stage.around(Kind::ArcaneStar, self.due(2.), site, 1., 1.2, 0.2, salt ^ 1);
            }
        }
        stage.light(school, middle, 650. * open * breath, 5.);
    }

    /// Icicles and driven snow over the zone's circle, fog on its ground, for as long as the
    /// channel holds.
    fn blizzard(&self, stage: &mut Stage, ground: V) {
        let radius =
            match mmorpg_core::ability_by_id(AbilityId::new(self.e.ability)).map(|a| a.effect) {
                Some(AbilityEffect::Blizzard { radius, .. }) => f64::from(radius) / 100.,
                _ => 6.,
            };
        let site = stage.paint.site(ground);
        let salt = self.salt();
        let open = (self.age / 0.5).clamp(0., 1.);
        stage.within(
            Kind::Icicle,
            self.due(58. * open),
            site,
            radius * 0.96,
            6.4,
            salt,
        );
        // Where they strike a moment later.
        stage.within(
            Kind::IceShard,
            self.due(46. * open),
            site,
            radius * 0.96,
            0.08,
            salt ^ 1,
        );
        stage.within(Kind::FrostGlint, self.due(16.), site, radius, 0.2, salt ^ 2);
        stage.within(
            Kind::FrostMist,
            self.due(26.),
            site,
            radius * 0.95,
            0.35,
            salt ^ 3,
        );
        for flurry in 0..self.due(60.) {
            let angle = scatter(u64::from(flurry), salt ^ 5) * TAU;
            let reach = scatter(u64::from(flurry), salt ^ 6).sqrt() * radius;
            let at = toward([site.at[0], site.at[1] + 3.2, site.at[2]], angle, reach);
            stage.emit(Kind::Snow, 4, at);
        }
        let rime = show([0.68, 0.86, 1.], 0.5 * open);
        stage.paint.stain(
            site,
            radius * 1.04,
            show([0.55, 0.78, 0.98], 0.38 * open),
            rime,
            self.e.id,
            0.,
        );
        // Its edge, so an ally and an enemy see how far it reaches.
        stage.halo(site, radius, 0.3, School::Frost.glow(2., 0.7 * open));
        let points = Area::Ring { radius }.edge(site.at, 0.4);
        stage
            .paint
            .curtain(site, &points, 0.35, School::Frost.glow(1.6, 0.35 * open));
        stage.light(
            School::Frost,
            [ground[0], ground[1] + 2.5, ground[2]],
            1_800. * open,
            radius * 2.,
        );
    }

    fn beam(
        &self,
        stage: &mut Stage,
        s: &Anchor,
        school: School,
        anchors: &BTreeMap<EntityRef, Anchor>,
    ) {
        let from = s.spell();
        let struck = self.e.chain.first().and_then(|v| anchors.get(v));
        let length = struck.map_or(BEAM_METRES, |v| {
            (v.feet[0] - from[0]).hypot(v.feet[2] - from[2])
        });
        let to = toward(from, s.yaw, length);
        let salt = self.salt();
        let open = (self.age / 0.12).clamp(0., 1.);
        if school == School::Storm {
            stage.bolt(from, to, self.age, open, self.e.id);
            stage.bolt(from, to, self.age + 7.3, 0.6 * open, self.e.id ^ 0x55);
            stage.along(Kind::Arc, self.due(20.), from, to, salt);
            stage.emit(Kind::ArcSpark, self.due(50.), to);
            stage.emit(Kind::Arc, self.due(8.), to);
        } else {
            let flicker = 0.9 + 0.1 * (self.age * 37.).sin();
            let line = |width: f64, colour| {
                (0..=10)
                    .map(|step| {
                        let k = f64::from(step) / 10.;
                        let swell = 1. + 0.18 * (k * 18. - self.age * 22.).sin();
                        (between(from, to, k), width * swell, colour)
                    })
                    .collect::<Vec<_>>()
            };
            stage
                .paint
                .streak(&line(0.85, show([1.8, 1.25, 0.4], 0.35 * open * flicker)));
            stage
                .paint
                .streak(&line(0.3, show([5., 3.9, 1.7], 0.9 * open * flicker)));
            stage.paint.streak(&line(0.1, show([9., 8., 6.], open)));
            stage.along(Kind::HolyMote, self.due(46.), from, to, salt);
            stage.along(Kind::HolyStar, self.due(7.), from, to, salt ^ 1);
            stage.emit(Kind::HolyStar, self.due(16.), to);
            stage.emit(Kind::HolyMote, self.due(30.), to);
        }
        stage.emit(school.mote(), self.due(24.), from);
        stage.light(school, to, 3_800. * open, 10.);
        stage.light(school, from, 1_800. * open, 7.);
    }

    /// A lasting condition: full when applied, it wanes toward the aura's end (#956), and its
    /// end fades or sinks once the zone lifts it.
    fn condition(
        &self,
        stage: &mut Stage,
        v: &Anchor,
        condition: Condition,
        kit: Option<&mut Vec<Instance>>,
    ) {
        let age = self.age;
        let held = self.e.duration.unwrap_or(age).max(0.001);
        let end = ((held - age) / CONDITION_END_SECONDS).clamp(0., 1.);
        let strength = (1. - 0.55 * (age / held).clamp(0., 1.)) * end;
        let open = (age / 0.35).clamp(0., 1.);
        let site = stage.paint.site(v.feet);
        let salt = self.salt();
        let id = self.e.id;
        // The bundle's vines or ice hold their loop, then play their end: a lift leaves exactly
        // its length, up to rounding.
        if condition.roots()
            && let Some(kit) = kit
        {
            let left = held - age;
            let ended = (left - CONDITION_END_SECONDS < 1e-9)
                .then_some((CONDITION_END_SECONDS - left).max(0.));
            kit.push(kit_effects::hold(
                id,
                condition == Condition::Frost,
                v.feet,
                v.yaw,
                age,
                ended,
            ));
        }
        match condition {
            Condition::Corruption => {
                // Black smoke with a violet glow climbs off the victim out of a dark pool.
                let body = [v.feet[0], v.centre - 0.2, v.feet[2]];
                for (kind, rate, reach) in [
                    (Kind::ShadowSmoke, 26., 0.34),
                    (Kind::ShadowGlow, 16., 0.36),
                    (Kind::ShadowMote, 9., 0.42),
                ] {
                    for one in 0..self.due(rate * strength) {
                        let angle = scatter(u64::from(one), salt ^ kind as u64) * TAU;
                        stage.emit(kind, 1, toward(body, angle, reach));
                    }
                }
                stage.paint.stain(
                    site,
                    0.95 * open,
                    show([0.012, 0.004, 0.024], 0.8 * strength),
                    show([0.12, 0.03, 0.28], 0.55 * strength),
                    id,
                    age * 0.5,
                );
                let start = age * 1.8;
                stage.paint.hoop(
                    [v.feet[0], v.centre - 0.1, v.feet[2]],
                    [0.3, 1., 0.2],
                    0.55,
                    (start - 2.6, start),
                    0.22,
                    show([1.1, 0.3, 2.8], 0.6 * strength),
                );
            }
            Condition::Poison => {
                // Drops run off the body into a sickly pool that fumes.
                let body = [v.feet[0], v.centre + 0.15, v.feet[2]];
                for one in 0..self.due(30. * strength) {
                    let angle = scatter(u64::from(one), salt) * TAU;
                    stage.emit_in(
                        Kind::PoisonDrop,
                        1,
                        Frame {
                            p: toward(body, angle, 0.28),
                            q: IQ,
                        },
                        [0.5; 3],
                    );
                }
                stage.within(
                    Kind::PoisonMist,
                    self.due(11. * strength),
                    site,
                    0.5,
                    0.25,
                    salt ^ 1,
                );
                stage.paint.stain(
                    site,
                    0.8 * open,
                    show([0.24, 0.5, 0.05], 0.75 * strength),
                    show([0.1, 0.25, 0.03], 0.65 * strength),
                    id,
                    0.,
                );
            }
            Condition::Roots => {
                if self.first {
                    stage.around(Kind::Clod, 14, site, 0.5, 0.05, 0.5, salt);
                    stage.around(Kind::DustWisp, 7, site, 0.5, 0.1, 1., salt ^ 1);
                }
                // Tendrils wind up the legs, and sink back as the hold breaks.
                for vine in 0..5_u32 {
                    let start = f64::from(vine) / 5. * TAU + scatter(u64::from(vine), id) * 0.8;
                    let height = (0.65 + 0.5 * scatter(u64::from(vine), id ^ 1)) * open * end;
                    let wood = if vine % 2 == 0 {
                        [0.075, 0.05, 0.022]
                    } else {
                        [0.06, 0.1, 0.025]
                    };
                    let points: Vec<_> = (0..=12)
                        .map(|step| {
                            let k = f64::from(step) / 12.;
                            let at = toward(v.feet, start + k * 3.4, 0.72 - 0.42 * k.sqrt());
                            let sway = 0.015 * (age * 5. + k * 6. + start).sin();
                            (
                                [at[0] + sway, at[1] + height * k, at[2]],
                                0.17 * (1.15 - k),
                                show(wood, 1.),
                            )
                        })
                        .collect();
                    stage.paint.streak(&points);
                }
                stage.around(Kind::Leaf, self.due(9.), site, 0.5, 0.7, 0.4, salt);
                stage.around(
                    Kind::NatureMote,
                    self.due(5.),
                    site,
                    0.55,
                    0.2,
                    0.7,
                    salt ^ 1,
                );
                stage.paint.stain(
                    site,
                    0.95 * open,
                    show([0.035, 0.026, 0.015], 0.8 * end),
                    show([0.06, 0.05, 0.025], 0.55 * end),
                    id,
                    0.,
                );
                stage.halo(
                    site,
                    0.75 * open,
                    0.25,
                    School::Nature.glow(1.2, 0.45 * strength),
                );
            }
            Condition::Frost => {
                if self.first {
                    stage.around(Kind::IceShard, 14, site, 0.35, 0.15, 0.5, salt);
                    stage.around(Kind::FrostPuff, 2, site, 0.3, 0.4, 0.6, salt ^ 1);
                }
                // It cracks off when it breaks.
                if end < 1. && self.before < held - CONDITION_END_SECONDS {
                    stage.around(Kind::IceShard, 20, site, 0.4, 0.35, 0.7, salt ^ 2);
                }
                stage.around(
                    Kind::FrostMist,
                    self.due(6. * end),
                    site,
                    0.45,
                    0.2,
                    0.5,
                    salt ^ 3,
                );
                stage.around(
                    Kind::FrostGlint,
                    self.due(5. * end),
                    site,
                    0.5,
                    0.4,
                    0.3,
                    salt ^ 4,
                );
                stage.paint.stain(
                    site,
                    1.05 * open,
                    show([0.5, 0.75, 0.95], 0.55 * end),
                    show([0.78, 0.92, 1.], 0.6 * end),
                    id,
                    0.,
                );
            }
        }
    }
}

/// The part of a circle behind something that goes round it at `angle` with `direction`, `long`
/// radians; [`super::super::effect_mesh::Painter::hoop`] measures its angle the other way round
/// from a yaw.
fn wake(angle: f64, direction: f64, long: f64) -> (f64, f64) {
    (angle - direction * long, angle)
}

/// A flat arrowhead on the ground at `reach` from the middle, pointing in.
fn chevron(
    stage: &mut Stage,
    site: crate::units::effect_mesh::Site,
    angle: f64,
    reach: f64,
    size: f64,
    colour: [f32; 4],
) {
    let place = |a: f64, r: f64| [site.at[0] + a.sin() * r, site.at[2] + a.cos() * r];
    let tip = place(angle, reach - size);
    for side in [-1., 1.] {
        let out = place(angle + side * size / reach, reach + size * 0.5);
        let inner = place(angle + side * size * 0.25 / reach, reach + size * 0.35);
        stage.paint.tooth(site, [tip, out, inner], colour);
    }
}

/// The blow lands: its whole ground jumps, and the warning burns out where it stood.
fn resolve(
    stage: &mut Stage,
    site: crate::units::effect_mesh::Site,
    area: Area,
    first: bool,
    left: f64,
    id: u64,
) {
    match area {
        Area::Ring { radius } => {
            if first {
                quake(stage, site, radius, id);
            }
            let hot = show([2.2, 0.7, 0.2], 0.5 * left.powi(2));
            stage.paint.disc(
                site,
                &[
                    (0., show([1.6, 0.6, 0.2], 0.25 * left)),
                    (radius, hot),
                    (radius, show([0., 0., 0.], 0.)),
                ],
            );
        }
        Area::Arc {
            yaw,
            range,
            half_angle,
        } => {
            if first {
                for step in 1..=3 {
                    let ahead = toward(site.at, yaw, range * f64::from(step) / 3.6);
                    let there = stage.paint.site(ahead);
                    quake(
                        stage,
                        there,
                        half_angle.sin() * range * f64::from(step) / 4.5,
                        id ^ step as u64,
                    );
                }
            }
            stage.paint.band(
                site,
                (yaw - half_angle, yaw + half_angle),
                &[
                    (0., show([1.6, 0.6, 0.2], 0.25 * left)),
                    (range, show([2.2, 0.7, 0.2], 0.5 * left.powi(2))),
                ],
                |_| 1.,
            );
        }
    }
}
