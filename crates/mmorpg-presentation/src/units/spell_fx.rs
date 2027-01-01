//! What a spell looks like: its school's particles, light and marks, over a start, a body and an
//! end.
//!
//! [`Stage`] gathers one frame's particles ([`Burst`]s for the clients' emitters), its glowing
//! shapes ([`EffectMesh`]) and its lights. [`SpellFx`] reads each projection's events for the
//! things that happen once ([`Cue`]): a spell leaving the hand, a missile bursting where it was
//! last seen, a nova, a cone, a heal, a blow on a body. What lasts (channels, wards, conditions,
//! telegraphs) is [`super::effects`]'. Every size and area is the ability catalogue's. Nothing
//! here feeds back into the zone.
use super::{
    combat_marks::Surface,
    effect_mesh::{Colour, EffectMesh, Painter, Site, jagged, scatter, show},
    effects::Anchor,
    kit::{Frame, IQ, model, qa},
};
use crate::{
    geometry::{V, add, norm, sub},
    spell_particles::{Burst, Kind},
};
use mmorpg_core::{
    AbilityEffect, AbilityId, AbilityUser, ComboPhase, EntityRef, PlayerClass, ProjectileKind,
    StrikeVariant, TICK_HZ, ZoneEvent, ZoneSnapshot, ability::ids,
};
use mmorpg_scenery::Scenery;
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    f64::consts::{PI, TAU},
};

/// A light a spell casts on what is round it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EffectLight {
    /// Metres.
    pub position: [f32; 3],
    /// Linear 0–1 channels.
    pub color: [f32; 3],
    pub lumens: f32,
    pub range: f32,
}

/// The most lights a frame's spells cast: the brightest stay.
pub const MAX_LIGHTS: usize = 3;

/// A school of magic, or what stands in for one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum School {
    Fire,
    Frost,
    Storm,
    Arcane,
    Holy,
    Shadow,
    Bone,
    Nature,
    Poison,
    Earth,
    Martial,
}

impl School {
    /// The school of ability `id`, by what it is made of; a class's others take the class's own.
    #[must_use]
    pub fn of(id: AbilityId) -> Self {
        match id {
            ids::FROST_NOVA | ids::FROST_BREATH | ids::BLIZZARD | ids::ICE_WALL => {
                return Self::Frost;
            }
            ids::LIGHTNING_BEAM | ids::CHAIN_LIGHTNING => return Self::Storm,
            ids::ARCANE_BARRIER | ids::BLINK => return Self::Arcane,
            ids::EARTH_PILLAR | ids::HEROIC_LEAP | ids::STOMP => return Self::Earth,
            ids::BONE_SHIELD => return Self::Bone,
            ids::POISONED_BLADE
            | ids::VENOM_FLASK
            | ids::SERPENT_STING
            | ids::MUCK_BOLT
            | ids::BOG_SPIT => return Self::Poison,
            ids::BLASTING_BOMB => return Self::Fire,
            _ => {}
        }
        let Some(ability) = mmorpg_core::ability_by_id(id) else {
            return Self::Martial;
        };
        if let Some(kind) = ability.projectile
            && let Some(school) = Self::flying(kind)
        {
            return school;
        }
        match (ability.user, ability.effect) {
            (AbilityUser::Class(PlayerClass::Arcanist), _) => Self::Fire,
            (AbilityUser::Class(PlayerClass::Cleric), _) => Self::Holy,
            (AbilityUser::Class(PlayerClass::Druid), _) => Self::Nature,
            (AbilityUser::Class(PlayerClass::Necromancer), _) => Self::Shadow,
            (AbilityUser::Fight, AbilityEffect::Blast { .. }) => Self::Fire,
            // The staff's Flame Wave and the sword's Earthsplitter both run out ahead; only the
            // narrow one splits the ground.
            (AbilityUser::Fight, AbilityEffect::Cone { half_angle, .. }) => {
                if half_angle < 25 {
                    Self::Earth
                } else {
                    Self::Fire
                }
            }
            _ => Self::Martial,
        }
    }

    /// The school a flying missile of `kind` belongs to; `None` for steel, wood and glass.
    #[must_use]
    pub const fn flying(kind: ProjectileKind) -> Option<Self> {
        match kind {
            ProjectileKind::Missile => Some(Self::Fire),
            ProjectileKind::Shadow => Some(Self::Shadow),
            ProjectileKind::Holy => Some(Self::Holy),
            ProjectileKind::Nature => Some(Self::Nature),
            _ => None,
        }
    }

    /// Its colour, linear, the brightest channel 1.
    pub(super) const fn rgb(self) -> [f32; 3] {
        match self {
            Self::Fire => [1., 0.38, 0.1],
            Self::Frost => [0.42, 0.78, 1.],
            Self::Storm => [0.62, 0.64, 1.],
            Self::Arcane => [0.52, 0.32, 1.],
            Self::Holy => [1., 0.76, 0.32],
            Self::Shadow => [0.42, 0.14, 1.],
            Self::Bone => [1., 0.92, 0.72],
            Self::Nature => [0.36, 1., 0.2],
            Self::Poison => [0.45, 1., 0.14],
            Self::Earth => [0.75, 0.55, 0.34],
            Self::Martial => [1., 0.82, 0.55],
        }
    }

    /// Its glow at `strength` times its colour.
    pub(super) fn glow(self, strength: f32, alpha: f64) -> Colour {
        show(self.rgb().map(|channel| channel * strength), alpha)
    }

    const fn flash(self) -> Kind {
        match self {
            Self::Fire => Kind::FireFlash,
            Self::Frost => Kind::FrostFlash,
            Self::Storm => Kind::ArcFlash,
            Self::Arcane => Kind::ArcaneFlash,
            Self::Holy | Self::Bone => Kind::HolyFlash,
            Self::Shadow => Kind::ShadowFlash,
            Self::Nature => Kind::NatureFlash,
            Self::Poison => Kind::PoisonFlash,
            Self::Earth | Self::Martial => Kind::HitFlash,
        }
    }

    /// The small glowing thing that gathers in a caster's hand.
    pub(super) const fn mote(self) -> Kind {
        match self {
            Self::Fire => Kind::Ember,
            Self::Frost => Kind::FrostGlint,
            Self::Storm => Kind::ArcSpark,
            Self::Arcane => Kind::ArcaneMote,
            Self::Holy | Self::Bone => Kind::HolyMote,
            Self::Shadow => Kind::ShadowMote,
            Self::Nature => Kind::NatureMote,
            Self::Poison => Kind::PoisonDrop,
            Self::Earth | Self::Martial => Kind::DustWisp,
        }
    }

    /// Whether its spells light what is round them.
    const fn shines(self) -> bool {
        !matches!(
            self,
            Self::Earth | Self::Martial | Self::Bone | Self::Poison
        )
    }
}

/// The hue every enemy's telegraph shares, so danger never depends on what kind it is.
const DANGER: [f32; 3] = [1.9, 0.34, 0.08];

/// One frame's effects under construction.
pub struct Stage<'s> {
    pub paint: Painter<'s>,
    pub bursts: Vec<Burst>,
    pub lights: Vec<EffectLight>,
    /// Particles and pulses run; reduced motion keeps only the marks that say where danger is.
    pub moving: bool,
}

/// How many of `per_second` fall between the ages `before` and `now`.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub(super) fn due(per_second: f64, before: f64, now: f64) -> u32 {
    ((now * per_second).floor() - (before * per_second).floor()).clamp(0., 64.) as u32
}

impl<'s> Stage<'s> {
    #[must_use]
    pub fn new(scenery: &'s Scenery, moving: bool) -> Self {
        Self {
            paint: Painter::new(scenery),
            bursts: Vec::new(),
            lights: Vec::new(),
            moving,
        }
    }

    #[must_use]
    pub fn finish(mut self) -> (Vec<Burst>, EffectMesh, Vec<EffectLight>) {
        self.lights.sort_by(|a, b| b.lumens.total_cmp(&a.lumens));
        self.lights.truncate(MAX_LIGHTS);
        (self.bursts, self.paint.mesh, self.lights)
    }

    pub(super) fn emit(&mut self, kind: Kind, count: u32, at: V) {
        self.emit_in(kind, count, Frame { p: at, q: IQ }, [1.; 3]);
    }

    pub(super) fn emit_in(&mut self, kind: Kind, count: u32, frame: Frame, scale: V) {
        // Reduced motion keeps the sign that a blow landed.
        let still = matches!(kind, Kind::HitFlash | Kind::HitDust);
        if (self.moving || still) && count > 0 {
            self.bursts.push(Burst {
                kind,
                count,
                model: model(frame, scale),
            });
        }
    }

