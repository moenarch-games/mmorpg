//! Content catalog for clients: what projections refer to by ID.
//!
//! Player projections name creatures by template ID and NPCs by NPC ID, and
//! clients read area names from core content. The catalog (format
//! [`CATALOG_FORMAT`]) exports those
//! tables of the hosted [`ZoneContent`] as compact JSON: creature templates
//! (name, family, behaviour, levels, elite, body size, breakable prop kind), NPCs (name, role,
//! level, a private-home resident's night greeting), areas (name), items (name, stack limit, equipment slot, stats,
//! sale value, and the detail line `mmorpg-client-model`'s `items` words, #1280), equipment slot titles and
//! attribute names, vendors (NPC and priced offers with their row text), classes (name, resource),
//! abilities (name, user, unlock level, cost, cast time, cooldown, aura) and
//! quests (name, text, giver, ender, prerequisite, objectives, rewards). It carries the content
//! revision (a content hash), so a client can refuse a catalog of other content. Combat numbers,
//! spawn points and AI stay on the server side.

use std::sync::OnceLock;
use strum::VariantArray;

use mmorpg_client_model::items;
use mmorpg_core::ZoneContent;
use serde::Serialize;

use crate::host::hosted_content;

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
    /// The attribute names in the order item stats and stat totals list them.
    pub attribute_names: [&'static str; 4],
    /// Class choices by wire value (0 Warden, 1 Ranger, 2 Arcanist).
    pub classes: Vec<ClassExport>,
    pub abilities: Vec<AbilityExport>,
    /// Ordered by NPC ID; offer order is the wire offer index.
    pub vendors: Vec<VendorExport>,
    /// Ordered by quest ID; objective order is the wire progress index.
    pub quests: Vec<QuestExport>,
}

/// A quest as clients present it: dialog text, who gives and ends it,
/// what it asks for and what it grants.
#[derive(Clone, Debug, Serialize)]
pub struct QuestExport {
    pub id: u32,
    pub name: String,
    pub text: String,
    pub giver: u32,
    pub ender: u32,
    pub prerequisite: Option<u32>,
    pub objectives: Vec<ObjectiveExport>,
    pub experience: u32,
    pub copper: u32,
    /// Item IDs; the reward choice is the index into this list.
    pub choices: Vec<u32>,
    /// Quests to turn in beside the prerequisite before it is offered (#1019).
    pub requires: Vec<u32>,
    /// A `decide` objective's options, in order (#1019); option `index + 1` is sent.
    pub decision: Vec<String>,
}

/// `kind` is `kill` (`target` is a creature template), `collect` (`target`
/// is an item that creatures of template `source` drop), `talk` (`target`
/// is an NPC), `explore` (`target` is an area), `retrieve` (`target` is an
/// item granted by swimming into area `source`, #274), `victory` (Captain
/// Thorn beaten in the Redbrand Depths, `target` is 0, 5.1.37) or `inspect` (`target` is an
/// evidence spot, #1019; `evidenceInReach` finds the one in reach), or one of the quest actions
/// and credits of #1019: `use_item` (`target` is an item given to NPC `source`), `escort`
/// (`target` is an NPC led into area `source`), `interview` (`target` is an NPC),
/// `defeat_with_loan` and `crush` (`target` is a creature template, slain with the quest's loan
/// or hit by a boulder) or `demolish` (`target` is a structure piece), or `deliver` (#1077,
/// `target` is the NPC taking a load from load source `source`), or `build` (#1019, `target` is
/// a construction site's structure piece), `defend` (`target` is the NPC who starts the
/// defence) or `aid` (`target` is the chore: 1 mend, 2 tend), or for the shrine and the ledger
/// (#1019) `transcribe` (`target` is an evidence spot yielding item `source`), `unseal` (`target`
/// is a seal's structure piece) or `decide` (`target` is the NPC hearing the decision), or for
/// the flock (#1019) `herd` (`target` is a stray NPC), `watch` (`target` is the NPC who starts
/// the watch) or `lay` (`target` is an evidence spot taking item `source`), or for the missing
/// family and the muster (#1019) `escort_to` (`target` is an NPC led home to NPC `source`) or
/// `recruit` (`target` is an NPC won to the muster), or for the ring's measure (#1019)
/// `work_in_order` (`target` is a mechanism sequence worked in its order), or for the Downs road
/// (#1019) `sight` or `ambush` (`target` is the lookout who calls the supply patrol out), or for
/// the ford (#1019) `crossing` (`target` is the carter whose cart is seen over) or `outflank`
/// (`target` is a creature template killed from outside its front arc), or for Westmere (#1019)
/// `lead` (`target` is the NPC who tells where evidence spot `source` lies).
/// `questActionAt` picks the action Interact performs at an NPC.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct ObjectiveExport {
    pub kind: &'static str,
    pub target: u32,
    pub source: Option<u32>,
    pub count: u8,
}

