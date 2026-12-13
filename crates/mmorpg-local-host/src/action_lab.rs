//! The Action Lab sandbox (#381): a configurable ephemeral character in a
//! fresh local world, and JSON views of `mmorpg-core`'s action graph.
//!
//! The lab owns no rules. The character is built from the ordinary creation
//! path and validated catalog equipment (`Equipment::from_slots`), the world
//! is the hosted content, and the inspector reads the authoritative
//! [`ZoneSimulation::action_inspection`] and
//! [`ZoneSimulation::arbitrate_input`]. Nothing is stored.

use std::sync::Arc;
use strum::VariantArray;

use mmorpg_core::action::{
    self, ActionId, ActionInput, Anchor, AuthoredReport, BlockReason, Candidate, Condition,
    EdgeStatus, Effective, Gesture, Movement, Origin, Outcome, Partner, Scope, Setting, Trigger,
    TriggerRefusal, TriggerStatus, Verdict,
};
use mmorpg_core::{
    CharacterRecord, ClassChoice, EQUIPMENT_SLOTS, EphemeralCharacterBuild, Equipment, ItemId,
    MAX_PLAYER_LEVEL, PlayerClass, PlayerId, Sex, ZoneContent, ZoneSimulation, item_template,
};
use serde_json::{Value, json};

use crate::host::LocalZoneError;
use crate::scenario::{fresh_record, restore_health};

/// The lab's training spot: the eastern edge of Wolfrun Woods on the plateau above the basin's
/// rim (#423), facing the wolf pack (west), where every class has something to fight: wolf 104
/// stands 7 m south-west and the pack runs west from it on the same ground (#1322; the Wolfrun
/// Climb's landing below the rim, where it stood before, reached none of them).
pub const LAB_LOCATION: ([i32; 2], u16) = ([-6_050, -2_000], 49_152);

/// Every input the graph arbitrates, for the inspector's verdict table.
pub(crate) const INPUTS: [ActionInput; 6] = [
    ActionInput::WardenMelee,
    ActionInput::ShieldBash,
    ActionInput::GuardProtection,
    ActionInput::Ability,
    ActionInput::Move,
    ActionInput::Jump,
];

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

fn name<T: std::fmt::Debug>(value: T) -> String {
    format!("{value:?}")
}

fn ticks(ms: u32) -> u16 {
    mmorpg_core::ticks_from_ms(ms)
}

fn condition_name(condition: Condition) -> String {
    name(condition)
}

fn anchor_name(anchor: Anchor) -> String {
    name(anchor)
}

fn candidate_name(candidate: Candidate) -> String {
    match candidate {
        Candidate::Edge(id) => name(id),
        Candidate::Direct => "Direct".to_owned(),
    }
}

fn reason(reason: BlockReason) -> Value {
    match reason {
        BlockReason::Condition(condition) => {
            json!({ "kind": "Condition", "condition": condition_name(condition) })
        }
        BlockReason::Cancelled(by) => json!({ "kind": "Cancelled", "reaction": name(by) }),
        other => json!({ "kind": name(other) }),
    }
}

fn status(status: EdgeStatus) -> Value {
    match status {
        EdgeStatus::Blocked(why) => json!({ "kind": "Blocked", "reason": reason(why) }),
        EdgeStatus::Suspended(by) => json!({ "kind": "Suspended", "reaction": name(by) }),
        other => json!({ "kind": name(other) }),
    }
}

fn verdict(verdict: Verdict) -> Value {
    match verdict {
        Verdict::Won => json!({ "kind": "Won" }),
        Verdict::Holding => json!({ "kind": "Holding" }),
        Verdict::Outranked(by) => json!({ "kind": "Outranked", "by": candidate_name(by) }),
        Verdict::HeldBy(rule) => json!({ "kind": "HeldBy", "rule": name(rule) }),
        Verdict::RefusedBy(rule) => json!({ "kind": "RefusedBy", "rule": name(rule) }),
        Verdict::HeldByAuthored(slot) => {
            json!({ "kind": "HeldBy", "rule": name(ActionId::Authored(slot)) })
        }
        Verdict::Blocked(why) => json!({ "kind": "Blocked", "reason": reason(why) }),
    }
}