    /// `count` bursts of one, evenly round `centre` at `radius` on `site`'s ground and `up` over
    /// it, each turned outward and moving `push` times as fast.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn around(
        &mut self,
        kind: Kind,
        count: u32,
        site: Site,
        radius: f64,
        up: f64,
        push: f64,
        salt: u64,
    ) {
        for index in 0..count {
            let jitter = scatter(u64::from(index), salt) - 0.5;
            let angle = (f64::from(index) + jitter) / f64::from(count) * TAU;
            self.at_angle(kind, site, angle, radius, up, push);
        }
    }

    fn at_angle(&mut self, kind: Kind, site: Site, angle: f64, radius: f64, up: f64, push: f64) {
        let [x, z] = [
            site.at[0] + angle.sin() * radius,
            site.at[2] + angle.cos() * radius,
        ];
        let p = [x, self.paint.height(site, x, z) + up, z];
        self.emit_in(kind, 1, Frame { p, q: qa(1, angle) }, [push; 3]);
    }

    /// `count` bursts of one, scattered over the disc of `radius` round `site`.
    pub(super) fn within(
        &mut self,
        kind: Kind,
        count: u32,
        site: Site,
        radius: f64,
        up: f64,
        salt: u64,
    ) {
        for index in 0..u64::from(count) {
            let angle = scatter(index, salt) * TAU;
            let reach = scatter(index, salt ^ 0x5D).sqrt() * radius;
            self.at_angle(kind, site, angle, reach, up, 1.);
        }
    }

    /// `count` bursts of one, scattered along the line between two points.
    pub(super) fn along(&mut self, kind: Kind, count: u32, from: V, to: V, salt: u64) {
        for index in 0..u64::from(count) {
            #[allow(clippy::cast_precision_loss)]
            let t = (index as f64 + scatter(index, salt)) / f64::from(count);
            self.emit(kind, 1, between(from, to, t));
        }
    }

    pub(super) fn light(&mut self, school: School, at: V, lumens: f64, range: f64) {
        if self.moving && school.shines() && lumens > 20. {
            #[allow(clippy::cast_possible_truncation)]
            self.lights.push(EffectLight {
                position: at.map(|axis| axis as f32),
                color: school.rgb(),
                lumens: lumens as f32,
                range: range as f32,
            });
        }
    }

    /// The ground an enemy's blow will strike, from its wind-up's start (`share` 0) to the blow
    /// (1): a hot edge exactly where the area ends, teeth that point into it, a front that runs
    /// out from the middle and meets the edge as time runs out, and a low curtain of light that
    /// shows the edge over grass and slopes. The last tenth beats.
    pub(super) fn danger(&mut self, site: Site, area: Area, share: f64, age: f64) {
        let beat = if self.moving && share > 0.85 {
            0.75 + 0.25 * (age * 40.).sin()
        } else {
            1.
        };
        let reach = area.reach();
        let angles = area.angles();
        let front = (share * reach).clamp(0.06, reach - 0.14);
        let hot = |alpha: f64| show(DANGER, alpha * beat);
        let white = show([3., 1.3, 0.45], 0.95 * beat);
        let dark = |alpha: f64| show([0.03, 0.004, 0.], alpha);
        self.paint.band(
            site,
            angles,
            &[
                (0., hot(0.2 + 0.12 * share)),
                ((front - 0.3).max(0.), hot(0.26 + 0.16 * share)),
                (front, hot(0.62)),
                (front, hot(0.1)),
                (reach - 0.14, hot(0.17)),
                (reach - 0.12, white),
                (reach - 0.02, white),
                (reach, hot(0.9)),
                (reach, dark(0.55)),
                (reach + 0.09, dark(0.)),
            ],
            |_| 1.,
        );
        // An arc's straight sides.
        if let Area::Arc { .. } = area {
            for (side, inward) in [(angles.0, 1.), (angles.1, -1.)] {
                let along = [side.sin(), side.cos()];
                let across = [along[1] * inward * 0.05, -along[0] * inward * 0.05];
                let point = |r: f64| {
                    [
                        site.at[0] + along[0] * r + across[0],
                        site.at[2] + along[1] * r + across[1],
                    ]
                };
                self.paint
                    .line(site, point(0.1), point(reach), 0.1, white, false);
            }
        }
        let turn = angles.1 - angles.0;
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let teeth = (turn * reach / 1.05).round().max(3.) as u32;
        for tooth in 0..teeth {
            let middle = angles.0 + turn * (f64::from(tooth) + 0.5) / f64::from(teeth);
            let half = 0.19 / reach;
            let place =
                |angle: f64, r: f64| [site.at[0] + angle.sin() * r, site.at[2] + angle.cos() * r];
            self.paint.tooth(
                site,
                [
                    place(middle - half, reach - 0.1),
                    place(middle + half, reach - 0.1),
                    place(middle, reach - 0.52),
                ],
                hot(0.95),
            );
        }
        self.paint
            .curtain(site, &area.edge(site.at, 0.3), 0.6, hot(0.66));
    }

    /// The ground the viewer's own spell will land on while it is being placed: a thin ring in
    /// the spell's colour with four marks turned outward, calm where an enemy's is toothed.
    pub(super) fn aimed(&mut self, site: Site, radius: f64, school: School, age: f64) {
        let line = school.glow(3.2, 1.);
        let fill = |alpha| school.glow(1.2, alpha);
        self.paint.disc(
            site,
            &[
                (0., fill(0.04)),
                (radius - 0.5, fill(0.1)),
                (radius - 0.17, fill(0.3)),
                (radius - 0.16, line),
                (radius, line),
                (radius, show([0.01, 0.01, 0.02], 0.45)),
                (radius + 0.08, show([0.01, 0.01, 0.02], 0.)),
            ],
        );
        let turn = if self.moving { age * 0.5 } else { 0. };
        for quarter in 0..4 {
            let middle = turn + f64::from(quarter) * PI / 2.;
            let place =
                |angle: f64, r: f64| [site.at[0] + angle.sin() * r, site.at[2] + angle.cos() * r];
            let half = 0.16 / radius;
            self.paint.tooth(
                site,
                [
                    place(middle - half, radius + 0.08),
                    place(middle + half, radius + 0.08),
                    place(middle, radius + 0.42),
                ],
                line,
            );
        }
        self.paint.curtain(
            site,
            &Area::Ring { radius }.edge(site.at, 0.3),
            // Over the grass, which hides a flat line at a low angle.
            0.42,
            school.glow(2.2, 0.65),
        );
        self.paint
            .disc(site, &[(0., line), (0.07, line), (0.16, fill(0.))]);
    }

    /// How far a powder barrel at `feet` would reach (#954): a dashed ring in the danger's hue,
    /// without the teeth of a blow that is coming.
    pub fn reach(&mut self, feet: V, radius: f64) {
        const DASHES: u32 = 28;
        let site = self.paint.site(feet);
        let step = TAU / f64::from(DASHES);
        for dash in 0..DASHES {
            let from = f64::from(dash) * step;
            let line = show(DANGER, 0.9);
            self.paint.band(
                site,
                (from, from + step * 0.6),
                &[(radius - 0.12, line), (radius, line)],
                |_| 1.,
            );
        }
        let area = Area::Ring { radius };
        self.paint
            .curtain(site, &area.edge(site.at, 0.4), 0.3, show(DANGER, 0.22));
    }

    /// A smoke bomb's cloud `age` ticks after it burst: it swells at once over the zone's 3 m,
    /// billows for as long as the zone keeps it and thins out over its last second.
    pub fn cloud(&mut self, at: V, age: u64, [fed, now]: [f64; 2], salt: u64) {
        let lasts = u64::from(mmorpg_core::ability::smoke_bomb_ticks());
        #[allow(clippy::cast_precision_loss)]
        let left = lasts.saturating_sub(age) as f64 / f64::from(TICK_HZ);
        let site = self.paint.site(at);
        let salt = salt << 20 ^ tick(now);
        if fed >= now {
            self.around(Kind::SmokeCloud, 12, site, 1., 0.5, 5., salt);
            self.within(Kind::SmokeCloud, 14, site, 2.2, 0.8, salt ^ 1);
            self.within(Kind::SmokeCloud, 12, site, 1.6, 1.8, salt ^ 5);
            self.around(Kind::DustWisp, 10, site, 1.4, 0.2, 3., salt ^ 2);
        }
        if left > 0.9 {
            self.within(
                Kind::SmokeCloud,
                due(26., fed, now),
                site,
                2.2,
                0.7,
                salt ^ 3,
            );
            self.within(
                Kind::SmokeCloud,
                due(29., fed, now),
                site,
                1.8,
                1.8,
                salt ^ 4,
            );
        }
        let shade = left.clamp(0., 1.);
        self.paint.disc(
            site,
            &[
                (0., show([0.05, 0.05, 0.05], 0.4 * shade)),
                (2.2, show([0.06, 0.06, 0.06], 0.3 * shade)),
                (3., show([0.08, 0.08, 0.08], 0.)),
            ],
        );
    }

    /// A band of light on the ground at `radius`, `width` wide and soft both ways.
    pub(super) fn halo(&mut self, site: Site, radius: f64, width: f64, colour: Colour) {
        let gone = [colour[0], colour[1], colour[2], 0.];
        self.paint.disc(
            site,
            &[
                ((radius - width).max(0.), gone),
                (radius, colour),
                (radius + width * 0.35, gone),
            ],
        );
    }

    /// Lightning from `from` to `to`: a white core in a violet glow, with short forks.
    pub(super) fn bolt(&mut self, from: V, to: V, age: f64, strength: f64, salt: u64) {
        // A new path twenty-four times a second.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let seed = salt << 16 ^ (age * 24.) as u64;
        let path = jagged(from, to, seed, 0.28);
        let glow: Vec<_> = path
            .iter()
            .map(|&at| (at, 0.5, show([0.9, 0.85, 2.6], 0.42 * strength)))
            .collect();
        let core: Vec<_> = path
            .iter()
            .map(|&at| (at, 0.085, show([7., 7., 9.5], strength)))
            .collect();
        self.paint.streak(&glow);
        self.paint.streak(&core);
        for fork in 0..2_u64 {
            #[allow(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                clippy::cast_precision_loss
            )]
            let at = (scatter(fork, seed ^ 0xF0) * (path.len() - 2) as f64) as usize + 1;
            let root = path[at];
            let off: V = std::array::from_fn(|k| (scatter(fork * 3 + k as u64, seed) - 0.5) * 1.7);
            let branch = jagged(root, add(root, off), seed ^ fork << 4, 0.12);
            let thin: Vec<_> = branch
                .iter()
                .enumerate()
                .map(|(k, &at)| {
                    #[allow(clippy::cast_precision_loss)]
                    let left = 1. - k as f64 / branch.len() as f64;
                    (at, 0.05, show([4., 4., 7.], 0.8 * strength * left))
                })
                .collect();
            self.paint.streak(&thin);
        }
    }

    /// A missile of `school` between where it was drawn last and where it is.
    pub(super) fn missile(&mut self, school: School, from: V, to: V, seconds: f64, salt: u64) {
        let ahead = sub(to, from);
        let length = ahead.iter().map(|axis| axis * axis).sum::<f64>().sqrt();
        let heading = if length > 1e-4 {
            norm(ahead)
        } else {
            [0., 0., 1.]
        };
        let tail = |reach: f64| -> V { std::array::from_fn(|k| to[k] - heading[k] * reach) };
        let steady = |per_metre: f64| -> u32 {
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let count = (length.min(3.) * per_metre).ceil() as u32;
            count.max(1)
        };
        let pulse = 1. + 0.12 * (seconds * 31.).sin();
        match school {
            School::Fire => {
                self.along(Kind::Flame, steady(9.), from, to, salt);
                self.along(Kind::Ember, steady(1.6), from, to, salt ^ 1);
                self.along(Kind::FireSmoke, steady(0.6) - 1, from, to, salt ^ 2);
                self.comet(to, tail(1.1), 0.34, [5., 2., 0.5]);
            }
            School::Shadow => {
                self.along(Kind::ShadowSmoke, steady(5.), from, to, salt);
                self.along(Kind::ShadowGlow, steady(5.), from, to, salt ^ 1);
                self.along(Kind::ShadowMote, steady(1.5), from, to, salt ^ 2);
                self.comet(to, tail(0.9), 0.24, [1.6, 0.6, 4.4]);
            }
            School::Holy => {
                self.along(Kind::HolyMote, steady(5.), from, to, salt);
                self.along(Kind::HolyStar, steady(1.2), from, to, salt ^ 1);
                self.comet(to, tail(1.5), 0.26 * pulse, [5.5, 4.2, 1.8]);
            }
            School::Nature => {
                self.along(Kind::NatureMote, steady(4.), from, to, salt);
                self.along(Kind::Leaf, steady(2.2), from, to, salt ^ 1);
                self.comet(to, tail(0.9), 0.24, [1.6, 4.2, 0.8]);
            }
            other => {
                self.along(other.mote(), steady(3.), from, to, salt);
                self.comet(to, tail(0.6), 0.18, other.rgb().map(|channel| channel * 3.));
            }
        }
        self.light(school, to, 1_500. * pulse, 9.);
    }

    /// A bright head with a tail behind it.
    fn comet(&mut self, head: V, tail: V, width: f64, rgb: [f32; 3]) {
        let nose = sub(head, tail).map(|axis| axis * 0.12);
        self.paint.streak(&[
            (tail, width * 0.15, show(rgb, 0.)),
            (between(tail, head, 0.6), width * 0.55, show(rgb, 0.4)),
            (head, width, show(rgb.map(|channel| channel * 1.4), 1.)),
            (add(head, nose), width * 0.4, show(rgb, 0.)),
        ]);
    }
}

