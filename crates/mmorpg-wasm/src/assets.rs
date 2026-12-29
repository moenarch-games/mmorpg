//! The asset names the browser loads by (#1573): bundle directories, entry keys and icon files,
//! as `mmorpg-presentation` names them for both clients, read once per page.
use mmorpg_presentation::{
    assets::{ABILITY_ICONS_BUNDLE, MAX_IMPACT_EFFECTS, WARDEN_ICONS},
    buildings::{INN, MARSHAL_HOUSE},
    crag, ground,
    units::{
        imported::{Figure, Kind, LOD_VARIANTS, Loadout, Resident, WILDLIFE_BUNDLE},
        kit_effects::{SPELL_BUNDLE, STRIKE_BUNDLE},
    },
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use strum::VariantArray;
use tsify::{Ts, Tsify};
use wasm_bindgen::prelude::{JsError, wasm_bindgen};

/// The figures' character keys, also their directories under `characters/`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Tsify)]
#[serde(rename_all = "camelCase")]
pub struct FigureKeys {
    /// The male Ranger figure.
    pub male: String,
    /// The female Ranger figure.
    pub female: String,
    /// The male generic body in underwear (#1332).
    pub body_male: String,
    /// The female generic body.
    pub body_female: String,
}

/// One Warden ability's illustration files in `web/assets/warden-icons/`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Tsify)]
#[serde(rename_all = "camelCase")]
pub struct WardenIconFiles {
    /// The ability it illustrates.
    pub ability: u32,
    /// The 64 px derivative.
    pub regular: String,
    /// The 512 px derivative.
    pub high_dpi: String,
}

/// Whom the residents and humanoid enemies are drawn as from the garment library (#1646), for the
/// page to load ahead of the units.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Tsify)]
#[serde(rename_all = "camelCase")]
pub struct ResidentWear {
    /// Its outfit in the library (`Resident::key`).
    pub key: String,
    /// Whether it stands on the woman's body.
    pub female: bool,
    /// The loadout it carries, if any.
    #[tsify(optional)]
    pub loadout: Option<String>,
}

/// The asset names and bounds both clients load by. Bundle paths are relative to the fetched
/// bundles' root (`web/public`), without a trailing slash.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Tsify)]
#[serde(rename_all = "camelCase")]
pub struct PresentationAssets {
    /// The strike effects bundle (#894).
    pub strike_effects_bundle: String,
    /// The spell effects bundle (#894).
    pub spell_effects_bundle: String,
    /// The terrain layers' bundle directory.
    pub terrain_bundle: String,
    /// The terrain bundle's name, the prefix of its entries.
    pub terrain_key: String,
    /// The walk-in inn's bundle (#158).
    pub inn_bundle: String,
    /// Elden's house's bundle (#158).
    pub marshal_house_bundle: String,
    /// The crag kit's bundle (#668).
    pub crag_kit_bundle: String,
    /// The wildlife release's bundle (#857).
    pub wildlife_bundle: String,
    /// Each beast's and monster's entry (#889, #1704), by imported model kind.
    pub wild_entries: BTreeMap<String, String>,
    /// The bundle each kind's entry is in: the wildlife release's or the monsters kit's (#1704).
    pub entry_bundles: BTreeMap<String, String>,
    /// The variants of a monster's level-of-detail chain, finest first (#1704).
    pub lod_variants: Vec<String>,
    /// The body height (centimetres) each monster is fitted by, standing on its origin (#1704);
    /// a kind it does not list is fitted by its rest bounds.
    pub fit_heights_cm: BTreeMap<String, u32>,
    /// The humanoid figures' character keys.
    pub figures: FigureKeys,
    /// Every resident and humanoid enemy.
    pub residents: Vec<ResidentWear>,
    /// The Warden's ability illustrations.
    pub warden_icons: Vec<WardenIconFiles>,
    /// The other abilities' icons (#1968), files named by ability ID and size.
    pub ability_icons_bundle: String,
    /// Most live impact effects at once.
    pub max_impact_effects: u32,
}

fn assets() -> PresentationAssets {
    PresentationAssets {
        strike_effects_bundle: STRIKE_BUNDLE.to_owned(),
        spell_effects_bundle: SPELL_BUNDLE.to_owned(),
        terrain_bundle: ground::BUNDLE_DIR.to_owned(),
        terrain_key: ground::BUNDLE.to_owned(),
        inn_bundle: INN.bundle.to_owned(),
        marshal_house_bundle: MARSHAL_HOUSE.bundle.to_owned(),
        crag_kit_bundle: crag::BUNDLE.to_owned(),
        wildlife_bundle: WILDLIFE_BUNDLE.to_owned(),
        wild_entries: Kind::VARIANTS
            .iter()
            .filter_map(|kind| Some((kind.name().to_owned(), kind.entry_key()?.to_owned())))
            .collect(),
        entry_bundles: Kind::VARIANTS
            .iter()
            .filter_map(|kind| Some((kind.name().to_owned(), kind.bundle()?.to_owned())))
            .collect(),
        lod_variants: LOD_VARIANTS
            .iter()
            .map(|&variant| variant.to_owned())
            .collect(),
        fit_heights_cm: Kind::VARIANTS
            .iter()
            .filter_map(|kind| {
                let metres = kind.fit_height()?;
                // A body height in whole centimetres.
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                Some((kind.name().to_owned(), (metres * 100.).round() as u32))
            })
            .collect(),
        figures: FigureKeys {
            male: Figure::Male.character().to_owned(),
            female: Figure::Female.character().to_owned(),
            body_male: Figure::Male.body().to_owned(),
            body_female: Figure::Female.body().to_owned(),
        },
        residents: Resident::VARIANTS
            .iter()
            .map(|resident| ResidentWear {
                key: resident.key().to_owned(),
                female: resident.figure() == Figure::Female,
                loadout: resident.loadout().map(Loadout::name).map(str::to_owned),
            })
            .collect(),
        warden_icons: WARDEN_ICONS
            .iter()
            .map(|icon| WardenIconFiles {
                ability: icon.ability,
                regular: icon.regular.to_owned(),
                high_dpi: icon.high_dpi.to_owned(),
            })
            .collect(),
        ability_icons_bundle: ABILITY_ICONS_BUNDLE.to_owned(),
        max_impact_effects: MAX_IMPACT_EFFECTS,
    }
}

/// The asset names and bounds the browser loads by, read once per page.
///
/// # Errors
///
/// When the table does not cross into JavaScript.
#[wasm_bindgen(js_name = presentationAssets)]
pub fn presentation_assets() -> Result<Ts<PresentationAssets>, JsError> {
    Ok(assets().into_ts()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every beast has its wildlife entry and the Ranger none.
    #[test]
    fn every_beast_has_a_wild_entry() {
        let table = assets();
        assert_eq!(table.wild_entries.len(), Kind::VARIANTS.len() - 1);
        assert!(!table.wild_entries.contains_key("Ranger"));
        assert_eq!(table.wild_entries["Lurker"], "greyhaven.wild.marsh-lurker");
        assert_eq!(table.wild_entries["Ogre"], "greyhaven.monster.hill-ogre");
        assert_eq!(table.entry_bundles["Ogre"], "characters/greyhaven.monsters");
        assert_eq!(table.entry_bundles["Lurker"], WILDLIFE_BUNDLE);
        assert_eq!(table.fit_heights_cm["Ogre"], 280);
        assert!(!table.fit_heights_cm.contains_key("Wolf"));
    }
}
