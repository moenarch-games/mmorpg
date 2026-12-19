//! The combat sandbox's fight setup and sparring partner (#1783, Atlas 5.6.i1783): what a
//! trainee asked to fight in [`mmorpg_core::sandbox`]'s private floor, as data.
//!
//! A [`Fight`] is the opponents (`mmorpg_core::sandbox::Opponent`) and an optional second
//! player, the partner, built like an Action Lab character ([`LabSetup`]) and either standing
//! idle as a dummy or sparring. The same fight and world seed always build the same zone, and
//! the partner's sparring reads only that zone, so a fight replays from its setup, seed and the
//! trainee's commands (#1784). It owns no rules: the partner's moves are ordinary commands the
//! zone validates. In a fight by the fresh rules the sparring partner, and the trainee when the
//! fight asks for it, are played by `mmorpg-fight-bot`'s one brain (#1906), the same that
//! fights in the headless fight lab.
//!
//! A fighter fights with what it has equipped (#1908), so a fight arms its fighters with
//! items and nothing else: `mainHand` and `offHand` name the catalog items in the trainee's and
//! the partner's hands as the fight starts ([`Fight::trainee`], [`partner_record`]), and
//! [`fight_items`] lists what the page's picker offers.

use mmorpg_core::sandbox::{self, Opponent};
use mmorpg_core::{
    CharacterLocation, CharacterRecord, CreatureTemplateId, Equipment, EquipmentSlot, ItemId,
    PLAYER_HALF_EXTENTS_UNITS, PlayerId, ZoneCommand, ZoneSimulation,
};
use mmorpg_fight_bot::{Bot, Skill};
use serde::{Deserialize, Serialize};

use crate::action_lab::LabSetup;
use crate::host::{LocalZoneError, hosted_content};

/// The `format` of an exported fight.
pub const FIGHT_FORMAT: &str = "mmorpg-sandbox-fight";
/// What tells the trainee's bot's dice from the partner's bot's for one fight seed.
const TRAINEE_DICE: u64 = 0xa;
const PARTNER_DICE: u64 = 0xb;

/// One group of opponents, as the page carries it.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OpponentDto {
    pub template: u32,
    pub level: u8,
    pub count: u8,
    /// Centimetres from the trainee's start.
    pub distance: u16,
    /// Degrees from the trainee's starting facing.
    pub bearing: i16,
}

/// What the partner does.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Behaviour {
    /// Stands where it starts: a dummy that fights back only when it is a creature.
    #[default]
    Idle,
    /// Fights back: under the fresh rules through the one bot brain ([`Fight::partner_bot`],
    /// #1906), under the earlier ones it closes in, circles and swings ([`spar`]).
    Spar,
}

/// How well a bot fights under the fresh rules (#1906): one of the brain's named skills
/// (`novice`, `average`, `expert`) or its own values, in whole units so a fight compares
/// exactly.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(untagged)]
pub enum BotSkill {
    Named(String),
    #[serde(rename_all = "camelCase")]
    Custom {
        /// Milliseconds before what an enemy does is seen.
        react_ms: u16,
        /// Tenths of a degree the aim wanders.
        aim_tenths: u16,
        /// The share of blows seen in time it rolls out of, in percent.
        dodge_percent: u8,
        /// Milliseconds between decisions.
        think_ms: u16,
        /// How often it picks the right ability, in percent.
        wits_percent: u8,
    },
}

impl Default for BotSkill {
    fn default() -> Self {
        Self::Named("average".to_owned())
    }
}

impl BotSkill {
    /// The brain's skill this names.
    ///
    /// # Errors
    /// A name no skill has, or a value outside what a bot can play by.
    pub fn skill(&self) -> Result<Skill, String> {
        match self {
            Self::Named(name) => {
                Skill::named(name).ok_or_else(|| format!("{name:?} names no bot skill"))
            }
            &Self::Custom {
                react_ms,
                aim_tenths,
                dodge_percent,
                think_ms,
                wits_percent,
            } => Skill {
                react: f32::from(react_ms) / 1_000.0,
                aim: f32::from(aim_tenths) / 10.0,
                dodge: f32::from(dodge_percent) / 100.0,
                think: f32::from(think_ms) / 1_000.0,
                wits: f32::from(wits_percent) / 100.0,
            }
            .checked(),
        }
    }
}