/// `a` to `b` at `t`.
pub(super) fn between(a: V, b: V, t: f64) -> V {
    std::array::from_fn(|k| a[k] + (b[k] - a[k]) * t)
}

/// A struck piece of ground: a circle round its middle, or an arc ahead of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Area {
    Ring {
        radius: f64,
    },
    /// `yaw` is the middle's heading.
    Arc {
        yaw: f64,
        range: f64,
        half_angle: f64,
    },
}

impl Area {
    fn reach(self) -> f64 {
        match self {
            Self::Ring { radius } => radius,
            Self::Arc { range, .. } => range,
        }
    }

    fn angles(self) -> (f64, f64) {
        match self {
            Self::Ring { .. } => (0., TAU),
            Self::Arc {
                yaw, half_angle, ..
            } => (yaw - half_angle, yaw + half_angle),
        }
    }

    /// Points along its edge about every `step` metres round `centre`, closed.
    #[must_use]
    pub fn edge(self, centre: V, step: f64) -> Vec<[f64; 2]> {
        let (from, to) = self.angles();
        let reach = self.reach();
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let steps = ((to - from) * reach / step).ceil().max(6.) as u32;
        let mut points: Vec<_> = (0..=steps)
            .map(|index| {
                let angle = from + (to - from) * f64::from(index) / f64::from(steps);
                [
                    centre[0] + angle.sin() * reach,
                    centre[2] + angle.cos() * reach,
                ]
            })
            .collect();
        if let Self::Arc { .. } = self {
            points.insert(0, [centre[0], centre[2]]);
            points.push([centre[0], centre[2]]);
        }
        points
    }
}

/// Something that happens once, where and since when.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Cue {
    what: Happening,
    at: V,
    yaw: f64,
    start: f64,
    /// When it was drawn last; `None` before its first frame.
    seen: Option<f64>,
    salt: u64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Happening {
    /// A spell leaves the caster's hand.
    Cast(School),
    /// A missile or an instant spell meets one body or wall.
    Impact(School),
    /// It bursts over `radius` metres.
    Blast {
        school: School,
        radius: f64,
    },
    Nova {
        school: School,
        radius: f64,
    },
    Cone {
        school: School,
        range: f64,
        half_angle: f64,
    },
    /// Fire falls on a placed circle and burns there a moment.
    Pillar {
        radius: f64,
    },
    Heal(School),
    /// Magic settles on a body.
    Settle(School),
    /// Judgement falls on one body.
    Verdict,
    Blink,
    Slam {
        radius: f64,
    },
    Lunge,
    /// Something is called out of the ground.
    Rise(School),
    /// A shout that carries `radius` metres.
    Shout,
    Quicken,
    Hit {
        surface: Surface,
        critical: bool,
    },
    /// Two units struck each other at once (#1912): a flash and sparks between them, over what
    /// their two hits show.
    MutualImpact,
    /// The blade glints while its follow-up is open.
    Glint,
}

impl Happening {
    /// How long its shapes and light last; its particles live out their own lives.
    fn seconds(self) -> f64 {
        match self {
            Self::Cast(_) => 0.22,
            Self::Impact(_) => 0.4,
            Self::Blast { .. } => 2.6,
            Self::Nova { .. } => 1.6,
            Self::Cone { .. } => 1.1,
            Self::Pillar { .. } => 2.8,
            Self::Heal(_) | Self::Settle(_) => 0.9,
            Self::Verdict => 0.75,
            Self::Blink => 0.6,
            Self::Slam { .. } => 1.8,
            Self::Lunge => 0.3,
            Self::Rise(_) => 1.1,
            Self::Shout | Self::Quicken => 0.8,
            Self::Hit { .. } => 0.16,
            Self::Glint | Self::MutualImpact => 0.3,
        }
    }
}

/// A magic missile last seen in flight.
#[derive(Clone, Copy, Debug)]
struct Flight {
    school: School,
    /// How wide it bursts, by the ability that loosed it.
    radius: Option<f64>,
    at: V,
    yaw: f64,
}

/// A jumping strike waiting for its landing.
#[derive(Clone, Copy, Debug)]
struct Landing {
    source: EntityRef,
    at: f64,
}

/// The ring of a placed spell the viewer holds, metres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placing {
    pub at: V,
    pub radius: f64,
    pub school: School,
}

/// The most cues alive at once; the oldest goes first.
const MAX_CUES: usize = 64;
/// The longest a leap stays in the air, seconds.
const LEAP_SECONDS: f64 = 3.;
/// Seconds a landing waits before it is dropped.
const LATE: f64 = 1.;
/// The chest above the body's centre, where a hit without a known point shows.
const CHEST: f64 = 0.25;
/// How far off its middle a body's front is, metres.
const GIRTH: f64 = 0.34;
/// Where the sword held in its guard glints, from the body centre: ahead, to the right and up.
const GUARD_BLADE: [f64; 3] = [0.45, 0.3, 0.35];

/// What happened once and still shows, and what is about to.
#[derive(Debug, Default)]
pub struct SpellFx {
    cues: VecDeque<Cue>,
    landings: Vec<Landing>,
    /// Who is in a leap (#294), since when.
    leaps: BTreeMap<EntityRef, f64>,
    flights: BTreeMap<u16, Flight>,
    /// The projectiles each shot in the air was loosed by, and the shots seen before.
    loosed: BTreeMap<u16, AbilityId>,
    launches: VecDeque<(ProjectileKind, AbilityId, V, f64)>,
    /// The flasks and bombs whose burst was shown.
    spent: BTreeSet<u16>,
    /// Each missile's last drawn place, for its trail between frames.
    trails: BTreeMap<u16, V>,
    /// The viewer while its cleave's follow-up window (#910) is open, and when it glints next.
    glint: Option<(EntityRef, f64)>,
    /// The placed spell the viewer holds, and where it last pointed: the event of its cast names
    /// no place.
    placing: Option<Placing>,
    placed: Option<(V, f64)>,
    placing_since: f64,
    next: u64,
    last_tick: Option<u64>,
}

fn metres(units: i32) -> f64 {
    f64::from(units) / f64::from(mmorpg_core::UNITS_PER_METRE)
}

impl SpellFx {
    pub fn clear(&mut self) {
        *self = Self {
            next: self.next,
            ..Self::default()
        };
    }