fn outcome(outcome: Outcome) -> Value {
    match outcome {
        Outcome::Proceed(candidate) => {
            json!({ "kind": "Proceed", "candidate": candidate_name(candidate) })
        }
        Outcome::WaitForRule(rule) => json!({ "kind": "WaitForRule", "rule": name(rule) }),
        Outcome::WaitForEdge(edge) => json!({ "kind": "WaitForEdge", "edge": name(edge) }),
        // An authored action holds the input like a rule (#414).
        Outcome::WaitForAuthored(slot) => {
            json!({ "kind": "WaitForRule", "rule": name(ActionId::Authored(slot)) })
        }
        Outcome::Cancel(rule) => json!({ "kind": "Cancel", "rule": name(rule) }),
        Outcome::Refuse(rule) => json!({ "kind": "Refuse", "rule": name(rule) }),
    }
}

fn ability_name(id: mmorpg_core::AbilityId) -> String {
    mmorpg_core::ability::ability_by_id(id).map_or_else(
        || format!("ability {}", id.get()),
        |ability| ability.name.to_owned(),
    )
}

/// A scope as the page shows it: "class ranger", "weapon Oak Longbow",
/// "ability Firebolt".
fn scope_name(scope: Scope) -> String {
    match scope {
        Scope::Class(class) => format!("class {}", class.name()),
        Scope::Weapon(item) => format!(
            "weapon {}",
            item_template(item).map_or("?", |template| template.name)
        ),
        Scope::Ability(id) => format!("ability {}", ability_name(id)),
    }
}

fn origin_name(origin: Origin) -> String {
    match origin {
        Origin::Baseline => "baseline".to_owned(),
        Origin::Override(scope) => scope_name(scope),
        Origin::Authored(slot) => format!("authored action {slot}"),
    }
}

/// A setting as `{key, value}` text.
fn setting(setting: Setting) -> Value {
    let value = match setting {
        Setting::Recovery { ms, .. } => format!("{ms} ms · {} ticks", ticks(ms)),
        Setting::Window { window, .. } => format!(
            "opens after {} ms, actionable {} ms, buffer {} ms",
            window.open_after_ms, window.actionable_ms, window.buffer_ms
        ),
        Setting::Rule { applies, .. } => if applies { "applies" } else { "off" }.to_owned(),
        Setting::Movement { movement, .. } => movement_text(movement),
    };
    json!({ "key": name(setting.key()), "value": value })
}

/// "steering 20%, momentum 100%, ≤ 6 m/s²".
fn movement_text(movement: Movement) -> String {
    let limit = movement
        .max_acceleration_cms2
        .map_or_else(String::new, |cms2| {
            format!(", ≤ {} m/s²", f64::from(cms2) / 100.0)
        });
    format!(
        "steering {}%, momentum {}%{limit}",
        movement.steering_percent, movement.momentum_percent
    )
}

fn movement_json(movement: Movement) -> Value {
    json!({
        "steeringPercent": movement.steering_percent,
        "momentumPercent": movement.momentum_percent,
        "maxAccelerationCms2": movement.max_acceleration_cms2,
        "text": movement_text(movement),
    })
}

fn effective(effective: &Effective) -> Value {
    let mut value = setting(effective.setting);
    value["origin"] = json!(origin_name(effective.origin));
    value
}