/// The sparring partner: a second player built like an Action Lab character.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PartnerDto {
    pub class_name: String,
    pub level: u8,
    /// `starter`, `standard` or `none`, as the lab's.
    pub gear: String,
    /// A main-hand catalog item replacing the gear's (#1839), 0 to clear it. Absent keeps it. One that takes
    /// both hands empties the off hand. Under the fresh rules the items in its hands are what
    /// the partner fights with (#1908). Equipped through the validated `Equipment::from_slots`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub main_hand: Option<u32>,
    /// An off-hand catalog item replacing the gear's (#1908), 0 for an empty off hand; absent
    /// keeps the gear's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub off_hand: Option<u32>,
    /// How well a sparring partner fights under the fresh rules (#1906); absent is average.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skill: Option<BotSkill>,
    pub behaviour: Behaviour,
    pub distance: u16,
    pub bearing: i16,
}

/// A sandbox fight: who stands against the trainee.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Fight {
    pub opponents: Vec<OpponentDto>,
    pub partner: Option<PartnerDto>,
    /// Whether the fight plays by the fresh fighting rules (#1896, Atlas 5.2.i1896): absent
    /// keeps the rules the world plays by.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fresh: bool,
    /// Use the authored sword and wolf motions in the fresh sandbox.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub authored: bool,
    /// A main-hand catalog item the trainee fights the fight with (#1908), in place of the one
    /// it entered with, 0 to clear it. Absent keeps that. One that takes both hands empties the off hand.
    /// Under the fresh rules the equipped items alone say what a fighter holds, so this is how
    /// a fight picks the trainee's weapon. The record that entered is restored on leaving.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub main_hand: Option<u32>,
    /// An off-hand catalog item in place of the one the trainee entered with (#1908), 0 for an
    /// empty off hand; absent keeps that.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub off_hand: Option<u32>,
    /// A bot of this skill plays the trainee under the fresh rules (#1906), so two bots can be
    /// watched: the page sends the brain's commands as the trainee's and drops the player's own
    /// movement and fighting. Absent leaves the trainee to the player.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot: Option<BotSkill>,
}

impl Fight {
    /// Start a playable session on the sampled motions. Recordings without the flags
    /// retain the rule set and motion data that produced their original commands.
    pub(crate) fn training() -> Self {
        Self {
            fresh: true,
            authored: true,
            ..Self::default()
        }
    }

    /// Parses and checks a fight: its opponents build a valid sandbox and its partner a valid
    /// character.
    pub fn parse(json: &str) -> Result<Self, String> {
        let fight: Self = serde_json::from_str(json).map_err(|error| format!("fight: {error}"))?;
        fight.check()?;
        Ok(fight)
    }

    pub fn check(&self) -> Result<(), String> {
        self.content().map_err(|error| error.to_string())?;
        check_hands(self.main_hand, self.off_hand)?;
        if let Some(partner) = &self.partner {
            check_hands(partner.main_hand, partner.off_hand)?;
        }
        let partner_skill = self
            .partner
            .as_ref()
            .and_then(|partner| partner.skill.as_ref());
        for skill in self.bot.iter().chain(partner_skill) {
            if !self.fresh {
                return Err("only a fight by the fresh rules has bots of a skill".to_owned());
            }
            skill.skill()?;
        }
        if let Some(partner) = &self.partner {
            partner_setup(partner)?;
            // It must stand where it can reach the trainee, as the opponents must (#1794).
            let (at, _) = sandbox::placement(partner.distance, partner.bearing);
            if !sandbox::on_floor(at, PLAYER_HALF_EXTENTS_UNITS[0]) {
                return Err("the partner stands off the fight floor".to_owned());
            }
        }
        Ok(())
    }