    /// The placed spell the viewer holds this frame, if any.
    pub fn place(&mut self, placing: Option<Placing>, now: f64) {
        if placing.is_some() && self.placing.is_none() {
            self.placing_since = now;
        }
        if let Some(held) = placing {
            self.placed = Some((held.at, now));
        }
        self.placing = placing;
    }

    fn cue(&mut self, what: Happening, at: V, yaw: f64, start: f64) {
        self.next += 1;
        self.cues.push_back(Cue {
            what,
            at,
            yaw,
            start,
            seen: None,
            salt: self.next.wrapping_mul(0x9E37),
        });
        if self.cues.len() > MAX_CUES {
            self.cues.pop_front();
        }
    }

    /// The school a flying `projectile` is a missile of, by the ability that loosed it where its
    /// launch was seen; `None` for steel, wood and glass.
    #[must_use]
    pub fn school_of(&self, projectile: &mmorpg_core::ProjectileView) -> Option<School> {
        let flying = School::flying(projectile.kind)?;
        Some(
            self.loosed
                .get(&projectile.id)
                .map_or(flying, |&id| School::of(id)),
        )
    }

    /// A body took a hit on `surface` at `at`, struck along `yaw`.
    pub(super) fn hit(&mut self, surface: Surface, critical: bool, at: V, yaw: f64, now: f64) {
        self.cue(Happening::Hit { surface, critical }, at, yaw, now);
    }

    /// Reads one received projection's events at presentation time `now`; `anchors` are where
    /// its units stand, `surface` what each is made of and `rendered` places a zone position on
    /// the drawn ground. Hits on `marked` units already burst with their mark
    /// ([`super::combat_marks`]).
    #[allow(clippy::too_many_lines)]
    pub(super) fn push(
        &mut self,
        s: &ZoneSnapshot,
        now: f64,
        anchors: &BTreeMap<EntityRef, Anchor>,
        marked: &[Option<EntityRef>],
        surface: impl Fn(EntityRef) -> Surface,
        rendered: impl Fn([i32; 3]) -> [f32; 3],
    ) {
        if self.last_tick.is_some_and(|tick| s.tick < tick) {
            self.clear();
        }
        if self.last_tick == Some(s.tick) {
            return;
        }
        self.last_tick = Some(s.tick);
        self.landings.retain(|landing| now - landing.at <= LATE);
        self.leaps.retain(|_, at| now - *at < LEAP_SECONDS);
        self.glint = (s.viewer.combo == Some(ComboPhase::CleaveOpen)).then(|| {
            (
                EntityRef::Player(s.viewer_id),
                self.glint.map_or(now, |(_, next)| next),
            )
        });
        // Which ability loosed each new projectile: its event comes with or just before it.
        for event in &s.events {
            if let ZoneEvent::AbilityUsed {
                source, ability, ..
            } = *event
                && let Some(kind) = mmorpg_core::ability_by_id(ability).and_then(|a| a.projectile)
                && let Some(a) = anchors.get(&source)
            {
                self.launches.push_back((kind, ability, a.feet, now));
            }
        }
        while self
            .launches
            .front()
            .is_some_and(|launch| now - launch.3 > 0.5)
        {
            self.launches.pop_front();
        }
        let mut flights = BTreeMap::new();
        // The bursts whose bodies show no hit of their own.
        let mut spent_here: Vec<(V, f64)> = Vec::new();
        self.spent
            .retain(|id| s.projectiles.iter().any(|projectile| projectile.id == *id));
        self.loosed
            .retain(|id, _| s.projectiles.iter().any(|projectile| projectile.id == *id));
        for projectile in &s.projectiles {
            let at = rendered(projectile.position).map(f64::from);
            if !self.loosed.contains_key(&projectile.id) {
                let near = self
                    .launches
                    .iter()
                    .filter(|launch| launch.0 == projectile.kind)
                    .min_by(|a, b| {
                        let off = |p: V| (p[0] - at[0]).hypot(p[2] - at[2]);
                        off(a.2).total_cmp(&off(b.2))
                    });
                if let Some(&(_, ability, ..)) = near {
                    self.loosed.insert(projectile.id, ability);
                }
            }
            let radius = self.loosed.get(&projectile.id).and_then(|&id| {
                match mmorpg_core::ability_by_id(id)?.effect {
                    AbilityEffect::Blast { radius, .. } | AbilityEffect::Splash { radius, .. } => {
                        Some(metres(radius))
                    }
                    _ => None,
                }
            });
            // A flask or a bomb bursts where the zone says, once.
            if projectile.burst && !self.spent.contains(&projectile.id) {
                let burst = match projectile.kind {
                    ProjectileKind::Flask => Some((School::Poison, 3.)),
                    ProjectileKind::Bomb => Some((School::Fire, 4.)),
                    _ => None,
                };
                if let Some((school, reach)) = burst {
                    let school = self
                        .loosed
                        .get(&projectile.id)
                        .map_or(school, |&id| School::of(id));
                    let radius = radius.unwrap_or(reach);
                    let what = Happening::Blast { school, radius };
                    self.cue(what, [at[0], at[1] + 0.2, at[2]], 0., now);
                    spent_here.push((at, radius));
                }
                self.spent.insert(projectile.id);
            }
            if let Some(school) = self.school_of(projectile) {
                let yaw = f64::from(projectile.yaw) / 65_536. * TAU;
                flights.insert(
                    projectile.id,
                    Flight {
                        school,
                        radius,
                        at,
                        yaw,
                    },
                );
            }
        }
        // Missiles gone since the last projection burst where they were last seen; the body
        // there shows no hit of its own.
        let mut burst = BTreeSet::new();
        for (id, flight) in std::mem::replace(&mut self.flights, flights) {
            if self.flights.contains_key(&id) {
                continue;
            }
            self.trails.remove(&id);
            // On the body it met, where there is one.
            let met = anchors
                .iter()
                .find(|(_, a)| (a.feet[0] - flight.at[0]).hypot(a.feet[2] - flight.at[2]) < 2.);
            let at = met.map_or(flight.at, |(entity, a)| {
                burst.insert(*entity);
                [
                    f64::midpoint(a.feet[0], flight.at[0]),
                    flight.at[1].clamp(a.feet[1] + 0.3, a.centre + 0.6),
                    f64::midpoint(a.feet[2], flight.at[2]),
                ]
            });
            let what = match flight.radius {
                Some(radius) => Happening::Blast {
                    school: flight.school,
                    radius,
                },
                None => Happening::Impact(flight.school),
            };
            self.cue(what, at, flight.yaw, now);
        }
        self.trails
            .retain(|id, _| s.projectiles.iter().any(|p| p.id == *id));
        burst.extend(
            anchors
                .iter()
                .filter(|(_, a)| {
                    spent_here.iter().any(|(at, radius)| {
                        (a.feet[0] - at[0]).hypot(a.feet[2] - at[2]) < radius + 0.6
                    })
                })
                .map(|(entity, _)| *entity),
        );
        // Whom each unit hurt this tick, and with what school.
        let mut victims: BTreeMap<EntityRef, Vec<EntityRef>> = BTreeMap::new();
        for event in &s.events {
            if let ZoneEvent::DamageDealt {
                source,
                target,
                amount,
                ..
            }
            | ZoneEvent::DamageTaken {
                source,
                target,
                amount,
                ..
            }
            | ZoneEvent::DamageObserved {
                source,
                target,
                amount,
                ..
            } = *event
                && amount > 0
            {
                victims.entry(source).or_default().push(target);
            }
        }
        let mut schools: BTreeMap<EntityRef, School> = BTreeMap::new();
        for event in &s.events {
            if let ZoneEvent::AbilityUsed {
                source,
                target,
                ability,
            } = *event
            {
                let hurt = victims.get(&source).map_or(&[][..], Vec::as_slice);
                self.used(source, target, ability, now, anchors, hurt, s.viewer_id);
                let school = School::of(ability);
                if school != School::Martial && school != School::Earth {
                    schools.insert(source, school);
                }
            }
        }
        let contacts: BTreeMap<(EntityRef, EntityRef), super::combat_marks::Landed> = s
            .events
            .iter()
            .filter_map(|event| match *event {
                ZoneEvent::StrikeContact {
                    source,
                    target,
                    offset,
                    yaw,
                    rise,
                    ..
                } => Some((
                    (source, target),
                    super::combat_marks::Landed { offset, yaw, rise },
                )),
                _ => None,
            })
            .collect();
        for event in &s.events {
            match *event {
                ZoneEvent::StrikeBegan {
                    source,
                    variant,
                    contact,
                    ..
                } => {
                    let Some(a) = anchors.get(&source) else {
                        continue;
                    };
                    if variant == StrikeVariant::Running {
                        self.cue(Happening::Lunge, a.feet, a.yaw, now);
                    }
                    if variant == StrikeVariant::Jumping {
                        self.landings.push(Landing {
                            source,
                            at: now + f64::from(contact) / f64::from(TICK_HZ),
                        });
                    }
                }
                ZoneEvent::DamageDealt {
                    source,
                    target,
                    amount,
                    critical,
                }
                | ZoneEvent::DamageTaken {
                    source,
                    target,
                    amount,
                    critical,
                }
                | ZoneEvent::DamageObserved {
                    source,
                    target,
                    amount,
                    critical,
                } if amount > 0 && !burst.contains(&target) => {
                    let Some(to) = anchors.get(&target) else {
                        continue;
                    };
                    // From out of sight it lands on the front.
                    let yaw = anchors.get(&source).map_or(to.yaw + PI, |from| {
                        (to.feet[0] - from.feet[0]).atan2(to.feet[2] - from.feet[2])
                    });
                    // On the side it was struck from: inside the body nothing would show.
                    let chest = [
                        to.feet[0] - yaw.sin() * GIRTH,
                        to.centre + CHEST,
                        to.feet[2] - yaw.cos() * GIRTH,
                    ];
                    if let Some(&school) = schools.get(&source) {
                        self.cue(Happening::Impact(school), chest, yaw, now);
                        continue;
                    }
                    if source == EntityRef::Player(s.viewer_id) && marked.contains(&Some(target)) {
                        continue;
                    }
                    let at = contacts.get(&(source, target)).map_or(chest, |landed| {
                        landed.shown([to.feet[0], to.centre, to.feet[2]])
                    });
                    self.hit(surface(target), critical, at, yaw, now);
                }
                ZoneEvent::MutualImpact { source, target } => {
                    if let (Some(a), Some(b)) = (anchors.get(&source), anchors.get(&target)) {
                        let between = [
                            f64::midpoint(a.feet[0], b.feet[0]),
                            f64::midpoint(a.centre, b.centre) + CHEST,
                            f64::midpoint(a.feet[2], b.feet[2]),
                        ];
                        self.cue(Happening::MutualImpact, between, a.yaw, now);
                    }
                }
                ZoneEvent::Healed {
                    target,
                    ability,
                    amount,
                    ..
                } if amount > 0 => {
                    if let Some(a) = anchors.get(&target) {
                        self.cue(Happening::Heal(School::of(ability)), a.feet, a.yaw, now);
                    }
                }
                _ => {}
            }
        }
    }

