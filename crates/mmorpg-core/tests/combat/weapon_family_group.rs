//! The same Greyhaven group fight with a sword and with a spear (#914): a level 4 Warden pulls
//! the Eastwater Fen wolf pack (three Timber Wolves) and holds its basic strike at the nearest
//! wolf, once with its own sword and once after equipping the Militia Spear, stepping in while
//! the wolf stands beyond its weapon's reach. The spear's thrust reaches the closing pack first,
//! the sword once its wielder steps in (#1249: each strike reaches as far as its weapon does);
//! then the pack crowds in to its own bite (1.44 m, #1307), where both catch more than one wolf
//! at a time (the narrow wolves of #1692 often stand in line). Which far or off-axis units
//! each family can reach is `weapon_families.rs`. The fight replays identically.
use crate::support;

use std::sync::Arc;

use mmorpg_core::{
    CreatureId, EntityRef, Inventory, ItemId, ItemStack, WeaponFamily, ZoneCommand, ZoneEvent,
    ZoneId, ZoneSimulation,
};
use mmorpg_greyhaven::greyhaven_vale::{self, fen_pack};
use support::{arena, classes};

const PLAYER: u32 = 1;
const WARDEN: u8 = 0;
const MILITIA_SPEAR: ItemId = ItemId::new(23);
/// An empty bag slot for the spear.
const SPEAR_SLOT: u8 = 2;
/// North of the lead wolf, 3 m from it, inside its pull.
const START: [i32; 2] = [16_000, 10_300];
const PACK: [CreatureId; 3] = [fen_pack::LEAD, fen_pack::FOLLOWER, fen_pack::FLANKER];
/// How long the scripted fight runs: long enough for the joint-limited spear thrusts (#1638),
/// 11–24 cm shorter, to see two wolves off as well.
const FIGHT_TICKS: u64 = 800;

/// What one fight produced, all read from the player's own projection.
#[derive(Clone, Debug, PartialEq)]
struct Fight {
    family: Option<WeaponFamily>,
    /// Basic strikes begun.
    strikes: u32,
    /// Strike contacts that struck at least one wolf, and those that struck two or more.
    connected: u32,
    multi: u32,
    /// The tick of the first hit.
    first_hit: Option<u64>,
    /// Damage dealt and taken; wolves killed.
    dealt: u32,
    taken: u32,
    kills: u32,
    end: mmorpg_core::CanonicalZoneSnapshot,
}

/// A level 4 Warden at [`START`] with the Militia Spear in its bag.
fn warden() -> ZoneSimulation {
    let content = support::instant(&greyhaven_vale::content());
    let mut zone = ZoneSimulation::with_content(ZoneId::new(9), Arc::clone(&content)).unwrap();
    zone.add_player(PLAYER).unwrap();
    zone.apply_command(
        PLAYER,
        1,
        ZoneCommand::ChooseClass {
            class: WARDEN,
            sex: 0,
        },
    )
    .unwrap();
    zone.advance_tick().unwrap();
    let zone = classes::at_level(zone, PLAYER, 4);
    let mut state = zone.snapshot().unwrap();
    let ground = greyhaven_vale::terrain().height_at(START[0], START[1]);
    let player = &mut state.players[0];
    player.position = [START[0] as f32, (ground + 95) as f32, START[1] as f32];
    player.velocity = [0.0; 3];
    let mut slots = *player.inventory.slots();
    assert_eq!(slots[usize::from(SPEAR_SLOT)], None);
    slots[usize::from(SPEAR_SLOT)] = Some(ItemStack::new(MILITIA_SPEAR, 1).unwrap());
    player.inventory = Inventory::from_slots(slots);
    ZoneSimulation::from_snapshot(state, content).unwrap()
}

/// The nearest living pack wolf in view: its facing from the player and squared distance.
fn nearest(zone: &ZoneSimulation, dead: &[EntityRef]) -> Option<(u16, i64)> {
    PACK.iter()
        .map(|&id| EntityRef::Creature(id))
        .filter(|wolf| !dead.contains(wolf))
        .filter_map(|wolf| arena::aim_at(zone, PLAYER, wolf))
        .min_by_key(|&(_, distance)| distance)
}

