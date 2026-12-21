//! Offline Outpost layout + composition data → committed world dressing (#683).
//! Runtime clients read only the committed result; hosts read only core collision, which places
//! each composition's collision generated from the kit's art in the same frame
//! (`greyhaven_vale::kit_buildings`).
use mmorpg_greyhaven::greyhaven_vale::kit_buildings;
use serde::Deserialize;
use serde_json::json;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Module {
    id: String,
    asset: String,
    position: [i32; 3],
    quarters: u8,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Building {
    collider: u32,
    template: String,
    half: [i32; 2],
    quarters: u8,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Compositions {
    templates: BTreeMap<String, Vec<Module>>,
    buildings: Vec<Building>,
}

/// The authored fort's pieces (`mmorpg_presentation::outpost_kit::FORT_ENTRIES`, #1742).
const FORT_PIECES: [&str; 13] = [
    "keep",
    "palisade-north",
    "palisade-south",
    "palisade-west",
    "palisade-east",
    "mill",
    "well",
    "bridge",
    "barn",
    "windmill",
    "hollow",
    "redbrand",
    "threshold",
];

fn turn([x, z]: [i32; 2], quarters: u8) -> [i32; 2] {
    match quarters % 4 {
        0 => [x, z],
        1 => [z, -x],
        2 => [-x, -z],
        _ => [-z, x],
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let (definition, scenery) = mmorpg_scenery::layout::exporter_input(std::env::args().nth(1))?;
    let mut compositions: Compositions = serde_json::from_str(include_str!(
        "../../../content/greyhaven/authoring/outpost-buildings.json"
    ))?;
    // Authored cottages use the existing layout's house prefab, outside the runtime renderer.
    compositions
        .buildings
        .extend(scenery.props.iter().filter_map(|prop| {
            let collider = prop.collider.filter(|id| (60_000..65_000).contains(id))?;
            Some(Building {
                collider,
                template: "house".to_owned(),
                half: [400, 300],
                quarters: kit_buildings::closed_quarters(collider, prop.position[2]),
            })
        }));
    let mut placements = Vec::new();
    for building in compositions.buildings {
        // Each building is drawn in the frame its kit collision stands in (#683): its mesh's
        // position is the frame's origin.
        let Some(mesh) = definition
            .static_meshes()
            .iter()
            .find(|mesh| mesh.id == building.collider)
        else {
            // Layout tombstones suppress base houses.
            continue;
        };
        let frame = kit_buildings::Frame {
            origin: mesh.position,
            quarters: kit_buildings::closed_quarters(mesh.id, mesh.position[2]),
        };
        if building.template != kit_buildings::closed_template(building.collider)
            || building.quarters != frame.quarters
        {
            return Err(format!(
                "{}: composition or turn differs from its collision",
                building.collider
            )
            .into());
        }
        let half = turn(building.half, building.quarters).map(i32::abs);
        let bounds = mesh.bounds()?;
        if half != [bounds.half_extents[0], bounds.half_extents[2]] {
            return Err(format!(
                "{}: composition footprint differs from collision",
                building.collider
            )
            .into());
        }
        let modules = compositions
            .templates
            .get(&building.template)
            .ok_or("unknown Outpost composition")?;
        let wear = (building.collider.wrapping_mul(0x9E37_79B1) >> 24) as u8;
        for module in modules {
            let [dx, dy, dz] = frame.turn(module.position);
            let [cx, cy, cz] = frame.origin;
            placements.push(json!({
                "id": format!("outpost-{}-{}", building.collider, module.id),
                "asset": module.asset,
                "position": [cx + dx, cy + dy, cz + dz],
                "yaw": u16::from((module.quarters + building.quarters) % 4) * mmorpg_core::trig::YAW_QUARTER_TURN,
                "scale": [1000, 1000, 1000],
                "fallbackCollider": building.collider,
                "wear": wear
            }));
        }
    }
    // The authored fort's pieces (#1742), each in the world's frame.
    for piece in FORT_PIECES {
        placements.push(json!({
            "id": format!("outpost-authored-{piece}"), "asset": format!("greyhaven.fort.{piece}"),
            "position": [0, 0, 0], "yaw": 0, "scale": [1000, 1000, 1000]
        }));
    }
    // The fern bed north of the north wall (#1742): the old-growth kit's ferns where the fort
    // bundle's own leaf-card ferns stood, four patches of five on the level ground.
    const FERNS: [&str; 3] = [
        "fern-hartstongue",
        "fern-polypody",
        "fern-hartstongue-small",
    ];
    for (patch, [x, z]) in [
        [-3200, -3700],
        [-1700, -3100],
        [-700, -3200],
        [-2800, -5000],
    ]
    .into_iter()
    .enumerate()
    {
        let plants = [
            (0, 0, 1250),
            (-70, 45, 900),
            (65, 55, 1050),
            (-35, -65, 950),
            (65, -55, 800),
        ];
        for (plant, (dx, dz, size)) in plants.into_iter().enumerate() {
            placements.push(json!({
                "id": format!("outpost-fern-bed-{patch}-{plant}"),
                "asset": format!("greyhaven-old-growth.kit.{}", FERNS[(patch + plant) % 3]),
                "position": [x + dx, 0, z + dz],
                "yaw": (patch * 13_107 + plant * 28_399) % 65_536,
                "scale": [size, size, size],
                "cull": "Scatter"
            }));
        }
    }
    println!(
        "{}",
        mmorpg_scenery::layout::dressing_json("outpost", &placements)?
    );
    Ok(())
}