fn objective(objective: mmorpg_core::QuestObjective) -> ObjectiveExport {
    use mmorpg_core::QuestObjective;
    let (kind, target, source) = match objective {
        QuestObjective::Kill { template, .. } => ("kill", template.get(), None),
        QuestObjective::Collect { item, source, .. } => ("collect", item.get(), Some(source.get())),
        QuestObjective::Talk { npc } => ("talk", npc.get(), None),
        QuestObjective::Explore { area } => ("explore", area.get(), None),
        QuestObjective::Retrieve { item, area } => ("retrieve", item.get(), Some(area.get())),
        QuestObjective::DefeatThorn => ("victory", 0, None),
        QuestObjective::Inspect { spot } => ("inspect", spot.get(), None),
        QuestObjective::UseItem { item, npc } => ("use_item", item.get(), Some(npc.get())),
        QuestObjective::Escort { npc, area } => ("escort", npc.get(), Some(area.get())),
        QuestObjective::Interview { npc } => ("interview", npc.get(), None),
        QuestObjective::DefeatWithLoan { template, .. } => {
            ("defeat_with_loan", template.get(), None)
        }
        QuestObjective::Crush { template, .. } => ("crush", template.get(), None),
        QuestObjective::Demolish { piece } => ("demolish", piece.get(), None),
        QuestObjective::DeliverLoad { source, npc } => ("deliver", npc.get(), Some(source.get())),
        // Construction, defence and aid (#1019).
        QuestObjective::Build { piece } => ("build", piece.get(), None),
        QuestObjective::Defend { npc } => ("defend", npc.get(), None),
        QuestObjective::Aid { chore, .. } => (
            "aid",
            match chore {
                mmorpg_core::AidChore::Mend => 1,
                mmorpg_core::AidChore::Tend => 2,
            },
            None,
        ),
        QuestObjective::Transcribe { spot, item } => ("transcribe", spot.get(), Some(item.get())),
        QuestObjective::Unseal { piece } => ("unseal", piece.get(), None),
        QuestObjective::Decide { npc } => ("decide", npc.get(), None),
        // The flock (#1019).
        QuestObjective::Herd { npc } => ("herd", npc.get(), None),
        QuestObjective::Watch { npc } => ("watch", npc.get(), None),
        QuestObjective::Lay { spot, item } => ("lay", spot.get(), Some(item.get())),
        // The missing family and the muster (#1019).
        QuestObjective::EscortTo { npc, to } => ("escort_to", npc.get(), Some(to.get())),
        QuestObjective::Recruit { npc } => ("recruit", npc.get(), None),
        // The ring's measure (#1019).
        QuestObjective::WorkInOrder { sequence, .. } => ("work_in_order", sequence.get(), None),
        // The Downs road (#1019).
        QuestObjective::Sight { npc } => ("sight", npc.get(), None),
        QuestObjective::Ambush { npc } => ("ambush", npc.get(), None),
        // The ford's crossings under threat (#1019).
        QuestObjective::Crossing { npc } => ("crossing", npc.get(), None),
        QuestObjective::Outflank { template, .. } => ("outflank", template.get(), None),
        // Westmere's pedlar (#1019).
        QuestObjective::Drill { drill } => ("drill", drill.steward().get(), None),
        QuestObjective::Lead { npc, spot } => ("lead", npc.get(), Some(spot.get())),
    };
    ObjectiveExport {
        kind,
        target,
        source,
        count: objective.required(),
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct VendorExport {
    pub npc: u32,
    pub offers: Vec<VendorOfferExport>,
}

/// One unit of `item` costs `price` copper and, for a smith's recipe (#917), `materials`.
#[derive(Clone, Debug, Serialize)]
pub struct VendorOfferExport {
    pub item: u32,
    pub price: u32,
    /// `[item, quantity]` pairs taken per unit; empty for a plain offer.
    pub materials: Vec<[u32; 2]>,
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
    /// The wire code of the aura kind it applies (1 damage over time …
    /// 7 haste, as in snapshot aura records), if any.
    pub aura: Option<u8>,
}

/// `[id, name, family, behaviour, minLevel, maxLevel, elite, halfExtents, prop]`
/// in object form.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CreatureTemplateExport {
    pub id: u32,
    pub name: String,
    pub family: &'static str,
    pub behaviour: &'static str,
    pub min_level: u8,
    pub max_level: u8,
    pub elite: bool,
    /// Collision box in units; presentation sizes placeholder bodies by it.
    pub half_extents: [i32; 3],
    /// `crate`, `barrel`, `explosive_barrel` or `fence` for a breakable prop (#288).
    pub prop: Option<&'static str>,
}

#[derive(Clone, Debug, Serialize)]
pub struct NpcExport {
    pub id: u32,
    pub name: String,
    pub role: &'static str,
    pub level: u8,
    /// A private-home resident's night greeting (#158); such an NPC offers only turn-ins at night.
    #[serde(rename = "wokenLine")]
    pub woken_line: Option<String>,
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
    pub max_stack: u16,
    /// The camel-case equipment slot name, or `null` for plain bag items.
    pub slot: Option<&'static str>,
    pub stats: StatsExport,
    /// A find's quality, tactical trait and source (#918), `null` for a standard item.
    pub find: Option<String>,
    /// Its attributes and find joined, empty for a plain bag item.
    pub detail: String,
}

/// The attributes an item adds while equipped.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct StatsExport {
    pub stamina: u8,
    pub strength: u8,
    pub agility: u8,
    pub intellect: u8,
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
                max_stack: item.max_stack,
                slot: item.slot.map(mmorpg_core::EquipmentSlot::name),
                stats: StatsExport {
                    stamina: item.stats.stamina,
                    strength: item.stats.strength,
                    agility: item.stats.agility,
                    intellect: item.stats.intellect,
                },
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
                        materials: offer
                            .materials
                            .iter()
                            .map(|&(item, quantity)| [item.get(), u32::from(quantity)])
                            .collect(),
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
                prerequisite: quest.prerequisite.map(mmorpg_core::QuestId::get),
                objectives: quest.objectives.iter().copied().map(objective).collect(),
                experience: quest.rewards.experience,
                copper: quest.rewards.copper,
                choices: quest
                    .rewards
                    .choices
                    .iter()
                    .map(|item| item.get())
                    .collect(),
                requires: quest.requires.iter().map(|quest| quest.get()).collect(),
                decision: quest
                    .decision
                    .iter()
                    .map(|option| option.label.clone())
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
                aura: ability.aura().map(|aura| aura.kind.code()),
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
                behaviour: template.behaviour.name(),
                min_level: template.min_level,
                max_level: template.max_level,
                elite: template.elite,
                half_extents: template.half_extents,
                prop: template.prop().map(mmorpg_core::PropKind::name),
            })
            .collect(),
        npcs: content
            .npcs()
            .iter()
            .map(|npc| NpcExport {
                id: npc.id.get(),
                name: npc.name.clone(),
                role: npc.role.name(),
                level: npc.level,
                woken_line: content
                    .private_home(npc.id)
                    .map(|home| home.woken_line.clone()),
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

/// The serialized catalog of the hosted content. Serializing plain data
/// cannot fail.
#[must_use]
pub fn hosted_catalog_json() -> &'static str {
    static JSON: OnceLock<String> = OnceLock::new();
    JSON.get_or_init(|| {
        serde_json::to_string(&catalog(&hosted_content()))
            .expect("catalog export is plain serializable data")
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    #[test]
    fn the_catalog_is_json_of_the_hosted_content() {
        let json = hosted_catalog_json();
        let value: Value = serde_json::from_str(json).unwrap();
        let content = hosted_content();
        assert_eq!(value["format"], CATALOG_FORMAT);
        let stats = |stamina, strength, agility, intellect| json!({"stamina": stamina, "strength": strength, "agility": agility, "intellect": intellect});
        let item = |id, name, slot, stats| {
            let max_stack = match id {
                1 => 20,
                10 | 19..=21 | 29 | 58..=61 => 10,
                28 => 20,
                22 | 31 => 5,
                _ => 1,
            };
            let item = mmorpg_core::ItemId::new(id);
            json!({"id": id, "name": name, "maxStack": max_stack, "slot": slot, "stats": stats, "find": mmorpg_core::find_text(item), "detail": items::item_detail(item)})
        };
        assert_eq!(
            value["equipmentSlots"],
            json!(["Main hand", "Off hand", "Head", "Chest", "Legs", "Feet"])
        );
        assert_eq!(
            value["attributeNames"],
            json!(["Stamina", "Strength", "Agility", "Intellect"])
        );
        assert_eq!(
            value["items"],
            json!([
                item(1, "Torn Fur", Value::Null, stats(0, 0, 0, 0)),
                item(2, "Worn Dagger", json!("mainHand"), stats(0, 2, 2, 0)),
                item(
                    3,
                    "Militia Shortsword",
                    json!("mainHand"),
                    stats(1, 3, 0, 0)
                ),
                item(4, "Apprentice Wand", json!("mainHand"), stats(0, 0, 0, 4)),
                item(5, "Pine Buckler", json!("offHand"), stats(2, 0, 0, 0)),
                item(6, "Cloth Hood", json!("head"), stats(1, 0, 0, 2)),
                item(7, "Padded Tunic", json!("chest"), stats(2, 0, 0, 0)),
                item(8, "Padded Trousers", json!("legs"), stats(1, 0, 0, 0)),
                item(9, "Worn Boots", json!("feet"), stats(1, 0, 2, 0)),
                item(10, "Wolf Pelt", Value::Null, stats(0, 0, 0, 0)),
                item(11, "Sunken Relic", Value::Null, stats(0, 0, 0, 0)),
                item(
                    12,
                    "Brute-Breaker Mace",
                    json!("mainHand"),
                    stats(2, 5, 0, 0)
                ),
                item(
                    13,
                    "Greyfang Scout Jerkin",
                    json!("chest"),
                    stats(2, 0, 4, 0)
                ),
                item(14, "Hollow-Delver's Cowl", json!("head"), stats(2, 0, 0, 4)),
                item(
                    15,
                    "Thornreaver Blade",
                    json!("mainHand"),
                    stats(3, 6, 0, 0)
                ),
                item(
                    16,
                    "Captain's Scarred Brigandine",
                    json!("chest"),
                    stats(5, 2, 2, 0)
                ),
                item(
                    17,
                    "Redbrand Command Signet",
                    json!("offHand"),
                    stats(3, 0, 2, 3)
                ),
                item(
                    18,
                    "Marshal's Commendation Greaves",
                    json!("feet"),
                    stats(1, 3, 3, 3)
                ),
                // The region's quest items (#820).
                item(19, "Boar Tusk", Value::Null, stats(0, 0, 0, 0)),
                item(20, "Stolen Grain Sack", Value::Null, stats(0, 0, 0, 0)),
                item(21, "Lurker Scale", Value::Null, stats(0, 0, 0, 0)),
                item(22, "Redbrand Orders", Value::Null, stats(0, 0, 0, 0)),
                item(23, "Militia Spear", json!("mainHand"), stats(1, 3, 0, 0)),
                item(
                    24,
                    "Fine Militia Shortsword",
                    json!("mainHand"),
                    stats(2, 4, 0, 0)
                ),
                item(
                    25,
                    "Balanced Militia Shortsword",
                    json!("mainHand"),
                    stats(1, 3, 0, 0)
                ),
                item(
                    26,
                    "Long-hafted Militia Spear",
                    json!("mainHand"),
                    stats(1, 3, 0, 0)
                ),
                item(
                    27,
                    "Garrick's Cleaver",
                    json!("mainHand"),
                    stats(2, 5, 0, 0)
                ),
                item(28, "Iron Ore", Value::Null, stats(0, 0, 0, 0)),
                item(29, "Boar Hide", Value::Null, stats(0, 0, 0, 0)),
                item(
                    30,
                    "Hollowpine Boar-Spear",
                    json!("mainHand"),
                    stats(1, 4, 0, 0)
                ),
                item(31, "Supply Sack", Value::Null, stats(0, 0, 0, 0)),
                item(32, "Ironbound Maul", json!("mainHand"), stats(2, 5, 0, 0)),
                item(
                    33,
                    "Smith's Great Hammer",
                    json!("mainHand"),
                    stats(2, 5, 0, 0)
                ),
                item(
                    34,
                    "Woodsman's Great Axe",
                    json!("mainHand"),
                    stats(2, 5, 0, 0)
                ),
                item(
                    35,
                    "Outpost Greatsword",
                    json!("mainHand"),
                    stats(2, 5, 0, 0)
                ),
                // The smith's trial arms and the Core Vale's quest supplies (#1019).
                item(
                    36,
                    "Wulfric's Trial Blade",
                    json!("mainHand"),
                    stats(1, 2, 1, 0)
                ),
                item(
                    37,
                    "Wulfric's Trial Staff",
                    json!("mainHand"),
                    stats(1, 0, 0, 3)
                ),
                item(
                    38,
                    "Wulfric's Trial Mace",
                    json!("mainHand"),
                    stats(1, 1, 0, 2)
                ),
                item(39, "Clean Bandage", Value::Null, stats(0, 0, 0, 0)),
                item(40, "Fever Draught", Value::Null, stats(0, 0, 0, 0)),
                item(41, "Forged Toll Pass", Value::Null, stats(0, 0, 0, 0)),
                item(42, "Inscription Rubbing", Value::Null, stats(0, 0, 0, 0)),
                item(43, "Bertil's Locket", Value::Null, stats(0, 0, 0, 0)),
                item(44, "Tainted Mutton", Value::Null, stats(0, 0, 0, 0)),
                item(45, "Wolf Snare", Value::Null, stats(0, 0, 0, 0)),
                item(46, "Barrow Torc", Value::Null, stats(0, 0, 0, 0)),
                item(47, "Signal Tinder", Value::Null, stats(0, 0, 0, 0)),
                item(48, "Redbrand Order Pouch", Value::Null, stats(0, 0, 0, 0)),
                item(49, "Rope Block", Value::Null, stats(0, 0, 0, 0)),
                item(50, "Smuggler's Token", Value::Null, stats(0, 0, 0, 0)),
                item(51, "Crayfish Lure", Value::Null, stats(0, 0, 0, 0)),
                item(52, "Brann's Net Weight", Value::Null, stats(0, 0, 0, 0)),
                item(53, "Tarn Lure", Value::Null, stats(0, 0, 0, 0)),
                item(54, "Crown Track Sketch", Value::Null, stats(0, 0, 0, 0)),
                item(55, "Netcutter's Hook", Value::Null, stats(0, 0, 0, 0)),
                item(
                    56,
                    "Ironback Hide Jerkin",
                    json!("chest"),
                    stats(3, 2, 0, 0)
                ),
                item(
                    57,
                    "Deserter's Faded Cowl",
                    json!("head"),
                    stats(2, 1, 2, 0)
                ),
                item(58, "Crayfish Claw", Value::Null, stats(0, 0, 0, 0)),
                item(59, "Crayfish Tail", Value::Null, stats(0, 0, 0, 0)),
                item(60, "Smoked Eel", Value::Null, stats(0, 0, 0, 0)),
                item(61, "Netting Twine", Value::Null, stats(0, 0, 0, 0)),
                item(62, "Worn Shortsword", json!("mainHand"), stats(0, 0, 0, 0)),
                item(63, "Worn Shortbow", json!("mainHand"), stats(0, 0, 0, 0)),
                item(64, "Worn Mace", json!("mainHand"), stats(0, 0, 0, 0)),
                item(65, "Worn Staff", json!("mainHand"), stats(0, 0, 0, 0)),
                item(66, "Worn Buckler", json!("offHand"), stats(0, 0, 0, 0)),
                // The starters and pairs of the equipped fight weapon (#1908).
                item(67, "Worn Wand", json!("mainHand"), stats(0, 0, 0, 0)),
                item(68, "Worn Daggers", json!("mainHand"), stats(0, 0, 0, 0)),
                item(69, "Worn Hand Axes", json!("mainHand"), stats(0, 0, 0, 0)),
            ])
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
                "giver": 2, "ender": 2, "prerequisite": 1,
                "objectives": [{"kind": "collect", "target": 10, "source": 1, "count": 5}],
                "experience": 200, "copper": 15, "choices": [9, 6], "requires": [], "decision": [],
            })
        );
        // The ledger's decision (#1019): Watchman Garth hears it, and quest 50 waits on 28 and 36 too.
        assert_eq!(
            quests[49]["objectives"][2],
            json!({"kind": "decide", "target": 34, "source": null, "count": 1})
        );
        assert_eq!(quests[49]["requires"], json!([28, 36]));
        assert_eq!(quests[49]["decision"].as_array().map(Vec::len), Some(2));
        // The ring's measure (#1019): a sequence worked in its order, four stones long.
        assert_eq!(
            quests[63]["objectives"][1],
            json!({"kind": "work_in_order", "target": 1, "source": null, "count": 4})
        );
        // The Downs road (#1019): Lookout Brenna calls the supply patrol out to be watched, then
        // to be stopped for the packbearer's pouch.
        assert_eq!(
            quests[67]["objectives"][1],
            json!({"kind": "sight", "target": 61, "source": null, "count": 1})
        );
        assert_eq!(
            quests[68]["objectives"],
            json!([
                {"kind": "ambush", "target": 61, "source": null, "count": 1},
                {"kind": "collect", "target": 48, "source": 30, "count": 1},
            ])
        );
        assert_eq!(quests[69]["requires"], json!([65]));
        // The ford (#1019): Carter Aldo's cart seen over, crayfish cut down from their open side.
        assert_eq!(
            quests[72]["objectives"],
            json!([{"kind": "crossing", "target": 64, "source": null, "count": 1}])
        );
        assert_eq!(
            quests[75]["objectives"],
            json!([{"kind": "outflank", "target": 25, "source": null, "count": 2}])
        );
        assert_eq!(
            quests[78]["objectives"][1],
            json!({"kind": "crossing", "target": 64, "source": null, "count": 1})
        );
        assert_eq!(
            quests[46]["objectives"],
            json!([{"kind": "transcribe", "target": 9, "source": 42, "count": 1}])
        );
        assert_eq!(
            quests[6]["objectives"],
            json!([
                {"kind": "explore", "target": 5, "source": null, "count": 1},
                {"kind": "kill", "target": 6, "source": null, "count": 10},
            ])
        );
        assert_eq!(quests[8]["objectives"][0]["kind"], "talk");
        assert_eq!(
            quests[9]["objectives"],
            json!([{"kind": "retrieve", "target": 11, "source": 10, "count": 1}])
        );
        assert_eq!(
            quests[10]["objectives"],
            json!([{"kind": "kill", "target": 15, "source": null, "count": 2}])
        );
        assert_eq!(quests[10]["choices"], json!([12, 13, 14]));
        assert_eq!(
            quests[11]["objectives"],
            json!([{"kind": "victory", "target": 0, "source": null, "count": 1}])
        );
        assert_eq!(quests[11]["choices"], json!([18]));
        let offer = |item, price| json!({"item": item, "price": price, "materials": []});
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
                    {"item": 30, "price": 20, "materials": [[28, 4], [29, 2], [19, 2]]},
                    offer(32, 60), offer(33, 60), offer(34, 60), offer(35, 60),
                ]},
            ])
        );
        assert_eq!(value["contentRevision"], content.revision().to_string());
        assert_eq!(
            value["creatureTemplates"][0],
            json!({
                "id": 1,
                "name": "Timber Wolf",
                "family": "wolf",
                "behaviour": "aggressive",
                "minLevel": 1,
                "maxLevel": 2,
                "elite": false,
                // 0.9 m tall and as wide as its body (#1692 slice 6).
                "halfExtents": [18, 45, 18],
                "prop": null,
            })
        );
        let garrick = &value["creatureTemplates"][6];
        assert_eq!(
            (&garrick["name"], &garrick["elite"]),
            (&json!("Garrick Redbrand"), &json!(true))
        );
        assert_eq!(
            value["npcs"][4],
            json!({ "id": 5, "name": "Brother Aldous", "role": "spirit_healer", "level": 10, "wokenLine": null })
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
                "castTicks": mmorpg_core::ticks_from_ms(2_000), "channel": false, "cooldown": 0, "rangeLabel": "30 m range", "aura": null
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
        assert_eq!(value["abilities"][9]["aura"], 4, "Frost Nova roots");
        let names: Vec<_> = value["areas"]
            .as_array()
            .unwrap()
            .iter()
            .map(|area| area["name"].as_str().unwrap())
            .collect();
        assert_eq!(
            names,
            [
                "Greyhaven Outpost",
                "Wolfrun Woods",
                "Millbrook Farm",
                "Stillwater Lake",
                "Redbrand Hollow",
                "Greyfang Ridge",
                "Southmeadow Downs",
                "Hollowpine Reach",
                "Eastwater Fen",
                "Sunken Shrine",
                "Farmland and Hamlets",
                "Bandit Highlands",
                "Marsh-Lake Wetlands",
                // The settlements (#818) and the region's new sub-regions (#816).
                "Barrowdown",
                "Fenford",
                "Westmere Lodge",
                "Hunters' Camp",
                "Delving Workings",
                "Greyfang Watch",
                "Crown Stones",
                "Westmere Woods",
                "Southwood",
                "Crown Foothills",
                "Greyfang Approach",
                "Delving Heights",
                "Fenwater Crossing",
                "King's Road Downs"
            ]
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
            serde_json::to_string(&catalog(&hosted_content())).unwrap()
        );
        let json = hosted_catalog_json();
        for secret in ["damage", "health", "swing", "respawn", "position", "wander"] {
            assert!(!json.contains(secret), "the catalog exposes {secret}");
        }
    }
}