    #[must_use]
    pub fn opponents(&self) -> Vec<Opponent> {
        self.opponents
            .iter()
            .map(|opponent| Opponent {
                template: CreatureTemplateId::new(opponent.template),
                level: opponent.level,
                count: opponent.count,
                distance: opponent.distance,
                bearing: opponent.bearing,
            })
            .collect()
    }

    /// The sandbox content of this fight: its opponents, under the rules it plays by.
    pub fn content(
        &self,
    ) -> Result<std::sync::Arc<mmorpg_core::ZoneContent>, mmorpg_core::ZoneError> {
        sandbox::content_with_clips(&self.opponents(), self.fresh, self.authored)
    }

    /// The trainee as this fight starts it (#1908): `entry` (the record that entered) at the
    /// start, at full health with its class resource full ([`fighter`]), holding the items the
    /// fight names in place of its own. The host admits this record as the trainee enters or
    /// the fight starts again; the fight has no other way to arm it.
    pub fn trainee(&self, entry: &CharacterRecord) -> Result<CharacterRecord, LocalZoneError> {
        let mut record = entry.clone();
        record.equipment = with_hands(&record.equipment, self.main_hand, self.off_hand)
            .map_err(|error| LocalZoneError::Zone(mmorpg_core::ZoneError::new(error)))?;
        Ok(fighter(&record))
    }

    /// The bot that plays the sparring partner (#1906): under the fresh rules a partner that
    /// spars fights through the one brain, with its dice from the fight's `seed`. `None` for a
    /// partner that stands idle, and under the earlier rules, where [`spar`] moves it.
    #[must_use]
    pub fn partner_bot(&self, seed: u64) -> Option<Bot> {
        let partner = self.partner.as_ref().filter(|_| self.fresh)?;
        if partner.behaviour != Behaviour::Spar {
            return None;
        }
        let skill = partner.skill.clone().unwrap_or_default().skill().ok()?;
        Some(Bot::new(
            skill,
            mmorpg_core::rng::splitmix64(seed ^ PARTNER_DICE),
        ))
    }

    /// The bot that plays the trainee (#1906), when the fight names one.
    #[must_use]
    pub fn trainee_bot(&self, seed: u64) -> Option<Bot> {
        let skill = self.bot.as_ref().filter(|_| self.fresh)?.skill().ok()?;
        Some(Bot::new(
            skill,
            mmorpg_core::rng::splitmix64(seed ^ TRAINEE_DICE),
        ))
    }

    /// A fresh sandbox zone of this fight, its opponents standing, from `seed`.
    pub fn zone(&self, seed: u64) -> Result<ZoneSimulation, LocalZoneError> {
        let content = self.content().map_err(LocalZoneError::Zone)?;
        let mut zone = ZoneSimulation::with_world_seed(sandbox::ZONE_ID, content, seed)
            .map_err(LocalZoneError::Zone)?;
        zone.enable_sandbox_entry();
        Ok(zone)
    }
}

fn partner_setup(partner: &PartnerDto) -> Result<LabSetup, String> {
    // Its hands are put in afterwards, as the trainee's are ([`with_hands`]).
    LabSetup::parse(&partner.class_name, partner.level, &partner.gear, 0, None)
}

/// Checks the hands a fight names (#1839, #1908): a main-hand catalog item, an off-hand one or
/// 0 to empty either hand, and no off-hand item beside a weapon that takes both hands.
fn check_hands(main_hand: Option<u32>, off_hand: Option<u32>) -> Result<(), String> {
    let template = |item: u32, slot: EquipmentSlot| {
        mmorpg_core::item_template(ItemId::new(item))
            .filter(|template| template.slot == Some(slot))
            .ok_or_else(|| format!("item {item} is not a {} catalog item", slot.name()))
    };
    let main = main_hand
        .filter(|&item| item != 0)
        .map(|item| template(item, EquipmentSlot::MainHand))
        .transpose()?;
    let off = off_hand
        .filter(|&item| item != 0)
        .map(|item| template(item, EquipmentSlot::OffHand))
        .transpose()?;
    if let (Some(main), Some(off)) = (main, off)
        && main.takes_both_hands()
    {
        return Err(format!(
            "{} takes both hands: {} cannot be worn beside it",
            main.name, off.name
        ));
    }
    Ok(())
}

