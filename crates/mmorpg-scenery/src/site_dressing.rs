//! The world dressing of a zone's built sites (`mmorpg_greyhaven::site`, #2118): each house's
//! Outpost kit modules in the frame its collision stands in, its furniture, the closed
//! buildings, the props and the practice yard's dummies. `examples/export-site-dressing.rs`
//! writes it to `content/<zone>/dressing/sites.json`, which clients read; a test keeps that file
//! current with the site files.

use mmorpg_core::ZoneContent;
use mmorpg_core::trig::YAW_QUARTER_TURN;
use mmorpg_greyhaven::greyhaven_vale::kit_buildings::Frame;
use mmorpg_greyhaven::site::Site;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// The kit's compositions, shared with Greyhaven's settlements.
const COMPOSITIONS: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../content/greyhaven/authoring/outpost-buildings.json"
));

/// The gatherables kit's ore vein and what it leaves behind: each vein is placed as both, and
/// clients show one of them by the projection.
const VEIN: [&str; 2] = [
    "gatherables.kit.ore-vein",
    "gatherables.kit.ore-vein-depleted",
];

#[derive(Deserialize)]
struct Module {
    id: String,
    asset: String,
    position: [i32; 3],
    quarters: u8,
}

#[derive(Deserialize)]
struct Compositions {
    templates: BTreeMap<String, Vec<Module>>,
}

fn placed(id: &str, asset: &str, position: [i32; 3], yaw: u16, scale: u16) -> Value {
    json!({
        "id": id, "asset": asset, "position": position, "yaw": yaw,
        "scale": [scale, scale, scale]
    })
}

/// The committed dressing file of `sites` in the zone `content` runs.
///
/// # Errors
///
/// When a building names a composition the kit has not, or a placement does not serialize.
pub fn site_dressing_json(sites: &[Site], content: &ZoneContent) -> Result<String, String> {
    let compositions: Compositions =
        serde_json::from_str(COMPOSITIONS).map_err(|error| error.to_string())?;
    let mut placements = Vec::new();
    for site in sites {
        let houses = site
            .houses
            .iter()
            .map(|house| (house.house, house.plan.template(), house.frame(), true));
        let closed = site
            .closed
            .iter()
            .map(|closed| (closed.id, closed.template.as_str(), closed.frame, false));
        for (house, template, frame, open) in houses.chain(closed) {
            let Frame { origin, quarters } = frame;
            let composition = compositions
                .templates
                .get(template)
                .ok_or_else(|| format!("no {template} composition"))?;
            let wear = (house.wrapping_mul(0x9E37_79B1) >> 24) as u8;
            // A walk-in house's doorway stays open: the zone has no door there.
            for module in composition
                .iter()
                .filter(|module| !(open && module.asset == "outpost.kit.door"))
            {
                let turned = frame.turn(module.position);
                let mut module = placed(
                    &format!("site-{house}-{}", module.id),
                    &module.asset,
                    std::array::from_fn(|axis| origin[axis] + turned[axis]),
                    u16::from((module.quarters + quarters) % 4) * YAW_QUARTER_TURN,
                    1_000,
                );
                module["fallbackCollider"] = house.into();
                module["wear"] = wear.into();
                placements.push(module);
            }
        }
        for house in &site.houses {
            for (index, piece) in house.plan.furniture().iter().enumerate() {
                let [x, z] = house.spot(piece.position);
                let name = piece.asset.rsplit('.').next().unwrap_or(piece.asset);
                placements.push(placed(
                    &format!("site-{}-{name}-{index}", house.house),
                    piece.asset,
                    [x, house.floor, z],
                    u16::from((piece.quarters + house.quarters) % 4) * YAW_QUARTER_TURN,
                    1_000,
                ));
            }
        }
        for prop in &site.props {
            let name = prop.asset.rsplit('.').next().unwrap_or(&prop.asset);
            let id = format!("site-{}-{name}", prop.id);
            let mut art = placed(&id, &prop.asset, prop.position, prop.yaw, 1_000);
            if prop.asset == crate::terrain_zone::FIRE {
                // Its flames are a scenery prop's, whose own logs the art hides.
                art["fallbackCollider"] = prop.id.into();
            }
            placements.push(art);
            if prop.asset == VEIN[0] {
                let id = format!("{id}-depleted");
                placements.push(placed(&id, VEIN[1], prop.position, prop.yaw, 1_000));
            }
        }
    }
    let ground = content.definition().terrain();
    for dummy in content
        .training_yard()
        .iter()
        .flat_map(|yard| &yard.dummies)
    {
        let [x, z] = dummy.position;
        placements.push(placed(
            &format!("training-dummy-{}", dummy.id.get()),
            "settlement.props.scarecrow",
            [x, ground.map_or(0, |ground| ground.height_at(x, z)), z],
            YAW_QUARTER_TURN,
            dummy.scale,
        ));
    }
    crate::layout::dressing_json("sites", &placements).map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_committed_site_dressing_is_current() {
        let isendale = super::site_dressing_json(
            mmorpg_greyhaven::isendale::sites(),
            &mmorpg_greyhaven::isendale::content(),
        )
        .unwrap();
        let committed = include_str!("../../../content/isendale/dressing/sites.json");
        assert!(
            committed.trim_end() == isendale,
            "regenerate it: cargo run -p mmorpg-scenery --example export-site-dressing > \
             content/isendale/dressing/sites.json"
        );
    }
}
