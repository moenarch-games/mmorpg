//! What characters wear from the garment library: game data, not assets (#1338 f). An item
//! names its slot, its garment mesh, a texture for each of the mesh's material zones and a
//! palette colour per zone (each zone its own tint); loot may dye the colours
//! ([`Worn::with_colour`]). A class starter outfit and a resident's clothes are lists of such
//! items, and an equipped armour drop is the catalog item's [`DropGarment`]: library meshes in
//! one of the drop looks.
//!
//! The looks are asset-tooling's review set (`review/humanoid-clothing/examples.json`): an
//! outfit's zone looks, with per-mesh overrides ([`GarmentItem::overrides`]). Every class has
//! its outfit in the library (asset-tooling #852), the plate drops wear the knight's plates,
//! and the commoners' clothes are named for the residents. The guards', healers', marshal's and
//! enemies' clothes are not in the library: they keep the `humanoid-ranger-*` figures.

use crate::units::imported::{Hat, Resident};
use mmorpg_core::{ItemId, PlayerClass};

/// One zone's look: a texture of the zone's family and a palette colour.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ZoneLook {
    /// The zone's id in the mesh (`cloth`, `trim`, `lining`, `patch`, `leather`, `sole`,
    /// `metal`).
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
    /// The outfit's looks by zone; a zone the mesh has but neither list names is an error at
    /// resolution.
    pub zones: &'static [ZoneLook],
    /// This mesh's own looks, before [`Self::zones`] (a mantle lined differently from the robe).
    pub overrides: &'static [ZoneLook],
}

impl GarmentItem {
    /// The item with this mesh's own zone looks.
    #[must_use]
    pub const fn with(self, overrides: &'static [ZoneLook]) -> Self {
        Self { overrides, ..self }
    }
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