/// `equipment` with the hands a fight names in place of its own (#1908): the main-hand item,
/// the off-hand item or 0 to empty either hand. A main hand that takes both hands, named or
/// kept, leaves the off hand empty.
fn with_hands(
    equipment: &Equipment,
    main_hand: Option<u32>,
    off_hand: Option<u32>,
) -> Result<Equipment, String> {
    let mut slots = *equipment.slots();
    let [main, off] =
        [EquipmentSlot::MainHand, EquipmentSlot::OffHand].map(|slot| usize::from(slot.index()));
    if let Some(item) = main_hand {
        slots[main] = (item != 0).then_some(ItemId::new(item));
    }
    if let Some(item) = off_hand {
        slots[off] = (item != 0).then_some(ItemId::new(item));
    }
    let both_hands = slots[main]
        .and_then(mmorpg_core::item_template)
        .is_some_and(|template| template.takes_both_hands());
    if both_hands {
        slots[off] = None;
    }
    Equipment::from_slots(slots).map_err(|_| "the fight's items do not fit the hands".to_owned())
}

/// The sandbox's fight kits for the page (#1908, `mmorpg_core::sandbox::fight_kits`), the
/// catalog items that have a fight weapon and the shields, as JSON: `{kits: [{name, weapon,
/// mainHand, offHand}], weapons: [{id, name, weapon, bothHands, takesShield}], shields: [{id,
/// name}]}`. A kit's `offHand` is its shield item, or 0 for an empty off hand; `weapon` is a
/// fight weapon's name.
#[must_use]
pub fn fight_items() -> serde_json::Value {
    let rules = mmorpg_core::fight_rules();
    let kits: Vec<_> = sandbox::fight_kits()
        .into_iter()
        .map(|kit| {
            serde_json::json!({
                "name": kit.name,
                "weapon": kit.weapon.name(),
                "mainHand": kit.main_hand.get(),
                "offHand": kit.off_hand.map_or(0, ItemId::get),
            })
        })
        .collect();
    let catalog = mmorpg_core::item_catalog();
    let weapons: Vec<_> = catalog
        .iter()
        .filter_map(|item| {
            let weapon = item.fight?;
            Some(serde_json::json!({
                "id": item.id.get(),
                "name": item.name,
                "weapon": weapon.name(),
                "bothHands": item.takes_both_hands(),
                "takesShield": rules.takes_shield(weapon),
            }))
        })
        .collect();
    let shields: Vec<_> = catalog
        .iter()
        .filter(|item| item.shield)
        .map(|item| serde_json::json!({ "id": item.id.get(), "name": item.name }))
        .collect();
    serde_json::json!({ "kits": kits, "weapons": weapons, "shields": shields })
}

/// The named bot skills (#1906), weakest first: what a fight's `bot` or a partner's `skill`
/// may name.
pub fn bot_skills() -> impl Iterator<Item = &'static str> {
    Skill::PRESETS.iter().map(|&(name, _)| name)
}

/// A sandbox location at `[x, z]` facing `facing`, standing on the floor.
#[must_use]
pub fn location([x, z]: [i32; 2], facing: u16) -> CharacterLocation {
    CharacterLocation {
        zone_id: sandbox::ZONE_ID,
        position: [x, PLAYER_HALF_EXTENTS_UNITS[1], z],
        facing,
    }
}

