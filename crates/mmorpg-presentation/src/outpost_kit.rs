//! The Outpost's kit buildings (#420): where both clients draw asset-tooling's `outpost-kit`
//! modules.
//!
//! World dressing data supplies each module and its transform; here the existing clients'
//! placed-kit adapters receive those entries. The modules are static:
//! clients place them once. While a client does not draw them (its bundle has not loaded or
//! failed), the static scene keeps the buildings' procedural blockouts
//! ([`crate::Motion::Fallback`]). Presentation only.
use mmorpg_scenery::Scenery;

use crate::{
    Kit,
    geometry::{matrix, metres},
    world_dressing,
};

/// One drawn kit module.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Part {
    /// The bundle entry, `outpost.kit.<part>` with `/<variant>` unless it is `default`.
    pub entry: &'static str,
    /// Column-major entry-to-world matrix, metres.
    pub model: [f32; 16],
    /// The building's wear in [0, 1] ([`world_dressing::Placed::wear`]), which the browser blends
    /// from the kit's wear masks; the native client draws the pristine modules.
    pub wear: f32,
}

/// The authored fort's pieces (#1742, `content/greyhaven/authoring/fortifications.py`): the
/// keep, each side of the palisade with its gates and towers, the brook mill, the well, the
/// bridge, Millbrook's barn and windmill, the Hollow's tents, the Redbrand camp and the Greyfang
/// threshold, each drawn where it stands (its frame is the world's) with four levels of detail.
/// The browser draws their full level among the Outpost's [`parts`]; the native client selects
/// their levels as it does a placed kit's.
pub const FORT_ENTRIES: [&str; 13] = [
    "greyhaven.fort.keep",
    "greyhaven.fort.palisade-north",
    "greyhaven.fort.palisade-south",
    "greyhaven.fort.palisade-west",
    "greyhaven.fort.palisade-east",
    "greyhaven.fort.mill",
    "greyhaven.fort.well",
    "greyhaven.fort.bridge",
    "greyhaven.fort.barn",
    "greyhaven.fort.windmill",
    "greyhaven.fort.hollow",
    "greyhaven.fort.redbrand",
    "greyhaven.fort.threshold",
];

/// Whether kit entry `entry` is one of the authored fort's pieces ([`FORT_ENTRIES`]).
#[must_use]
pub fn is_fort(entry: &str) -> bool {
    entry.starts_with("greyhaven.fort.")
}

/// The kit entries the clients load, sorted and once each.
#[must_use]
pub fn entries(scenery: &Scenery) -> Vec<&'static str> {
    world_dressing::assets(scenery, Kit::Outpost)
}

/// Every placed kit module on `scenery`, in the committed dressing order.
#[must_use]
pub fn parts(scenery: &Scenery) -> Vec<Part> {
    world_dressing::placed(scenery)
        .iter()
        .filter(|placed| placed.kit() == Some(Kit::Outpost))
        .map(|placed| Part {
            entry: placed.asset.as_str(),
            model: matrix(placed.frame()),
            wear: f32::from(placed.wear) / 255.,
        })
        .collect()
}

/// The walk-in cottages' (#843) roofs among [`parts`]: per part index, the house collider of the
/// cottage whose roof, verge, gable or chimney it is. Clients hide them while the viewer is in
/// that cottage, as a walk-in building hides its roof.
#[must_use]
pub fn cottage_roofs(scenery: &Scenery) -> Vec<(usize, u32)> {
    world_dressing::placed(scenery)
        .iter()
        .filter(|placed| placed.kit() == Some(Kit::Outpost))
        .enumerate()
        .filter_map(|(index, placed)| {
            let house = placed.fallback_collider?;
            let roof = ["roof", "gable", "chimney"].iter().any(|part| {
                placed
                    .asset
                    .strip_prefix("outpost.kit.")
                    .is_some_and(|name| name.starts_with(part))
            });
            (roof && mmorpg_greyhaven::greyhaven_vale::cottages::is_house(house))
                .then_some((index, house))
        })
        .collect()
}

