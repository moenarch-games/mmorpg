//! The item catalog's finds (#918) as content: `content/greyhaven/items/finds.json` names each
//! rolled variant, named and smith-made item with its base, weight, quality, trait, model and
//! source. The rules (rolling a variant, shaping strikes, the item line) stay generic in
//! [`crate::finds`]; [`crate::item_find`] reads this table.

use std::sync::LazyLock;

use serde::Deserialize;

use crate::{ItemFind, ItemQuality, ItemTrait, NamedWeapon, item_template};

const SOURCE: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../content/greyhaven/items/finds.json"
));

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Source {
    version: u32,
    #[serde(default, rename = "note")]
    _note: serde::de::IgnoredAny,
    finds: Vec<Row>,
}

#[derive(Deserialize)]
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
    _note: serde::de::IgnoredAny,
    source: String,
}

#[derive(Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Quality {
    #[default]
    Standard,
    Fine,
    Named,
    Crafted,
}

#[derive(Clone, Copy, Deserialize)]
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

fn parse(source: &str) -> Result<Vec<ItemFind>, String> {
    let source: Source = serde_json::from_str(source).map_err(|error| error.to_string())?;
    if source.version != 1 {
        return Err(format!("unknown version {}", source.version));
    }
    let mut finds = Vec::with_capacity(source.finds.len());
    for row in source.finds {
        let item = super::economy::item_named(&row.item)?;
        let base = row
            .base
            .as_deref()
            .map(super::economy::item_named)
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
        check(&find).map_err(|error| format!("{}: {error}", row.item))?;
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
fn check(find: &ItemFind) -> Result<(), String> {
    let template = item_template(find.item).ok_or("not in the item catalog")?;
    match find.base {
        Some(base) => {
            let base = item_template(base).ok_or("base not in the item catalog")?;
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

static FINDS: LazyLock<Vec<ItemFind>> = LazyLock::new(|| {
    parse(SOURCE)
        .map_err(|error| format!("items/finds.json: {error}"))
        .expect("committed Greyhaven finds are valid")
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
        let error = parse(&spear_from_sword).err().unwrap();
        assert!(error.contains("slot and family"), "{error}");
    }
}