/// The authored graph: actions by region, edges with their windows in ms and
/// ticks, precision windows, recovery and window modifiers, compatibility
/// rules, interruptions and overrides.
#[must_use]
pub fn graph_json() -> String {
    let graph = action::BASELINE;
    let actions: Vec<Value> = action::ACTIONS
        .iter()
        .map(|def| {
            json!({
                "id": name(def.id),
                "region": name(def.region),
                "recoveryMs": def.recovery_ms,
                "recoveryTicks": def.recovery_ms.map(ticks),
            })
        })
        .collect();
    let modifiers: Vec<Value> = action::RECOVERY_MODIFIERS
        .iter()
        .map(|modifier| {
            json!({
                "action": name(modifier.action),
                "condition": condition_name(modifier.condition),
                "recoveryMs": modifier.recovery_ms,
                "recoveryTicks": ticks(modifier.recovery_ms),
            })
        })
        .collect();
    let edges: Vec<Value> = graph
        .edges
        .iter()
        .map(|def| {
            let window = def.window;
            let precision = def.precision.map(|precision| {
                json!({
                    "afterOpenMs": precision.after_open_ms,
                    "lengthMs": precision.length_ms,
                    "benefits": precision.benefits.iter().map(name).collect::<Vec<_>>(),
                })
            });
            json!({
                "id": name(def.id),
                "from": name(def.from),
                "input": name(def.input),
                "anchor": anchor_name(def.anchor),
                "openAfterMs": window.open_after_ms,
                "actionableMs": window.actionable_ms,
                "bufferMs": window.buffer_ms,
                "openAfterTicks": window.open_after_ticks(),
                "actionableTicks": window.actionable_ticks(),
                "bufferTicks": window.buffer_ticks(),
                "conditions": def.conditions.iter().copied().map(condition_name).collect::<Vec<_>>(),
                "effects": def.effects.iter().map(name).collect::<Vec<_>>(),
                "precision": precision,
                "priority": def.priority,
            })
        })
        .collect();
    let window_modifiers: Vec<Value> = graph
        .window_modifiers
        .iter()
        .map(|modifier| {
            json!({
                "edge": name(modifier.edge),
                "conditions": modifier.conditions.iter().copied().map(condition_name).collect::<Vec<_>>(),
                "actionableDeltaMs": modifier.actionable_delta_ms,
            })
        })
        .collect();
    let rules: Vec<Value> = graph
        .rules
        .iter()
        .map(|rule| {
            json!({
                "id": name(rule.id),
                "during": name(rule.during),
                "input": name(rule.input),
                "conditions": rule.conditions.iter().copied().map(condition_name).collect::<Vec<_>>(),
                "effect": name(rule.effect),
            })
        })
        .collect();
    let interruptions: Vec<Value> = graph
        .interruptions
        .iter()
        .map(|rule| {
            json!({
                "reaction": name(rule.reaction),
                "interrupted": name(rule.interrupted),
                "phase": rule.phase.map(name),
                "consequence": name(rule.consequence),
            })
        })
        .collect();
    let overrides: Vec<Value> = graph
        .overrides
        .iter()
        .map(|entry| {
            let mut value = setting(entry.setting);
            value["scope"] = json!(scope_name(entry.scope));
            value
        })
        .collect();
    let movement: Vec<Value> = graph
        .movement
        .iter()
        .map(|rule| {
            json!({
                "action": name(rule.action),
                "phase": name(rule.phase),
                "conditions": rule.conditions.iter().copied().map(condition_name).collect::<Vec<_>>(),
                "movement": movement_json(rule.movement),
            })
        })
        .collect();
    json!({
        "tickHz": mmorpg_core::TICK_HZ,
        "regions": ["Movement", "Offense", "Defense", "Reaction"],
        "movement": movement,
        "actions": actions,
        "modifiers": modifiers,
        "edges": edges,
        "windowModifiers": window_modifiers,
        "rules": rules,
        "interruptions": interruptions,
        "overrides": overrides,
    })
    .to_string()
}

