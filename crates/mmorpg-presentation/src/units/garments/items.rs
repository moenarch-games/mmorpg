//! What characters wear from the garment library: game data, not assets (#1338 f). An item
//! names its slot, its garment mesh, a texture for each of the mesh's material zones and a
//! palette colour per zone; loot may dye the colours ([`Worn::with_colour`]). A class starter
//! outfit and a resident's clothes are lists of such items, and an equipped armour drop is the
//! catalog item's [`DropGarment`]: one mesh, many looks.
//!
//! The library has the Ranger's and the Peasant's meshes so far (asset-tooling #849, #850). The
//! Ranger class and the default (unclassed) look wear the Ranger outfit, the commoners the
//! Peasant clothes, and the cloth and leather drops are looks of those meshes. The other
//! classes' outfits, the knight's plates (the plate drops) and the guards', healers' and
//! enemies' clothes wait for their library meshes (asset-tooling #846 c): until then they keep
//! the `humanoid-ranger-*` figures.

use crate::units::imported::{Hat, Resident};
use mmorpg_core::{ItemId, PlayerClass};

/// One zone's look: a texture of the zone's family and a palette colour.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ZoneLook {
    /// The zone's id in the mesh (`cloth`, `leather`, `metal`).
    pub zone: &'static str,
    pub texture: &'static str,
    pub colour: &'static str,
}

/// An item from the garment library: its slot, one mesh and a look per zone it may have.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GarmentItem {
    /// The library slot (`helm`, `chest`, `legs`, `boots`, …); it must be the mesh's.
    pub slot: &'static str,
    pub mesh: &'static str,
    /// Looks by zone; a zone the mesh has but this list lacks is an error at resolution.
    pub zones: &'static [ZoneLook],
}

/// The library slot headwear is worn in: the viewer's headwear choice may take it off.
pub const HELM_SLOT: &str = "helm";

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

const fn look(zone: &'static str, texture: &'static str, colour: &'static str) -> ZoneLook {
    ZoneLook {
        zone,
        texture,
        colour,
    }
}

/// The Ranger's wool, leather and iron in forest green, saddle brown and iron, as asset-tooling's
/// review set paints the outfit (`review/humanoid-clothing/examples.json`, `ranger`).
const RANGER_LOOK: &[ZoneLook] = &[
    look("cloth", "wool", "forest"),
    look("leather", "leather", "saddle"),
    look("metal", "iron", "iron"),
];

/// The Peasant's linen shirt with tan leather and brass (`examples.json`, `peasant`).
const PEASANT_LOOK: &[ZoneLook] = &[
    look("cloth", "linen", "linen"),
    look("leather", "leather", "tan"),
    look("metal", "brass", "brass"),
];

/// The Peasant's walnut wool trousers.
const PEASANT_TROUSERS_LOOK: &[ZoneLook] = &[look("cloth", "wool", "walnut")];

const fn ranger(slot: &'static str, mesh: &'static str) -> GarmentItem {
    GarmentItem {
        slot,
        mesh,
        zones: RANGER_LOOK,
    }
}

/// The Ranger's hood, the one item in the `helm` slot.
pub const RANGER_HOOD: GarmentItem = ranger(HELM_SLOT, "ranger.hood");
/// The Ranger's tunic.
pub const RANGER_TUNIC: GarmentItem = ranger("chest", "ranger.tunic");

/// The Ranger's starter outfit: hood, tunic, pauldron, bracers, belts, trousers and boots.
pub const RANGER_OUTFIT: [GarmentItem; 7] = [
    RANGER_HOOD,
    RANGER_TUNIC,
    ranger("shoulders", "ranger.pauldron"),
    ranger("arms", "ranger.bracers"),
    ranger("belt", "ranger.belts"),
    ranger("legs", "ranger.trousers"),
    ranger("boots", "ranger.boots"),
];

/// The Peasant's shirt.
pub const PEASANT_SHIRT: GarmentItem = GarmentItem {
    slot: "chest",
    mesh: "peasant.shirt",
    zones: PEASANT_LOOK,
};
/// The Peasant's trousers.
pub const PEASANT_TROUSERS: GarmentItem = GarmentItem {
    slot: "legs",
    mesh: "peasant.trousers",
    zones: PEASANT_TROUSERS_LOOK,
};
/// The Peasant's boots.
pub const PEASANT_BOOTS: GarmentItem = GarmentItem {
    slot: "boots",
    mesh: "peasant.boots",
    zones: PEASANT_LOOK,
};

/// The Peasant's shirt, trousers and boots: the commoners' clothes.
pub const PEASANT_OUTFIT: [GarmentItem; 3] = [PEASANT_SHIRT, PEASANT_TROUSERS, PEASANT_BOOTS];