    /// The texture and colour zone `zone` wears: the mesh's own look, else the outfit's, in
    /// any loot colour.
    #[must_use]
    pub fn look(&self, zone: &str) -> Option<(&'static str, &str)> {
        let look = self
            .item
            .overrides
            .iter()
            .chain(self.item.zones)
            .find(|look| look.zone == zone)?;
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

/// `mesh` in `slot` in the outfit looks `zones`.
const fn wear(slot: &'static str, mesh: &'static str, zones: &'static [ZoneLook]) -> GarmentItem {
    GarmentItem {
        slot,
        mesh,
        zones,
        overrides: &[],
    }
}

/// The Ranger's wool, leather and iron in forest green, saddle brown and iron (`ranger`).
const RANGER_LOOK: &[ZoneLook] = &[
    look("cloth", "wool", "forest"),
    look("leather", "leather", "saddle"),
    look("metal", "iron", "iron"),
];

/// The Peasant's linen shirt with tan leather and brass (`peasant`).
const PEASANT_LOOK: &[ZoneLook] = &[
    look("cloth", "linen", "linen"),
    look("leather", "leather", "tan"),
    look("metal", "brass", "brass"),
];

/// The Peasant's walnut wool trousers.
const PEASANT_TROUSERS_LOOK: &[ZoneLook] = &[look("cloth", "wool", "walnut")];

/// The Ranger's hood, the one item in the `helm` slot.
pub const RANGER_HOOD: GarmentItem = wear(HELM_SLOT, "ranger.hood", RANGER_LOOK);
/// The Ranger's tunic.
pub const RANGER_TUNIC: GarmentItem = wear("chest", "ranger.tunic", RANGER_LOOK);

/// The Ranger's starter outfit: hood, tunic, pauldron, bracers, belts, trousers and boots.
pub const RANGER_OUTFIT: [GarmentItem; 7] = [
    RANGER_HOOD,
    RANGER_TUNIC,
    wear("shoulders", "ranger.pauldron", RANGER_LOOK),
    wear("arms", "ranger.bracers", RANGER_LOOK),
    wear("belt", "ranger.belts", RANGER_LOOK),
    wear("legs", "ranger.trousers", RANGER_LOOK),
    wear("boots", "ranger.boots", RANGER_LOOK),
];

/// The Peasant's shirt.
pub const PEASANT_SHIRT: GarmentItem = wear("chest", "peasant.shirt", PEASANT_LOOK);
/// The Peasant's trousers.
pub const PEASANT_TROUSERS: GarmentItem = wear("legs", "peasant.trousers", PEASANT_TROUSERS_LOOK);
/// The Peasant's boots.
pub const PEASANT_BOOTS: GarmentItem = wear("boots", "peasant.boots", PEASANT_LOOK);

/// The Peasant's shirt, trousers and boots.
pub const PEASANT_OUTFIT: [GarmentItem; 3] = [PEASANT_SHIRT, PEASANT_TROUSERS, PEASANT_BOOTS];

/// The Warden (`class.warden`): the knight's plate in steel over a teal arming coat, a teal
/// tabard edged in ash.
const WARDEN_LOOK: &[ZoneLook] = &[
    look("cloth", "wool", "teal"),
    look("trim", "wool.fine", "ash"),
    look("lining", "linen", "linen"),
    look("patch", "wool.fine", "ash"),
    look("leather", "leather", "saddle"),
    look("sole", "leather.dark", "black"),
    look("metal", "steel", "steel"),
];

/// The Warden's starter outfit.
pub const WARDEN_OUTFIT: [GarmentItem; 8] = [
    wear(HELM_SLOT, "plate.helm", WARDEN_LOOK),
    wear("chest", "plate.cuirass", WARDEN_LOOK).with(&[
        look("cloth", "linen.poor", "undyed"),
        look("trim", "wool", "walnut"),
    ]),
    wear("overgarment", "tabard", WARDEN_LOOK),
    wear("shoulders", "plate.pauldrons", WARDEN_LOOK),
    wear("arms", "plate.vambraces", WARDEN_LOOK),
    wear("gloves", "plate.gauntlets", WARDEN_LOOK),
    wear("legs", "plate.legs", WARDEN_LOOK).with(&[
        look("cloth", "wool", "charcoal"),
        look("trim", "wool", "charcoal"),
    ]),
    wear("boots", "plate.sabatons", WARDEN_LOOK),
];

/// The Arcanist (`class.arcanist`): indigo robe and bell sleeves lined in lavender, a lavender
/// mantle, a weld sash, turnshoes.
const ARCANIST_LOOK: &[ZoneLook] = &[
    look("cloth", "wool.fine", "indigo"),
    look("trim", "wool.fine", "lavender"),
    look("lining", "linen.fine", "lavender"),
    look("patch", "wool.fine", "lavender"),
    look("leather", "leather", "black"),
    look("sole", "leather.dark", "black"),
    look("metal", "brass", "gold"),
];

/// The Arcanist's starter outfit.
pub const ARCANIST_OUTFIT: [GarmentItem; 5] = [
    wear("chest", "robe", ARCANIST_LOOK),
    wear("arms", "sleeves.bell", ARCANIST_LOOK),
    wear("overgarment", "mantle", ARCANIST_LOOK).with(&[
        look("cloth", "wool.fine", "lavender"),
        look("trim", "wool.fine", "weld"),
        look("lining", "linen.fine", "indigo"),
    ]),
    wear("belt", "belt.sash", ARCANIST_LOOK).with(&[
        look("cloth", "linen.fine", "weld"),
        look("trim", "linen.fine", "weld"),
    ]),
    wear("boots", "footwear.shoes", ARCANIST_LOOK),
];

/// The Necromancer (`class.necromancer`): a deep hood, torn robe, sleeves and mantle in charcoal
/// and dusk violet, bone beads, ankle boots.
const NECROMANCER_LOOK: &[ZoneLook] = &[
    look("cloth", "wool.poor", "charcoal"),
    look("trim", "wool.poor", "violet"),
    look("lining", "linen.poor", "violet"),
    look("patch", "wool.poor", "violet"),
    look("leather", "leather.dark", "black"),
    look("sole", "leather.dark", "black"),
    look("metal", "iron", "iron"),
];

/// The Necromancer's starter outfit.
pub const NECROMANCER_OUTFIT: [GarmentItem; 6] = [
    wear(HELM_SLOT, "hood", NECROMANCER_LOOK).with(&[
        look("cloth", "wool.poor", "violet"),
        look("trim", "wool.poor", "charcoal"),
    ]),
    wear("chest", "robe.tattered", NECROMANCER_LOOK),
    wear("arms", "sleeves.tattered", NECROMANCER_LOOK),
    wear("overgarment", "mantle.tattered", NECROMANCER_LOOK).with(&[
        look("cloth", "wool.poor", "violet"),
        look("leather", "horn", "bone"),
    ]),
    wear("belt", "belt", NECROMANCER_LOOK),
    wear("boots", "footwear.ankleboots", NECROMANCER_LOOK),
];

/// The Rogue (`class.rogue`): a charcoal cowl, quilted jerkin, wound forearms, a torn walnut
/// cape, an oxblood sash, the Ranger's trousers and boots.
const ROGUE_LOOK: &[ZoneLook] = &[
    look("cloth", "wool", "charcoal"),
    look("trim", "wool", "oxblood"),
    look("lining", "linen", "ash"),
    look("patch", "wool", "oxblood"),
    look("leather", "leather.dark", "black"),
    look("sole", "leather.dark", "black"),
    look("metal", "iron", "iron"),
];

/// The Rogue's starter outfit.
pub const ROGUE_OUTFIT: [GarmentItem; 7] = [
    wear(HELM_SLOT, "cowl", ROGUE_LOOK),
    wear("chest", "jerkin", ROGUE_LOOK),
    wear("arms", "wraps.forearm", ROGUE_LOOK).with(&[
        look("cloth", "linen.poor", "ash"),
        look("trim", "wool", "charcoal"),
    ]),
    wear("overgarment", "cape.shoulder", ROGUE_LOOK).with(&[
        look("cloth", "wool.poor", "walnut"),
        look("trim", "wool", "oxblood"),
    ]),
    wear("belt", "belt.sash", ROGUE_LOOK).with(&[
        look("cloth", "wool", "oxblood"),
        look("trim", "wool", "oxblood"),
    ]),
    wear("legs", "ranger.trousers", ROGUE_LOOK),
    wear("boots", "ranger.boots", ROGUE_LOOK),
];

/// The Cleric (`class.cleric`): an ivory robe and fitted sleeves with gilded cuffs, a white
/// tabard edged in weld, gilded spaulders, sandals.
const CLERIC_LOOK: &[ZoneLook] = &[
    look("cloth", "linen.fine", "ivory"),
    look("trim", "linen.fine", "weld"),
    look("lining", "linen.fine", "weld"),
    look("patch", "wool.fine", "weld"),
    look("leather", "leather", "tan"),
    look("sole", "leather", "saddle"),
    look("metal", "brass", "gold"),
];

/// The Cleric's starter outfit.
pub const CLERIC_OUTFIT: [GarmentItem; 6] = [
    wear("chest", "robe", CLERIC_LOOK),
    wear("arms", "sleeves.fitted", CLERIC_LOOK),
    wear("overgarment", "tabard", CLERIC_LOOK).with(&[look("cloth", "linen.fine", "white")]),
    wear("shoulders", "plate.pauldrons", CLERIC_LOOK).with(&[look("metal", "steel", "gold")]),
    wear("belt", "belt", CLERIC_LOOK),
    wear("boots", "footwear.sandals", CLERIC_LOOK),
];

/// The Druid (`class.druid`): a moss robe and frayed sleeves, a mantle of leaves, an antler
/// circlet, a rope belt, leg wraps.
const DRUID_LOOK: &[ZoneLook] = &[
    look("cloth", "wool.poor", "moss"),
    look("trim", "wool.poor", "walnut"),
    look("lining", "linen.poor", "sage"),
    look("patch", "linen", "sage"),
    look("leather", "horn", "bone"),
    look("sole", "leather.dark", "saddle"),
    look("metal", "brass", "brass"),
];

/// The Druid's starter outfit.
pub const DRUID_OUTFIT: [GarmentItem; 6] = [
    wear(HELM_SLOT, "circlet.antler", DRUID_LOOK).with(&[look("trim", "wool", "moss")]),
    wear("chest", "robe", DRUID_LOOK),
    wear("arms", "sleeves.tattered", DRUID_LOOK),
    wear("overgarment", "mantle.leaves", DRUID_LOOK).with(&[
        look("cloth", "wool.poor", "walnut"),
        look("patch", "linen", "moss"),
    ]),
    wear("belt", "belt.rope", DRUID_LOOK).with(&[look("cloth", "linen.poor", "straw")]),
    wear("boots", "footwear.wraps", DRUID_LOOK).with(&[
        look("cloth", "wool.poor", "walnut"),
        look("leather", "leather", "saddle"),
        look("trim", "wool", "moss"),
    ]),
];

/// The garment library outfit a class starts in; the default (unclassed) look wears the
/// Ranger's.
#[must_use]
pub const fn starter_outfit(class: Option<PlayerClass>) -> &'static [GarmentItem] {
    match class {
        None | Some(PlayerClass::Ranger) => &RANGER_OUTFIT,
        Some(PlayerClass::Warden) => &WARDEN_OUTFIT,
        Some(PlayerClass::Arcanist) => &ARCANIST_OUTFIT,
        Some(PlayerClass::Necromancer) => &NECROMANCER_OUTFIT,
        Some(PlayerClass::Rogue) => &ROGUE_OUTFIT,
        Some(PlayerClass::Cleric) => &CLERIC_OUTFIT,
        Some(PlayerClass::Druid) => &DRUID_OUTFIT,
    }
}

/// The commoners' looks (`commoner.*`): the labourer's patched short tunic, cap and leg wraps.
const LABOURER_LOOK: &[ZoneLook] = &[
    look("cloth", "wool.poor", "walnut"),
    look("trim", "linen.poor", "undyed"),
    look("lining", "linen", "linen"),
    look("patch", "wool", "sage"),
    look("leather", "leather.dark", "saddle"),
    look("sole", "leather.dark", "black"),
    look("metal", "iron", "iron"),
];

/// The labourer's clothes.
pub const LABOURER_OUTFIT: [GarmentItem; 4] = [
    wear(HELM_SLOT, "commoner.cap", LABOURER_LOOK).with(&[
        look("cloth", "wool", "russet"),
        look("trim", "wool.poor", "walnut"),
    ]),
    wear("chest", "commoner.tunic.short", LABOURER_LOOK),
    wear("legs", "peasant.trousers", LABOURER_LOOK).with(&[look("cloth", "wool.poor", "ash")]),
    wear("boots", "footwear.wraps", LABOURER_LOOK).with(&[
        look("cloth", "wool.poor", "walnut"),
        look("trim", "wool", "russet"),
    ]),
];

/// The farmwife's shirt, laced bodice, patched skirt, coif and turnshoes.
const FARMWIFE_LOOK: &[ZoneLook] = &[
    look("cloth", "linen", "undyed"),
    look("trim", "linen.fine", "undyed"),
    look("lining", "linen", "linen"),
    look("patch", "linen.poor", "straw"),
    look("leather", "leather.dark", "black"),
    look("sole", "leather.dark", "black"),
    look("metal", "brass", "brass"),
];

/// The farmwife's clothes.
pub const FARMWIFE_OUTFIT: [GarmentItem; 5] = [
    wear(HELM_SLOT, "commoner.coif", FARMWIFE_LOOK),
    wear("chest", "commoner.shirt", FARMWIFE_LOOK),
    wear("overgarment", "commoner.bodice", FARMWIFE_LOOK).with(&[
        look("cloth", "wool.fine", "madder"),
        look("trim", "linen.fine", "undyed"),
    ]),
    wear("legs", "commoner.skirt", FARMWIFE_LOOK).with(&[
        look("cloth", "wool.poor", "woad.pale"),
        look("trim", "wool", "walnut"),
    ]),
    wear("boots", "footwear.shoes", FARMWIFE_LOOK).with(&[look("leather", "leather", "saddle")]),
];

/// The clothes a resident wears from the garment library, if they are in it: the villagers
/// the commoners'. `None` keeps the resident's `humanoid-appearance` preset on the Ranger figure
/// (the clients draw residents there for now).
#[must_use]
pub const fn resident_outfit(resident: Resident) -> Option<&'static [GarmentItem]> {
    match resident {
        Resident::Villager => Some(&LABOURER_OUTFIT),
        Resident::VillagerWoman => Some(&FARMWIFE_OUTFIT),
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
        | Resident::Deserter
        | Resident::Garrick => None,
    }
}

