//! Acceptance for #72: native action-bar slot 1 uses the slot's projected
//! ability, and the shared HUD model (`mmorpg-client-model`, #543) shows the
//! spent rage from the next received projection.
use mmorpg_client::controls::{ControlAction, NativeControls};
use mmorpg_client_model::hud::CombatHud;
use mmorpg_core::ability::ids;
use mmorpg_core::{ZoneCommand, ZoneId, ZoneSimulation, ZoneSnapshot};
use mmorpg_greyhaven::greyhaven_vale;
use std::sync::Arc;
use winit::keyboard::KeyCode;

/// What a client receives for `snapshot`: one trip through the wire codec, as a host packs it.
fn received(snapshot: &ZoneSnapshot) -> ZoneSnapshot {
    let packed = mmorpg_protocol::pack_snapshot(snapshot).expect("a host packs it");
    mmorpg_protocol::decode_snapshot(&packed.payload).expect("fixture decodes")
}

/// The second row (#294): Shift+Digit binds slots 11–20, and Digit alone stays on the first row.
#[test]
fn shift_number_keys_use_the_second_action_bar_row() {
    let shift = input_bindings_core::Modifiers {
        shift: true,
        ..Default::default()
    };
    let mut controls = NativeControls::new();
    controls.set_weapon_drawn(true);
    assert_eq!(
        controls.key_down_with_modifiers(KeyCode::Digit1, false, shift.clone()),
        [ControlAction::AbilitySlot(11)]
    );
    controls.key_up(KeyCode::Digit1);
    assert_eq!(
        controls.key_down_with_modifiers(KeyCode::Digit0, false, shift),
        [ControlAction::AbilitySlot(20)]
    );
    controls.key_up(KeyCode::Digit0);
    assert_eq!(
        controls.key_down(KeyCode::Digit1, false),
        [ControlAction::AbilitySlot(1)],
        "without Shift the digit stays on the first row"
    );
    controls.key_up(KeyCode::Digit1);
    assert_eq!(
        controls.key_down(KeyCode::ShiftLeft, false),
        [],
        "Shift itself no longer rolls"
    );
    assert_eq!(
        controls.key_down(KeyCode::KeyF, false),
        [ControlAction::Roll]
    );
}

#[test]
fn native_warden_slot_one_spends_rage_on_the_first_of_four_slots() {
    let content = greyhaven_vale::content();
    let mut zone = ZoneSimulation::with_content(ZoneId::new(1), Arc::clone(&content)).unwrap();
    let choice = mmorpg_core::ClassChoice {
        class: mmorpg_core::PlayerClass::Warden,
        sex: mmorpg_core::Sex::Male,
    };
    zone.create_character(1, choice).unwrap();
    zone.advance_tick().unwrap();
    // The Warden has earned rage.
    let mut state = zone.snapshot().unwrap();
    state.players[0].combat.abilities.resource = 40;
    let mut zone = ZoneSimulation::from_snapshot(state, content).unwrap();
    let before = received(&zone.snapshot_for_player(1).unwrap());
    let mut controls = NativeControls::new();
    // Hands-free exploration keeps the action bar quiet until the weapon is drawn (#802).
    assert_eq!(controls.key_down(KeyCode::Digit1, false), []);
    controls.key_up(KeyCode::Digit1);
    controls.set_weapon_drawn(true);
    let actions = controls.key_down(KeyCode::Digit1, false);
    assert_eq!(actions, [ControlAction::AbilitySlot(1)]);
    let ControlAction::AbilitySlot(slot) = actions[0] else {
        unreachable!()
    };
    let ability = CombatHud::from_projection(&before).slots[usize::from(slot - 1)].ability;
    assert_eq!(ability, ids::SHIELD_BASH.get());
    let input = mmorpg_core::FightInput::Ability(slot - 1);
    let aim = mmorpg_core::FightAim {
        yaw: 16_384,
        pitch: 0,
    };
    zone.apply_command(1, 2, ZoneCommand::Fight { input, aim })
        .unwrap();
    zone.advance_tick().unwrap();
    let after = received(&zone.snapshot_for_player(1).unwrap());
    assert!(after.viewer.resource.unwrap().value < before.viewer.resource.unwrap().value);
    let hud = CombatHud::from_projection(&after);
    let slots: Vec<_> = hud.slots.iter().map(|slot| slot.ability).collect();
    // The Warden's four slots; no global cooldown runs over them (Atlas 5.2.i1896).
    let keys = [
        ids::SHIELD_BASH,
        ids::HEROIC_STRIKE,
        ids::HEROIC_LEAP,
        ids::RALLYING_CRY,
    ];
    assert_eq!(slots, keys.map(mmorpg_core::AbilityId::get));
    assert!(hud.slots.iter().all(|slot| slot.cooldown.is_none()));
}