/// The garment library outfit a class starts in, if its pieces are in the library: the Ranger
/// class and the default (unclassed) look wear the Ranger's. `None` keeps the
/// `humanoid-ranger-*` figure's class outfit until the class's pieces are released.
#[must_use]
pub const fn starter_outfit(class: Option<PlayerClass>) -> Option<&'static [GarmentItem]> {
    match class {
        None | Some(PlayerClass::Ranger) => Some(&RANGER_OUTFIT),
        Some(
            PlayerClass::Warden
            | PlayerClass::Arcanist
            | PlayerClass::Necromancer
            | PlayerClass::Rogue
            | PlayerClass::Cleric
            | PlayerClass::Druid,
        ) => None,
    }
}

/// The clothes a resident wears from the garment library, if they are in it: the commoners wear
/// the Peasant's. `None` keeps the resident's `humanoid-appearance` preset on the Ranger figure.
#[must_use]
pub const fn resident_outfit(resident: Resident) -> Option<&'static [GarmentItem]> {
    match resident {
        Resident::Villager | Resident::VillagerWoman => Some(&PEASANT_OUTFIT),
        Resident::Marshal
        | Resident::Guard
        | Resident::Innkeeper
        | Resident::Farmer
        | Resident::Healer
        | Resident::Tanner
        | Resident::Marauder
        | Resident::RedbrandBandit
        | Resident::RedbrandCrossbowman
        | Resident::RedbrandBrute
        | Resident::Thorn
        | Resident::Garrick => None,
    }
}

/// A catalog armour item's look in the garment library: a library item, dyed by the drop.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DropGarment {
    pub item: ItemId,
    pub garment: GarmentItem,
    /// Zone colours the drop dyes the garment (palette ids): loot colours.
    pub dyes: &'static [(&'static str, &'static str)],
}

impl DropGarment {
    /// The garment as the drop wears it.
    #[must_use]
    pub fn worn(self) -> Worn {
        self.dyes
            .iter()
            .fold(Worn::new(self.garment), |worn, &(zone, colour)| {
                worn.with_colour(zone, colour)
            })
    }
}

/// The catalog's cloth and leather armour as looks of the library's Ranger and Peasant meshes.
/// The plate drops (Captain's Scarred Brigandine, Marshal's Commendation Greaves) wait for the
/// knight's plates (asset-tooling #846 c).
pub const DROP_GARMENTS: [DropGarment; 6] = [
    // Cloth Hood: the hood in coarse undyed linen.
    DropGarment {
        item: ItemId::new(6),
        garment: GarmentItem {
            slot: HELM_SLOT,
            mesh: "ranger.hood",
            zones: &[look("cloth", "linen.poor", "undyed")],
        },
        dyes: &[],
    },
    // Padded Tunic: the Peasant's shirt in coarse ash-grey wool.
    DropGarment {
        item: ItemId::new(7),
        garment: GarmentItem {
            slot: "chest",
            mesh: "peasant.shirt",
            zones: &[
                look("cloth", "wool.poor", "ash"),
                look("leather", "leather", "tan"),
                look("metal", "iron", "iron"),
            ],
        },
        dyes: &[],
    },
    // Padded Trousers: the Peasant's trousers in the same wool.
    DropGarment {
        item: ItemId::new(8),
        garment: GarmentItem {
            slot: "legs",
            mesh: "peasant.trousers",
            zones: &[look("cloth", "wool.poor", "ash")],
        },
        dyes: &[],
    },
    // Worn Boots: the Peasant's boots in dark, scuffed leather.
    DropGarment {
        item: ItemId::new(9),
        garment: GarmentItem {
            slot: "boots",
            mesh: "peasant.boots",
            zones: &[look("leather", "leather.dark", "walnut")],
        },
        dyes: &[],
    },
    // Greyfang Scout Jerkin: the Ranger's tunic dyed moss and black.
    DropGarment {
        item: ItemId::new(13),
        garment: RANGER_TUNIC,
        dyes: &[("cloth", "moss"), ("leather", "black")],
    },
    // Hollow-Delver's Cowl: the Ranger's hood dyed charcoal.
    DropGarment {
        item: ItemId::new(14),
        garment: RANGER_HOOD,
        dyes: &[("cloth", "charcoal")],
    },
];

/// The garment an equipped armour drop wears, if the library has its look.
#[must_use]
pub fn drop_garment(item: ItemId) -> Option<Worn> {
    DROP_GARMENTS
        .iter()
        .find(|drop| drop.item == item)
        .map(|drop| drop.worn())
}

