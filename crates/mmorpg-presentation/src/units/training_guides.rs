//! Depth-tested practice geometry shared by the native and browser renderers.
use std::sync::Arc;

use mmorpg_client_model::training;
use mmorpg_core::{ZoneContent, ZoneSnapshot};

use super::kit::{Frame, IQ, model};
use crate::{
    Draw, Material,
    colour::rgb,
    geometry::{Geometry, add, box_shape, cross, length, norm, on_face, sub},
};

#[derive(Default)]
pub(super) struct Guides {
    shown: bool,
    tick: Option<u64>,
    lines: Option<training::Geometry>,
    draw: Option<Draw>,
    revision: u64,
}

impl Guides {
    pub(super) fn set_shown(&mut self, shown: bool) {
        self.shown = shown;
        if !shown {
            self.clear();
        }
    }

    pub(super) fn clear(&mut self) {
        self.tick = None;
        self.lines = None;
        self.draw = None;
    }

    pub(super) fn append(
        &mut self,
        snapshot: &ZoneSnapshot,
        content: &ZoneContent,
        draws: &mut Vec<Draw>,
    ) {
        if !self.shown || snapshot.viewer.training.is_none() {
            self.clear();
            return;
        }
        if self.tick != Some(snapshot.tick) {
            self.tick = Some(snapshot.tick);
            let lines = training::geometry(snapshot, content);
            if self.lines.as_ref() != Some(&lines) {
                self.revision += 1;
                let mesh = mesh(&lines);
                self.draw = (!mesh.indices.is_empty()).then(|| Draw {
                    id: "fx-training-guides".into(),
                    resource_key: format!("training-guides:{}", self.revision),
                    geometry: Arc::new(mesh),
                    model: model(Frame { p: [0.; 3], q: IQ }, [1.; 3]),
                    material: Material {
                        color: [1.; 3],
                        emissive: [0.; 3],
                        opacity: 1.,
                        unlit: true,
                        double_sided: false,
                        ground: None,
                        water: None,
                    },
                });
                self.lines = Some(lines);
            }
        }
        draws.extend(self.draw.iter().cloned());
    }
}

fn mesh(lines: &training::Geometry) -> Geometry {
    let prism = box_shape();
    let mut mesh = Geometry::default();
    for (lines, colour) in [
        (&lines.targets, 0x67ea92),
        (&lines.selected, 0xffd75e),
        (&lines.strikes, 0xff906b),
    ] {
        for &[a, b] in lines {
            let a = a.map(f64::from);
            let b = b.map(f64::from);
            let delta = sub(b, a);
            let distance = length(delta);
            if distance <= 1e-5 {
                continue;
            }
            let along = norm(delta);
            let up = if along[1].abs() < 0.9 {
                [0., 1., 0.]
            } else {
                [1., 0., 0.]
            };
            let up = norm(cross(along, up));
            let centre = add(a, b).map(|axis| axis * 0.5);
            mesh.add(
                &prism,
                on_face(centre, up, along, [0.01, 0.01, distance * 0.5]),
            );
        }
        mesh.colors.resize(mesh.p.len(), rgb(colour).map(f64::from));
    }
    mesh
}
