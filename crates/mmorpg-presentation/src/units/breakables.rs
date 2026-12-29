//! Breakable props and their debris (#288): procedural crates, barrels, powder barrels and fence
//! sections standing where the zone says, and the pieces the zone throws when one breaks. The
//! shapes match the zone's piece table (`mmorpg_core::debris_pieces`), so a broken crate's
//! panels are the panels it was built from. Placeholder shapes until the clients load
//! asset-tooling's `greyhaven-starter` debris pieces.
use mmorpg_core::{DebrisView, EXPLOSION_RADIUS_UNITS, PropKind, debris_pieces};

use super::kit::{Frame, Primitive, Resources, child, qa, qm};
use crate::{Draw, geometry::metres};

const WOOD: u32 = 0x8a6a45;
const DARK_WOOD: u32 = 0x5e4630;
const IRON: u32 = 0x4b4d52;
const POWDER: u32 = 0x9c3324;
const ROCK: u32 = 0x8c8678;
const DARK_ROCK: u32 = 0x5a5650;

/// The colour of `kind`'s piece `index`.
fn piece_color(kind: PropKind, index: usize) -> u32 {
    match kind {
        // A movable crate (#58) is darker banded timber.
        PropKind::HeavyCrate => {
            if index < 2 {
                IRON
            } else {
                DARK_WOOD
            }
        }
        PropKind::Crate => {
            if index < 2 {
                DARK_WOOD
            } else {
                WOOD
            }
        }
        PropKind::Barrel => {
            if index < 6 {
                WOOD
            } else {
                DARK_WOOD
            }
        }
        PropKind::ExplosiveBarrel => {
            if index < 6 {
                POWDER
            } else {
                DARK_WOOD
            }
        }
        PropKind::Fence => {
            if index < 2 {
                DARK_WOOD
            } else {
                WOOD
            }
        }
        PropKind::Boulder => ROCK,
        PropKind::TrainingDummy => WOOD,
    }
}

/// A rolling boulder (#299): a stand-in rock sphere of `radius` metres around its centre, with
/// a few darker lumps that make its roll read. The zone's rotation stays canonical physics
/// state; the drawn roll follows the boulder's place on the ground, so both clients agree
/// without a dedicated wire field.
fn boulder(resources: &mut Resources, id: &str, centre: Frame, radius: f64) -> Vec<Draw> {
    let roll = qm(qa(2, -centre.p[0] / radius), qa(0, centre.p[2] / radius));
    let body = Frame {
        p: centre.p,
        q: qm(centre.q, roll),
    };
    let mut draws =
        vec![resources.primitive(format!("{id}-rock"), Primitive::Ball(radius), ROCK, body)];
    for (index, point) in [
        [0.0, 1.0, 0.0],
        [1.0, 0.0, 0.0],
        [0.0, -0.7, 0.7],
        [-0.7, 0.0, -0.7],
    ]
    .into_iter()
    .enumerate()
    {
        let offset = point.map(|axis: f64| axis * radius * 0.92);
        draws.push(resources.primitive(
            format!("{id}-lump-{index}"),
            Primitive::Ball(radius * 0.28),
            DARK_ROCK,
            child(body, offset, qa(1, 0.)),
        ));
    }
    draws
}

pub(super) const ROUNDEL_HEIGHT: f64 = 0.63;
pub(super) const ROUNDEL_RADIUS: f64 = 0.113;
pub(super) const ROUNDEL_FACE: f64 = 0.168;

/// The dressed scarecrow is a settlement-kit placement in the world. The standing unit
/// carries its target roundel and, on the guarded target, plate over its hat, chest and arms.
pub fn training_target(
    resources: &mut Resources,
    id: &str,
    root: Frame,
    template: &mmorpg_core::CreatureTemplate,
) -> Vec<Draw> {
    let h = metres(template.half_extents[1]) * 2.;
    let armored = template.id == mmorpg_greyhaven::greyhaven_vale::units::templates::ARMORED_DUMMY;
    let mut draws = Vec::new();
    if armored {
        let steel = 0x7d8b99;
        let edge = 0xa2aab0;
        let shaded = 0x3c4650;
        for (name, p, shape, colour) in [
            (
                "helm",
                [0., 0.88, 0.],
                Primitive::Post(h * 0.136, h * 0.14),
                steel,
            ),
            (
                "helmet-brim",
                [0., 0.89, 0.],
                Primitive::Post(h * 0.153, h * 0.027),
                edge,
            ),
            (
                "visor",
                [0., 0.865, 0.131],
                Primitive::Box([h * 0.17, h * 0.018, h * 0.012]),
                shaded,
            ),
            (
                "nose-guard",
                [0., 0.852, 0.143],
                Primitive::Box([h * 0.018, h * 0.075, h * 0.015]),
                edge,
            ),
            (
                "cuirass",
                [0., 0.63, 0.],
                Primitive::Box([h * 0.29, h * 0.27, h * 0.26]),
                steel,
            ),
            (
                "waist-band",
                [0., 0.512, 0.],
                Primitive::Box([h * 0.30, h * 0.025, h * 0.264]),
                shaded,
            ),
            (
                "left-pauldron",
                [-0.19, 0.72, 0.],
                Primitive::Ball(h * 0.105),
                steel,
            ),
            (
                "right-pauldron",
                [0.19, 0.72, 0.],
                Primitive::Ball(h * 0.105),
                steel,
            ),
        ] {
            draws.push(resources.primitive(
                format!("{id}-{name}"),
                shape,
                colour,
                child(root, p.map(|axis| axis * h), qa(1, 0.)),
            ));
        }
    }
    for (name, radius, depth, colour) in [
        ("roundel", ROUNDEL_RADIUS, 0.152, 0xd7b77d),
        ("ring", 0.082, 0.157, 0x9e422e),
        ("bullseye", 0.044, ROUNDEL_FACE - 0.006, 0xe2c893),
    ] {
        draws.push(resources.primitive(
            format!("{id}-{name}"),
            Primitive::Post(h * radius, h * 0.012),
            colour,
            child(
                root,
                [0., h * ROUNDEL_HEIGHT, h * depth],
                qa(0, std::f64::consts::FRAC_PI_2),
            ),
        ));
    }
    draws
}

