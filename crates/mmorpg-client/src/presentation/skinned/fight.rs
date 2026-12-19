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
use std::sync::Arc;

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

impl Model {
    pub(in crate::presentation) fn fight_pose(
        &self,
        fight: &CombatPose,
        layers: &[Layer],
        figure: Figure,
    ) -> Option<Posed> {
        if matches!(fight,CombatPose::Player(p) if p.at_rest)
            && layers.iter().any(|layer| {
                ["Climb", "Ladder", "Rope", "Mantle", "Emote_"]
                    .iter()
                    .any(|part| layer.clip.contains(part))
            })
        {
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

#[cfg(test)]
mod tests {
    use super::*;
    use mmorpg_core::{FightMotion, FightPose, PlayerClass, Sex};
    use mmorpg_presentation::units::appearance::PlayerLook;

    #[test]
    fn both_dressed_figures_follow_the_projected_palm() {
        mmorpg_core::greyhaven_vale::install();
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
            for motion in [FightMotion::Frame(16), FightMotion::Angles([0; 25])] {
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
