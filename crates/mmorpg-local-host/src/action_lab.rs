//! The Action Lab sandbox (#381): a configurable ephemeral character in a fresh local world, and
//! JSON views of its fighter (#1896): the kit it plays by and, tick by tick, what it does.
//!
//! The lab owns no rules. The character is built from the ordinary creation path and validated
//! catalog equipment (`Equipment::from_slots`), the world is the hosted content, and the
//! inspector reads the authoritative fighter and the kit its equipped items give it. Nothing is
//! stored.

use std::sync::Arc;
use strum::VariantArray;

use mmorpg_core::sim_fight::fighter::Queued;
use mmorpg_core::sim_fight::{Fighter, Move, MoveRef};
use mmorpg_core::{
    CanonicalPlayerSnapshot, CharacterRecord, ClassChoice, EQUIPMENT_SLOTS,
    EphemeralCharacterBuild, Equipment, FightKit, ItemId, MAX_PLAYER_LEVEL, PlayerClass, PlayerId,
    Sex, ZoneContent, ZoneSimulation, item_template,
};
use serde_json::{Value, json};

use crate::host::LocalZoneError;
use crate::scenario::{fresh_record, restore_health};

/// The lab's training spot: the eastern edge of Wolfrun Woods on the plateau above the basin's
/// rim (#423), facing the wolf pack (west), where every class has something to fight: wolf 104
/// stands 7 m south-west and the pack runs west from it on the same ground (#1322; the Wolfrun
/// Climb's landing below the rim, where it stood before, reached none of them).
pub const LAB_LOCATION: ([i32; 2], u16) = ([-6_050, -2_000], 49_152);

/// Which validated catalog gear the lab character wears.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Gear {
    /// What character creation hands out: the class's starter kit (#1884).
    Starter,
    /// The class weapon plus the catalog's armor (`EphemeralCharacterBuild::standard`).
    Standard,
    /// Nothing equipped: an unarmed fighter (#1884).
    None,
}

impl Gear {
    fn from_name(name: &str) -> Option<Self> {
        match name {
            "starter" => Some(Self::Starter),
            "standard" => Some(Self::Standard),
            "none" => Some(Self::None),
            _ => None,
        }
    }
}

/// A validated lab character setup.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LabSetup {
    pub class: PlayerClass,
    pub level: u8,
    pub gear: Gear,
    /// A main-hand catalog item replacing the gear's; `None` keeps it.
    pub main_hand: Option<ItemId>,
    /// The class resource; `None` keeps the level's starting value. Clamped to its maximum.
    pub resource: Option<u16>,
    /// The sword's and spear's mastery level (#915), so a technique such as the Leaping Slash or
    /// the Running Thrust can be tried at once; 0 untrained. Clamped to the highest level.
    pub mastery: u8,
}

impl LabSetup {
    /// Parses the page's choices. `main_hand` 0 keeps the gear's weapon.
    pub fn parse(
        class: &str,
        level: u8,
        gear: &str,
        main_hand: u32,
        resource: Option<u16>,
    ) -> Result<Self, String> {
        let class = PlayerClass::VARIANTS
            .iter()
            .copied()
            .find(|candidate| candidate.name() == class)
            .ok_or_else(|| format!("unknown class {class:?}"))?;
        if !(1..=MAX_PLAYER_LEVEL).contains(&level) {
            return Err(format!("level {level} is outside 1..={MAX_PLAYER_LEVEL}"));
        }
        let gear = Gear::from_name(gear).ok_or_else(|| format!("unknown gear {gear:?}"))?;
        let main_hand = (main_hand != 0).then_some(ItemId::new(main_hand));
        Ok(Self {
            class,
            level,
            gear,
            main_hand,
            resource,
            mastery: 0,
        })
    }

    /// The setup with both weapon masteries at `level` (#915), clamped to the highest.
    #[must_use]
    pub fn with_mastery(self, level: u8) -> Self {
        Self {
            mastery: level.min(mmorpg_core::MAX_MASTERY_LEVEL),
            ..self
        }
    }

    const fn choice(self) -> ClassChoice {
        ClassChoice {
            class: self.class,
            sex: Sex::Female,
        }
    }