/// What a player wears of `outfit` with the armour `drops` equipped (the viewer's) under the
/// headwear choice `hat`: the viewer's choice (`Some`), `Some(None)` bare-headed, or `None` for
/// everyone else. Each drop replaces the outfit's item in its slot. Helm-slot items stay for
/// the class's own headwear and the hood; an item or no headwear takes them off. `None` when a
/// drop has no look in the library: the player keeps the figure.
#[must_use]
pub fn wardrobe(
    outfit: &[GarmentItem],
    drops: impl IntoIterator<Item = ItemId>,
    hat: Option<Option<Hat>>,
) -> Option<Vec<Worn>> {
    let hooded = matches!(hat, None | Some(Some(Hat::Class | Hat::Hood)));
    let mut worn: Vec<Worn> = outfit.iter().copied().map(Worn::new).collect();
    for drop in drops {
        worn.push(drop_garment(drop)?);
    }
    worn.retain(|item| hooded || item.item.slot != HELM_SLOT);
    Some(worn)
}

/// What a player of class `class` (None: unclassed) wears from the library with `drops` under
/// `hat` ([`wardrobe`]), or `None` when the class or a drop is not in it.
#[must_use]
pub fn player_wardrobe(
    class: Option<PlayerClass>,
    drops: impl IntoIterator<Item = ItemId>,
    hat: Option<Option<Hat>>,
) -> Option<Vec<Worn>> {
    wardrobe(starter_outfit(class)?, drops, hat)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mmorpg_core::{EquipmentSlot, item_template};

    #[test]
    fn the_ranger_and_the_unclassed_look_wear_the_library_outfit() {
        assert_eq!(starter_outfit(None), Some(&RANGER_OUTFIT[..]));
        assert_eq!(
            starter_outfit(Some(PlayerClass::Ranger)),
            Some(&RANGER_OUTFIT[..])
        );
        assert_eq!(starter_outfit(Some(PlayerClass::Warden)), None);
        let count = |hat| wardrobe(&RANGER_OUTFIT, [], hat).map(|worn| worn.len());
        assert_eq!(count(None), Some(7));
        assert_eq!(count(Some(Some(Hat::Hood))), Some(7));
        assert_eq!(count(Some(Some(Hat::Cap))), Some(6));
        assert_eq!(count(Some(None)), Some(6));
    }

    #[test]
    fn loot_dyes_a_zone_and_keeps_the_others() {
        let worn = Worn::new(RANGER_TUNIC).with_colour("cloth", "woad");
        assert_eq!(worn.look("cloth"), Some(("wool", "woad")));
        assert_eq!(worn.look("leather"), Some(("leather", "saddle")));
        assert_eq!(
            worn.with_colour("cloth", "madder").look("cloth"),
            Some(("wool", "madder"))
        );
        let jerkin = drop_garment(ItemId::new(13)).expect("the jerkin is a dyed tunic");
        assert_eq!(jerkin.look("cloth"), Some(("wool", "moss")));
        assert_eq!(jerkin.look("metal"), Some(("iron", "iron")));
    }

    #[test]
    fn drops_replace_their_slot_and_unknown_drops_keep_the_figure() {
        let worn = wardrobe(&RANGER_OUTFIT, [ItemId::new(7), ItemId::new(14)], None)
            .expect("both drops are in the library");
        assert_eq!(worn.len(), 9, "the resolver keeps the last item per slot");
        assert_eq!(worn[7].item.mesh, "peasant.shirt");
        // A drop's look is gone with the hood when the viewer wears a cap.
        let capped = wardrobe(&RANGER_OUTFIT, [ItemId::new(14)], Some(Some(Hat::Cap))).unwrap();
        assert!(capped.iter().all(|item| item.item.slot != HELM_SLOT));
        // The brigandine waits for the knight's plates.
        assert_eq!(wardrobe(&RANGER_OUTFIT, [ItemId::new(16)], None), None);
        assert_eq!(
            player_wardrobe(Some(PlayerClass::Cleric), [], None),
            None,
            "the Cleric's robes are not in the library yet"
        );
    }

    #[test]
    fn every_drop_garment_is_an_armour_item_in_its_slot() {
        let slot = |slot: EquipmentSlot| match slot {
            EquipmentSlot::Head => Some(HELM_SLOT),
            EquipmentSlot::Chest => Some("chest"),
            EquipmentSlot::Legs => Some("legs"),
            EquipmentSlot::Feet => Some("boots"),
            EquipmentSlot::MainHand | EquipmentSlot::OffHand => None,
        };
        for drop in DROP_GARMENTS {
            let template = item_template(drop.item).expect("a catalog item");
            assert_eq!(
                template.slot.and_then(slot),
                Some(drop.garment.slot),
                "{}",
                template.name
            );
        }
    }

    #[test]
    fn the_commoners_wear_the_peasant_clothes() {
        assert_eq!(
            resident_outfit(Resident::Villager),
            Some(&PEASANT_OUTFIT[..])
        );
        assert_eq!(
            resident_outfit(Resident::VillagerWoman),
            Some(&PEASANT_OUTFIT[..])
        );
        assert_eq!(resident_outfit(Resident::Guard), None);
    }
}
