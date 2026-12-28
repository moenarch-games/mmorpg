//! Cosmetic-only appearance (#1370, Atlas 5.1.i1370): body choice, cosmetic morphs and legacy
//! physique values leave every authoritative number alone, and characters saved under the retired
//! stat effect (#633) migrate to the fixed baseline without losing progress or being healed.

use std::sync::Arc;

use mmorpg_core::{
    Appearance, CharacterId, ClassChoice, PHYSIQUE_NEUTRAL, PHYSIQUE_PARAMS, PHYSIQUE_SCALE,
    Physique, PhysiqueParam, PlayerClass, Sex, ZoneCommand, ZoneId, ZoneSimulation,
};
use mmorpg_greyhaven::greyhaven_vale;

const PLAYER: u32 = 7;

/// A level-10 Warden of `sex` carrying `physique` as a snapshot saved before #1370 would, with
/// `health`.
fn veteran(sex: Sex, physique: Physique, health: u32) -> ZoneSimulation {
    let mut zone = ZoneSimulation::with_content(ZoneId::new(1), greyhaven_vale::content()).unwrap();
    zone.create_character(
        PLAYER,
        ClassChoice {
            class: PlayerClass::Warden,
            sex,
        },
    )
    .unwrap();
    let mut state = zone.snapshot().unwrap();
    state.players[0].combat.level = 10;
    state.players[0].combat.experience = 0;
    state.players[0].combat.health = health;
    state.players[0].appearance.physique = physique;
    ZoneSimulation::from_snapshot(state, Arc::clone(zone.content())).unwrap()
}

/// Maximum health and the melee range the zone uses.
fn stats(zone: &ZoneSimulation) -> (u32, [u16; 2]) {
    let viewer = zone.project_for_player(PLAYER).unwrap().snapshot.viewer;
    (viewer.max_health, viewer.damage)
}

fn every(value: u16) -> Physique {
    Physique::from_fixed([value; PHYSIQUE_PARAMS]).unwrap()
}

/// Legacy extremes of every retired slider, and the cosmetic morphs at both limits.
fn appearances() -> Vec<(Sex, Physique)> {
    let mut bust_only = Physique::NEUTRAL;
    for param in PhysiqueParam::COSMETIC {
        bust_only = bust_only.with(param, PHYSIQUE_SCALE).unwrap();
    }
    let mut looks = Vec::new();
    for sex in [Sex::Male, Sex::Female] {
        for physique in [
            Physique::NEUTRAL,
            every(0),
            every(PHYSIQUE_SCALE),
            bust_only,
        ] {
            looks.push((sex, physique));
        }
    }
    looks
}

#[test]
fn body_choice_and_physique_leave_health_damage_movement_and_reach_identical() {
    let mut runs = Vec::new();
    for (sex, physique) in appearances() {
        let mut zone = veteran(sex, physique, 185);
        let before = stats(&zone);
        // The same commands: run, jump, strafe and swing (melee reach and timing).
        let commands = [
            ZoneCommand::Move {
                forward: 1,
                strafe: 0,
                facing: 16_384,
            },
            ZoneCommand::Jump,
            ZoneCommand::Move {
                forward: 1,
                strafe: 1,
                facing: 8_000,
            },
            ZoneCommand::Swing {
                facing: 8_000,
                aim: None,
            },
        ];
        for (sequence, command) in (1..).zip(commands) {
            zone.apply_command(PLAYER, sequence, command).unwrap();
            for _ in 0..10 {
                zone.advance_tick().unwrap();
            }
        }
        let mut state = zone.snapshot().unwrap();
        // Everything but the appearance fields themselves must match.
        state.players[0].appearance.physique = Physique::NEUTRAL;
        state.players[0].combat.abilities.class = None;
        runs.push((sex, physique, before, stats(&zone), state));
    }
    let (_, _, before, after, state) = &runs[0];
    assert_eq!(before.0, 185, "the fixed maximum");
    for (sex, physique, other_before, other_after, other_state) in &runs[1..] {
        assert_eq!(other_before, before, "{sex:?} {physique:?}");
        assert_eq!(other_after, after, "{sex:?} {physique:?}");
        assert_eq!(other_state, state, "{sex:?} {physique:?}");
    }
}

#[test]
fn customization_keeps_only_the_cosmetic_morphs_and_changes_no_stat() {
    let mut zone = veteran(Sex::Female, Physique::NEUTRAL, 185);
    let original = stats(&zone);
    let look = |value| Appearance {
        physique: every(value),
        ..Appearance::default()
    };
    zone.customize_appearance(PLAYER, look(PHYSIQUE_SCALE))
        .unwrap();
    assert_eq!(stats(&zone), original);
    assert_eq!(zone.snapshot().unwrap().players[0].combat.health, 185);
    let kept = zone.player_appearance(PLAYER).unwrap().physique;
    for param in PhysiqueParam::ALL {
        let expected = if param.is_cosmetic() {
            PHYSIQUE_SCALE
        } else {
            PHYSIQUE_NEUTRAL
        };
        assert_eq!(kept.get(param), expected, "{param:?}");
    }
    // A stored record takes the same rule.
    let mut record = zone
        .capture_character(PLAYER, CharacterId::new("offline").unwrap())
        .unwrap();
    record.customize_physique(every(0));
    zone.customize_appearance(PLAYER, look(0)).unwrap();
    assert_eq!(
        record,
        zone.capture_character(PLAYER, CharacterId::new("offline").unwrap())
            .unwrap()
    );
}

#[test]
fn legacy_characters_migrate_without_losing_progress_or_a_free_heal() {
    // Saved under the retired +2 %: 189 of 189. Restored and admitted at the fixed 185 of 185.
    let raised = veteran(Sex::Male, every(PHYSIQUE_SCALE), 189);
    assert_eq!(stats(&raised).0, 185);
    assert_eq!(raised.snapshot().unwrap().players[0].combat.health, 185);
    let mut record = raised
        .capture_character(PLAYER, CharacterId::new("legacy").unwrap())
        .unwrap();
    record.health = 189;
    record.appearance.physique = every(PHYSIQUE_SCALE);
    let mut admitted =
        ZoneSimulation::with_content(ZoneId::new(1), greyhaven_vale::content()).unwrap();
    admitted.admit_character(PLAYER, &record).unwrap();
    let state = admitted.snapshot().unwrap();
    assert_eq!(state.players[0].combat.level, 10, "progress is kept");
    assert_eq!(state.players[0].combat.health, 185, "capped, not refused");
    assert_eq!(
        state.players[0].appearance.physique,
        every(PHYSIQUE_SCALE).cosmetic(),
        "retired values reset to neutral"
    );

    // Saved under the retired −2 % and wounded: 150 of 181 stays 150, never healed.
    record.health = 150;
    record.appearance.physique = every(0);
    let mut lowered =
        ZoneSimulation::with_content(ZoneId::new(1), greyhaven_vale::content()).unwrap();
    lowered.admit_character(PLAYER, &record).unwrap();
    assert_eq!(lowered.snapshot().unwrap().players[0].combat.health, 150);

    // Health past even the retired bound is still refused.
    record.health = 190;
    let mut refused =
        ZoneSimulation::with_content(ZoneId::new(1), greyhaven_vale::content()).unwrap();
    assert!(refused.admit_character(PLAYER, &record).is_err());
}
