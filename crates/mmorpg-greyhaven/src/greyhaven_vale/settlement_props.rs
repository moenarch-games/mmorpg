//! asset-tooling's `settlement.props` as they collide (#683, owner decision 2026-11-29): each
//! asset's solid proxies, one closed part each in its own frame (feet at y = 0, front toward +Z),
//! as the one collision generator, `content/greyhaven/authoring/collision.py`, writes them from
//! the kit's descriptor into the committed `content/collision/settlement-props.json`. The zone
//! only places them where its content puts the props: the villages' clutter
//! ([`super::village_props`]), the market square ([`super::market`]) and the walk-in houses'
//! furniture ([`super::cottages`]). A paper-thin proxy (a rug's) has no part: it is walked over.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use mmorpg_core::StaticMesh;
use mmorpg_core::trig::{self, TRIG_ONE, YAW_QUARTER_TURN};

/// One solid part of a prop, in units in the prop's frame.
#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Part {
    /// The descriptor's name for the proxy (`curb`, `post-left`).
    pub name: String,
    pub vertices: Vec<[i32; 3]>,
    pub triangles: Vec<[u32; 3]>,
}

#[derive(serde::Deserialize)]
struct Generated {
    assets: BTreeMap<String, Vec<Part>>,
}

static GENERATED: LazyLock<Generated> = LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../content/collision/settlement-props.json"
    ))
    .expect("committed settlement prop collision is valid")
});

/// The same of the kits whose assets a zone's sites place by name ([`crate::site`], #2118).
static KIT_PROPS: LazyLock<Generated> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../content/collision/kit-props.json"))
        .expect("committed kit prop collision is valid")
});

/// The solid parts of `asset` (`settlement.props.<name>`, or a site kit's), in the descriptor's
/// order; none for an asset the kit does not draw or that has no solid proxy.
#[must_use]
pub fn parts(asset: &str) -> &'static [Part] {
    GENERATED
        .assets
        .get(asset)
        .or_else(|| KIT_PROPS.assets.get(asset))
        .map_or(&[], Vec::as_slice)
}

/// All of `asset`'s parts as one collider `id`, its feet at `origin`, turned by `yaw`; `None` for
/// an asset with no solid part.
#[must_use]
pub fn placed(asset: &str, id: u32, origin: [i32; 3], yaw: u16) -> Option<StaticMesh> {
    let mut whole: Option<StaticMesh> = None;
    for part in parts(asset) {
        let mesh = part.placed(id, origin, yaw);
        match whole.as_mut() {
            None => whole = Some(mesh),
            Some(whole) => {
                let base = u32::try_from(whole.vertices.len()).unwrap_or(u32::MAX);
                whole.vertices.extend(mesh.vertices);
                whole
                    .triangles
                    .extend(mesh.triangles.iter().map(|t| t.map(|i| i + base)));
            }
        }
    }
    whole
}

/// A frame offset turned by `yaw` (65 536 per turn, +Z toward +X): exact by whole quarter turns,
/// otherwise to the unit.
#[must_use]
pub fn turned([x, z]: [i32; 2], yaw: u16) -> [i32; 2] {
    if yaw.is_multiple_of(YAW_QUARTER_TURN) {
        let quarters = u8::try_from(yaw / YAW_QUARTER_TURN).unwrap_or(0);
        return trig::turn_quarters([x, z], quarters);
    }
    let (sin, cos) = (i64::from(trig::sin(yaw)), i64::from(trig::cos(yaw)));
    let scale =
        |value: i64| i32::try_from(value.div_euclid(i64::from(TRIG_ONE))).unwrap_or(i32::MAX);
    let (x, z) = (i64::from(x), i64::from(z));
    [scale(x * cos + z * sin), scale(z * cos - x * sin)]
}

/// The `(min, max)` corners round `points`.
pub(super) fn corners(points: impl Iterator<Item = [i32; 3]>) -> ([i32; 3], [i32; 3]) {
    let mut min = [i32::MAX; 3];
    let mut max = [i32::MIN; 3];
    for point in points {
        for axis in 0..3 {
            min[axis] = min[axis].min(point[axis]);
            max[axis] = max[axis].max(point[axis]);
        }
    }
    (min, max)
}

impl Part {
    /// Its `(min, max)` corners in the prop's frame.
    #[must_use]
    pub fn bounds(&self) -> ([i32; 3], [i32; 3]) {
        corners(self.vertices.iter().copied())
    }

    /// Its `(min, max)` corners turned by `yaw` about the prop's origin: the axis-aligned box
    /// round it.
    #[must_use]
    pub fn turned_bounds(&self, yaw: u16) -> ([i32; 3], [i32; 3]) {
        corners(self.vertices.iter().map(|&[x, y, z]| {
            let [x, z] = turned([x, z], yaw);
            [x, y, z]
        }))
    }

    /// The part as collider `id` of a prop whose origin (its feet) stands at `origin`, turned by
    /// `yaw`.
    #[must_use]
    pub fn placed(&self, id: u32, origin: [i32; 3], yaw: u16) -> StaticMesh {
        StaticMesh {
            id,
            position: origin,
            vertices: self
                .vertices
                .iter()
                .map(|&[x, y, z]| {
                    let [x, z] = turned([x, z], yaw);
                    [x, y, z]
                })
                .collect(),
            triangles: self.triangles.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_part_is_a_closed_outward_solid() {
        assert!(!GENERATED.assets.is_empty());
        for (asset, parts) in &GENERATED.assets {
            for part in parts {
                let mesh = part.placed(1, [0, 0, 0], 0);
                let bounds = mesh.bounds().expect("valid part");
                // Six times the signed volume: positive when every face winds outward.
                let volume: i64 = part
                    .triangles
                    .iter()
                    .map(|t| {
                        let [a, b, c] = t.map(|i| part.vertices[i as usize].map(i64::from));
                        a[0] * (b[1] * c[2] - b[2] * c[1]) - a[1] * (b[0] * c[2] - b[2] * c[0])
                            + a[2] * (b[0] * c[1] - b[1] * c[0])
                    })
                    .sum();
                assert!(volume > 0, "{asset}/{} winds inward", part.name);
                assert!(bounds.half_extents.iter().all(|&h| h > 0));
            }
        }
        // A rug is walked over.
        assert!(parts("settlement.props.rug").is_empty());
    }
}