/// "Heroic Strike (WardenMelee) · Moving(Forward)", then its gesture and
/// follow-up window (#414): "· hold ≥ 200 ms, release", "· while Guard
/// held", "· 100–300 ms after Authored(0) (buffer 250 ms)".
pub(crate) fn trigger_text(trigger: Trigger) -> String {
    let what = trigger.ability.map_or_else(
        || name(trigger.input),
        |id| format!("{} ({})", ability_name(id), name(trigger.input)),
    );
    let mut text = format!("{what} · {:?}", trigger.context);
    match trigger.gesture {
        Gesture::Press => {}
        Gesture::Charge { min_ms } => text.push_str(&format!(" · hold ≥ {min_ms} ms, release")),
        Gesture::Chord(Partner::Guard) => text.push_str(" · while Guard held"),
        Gesture::Chord(Partner::Input(input)) => {
            text.push_str(&format!(" · while another {input:?} held"));
        }
    }
    if let Some(follow) = trigger.follows {
        let window = follow.window;
        text.push_str(&format!(
            " · {}–{} ms after {:?} (buffer {} ms)",
            window.open_after_ms,
            window.open_after_ms + window.actionable_ms,
            ActionId::Authored(follow.source),
            window.buffer_ms
        ));
    }
    text
}

/// One authored action (#414): its trigger, phases and whether the trigger
/// would start it now, and why not.
fn authored_json(report: &AuthoredReport) -> Value {
    let status = match report.status {
        TriggerStatus::Running { phase, elapsed } => {
            json!({ "kind": "Running", "phase": name(phase), "elapsed": elapsed })
        }
        TriggerStatus::Accepted => json!({ "kind": "Accepted" }),
        TriggerStatus::Buffering => json!({ "kind": "Buffering" }),
        TriggerStatus::Outranked(slot) => {
            json!({ "kind": "Outranked", "by": name(ActionId::Authored(slot)) })
        }
        TriggerStatus::Refused(refusal) => {
            let why = match refusal {
                TriggerRefusal::Class => "another class".to_owned(),
                TriggerRefusal::Context(context) => format!("needs {context:?}"),
                TriggerRefusal::Condition(condition) => format!("{condition:?} does not hold"),
                TriggerRefusal::Partner(Partner::Guard) => "the chord needs Guard held".to_owned(),
                TriggerRefusal::Partner(Partner::Input(input)) => {
                    format!("the chord needs another {input:?} held")
                }
                TriggerRefusal::FollowUp(BlockReason::SourceInactive) => {
                    "its source is not running".to_owned()
                }
                TriggerRefusal::FollowUp(reason) => format!("the follow-up window is {reason:?}"),
                TriggerRefusal::Missed => "an early press lost the follow-up".to_owned(),
                TriggerRefusal::Busy(slot) => format!("{:?} is running", ActionId::Authored(slot)),
                TriggerRefusal::Arbitration(result) => {
                    format!("the graph decides {}", outcome(result))
                }
            };
            json!({ "kind": "Refused", "reason": why })
        }
    };
    json!({
        "slot": report.slot,
        "action": name(ActionId::Authored(report.slot)),
        "name": report.name,
        "trigger": trigger_text(report.trigger),
        "ticks": report.ticks,
        "status": status,
    })
}