/// The plate drops in polished steel over undyed cloth (`drop.steel`).
pub const DROP_STEEL: &[ZoneLook] = &[
    look("cloth", "linen.poor", "undyed"),
    look("trim", "wool", "walnut"),
    look("lining", "linen", "linen"),
    look("patch", "linen", "linen"),
    look("leather", "leather", "saddle"),
    look("sole", "leather.dark", "black"),
    look("metal", "steel", "steel"),
];

/// The plate drops in hammered iron over russet wool and black leather (`drop.iron`).
pub const DROP_IRON: &[ZoneLook] = &[
    look("cloth", "wool", "russet"),
    look("trim", "wool", "charcoal"),
    look("lining", "linen", "linen"),
    look("patch", "wool", "russet"),
    look("leather", "leather.dark", "black"),
    look("sole", "leather.dark", "black"),
    look("metal", "iron", "iron"),
];

/// The plate drops in blackened steel over woad wool (`drop.blackened`).
pub const DROP_BLACKENED: &[ZoneLook] = &[
    look("cloth", "wool.fine", "woad"),
    look("trim", "wool", "tan"),
    look("lining", "linen", "linen"),
    look("patch", "wool.fine", "woad"),
    look("leather", "leather", "tan"),
    look("sole", "leather.dark", "black"),
    look("metal", "steel", "charcoal"),
];

