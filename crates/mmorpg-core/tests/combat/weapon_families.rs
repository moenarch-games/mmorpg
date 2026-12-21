//! Weapon-family movesets (#914): swapping a Warden's sword for the Militia Spear changes what
//! its basic strike reaches, how wide it sweeps and when it lands, deterministically; and a
//! class may only equip the families it wields.
use crate::support;

use std::sync::Arc;

use mmorpg_core::{
    CreatureBehaviour, CreatureId, CreatureTemplate, EntityRef, ErrorCode, FamilyMelee,
    GreatWeapon, INVENTORY_SLOTS, Inventory, ItemId, ItemStack, WeaponFamily, ZoneAreas,
    ZoneCommand, ZoneContent, ZoneEvent, ZoneId, ZoneSimulation,
};
use support::arena::{self, GRAVEYARD, WOLF};

const SOUTH: u16 = 32_768;
const MILITIA_SPEAR: ItemId = ItemId::new(23);
/// The empty bag slot the spear is put in.
const SPEAR_SLOT: u8 = 2;
const CREATURE: EntityRef = EntityRef::Creature(CreatureId::new(1));

/// A sturdy neutral creature at `position` (the player spawns at the origin), broadside to the
/// player and its head away from the line ahead (#1539): its torso is the near body.
fn content(position: [i32; 2]) -> Arc<ZoneContent> {
    let template = CreatureTemplate {
        behaviour: CreatureBehaviour::Neutral,
        ..arena::wolf(50_000, [1, 1])
    };
    Arc::new(
        ZoneContent::new(
            arena::ground(),
            ZoneAreas::default(),
            vec![template],
            vec![mmorpg_core::CreatureSpawn {
                facing: 49_152,
                ..arena::spawn(1, WOLF, position)
            }],
            Vec::new(),
            GRAVEYARD,
        )
        .unwrap()
        .with_creature_abilities(Default::default())
        .unwrap(),
    )
}

/// What one standing strike did: its family, its wind-up, the recovery it started and
/// whether its contact covered the creature.
#[derive(Debug, Eq, PartialEq)]
struct Outcome {
    family: WeaponFamily,
    contact: u16,
    recovery: u16,
    reached: bool,
}

/// A player of `class` facing south with the Militia Spear in its bag, equipping it first when
/// `spear`; the refusal the equip met, if any, and one standing strike's outcome.
fn strike(class: u8, creature: [i32; 2], spear: bool) -> (Option<ErrorCode>, Outcome) {
    strike_with(class, creature, spear.then_some(MILITIA_SPEAR))
}

/// [`strike`] with `weapon` put in the bag and equipped first, if any.
fn strike_with(
    class: u8,
    creature: [i32; 2],
    weapon: Option<ItemId>,
) -> (Option<ErrorCode>, Outcome) {
    let content = content(creature);
    let mut zone = ZoneSimulation::with_content(ZoneId::new(9), Arc::clone(&content)).unwrap();
    zone.add_player(1).unwrap();
    let mut sequence = 0;
    let mut send = |zone: &mut ZoneSimulation, command| {
        sequence += 1;
        zone.apply_command(1, sequence, command).unwrap();
    };
    send(&mut zone, ZoneCommand::ChooseClass { class, sex: 0 });
    send(&mut zone, arena::stand(SOUTH));
    zone.advance_tick().unwrap();
    let mut state = zone.snapshot().unwrap();
    let mut slots = *state.players[0].inventory.slots();
    assert_eq!(slots[usize::from(SPEAR_SLOT)], None);
    slots[usize::from(SPEAR_SLOT)] =
        Some(ItemStack::new(weapon.unwrap_or(MILITIA_SPEAR), 1).unwrap());
    assert_eq!(slots.len(), INVENTORY_SLOTS);
    state.players[0].inventory = Inventory::from_slots(slots);
    let mut zone = ZoneSimulation::from_snapshot(state, content).unwrap();
    let mut refusal = None;
    if weapon.is_some() {
        send(
            &mut zone,
            ZoneCommand::EquipItem {
                bag_slot: SPEAR_SLOT,
            },
        );
        zone.advance_tick().unwrap();
        refusal =
            zone.snapshot_for_player(1)
                .unwrap()
                .events
                .iter()
                .find_map(|event| match *event {
                    ZoneEvent::Error { code, .. } => Some(code),
                    _ => None,
                });
    }
    send(
        &mut zone,
        ZoneCommand::Swing {
            facing: SOUTH,
            aim: None,
        },
    );
    let mut began = None;
    for _ in 0..120 {
        zone.advance_tick().unwrap();
        for event in zone.snapshot_for_player(1).unwrap().events {
            match event {
                ZoneEvent::StrikeBegan {
                    family, contact, ..
                } => began = Some((family, contact)),
                ZoneEvent::AttackPerformed {
                    source: EntityRef::Player(1),
                    target,
                } => {
                    let (family, contact) = began.expect("the strike began before its contact");
                    let recovery = FamilyMelee::of(family).chain[0].interval_ticks;
                    return (
                        refusal,
                        Outcome {
                            family,
                            contact,
                            recovery,
                            reached: target == Some(CREATURE),
                        },
                    );
                }
                _ => {}
            }
        }
    }
    panic!("the strike never reached its contact");
}

