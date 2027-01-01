//! The spell effects' particle emitters: one per [`Kind`], a school of magic in one of its
//! shapes. None spawns on its own; the shared presenter
//! ([`crate::units::spell_fx`]) says how many of which kind burst where, and each client hands
//! that to the emitters it runs ([`crate::particles`]).
//!
//! A school keeps its look in every spell: fire is churning flame, embers and dark smoke; frost
//! pale fog, splinters and glints; lightning white-violet crackles and sparks; the holy light
//! gold glints and rising motes; shadow a dark smoke with a violet glow; nature green motes and
//! leaves; earth dust and clods; the arcane violet glints.

use crate::particles::{Emitter, Motion, Origin, Sprite, fade};

/// One particles' burst this frame: `count` of `kind` at `model` (column-major, metres). The
/// model turns and scales where they start and how they move, not how large they are drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Burst {
    pub kind: Kind,
    pub count: u32,
    pub model: [f32; 16],
}

macro_rules! kinds {
    ($($(#[$doc:meta])* $name:ident,)+) => {
        /// An emitter of the spell effects.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        #[repr(u8)]
        pub enum Kind { $($(#[$doc])* $name,)+ }

        impl Kind {
            /// Every kind, in the order of its number.
            pub const ALL: &'static [Self] = &[$(Self::$name,)+];
        }
    };
}

kinds! {
    /// The churning body of a fire bolt or a burning edge.
    Flame,
    /// A flame standing on the ground.
    Tongue,
    Ember,
    FireFlash,
    /// A burst of fire about two metres wide, and a wide one.
    Blaze,
    Inferno,
    FireSmoke,
    /// Pale fog low over the ground.
    FrostMist,
    /// A burst of frozen breath.
    FrostPuff,
    /// A crystal that shoots up out of the ground and stands a moment.
    IceSpike,
    IceShard,
    /// An icicle falling hard.
    Icicle,
    Snow,
    FrostGlint,
    FrostFlash,
    Arc,
    ArcSpark,
    ArcFlash,
    HolyFlash,
    HolyStar,
    HolyMote,
    ShadowSmoke,
    ShadowGlow,
    ShadowMote,
    ShadowFlash,
    /// Life drawn out of a victim.
    SoulMote,
    ArcaneFlash,
    ArcaneStar,
    ArcaneMote,
    Leaf,
    NatureMote,
    NatureFlash,
    HealMote,
    HealStar,
    PoisonMist,
    PoisonDrop,
    PoisonFlash,
    BoneChip,
    /// Dust thrown up by a blow on the ground, and what trails after it.
    Dust,
    DustWisp,
    Clod,
    /// A slab of rock that breaks out of the ground and sinks back.
    RockSpike,
    /// The smoke of a smoke bomb.
    SmokeCloud,
    FuseSpark,
    HitFlash,
    MetalSpark,
    HitDrop,
    WoodChip,
    StrawChip,
    HitDust,
    /// The glint of a beast's wind-up, and the stars over a winded one.
    WarnGlint,
    DizzyStar,
}

impl Kind {
    /// Its number: its place in [`Self::ALL`].
    #[must_use]
    pub const fn index(self) -> usize {
        self as usize
    }
}

const ONE: [f32; 2] = [1.; 2];

fn ball(radius: f32) -> Origin {
    Origin::Sphere {
        centre: [0.; 3],
        radius,
        surface: false,
    }
}

fn between(min: [f32; 3], max: [f32; 3]) -> Motion {
    Motion::Between([min, max])
}

/// Out of the burst's middle, a little upward of it.
fn outward(speed: [f32; 2]) -> Motion {
    Motion::Outward {
        centre: [0., -0.05, 0.],
        speed,
    }
}

/// Up, within `spread` radians.
fn up(spread: f32, speed: [f32; 2]) -> Motion {
    Motion::Cone {
        direction: [0., 1., 0.],
        spread,
        speed,
    }
}

fn grow(from: f32, to: f32) -> Vec<(f32, [f32; 2])> {
    vec![(0., [from; 2]), (1., [to; 2])]
}

/// A short soft glow in the middle of things: the light of a spell as the eye sees it.
fn flash(rgb: [f32; 3], size: f32) -> Emitter {
    Emitter {
        capacity: 24,
        lifetime: [0.2, 0.2],
        size_over_life: vec![
            (0., [size * 0.5; 2]),
            (0.25, [size; 2]),
            (1., [size * 0.7; 2]),
        ],
        color_over_life: fade(rgb, &[(0., 0.6), (0.2, 0.45), (1., 0.)]),
        sprite: Some(Sprite::Soft),
        additive: true,
        depth_fade: 0.4,
        ..Emitter::default()
    }
}

/// Glowing points that rise and die away.
fn motes(rgb: [f32; 3], size: f32, lifetime: [f32; 2]) -> Emitter {
    Emitter {
        capacity: 192,
        origin: ball(0.12),
        motion: between([-0.25, 0.25, -0.25], [0.25, 0.9, 0.25]),
        lifetime,
        accel: [0., 0.35, 0.],
        size_over_life: vec![
            (0., [size * 0.6; 2]),
            (0.2, [size; 2]),
            (1., [size * 0.25; 2]),
        ],
        color_over_life: fade(rgb, &[(0., 0.), (0.12, 1.), (0.6, 0.7), (1., 0.)]),
        sprite: Some(Sprite::Soft),
        additive: true,
        ..Emitter::default()
    }
}

/// Four-pointed glints that flare once.
fn glints(rgb: [f32; 3], size: f32, lifetime: [f32; 2]) -> Emitter {
    Emitter {
        capacity: 96,
        origin: ball(0.2),
        motion: between([-0.2, 0., -0.2], [0.2, 0.4, 0.2]),
        lifetime,
        size_over_life: vec![(0., [size * 0.2; 2]), (0.3, [size; 2]), (1., [0.; 2])],
        color_over_life: fade(rgb, &[(0., 1.), (0.6, 1.), (1., 0.)]),
        sprite: Some(Sprite::Star),
        additive: true,
        ..Emitter::default()
    }
}

/// Thin streaks thrown out that fall.
fn sparks(rgb: [f32; 3], length: f32, speed: [f32; 2]) -> Emitter {
    Emitter {
        capacity: 256,
        origin: ball(0.05),
        motion: outward(speed),
        lifetime: [0.18, 0.5],
        accel: [0., -7., 0.],
        size_over_life: vec![(0., [length, 0.022]), (1., [length * 0.4, 0.008])],
        color_over_life: fade(rgb, &[(0., 1.), (0.5, 0.8), (1., 0.)]),
        along_velocity: true,
        additive: true,
        ..Emitter::default()
    }
}

/// Solid pieces thrown out that fall, lit by the scene.
fn chips(sprite: Sprite, colors: [[f32; 3]; 2], size: [f32; 2], speed: [f32; 2]) -> Emitter {
    Emitter {
        capacity: 160,
        origin: ball(0.08),
        motion: outward(speed),
        lifetime: [0.35, 0.8],
        color: colors.map(|[r, g, b]| [r, g, b, 1.]),
        accel: [0., -9.8, 0.],
        size_over_life: vec![(0., size), (1., [size[0] * 0.8, size[1] * 0.8])],
        color_over_life: fade([1.; 3], &[(0., 1.), (0.75, 1.), (1., 0.)]),
        sprite: Some(sprite),
        along_velocity: true,
        lit: true,
        ..Emitter::default()
    }
}

/// Smoke, fog or dust that swells, drifts and thins.
fn haze(sprite: Sprite, rgb: [f32; 3], alpha: f32, size: [f32; 2], lifetime: [f32; 2]) -> Emitter {
    Emitter {
        capacity: 96,
        origin: ball(0.2),
        motion: between([-0.35, 0.05, -0.35], [0.35, 0.45, 0.35]),
        lifetime,
        age: [0., lifetime[0] * 0.15],
        size_over_life: grow(size[0], size[1]),
        color_over_life: fade(
            rgb,
            &[(0., 0.), (0.12, alpha), (0.5, alpha * 0.7), (1., 0.)],
        ),
        sprite: Some(sprite),
        lit: true,
        depth_fade: 0.5,
        ..Emitter::default()
    }
}

/// The emitter of `kind`: inactive, spawning only by bursts.
#[must_use]
#[allow(clippy::too_many_lines)]
pub fn emitter(kind: Kind) -> Emitter {
    let described = match kind {
        Kind::Flame => Emitter {
            capacity: 384,
            origin: ball(0.07),
            motion: between([-0.35, -0.1, -0.35], [0.35, 0.6, 0.35]),
            lifetime: [0.18, 0.34],
            age: [0., 0.06],
            size_over_life: vec![(0., [0.42; 2]), (0.3, [0.5; 2]), (1., [0.16; 2])],
            color_over_life: vec![
                (0., [2.6, 1.9, 1.3, 0.9]),
                (0.4, [2., 1.1, 0.6, 0.8]),
                (1., [0.9, 0.25, 0.1, 0.]),
            ],
            sprite: Some(Sprite::Fireball),
            additive: true,
            depth_fade: 0.2,
            ..Emitter::default()
        },
        Kind::Tongue => Emitter {
            capacity: 160,
            origin: Origin::Box([[-0.1, 0.55, -0.1], [0.1, 0.75, 0.1]]),
            motion: between([-0.05, 0.1, -0.05], [0.05, 0.4, 0.05]),
            lifetime: [0.55, 0.95],
            age: [0., 0.25],
            size_over_life: vec![(0., [0.5, 0.8]), (0.2, [0.95, 1.7]), (1., [0.7, 1.9])],
            color_over_life: vec![
                (0., [2.6, 2., 1.5, 0.]),
                (0.12, [2.8, 2., 1.4, 1.]),
                (0.65, [2.2, 1.3, 0.8, 0.8]),
                (1., [1., 0.4, 0.2, 0.]),
            ],
            sprite: Some(Sprite::Flames),
            additive: true,
            depth_fade: 0.25,
            ..Emitter::default()
        },
        Kind::Ember => Emitter {
            motion: outward([1.2, 5.]),
            lifetime: [0.35, 1.1],
            accel: [0., -2.2, 0.],
            ..sparks([9., 3.2, 0.5], 0.11, [1., 5.])
        },
        Kind::FireFlash => flash([1.6, 0.75, 0.22], 1.9),
        Kind::Blaze | Kind::Inferno => {
            let size = if kind == Kind::Blaze { 3.4 } else { 7.5 };
            Emitter {
                capacity: 24,
                origin: ball(0.15),
                motion: between([-0.2, 0.2, -0.2], [0.2, 0.7, 0.2]),
                lifetime: if kind == Kind::Blaze {
                    [0.6, 0.8]
                } else {
                    [0.85, 1.05]
                },
                size_over_life: grow(size * 0.85, size * 1.1),
                color_over_life: vec![
                    (0., [4.5, 3.4, 2.6, 1.]),
                    (0.2, [3., 2.2, 1.7, 1.]),
                    (0.4, [1.5, 1.05, 0.8, 0.8]),
                    (0.65, [0.24, 0.2, 0.18, 0.42]),
                    (1., [0.13, 0.12, 0.11, 0.]),
                ],
                sprite: Some(Sprite::Explosion),
                depth_fade: 0.5,
                ..Emitter::default()
            }
        }
        Kind::FireSmoke => Emitter {
            motion: between([-0.3, 0.5, -0.3], [0.3, 1.3, 0.3]),
            ..haze(
                Sprite::Wisp,
                [0.13, 0.115, 0.105],
                0.55,
                [0.7, 2.],
                [0.9, 1.7],
            )
        },
        Kind::FrostMist => Emitter {
            capacity: 160,
            motion: between([-0.5, 0., -0.5], [0.5, 0.18, 0.5]),
            ..haze(Sprite::Wisp, [0.62, 0.8, 0.95], 0.5, [0.7, 1.8], [0.7, 1.4])
        },
        Kind::FrostPuff => Emitter {
            capacity: 96,
            lit: false,
            motion: outward([0.6, 2.2]),
            ..haze(Sprite::Wisp, [0.6, 0.82, 1.05], 0.8, [0.9, 2.1], [0.4, 0.8])
        },
        Kind::IceSpike => Emitter {
            capacity: 256,
            origin: Origin::Box([[-0.08, 0.2, -0.08], [0.08, 0.34, 0.08]]),
            // It hardly moves: its way up only stands it upright, leaning a little.
            motion: up(0.4, [0.02, 0.05]),
            lifetime: [0.7, 1.2],
            size_over_life: vec![
                (0., [0.1, 0.1]),
                (0.08, [1., 0.34]),
                (0.8, [0.95, 0.32]),
                (1., [0.5, 0.12]),
            ],
            color: [[0.5, 0.78, 1.05, 1.], [0.8, 1.05, 1.25, 1.]],
            color_over_life: fade([1.; 3], &[(0., 1.), (0.75, 1.), (1., 0.)]),
            sprite: Some(Sprite::Shard),
            along_velocity: true,
            ..Emitter::default()
        },
        Kind::IceShard => Emitter {
            capacity: 320,
            motion: outward([2.5, 7.]),
            lifetime: [0.3, 0.75],
            accel: [0., -8., 0.],
            lit: false,
            ..chips(
                Sprite::Shard,
                [[0.55, 0.85, 1.15], [0.9, 1.15, 1.35]],
                [0.42, 0.26],
                [2., 7.],
            )
        },
        Kind::Icicle => Emitter {
            capacity: 160,
            origin: Origin::Box([[-0.05, 0., -0.05], [0.05, 0.4, 0.05]]),
            motion: between([-0.7, -15., -0.3], [-0.3, -12., 0.3]),
            // It reaches the ground from 6.5 m up as its life ends.
            lifetime: [0.46, 0.52],
            size_over_life: vec![(0., [1.25, 0.34])],
            color: [[0.6, 0.85, 1.15, 1.], [0.95, 1.2, 1.4, 1.]],
            color_over_life: fade([1.; 3], &[(0., 0.), (0.15, 1.), (1., 1.)]),
            sprite: Some(Sprite::Shard),
            along_velocity: true,
            ..Emitter::default()
        },
        Kind::Snow => Emitter {
            capacity: 512,
            origin: Origin::Box([[-1., 0., -1.], [1., 1., 1.]]),
            motion: between([-1.4, -4.5, -0.9], [-0.2, -2.6, 0.9]),
            lifetime: [0.9, 1.5],
            size_over_life: grow(0.055, 0.045),
            color_over_life: fade(
                [1.5, 1.7, 1.9],
                &[(0., 0.), (0.15, 0.9), (0.85, 0.9), (1., 0.)],
            ),
            sprite: Some(Sprite::Soft),
            ..Emitter::default()
        },
        Kind::FrostGlint => glints([1.6, 2.6, 3.6], 0.3, [0.25, 0.5]),
        Kind::FrostFlash => flash([0.45, 0.9, 1.4], 1.7),
        Kind::Arc => Emitter {
            capacity: 96,
            origin: ball(0.12),
            // A slow drift every way turns each crackle its own way.
            motion: outward([0.05, 0.3]),
            lifetime: [0.09, 0.2],
            age: [0., 0.05],
            size_over_life: grow(0.7, 1.15),
            color_over_life: fade([3.4, 3.4, 6.], &[(0., 1.), (0.7, 0.9), (1., 0.)]),
            sprite: Some(Sprite::Arcs),
            along_velocity: true,
            additive: true,
            ..Emitter::default()
        },
        Kind::ArcSpark => sparks([5., 5., 9.], 0.16, [2., 7.]),
        Kind::ArcFlash => Emitter {
            lifetime: [0.12, 0.12],
            ..flash([0.8, 0.8, 1.7], 1.8)
        },
        Kind::HolyFlash => flash([1.3, 1., 0.42], 1.8),
        Kind::HolyStar => glints([4.2, 3.2, 1.3], 0.55, [0.3, 0.6]),
        Kind::HolyMote => motes([3.6, 2.6, 0.9], 0.1, [0.6, 1.2]),
        Kind::ShadowSmoke => Emitter {
            capacity: 192,
            lit: false,
            motion: between([-0.3, 0.05, -0.3], [0.3, 0.55, 0.3]),
            ..haze(
                Sprite::Wisp,
                [0.07, 0.03, 0.11],
                0.8,
                [0.5, 1.1],
                [0.4, 0.95],
            )
        },
        Kind::ShadowGlow => Emitter {
            capacity: 192,
            lit: false,
            additive: true,
            ..haze(
                Sprite::Wisp,
                [0.85, 0.28, 2.2],
                0.85,
                [0.35, 0.75],
                [0.25, 0.6],
            )
        },
        Kind::ShadowMote => motes([2., 0.7, 4.4], 0.085, [0.4, 0.9]),
        Kind::ShadowFlash => flash([0.5, 0.16, 1.3], 1.6),
        Kind::SoulMote => Emitter {
            capacity: 256,
            origin: ball(0.08),
            motion: Motion::Cone {
                direction: [0., 0., 1.],
                spread: 0.12,
                speed: [1.5, 1.75],
            },
            lifetime: [0.5, 0.75],
            accel: [0., 0., 0.],
            ..motes([1., 3.2, 1.1], 0.13, [0.5, 0.75])
        },
        Kind::ArcaneFlash => flash([0.7, 0.42, 1.5], 1.7),
        Kind::ArcaneStar => glints([2.6, 1.7, 4.6], 0.42, [0.3, 0.6]),
        Kind::ArcaneMote => motes([2., 1.2, 4.], 0.08, [0.4, 0.9]),
        Kind::Leaf => Emitter {
            capacity: 160,
            origin: ball(0.25),
            motion: outward([0.8, 2.8]),
            lifetime: [0.7, 1.5],
            age: [0., 0.6],
            color: [[0.25, 0.5, 0.1, 1.], [0.55, 0.75, 0.2, 1.]],
            accel: [0.1, -1.4, 0.],
            size_over_life: grow(0.16, 0.13),
            color_over_life: fade([1.; 3], &[(0., 1.), (0.8, 1.), (1., 0.)]),
            sprite: Some(Sprite::Leaf),
            lit: true,
            ..Emitter::default()
        },
        Kind::NatureMote => motes([1.1, 3.4, 0.6], 0.1, [0.4, 0.9]),
        Kind::NatureFlash => flash([0.35, 1., 0.2], 1.5),
        Kind::HealMote => Emitter {
            motion: between([-0.12, 0.7, -0.12], [0.12, 1.6, 0.12]),
            ..motes([1.7, 3.4, 1.1], 0.11, [0.7, 1.3])
        },
        Kind::HealStar => glints([2.4, 3.6, 1.7], 0.32, [0.35, 0.7]),
        Kind::PoisonMist => Emitter {
            capacity: 128,
            motion: between([-0.4, 0.05, -0.4], [0.4, 0.4, 0.4]),
            ..haze(
                Sprite::Wisp,
                [0.36, 0.72, 0.12],
                0.85,
                [0.8, 1.9],
                [0.7, 1.5],
            )
        },
        Kind::PoisonDrop => Emitter {
            capacity: 128,
            origin: ball(0.1),
            motion: up(0.9, [0.6, 2.2]),
            lifetime: [0.35, 0.7],
            accel: [0., -7., 0.],
            size_over_life: vec![(0., [0.15, 0.1]), (1., [0.12, 0.05])],
            color_over_life: fade([0.9, 2.2, 0.3], &[(0., 1.), (0.8, 0.9), (1., 0.)]),
            sprite: Some(Sprite::Soft),
            along_velocity: true,
            ..Emitter::default()
        },
        Kind::PoisonFlash => flash([0.35, 0.9, 0.12], 1.9),
        Kind::BoneChip => Emitter {
            motion: between([-0.3, -0.2, -0.3], [0.3, 0.3, 0.3]),
            lifetime: [0.3, 0.5],
            accel: [0.; 3],
            color_over_life: fade([1.; 3], &[(0., 0.), (0.2, 1.), (0.8, 1.), (1., 0.)]),
            ..chips(
                Sprite::Bone,
                [[0.72, 0.66, 0.52], [0.88, 0.84, 0.72]],
                [0.36; 2],
                ONE,
            )
        },
        Kind::Dust => Emitter {
            motion: outward([0.5, 2.]),
            ..haze(
                Sprite::Wisp,
                [0.44, 0.37, 0.28],
                0.85,
                [0.9, 2.2],
                [0.6, 1.1],
            )
        },
        Kind::RockSpike => Emitter {
            capacity: 96,
            origin: Origin::Box([[-0.1, 0.12, -0.1], [0.1, 0.3, 0.1]]),
            motion: up(0.55, [0.02, 0.05]),
            lifetime: [0.8, 1.3],
            size_over_life: vec![
                (0., [0.1, 0.2]),
                (0.08, [1.15, 1.35]),
                (0.75, [1.1, 1.3]),
                (1., [0.3, 0.4]),
            ],
            color: [[0.17, 0.14, 0.11, 1.], [0.32, 0.27, 0.21, 1.]],
            color_over_life: fade([1.; 3], &[(0., 1.), (0.8, 1.), (1., 0.)]),
            sprite: Some(Sprite::Shard),
            along_velocity: true,
            lit: true,
            ..Emitter::default()
        },
        Kind::DustWisp => haze(
            Sprite::Wisp,
            [0.46, 0.4, 0.31],
            0.45,
            [0.6, 1.6],
            [0.7, 1.4],
        ),
        Kind::Clod => chips(
            Sprite::Shard,
            [[0.13, 0.1, 0.07], [0.26, 0.2, 0.14]],
            [0.17, 0.26],
            [2., 6.],
        ),
        Kind::SmokeCloud => Emitter {
            capacity: 128,
            motion: between([-0.25, 0., -0.25], [0.25, 0.25, 0.25]),
            ..haze(
                Sprite::Wisp,
                [0.52, 0.52, 0.51],
                0.85,
                [2.1, 3.1],
                [1.1, 1.9],
            )
        },
        Kind::FuseSpark => Emitter {
            lifetime: [0.1, 0.28],
            ..sparks([8., 5., 1.6], 0.07, [0.6, 1.8])
        },
        Kind::HitFlash => Emitter {
            lifetime: [0.1, 0.1],
            ..flash([2., 1.5, 1.], 0.6)
        },
        Kind::MetalSpark => sparks([8., 5.6, 2.6], 0.14, [2., 6.5]),
        Kind::HitDrop => Emitter {
            lifetime: [0.25, 0.5],
            sprite: Some(Sprite::Soft),
            ..chips(
                Sprite::Soft,
                [[0.22, 0.02, 0.014], [0.42, 0.045, 0.03]],
                [0.14, 0.075],
                [1.2, 3.4],
            )
        },
        Kind::WoodChip => chips(
            Sprite::Shard,
            [[0.3, 0.19, 0.1], [0.5, 0.35, 0.2]],
            [0.17, 0.1],
            [1.6, 4.6],
        ),
        Kind::StrawChip => chips(
            Sprite::Shard,
            [[0.55, 0.42, 0.17], [0.75, 0.6, 0.28]],
            [0.2, 0.045],
            [1.2, 3.4],
        ),
        Kind::HitDust => Emitter {
            capacity: 64,
            ..haze(Sprite::Wisp, [0.5, 0.45, 0.38], 0.4, [0.3, 0.8], [0.3, 0.6])
        },
        Kind::WarnGlint => Emitter {
            origin: Origin::Box([[0.; 3]; 2]),
            motion: between([0.; 3], [0.; 3]),
            ..glints([4., 3.2, 1.9], 1.1, [0.32, 0.32])
        },
        Kind::DizzyStar => Emitter {
            origin: Origin::Box([[0.; 3]; 2]),
            motion: between([0.; 3], [0.; 3]),
            color_over_life: fade([3.2, 2.5, 0.8], &[(0., 0.9), (1., 0.)]),
            size_over_life: vec![(0., [0.24; 2]), (1., [0.1; 2])],
            ..glints([1.; 3], 0.24, [0.16, 0.16])
        },
    };
    Emitter {
        rate: 0.,
        active: false,
        seed: 0x5BE1_1000 ^ (kind.index() as u32).wrapping_mul(0x9E37_79B9),
        ..described
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_keeps_its_number_and_an_emitter_both_renderers_take() {
        for (index, &kind) in Kind::ALL.iter().enumerate() {
            assert_eq!(kind.index(), index);
            let e = emitter(kind);
            assert!(!e.active && e.rate == 0. && e.capacity > 0, "{kind:?}");
            // render-engine's and three-lighting's limit.
            assert!((1..=8).contains(&e.size_over_life.len()), "{kind:?}");
            assert!((1..=8).contains(&e.color_over_life.len()), "{kind:?}");
            assert!(
                e.lifetime[0] > 0. && e.lifetime[1] < 2.,
                "{kind:?} is over soon"
            );
            assert!(e.age[1] < e.lifetime[0], "{kind:?} is born alive");
        }
    }
}