/// A catalog armour item's look in the garment library: library items, dyed by the drop.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DropGarment {
    pub item: ItemId,
    /// The pieces it wears, each replacing the outfit's in its slot: a chest plate brings its
    /// pauldrons.
    pub garments: &'static [GarmentItem],
    /// Zone colours the drop dyes the garments (palette ids): loot colours.
    pub dyes: &'static [(&'static str, &'static str)],
}

impl DropGarment {
    /// The garments as the drop wears them.
    pub fn worn(self) -> impl Iterator<Item = Worn> {
        self.garments.iter().map(move |&garment| {
            self.dyes
                .iter()
                .fold(Worn::new(garment), |worn, &(zone, colour)| {
                    worn.with_colour(zone, colour)
                })
        })
    }
}

/// The catalog's armour as library looks: the cloth and leather drops as looks of the Ranger
/// and Peasant meshes, the plate drops as the knight's plates in a drop look.
pub const DROP_GARMENTS: [DropGarment; 10] = [
    // Cloth Hood: the hood in coarse undyed linen.
    DropGarment {
        item: ItemId::new(6),
        garments: &[wear(
            HELM_SLOT,
            "ranger.hood",
            &[look("cloth", "linen.poor", "undyed")],
        )],
        dyes: &[],
    },
    // Padded Tunic: the Peasant's shirt in coarse ash-grey wool.
    DropGarment {
        item: ItemId::new(7),
        garments: &[wear(
            "chest",
            "peasant.shirt",
            &[
                look("cloth", "wool.poor", "ash"),
                look("leather", "leather", "tan"),
                look("metal", "iron", "iron"),
            ],
        )],
        dyes: &[],
    },
    // Padded Trousers: the Peasant's trousers in the same wool.
    DropGarment {
        item: ItemId::new(8),
        garments: &[wear(
            "legs",
            "peasant.trousers",
            &[look("cloth", "wool.poor", "ash")],
        )],
        dyes: &[],
    },
    // Worn Boots: the Peasant's boots in dark, scuffed leather.
    DropGarment {
        item: ItemId::new(9),
        garments: &[wear(
            "boots",
            "peasant.boots",
            &[look("leather", "leather.dark", "walnut")],
        )],
        dyes: &[],
    },
    // Greyfang Scout Jerkin: the Ranger's tunic dyed moss and black.
    DropGarment {
        item: ItemId::new(13),
        garments: &[RANGER_TUNIC],
        dyes: &[("cloth", "moss"), ("leather", "black")],
    },
    // Hollow-Delver's Cowl: the Ranger's hood dyed charcoal.
    DropGarment {
        item: ItemId::new(14),
        garments: &[RANGER_HOOD],
        dyes: &[("cloth", "charcoal")],
    },
    // Captain's Scarred Brigandine: the cuirass and pauldrons in blackened steel.
    DropGarment {
        item: ItemId::new(16),
        garments: &[
            wear("chest", "plate.cuirass", DROP_BLACKENED),
            wear("shoulders", "plate.pauldrons", DROP_BLACKENED),
        ],
        dyes: &[],
    },
    // Marshal's Commendation Greaves: the sabatons in polished steel.
    DropGarment {
        item: ItemId::new(18),
        garments: &[wear("boots", "plate.sabatons", DROP_STEEL)],
        dyes: &[],
    },
    // Ironback Hide Jerkin (#1388): the quilted jerkin in the boar's walnut bristle-hide, its
    // tattered mantle of hide and tusk over the shoulders.
    DropGarment {
        item: ItemId::new(56),
        garments: &[
            wear("chest", "jerkin", DROP_IRONBACK),
            wear("overgarment", "mantle.tattered", DROP_IRONBACK)
                .with(&[look("leather", "horn", "bone")]),
        ],
        dyes: &[],
    },
    // Deserter's Faded Cowl (#1388): the cowl in Redbrand red faded to madder.
    DropGarment {
        item: ItemId::new(57),
        garments: &[wear(HELM_SLOT, "cowl", DROP_DESERTER)],
        dyes: &[],
    },
];