#[test]
fn a_warden_swapping_sword_for_spear_changes_reach_arc_and_timing() {
    mmorpg_greyhaven::install();
    // 2 m straight ahead: beyond the sword's 1.55 m, inside the spear's 2.33 m thrust (#1249).
    let ahead = [0, -200];
    // 1.25 m away, 0.75 m to the right of the facing: inside the sword chop's slash, outside the
    // spear's straight thrust (#1315).
    let aside = [-75, -100];
    let (refusal, sword_far) = strike(0, ahead, false);
    assert_eq!(refusal, None);
    let (refusal, spear_far) = strike(0, ahead, true);
    assert_eq!(refusal, None, "the Warden wields spears");
    assert_eq!(sword_far.family, WeaponFamily::Sword);
    assert_eq!(spear_far.family, WeaponFamily::Spear);
    assert!(!sword_far.reached && spear_far.reached, "reach");

    let (_, sword_aside) = strike(0, aside, false);
    let (_, spear_aside) = strike(0, aside, true);
    assert!(sword_aside.reached && !spear_aside.reached, "arc");

    // The spear's thrust winds up longer and commits to a longer recovery.
    assert!(
        spear_far.contact > sword_far.contact,
        "{spear_far:?} {sword_far:?}"
    );
    assert!(spear_far.recovery > sword_far.recovery);

    // Replaying the same inputs gives the same outcomes.
    assert_eq!(strike(0, ahead, true), (None, spear_far));
    assert_eq!(strike(0, aside, false), (None, sword_aside));
}

#[test]
fn a_class_may_only_equip_the_weapon_families_it_wields() {
    mmorpg_greyhaven::install();
    // The Arcanist (2) wields no spear: the equip is refused and it keeps its staff strikes.
    let (refusal, outcome) = strike(2, [0, -300], true);
    assert_eq!(refusal, Some(ErrorCode::NotEquippable));
    assert_eq!(outcome.family, WeaponFamily::Staff);
    // The Ranger (1) does.
    let (refusal, outcome) = strike(1, [0, -300], true);
    assert_eq!(refusal, None);
    assert_eq!(outcome.family, WeaponFamily::Spear);
}

#[test]
fn a_warden_with_a_great_weapon_strikes_later_and_further_than_with_a_mace() {
    mmorpg_greyhaven::install();
    // 1.6 m straight ahead (its torso 1.4 m, #1539): beyond the mace's reach, inside the great
    // weapon's (#1249);
    // the maul, drawn 0.4 m shorter than the greatsword, reaches as its own head does (#1378).
    let ahead = [0, -160];
    let brute_breaker = Some(ItemId::new(12));
    let (_, mace) = strike_with(0, ahead, brute_breaker);
    assert_eq!(mace.family, WeaponFamily::Mace);
    assert!(!mace.reached, "the mace's reach");
    for great in <GreatWeapon as strum::VariantArray>::VARIANTS {
        let (refusal, heavy) = strike_with(0, ahead, Some(great.item()));
        assert_eq!(refusal, None, "the Warden wields {great:?}");
        assert_eq!(heavy.family, WeaponFamily::TwoHanded);
        assert_eq!(
            heavy.reached,
            *great != GreatWeapon::Maul,
            "{great:?} reach"
        );
        assert!(heavy.contact > mace.contact && heavy.recovery > mace.recovery);
    }
    let (_, maul) = strike_with(0, [0, -130], Some(GreatWeapon::Maul.item()));
    assert!(maul.reached, "the maul at 1.3 m");
    // No other class wields one: the Cleric (5) keeps its mace strikes.
    let (refusal, outcome) = strike_with(5, ahead, Some(GreatWeapon::Maul.item()));
    assert_eq!(refusal, Some(ErrorCode::NotEquippable));
    assert_eq!(outcome.family, WeaponFamily::Mace);
}
