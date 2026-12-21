//! The item catalog's finds (#918) as content: `content/greyhaven/items/finds.json` names each
//! rolled variant, named and smith-made item with its base, weight, quality, trait, model and
//! source. The rules (rolling a variant, shaping strikes, the item line) stay generic in
//! [`mmorpg_core::finds`]; [`mmorpg_core::item_find`] reads this table.

use std::sync::LazyLock;

use serde::Deserialize;

use mmorpg_core::content_sources::{self as sources, File, Sources, shape};

use super::items::Catalog;
use mmorpg_core::{ItemFind, ItemQuality, ItemTrait, NamedWeapon};

const SOURCE: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../content/greyhaven/items/finds.json"
));

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct Source {
    version: u32,
    #[serde(default, rename = "note")]
    _note: mmorpg_core::content_sources::Note,
    finds: Vec<Row>,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct Row {
    item: String,
    #[serde(default)]
    base: Option<String>,
    #[serde(default)]
    weight: u16,
    #[serde(default)]
    quality: Quality,
    #[serde(default, rename = "trait")]
    trait_: Option<Trait>,
    /// A named weapon's humanoid-equipment asset.
    #[serde(default)]
    model: Option<String>,
    #[serde(default, rename = "note")]
    _note: mmorpg_core::content_sources::Note,
    source: String,
}

#[derive(Clone, Copy, Default, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
enum Quality {
    #[default]
    Standard,
    Fine,
    Named,
    Crafted,
}

#[derive(Clone, Copy, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
enum Trait {
    /// Centimetres further.
    Reach(u16),
    /// Percent sooner.
    Recovery(u8),
    /// Degrees wider either side.
    Sweep(u8),
}

/// The named weapons' models by asset name.
const MODELS: [(&str, NamedWeapon); 2] = [
    (
        "equipment.sword.garricks-cleaver",
        NamedWeapon::GarricksCleaver,
    ),
    (
        "equipment.spear.hollowpine-hunter",
        NamedWeapon::HollowpineHunter,
    ),
];

fn parse(source: &str, catalog: &Catalog) -> Result<Vec<ItemFind>, String> {
    let source: Source = serde_json::from_str(source).map_err(|error| error.to_string())?;
    if source.version != 1 {
        return Err(format!("unknown version {}", source.version));
    }
    let mut finds = Vec::with_capacity(source.finds.len());
    for row in source.finds {
        let item = catalog.named(&row.item)?;
        let base = row
            .base
            .as_deref()
            .map(|base| catalog.named(base))
            .transpose()?;
        let named = row
            .model
            .as_deref()
            .map(|model| {
                MODELS
                    .iter()
                    .find(|(name, _)| *name == model)
                    .map(|&(_, weapon)| weapon)
                    .ok_or_else(|| format!("{}: unknown model {model:?}", row.item))
            })
            .transpose()?;
        // One item, one model (#1910): a named weapon's model here is the item's own.
        let own = catalog.template(item).and_then(|template| template.model);
        if let (Some(model), Some(own)) = (row.model.as_deref(), own)
            && model != own
        {
            return Err(format!(
                "{}: its model {model:?} is not the item's own {own:?}",
                row.item
            ));
        }
        let find = ItemFind {
            item,
            base,
            weight: row.weight,
            quality: match row.quality {
                Quality::Standard => ItemQuality::Standard,
                Quality::Fine => ItemQuality::Fine,
                Quality::Named => ItemQuality::Named,
                Quality::Crafted => ItemQuality::Crafted,
            },
            trait_: row.trait_.map(|trait_| match trait_ {
                Trait::Reach(units) => ItemTrait::Reach { units },
                Trait::Recovery(percent) => ItemTrait::Recovery { percent },
                Trait::Sweep(degrees) => ItemTrait::Sweep { degrees },
            }),
            named,
            source: row.source,
        };
        check(&find, catalog).map_err(|error| format!("{}: {error}", row.item))?;
        if finds.iter().any(|other: &ItemFind| other.item == item) {
            return Err(format!("{} appears twice", row.item));
        }
        finds.push(find);
    }
    finds.sort_by_key(|find| find.item);
    Ok(finds)
}

/// A variant rolls from a base of its own slot and family; a named or smith-made item has no
/// base, and only a named weapon has its own model.
fn check(find: &ItemFind, catalog: &Catalog) -> Result<(), String> {
    let template = catalog
        .template(find.item)
        .ok_or("not in the item catalog")?;
    match find.base {
        Some(base) => {
            let base = catalog
                .template(base)
                .ok_or("base not in the item catalog")?;
            if (template.slot, template.weapon) != (base.slot, base.weapon) {
                return Err("a variant must share its base's slot and family".to_owned());
            }
            if find.weight == 0 || find.named.is_some() {
                return Err("a variant has a weight and no model of its own".to_owned());
            }
        }
        None => {
            if !matches!(find.quality, ItemQuality::Named | ItemQuality::Crafted)
                || find.weight != 0
            {
                return Err("an item without a base is named or smith-made, unweighted".to_owned());
            }
            if find.named.is_none() && template.weapon.is_some() {
                return Err("a named weapon has its own model".to_owned());
            }
        }
    }
    Ok(())
}

const PATH: &str = "greyhaven/items/finds.json";

/// The file the loader reads (#1591).
pub(crate) fn files() -> Vec<File> {
    vec![File::new(PATH, "item-finds", SOURCE, shape::<Source>)]
}

/// The item variants and named items of `sources`, over the item `catalog`.
pub(crate) fn load(sources: Sources, catalog: &Catalog) -> Result<Vec<ItemFind>, String> {
    parse(sources.text(PATH, SOURCE), catalog).map_err(|error| format!("items/finds.json: {error}"))
}

#[cfg(test)]
pub(crate) fn schemas() -> Vec<(&'static str, schemars::Schema)> {
    vec![("item-finds", schemars::schema_for!(Source))]
}

static FINDS: LazyLock<Vec<ItemFind>> = LazyLock::new(|| {
    load(sources::active(), super::items::committed()).expect("committed Greyhaven finds are valid")
});

/// Every variant and named item, in item order.
pub(crate) fn finds() -> &'static [ItemFind] {
    &FINDS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_finds_load_and_a_variant_must_share_its_base_family() {
        assert_eq!(finds().len(), 7);
        let spear_from_sword = SOURCE.replacen(
            "\"base\": \"Militia Spear\"",
            "\"base\": \"Militia Shortsword\"",
            1,
        );
        let error = parse(&spear_from_sword, super::super::items::committed())
            .err()
            .unwrap();
        assert!(error.contains("slot and family"), "{error}");
        // A named weapon's model is the one its item names (#1910).
        let another_model = SOURCE.replacen(
            "\"model\": \"equipment.sword.garricks-cleaver\"",
            "\"model\": \"equipment.spear.hollowpine-hunter\"",
            1,
        );
        let error = parse(&another_model, super::super::items::committed())
            .err()
            .unwrap();
        assert!(error.contains("not the item's own"), "{error}");
    }
}
