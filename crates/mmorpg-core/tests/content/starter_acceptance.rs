//! Starter-zone acceptance (#24): on the hosted Greyhaven Vale content, a new
//! Warden who has had the first lesson fights Field Marauders through ordinary commands until reaching
//! level 2 and a marauder drops gear, claims that drop and equips it. Every
//! outcome comes from the real templates, loot tables and zone RNG.
use std::sync::Arc;

use mmorpg_core::ability::ids;
use mmorpg_core::{
    ClassChoice, EntityKind, EntityRef, FightAim, FightInput, ItemId, PlayerClass, Sex,
    ZoneCommand, ZoneId, ZoneSimulation, item_template,
};
use mmorpg_greyhaven::greyhaven_vale;

use crate::support::arena;

/// Ten seconds of ticks per fight; far more than any marauder needs.
const MAX_TICKS: u64 = 30 * 60 * 20;
/// Among the grain rats south of Millbrook's barn, out of the marauders' aggro.
/// Whether the script survives the marauders hangs on where the rats leave it, down to centimetres;
/// from every start tried round this one it does.
const START: [i32; 3] = [8_050, greyhaven_vale::basin::TERRACE_Y + 90, 3_070];
/// Rats north of this line forage within the marauders' aggro radius.
const RAT_LINE_Z: i32 = 4_600;
const GRAIN_RAT: u32 = 3;
/// The Warden's slot that holds Heroic Strike and its cost (`content/fight/classes/warden.json`).
const HEROIC_STRIKE: u8 = 1;
const HEROIC_STRIKE_COST: u16 = 25;
const FIELD_MARAUDER: u32 = 4;

struct Script {
    zone: ZoneSimulation,
    sequence: u32,
    walking: bool,
    facing: u16,
    /// The unit it fights or loots: no enemy is selected (Atlas 5.2.i1896-2).
    target: Option<EntityRef>,
}

impl Script {
    /// Runs toward `goal` until within melee and loot reach, then stands.
    fn approach(&mut self, me: [i32; 3], goal: [i32; 3]) {
        let [dx, dz] = [f64::from(goal[0] - me[0]), f64::from(goal[2] - me[2])];
        // It stops within a sword's reach (#1249: 1.55 m, centre to centre).
        let far = dx.hypot(dz) > 120.0;
        if far != self.walking || far {
            let facing = ((dx.atan2(dz) / std::f64::consts::TAU).rem_euclid(1.0) * 65_536.0) as u16;
            if far != self.walking || self.facing.abs_diff(facing) > 1_024 {
                self.walking = far;
                self.facing = facing;
                self.send(ZoneCommand::Move {
                    forward: i8::from(far),
                    strafe: 0,
                    facing,
                });
            }
        }
    }

    fn send(&mut self, command: ZoneCommand) {
        self.sequence += 1;
        self.zone.apply_command(1, self.sequence, command).unwrap();
    }
}

/// The last bag slot holding `item`: a claimed drop lands after the starter
/// Worn Dagger in slot 1.
fn bag_slot(view: &mmorpg_core::ZoneSnapshot, item: ItemId) -> Option<u8> {
    let bag = view.inventory.as_ref()?;
    let slot = bag
        .slots()
        .iter()
        .rposition(|stack| stack.is_some_and(|stack| stack.item() == item))?;
    u8::try_from(slot).ok().filter(|&slot| slot > 1)
}