    /// `ability` resolved: it leaves the hand, and shows what it does where it does it.
    #[allow(clippy::too_many_arguments)]
    fn used(
        &mut self,
        source: EntityRef,
        target: Option<EntityRef>,
        ability: AbilityId,
        now: f64,
        anchors: &BTreeMap<EntityRef, Anchor>,
        victims: &[EntityRef],
        viewer: u32,
    ) {
        let (Some(a), Some(described)) =
            (anchors.get(&source), mmorpg_core::ability_by_id(ability))
        else {
            return;
        };
        let school = School::of(ability);
        if school != School::Martial && school != School::Earth {
            self.cue(Happening::Cast(school), a.spell(), a.yaw, now);
        }
        let on = target.and_then(|unit| anchors.get(&unit));
        let body = |a: &Anchor| [a.feet[0], a.centre, a.feet[2]];
        // The middle of whoever it caught, for a burst whose place no event names.
        let caught = || {
            let hit: Vec<_> = victims
                .iter()
                .filter_map(|unit| anchors.get(unit))
                .collect();
            #[allow(clippy::cast_precision_loss)]
            let share = 1. / hit.len().max(1) as f64;
            (!hit.is_empty()).then(|| -> V {
                std::array::from_fn(|k| hit.iter().map(|a| a.feet[k] * share).sum())
            })
        };
        match described.effect {
            AbilityEffect::Blast { radius, .. } if described.projectile.is_none() => {
                let radius = metres(radius);
                let placed = self
                    .placed
                    .filter(|&(_, at)| source == EntityRef::Player(viewer) && now - at < 1.)
                    .map(|(at, _)| at);
                // On its target, on the ring the viewer placed, or on whom it caught.
                let (at, falls) = match on {
                    Some(on) => (Some(body(on)), false),
                    None => (placed.or_else(caught), true),
                };
                let Some(at) = at else { return };
                let what = if falls && school == School::Fire {
                    Happening::Pillar { radius }
                } else {
                    Happening::Blast { school, radius }
                };
                self.cue(what, at, a.yaw, now);
            }
            AbilityEffect::Nova { radius, .. } => {
                self.cue(
                    Happening::Nova {
                        school,
                        radius: metres(radius),
                    },
                    a.feet,
                    a.yaw,
                    now,
                );
            }
            AbilityEffect::Cone {
                range, half_angle, ..
            } => {
                let what = Happening::Cone {
                    school,
                    range: metres(range),
                    half_angle: f64::from(half_angle).to_radians(),
                };
                self.cue(what, a.feet, a.yaw, now);
            }
            AbilityEffect::CorpseBurst { radius, .. } => {
                let at = on.unwrap_or(a).feet;
                self.cue(
                    Happening::Blast {
                        school,
                        radius: metres(radius),
                    },
                    at,
                    a.yaw,
                    now,
                );
            }
            AbilityEffect::RaiseDead { .. } => {
                self.cue(Happening::Rise(school), on.unwrap_or(a).feet, a.yaw, now);
            }
            AbilityEffect::Summon { .. } | AbilityEffect::Companion { .. } => {
                self.cue(Happening::Rise(school), a.feet, a.yaw, now);
            }
            AbilityEffect::Reckoning { .. } => {
                if let Some(on) = on {
                    self.cue(Happening::Verdict, on.feet, a.yaw, now);
                }
            }
            AbilityEffect::Blink { .. } => self.cue(Happening::Blink, a.feet, a.yaw, now),
            // It is reported as the leaper jumps, which only lifts dust, and again as it lands.
            AbilityEffect::Leap { radius, .. } => {
                let jumped = self.leaps.remove(&source);
                let what = if jumped.is_some_and(|at| now - at < LEAP_SECONDS) {
                    Happening::Slam {
                        radius: metres(radius),
                    }
                } else {
                    self.leaps.insert(source, now);
                    Happening::Lunge
                };
                self.cue(what, a.feet, a.yaw, now);
            }
            AbilityEffect::Haste { .. } => self.cue(Happening::Quicken, a.feet, a.yaw, now),
            AbilityEffect::HealOverTime { .. } if school == School::Martial => {
                self.cue(Happening::Shout, a.feet, a.yaw, now);
            }
            AbilityEffect::HealOverTime { .. }
            | AbilityEffect::Absorb { .. }
            | AbilityEffect::DamageOverTime { .. }
            | AbilityEffect::Shapeshift { .. }
                if school != School::Martial && described.projectile.is_none() =>
            {
                self.cue(Happening::Settle(school), on.unwrap_or(a).feet, a.yaw, now);
            }
            _ => {}
        }
    }

    /// A projected missile `id` of `school` with its tip at `tip`.
    pub(super) fn fly(&mut self, stage: &mut Stage, id: u16, school: School, tip: V, now: f64) {
        let from = self.trails.insert(id, tip).unwrap_or(tip);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let salt = u64::from(id) << 32 ^ (now * 1_000.) as u64;
        stage.missile(school, from, tip, now, salt);
    }

    /// Draws what still shows at `now`; `anchors` are where the units stand this frame.
    pub(super) fn frame(
        &mut self,
        stage: &mut Stage,
        now: f64,
        anchors: &BTreeMap<EntityRef, Anchor>,
    ) {
        if let Some(held) = self.placing {
            let site = stage.paint.site(held.at);
            stage.aimed(site, held.radius, held.school, now - self.placing_since);
        }
        let due: Vec<_> = self
            .landings
            .iter()
            .copied()
            .filter(|landing| landing.at <= now)
            .collect();
        self.landings.retain(|landing| landing.at > now);
        for landing in due {
            if let Some(a) = anchors.get(&landing.source)
                && now - landing.at <= LATE
            {
                self.cue(Happening::Slam { radius: 1.6 }, a.feet, a.yaw, landing.at);
            }
        }
        if let Some((viewer, next)) = self.glint
            && now >= next
            && let Some(a) = anchors.get(&viewer)
        {
            let [ahead, right, up] = GUARD_BLADE;
            let (sin, cos) = a.yaw.sin_cos();
            let at = [
                a.feet[0] + sin * ahead - cos * right,
                a.centre + up,
                a.feet[2] + cos * ahead + sin * right,
            ];
            self.cue(Happening::Glint, at, a.yaw, now);
            self.glint = Some((viewer, now + Happening::Glint.seconds()));
        }
        self.cues.retain(|cue| now - cue.start < cue.what.seconds());
        for cue in &mut self.cues {
            let age = (now - cue.start).max(0.);
            draw(stage, cue, age);
            cue.seen = Some(age);
        }
    }

    /// How many cues show, for tests.
    #[must_use]
    pub fn live(&self) -> usize {
        self.cues.len()
    }
}

/// Eased out: fast, then settling.
fn out(t: f64) -> f64 {
    1. - (1. - t.clamp(0., 1.)).powi(3)
}

/// How much of something that lasts `seconds` is left at `age`, in the last `fade` of them.
fn left(age: f64, seconds: f64, fade: f64) -> f64 {
    ((seconds - age) / fade).clamp(0., 1.)
}