/// The partner's record at its placement, facing the trainee's start, with full health and its
/// class resource full.
pub fn partner_record(partner: &PartnerDto) -> Result<CharacterRecord, LocalZoneError> {
    let setup = partner_setup(partner)
        .map_err(|error| LocalZoneError::Zone(mmorpg_core::ZoneError::new(error)))?;
    let mut record = setup.record(&hosted_content())?;
    record.equipment = with_hands(&record.equipment, partner.main_hand, partner.off_hand)
        .map_err(|error| LocalZoneError::Zone(mmorpg_core::ZoneError::new(error)))?;
    crate::scenario::restore_health(&mut record);
    record.resource = setup.class.resource().max(setup.level);
    let (at, facing) = sandbox::placement(partner.distance, partner.bearing);
    record.location = location(at, facing);
    Ok(record)
}

/// The trainee as every fight starts it: `entry` (the record that entered) at the start, at full
/// health with its class resource full.
#[must_use]
pub fn fighter(entry: &CharacterRecord) -> CharacterRecord {
    let mut record = entry.clone();
    record.location = location(sandbox::START, sandbox::START_FACING);
    crate::scenario::restore_health(&mut record);
    record.resource = record.class.class.resource().max(record.level);
    record
}

/// Ticks between the partner's decisions.
const DECIDE_TICKS: u64 = 6;
/// It swings this often while within reach.
const SWING_TICKS: u64 = 48;
/// It circles one way this long, then the other.
const CIRCLE_TICKS: u64 = 90;

