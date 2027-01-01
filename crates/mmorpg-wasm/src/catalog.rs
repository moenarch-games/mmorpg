//! Content catalog for clients: what projections refer to by ID.
//!
//! Player projections name creatures by template ID and NPCs by NPC ID, and
//! clients read area names from core content. The catalog (format
//! [`CATALOG_FORMAT`]) exports those tables of the hosted [`ZoneContent`] as compact JSON: creature templates (name, family), NPCs
//! (name, role), areas (name), items (name, equipment slot, and the detail line
//! `mmorpg-client-model`'s `items` words, #1280), equipment slot titles and attribute names,
//! vendors (NPC and priced offers with their row text), classes (name, resource), abilities (name,
//! user, unlock level, cost, cast time, cooldown) and quests (name, text, giver, ender, rewards).
//! It carries the content revision (a content hash), so a client can refuse a catalog of other
//! content. Combat numbers, spawn points and AI stay on the server side.

use std::sync::OnceLock;
use strum::VariantArray;

use mmorpg_client_model::items;
use mmorpg_core::ZoneContent;
use mmorpg_greyhaven::terrain_zone::TerrainZone;
use serde::Serialize;

use crate::scenery::home_zone;

pub const CATALOG_FORMAT: &str = "mmorpg.catalog";

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogExport {
    pub format: &'static str,
    /// Decimal `u64`, so JavaScript never rounds it.
    pub content_revision: String,
    pub creature_templates: Vec<CreatureTemplateExport>,
    pub npcs: Vec<NpcExport>,
    pub areas: Vec<AreaNameExport>,
    pub items: Vec<ItemExport>,
    /// Equipment slot titles by wire index (0 main hand … 5 feet).
    pub equipment_slots: Vec<&'static str>,
    /// The attribute names in the order stat totals list them.
    pub attribute_names: [&'static str; 4],
    /// Class choices by wire value (0 Warden, 1 Ranger, 2 Arcanist).
    pub classes: Vec<ClassExport>,
    pub abilities: Vec<AbilityExport>,
    /// Ordered by NPC ID; offer order is the wire offer index.
    pub vendors: Vec<VendorExport>,
    /// Ordered by quest ID.
    pub quests: Vec<QuestExport>,
}

/// A quest as clients present it: dialog text, who gives and ends it and what it grants. What it
/// asks for reaches the page as `mmorpg-client-model`'s quest views.
#[derive(Clone, Debug, Serialize)]
pub struct QuestExport {
    pub id: u32,
    pub name: String,
    pub text: String,
    pub giver: u32,
    pub ender: u32,
    pub experience: u32,
    pub copper: u32,
    /// Item IDs; the reward choice is the index into this list.
    pub choices: Vec<u32>,
}

#[derive(Clone, Debug, Serialize)]
pub struct VendorExport {
    pub npc: u32,
    pub offers: Vec<VendorOfferExport>,
}

/// One unit of `item` costs `price` copper.
#[derive(Clone, Debug, Serialize)]
pub struct VendorOfferExport {
    pub item: u32,
    pub price: u32,
    /// The offer's row: name, price, materials and the item's detail.
    pub text: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct ClassExport {
    pub id: u8,
    pub name: &'static str,
    pub resource: &'static str,
}

/// What clients show and validate about an ability; its effect numbers
/// stay on the server.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AbilityExport {
    pub id: u32,
    pub name: &'static str,
    /// A class name, or `creature`.
    pub user: &'static str,
    pub level: u8,
    pub cost: u16,
    /// 0 for instants.
    pub cast_ticks: u16,
    pub channel: bool,
    pub cooldown: u16,
    /// The tooltip range line, derived from the authoritative range by the shared client
    /// model (#1013): `Self`, `Melee range`, `30 m range` or `30 m range, friendly or self`.
    pub range_label: String,
}

/// A creature template as clients name it.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CreatureTemplateExport {
    pub id: u32,
    pub name: String,
    pub family: &'static str,
}

#[derive(Clone, Debug, Serialize)]
pub struct NpcExport {
    pub id: u32,
    pub name: String,
    pub role: &'static str,
}