    /// The lab character's record at [`LAB_LOCATION`].
    pub fn record(self, content: &Arc<ZoneContent>) -> Result<CharacterRecord, LocalZoneError> {
        let invalid = |error| LocalZoneError::Zone(mmorpg_core::ZoneError::new(error));
        let mut record = fresh_record(
            content,
            self.choice(),
            self.level,
            &format!("action-lab-{}", self.class.name()),
            LAB_LOCATION,
        )?;
        record.quests.taught =
            mmorpg_core::apprenticeship::previously_taught(self.class, self.level);
        let mut slots: [Option<ItemId>; EQUIPMENT_SLOTS] = match self.gear {
            Gear::Starter => *record.equipment.slots(),
            Gear::Standard => *EphemeralCharacterBuild::standard(self.choice())
                .map_err(|_| invalid("the standard gear is invalid"))?
                .equipment()
                .slots(),
            Gear::None => [None; EQUIPMENT_SLOTS],
        };
        if let Some(item) = self.main_hand {
            slots[0] = Some(item);
            // A great weapon (#1073) or a pair (#1908) takes both hands.
            if item_template(item).is_some_and(|template| template.takes_both_hands()) {
                slots[1] = None;
            }
        }
        record.equipment = Equipment::from_slots(slots)
            .map_err(|_| invalid("that item is not a main-hand catalog item"))?;
        let resource = self.class.resource();
        record.resource = self.resource.map_or(resource.start(self.level), |value| {
            value.min(resource.max(self.level))
        });
        let mastery = mmorpg_core::Mastery {
            level: self.mastery,
            progress: 0,
        };
        record.mastery = mmorpg_core::WeaponMastery {
            sword: mastery,
            spear: mastery,
        };
        restore_health(&mut record);
        Ok(record)
    }
}

/// Main-hand catalog items, for the setup form: `[{id, name}]`.
#[must_use]
pub fn main_hand_items() -> Value {
    (1..=u32::MAX)
        .map(ItemId::new)
        .map_while(|id| item_template(id).map(|template| (id, template)))
        .filter(|(_, template)| template.slot == Some(mmorpg_core::EquipmentSlot::MainHand))
        .map(|(id, template)| json!({ "id": id.get(), "name": template.name }))
        .collect()
}

fn seconds_to_ms(ticks: u16) -> u32 {
    (u32::from(ticks) * 1_000 + u32::from(mmorpg_core::TICK_HZ) / 2)
        / u32::from(mmorpg_core::TICK_HZ)
}

/// A move as the lab names it: `chain 2`, `charged 1`, `slot 3 (empowered)`, `running`.
#[must_use]
pub fn move_name(named: MoveRef) -> String {
    match named {
        MoveRef::Chain(step) => format!("chain {}", step + 1),
        MoveRef::Charged(tier) => format!("charged {}", tier + 1),
        MoveRef::Running => "running".to_owned(),
        MoveRef::Backing => "backing off".to_owned(),
        MoveRef::Airborne => "airborne".to_owned(),
        MoveRef::Slot { slot, empowered } => {
            let kind = if empowered { " (empowered)" } else { "" };
            format!("slot {}{kind}", slot + 1)
        }
    }
}

/// The part of `one`'s motion tick `tick` lies in: before its cut or release, in the cut, after.
#[must_use]
pub fn phase(one: &Move, tick: u16) -> &'static str {
    let motion = &one.motion;
    let (from, to) = motion.cut.map_or_else(
        || {
            motion
                .release
                .map_or((motion.ticks, motion.ticks), |at| (at, at))
        },
        |cut| (cut.from, cut.to),
    );
    if tick <= from && to > 0 {
        "Startup"
    } else if tick <= to {
        "Active"
    } else {
        "Recovery"
    }
}

fn move_json(kit: &FightKit, named: MoveRef, one: &Move) -> Value {
    let motion = &one.motion;
    let ability = kit
        .ability(named)
        .and_then(mmorpg_core::ability_by_id)
        .map(|ability| ability.name);
    let cut = motion.cut.map(|cut| [cut.from, cut.to]);
    json!({
        "id": move_name(named),
        "motion": motion.name,
        "ability": ability,
        "ticks": motion.ticks,
        "ms": seconds_to_ms(motion.ticks),
        "cut": cut,
        "release": motion.release,
        "recoveryTicks": one.recovery,
        "recoveryMs": seconds_to_ms(one.recovery),
        "reachCm": (one.reach * 100.0).round(),
        "holdMs": seconds_to_ms(one.hold),
        "opens": one.opens,
        // The sword's three basic cuts play a sampled take with its own timing.
        "sampled": motion.clip.is_some(),
    })
}

fn kit_of(zone: &ZoneSimulation, player: &CanonicalPlayerSnapshot) -> Option<&'static FightKit> {
    let rules = zone.content().fight_rules()?;
    let class = player.combat.abilities.class.map(|choice| choice.class);
    Some(rules.kit(zone.fight_view(player.player_id)?.arms, class))
}