/// The partner's commands this tick, sparring with `foe` (#1783): it draws, closes in to its
/// weapon's standing reach (`FamilyMelee::step_in_units`, as the scenario bots step in), circles
/// there and swings. Deterministic: it reads only the zone and its tick.
#[must_use]
pub fn spar(zone: &ZoneSimulation, partner: PlayerId, foe: PlayerId) -> Vec<ZoneCommand> {
    let tick = zone.current_tick();
    if !tick.is_multiple_of(DECIDE_TICKS) {
        return Vec::new();
    }
    let (Some((me, _)), Some((them, _))) = (zone.player_motion(partner), zone.player_motion(foe))
    else {
        return Vec::new();
    };
    if zone.player_is_alive(partner) != Some(true) {
        return Vec::new();
    }
    let still = ZoneCommand::Move {
        forward: 0,
        strafe: 0,
        facing: 0,
    };
    if zone.player_is_alive(foe) != Some(true) {
        return vec![still];
    }
    // Units are centimetres; the exact positions are already in them.
    let (dx, dz) = ((them[0] - me[0]) as i32, (them[2] - me[2]) as i32);
    let Some(facing) = mmorpg_core::trig::yaw_from_vector(dx, dz) else {
        return vec![still];
    };
    let mut commands = Vec::new();
    if tick == DECIDE_TICKS {
        commands.push(ZoneCommand::SetWeaponDrawn(true));
    }
    // Within its weapon's reach: a fixed 2.2 m left a sword's swings short (#1789).
    let reach = mmorpg_core::FamilyMelee::of(
        zone.player_weapon_family(partner)
            .unwrap_or(mmorpg_core::WeaponFamily::Unarmed),
    )
    .step_in_units();
    let close = i64::from(dx) * i64::from(dx) + i64::from(dz) * i64::from(dz)
        <= i64::from(reach) * i64::from(reach);
    if close {
        let strafe = if (tick / CIRCLE_TICKS).is_multiple_of(2) {
            1
        } else {
            -1
        };
        commands.push(ZoneCommand::Move {
            forward: 0,
            strafe,
            facing,
        });
        if tick.is_multiple_of(SWING_TICKS) {
            commands.push(ZoneCommand::Swing { facing, aim: None });
        }
    } else {
        commands.push(ZoneCommand::Move {
            forward: 1,
            strafe: 0,
            facing,
        });
    }
    commands
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fight_round_trips_as_json_and_a_bad_one_is_refused() {
        let json = r#"{"opponents":[{"template":1,"level":2,"count":1,"distance":800,"bearing":0}],
            "partner":{"className":"warden","level":6,"gear":"standard","behaviour":"spar","distance":500,"bearing":30}}"#;
        let fight: Fight = serde_json::from_str(json).unwrap();
        assert_eq!(fight.partner.as_ref().unwrap().behaviour, Behaviour::Spar);
        let again: Fight = serde_json::from_str(&serde_json::to_string(&fight).unwrap()).unwrap();
        assert_eq!(again, fight);
        assert!(Fight::parse(r#"{"opponents":[],"partner":{"className":"bard","level":1,"gear":"none","behaviour":"idle","distance":500,"bearing":0}}"#).is_err());
    }

    fn warden_entry() -> CharacterRecord {
        let setup = LabSetup::parse("warden", 6, "starter", 0, None).unwrap();
        setup.record(&hosted_content()).unwrap()
    }

    fn hands(record: &CharacterRecord) -> [Option<u32>; 2] {
        [EquipmentSlot::MainHand, EquipmentSlot::OffHand]
            .map(|slot| record.equipment.item(slot).map(ItemId::get))
    }

    /// A fight names the items the trainee fights it with (#1908): they take the place of the
    /// ones it entered with as the fight starts, and under the fresh rules they alone say what
    /// it holds. An item that does not go in that hand is refused.
    #[test]
    fn a_fight_names_the_items_in_the_trainees_hands() {
        let entry = warden_entry();
        // The Warden's starters: the Worn Shortsword (62) and the Worn Buckler (66).
        assert_eq!(hands(&entry), [Some(62), Some(66)]);
        let fight = |hands: &str| {
            Fight::parse(&format!(
                r#"{{"opponents":[],"partner":null,"fresh":true{hands}}}"#
            ))
        };
        let armed = |hands: &str| {
            let fight = fight(hands).unwrap();
            let record = fight.trainee(&entry).unwrap();
            let mut zone = fight.zone(7).unwrap();
            zone.admit_character(1, &record).unwrap();
            let view = zone.fight_view(1).unwrap();
            let skeleton = zone.fight_skeleton(1).unwrap();
            (
                self::hands(&record),
                view.arms.weapon.map(mmorpg_core::FightWeapon::name),
                view.arms.shield,
                skeleton.parts.weapon2.is_some(),
            )
        };
        // Without a name the trainee keeps what it entered with.
        let own = [Some(62), Some(66)];
        assert_eq!(armed(""), (own, Some("sword"), true, false));
        assert!(
            !serde_json::to_string(&fight("").unwrap())
                .unwrap()
                .contains("Hand")
        );
        assert_eq!(
            armed(r#","mainHand":0,"offHand":0"#),
            ([None, None], Some("fists"), false, true)
        );
        // The sword without its buckler; the Worn Mace (64) beside the buckler.
        let alone = [Some(62), None];
        assert_eq!(
            armed(r#","offHand":0"#),
            (alone, Some("sword"), false, false)
        );
        let mace = [Some(64), Some(66)];
        assert_eq!(
            armed(r#","mainHand":64"#),
            (mace, Some("mace"), true, false)
        );
        // The pair of Worn Daggers (68) takes both hands: the buckler comes off.
        let pair = [Some(68), None];
        assert_eq!(
            armed(r#","mainHand":68"#),
            (pair, Some("daggers"), false, true)
        );
        // The spear uses both hands for its moves, even with a buckler equipped.
        let spear = [Some(23), Some(66)];
        assert_eq!(
            armed(r#","mainHand":23"#),
            (spear, Some("spear"), false, false)
        );
        // The Pine Buckler (5) is no main hand, the spear no off hand, and no shield goes
        // beside a pair.
        for refused in [
            r#","mainHand":5"#,
            r#","offHand":23"#,
            r#","mainHand":9999"#,
            r#","mainHand":68,"offHand":5"#,
            r#","weapon":"sword""#,
        ] {
            assert!(fight(refused).is_err(), "{refused}");
        }
    }

    /// A partner's chosen hands (#1839, #1908) are equipped through validated equipment: a
    /// great weapon clears the off hand, and an item no main hand holds is refused.
    #[test]
    fn a_partner_holds_its_chosen_hands_through_validated_equipment() {
        let partner = |hands: &str| {
            format!(
                r#"{{"opponents":[],"partner":{{"className":"warden","level":6,"gear":"standard",{hands}"behaviour":"idle","distance":500,"bearing":0}}}}"#
            )
        };
        let held = |hands: &str| {
            let fight = Fight::parse(&partner(hands)).unwrap();
            self::hands(&partner_record(fight.partner.as_ref().unwrap()).unwrap())
        };
        // The standard gear: the Militia Shortsword (3) and the Pine Buckler (5).
        assert_eq!(held(""), [Some(3), Some(5)]);
        assert_eq!(held(r#""mainHand":32,"#), [Some(32), None]);
        assert_eq!(held(r#""offHand":0,"#), [Some(3), None]);
        assert_eq!(held(r#""mainHand":64,"offHand":66,"#), [Some(64), Some(66)]);
        // The Pine Buckler is an off-hand item.
        assert!(Fight::parse(&partner(r#""mainHand":5,"#)).is_err());
        // Without one, the gear's own weapon, and the fight round-trips without the field.
        let own = Fight::parse(&partner("")).unwrap();
        assert!(!serde_json::to_string(&own).unwrap().contains("Hand"));
    }

    /// The page's picker (#1908): the sandbox's kits as items, every catalog item with a
    /// fight weapon, and the shields.
    #[test]
    fn the_picker_offers_the_fight_kits_as_items() {
        let items = fight_items();
        let kits: Vec<_> = items["kits"]
            .as_array()
            .unwrap()
            .iter()
            .map(|kit| {
                (
                    kit["name"].as_str().unwrap(),
                    kit["mainHand"].as_u64().unwrap(),
                    kit["offHand"].as_u64().unwrap(),
                )
            })
            .collect();
        assert_eq!(
            kits,
            [
                ("Sword and shield", 62, 66),
                ("Bow", 63, 0),
                ("Staff", 65, 0),
                ("Wand", 67, 0),
                ("Daggers", 68, 0),
                ("Greatsword", 35, 0),
                ("Axes", 69, 0),
                ("Sword", 62, 0),
                ("Dagger", 2, 0),
                ("Mace", 64, 0),
                ("Spear", 23, 0),
                ("Maul", 32, 0),
                ("Great axe", 34, 0),
            ]
        );
        let weapons = items["weapons"].as_array().unwrap();
        assert!(weapons.iter().all(|item| item["weapon"].is_string()));
        for supported in [23, 26, 30, 32, 33, 34] {
            assert!(weapons.iter().any(|item| item["id"] == supported));
        }
        let shields: Vec<_> = items["shields"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["id"].as_u64().unwrap())
            .collect();
        assert_eq!(shields, [5, 66], "the signet is no shield");
    }

    /// A partner behind the south palisade, in the walled pen, could never reach the trainee:
    /// the fight is refused as one with an opponent there is (#1794).
    #[test]
    fn a_partner_off_the_fight_floor_is_refused() {
        let partner = |distance: u16, bearing: i16| {
            format!(
                r#"{{"opponents":[],"partner":{{"className":"warden","level":5,"gear":"standard","behaviour":"spar","distance":{distance},"bearing":{bearing}}}}}"#
            )
        };
        assert!(Fight::parse(&partner(3_000, 180)).is_err(), "in the pen");
        assert!(
            Fight::parse(&partner(1_000, 180)).is_err(),
            "in the palisade"
        );
        assert!(Fight::parse(&partner(800, 180)).is_ok());
        assert!(Fight::parse(&partner(3_000, 0)).is_ok());
        assert!(Fight::parse(&partner(3_000, 90)).is_ok());
    }
}