#[derive(Clone, Debug, Serialize)]
pub struct AreaNameExport {
    pub id: u32,
    pub name: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemExport {
    pub id: u32,
    pub name: &'static str,
    /// The camel-case equipment slot name, or `null` for plain bag items.
    pub slot: Option<&'static str>,
    /// A find's quality, tactical trait and source (#918), `null` for a standard item.
    pub find: Option<String>,
    /// Its attributes and find joined, empty for a plain bag item.
    pub detail: String,
}

/// The catalog of `content`, every table ordered by ID.
#[must_use]
pub fn catalog(content: &ZoneContent) -> CatalogExport {
    CatalogExport {
        format: CATALOG_FORMAT,
        content_revision: content.revision().to_string(),
        items: mmorpg_core::item_catalog()
            .iter()
            .map(|item| ItemExport {
                id: item.id.get(),
                name: item.name,
                slot: item.slot.map(mmorpg_core::EquipmentSlot::name),
                find: mmorpg_core::find_text(item.id),
                detail: items::item_detail(item.id),
            })
            .collect(),
        equipment_slots: mmorpg_core::EquipmentSlot::VARIANTS
            .iter()
            .map(|slot| items::slot_title(*slot))
            .collect(),
        attribute_names: items::ATTRIBUTE_NAMES,
        vendors: content
            .vendors()
            .iter()
            .map(|(npc, stock)| VendorExport {
                npc: npc.get(),
                offers: stock
                    .offers()
                    .iter()
                    .map(|offer| VendorOfferExport {
                        item: offer.item.get(),
                        price: offer.price,
                        text: items::offer_text(offer),
                    })
                    .collect(),
            })
            .collect(),
        quests: content
            .quests()
            .iter()
            .map(|quest| QuestExport {
                id: quest.id.get(),
                name: quest.name.clone(),
                text: quest.text.clone(),
                giver: quest.giver.get(),
                ender: quest.ender.get(),
                experience: quest.rewards.experience,
                copper: quest.rewards.copper,
                choices: quest
                    .rewards
                    .choices
                    .iter()
                    .map(|item| item.get())
                    .collect(),
            })
            .collect(),
        classes: mmorpg_core::PlayerClass::VARIANTS
            .iter()
            .map(|class| ClassExport {
                id: class.code(),
                name: class.name(),
                resource: class.resource().name(),
            })
            .collect(),
        abilities: mmorpg_core::ABILITY_CATALOG
            .iter()
            .map(|ability| AbilityExport {
                id: ability.id.get(),
                name: ability.name,
                user: match ability.user {
                    mmorpg_core::AbilityUser::Class(class) => class.name(),
                    mmorpg_core::AbilityUser::Creature => "creature",
                    mmorpg_core::AbilityUser::Status => "status",
                    mmorpg_core::AbilityUser::Fight => "fight",
                },
                level: ability.level,
                cost: ability.cost,
                cast_ticks: ability.cast.ticks(),
                channel: ability.cast.is_channel(),
                cooldown: ability.cooldown,
                range_label: mmorpg_client_model::hud::range_label(ability.range),
            })
            .collect(),
        creature_templates: content
            .creature_templates()
            .iter()
            // The browser joins depths zones with this one catalog; their boss is named too.
            .chain(
                mmorpg_greyhaven::redbrand_depths::content()
                    .creature_templates()
                    .iter()
                    .filter(|template| content.creature_template(template.id).is_none()),
            )
            .map(|template| CreatureTemplateExport {
                id: template.id.get(),
                name: template.name.clone(),
                family: template.family.name(),
            })
            .collect(),
        npcs: content
            .npcs()
            .iter()
            .map(|npc| NpcExport {
                id: npc.id.get(),
                name: npc.name.clone(),
                role: npc.role.name(),
            })
            .collect(),
        areas: content
            .areas()
            .areas()
            .iter()
            .map(|area| AreaNameExport {
                id: area.id().get(),
                name: area.name().to_owned(),
            })
            .collect(),
    }
}

/// The serialized catalog of the page's home zone ([`crate::scenery::home_zone`]), made once per
/// zone. Serializing plain data cannot fail.
#[must_use]
pub fn hosted_catalog_json() -> &'static str {
    static JSON: [OnceLock<String>; TerrainZone::ALL.len()] =
        [const { OnceLock::new() }; TerrainZone::ALL.len()];
    let home = home_zone();
    JSON[home as usize].get_or_init(|| {
        serde_json::to_string(&catalog(&home.content()))
            .expect("catalog export is plain serializable data")
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scenery::home_content;
    use serde_json::{Value, json};

    #[test]
    fn the_catalog_is_json_of_the_home_content() {
        let json = hosted_catalog_json();
        let value: Value = serde_json::from_str(json).unwrap();
        let content = home_content();
        assert_eq!(value["format"], CATALOG_FORMAT);
        assert_eq!(
            value["equipmentSlots"],
            json!(["Main hand", "Off hand", "Head", "Chest", "Legs", "Feet"])
        );
        assert_eq!(
            value["attributeNames"],
            json!(["Stamina", "Strength", "Agility", "Intellect"])
        );
        let items = value["items"].as_array().unwrap();
        assert_eq!(items.len(), 69);
        assert_eq!(
            items[0],
            json!({
                "id": 1, "name": "Torn Fur", "slot": null, "find": null, "detail": "",
            })
        );
        assert_eq!(
            items[23],
            json!({
                "id": 24, "name": "Fine Militia Shortsword", "slot": "mainHand",
                "find": "Fine · Redbrand-kept militia steel, honed and oiled",
                "detail": "+2 Stamina, +4 Strength · Fine · Redbrand-kept militia steel, honed and oiled",
            })
        );
        let quests = value["quests"].as_array().unwrap();
        assert_eq!(
            quests.len(),
            mmorpg_greyhaven::greyhaven_vale::content().quests().len()
        );
        assert_eq!(
            quests[1],
            json!({
                "id": 2, "name": "Pelts for the Tanner",
                "text": "The Marshal's wolves left good fur behind. Bring me five wolf pelts from the Wolfrun Woods.",
                "giver": 2, "ender": 2, "experience": 200, "copper": 15, "choices": [9, 6],
            })
        );
        assert_eq!(quests[10]["choices"], json!([12, 13, 14]));
        assert_eq!(quests[11]["choices"], json!([18]));
        let offer = |item, price| json!({"item": item, "price": price});
        // Each offer's row is `mmorpg-client-model`'s wording of the content offer.
        let mut vendors = value["vendors"].clone();
        for (vendor, (_, stock)) in vendors
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .zip(content.vendors())
        {
            for (exported, offer) in vendor["offers"]
                .as_array_mut()
                .unwrap()
                .iter_mut()
                .zip(stock.offers())
            {
                let text = exported.as_object_mut().unwrap().remove("text").unwrap();
                assert_eq!(text, json!(items::offer_text(offer)));
            }
        }
        assert_eq!(
            vendors,
            json!([
                {"npc": 3, "offers": [
                    offer(2, 4), offer(9, 12), offer(8, 12), offer(7, 15),
                    offer(6, 15), offer(5, 20), offer(3, 25), offer(4, 25),
                    offer(23, 25),
                ]},
                // Trader Maren at Fenford (#826), a quarter over value (#1558): the Fenwater's
                // smoked eel, crayfish tails and netting twine (#1655).
                {"npc": 42, "offers": [offer(60, 5), offer(59, 3), offer(61, 4)]},
                // The Outpost smith's boar-spear recipe (#917) and great weapons (#1073).
                {"npc": 43, "offers": [
                    offer(30, 20), offer(32, 60), offer(33, 60), offer(34, 60), offer(35, 60),
                ]},
            ])
        );
        assert_eq!(value["contentRevision"], content.revision().to_string());
        assert_eq!(
            value["creatureTemplates"][0],
            json!({"id": 1, "name": "Timber Wolf", "family": "wolf"})
        );
        assert_eq!(value["creatureTemplates"][6]["name"], "Garrick Redbrand");
        assert_eq!(
            value["npcs"][4],
            json!({ "id": 5, "name": "Brother Aldous", "role": "spirit_healer" })
        );
        assert_eq!(
            value["classes"],
            json!([
                {"id": 0, "name": "warden", "resource": "rage"},
                {"id": 1, "name": "ranger", "resource": "focus"},
                {"id": 2, "name": "arcanist", "resource": "mana"},
                {"id": 3, "name": "necromancer", "resource": "mana"},
                {"id": 4, "name": "rogue", "resource": "focus"},
                {"id": 5, "name": "cleric", "resource": "faith"},
                {"id": 6, "name": "druid", "resource": "mana"}
            ])
        );
        assert_eq!(
            value["abilities"][8],
            json!({
                "id": 9, "name": "Firebolt", "user": "arcanist", "level": 1, "cost": 25,
                "castTicks": mmorpg_core::ticks_from_ms(2_000), "channel": false, "cooldown": 0, "rangeLabel": "30 m range"
            })
        );
        assert_eq!(value["abilities"][12]["user"], "creature");
        let renew = value["abilities"]
            .as_array()
            .unwrap()
            .iter()
            .find(|ability| ability["id"] == 35)
            .unwrap();
        assert_eq!(renew["rangeLabel"], "30 m range, friendly or self");
        assert_eq!(
            value["areas"].as_array().unwrap().len(),
            content.areas().areas().len()
        );
        assert_eq!(
            value["creatureTemplates"].as_array().unwrap().len(),
            content.creature_templates().len() + 1
        );
        assert_eq!(
            value["npcs"].as_array().unwrap().len(),
            content.npcs().len()
        );
    }

    #[test]
    fn the_catalog_is_deterministic_and_carries_no_server_numbers() {
        assert_eq!(
            hosted_catalog_json(),
            serde_json::to_string(&catalog(&home_content())).unwrap()
        );
        let json = hosted_catalog_json();
        for secret in ["damage", "health", "swing", "respawn", "position", "wander"] {
            let at = json.find(secret);
            let around = at.map(|at| json[..at + secret.len()].chars().rev().take(80));
            let around = around.map(|text| text.collect::<String>().chars().rev().collect());
            assert_eq!(around, None::<String>, "the catalog exposes {secret}");
        }
    }
}