/// One player's inspection after the last completed tick, with each input's
/// arbitration at the next tick; `None` for an unknown player.
#[must_use]
pub fn inspection_json(zone: &ZoneSimulation, player: PlayerId) -> Option<String> {
    let inspection = zone.action_inspection(player)?;
    let regions: Vec<Value> = inspection
        .regions
        .iter()
        .map(|report| {
            json!({
                "region": name(report.region),
                "action": report.action.map(name),
                "phase": report.phase.map(name),
                "recoveryLeft": report.recovery_left,
                "ability": report.ability.map(ability_name),
                "activeLeft": report.active_left,
                "strike": report.strike.map(name),
                "followUpLeft": report.follow_up_left,
            })
        })
        .collect();
    let edges: Vec<Value> = inspection
        .edges
        .iter()
        .map(|report| {
            json!({
                "edge": name(report.edge),
                "priority": report.priority,
                "status": status(report.status),
                "anchorTick": report.anchor_tick,
                "bufferFrom": report.buffer_from,
                "openFrom": report.open_from,
                "openUntil": report.open_until,
                "precision": report.precision.map(|(from, until)| json!({ "from": from, "until": until })),
                "origin": origin_name(report.origin),
            })
        })
        .collect();
    let rules: Vec<Value> = inspection
        .rules
        .iter()
        .map(|report| {
            json!({
                "rule": name(report.rule),
                "input": name(report.input),
                "effect": name(report.effect),
                "releasedAt": report.released_at,
                "origin": origin_name(report.origin),
            })
        })
        .collect();
    let interruptions: Vec<Value> = inspection
        .interruptions
        .iter()
        .map(|report| {
            json!({
                "interrupted": name(report.interrupted),
                "reaction": name(report.reaction),
                "consequence": name(report.consequence),
                "authored": report.authored,
            })
        })
        .collect();
    let arbitrations: Vec<Value> = INPUTS
        .into_iter()
        .filter_map(|input| zone.arbitrate_input(player, input))
        .map(|arbitration| {
            json!({
                "input": name(arbitration.input),
                "outcome": outcome(arbitration.outcome),
                "precise": arbitration.precise,
                "candidates": arbitration
                    .candidates
                    .iter()
                    .map(|&(candidate, v)| json!({ "candidate": candidate_name(candidate), "verdict": verdict(v) }))
                    .collect::<Vec<_>>(),
            })
        })
        .collect();
    // The movement the next tick asks the controller for, and what contact
    // let the body realize in the last step (#413).
    let report = &inspection.movement;
    let sources: Vec<Value> = report
        .sources
        .iter()
        .map(|source| {
            json!({
                "action": name(source.action),
                "phase": name(source.phase),
                "movement": movement_json(source.movement),
                "origin": origin_name(source.origin),
            })
        })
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
            "tick": inspection.tick,
            "movement": {
                "movement": movement_json(report.movement),
                "free": report.sources.is_empty(),
                "sources": sources,
            },
            "motion": motion,
            "regions": regions,
            "edges": edges,
            "rules": rules,
            "interruptions": interruptions,
            "arbitrations": arbitrations,
            "effective": inspection.effective.iter().map(effective).collect::<Vec<_>>(),
            "authored": inspection.authored.iter().map(authored_json).collect::<Vec<_>>(),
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
        let (mut host, player) = LocalZoneHost::action_lab(setup, 0).unwrap();
        let id = mmorpg_core::CharacterId::new("lab".to_owned()).unwrap();
        let record = host.zone().capture_character(player, id).unwrap();
        assert_eq!(record.level, 7);
        assert_eq!(record.resource, 40);
        assert!(record.equipment.slots().iter().all(Option::is_some));
        host.tick().unwrap();
        let inspection: Value =
            serde_json::from_str(&inspection_json(host.zone(), player).unwrap()).unwrap();
        assert_eq!(inspection["tick"], 1);
        assert_eq!(inspection["regions"].as_array().unwrap().len(), 4);
        assert_eq!(
            inspection["arbitrations"].as_array().unwrap().len(),
            INPUTS.len()
        );
        assert_eq!(
            inspection["edges"][0]["status"]["reason"]["kind"],
            "SourceInactive"
        );
        // The production graph has no overrides: every value is the baseline's.
        let effective = inspection["effective"].as_array().unwrap();
        assert!(!effective.is_empty());
        assert!(effective.iter().all(|value| value["origin"] == "baseline"));
    }

    #[test]
    fn setups_fail_closed_and_the_graph_exports_its_windows() {
        assert!(LabSetup::parse("bard", 5, "starter", 0, None).is_err());
        assert!(LabSetup::parse("warden", 0, "starter", 0, None).is_err());
        assert!(LabSetup::parse("warden", 5, "gold", 0, None).is_err());
        // A chest piece is not a main-hand item.
        let chest = LabSetup::parse("warden", 5, "none", 7, None).unwrap();
        assert!(LocalZoneHost::action_lab(chest, 0).is_err());
        let graph: Value = serde_json::from_str(&graph_json()).unwrap();
        assert_eq!(
            graph["edges"][0]["openAfterTicks"],
            mmorpg_core::ticks_from_ms(200)
        );
        assert!(main_hand_items().as_array().unwrap().len() >= 3);
    }
}
