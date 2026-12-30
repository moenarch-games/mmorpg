//! Foliage in the wind and against the light (#1705, render plan phase 1): which placed plants
//! move (trees, bushes, the meadow's grass and flower cards), how far, the day's wind, and the
//! light their leaves let through. Renderer-neutral numbers both clients map onto their renderer
//! (render-engine's `FoliageWind`, `Wind` and `Translucency`; three-lighting's `wind`,
//! `Lighting.wind` and `translucency`). Presentation only: no collider, target or gameplay cue
//! ever moves with it.

/// What kind of plant an entry draws, by its bundle key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PlantKind {
    /// The nature bundle's broadleaf and conifer trees: a slow trunk sway, branches bobbing.
    Tree,
    /// The nature bundle's bushes.
    Bush,
    /// The meadow kit's grass and flower cards, standing wheat and the marsh plants.
    Grass,
}

/// The plant an entry key draws, or none for everything that stands still (rocks, buildings,
/// props, ivy and moss on stone).
#[must_use]
pub fn plant_kind(key: &str) -> Option<PlantKind> {
    if key.starts_with("greyhaven.nature.tree.") {
        Some(PlantKind::Tree)
    } else if key.starts_with("greyhaven.nature.bush.") {
        Some(PlantKind::Bush)
    } else if key.starts_with("greyhaven-meadow.kit.grass-")
        || key.starts_with("greyhaven-meadow.kit.flowers-")
        || key.starts_with("greyhaven-marsh-plants.kit.")
        || key == "greyhaven-workings.kit.crop-wheat"
    {
        Some(PlantKind::Grass)
    } else {
        None
    }
}

/// Whether an entry's leaves fill a crown (render-engine #342, #1791): the nature bundle's trees
/// and bushes, the old-growth kit's ancient trees and the pines kit's conifers (#1302) shade
/// their foliage as one soft mass with a lit and a shaded side, a dark interior, a leaf sheen and
/// a rim glowing against a low sun. The pines kit's snags have no needles and its litter lies on
/// the ground.
#[must_use]
pub fn has_crown(key: &str) -> bool {
    matches!(plant_kind(key), Some(PlantKind::Tree | PlantKind::Bush))
        || key.starts_with("greyhaven-old-growth.kit.ancient-")
        || (key.starts_with("greyhaven-pines.kit.")
            && !key.starts_with("greyhaven-pines.kit.pine-dead")
            && key != "greyhaven-pines.kit.needle-litter")
}

/// How one plant answers the wind, in metres at full strength (render-engine `FoliageWind`):
/// the main bend at the top (`sway`), reached at `height` over the plant's origin, a branch bob
/// and a leaf flutter along the normal.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlantWind {
    pub sway: f32,
    pub height: f32,
    pub branch: f32,
    pub flutter: f32,
}

/// A `kind` of plant `height` metres tall. Its leaves flutter; its bark (`leaves` false) bends and
/// bobs with them but never flutters, so the canopy stays on its branches.
#[must_use]
pub fn plant_wind(kind: PlantKind, height: f32, leaves: bool) -> PlantWind {
    let height = height.max(0.1);
    let (sway, branch, flutter) = match kind {
        // render-engine's `FoliageWind::tree`.
        PlantKind::Tree => (0.02 * height, 0.08, 0.03),
        PlantKind::Bush => (0.08 * height, 0.04, 0.025),
        // render-engine's `FoliageWind::grass`.
        PlantKind::Grass => (0.2 * height, 0.0, 0.02 * height),
    };
    PlantWind {
        sway,
        height,
        branch,
        flutter: if leaves { flutter } else { 0.0 },
    }
}

/// The world's wind at one moment (render-engine `Wind`): where it blows on the ground plane
/// (x, z; unit length), its strength (0 calm, 1 a fresh breeze) and its gust fronts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WindState {
    pub direction: [f32; 2],
    pub strength: f32,
    pub gust_strength: f32,
    pub gust_spacing: f32,
    pub gust_speed: f32,
}

