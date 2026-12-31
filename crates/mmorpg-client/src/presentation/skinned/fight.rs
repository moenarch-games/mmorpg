//! Dressed players in the native and WebGPU worlds. The rig is bound once per model.
//! Fitted joints and ordinary clip joints feed one palette and the same equipment sockets.
use super::{
    Figure, Frame, IDENTITY, Model, Posed, garments, mul, rotation_of, socket_transform, trs,
    walked,
};
use mmorpg_presentation::units::{
    fight_rig::{BIND_HEIGHT, Bind, CombatPose, JOINTS},
    imported::Layer,
};
use std::sync::{Arc, OnceLock};

pub(super) struct Rig {
    bind: Bind,
    indices: Vec<Option<usize>>,
    scales: [f32; 18],
    origin: [f32; 3],
    scale: f64,
}

fn translation(m: &[f32; 16]) -> [f32; 3] {
    [m[12], m[13], m[14]]
}

impl Rig {
    fn new(model: &Model, figure: Figure) -> Option<Arc<Self>> {
        let sockets = garments::sockets(figure)?;
        let socket = |name| socket_transform(sockets, name).map(|(_, m)| m.elements);
        let rest = model.globals_of(&model.rest);
        let origin = [model.centre[0], model.floor, model.centre[1]];
        let scale = mmorpg_presentation::units::garments::figure_scale(f64::from(BIND_HEIGHT))
            * f64::from(model.lift);
        let mut indices = vec![None; rest.len()];
        let mut scales = [1.; 18];
        let mut joints = [Frame {
            p: [0.; 3],
            q: [0., 0., 0., 1.],
        }; 18];
        for (i, name) in JOINTS.iter().enumerate() {
            let node = model.node(name)?;
            indices[node] = Some(i);
            let m = &rest[node];
            scales[i] = m[0].hypot(m[1]).hypot(m[2]);
            joints[i] = Frame {
                p: std::array::from_fn(|k| f64::from(m[12 + k] - origin[k]) * scale),
                q: rotation_of(m).map(f64::from),
            };
        }
        let right = socket("hand_r.weapon")?;
        let left = socket("hand_l.weapon")?;
        let bind = Bind {
            joints,
            grips: std::array::from_fn(|hand| {
                translation(&[right, left][hand])
                    .map(|v| f64::from(v * scales[8 + 3 * hand]) * scale)
            }),
            sockets: [right, socket("hand_l.shield")?].map(|m| rotation_of(&m).map(f64::from)),
        };
        Some(Arc::new(Self {
            bind,
            indices,
            scales,
            origin,
            scale,
        }))
    }
}

fn hands_free(fight: &CombatPose, layers: &[Layer]) -> bool {
    matches!(fight,CombatPose::Player(p) if p.at_rest)
        && layers.iter().any(|layer| {
            ["Climb", "Ladder", "Rope", "Mantle", "Emote_"]
                .iter()
                .any(|part| layer.clip.contains(part))
        })
}

impl Model {
    pub(in crate::presentation) fn fight_pose(
        &self,
        fight: &CombatPose,
        layers: &[Layer],
        figure: Figure,
    ) -> Option<Posed> {
        if hands_free(fight, layers) {
            return None;
        }
        let rig = self
            .fight_rig
            .get_or_init(|| Rig::new(self, figure))
            .as_ref()?;
        let fitted = rig.bind.fit(fight)?;
        let local = self.locals(layers);
        let mut globals = vec![IDENTITY; self.rest.len()];
        walked();
        for &n in &self.order {
            if let Some(i) = rig.indices[n]
                && let Some(frame) = fitted[i]
            {
                let t = std::array::from_fn(|k| rig.origin[k] + (frame.p[k] / rig.scale) as f32);
                globals[n] = trs(t, frame.q.map(|value| value as f32), [rig.scales[i]; 3]);
            } else {
                let m = trs(local[n].t, local[n].r, local[n].s);
                globals[n] = self.parents[n].map_or(m, |parent| mul(&globals[parent], &m));
            }
        }
        let palette = self.palette(&globals);
        Some(Posed { globals, palette })
    }
}