fn record(zone: &ZoneSimulation, player: PlayerId) -> Option<CanonicalPlayerSnapshot> {
    let players = zone.snapshot().ok()?.players;
    players
        .into_iter()
        .find(|record| record.player_id == player)
}

/// The kit `player` plays by: its weapon, class and rule files, and every move with its timing in
/// ticks and ms; `None` for an unknown player.
#[must_use]
pub fn kit_json(zone: &ZoneSimulation, player: PlayerId) -> Option<String> {
    let record = record(zone, player)?;
    let kit = kit_of(zone, &record)?;
    let weapon = kit.arms.weapon.map(mmorpg_core::FightWeapon::name);
    let class = kit.class.map(PlayerClass::name);
    let files: Vec<_> = weapon
        .map(|name| format!("fight/weapons/{name}.json"))
        .into_iter()
        .chain(class.map(|name| format!("fight/classes/{name}.json")))
        .collect();
    let moves: Vec<_> = kit
        .kit
        .moves()
        .map(|(named, one)| move_json(kit, named, one))
        .collect();
    let slots: Vec<_> = kit
        .kit
        .slots
        .iter()
        .map(|slot| {
            json!({ "cost": slot.cost, "cooldownMs": slot.cooldown_ms, "placed": slot.placed })
        })
        .collect();
    Some(
        json!({
            "tickHz": mmorpg_core::TICK_HZ,
            "weapon": weapon,
            "shield": kit.arms.shield,
            "class": class,
            "files": files,
            "moves": moves,
            "slots": slots,
        })
        .to_string(),
    )
}

/// What the lab's rows show of one tick, `Action·Phase` or empty: the body's movement, the
/// fighter's move, what it holds or has queued, and what is done to it.
#[must_use]
pub fn regions(kit: &FightKit, player: &CanonicalPlayerSnapshot) -> [(String, String); 4] {
    let fighter = &player.combat.fight.fighter;
    let pair = |action: &str, phase: &str| (action.to_owned(), phase.to_owned());
    let idle = || (String::new(), String::new());
    let body = &fighter.body;
    let movement = if body.rolling.is_some() {
        pair("roll", "Active")
    } else if body.air {
        pair("airborne", "Active")
    } else if body.moving > 0.05 {
        pair("run", "Active")
    } else {
        idle()
    };
    let act = fighter
        .act
        .as_ref()
        .and_then(|act| Some((act, kit.kit.mv(act.mv)?)));
    let fight = if let Some((act, one)) = act {
        (move_name(act.mv), phase(one, act.tick).to_owned())
    } else if fighter.recovery > 0 {
        pair("recovery", "Recovery")
    } else {
        idle()
    };
    let held = if fighter.charge > 0 {
        pair("charge", "Startup")
    } else if let Some(slot) = fighter.ring {
        (format!("ring {}", slot + 1), "Startup".to_owned())
    } else if let Some(queued) = queued_name(fighter) {
        (format!("queued {queued}"), "Recovery".to_owned())
    } else {
        idle()
    };
    let state = if !fighter.alive {
        pair("dead", "Active")
    } else if body.stunned {
        pair("stunned", "Active")
    } else if fighter.flinch > 0 {
        pair("flinch", "Active")
    } else {
        idle()
    };
    [movement, fight, held, state]
}

/// The rows [`regions`] fills, in order.
pub const REGIONS: [&str; 4] = ["Movement", "Fight", "Held", "State"];

/// The press that waits for the fighter, if one does.
#[must_use]
pub fn queued_name(fighter: &Fighter) -> Option<String> {
    Some(match fighter.queued? {
        Queued::Basic => "basic".to_owned(),
        Queued::Release => "release".to_owned(),
        Queued::Roll => "roll".to_owned(),
        Queued::Slot { slot, .. } => format!("slot {}", slot + 1),
    })
}

/// What a press of slot `index` would meet now.
fn slot_verdict(view: &mmorpg_core::FightView, index: usize) -> String {
    let slot = &view.slots[index];
    let percent = u32::from(view.bar[0]) * 100 / u32::from(view.bar[1].max(1));
    if slot.cooldown > 0 {
        format!("cooling down, {} ticks left", slot.cooldown)
    } else if percent < u32::from(slot.cost) {
        format!("needs {} % of the bar, has {percent} %", slot.cost)
    } else if view.opening > 0 && slot.empowered.is_some() {
        "ready, empowered by the opening".to_owned()
    } else {
        "ready".to_owned()
    }
}