/// Greyhaven's wind at `hour` on the zone's clock: a light westerly that freshens through the
/// afternoon (strongest about 15:00), drops to near calm before dawn and veers a little with
/// the day. Greyhaven has no weather yet; when it does, it scales this strength.
#[must_use]
pub fn wind_at(hour: f32) -> WindState {
    let day = (f64::from(hour) / 24. * std::f64::consts::TAU) as f32;
    // 1 at 15:00, 0 at 03:00.
    let afternoon = 0.5 + 0.5 * (day - 15. / 24. * std::f32::consts::TAU).cos();
    let veer = 0.35 * (day - 0.6).sin();
    WindState {
        // Towards the east-north-east, veering ±20°.
        direction: [(0.3 + veer).cos(), -(0.3 + veer).sin()],
        strength: 0.25 + 0.35 * afternoon,
        gust_strength: 0.4 + 0.4 * afternoon,
        gust_spacing: 30.,
        gust_speed: 5. + 3. * afternoon,
    }
}

/// Light through thin leaves and blades (render-engine `Translucency`, Bevy's diffuse
/// transmission plus a forward scatter towards the sun): backlit foliage glows instead of
/// reading as dark cut-outs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Backlight {
    pub diffuse_transmission: f32,
    pub thickness: f32,
    pub forward_scatter: f32,
    pub forward_scatter_exponent: f32,
}

/// Leaf cards of trees and bushes: render-engine's `Translucency::FOLIAGE`.
pub const LEAVES: Backlight = Backlight {
    diffuse_transmission: 0.4,
    thickness: 0.005,
    forward_scatter: 2.0,
    forward_scatter_exponent: 8.0,
};

/// The backlight of a plant's leaf material: trees' and bushes' leaves. The meadow's grass and
/// flower cards take none: they cover much of a woodland frame, and the transmitted lobe's
/// second shadow lookup there cost about 2–3 ms of the Wolfrun ruins' 16.7 ms on high
/// (#1705); seen from above, they gain little from it.
#[must_use]
pub fn backlight(kind: PlantKind) -> Option<Backlight> {
    match kind {
        PlantKind::Tree | PlantKind::Bush => Some(LEAVES),
        PlantKind::Grass => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_trees_bushes_and_meadow_cards_move() {
        assert_eq!(plant_kind(crate::nature::BROADLEAF), Some(PlantKind::Tree));
        assert_eq!(plant_kind(crate::nature::CONIFER), Some(PlantKind::Tree));
        for bush in crate::nature::BUSHES {
            assert_eq!(plant_kind(bush), Some(PlantKind::Bush));
        }
        assert_eq!(
            plant_kind("greyhaven-meadow.kit.grass-tall"),
            Some(PlantKind::Grass)
        );
        assert_eq!(
            plant_kind("greyhaven-meadow.kit.flowers-mixed"),
            Some(PlantKind::Grass)
        );
        for still in [
            "greyhaven.nature.rock.1",
            "monuments.kit.mausoleum-sealed",
            "ivy.kit.wall-sheet",
            "limestone-rocks.kit.block-1",
        ] {
            assert_eq!(plant_kind(still), None, "{still}");
        }
    }

    #[test]
    fn bark_bends_with_its_leaves_but_never_flutters() {
        let leaves = plant_wind(PlantKind::Tree, 9., true);
        let bark = plant_wind(PlantKind::Tree, 9., false);
        assert_eq!((leaves.sway, leaves.branch), (bark.sway, bark.branch));
        assert!(leaves.flutter > 0. && bark.flutter == 0.);
    }

    #[test]
    fn the_wind_freshens_in_the_afternoon_and_drops_before_dawn() {
        let afternoon = wind_at(15.);
        let dawn = wind_at(3.);
        assert!(afternoon.strength > 0.55 && dawn.strength < 0.3);
        for hour in [0., 6., 12., 18.] {
            let [x, z] = wind_at(hour).direction;
            assert!((x.hypot(z) - 1.).abs() < 1e-5);
            assert!(x > 0.5, "a westerly blows east");
        }
    }
}