#[allow(clippy::too_many_lines)]
fn draw(stage: &mut Stage, cue: &Cue, age: f64) {
    let Cue {
        what,
        at,
        yaw,
        seen,
        salt,
        ..
    } = *cue;
    let first = seen.is_none();
    let before = seen.unwrap_or(0.);
    let total = what.seconds();
    let t = age / total;
    let fall = |seconds: f64| (1. - age / seconds).clamp(0., 1.);
    match what {
        Happening::Cast(school) => {
            if first {
                stage.emit(school.flash(), 1, at);
                stage.emit(school.mote(), 9, at);
                if school == School::Fire {
                    stage.emit(Kind::Flame, 5, at);
                }
            }
            stage.light(school, at, 1_400. * fall(total), 7.);
        }
        Happening::Impact(school) => {
            if first {
                impact(stage, school, at, yaw);
            }
            stage.light(school, at, 3_200. * fall(total).powi(2), 9.);
        }
        Happening::Blast { school, radius } => {
            let site = {
                let ground = stage.paint.below(at);
                stage.paint.site(ground)
            };
            if first {
                blast(stage, school, at, site, radius, salt);
            }
            // The wave runs out to the zone's own edge of the burst and is gone.
            if age < 0.32 {
                let t = age / 0.32;
                stage.halo(
                    site,
                    radius * out(t),
                    0.5 + radius * 0.12,
                    school.glow(3., 0.85 * (1. - t)),
                );
            }
            scar(stage, school, site, radius * 0.72, age, total, salt);
            if school == School::Poison {
                let fumes = left(age, total, 1.2);
                stage.within(
                    Kind::PoisonMist,
                    due(16. * fumes, before, age),
                    site,
                    radius * 0.8,
                    0.4,
                    salt ^ tick(age),
                );
            }
            stage.light(
                school,
                [at[0], at[1] + 0.6, at[2]],
                9_000. * fall(0.55).powi(2),
                radius * 2.6 + 4.,
            );
        }
        Happening::Pillar { radius } => {
            let site = stage.paint.site(at);
            if first {
                blast(
                    stage,
                    School::Fire,
                    [at[0], at[1] + 0.8, at[2]],
                    site,
                    radius,
                    salt,
                );
                stage.around(Kind::Tongue, 12, site, radius * 0.86, 0., 1., salt);
            }
            // It burns on, thinning toward the edge of its circle.
            let burning = left(age, total, 1.4);
            stage.within(
                Kind::Tongue,
                due(26. * burning, before, age),
                site,
                radius * 0.9,
                0.,
                salt ^ tick(age),
            );
            stage.within(
                Kind::Ember,
                due(20. * burning, before, age),
                site,
                radius * 0.9,
                0.2,
                salt ^ tick(age) ^ 7,
            );
            stage.within(
                Kind::FireSmoke,
                due(6. * burning, before, age),
                site,
                radius * 0.8,
                1.1,
                salt ^ tick(age) ^ 9,
            );
            if age < 0.45 {
                let glow = fall(0.45);
                stage.paint.shaft(
                    site.at,
                    radius * 0.9 * (0.6 + 0.4 * glow),
                    7.,
                    show([4.5, 1.7, 0.4], 0.75 * glow),
                );
                stage.halo(
                    site,
                    radius * out(age / 0.3),
                    0.8,
                    School::Fire.glow(3.4, glow),
                );
            }
            stage.halo(
                site,
                radius - 0.12,
                0.35,
                School::Fire.glow(2., 0.6 * burning),
            );
            scar(stage, School::Fire, site, radius * 0.95, age, total, salt);
            let flicker = 1. + 0.15 * (age * 23.).sin();
            stage.light(
                School::Fire,
                [at[0], at[1] + 1.2, at[2]],
                8_000. * fall(0.6).powi(2) + 2_600. * burning * flicker,
                radius * 2.5 + 3.,
            );
        }
        Happening::Nova { school, radius } => {
            let site = stage.paint.site(at);
            let front = radius * out(age / 0.42);
            if first {
                stage.emit(school.flash(), 1, [at[0], at[1] + 0.7, at[2]]);
                stage.around(Kind::FrostPuff, 12, site, 0.7, 0.4, 1.4, salt);
                stage.around(Kind::IceShard, 30, site, 0.7, 0.5, 1.3, salt ^ 1);
            }
            if age < 0.45 {
                // Splinters and fog go up all along the front as it runs out.
                let steps = due(30., before, age).max(u32::from(first));
                for step in 0..steps {
                    let salt = salt ^ tick(age) ^ u64::from(step) << 8;
                    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                    let count = (front * 2.2).ceil() as u32 + 3;
                    stage.around(Kind::IceShard, count, site, front, 0.12, 0.7, salt);
                    stage.around(
                        Kind::FrostMist,
                        count / 2,
                        site,
                        front * 0.92,
                        0.25,
                        1.,
                        salt ^ 3,
                    );
                    stage.around(Kind::FrostGlint, count / 3, site, front, 0.3, 1., salt ^ 5);
                    stage.around(
                        Kind::IceSpike,
                        count / 2,
                        site,
                        front * 0.96,
                        0.,
                        1.,
                        salt ^ 7,
                    );
                }
                let points = Area::Ring {
                    radius: front.max(0.2),
                }
                .edge(site.at, 0.35);
                stage
                    .paint
                    .curtain(site, &points, 0.75, school.glow(2.4, 0.8 * fall(0.5)));
                stage.halo(site, front, 0.7, school.glow(3., fall(0.5)));
            }
            // The ground stays white a moment.
            let cold = left(age, total, 0.9);
            let rime = show([0.72, 0.88, 1.], 0.6 * cold);
            stage.paint.stain(
                site,
                front.max(0.3),
                show([0.5, 0.74, 0.95], 0.35 * cold),
                rime,
                salt,
                0.,
            );
            stage.light(school, [at[0], at[1] + 1., at[2]], 5_000. * fall(0.5), 12.);
        }
        Happening::Cone {
            school,
            range,
            half_angle,
        } => {
            cone(stage, cue, age, school, range, half_angle);
        }
        Happening::Heal(school) => {
            let site = stage.paint.site(at);
            if first {
                stage.around(Kind::HealMote, 16, site, 0.45, 0.2, 1., salt);
                stage.around(Kind::HealStar, 6, site, 0.4, 0.8, 1., salt ^ 1);
            }
            stage.within(
                Kind::HealMote,
                due(18. * fall(0.6), before, age),
                site,
                0.5,
                0.15,
                salt ^ tick(age),
            );
            let colour = if school == School::Holy {
                [2.4, 2., 0.8]
            } else {
                [1., 2.4, 0.7]
            };
            stage.halo(
                site,
                0.35 + 0.55 * out(t),
                0.3,
                show(colour, 0.8 * (1. - t)),
            );
            stage
                .paint
                .shaft(site.at, 0.75, 2.4, show(colour, 0.28 * (1. - t)));
            stage.light(
                School::Nature,
                [at[0], at[1] + 1., at[2]],
                900. * (1. - t),
                5.,
            );
        }
        Happening::Settle(school) => {
            let site = stage.paint.site(at);
            if first {
                stage.around(school.mote(), 18, site, 0.55, 0.3, 1., salt);
                if school == School::Nature {
                    stage.around(Kind::Leaf, 12, site, 0.4, 0.9, 1., salt ^ 1);
                }
                if school == School::Holy {
                    stage.around(Kind::HolyStar, 5, site, 0.4, 1.1, 1., salt ^ 1);
                }
            }
            // Two turns of light wind up the body.
            for twist in 0..2 {
                let start = t * 5. + f64::from(twist) * PI;
                let lift = at[1] + 0.2 + 1.5 * out(t);
                stage.paint.hoop(
                    [at[0], lift, at[2]],
                    [0.12, 1., 0.05],
                    0.55,
                    (start - 2.2, start),
                    0.28,
                    school.glow(3., 1. - t),
                );
            }
            stage.halo(site, 0.7, 0.4, school.glow(2., 0.7 * (1. - t)));
            stage.light(school, [at[0], at[1] + 1., at[2]], 1_200. * (1. - t), 6.);
        }
        Happening::Verdict => {
            let site = stage.paint.site(at);
            let chest = [at[0], at[1] + 1.1, at[2]];
            if first {
                stage.emit(Kind::HolyFlash, 2, chest);
                stage.around(Kind::HolyStar, 10, site, 0.5, 1., 1., salt);
                stage.around(Kind::HolyMote, 26, site, 0.6, 0.3, 1., salt ^ 1);
            }
            let glow = (1. - t).powi(2);
            stage.paint.shaft(
                site.at,
                1. * (1.15 - 0.5 * t),
                7.5,
                show([4.4, 3.3, 1.3], 0.9 * glow),
            );
            stage
                .paint
                .shaft(site.at, 0.3, 7.5, show([8., 7., 4.5], glow));
            stage.halo(site, 0.6 + 1.1 * out(t), 0.5, School::Holy.glow(3., glow));
            stage.light(School::Holy, chest, 6_500. * glow, 11.);
        }
        Happening::Blink => {
            let site = stage.paint.site(at);
            if first {
                stage.emit(Kind::ArcaneFlash, 1, [at[0], at[1] + 0.9, at[2]]);
                stage.around(Kind::ArcaneMote, 34, site, 0.5, 0.7, 1.5, salt);
                stage.around(Kind::ArcaneStar, 9, site, 0.55, 0.9, 1.4, salt ^ 1);
            }
            for hoop in 0..3 {
                let start = t * 7. + f64::from(hoop) * TAU / 3.;
                let lift = at[1] + 0.3 + 0.6 * f64::from(hoop);
                stage.paint.hoop(
                    [at[0], lift, at[2]],
                    [0.2, 1., -0.15 + 0.15 * f64::from(hoop)],
                    0.35 + 0.75 * out(t),
                    (start - 2., start),
                    0.3,
                    School::Arcane.glow(3.4, 1. - t),
                );
            }
            stage.halo(
                site,
                0.3 + 1.1 * out(t),
                0.5,
                School::Arcane.glow(3., 1. - t),
            );
            stage.light(
                School::Arcane,
                [at[0], at[1] + 1., at[2]],
                4_200. * (1. - t).powi(2),
                9.,
            );
        }
        Happening::Slam { radius } => {
            let site = stage.paint.site(at);
            if first {
                quake(stage, site, radius, salt);
            }
            if age < 0.35 {
                stage.halo(
                    site,
                    radius * out(age / 0.3),
                    0.6,
                    show([0.5, 0.42, 0.32], 0.7 * fall(0.35)),
                );
            }
            cracks(stage, site, radius, left(age, total, 0.8), salt);
        }
        Happening::Lunge => {
            if first {
                let site = stage.paint.site(at);
                let back = [at[0] - yaw.sin() * 0.3, at[1], at[2] - yaw.cos() * 0.3];
                stage.emit(Kind::DustWisp, 5, back);
                stage.around(Kind::Clod, 5, site, 0.25, 0.05, 0.4, salt);
            }
        }
        Happening::Rise(school) => {
            let site = stage.paint.site(at);
            if first {
                if school == School::Shadow {
                    stage.around(Kind::ShadowGlow, 12, site, 0.7, 0.2, 1., salt);
                    stage.around(Kind::BoneChip, 10, site, 0.4, 0.3, 2.6, salt ^ 1);
                    stage.around(Kind::Clod, 14, site, 0.4, 0.1, 0.8, salt ^ 2);
                } else {
                    stage.around(Kind::Leaf, 22, site, 0.6, 0.3, 1.3, salt);
                    stage.around(school.mote(), 18, site, 0.7, 0.2, 1., salt ^ 1);
                }
            }
            let mist = if school == School::Shadow {
                Kind::ShadowSmoke
            } else {
                Kind::NatureMote
            };
            stage.within(
                mist,
                due(34. * fall(0.8), before, age),
                site,
                0.9,
                0.1,
                salt ^ tick(age),
            );
            // A turning circle opens under it and closes.
            let open = out(age / 0.25) * left(age, total, 0.4);
            for hoop in 0..3 {
                let start = age * 3.2 + f64::from(hoop) * TAU / 3.;
                stage.paint.hoop(
                    [at[0], at[1] + 0.12, at[2]],
                    [0., 1., 0.],
                    1.05 * open.max(0.05),
                    (start - 1.8, start),
                    0.24,
                    school.glow(3., open),
                );
            }
            stage.halo(
                site,
                1.05 * open.max(0.05),
                0.5,
                school.glow(2.2, 0.8 * open),
            );
            if school == School::Shadow {
                stage.paint.stain(
                    site,
                    1. * open.max(0.05),
                    show([0.01, 0.004, 0.02], 0.85 * open),
                    show([0.05, 0.01, 0.12], 0.6 * open),
                    salt,
                    age,
                );
            }
            stage.light(school, [at[0], at[1] + 0.6, at[2]], 1_800. * open, 7.);
        }
        Happening::Shout => {
            let site = stage.paint.site(at);
            if first {
                stage.around(Kind::DustWisp, 10, site, 0.7, 0.1, 1.6, salt);
                stage.around(Kind::HealMote, 14, site, 0.5, 0.3, 1., salt ^ 1);
            }
            for ring in 0..3 {
                let age = age - f64::from(ring) * 0.12;
                if (0. ..0.5).contains(&age) {
                    let t = age / 0.5;
                    let front = 0.5 + 4.5 * out(t);
                    stage.halo(site, front, 0.5, School::Martial.glow(1.8, 0.5 * (1. - t)));
                }
            }
        }
        Happening::Quicken => {
            let site = stage.paint.site(at);
            if first {
                stage.around(Kind::DustWisp, 6, site, 0.4, 0.05, 1., salt);
            }
            for turn in 0..3 {
                let start = age * 11. + f64::from(turn) * TAU / 3.;
                let lift = at[1] + 0.25 + 0.55 * f64::from(turn);
                stage.paint.hoop(
                    [at[0], lift, at[2]],
                    [0.1, 1., 0.12],
                    0.6,
                    (start - 1.6, start),
                    0.12,
                    School::Martial.glow(2.8, 0.9 * (1. - t)),
                );
            }
        }
        Happening::Hit { surface, critical } => {
            if first {
                struck(stage, surface, critical, at, yaw);
            }
        }
        Happening::MutualImpact => {
            if first {
                // One blow gives a flash or sparks of its body; this gives a star and a shower.
                stage.emit(Kind::HitFlash, 1, at);
                stage.emit(Kind::WarnGlint, 1, at);
                stage.emit(Kind::MetalSpark, 24, at);
            }
        }
        Happening::Glint => {
            if first {
                stage.emit(Kind::WarnGlint, 1, at);
            }
        }
    }
}