/// Ironback's hide (#1388): walnut wool and dark leather, russet patches, iron fittings.
const DROP_IRONBACK: &[ZoneLook] = &[
    look("cloth", "wool.poor", "walnut"),
    look("trim", "wool", "charcoal"),
    look("lining", "linen", "ash"),
    look("patch", "wool.poor", "russet"),
    look("leather", "leather.dark", "walnut"),
    look("sole", "leather.dark", "black"),
    look("metal", "iron", "iron"),
];

/// The Deserter's faded red (#1388): madder wool, oxblood patches, black leather.
const DROP_DESERTER: &[ZoneLook] = &[
    look("cloth", "wool.poor", "madder"),
    look("trim", "wool", "charcoal"),
    look("lining", "linen", "ash"),
    look("patch", "wool.poor", "oxblood"),
    look("leather", "leather.dark", "black"),
    look("sole", "leather.dark", "black"),
    look("metal", "iron", "iron"),
];

/// The garments an equipped armour drop wears, if the library has its look.
#[must_use]
pub fn drop_garments(item: ItemId) -> Option<Vec<Worn>> {
    DROP_GARMENTS
        .iter()
        .find(|drop| drop.item == item)
        .map(|drop| drop.worn().collect())
}

/// What a player wears of `outfit` with the armour `drops` equipped (the viewer's) under the
/// headwear choice `hat`: the viewer's choice (`Some`), `Some(None)` bare-headed, or `None` for
/// everyone else. Each drop replaces the outfit's item in its slot. The class headwear keeps
/// the outfit's helm-slot item, the hood puts the Ranger's hood in its place (a head drop still
/// replaces it), and an authored item or no headwear takes the helm slot off. `None` when a
/// drop has no look in the library: the player keeps the figure.
#[must_use]
pub fn wardrobe(
    outfit: &[GarmentItem],
    drops: impl IntoIterator<Item = ItemId>,
    hat: Option<Option<Hat>>,
) -> Option<Vec<Worn>> {
    let mut worn: Vec<Worn> = outfit.iter().copied().map(Worn::new).collect();
    if hat == Some(Some(Hat::Hood)) {
        // In the helm's place, so the hooded class outfit keeps its order (and its key).
        match worn.iter_mut().find(|item| item.item.slot == HELM_SLOT) {
            Some(helm) => *helm = Worn::new(RANGER_HOOD),
            None => worn.insert(0, Worn::new(RANGER_HOOD)),
        }
    }
    for drop in drops {
        worn.extend(drop_garments(drop)?);
    }
    if !matches!(hat, None | Some(Some(Hat::Class | Hat::Hood))) {
        worn.retain(|item| item.item.slot != HELM_SLOT);
    }
    Some(worn)
}

