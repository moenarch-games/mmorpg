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

use mmorpg_core::sandbox::{self, Opponent};
use mmorpg_core::{
    CharacterLocation, CharacterRecord, CreatureTemplateId, PLAYER_HALF_EXTENTS_UNITS, PlayerId,
    ZoneCommand, ZoneSimulation,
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
    /// A main-hand catalog item replacing the gear's (#1839), as the lab's; absent keeps it. The
    /// partner is equipped through the lab's validated `Equipment::from_slots`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub main_hand: Option<u32>,
    /// The fight weapon the partner takes in hand under the fresh rules (#1906), one of the
    /// rule files' names; absent keeps the one its main hand or its class gives.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weapon: Option<String>,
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
    /// The fight weapon the trainee takes in hand under the fresh rules (#1904): one of the
    /// rule files' names (`sword`, `bow`, `staff`, `wand`, `daggers`, `greatsword`, `axes`).
    /// Absent keeps the one its main hand or its class gives.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weapon: Option<String>,
    /// A bot of this skill plays the trainee under the fresh rules (#1906), so two bots can be
    /// watched: the page sends the brain's commands as the trainee's and drops the player's own
    /// movement and fighting. Absent leaves the trainee to the player.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot: Option<BotSkill>,
}

impl Fight {
    /// Parses and checks a fight: its opponents build a valid sandbox and its partner a valid
    /// character.
    pub fn parse(json: &str) -> Result<Self, String> {
        let fight: Self = serde_json::from_str(json).map_err(|error| format!("fight: {error}"))?;
        fight.check()?;
        Ok(fight)
    }

    pub fn check(&self) -> Result<(), String> {
        self.content().map_err(|error| error.to_string())?;
        let partner_weapon = self
            .partner
            .as_ref()
            .and_then(|partner| partner.weapon.as_ref());
        for weapon in self.weapon.iter().chain(partner_weapon) {
            if !self.fresh {
                return Err("only a fight by the fresh rules names a fight weapon".to_owned());
            }
            if mmorpg_core::fight_rules().weapon_index(weapon).is_none() {
                return Err(format!("{weapon:?} names no fight weapon"));
            }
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
        sandbox::content_with(&self.opponents(), self.fresh)
    }

    /// Gives the trainee `player` the fight weapon this fight names (#1904), if it names one:
    /// the host calls it as the trainee enters or the fight starts again, before the fight's
    /// first snapshot.
    pub fn arm(&self, zone: &mut ZoneSimulation, player: u32) -> Result<(), LocalZoneError> {
        match &self.weapon {
            Some(weapon) => zone
                .set_fight_weapon(player, weapon)
                .map_err(LocalZoneError::Zone),
            None => Ok(()),
        }
    }

    /// Gives the partner `player` the fight weapon its setup names (#1906), as [`Self::arm`]
    /// does the trainee: the host calls it as the partner joins.
    pub fn arm_partner(
        &self,
        zone: &mut ZoneSimulation,
        player: u32,
    ) -> Result<(), LocalZoneError> {
        match self
            .partner
            .as_ref()
            .and_then(|partner| partner.weapon.as_ref())
        {
            Some(weapon) => zone
                .set_fight_weapon(player, weapon)
                .map_err(LocalZoneError::Zone),
            None => Ok(()),
        }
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
    LabSetup::parse(
        &partner.class_name,
        partner.level,
        &partner.gear,
        partner.main_hand.unwrap_or(0),
        None,
    )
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

    /// A fight by the fresh rules may name the trainee's fight weapon (#1904): it is taken in
    /// hand as the fight starts, and a name no weapon has, or one on a fight by the earlier
    /// rules, is refused.
    #[test]
    fn a_fresh_fight_names_the_trainees_fight_weapon() {
        let named =
            Fight::parse(r#"{"opponents":[],"partner":null,"fresh":true,"weapon":"daggers"}"#)
                .unwrap();
        assert_eq!(named.weapon.as_deref(), Some("daggers"));
        let mut zone = named.zone(7).unwrap();
        zone.add_player(1).unwrap();
        named.arm(&mut zone, 1).unwrap();
        let rules = mmorpg_core::fight_rules();
        assert_eq!(
            zone.fight_view(1).map(|view| view.weapon),
            rules.weapon_index("daggers")
        );
        let skeleton = zone.fight_skeleton(1).unwrap();
        assert!(skeleton.parts.weapon2.is_some(), "a blade in each hand");
        // Without a name the fight keeps the weapon the main hand or the class gives.
        let plain = Fight::parse(r#"{"opponents":[],"partner":null,"fresh":true}"#).unwrap();
        assert!(!serde_json::to_string(&plain).unwrap().contains("weapon"));
        assert!(
            Fight::parse(r#"{"opponents":[],"partner":null,"fresh":true,"weapon":"club"}"#)
                .is_err()
        );
        assert!(Fight::parse(r#"{"opponents":[],"partner":null,"weapon":"sword"}"#).is_err());
    }

    /// A partner's chosen main hand (#1839) is equipped through the lab's validated equipment:
    /// a great weapon clears the off hand, and an item no main hand holds is refused.
    #[test]
    fn a_partner_holds_its_chosen_main_hand_through_validated_equipment() {
        use mmorpg_core::{EquipmentSlot, ItemId};
        let partner = |main_hand: &str| {
            format!(
                r#"{{"opponents":[],"partner":{{"className":"warden","level":6,"gear":"standard",{main_hand}"behaviour":"idle","distance":500,"bearing":0}}}}"#
            )
        };
        let maul = Fight::parse(&partner(r#""mainHand":32,"#)).unwrap();
        let record = partner_record(maul.partner.as_ref().unwrap()).unwrap();
        assert_eq!(
            record.equipment.item(EquipmentSlot::MainHand),
            Some(ItemId::new(32))
        );
        assert_eq!(record.equipment.item(EquipmentSlot::OffHand), None);
        // The Pine Buckler is an off-hand item.
        let buckler = Fight::parse(&partner(r#""mainHand":5,"#)).unwrap();
        assert!(partner_record(buckler.partner.as_ref().unwrap()).is_err());
        // Without one, the gear's own weapon, and the fight round-trips without the field.
        let own = Fight::parse(&partner("")).unwrap();
        assert!(!serde_json::to_string(&own).unwrap().contains("mainHand"));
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