/// A salt that changes with the frame, for scattering over time.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub(super) fn tick(age: f64) -> u64 {
    ((age * 240.) as u64) << 24
}

/// A missile's end on one body.
fn impact(stage: &mut Stage, school: School, at: V, yaw: f64) {
    let frame = Frame {
        p: at,
        q: qa(1, yaw),
    };
    let mut puff = |kind, count, push: f64| stage.emit_in(kind, count, frame, [push; 3]);
    puff(school.flash(), 1, 1.);
    match school {
        School::Fire => {
            puff(Kind::Blaze, 1, 1.);
            puff(Kind::Flame, 14, 4.);
            puff(Kind::Ember, 26, 1.3);
            puff(Kind::FireSmoke, 4, 1.);
        }
        School::Frost => {
            puff(Kind::FrostPuff, 2, 1.);
            puff(Kind::IceShard, 22, 0.8);
            puff(Kind::FrostGlint, 6, 1.6);
            puff(Kind::FrostMist, 5, 1.);
        }
        School::Storm => {
            puff(Kind::Arc, 7, 2.);
            puff(Kind::ArcSpark, 24, 1.);
        }
        School::Arcane => {
            puff(Kind::ArcaneStar, 7, 2.);
            puff(Kind::ArcaneMote, 20, 3.);
        }
        School::Holy => {
            puff(Kind::HolyStar, 10, 2.4);
            puff(Kind::HolyMote, 24, 2.6);
        }
        School::Shadow => {
            puff(Kind::ShadowSmoke, 12, 3.4);
            puff(Kind::ShadowGlow, 11, 3.);
            puff(Kind::ShadowMote, 14, 3.);
        }
        School::Bone => puff(Kind::BoneChip, 12, 4.),
        School::Nature => {
            puff(Kind::Leaf, 20, 1.5);
            puff(Kind::NatureMote, 22, 3.);
        }
        School::Poison => {
            puff(Kind::PoisonDrop, 18, 1.);
            puff(Kind::PoisonMist, 5, 1.6);
        }
        School::Earth | School::Martial => puff(Kind::HitDust, 5, 1.),
    }
}

/// A burst over `radius` metres of the ground at `site`, from `at`.
fn blast(stage: &mut Stage, school: School, at: V, site: Site, radius: f64, salt: u64) {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let count = |per_metre: f64| (radius * per_metre).round() as u32;
    stage.emit(school.flash(), 2, at);
    let speed = radius / 4.;
    let still = Frame { p: at, q: IQ };
    match school {
        School::Fire => {
            stage.emit(
                if radius > 3. {
                    Kind::Inferno
                } else {
                    Kind::Blaze
                },
                1,
                [at[0], at[1] + 0.3, at[2]],
            );
            stage.around(
                Kind::Blaze,
                count(1.4).max(4),
                site,
                radius * 0.55,
                0.7,
                1.,
                salt,
            );
            stage.within(Kind::Flame, count(9.), site, radius * 0.8, 0.4, salt ^ 1);
            stage.around(
                Kind::Tongue,
                count(2.4),
                site,
                radius * 0.72,
                0.,
                1.,
                salt ^ 2,
            );
            stage.emit_in(Kind::Ember, count(16.), still, [speed * 1.8; 3]);
            stage.within(
                Kind::FireSmoke,
                count(2.6),
                site,
                radius * 0.7,
                1.,
                salt ^ 3,
            );
        }
        School::Shadow => {
            stage.around(
                Kind::ShadowSmoke,
                count(6.),
                site,
                radius * 0.5,
                0.4,
                3.,
                salt,
            );
            stage.around(
                Kind::ShadowGlow,
                count(5.),
                site,
                radius * 0.4,
                0.5,
                4.,
                salt ^ 1,
            );
            stage.emit_in(Kind::ShadowMote, count(9.), still, [speed * 3.; 3]);
            stage.emit_in(Kind::BoneChip, count(4.), still, [speed * 5.; 3]);
        }
        School::Poison => {
            stage.within(Kind::PoisonMist, count(6.), site, radius * 0.8, 0.35, salt);
            stage.emit_in(Kind::PoisonDrop, count(12.), still, [speed * 1.6; 3]);
        }
        School::Frost => {
            stage.around(
                Kind::FrostPuff,
                count(2.5),
                site,
                radius * 0.5,
                0.5,
                1.,
                salt,
            );
            stage.emit_in(Kind::IceShard, count(12.), still, [speed; 3]);
            stage.within(
                Kind::FrostMist,
                count(4.),
                site,
                radius * 0.8,
                0.3,
                salt ^ 1,
            );
        }
        other => {
            stage.emit_in(other.mote(), count(10.), still, [speed * 3.; 3]);
            stage.around(Kind::DustWisp, count(3.), site, radius * 0.6, 0.2, 1., salt);
        }
    }
}

