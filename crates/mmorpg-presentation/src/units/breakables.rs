//! Breakable props and their debris (#288): crates, barrels, powder barrels and fence sections
//! standing where the zone says, and the pieces the zone throws when one breaks, from the
//! `greyhaven-workings` kit ([`super::workings`]). Every piece of the zone's piece table
//! (`mmorpg_core::debris_pieces`) is a piece of the prop it comes from: a crate's panels, a
//! barrel's staves and heads. A prop that has been hit shows broken boards before it bursts.
use mmorpg_core::{DebrisView, EXPLOSION_RADIUS_UNITS, PropKind, debris_pieces};

use super::kit::{Frame, Primitive, Resources, child, qa, qm};
use super::workings::{self, Entry, Pieces};
use crate::{Draw, geometry::metres};

/// How much of an explosive barrel's flash is left after this many ticks: none.
const FLASH_TICKS: u8 = 10;

/// `kind` standing whole, or once hit.
fn whole(kind: PropKind, hit: bool) -> Option<Entry> {
    let [sound, cracked] = match kind {
        PropKind::Crate => [workings::CRATE, workings::CRATE_CRACKED],
        PropKind::HeavyCrate => [workings::HEAVY_CRATE, workings::HEAVY_CRATE_CRACKED],
        PropKind::Barrel => [workings::BARREL, workings::BARREL_CRACKED],
        PropKind::ExplosiveBarrel => [workings::POWDER_BARREL, workings::POWDER_BARREL_CRACKED],
        PropKind::Fence => [workings::FENCE, workings::FENCE_CRACKED],
        PropKind::Boulder => [workings::BOULDER; 2],
        PropKind::TrainingDummy => return None,
    };
    Some(if hit { cracked } else { sound })
}

/// The kit piece `kind`'s debris piece `index` is, and its own turn about the vertical: the far
/// panels show their outer face too.
fn part(kind: PropKind, index: usize) -> Option<(Entry, f64)> {
    let crates = |lid, end, side| match index {
        0 | 1 => (lid, 0.),
        2 => (end, 0.),
        3 => (end, std::f64::consts::PI),
        4 => (side, 0.),
        _ => (side, std::f64::consts::PI),
    };
    let barrel = |stave, lid| (if index < 6 { stave } else { lid }, 0.);
    Some(match kind {
        PropKind::Crate => crates(
            workings::CRATE_LID,
            workings::CRATE_END,
            workings::CRATE_SIDE,
        ),
        PropKind::HeavyCrate => crates(
            workings::HEAVY_CRATE_LID,
            workings::HEAVY_CRATE_END,
            workings::HEAVY_CRATE_SIDE,
        ),
        PropKind::Barrel => barrel(workings::BARREL_STAVE, workings::BARREL_LID),
        PropKind::ExplosiveBarrel => {
            barrel(workings::POWDER_BARREL_STAVE, workings::POWDER_BARREL_LID)
        }
        PropKind::Fence if index < 2 => (workings::FENCE_POST, 0.),
        PropKind::Fence => (workings::FENCE_RAIL, 0.),
        PropKind::Boulder | PropKind::TrainingDummy => return None,
    })
}

pub(super) const ROUNDEL_HEIGHT: f64 = 0.63;
pub(super) const ROUNDEL_RADIUS: f64 = 0.113;
pub(super) const ROUNDEL_FACE: f64 = 0.168;

/// The dressed scarecrow is a settlement-kit placement in the world. The standing unit
/// carries its target roundel and, on the guarded target, plate over its hat, chest and arms.
pub(super) fn training_target(
    pieces: &mut Pieces<'_>,
    id: &str,
    root: Frame,
    template: &mmorpg_core::CreatureTemplate,
) {
    let scale = [metres(template.half_extents[1]) * 2.; 3];
    if template.id == mmorpg_greyhaven::greyhaven_vale::units::templates::ARMORED_DUMMY {
        pieces.body(
            &format!("{id}-armour"),
            workings::TARGET_ARMOUR,
            root,
            scale,
        );
    }
    pieces.body(id, workings::TARGET_ROUNDEL, root, scale);
}

/// A standing prop about its body centre, `half_height` above the feet `root` (turned by its
/// yaw), with `health` percent left. A boulder's roll follows its place on the ground (#299): the
/// zone's rotation stays canonical physics state, and both clients agree without a wire field.
pub(super) fn standing(
    pieces: &mut Pieces<'_>,
    id: &str,
    root: Frame,
    kind: PropKind,
    half_height: f64,
    health: u8,
) {
    let Some(entry) = whole(kind, health < 100) else {
        return;
    };
    let mut centre = child(root, [0., half_height, 0.], qa(1, 0.));
    let mut scale = [1.; 3];
    if kind == PropKind::Boulder {
        let roll = qm(
            qa(2, -centre.p[0] / half_height),
            qa(0, centre.p[2] / half_height),
        );
        centre.q = qm(centre.q, roll);
        scale = [half_height / 0.7; 3];
    }
    pieces.body(id, entry, centre, scale);
}

/// One flying or settled piece at its rendered centre, and a fireball over a powder barrel's
/// pieces for the first third of a second.
pub(super) fn piece(pieces: &mut Pieces<'_>, view: &DebrisView, centre: [f32; 3]) {
    let index = usize::from(view.piece);
    if index >= debris_pieces(view.kind).len() {
        return;
    }
    let Some((entry, turn)) = part(view.kind, index) else {
        return;
    };
    let frame = Frame {
        p: centre.map(f64::from),
        q: view.rotation.map(|axis| f64::from(axis) / 32_767.),
    };
    let id = format!("debris-{}", view.id);
    pieces.put(
        || format!("{id}-piece"),
        entry,
        child(frame, [0.; 3], qa(1, turn)),
    );
    if view.kind == PropKind::ExplosiveBarrel && view.age < FLASH_TICKS {
        let mut flash = pieces.resources.primitive(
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
        flash.material.opacity = 0.9 * (1. - f32::from(view.age) / f32::from(FLASH_TICKS));
        pieces.draws.push(flash);
    }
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
