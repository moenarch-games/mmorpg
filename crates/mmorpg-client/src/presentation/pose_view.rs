//! Page camera visibility and held imported poses. Placement still follows the sampled unit.
use super::{CameraView, skinned, unit_body};
use crate::world::SceneDraw;
use mmorpg_presentation::units::{ImportedUnit, imported::Layer, kit};
use three_d_animation::Mat4;

pub(super) struct PoseView {
    planes: [[f32; 4]; 4],
    eye: [f32; 3],
}

impl PoseView {
    pub fn new(view: CameraView, viewport: [u32; 2]) -> Option<Self> {
        let m = crate::graphics::scene_camera(view, viewport)
            .ok()?
            .view_projection_matrix()
            .elements;
        // The camera's four side planes, normalized so the padding is in world metres.
        let planes = std::array::from_fn(|i| {
            let sign = if i % 2 == 0 { 1. } else { -1. };
            let plane: [f32; 4] = std::array::from_fn(|c| m[c * 4 + 3] + sign * m[c * 4 + i / 2]);
            let length = plane[0].hypot(plane[1]).hypot(plane[2]);
            plane.map(|v| v / length)
        });
        Some(Self {
            planes,
            eye: view.eye,
        })
    }

    pub fn unit_interval(&self, unit: &ImportedUnit) -> Option<f64> {
        self.interval(unit.root.p.map(|v| v as f32), unit.height as f32 + 2.)
    }

    pub fn interval(&self, p: [f32; 3], radius: f32) -> Option<f64> {
        if self
            .planes
            .iter()
            .any(|[x, y, z, w]| x * p[0] + y * p[1] + z * p[2] + w < -radius)
        {
            return None;
        }
        let [x, y, z] = std::array::from_fn(|i| p[i] - self.eye[i]);
        let squared = x * x + y * y + z * z;
        Some(if squared < 18. * 18. {
            0.
        } else if squared < 45. * 45. {
            1. / 20.
        } else {
            1. / 8.
        })
    }
}

pub(super) type Body = (
    &'static skinned::Model,
    Mat4,
    skinned::Posed,
    Vec<SceneDraw>,
);

pub(super) struct HeldUnit {
    source: ImportedUnit,
    pub body: Body,
    sampled: f64,
    pub seen: u64,
    /// The detail its held items were drawn at (#1699).
    detail: Option<skinned::ItemDetail>,
}

impl HeldUnit {
    pub fn sample(
        unit: &ImportedUnit,
        seconds: f64,
        seen: u64,
        detail: Option<skinned::ItemDetail>,
    ) -> Option<Self> {
        let mut source = unit.clone();
        source.root = kit::Frame {
            p: [0.; 3],
            q: kit::IQ,
        };
        let (Some(body), true) =
            crate::bundled::attempt(|| skinned::with_item_detail(detail, || unit_body(&source)))
        else {
            return None;
        };
        Some(Self {
            source,
            body,
            sampled: seconds,
            seen,
            detail,
        })
    }

    pub fn holds(
        &self,
        unit: &ImportedUnit,
        seconds: f64,
        interval: f64,
        detail: Option<skinned::ItemDetail>,
    ) -> bool {
        let old = &self.source;
        let layers = &unit.animation.layers;
        let resting = settled_idle(unit.kind.clips().idle, &old.animation.layers, layers);
        same_art(old, unit)
            && old.fight == unit.fight
            && self.detail == detail
            && old.height == unit.height
            && old.tint == unit.tint
            && old.bow == unit.bow
            && old.aim == unit.aim
            && old.animation.carry == unit.animation.carry
            && old.animation.channel == unit.animation.channel
            && (((resting || old.animation.layers == *layers) && old.swing == unit.swing)
                || (seconds - self.sampled < interval
                    && old.animation.lower.0 == unit.animation.lower.0
                    && old.animation.upper.0 == unit.animation.upper.0))
    }
}

/// A settled idle can hold its sample as its clock advances. Chores, grazing,
/// casts and blends into idle continue to use their authored animation.
fn settled_idle(idle: &str, old: &[Layer], new: &[Layer]) -> bool {
    !new.is_empty()
        && new.len() == old.len()
        && new.iter().zip(old).all(|(a, b)| {
            a.clip == idle && b.clip == idle && a.mask == b.mask && a.weight == b.weight
        })
}

pub(super) struct HeldAnimal {
    pub seen: u64,
    pub sampled: f64,
    pub layer: mmorpg_presentation::units::imported::Layer,
    pub draws: Vec<SceneDraw>,
}

/// Art needed for a projected body is independent of its camera visibility and clip time.
pub(super) fn same_art(old: &ImportedUnit, unit: &ImportedUnit) -> bool {
    old.kind == unit.kind
        && old.level == unit.level
        && old.resident == unit.resident
        && old.variety == unit.variety
        && old.look == unit.look
        && old.outfit == unit.outfit
        && old.loadout == unit.loadout
        && old.headwear == unit.headwear
        && old.animation.carry.chore == unit.animation.carry.chore
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_a_settled_idle_holds_while_its_clock_advances() {
        let start = Layer::single("Idle", 0.);
        let later = Layer::single("Idle", 0.6);
        assert!(settled_idle("Idle", &[start], &[later]));
        assert!(!settled_idle(
            "Idle",
            &[start],
            &[Layer {
                weight: 0.5,
                ..later
            }]
        ));
        assert!(!settled_idle(
            "Idle",
            &[start],
            &[Layer::single("Graze", 0.6)]
        ));
    }
}