/// A model in its own grip frame. Resolve the release once per item, including the bow's skin.
struct Held {
    item: Model,
    inverse: three_d_animation::Mat4,
    reach: f64,
}

impl Held {
    fn get(key: &'static str) -> Option<&'static Self> {
        type Items =
            std::collections::HashMap<&'static str, (&'static str, OnceLock<Option<Held>>)>;
        static ITEMS: OnceLock<Items> = OnceLock::new();
        let items = ITEMS.get_or_init(|| {
            super::ranger_bundle::ENTRIES
                .iter()
                .filter_map(|&(id, path)| {
                    Some((id.strip_suffix("/default")?, (path, OnceLock::new())))
                })
                .collect()
        });
        let (path, cell) = items.get(key)?;
        if let Some(known) = cell.get() {
            return known.as_ref();
        }
        let files = super::ranger_bundle::files();
        if !files.ready(path) {
            return None;
        }
        cell.get_or_init(|| {
            let item = Model::parse_textured(&super::ranger_model(path), "").ok()?;
            let grip = item.joint("grip", &[])?;
            let inverse = grip.inverse()?;
            let tip = super::item_frame(path, "strike.tip")
                .map(|point| point[1])
                .filter(|y| *y > 0.);
            let reach = f64::from(tip.unwrap_or(item.floor + item.height - grip.elements[13]));
            Some(Self {
                item,
                inverse,
                reach,
            })
        })
        .as_ref()
    }
}

