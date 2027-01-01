//! Static map geometry in world-space metres, shared by the native and browser minimaps.

use crate::geometry::metres_f32 as metres;
use mmorpg_scenery::{Prop, PropKind, Scenery};
use serde::Serialize;

#[derive(Clone, Debug, Serialize)]
pub struct MinimapLayers {
    pub roads: Vec<Road>,
    pub water: Vec<Water>,
    pub streams: Vec<Stream>,
    pub buildings: Vec<Building>,
    pub trees: Vec<Tree>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Road {
    pub points: Vec<[f32; 2]>,
    pub width: f32,
}

#[derive(Clone, Debug, Serialize)]
pub struct Water {
    pub center: [f32; 2],
    pub radii: [f32; 2],
}

/// Running water as triangles in the XZ plane: Greyhaven's from the same ribbons the game draws,
/// another terrain zone's rivers as bands along their designed courses.
#[derive(Clone, Debug, Serialize)]
pub struct Stream {
    pub points: Vec<[f32; 2]>,
    pub indices: Vec<u32>,
    #[serde(skip)]
    bounds: [[f32; 2]; 2],
}

impl Stream {
    fn new(points: Vec<[f32; 2]>, indices: Vec<u32>) -> Self {
        let mut min = [f32::INFINITY; 2];
        let mut max = [f32::NEG_INFINITY; 2];
        for point in &points {
            for axis in 0..2 {
                min[axis] = min[axis].min(point[axis]);
                max[axis] = max[axis].max(point[axis]);
            }
        }
        Self {
            points,
            indices,
            bounds: [min, max],
        }
    }

    /// Whether this geometry can reach a map window around `center`.
    #[must_use]
    pub fn near(&self, center: [f32; 2], radius: f32) -> bool {
        let [min, max] = self.bounds;
        (0..2).all(|axis| center[axis] >= min[axis] - radius && center[axis] <= max[axis] + radius)
    }
}

/// Stations per band of a river: a long river becomes several streams, so a map window skips
/// the ones it cannot show.
const BAND_STATIONS: usize = 24;

/// A band `half_width` metres to each side of `line`, in pieces that share their end stations.
fn bands(line: &[[f32; 2]], half_width: f32) -> Vec<Stream> {
    let edges: Vec<[[f32; 2]; 2]> = (0..line.len())
        .map(|i| {
            let (before, after) = (line[i.saturating_sub(1)], line[(i + 1).min(line.len() - 1)]);
            let (dx, dz) = (after[0] - before[0], after[1] - before[1]);
            let length = dx.hypot(dz).max(1e-6);
            let [nx, nz] = [-dz / length * half_width, dx / length * half_width];
            let [x, z] = line[i];
            [[x + nx, z + nz], [x - nx, z - nz]]
        })
        .collect();
    (0..edges.len().saturating_sub(1))
        .step_by(BAND_STATIONS)
        .map(|from| {
            let piece = &edges[from..(from + BAND_STATIONS + 1).min(edges.len())];
            let indices = (0..piece.len() as u32 - 1)
                .flat_map(|row| [0, 1, 2, 2, 1, 3].map(|corner| row * 2 + corner))
                .collect();
            Stream::new(piece.as_flattened().to_vec(), indices)
        })
        .collect()
}

#[derive(Clone, Debug, Serialize)]
pub struct Building {
    pub kind: &'static str,
    pub corners: [[f32; 2]; 4],
}

#[derive(Clone, Debug, Serialize)]
pub struct Tree {
    pub kind: &'static str,
    pub center: [f32; 2],
    pub radius: f32,
}

/// The rectangle covered by the browser's terrain image.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct MapBounds {
    pub min: [f32; 2],
    pub max: [f32; 2],
}

impl MapBounds {
    fn near(self, [x, z]: [f32; 2]) -> bool {
        // Keep features whose center is close enough for their shape to extend into the image.
        const MARGIN: f32 = 10.0;
        x >= self.min[0] - MARGIN
            && x <= self.max[0] + MARGIN
            && z >= self.min[1] - MARGIN
            && z <= self.max[1] + MARGIN
    }
}

impl MinimapLayers {
    /// Vector layers for the native painter's moving window.
    #[must_use]
    pub fn new(scenery: &Scenery) -> Self {
        Self::build(scenery, None)
    }

    /// Vector layers for a bounded terrain image, including its tree symbols.
    #[must_use]
    pub fn for_image(scenery: &Scenery, bounds: MapBounds) -> Self {
        Self::build(scenery, Some(bounds))
    }

    fn build(scenery: &Scenery, bounds: Option<MapBounds>) -> Self {
        let roads = scenery
            .roads
            .iter()
            .map(|road| Road {
                points: road.points.iter().map(|point| point.map(metres)).collect(),
                width: metres(road.half_width) * 2.0,
            })
            .collect();
        let water = scenery
            .water
            .iter()
            .map(|water| Water {
                center: water.centre.map(metres),
                radii: water.radii.map(metres),
            })
            .collect();
        let mut buildings = Vec::new();
        let mut trees = Vec::new();
        for prop in &scenery.props {
            let [x, _, z] = prop.position;
            match prop.kind {
                kind if kind.on_minimap() => {
                    let center = [x, z].map(metres);
                    if bounds.is_none_or(|bounds| bounds.near(center)) {
                        buildings.push(building(prop, center));
                    }
                }
                PropKind::Tree(_) if let Some(bounds) = bounds => {
                    let center = [x, z].map(metres);
                    if bounds.near(center) {
                        let scale = prop
                            .collider
                            .map_or(f32::from(prop.scale_permille) / 1_000.0, |_| 1.0);
                        trees.push(Tree {
                            kind: prop.kind.name(),
                            center,
                            radius: 1.6 * scale,
                        });
                    }
                }
                _ => {}
            }
        }
        Self {
            roads,
            water,
            streams: streams(scenery),
            buildings,
            trees,
        }
    }
}

fn streams(scenery: &Scenery) -> Vec<Stream> {
    if !scenery.greyhaven() {
        return scenery.terrain_land().map_or_else(Vec::new, |land| {
            land.design
                .rivers
                .iter()
                .flat_map(|river| {
                    let line: Vec<_> = river.points.iter().map(|p| p.map(metres)).collect();
                    bands(&line, metres(river.half_width))
                })
                .collect()
        });
    }
    let grid = scenery.terrain_grid(crate::TERRAIN_STEP_UNITS);
    crate::brook::outpost_water_ribbons(&grid)
        .into_iter()
        .chain(crate::brook::mill_race_ribbon(&grid))
        .map(|(_, geometry, _)| geometry)
        .chain(std::iter::once(crate::brook::cascade()))
        .map(|geometry| {
            let points = geometry
                .p
                .into_iter()
                .map(|[x, _, z]| [x as f32, z as f32])
                .collect();
            Stream::new(points, geometry.indices)
        })
        .collect()
}

fn building(prop: &Prop, [x, z]: [f32; 2]) -> Building {
    let [hx, _, hz] = prop.half_extents.map(metres);
    let yaw = f32::from(prop.yaw) / 65_536.0 * std::f32::consts::TAU;
    let (sin, cos) = yaw.sin_cos();
    Building {
        kind: prop.kind.name(),
        corners: [[-hx, -hz], [hx, -hz], [hx, hz], [-hx, hz]]
            .map(|[lx, lz]| [x + lx * cos + lz * sin, z - lx * sin + lz * cos]),
    }
}