/// The scripted fight: optionally equip the spear, then hold the basic strike at the nearest
/// wolf, turning toward it between presses, as a player holding Q and steering would.
fn fight(spear: bool) -> Fight {
    let mut zone = warden();
    let mut sequence = 1;
    let mut send = |zone: &mut ZoneSimulation, command| {
        sequence += 1;
        zone.apply_command(PLAYER, sequence, command).unwrap();
    };
    if spear {
        send(
            &mut zone,
            ZoneCommand::EquipItem {
                bag_slot: SPEAR_SLOT,
            },
        );
        zone.advance_tick().unwrap();
        assert!(
            !zone
                .snapshot_for_player(PLAYER)
                .unwrap()
                .events
                .iter()
                .any(|event| matches!(event, ZoneEvent::Error { .. })),
            "the Warden equips the spear"
        );
    }
    let mut result = Fight {
        family: None,
        strikes: 0,
        connected: 0,
        multi: 0,
        first_hit: None,
        dealt: 0,
        taken: 0,
        kills: 0,
        end: zone.snapshot().unwrap(),
    };
    let mut dead = Vec::new();
    // A press waits for its contact before the next one.
    let mut pressed = false;
    for _ in 0..FIGHT_TICKS {
        if let Some((facing, distance)) = nearest(&zone, &dead) {
            // Beyond the weapon's reach, the Warden steps in first (#1249).
            let reach = i64::from(arena::strike_reach(&zone, PLAYER));
            if distance > reach.pow(2) {
                send(&mut zone, arena::walk(facing));
            } else if pressed {
                send(&mut zone, arena::stand(facing));
            } else {
                send(&mut zone, ZoneCommand::Swing { facing, aim: None });
                pressed = true;
            }
        }
        zone.advance_tick().unwrap();
        // A critical bite staggers the Warden out of its strike, and a press during the lockout
        // is refused (#1627): either way the press is spent, and the next one goes in.
        if zone
            .reaction(EntityRef::Player(PLAYER))
            .is_some_and(|state| state.elapsed == 0 && state.reaction.interrupts())
        {
            pressed = false;
        }
        let view = zone.snapshot_for_player(PLAYER).unwrap();
        if view
            .events
            .iter()
            .any(|event| matches!(event, ZoneEvent::Error { .. }))
        {
            pressed = false;
        }
        let mut struck = 0;
        for event in &view.events {
            match *event {
                ZoneEvent::StrikeBegan {
                    source: EntityRef::Player(PLAYER),
                    family,
                    ..
                } => {
                    result.family = Some(family);
                    result.strikes += 1;
                }
                ZoneEvent::AttackPerformed {
                    source: EntityRef::Player(PLAYER),
                    ..
                } => pressed = false,
                ZoneEvent::DamageDealt {
                    source: EntityRef::Player(PLAYER),
                    amount,
                    ..
                } => {
                    pressed = false;
                    struck += 1;
                    result.dealt += u32::from(amount);
                    result.first_hit.get_or_insert(view.tick);
                }
                ZoneEvent::DamageTaken { amount, .. } => result.taken += u32::from(amount),
                ZoneEvent::Died {
                    entity,
                    killer: Some(EntityRef::Player(PLAYER)),
                } => {
                    result.kills += 1;
                    dead.push(entity);
                }
                _ => {}
            }
        }
        if struck > 0 {
            result.connected += 1;
        }
        if struck > 1 {
            result.multi += 1;
        }
    }
    result.end = zone.snapshot().unwrap();
    result
}

#[test]
fn sword_and_spear_fight_the_fen_pack_differently() {
    let sword = fight(false);
    let spear = fight(true);
    assert_eq!(sword.family, Some(WeaponFamily::Sword));
    assert_eq!(spear.family, Some(WeaponFamily::Spear));
    // The spear reaches the pack where it bites (#1249); the sword's wielder steps in first.
    assert!(
        spear.first_hit < sword.first_hit,
        "{} | {}",
        sword.summary(),
        spear.summary()
    );
    // A wolf bites from its muzzle's reach (1.2 m, #1307, #1539), inside both weapons', so the
    // pack crowds the wielder: both the sword's sweep and the spear's thrust catch more than one
    // wolf at a time, and both see the pack's first wolves off. Since the wolves collide at
    // their 18 cm width instead of a 40 cm post (#1692 slice 6) the pack packs tighter, often
    // one wolf behind another along the thrust, so the spear runs through two muzzles about as
    // often as the sword sweeps two, or more; before, the sweep caught more.
    assert!(
        sword.multi > 0 && spear.multi > 0,
        "{} | {}",
        sword.summary(),
        spear.summary()
    );
    // The sword's arcade cleave (#1802) spreads its blows over the pack and throws wolves along its
    // cuts, so within the same window it finishes fewer than the spear's thrusts do.
    assert!(
        sword.kills >= 1 && spear.kills >= 2,
        "{} | {}",
        sword.summary(),
        spear.summary()
    );
    // Replaying the same inputs gives the same fight.
    assert_eq!(fight(false), sword);
    assert_eq!(fight(true), spear);
}

impl Fight {
    fn summary(&self) -> String {
        format!(
            "strikes {} connected {} multi {} first {:?} dealt {} taken {} kills {}",
            self.strikes,
            self.connected,
            self.multi,
            self.first_hit,
            self.dealt,
            self.taken,
            self.kills
        )
    }
}
