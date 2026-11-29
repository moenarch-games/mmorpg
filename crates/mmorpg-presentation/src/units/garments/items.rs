//! What characters wear from the garment library: game data, not assets (#1338). An item names
//! its garment mesh, a texture for each of the mesh's material zones and a palette colour per
//! zone; loot may change the colours ([`Worn::with_colour`]). A class starter outfit is a list
//! of such items.
//!
//! The library has the Ranger's and the Peasant's meshes so far (asset-tooling #849). The Ranger
//! class, the default (unclassed) player look and the woman's archer outfit wear the Ranger
//! items below. The other classes' outfits, the knight's plates and the residents' clothes are
//! not in the library yet and keep the `humanoid-ranger-*` figures (asset-tooling #846 c); the
//! Peasant items are here for the library's own review set and the next step (#1338 f).

use crate::units::imported::Hat;
use mmorpg_core::PlayerClass;

/// One zone's look: a texture of the zone's family and a palette colour.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ZoneLook {
    /// The zone's id in the mesh (`cloth`, `leather`, `metal`).
    pub zone: &'static str,
    pub texture: &'static str,
    pub colour: &'static str,
}

/// An item from the garment library: one mesh and a look per zone it may have.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GarmentItem {
    pub mesh: &'static str,
    /// Looks by zone; a zone the mesh has but this list lacks is an error at resolution.
    pub zones: &'static [ZoneLook],
}

/// A worn item with any loot colour overrides.
#[derive(Clone, Debug, PartialEq)]
pub struct Worn {
    pub item: GarmentItem,
    /// Zone colours that replace the item's: a palette id per zone.
    pub colours: Vec<(&'static str, String)>,
}

impl Worn {
    /// The item as authored.
    #[must_use]
    pub const fn new(item: GarmentItem) -> Self {
        Self {
            item,
            colours: Vec::new(),
        }
    }

    /// The item with zone `zone` dyed `colour` (a palette id), as loot may dye it.
    #[must_use]
    pub fn with_colour(mut self, zone: &'static str, colour: impl Into<String>) -> Self {
        self.colours.retain(|(z, _)| *z != zone);
        self.colours.push((zone, colour.into()));
        self
    }

    /// The texture and colour zone `zone` wears.
    #[must_use]
    pub fn look(&self, zone: &str) -> Option<(&'static str, &str)> {
        let look = self.item.zones.iter().find(|look| look.zone == zone)?;
        let colour = self
            .colours
            .iter()
            .find(|(z, _)| *z == zone)
            .map_or(look.colour, |(_, colour)| colour.as_str());
        Some((look.texture, colour))
    }
}

/// The Ranger's wool, leather and iron in forest green, saddle brown and iron, as asset-tooling's
/// review set paints the outfit (`review/humanoid-clothing/examples.json`, `ranger`).
const RANGER_LOOK: &[ZoneLook] = &[
    ZoneLook {
        zone: "cloth",
        texture: "wool",
        colour: "forest",
    },
    ZoneLook {
        zone: "leather",
        texture: "leather",
        colour: "saddle",
    },
    ZoneLook {
        zone: "metal",
        texture: "iron",
        colour: "iron",
    },
];

/// The Peasant's linen shirt with tan leather and brass (`examples.json`, `peasant`).
const PEASANT_LOOK: &[ZoneLook] = &[
    ZoneLook {
        zone: "cloth",
        texture: "linen",
        colour: "linen",
    },
    ZoneLook {
        zone: "leather",
        texture: "leather",
        colour: "tan",
    },
    ZoneLook {
        zone: "metal",
        texture: "brass",
        colour: "brass",
    },
];

/// The Peasant's walnut wool trousers.
const PEASANT_TROUSERS_LOOK: &[ZoneLook] = &[ZoneLook {
    zone: "cloth",
    texture: "wool",
    colour: "walnut",
}];

const fn ranger(mesh: &'static str) -> GarmentItem {
    GarmentItem {
        mesh,
        zones: RANGER_LOOK,
    }
}

/// The Ranger's hood, the one item in the `helm` slot.
pub const RANGER_HOOD: GarmentItem = ranger("ranger.hood");

/// The Ranger's starter outfit: hood, tunic, pauldron, bracers, belts, trousers and boots.
pub const RANGER_OUTFIT: [GarmentItem; 7] = [
    RANGER_HOOD,
    ranger("ranger.tunic"),
    ranger("ranger.pauldron"),
    ranger("ranger.bracers"),
    ranger("ranger.belts"),
    ranger("ranger.trousers"),
    ranger("ranger.boots"),
];

/// The Peasant's shirt, trousers and boots.
pub const PEASANT_OUTFIT: [GarmentItem; 3] = [
    GarmentItem {
        mesh: "peasant.shirt",
        zones: PEASANT_LOOK,
    },
    GarmentItem {
        mesh: "peasant.trousers",
        zones: PEASANT_TROUSERS_LOOK,
    },
    GarmentItem {
        mesh: "peasant.boots",
        zones: PEASANT_LOOK,
    },
];

/// The garment-library outfit a player wears, if their look is in the library: the Ranger class
/// and the default (unclassed) look wear the Ranger's. `None` keeps the `humanoid-ranger-*`
/// figure's class outfit.
#[must_use]
pub const fn starter_outfit(class: Option<PlayerClass>) -> Option<&'static [GarmentItem]> {
    match class {
        None | Some(PlayerClass::Ranger) => Some(&RANGER_OUTFIT),
        Some(_) => None,
    }
}

/// What a player wears of `outfit` under the headwear choice `hat`: the viewer's choice (`Some`),
/// `Some(None)` bare-headed, or `None` for everyone else, who wear the outfit whole. The hood
/// stays for the class's own headwear and the hood; an item or no headwear takes it off.
#[must_use]
pub fn dressed(outfit: &[GarmentItem], hat: Option<Option<Hat>>) -> Vec<Worn> {
    let hooded = matches!(hat, None | Some(Some(Hat::Class | Hat::Hood)));
    outfit
        .iter()
        .filter(|item| hooded || item.mesh != RANGER_HOOD.mesh)
        .copied()
        .map(Worn::new)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ranger_and_the_unclassed_look_wear_the_library_outfit() {
        assert_eq!(starter_outfit(None), Some(&RANGER_OUTFIT[..]));
        assert_eq!(
            starter_outfit(Some(PlayerClass::Ranger)),
            Some(&RANGER_OUTFIT[..])
        );
        assert_eq!(starter_outfit(Some(PlayerClass::Warden)), None);
        assert_eq!(dressed(&RANGER_OUTFIT, None).len(), 7);
        assert_eq!(dressed(&RANGER_OUTFIT, Some(Some(Hat::Hood))).len(), 7);
        assert_eq!(dressed(&RANGER_OUTFIT, Some(Some(Hat::Cap))).len(), 6);
        assert_eq!(dressed(&RANGER_OUTFIT, Some(None)).len(), 6);
    }

    #[test]
    fn loot_dyes_a_zone_and_keeps_the_others() {
        let worn = Worn::new(RANGER_OUTFIT[1]).with_colour("cloth", "woad");
        assert_eq!(worn.look("cloth"), Some(("wool", "woad")));
        assert_eq!(worn.look("leather"), Some(("leather", "saddle")));
        assert_eq!(
            worn.with_colour("cloth", "madder").look("cloth"),
            Some(("wool", "madder"))
        );
    }
}