/// A weapon's +Y spans the strike line, a shield's +Z faces out of its disc.
/// All placements are relative to the same interpolated feet as the dressed body.
pub(in crate::presentation) fn draw_gear(
    imported: &mmorpg_presentation::units::ImportedUnit,
    pose: &CombatPose,
    body: &mut Vec<super::SceneDraw>,
) {
    use mmorpg_presentation::{
        geometry::{cross, dot, norm, sub},
        units::kit::{from_axes, model},
    };
    use three_d_animation::Mat4;
    let (parts, weapon, shield, bow) = match pose {
        CombatPose::Player(player) => {
            if hands_free(pose, &imported.animation.layers) {
                return;
            }
            let Some(skeleton) = player.local_skeleton() else {
                return;
            };
            let kit = mmorpg_core::fight_rules().kit(skeleton.arms, None);
            (
                skeleton.parts,
                skeleton.models.weapon,
                skeleton.models.shield,
                kit.kit.weapon.gear.kind == mmorpg_core::sim_fight::figure::GearKind::Bow,
            )
        }
        CombatPose::Foe(foe) => {
            let Some(kind) = foe.kind() else { return };
            let Some(parts) = foe.local_parts(kind.height()) else {
                return;
            };
            (
                parts,
                Some(mmorpg_presentation::units::fight_rig::foe_weapon(
                    foe.crossbow(),
                )),
                None,
                false,
            )
        }
    };
    let id = super::DrawKey::unit(imported.entity);
    let root = Mat4 {
        elements: model(imported.root, [1.; 3]),
    };
    let metres = |v: [f32; 3]| v.map(|a| f64::from(a) / f64::from(mmorpg_core::UNITS_PER_METRE));
    let mut draw = |held: &Held, index, p, x, y, z, scale| {
        let placement = Mat4 {
            elements: model(
                Frame {
                    p,
                    q: from_axes(x, y, z),
                },
                [scale; 3],
            ),
        };
        body.extend(held.item.draws_placed(
            &id.part(super::Part::Item(index)),
            root * placement * held.inverse,
            &[],
            imported.tint,
        ));
    };
    let across = |axis, reference| {
        let mut x = cross(axis, reference);
        if dot(x, x) < 1e-6 {
            x = cross(axis, [0., 1., 0.]);
        }
        if dot(x, x) < 1e-6 {
            x = cross(axis, [1., 0., 0.]);
        }
        norm(x)
    };
    if matches!(pose, CombatPose::Foe(foe) if foe.crossbow()) {
        // The stock runs along local +Z, from the trigger hand to the supporting hand.
        if let Some(held) = weapon.and_then(Held::get) {
            let grip = metres(parts.hand);
            let z = norm(sub(metres(parts.off), grip));
            let x = across(z, [0., -1., 0.]);
            draw(held, 0, grip, x, cross(z, x), z, 1.);
        }
        return;
    }
    if let Some(held) = weapon.and_then(Held::get).filter(|held| held.reach > 0.) {
        for (i, line) in [Some(parts.weapon), parts.weapon2].into_iter().enumerate() {
            let Some([base, tip]) = line.map(|line| line.map(metres)) else {
                continue;
            };
            let grip = metres(if bow || i == 1 { parts.off } else { parts.hand });
            let y = norm(sub(tip, base));
            let reach = dot(sub(tip, grip), y);
            if reach <= 0. {
                continue;
            }
            let arm = &parts.capsules[if bow || i == 1 { 5 } else { 3 }];
            let x = across(y, sub(metres(arm.b), metres(arm.a)));
            draw(held, i, grip, x, y, cross(x, y), reach / held.reach);
        }
    }
    if let (Some(held), Some(disc)) = (shield.and_then(Held::get), parts.shield) {
        let z = norm(disc.normal.map(f64::from));
        let x = across(z, [0., -1., 0.]);
        draw(held, 2, metres(disc.centre), x, cross(z, x), z, 1.);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mmorpg_core::{FightMotion, FightPose, PlayerClass, Sex};
    use mmorpg_presentation::units::appearance::PlayerLook;

    #[test]
    fn fighter_items_have_a_grip_and_measurable_reach() {
        for key in [
            "equipment.sword.footman",
            "equipment.bow.short",
            "equipment.mace.club",
            "equipment.spear.leaf",
            "equipment.shield.heater",
            "equipment.wand.bone",
        ] {
            let Some(held) = Held::get(key) else {
                assert_eq!(
                    std::env::var("MMORPG_ALLOW_MISSING_BUNDLES").as_deref(),
                    Ok("1"),
                    "missing {key}, run scripts/fetch-bundles.sh"
                );
                return;
            };
            assert!(held.reach > 0., "{key}");
        }
    }

    #[test]
    fn both_dressed_figures_follow_the_projected_palm() {
        mmorpg_greyhaven::greyhaven_vale::install();
        for sex in [Sex::Male, Sex::Female] {
            let look = PlayerLook::resolve(sex, None);
            let Some(dressed) = garments::dressed(Some(PlayerClass::Warden), [None; 4], None, look)
            else {
                assert_eq!(
                    std::env::var("MMORPG_ALLOW_MISSING_BUNDLES").as_deref(),
                    Ok("1"),
                    "run scripts/fetch-bundles.sh"
                );
                eprintln!("SKIPPED: missing Ranger bundle");
                return;
            };
            let model = dressed.model;
            for motion in [
                FightMotion::Frame(mmorpg_core::sim_fight::clip::Sample { frame: 16, lean: 0 }),
                FightMotion::Angles([0; 25]),
            ] {
                let pose = FightPose {
                    player: 1,
                    hands: [3, 0],
                    at_rest: false,
                    motion,
                };
                let body = model
                    .fight_pose(&CombatPose::Player(pose.clone()), &[], look.figure)
                    .expect("bound fighter");
                let hand = model.joint_posed("hand_r", &body).unwrap();
                let (_, socket) =
                    socket_transform(garments::sockets(look.figure).unwrap(), "hand_r.weapon")
                        .unwrap();
                let at = translation(&(hand * socket).elements);
                let rig = model.fight_rig.get().unwrap().as_ref().unwrap();
                let expected = pose.local_skeleton().unwrap().parts.hand;
                for i in 0..3 {
                    let actual = f64::from(at[i] - rig.origin[i]) * rig.scale;
                    assert!((actual - f64::from(expected[i]) / 100.).abs() < 0.001);
                }
            }
        }
    }
}