/// One player's fighter after the last completed tick; `None` for an unknown player.
#[must_use]
pub fn inspection_json(zone: &ZoneSimulation, player: PlayerId) -> Option<String> {
    let record = record(zone, player)?;
    let kit = kit_of(zone, &record)?;
    let view = zone.fight_view(player)?;
    let fighter = &record.combat.fight.fighter;
    let rows: Vec<_> = REGIONS
        .iter()
        .zip(regions(kit, &record))
        .map(|(region, (action, phase))| {
            let running = (!action.is_empty()).then_some((action, phase));
            let (action, phase) = running.unzip();
            json!({ "region": region, "action": action, "phase": phase })
        })
        .collect();
    let act = fighter.act.as_ref().map(|act| {
        json!({
            "move": move_name(act.mv),
            "tick": act.tick,
            "ticks": kit.kit.mv(act.mv).map(|one| one.motion.ticks),
            "leanDegrees": act.dip.round(),
            "struck": act.struck_count,
        })
    });
    let slots: Vec<_> = (0..view.slots.len())
        .map(|index| slot_verdict(&view, index))
        .collect();
    let hz = f32::from(mmorpg_core::TICK_HZ);
    let motion = zone.player_motion(player).map(|(position, velocity)| {
        json!({
            "position": position.map(|axis| axis.round()),
            "speed": (velocity[0].hypot(velocity[2]) * hz).round(),
            "vertical": (velocity[1] * hz).round(),
        })
    });
    Some(
        json!({
            "tick": zone.current_tick(),
            "regions": rows,
            "act": act,
            "nextChain": fighter.chain + 1,
            "chainWindow": fighter.chain_window,
            "recovery": fighter.recovery,
            "opening": view.opening,
            "charge": fighter.charge,
            "queued": queued_name(fighter),
            "slots": slots,
            "motion": motion,
        })
        .to_string(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::LocalZoneHost;

    #[test]
    fn a_configured_lab_character_is_inspectable_every_tick() {
        let setup = LabSetup::parse("warden", 7, "standard", 0, Some(40)).unwrap();
        let (mut host, player) = LocalZoneHost::action_lab(setup, 0, None).unwrap();
        let id = mmorpg_core::CharacterId::new("lab".to_owned()).unwrap();
        let record = host.zone().capture_character(player, id).unwrap();
        assert_eq!(record.level, 7);
        assert_eq!(record.resource, 40);
        assert!(record.equipment.slots().iter().all(Option::is_some));
        host.tick().unwrap();
        let inspection: Value =
            serde_json::from_str(&inspection_json(host.zone(), player).unwrap()).unwrap();
        assert_eq!(inspection["tick"], 1);
        assert_eq!(
            inspection["regions"].as_array().unwrap().len(),
            REGIONS.len()
        );
        assert_eq!(inspection["act"], Value::Null);
        assert_eq!(inspection["slots"][0], "ready");
        // The press begins the chain's first move, which the next ticks show.
        let press = mmorpg_core::ZoneCommand::Fight {
            input: mmorpg_core::FightInput::Basic,
            aim: mmorpg_core::FightAim::default(),
        };
        let press = mmorpg_protocol::encode_command(press);
        host.submit(player, 1, &press).unwrap();
        host.tick().unwrap();
        host.tick().unwrap();
        let inspection: Value =
            serde_json::from_str(&inspection_json(host.zone(), player).unwrap()).unwrap();
        assert_eq!(inspection["act"]["move"], "chain 1");
        assert_eq!(inspection["regions"][1]["phase"], "Startup");
    }

    #[test]
    fn setups_fail_closed_and_the_kit_exports_its_moves() {
        assert!(LabSetup::parse("bard", 5, "starter", 0, None).is_err());
        assert!(LabSetup::parse("warden", 0, "starter", 0, None).is_err());
        assert!(LabSetup::parse("warden", 5, "gold", 0, None).is_err());
        // A chest piece is not a main-hand item.
        let chest = LabSetup::parse("warden", 5, "none", 7, None).unwrap();
        assert!(LocalZoneHost::action_lab(chest, 0, None).is_err());
        let ranger = LabSetup::parse("ranger", 5, "starter", 0, None).unwrap();
        let (host, player) = LocalZoneHost::action_lab(ranger, 0, None).unwrap();
        let kit: Value = serde_json::from_str(&kit_json(host.zone(), player).unwrap()).unwrap();
        assert_eq!(
            kit["files"],
            json!(["fight/weapons/bow.json", "fight/classes/ranger.json"])
        );
        assert_eq!(kit["moves"][0]["id"], "chain 1");
        assert!(kit["moves"][0]["release"].is_u64(), "{}", kit["moves"][0]);
        assert!(main_hand_items().as_array().unwrap().len() >= 3);
    }
}
