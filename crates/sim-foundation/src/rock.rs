//! Rock collision hulls (#49): asset-tooling's authored convex proxies fitted into rock boxes.
//!
//! The `greyhaven-nature` bundle's three rocks each carry a `collisionProxy` convex hull in the
//! rock's own glTF frame (metres, +Y up, footprint-base-centre origin). [`PROXIES`]
//! transcribes those hulls and the rocks' bounds in units. A rock collider keeps its box (the
//! zone's footprint, interest and placement rules read boxes) and physics collides with the
//! proxy fitted into it: the rock's bounds map onto the box, turned by whole quarter turns.
//! Clients draw the same rock with the same fit, so the drawn rock and its collision agree.

use crate::{ZoneError, physics::Vec3i};

/// One rock's authored convex collision proxy, in units in the rock's own frame.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RockProxy {
    /// The rock mesh's bounds.
    pub min: [i32; 3],
    pub max: [i32; 3],
    /// Hull vertices, on or just inside the rock.
    pub vertices: &'static [[i32; 3]],
}

/// The `greyhaven-nature` rocks' proxies: index `n` is `greyhaven.nature.rock.<n + 1>`.
pub const PROXIES: [RockProxy; 3] = [
    // `greyhaven.nature.rock.1` (stratified).
    RockProxy {
        min: [-160, 0, -150],
        max: [160, 220, 150],
        vertices: &[
            [-112, 206, 30],
            [68, 206, 68],
            [-28, 206, -104],
            [129, 206, -34],
            [160, 67, -44],
            [114, 67, -114],
            [114, 0, -114],
            [36, 0, 133],
            [-40, 0, -150],
            [-39, 113, -143],
            [-114, 67, -114],
            [-114, 0, -114],
            [-160, 67, 45],
            [-107, 206, -28],
            [-123, 67, 123],
            [119, 206, 32],
            [87, 206, -87],
            [140, 0, 37],
            [36, 67, -134],
            [-41, 67, 150],
            [-123, 0, 123],
            [160, 0, -44],
            [-73, 206, 73],
            [-160, 0, 45],
            [-41, 0, 150],
        ],
    },
    // `greyhaven.nature.rock.2` (boulder).
    RockProxy {
        min: [-151, 0, -125],
        max: [151, 190, 125],
        vertices: &[
            [32, 0, 121],
            [-151, 0, 42],
            [137, 0, -37],
            [-116, 0, -116],
            [13, 178, -48],
            [-65, 178, 65],
            [51, 178, 51],
            [133, 59, 36],
            [128, 98, -34],
            [-151, 0, -40],
            [-146, 98, 39],
            [63, 178, -17],
            [23, 138, -88],
            [-121, 138, -32],
            [-121, 138, 33],
            [25, 138, 95],
            [-32, 98, 119],
            [-105, 98, 105],
            [-34, 0, -125],
            [29, 0, -110],
            [-33, 98, -123],
            [-89, 138, -88],
            [-106, 98, -106],
            [133, 0, 36],
            [124, 98, 33],
            [-116, 59, -116],
            [-113, 59, 113],
            [81, 0, -81],
            [66, 178, 18],
            [-34, 59, -125],
            [-113, 0, 113],
        ],
    },
    // `greyhaven.nature.rock.3` (slab).
    RockProxy {
        min: [-171, 0, -170],
        max: [171, 231, 170],
        vertices: &[
            [138, 0, 138],
            [149, 70, 138],
            [59, 70, 170],
            [-153, 0, -41],
            [117, 0, -117],
            [129, 70, -117],
            [54, 70, -157],
            [154, 0, 42],
            [165, 166, 34],
            [32, 215, -84],
            [-10, 215, -17],
            [131, 215, -76],
            [47, 0, 170],
            [-44, 0, -162],
            [-32, 70, -162],
            [-141, 70, -41],
            [-147, 70, 43],
            [136, 166, -97],
            [-5, 215, 16],
            [140, 215, -23],
            [142, 166, 103],
            [69, 166, 111],
            [82, 215, -100],
            [-24, 70, 135],
            [-158, 0, 43],
            [42, 0, -157],
            [148, 118, 124],
        ],
    },
];

/// Which rock a collider is drawn and collides as: [`PROXIES`]`[proxy]`, turned by `quarters`
/// quarter turns about +Y (+Z toward +X).
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct RockShape {
    pub proxy: u8,
    pub quarters: u8,
}

impl RockShape {
    /// Whether it names an authored proxy.
    pub fn validate(self) -> Result<(), ZoneError> {
        if usize::from(self.proxy) >= PROXIES.len() || self.quarters > 3 {
            return Err(ZoneError::new("invalid rock shape"));
        }
        Ok(())
    }

    /// The bundle entry of its rock, `greyhaven.nature.rock.<n>`.
    #[must_use]
    pub const fn entry(self) -> &'static str {
        match self.proxy {
            0 => "greyhaven.nature.rock.1",
            1 => "greyhaven.nature.rock.2",
            _ => "greyhaven.nature.rock.3",
        }
    }

    /// The box's half extents before the turn, from the collider's (turned) half extents.
    #[must_use]
    pub const fn local_half_extents(self, half_extents: [i32; 3]) -> [i32; 3] {
        let [x, y, z] = half_extents;
        if self.quarters % 2 == 1 {
            [z, y, x]
        } else {
            [x, y, z]
        }
    }

    /// The proxy's hull points fitted into a box of (turned) `half_extents`, relative to the
    /// box centre, in units.
    #[must_use]
    pub fn hull(self, half_extents: Vec3i) -> Vec<[f32; 3]> {
        let proxy = &PROXIES[usize::from(self.proxy).min(PROXIES.len() - 1)];
        let half = self.local_half_extents([half_extents.x, half_extents.y, half_extents.z]);
        #[allow(clippy::cast_precision_loss)]
        let fit = |axis: usize, value: i32| {
            let centre = (proxy.min[axis] + proxy.max[axis]) as f32 / 2.0;
            let span = (proxy.max[axis] - proxy.min[axis]) as f32 / 2.0;
            (value as f32 - centre) / span * half[axis] as f32
        };
        proxy
            .vertices
            .iter()
            .map(|vertex| {
                let [x, y, z] = [0, 1, 2].map(|axis| fit(axis, vertex[axis]));
                match self.quarters % 4 {
                    0 => [x, y, z],
                    1 => [z, y, -x],
                    2 => [-x, y, -z],
                    _ => [-z, y, x],
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hulls_fill_their_box_after_any_turn() {
        for proxy in 0..3 {
            for quarters in 0..4 {
                let shape = RockShape { proxy, quarters };
                let half = Vec3i::new(80, 50, 30);
                let points = shape.hull(half);
                for (axis, extent) in [(0, 80.0), (1, 50.0), (2, 30.0)] {
                    let low = points.iter().map(|p| p[axis]).fold(f32::INFINITY, f32::min);
                    let high = points
                        .iter()
                        .map(|p| p[axis])
                        .fold(f32::NEG_INFINITY, f32::max);
                    assert!(
                        low >= -extent - 0.01 && high <= extent + 0.01,
                        "{shape:?} {axis}"
                    );
                    assert!(high - low > extent, "{shape:?} spans axis {axis}");
                }
            }
        }
    }
}