/// A standing prop: its pieces assembled about its body centre, `half_height` above the feet
/// `root` (turned by its yaw), plus iron hoops on barrels.
pub fn standing(
    resources: &mut Resources,
    id: &str,
    root: Frame,
    kind: PropKind,
    half_height: f64,
) -> Vec<Draw> {
    let centre = child(root, [0., half_height, 0.], qa(1, 0.));
    if kind == PropKind::Boulder {
        return boulder(resources, id, centre, half_height);
    }
    let mut draws: Vec<Draw> = debris_pieces(kind)
        .iter()
        .enumerate()
        .map(|(index, piece)| {
            let turn = f64::from(piece.yaw) / 65_536. * std::f64::consts::TAU;
            resources.primitive(
                format!("{id}-piece-{index}"),
                Primitive::Box(piece.half_extents.map(metres).map(|half| half * 2.)),
                piece_color(kind, index),
                child(centre, piece.offset.map(metres), qa(1, turn)),
            )
        })
        .collect();
    if matches!(kind, PropKind::Barrel | PropKind::ExplosiveBarrel) {
        for (index, y) in [-0.3, 0.3].into_iter().enumerate() {
            draws.push(resources.primitive(
                format!("{id}-hoop-{index}"),
                Primitive::Post(0.31, 0.05),
                IRON,
                child(centre, [0., y, 0.], qa(1, 0.)),
            ));
        }
    }
    draws
}

/// One flying or settled piece at its rendered centre, and a fireball over a powder barrel's
/// pieces for the first third of a second.
pub fn piece(resources: &mut Resources, view: &DebrisView, centre: [f32; 3]) -> Vec<Draw> {
    let Some(table) = debris_pieces(view.kind).get(usize::from(view.piece)) else {
        return Vec::new();
    };
    let q = view.rotation.map(|axis| f64::from(axis) / 32_767.);
    let frame = Frame {
        p: centre.map(f64::from),
        q,
    };
    let id = format!("debris-{}", view.id);
    let mut draws = vec![resources.primitive(
        format!("{id}-piece"),
        Primitive::Box(table.half_extents.map(metres).map(|half| half * 2.)),
        piece_color(view.kind, usize::from(view.piece)),
        frame,
    )];
    if view.kind == PropKind::ExplosiveBarrel && view.age < 10 {
        let mut flash = resources.primitive(
            format!("{id}-flash"),
            Primitive::Ball(0.7),
            0xffa23a,
            Frame {
                p: frame.p,
                q: qa(1, 0.),
            },
        );
        flash.material.emissive = [1.0, 0.55, 0.15];
        flash.material.unlit = true;
        flash.material.opacity = 0.9 * (1. - f32::from(view.age) / 10.);
        draws.push(flash);
    }
    draws
}

/// A selected powder barrel's blast reach (#954): a ring of dashes on the ground at the zone's
/// explosion radius about its feet, so a player aiming at it sees who it would catch. The zone
/// still decides every hit, cover included.
pub fn blast_ring(resources: &mut Resources, id: &str, feet: [f64; 3]) -> Vec<Draw> {
    const DASHES: u32 = 32;
    let radius = metres(EXPLOSION_RADIUS_UNITS);
    (0..DASHES)
        .map(|index| {
            let a = f64::from(index) / f64::from(DASHES) * std::f64::consts::TAU;
            let mut dash = resources.primitive(
                format!("{id}-blast-{index}"),
                Primitive::Box([0.55, 0.04, 0.1]),
                0xff7a2a,
                Frame {
                    p: [
                        feet[0] + a.sin() * radius,
                        feet[1] + 0.05,
                        feet[2] + a.cos() * radius,
                    ],
                    q: qa(1, a + std::f64::consts::FRAC_PI_2),
                },
            );
            dash.material.unlit = true;
            dash.material.opacity = 0.8;
            dash
        })
        .collect()
}