#[test]
fn a_new_warden_reaches_level_two_and_equips_a_marauder_drop() {
    let mut zone = ZoneSimulation::with_content(ZoneId::new(1), greyhaven_vale::content()).unwrap();
    zone.create_character(
        1,
        ClassChoice {
            class: PlayerClass::Warden,
            sex: Sex::Female,
        },
    )
    .unwrap();
    // Setup only: the walk from the hub is covered by `vale-wolf-hunt`.
    let mut state = zone.snapshot().unwrap();
    state.players[0].position = mmorpg_core::physics::from_units(START);
    // The courtyard lesson is exercised in the apprenticeship tests.
    state.players[0].quests.taught.insert(ids::HEROIC_STRIKE);
    // The farm was discovered before (#916): only combat counts here.
    state.players[0].discoveries = zone.content().discoveries().iter().copied().collect();
    let zone = ZoneSimulation::from_snapshot(state, Arc::clone(zone.content())).unwrap();
    let mut script = Script {
        zone,
        sequence: 0,
        walking: false,
        facing: 0,
        target: None,
    };
    let drop;
    let mut claimed_gear = None;
    let mut ticks = 0;
    loop {
        script.zone.advance_tick().unwrap();
        ticks += 1;
        assert!(
            ticks < MAX_TICKS,
            "no level-2 drop within {MAX_TICKS} ticks"
        );
        let view = script.zone.snapshot_for_player(1).unwrap();
        assert!(!view.viewer.dead, "the Warden died at tick {}", view.tick);
        if view.viewer.level >= 2
            && let Some(item) = claimed_gear
            && let Some(slot) = bag_slot(&view, item)
        {
            drop = (slot, item);
            break;
        }
        if let Some(loot) = view.loot {
            // Only a marauder's gear counts as the drop to equip.
            if let Some(stack) = loot.rewards.item
                && item_template(stack.item()).is_some_and(|item| item.slot.is_some())
            {
                claimed_gear = Some(stack.item());
            }
            script.send(ZoneCommand::Loot(loot.claim));
            script.send(arena::let_go());
            continue;
        }
        let me = view.entities[0].position;
        let target = view
            .entities
            .iter()
            .find(|unit| Some(unit.entity()) == script.target);
        // A living target that is not fighting back gives way to the nearest attacker.
        if let Some(unit) = target
            && !unit.flags.dead
            && !unit.flags.targets_viewer
            && let Some(attacker) = view
                .entities
                .iter()
                .filter(|other| other.flags.targets_viewer && !other.flags.dead)
                .min_by_key(|other| {
                    let [dx, _, dz] =
                        [0, 1, 2].map(|axis| i64::from(other.position[axis] - me[axis]));
                    (dx * dx + dz * dz, other.id)
                })
        {
            script.target = Some(attacker.entity());
            continue;
        }
        // A living target is fought in melee; an owned corpse is walked up to
        // until its loot sheet is projected and claimed above.
        if let Some(unit) = target.filter(|unit| !unit.flags.dead || unit.flags.lootable) {
            // Field Marauders are pulled from the field's east corner, away from the
            // middle of the group, which would join all at once.
            const CORNER: [i32; 3] = [9_300, 90, 5_400];
            let away = i64::from(CORNER[0] - me[0]).pow(2) + i64::from(CORNER[2] - me[2]).pow(2);
            let goal = if unit.appearance == FIELD_MARAUDER
                && !unit.flags.targets_viewer
                && away > 250_i64.pow(2)
                && me[2] < CORNER[2]
            {
                CORNER
            } else {
                unit.position
            };
            script.approach(me, goal);
            // In reach, strike at it (#517) and spend rage on Heroic Strike.
            let (dx, dz) = (unit.position[0] - me[0], unit.position[2] - me[2]);
            let reach = i64::from(mmorpg_core::unit::PLAYER_REACH_UNITS);
            if !unit.flags.dead && i64::from(dx).pow(2) + i64::from(dz).pow(2) <= reach.pow(2) {
                let rage = view.viewer.resource.map_or(0, |rage| rage.value);
                let input = if rage >= HEROIC_STRIKE_COST {
                    FightInput::Ability(HEROIC_STRIKE)
                } else {
                    FightInput::Basic
                };
                let aim = FightAim::between(me, unit.position).unwrap_or_default();
                script.send(ZoneCommand::Fight { input, aim });
            }
            continue;
        }
        script.approach(me, me);
        // Answer an attacker first; otherwise rest to full health, then pull
        // the nearest grain rat until level 2 and the nearest Field Marauder,
        // whose drops include gear, after that.
        let attacked = view.entities.iter().any(|unit| unit.flags.targets_viewer);
        if !attacked && view.viewer.health < view.viewer.max_health {
            continue;
        }
        let prey = if view.viewer.level < 2 {
            GRAIN_RAT
        } else {
            FIELD_MARAUDER
        };
        let next = view
            .entities
            .iter()
            .filter(|unit| {
                unit.kind == EntityKind::Creature && !unit.flags.dead && unit.flags.attackable
            })
            .filter(|unit| {
                unit.flags.targets_viewer
                    || (unit.appearance == prey
                        && (prey != GRAIN_RAT || unit.position[2] < RAT_LINE_Z))
            })
            .min_by_key(|unit| {
                let [dx, _, dz] = [0, 1, 2].map(|axis| i64::from(unit.position[axis] - me[axis]));
                // Marauders: the one with the fewest others close enough to assist it, since
                // pulling into the group brings three or four at once.
                let crowd = view
                    .entities
                    .iter()
                    .filter(|other| {
                        prey == FIELD_MARAUDER
                            && other.id != unit.id
                            && other.appearance == FIELD_MARAUDER
                            && !other.flags.dead
                            && [0, 2]
                                .map(|axis| {
                                    i64::from(other.position[axis] - unit.position[axis]).pow(2)
                                })
                                .iter()
                                .sum::<i64>()
                                <= i64::from(mmorpg_core::ASSIST_RADIUS_UNITS + 200).pow(2)
                    })
                    .count();
                (
                    !unit.flags.targets_viewer,
                    crowd,
                    dx * dx + dz * dz,
                    unit.id,
                )
            });
        if let Some(unit) = next {
            script.target = Some(unit.entity());
        }
    }

    let (bag_slot, item) = drop;
    let before = script.zone.snapshot_for_player(1).unwrap();
    let worn = script.zone.snapshot().unwrap().players[0].equipment;
    script.send(ZoneCommand::EquipItem { bag_slot });
    script.zone.advance_tick().unwrap();
    let after = script.zone.snapshot_for_player(1).unwrap();
    let slot = usize::from(item_template(item).unwrap().slot.unwrap().index());
    let equipment = after.equipment.expect("equipping sends the sheet");
    assert_eq!(equipment.slots()[slot], Some(item));
    // What the drop replaced, a starter weapon or nothing, takes its place in the bag.
    assert_eq!(
        after.inventory.as_ref().unwrap().slots()[usize::from(bag_slot)].map(|stack| stack.item()),
        worn.slots()[slot]
    );
    assert!(after.viewer.level >= 2);
    assert!(
        after.viewer.max_health > before.viewer.max_health
            || after.viewer.damage != before.viewer.damage,
        "the equipped drop changes health or damage"
    );
}