/// What a player of class `class` (None: unclassed) wears from the library with `drops` under
/// `hat` ([`wardrobe`]), or `None` when a drop is not in it.
#[must_use]
pub fn player_wardrobe(
    class: Option<PlayerClass>,
    drops: impl IntoIterator<Item = ItemId>,
    hat: Option<Option<Hat>>,
) -> Option<Vec<Worn>> {
    wardrobe(starter_outfit(class), drops, hat)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mmorpg_core::{EquipmentSlot, item_template};

    #[test]
    fn every_class_and_the_unclassed_look_wear_a_library_outfit() {
        assert_eq!(starter_outfit(None), &RANGER_OUTFIT[..]);
        assert_eq!(
            starter_outfit(Some(PlayerClass::Warden)),
            &WARDEN_OUTFIT[..]
        );
        let count = |hat| wardrobe(&RANGER_OUTFIT, [], hat).map(|worn| worn.len());
        assert_eq!(count(None), Some(7));
        assert_eq!(count(Some(Some(Hat::Hood))), Some(7));
        assert_eq!(count(Some(Some(Hat::Cap))), Some(6));
        assert_eq!(count(Some(None)), Some(6));
        // The hood replaces a class's own headwear; the Arcanist has none and gains it.
        let warden = wardrobe(&WARDEN_OUTFIT, [], Some(Some(Hat::Hood))).unwrap();
        let helms: Vec<_> = warden
            .iter()
            .filter(|item| item.item.slot == HELM_SLOT)
            .map(|item| item.item.mesh)
            .collect();
        assert_eq!(helms, ["ranger.hood"]);
        let arcanist = wardrobe(&ARCANIST_OUTFIT, [], Some(Some(Hat::Hood))).unwrap();
        assert_eq!(arcanist.len(), ARCANIST_OUTFIT.len() + 1);
    }

    #[test]
    fn a_mesh_override_comes_before_the_outfit_look_and_loot_before_both() {
        let mantle = Worn::new(ARCANIST_OUTFIT[2]);
        assert_eq!(mantle.look("cloth"), Some(("wool.fine", "lavender")));
        assert_eq!(mantle.look("metal"), Some(("brass", "gold")));
        let dyed = mantle.with_colour("cloth", "woad");
        assert_eq!(dyed.look("cloth"), Some(("wool.fine", "woad")));
        let worn = Worn::new(RANGER_TUNIC).with_colour("cloth", "woad");
        assert_eq!(worn.look("leather"), Some(("leather", "saddle")));
        let jerkin = drop_garments(ItemId::new(13)).expect("the jerkin is a dyed tunic");
        assert_eq!(jerkin[0].look("cloth"), Some(("wool", "moss")));
    }

    #[test]
    fn drops_replace_their_slots() {
        let worn = wardrobe(&RANGER_OUTFIT, [ItemId::new(7), ItemId::new(14)], None)
            .expect("both drops are in the library");
        assert_eq!(worn.len(), 9, "the resolver keeps the last item per slot");
        assert_eq!(worn[7].item.mesh, "peasant.shirt");
        // A head drop is gone with the hood when the viewer wears a cap.
        let capped = wardrobe(&RANGER_OUTFIT, [ItemId::new(14)], Some(Some(Hat::Cap))).unwrap();
        assert!(capped.iter().all(|item| item.item.slot != HELM_SLOT));
        // The brigandine brings the cuirass and its pauldrons.
        let plate = wardrobe(&RANGER_OUTFIT, [ItemId::new(16)], None).unwrap();
        let meshes: Vec<_> = plate[7..].iter().map(|item| item.item.mesh).collect();
        assert_eq!(meshes, ["plate.cuirass", "plate.pauldrons"]);
        assert_eq!(plate[7].look("metal"), Some(("steel", "charcoal")));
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
        let mut armour = 0;
        for template in mmorpg_core::item_catalog() {
            let Some(slot) = template.slot.and_then(slot) else {
                continue;
            };
            armour += 1;
            let drop = DROP_GARMENTS
                .iter()
                .find(|drop| drop.item == template.id)
                .unwrap_or_else(|| panic!("{} has no library look", template.name));
            assert_eq!(drop.garments[0].slot, slot, "{}", template.name);
        }
        assert_eq!(armour, DROP_GARMENTS.len());
        assert!(item_template(ItemId::new(16)).is_some());
    }

    #[test]
    fn the_villagers_wear_the_commoners_clothes() {
        assert_eq!(
            resident_outfit(Resident::Villager),
            Some(&LABOURER_OUTFIT[..])
        );
        assert_eq!(resident_outfit(Resident::Guard), None);
    }
}