/// Warm window interiors along the market lane and the westward approach (#1299).
/// Each inset uses the glazed opening of the existing wall-window kit module,
/// so the timber mullions still divide the light. The low emission reads after dusk.
pub(crate) fn west_lane_windows(scenery: &Scenery) -> Option<crate::Group> {
    use crate::{
        Draw, Group,
        batching::{Cull, bounds, material},
        geometry::{Geometry, ID, point},
    };
    use std::sync::Arc;

    // Keep some panes dark. These are the market-facing windows of three occupied houses.
    const LIT: [&str; 5] = [
        "outpost-104-wall-window-1",
        "outpost-104-wall-window-2",
        "outpost-105-wall-window-1",
        "outpost-60000-wall-window-1",
        "outpost-60000-wall-window-2",
    ];
    const WINDOW_LIGHT: &str = "outpost-west-lane-window-light";
    // The exported pane in the wall-window module is 0.9 × 1.1 m and recessed
    // to z=-0.16. Bias this surface 2 mm out from the pane to avoid z-fighting.
    let pane = [
        [-0.45, 1.15, -0.158],
        [0.45, 1.15, -0.158],
        [0.45, 2.25, -0.158],
        [-0.45, 2.25, -0.158],
    ];
    let mut geometry = Geometry::default();
    for window in world_dressing::placed(scenery).iter().filter(|window| {
        window.asset == "outpost.kit.wall-window" && LIT.contains(&window.id.as_str())
    }) {
        geometry.face(&pane.map(|p| point(window.frame(), p)));
    }
    if geometry.p.is_empty() {
        return None;
    }
    let (min, max) = bounds(geometry.p.iter().copied());
    let mut glass = material(0x2d3539, false);
    // Use byte channels so Pages' hex export preserves the same emissive colour.
    glass.emissive = crate::colour::rgb(0x593817);
    Some(Group {
        draws: vec![Draw {
            id: WINDOW_LIGHT.to_owned(),
            resource_key: format!("scenery:{WINDOW_LIGHT}"),
            geometry: Arc::new(geometry),
            model: matrix(ID),
            material: glass,
        }],
        cull: Cull::Far,
        instanced: false,
        fallback: None,
        min,
        max,
    })
}

/// Exact coloured collision surfaces remain visible if the authored fort bundle fails to load.
pub(crate) fn fallbacks(scenery: &Scenery) -> Vec<crate::Group> {
    use crate::{
        Draw, Group, Kit,
        batching::{Cull, material},
        geometry::{Geometry, ID},
    };
    use std::sync::Arc;
    scenery
        .collision_surfaces
        .iter()
        .filter(|mesh| mmorpg_greyhaven::greyhaven_vale::fort::dresses(mesh.id))
        .map(|mesh| {
            let mut geometry = Geometry::default();
            for triangle in &mesh.triangles {
                geometry.face(&triangle.map(|i| {
                    std::array::from_fn(|axis| {
                        metres(mesh.vertices[i as usize][axis] + mesh.position[axis])
                    })
                }));
            }
            let min = [0, 2].map(|axis| {
                geometry
                    .p
                    .iter()
                    .map(|v| v[axis])
                    .fold(f64::INFINITY, f64::min)
            });
            let max = [0, 2].map(|axis| {
                geometry
                    .p
                    .iter()
                    .map(|v| v[axis])
                    .fold(f64::NEG_INFINITY, f64::max)
            });
            let id = format!("fort-fallback-{}", mesh.id);
            Group {
                draws: vec![Draw {
                    id: id.clone(),
                    resource_key: format!("scenery:{id}"),
                    geometry: Arc::new(geometry),
                    model: matrix(ID),
                    material: material(0x78634b, false),
                }],
                cull: Cull::Far,
                instanced: false,
                fallback: Some(Kit::Outpost),
                min,
                max,
            }
        })
        .collect()
}