/// What a burst leaves on the ground.
fn scar(
    stage: &mut Stage,
    school: School,
    site: Site,
    radius: f64,
    age: f64,
    total: f64,
    salt: u64,
) {
    let shown = left(age, total, total * 0.6) * out(age / 0.1);
    let (inner, outer) = match school {
        School::Fire => {
            let heat = (1. - age / 0.9).clamp(0., 1.);
            #[allow(clippy::cast_possible_truncation)]
            let glow = heat as f32;
            (
                show(
                    [0.02 + 2.2 * glow, 0.015 + 0.5 * glow, 0.012 + 0.05 * glow],
                    0.82 * shown,
                ),
                show([0.015, 0.012, 0.01], 0.62 * shown),
            )
        }
        School::Shadow => (
            show([0.03, 0.01, 0.06], 0.8 * shown),
            show([0.09, 0.02, 0.2], 0.5 * shown),
        ),
        School::Poison => (
            show([0.2, 0.42, 0.05], 0.7 * shown),
            show([0.1, 0.24, 0.03], 0.6 * shown),
        ),
        School::Frost => (
            show([0.6, 0.82, 1.], 0.55 * shown),
            show([0.75, 0.9, 1.], 0.5 * shown),
        ),
        _ => return,
    };
    stage.paint.stain(site, radius, inner, outer, salt, 0.);
}

/// A cone running out over the ground ahead: frost breath, a wave of flame, a split in the earth.
fn cone(stage: &mut Stage, cue: &Cue, age: f64, school: School, range: f64, half_angle: f64) {
    let Cue {
        at,
        yaw,
        seen,
        salt,
        what,
        ..
    } = *cue;
    let site = stage.paint.site(at);
    let first = seen.is_none();
    let before = seen.unwrap_or(0.);
    let total = what.seconds();
    let front = range * out(age / 0.45);
    let running = age < 0.5;
    let (body, bits, haze) = match school {
        School::Fire => (Kind::Tongue, Kind::Ember, Kind::Flame),
        School::Frost => (Kind::FrostMist, Kind::IceShard, Kind::FrostGlint),
        _ => (Kind::Dust, Kind::Clod, Kind::DustWisp),
    };
    if school == School::Earth && running {
        let mut slab =
            |angle: f64, reach: f64| stage.at_angle(Kind::RockSpike, site, angle, reach, 0., 1.);
        for step in 0..u64::from(due(26., before, age).max(u32::from(first))) {
            let salt = salt ^ tick(age) ^ step;
            let lean = (scatter(step, salt) - 0.5) * 0.3;
            slab(yaw + lean, front * (0.8 + 0.2 * scatter(step, salt ^ 1)));
            slab(yaw - lean * 0.7, front * 0.85);
        }
    }
    if first && school == School::Frost {
        stage.emit(Kind::FrostFlash, 1, [at[0], at[1] + 1.2, at[2]]);
    }
    if running {
        let steps = due(30., before, age).max(u32::from(first));
        for step in 0..u64::from(steps) {
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let count = 3 + (front * half_angle * 2.2) as u64;
            for index in 0..count {
                let salt = salt ^ tick(age) ^ step << 8;
                let angle = yaw + (scatter(index, salt) * 2. - 1.) * half_angle * 0.94;
                let reach = front * (0.72 + 0.28 * scatter(index, salt ^ 2));
                // Frost comes out of the mouth and sinks; fire and earth run along the ground.
                let up = if school == School::Frost {
                    1.1 - 0.75 * reach / range
                } else {
                    0.
                };
                stage.at_angle(body, site, angle, reach, up, 1.);
                stage.at_angle(bits, site, angle, reach, up + 0.15, 0.8);
                if school == School::Frost && index % 3 == 0 {
                    stage.at_angle(Kind::IceSpike, site, angle, reach * 0.95, 0., 1.);
                }
                if index % 2 == 0 {
                    stage.at_angle(haze, site, angle, reach * 0.9, up + 0.25, 1.5);
                }
            }
        }
    }
    let shown = left(age, total, 0.6);
    let angles = (yaw - half_angle, yaw + half_angle);
    let reach = front.max(0.4);
    match school {
        School::Earth => {
            // The split itself: a jagged dark line with its forks.
            let mut last = [at[0], at[2]];
            for step in 1..=10_u64 {
                #[allow(clippy::cast_precision_loss)]
                let r = range * step as f64 / 10.;
                if r > front {
                    break;
                }
                let angle = yaw + (scatter(step, salt) - 0.5) * 0.16;
                let next = [at[0] + angle.sin() * r, at[2] + angle.cos() * r];
                #[allow(clippy::cast_precision_loss)]
                let width = 0.42 * (1. - step as f64 / 14.);
                stage.paint.line(
                    site,
                    last,
                    next,
                    width * 1.7,
                    show([0.09, 0.07, 0.05], 0.6 * shown),
                    true,
                );
                stage.paint.line(
                    site,
                    last,
                    next,
                    width * 0.6,
                    show([0.008, 0.006, 0.004], 0.95 * shown),
                    true,
                );
                let side = if step % 2 == 0 { 1. } else { -1. };
                let fork = angle + side * (0.5 + 0.4 * scatter(step, salt ^ 1));
                let end = [last[0] + fork.sin() * 0.95, last[1] + fork.cos() * 0.95];
                stage.paint.line(
                    site,
                    last,
                    end,
                    width * 0.55,
                    show([0.01, 0.008, 0.005], 0.8 * shown),
                    true,
                );
                last = next;
            }
        }
        _ => {
            let (ground, rim) = if school == School::Fire {
                (
                    show([0.02, 0.014, 0.01], 0.6 * shown),
                    school.glow(3., 0.9 * (1. - age / 0.5).max(0.)),
                )
            } else {
                (
                    show([0.62, 0.82, 1.], 0.5 * shown),
                    school.glow(2.6, 0.8 * (1. - age / 0.5).max(0.)),
                )
            };
            let gone = [ground[0], ground[1], ground[2], 0.];
            stage.paint.band(
                site,
                angles,
                &[
                    (0.3, gone),
                    (reach * 0.5, ground),
                    ((reach - 0.5).max(0.35), ground),
                    (reach.max(0.4), rim),
                    (reach.max(0.4) + 0.25, [rim[0], rim[1], rim[2], 0.]),
                ],
                |_| 1.,
            );
        }
    }
    let middle = [
        at[0] + yaw.sin() * front * 0.7,
        at[1] + 1.,
        at[2] + yaw.cos() * front * 0.7,
    ];
    stage.light(
        school,
        middle,
        4_500. * (1. - age / 0.6).clamp(0., 1.),
        range + 2.,
    );
}

/// A heavy blow on the ground over `radius` metres: dust, clods and a jolt.
pub(super) fn quake(stage: &mut Stage, site: Site, radius: f64, salt: u64) {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let count = |per_metre: f64| (radius * per_metre).ceil() as u32;
    stage.within(
        Kind::Dust,
        count(7.).min(46),
        site,
        radius * 0.95,
        0.25,
        salt ^ 3,
    );
    stage.around(
        Kind::Dust,
        count(2.).clamp(4, 14),
        site,
        radius * 0.6,
        0.3,
        1.,
        salt,
    );
    stage.around(
        Kind::DustWisp,
        count(4.).min(30),
        site,
        radius * 0.92,
        0.2,
        1.4,
        salt ^ 1,
    );
    stage.around(
        Kind::Clod,
        count(7.).min(50),
        site,
        radius * 0.35,
        0.1,
        1. + radius * 0.12,
        salt ^ 2,
    );
}

/// Cracks running out from where a heavy blow landed.
fn cracks(stage: &mut Stage, site: Site, radius: f64, shown: f64, salt: u64) {
    let dark = show([0.012, 0.009, 0.006], 0.85 * shown);
    for crack in 0..7_u64 {
        #[allow(clippy::cast_precision_loss)]
        let mut angle = (crack as f64 + scatter(crack, salt)) / 7. * TAU;
        let mut last = [site.at[0], site.at[2]];
        let length = radius * (0.45 + 0.35 * scatter(crack, salt ^ 1));
        for step in 1..=4_u64 {
            angle += (scatter(crack * 8 + step, salt ^ 2) - 0.5) * 0.7;
            let next = [
                last[0] + angle.sin() * length / 4.,
                last[1] + angle.cos() * length / 4.,
            ];
            #[allow(clippy::cast_precision_loss)]
            let width = 0.15 * (1. - step as f64 / 5.5);
            stage.paint.line(site, last, next, width, dark, true);
            last = next;
        }
    }
    stage.paint.stain(
        site,
        radius * 0.4,
        show([0.06, 0.045, 0.03], 0.55 * shown),
        show([0.07, 0.055, 0.04], 0.35 * shown),
        salt,
        0.,
    );
}

/// A blow on a body: what flies off is what it is made of.
fn struck(stage: &mut Stage, surface: Surface, critical: bool, at: V, yaw: f64) {
    let more = if critical { 2 } else { 1 };
    // Off the body, back toward the striker's side a little.
    let frame = Frame {
        p: at,
        q: qa(1, yaw),
    };
    let mut fly = |kind, count: u32| stage.emit_in(kind, count * more, frame, [1.; 3]);
    match surface {
        Surface::Hide => {
            fly(Kind::HitDrop, 12);
            fly(Kind::HitDust, 3);
            fly(Kind::HitFlash, 1);
        }
        Surface::Wood => {
            fly(Kind::WoodChip, 9);
            fly(Kind::HitDust, 3);
        }
        Surface::Straw => {
            fly(Kind::StrawChip, 11);
            fly(Kind::HitDust, 2);
        }
        Surface::Metal => {
            fly(Kind::MetalSpark, 14);
            fly(Kind::HitFlash, 1);
        }
        Surface::Stone => {
            fly(Kind::MetalSpark, 5);
            fly(Kind::Clod, 4);
            fly(Kind::HitDust, 3);
        }
        Surface::Earth => {
            fly(Kind::Clod, 7);
            fly(Kind::DustWisp, 2);
        }
    }
}
