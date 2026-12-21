//! The durable cosmetic appearance (#1371): only a session's own command edits its player's look,
//! the edit changes no authoritative number, it survives the canonical snapshot and the durable
//! record, and the projection lists the visible classed players' public looks from the records it
//! already built.

use std::sync::Arc;

use mmorpg_core::{
    Age, Appearance, AppearanceView, CharacterId, ClassChoice, Face, FaceControl, FaceDetail,
    HairColour, HairStyle, Iris, Physique, PhysiqueParam, PlayerClass, Sex, ZoneCommand, ZoneId,
    ZoneSimulation,
};
use mmorpg_greyhaven::greyhaven_vale;

fn zone() -> ZoneSimulation {
    ZoneSimulation::with_content(ZoneId::new(1), greyhaven_vale::content()).unwrap()
}

fn choose(zone: &mut ZoneSimulation, player: u32, sex: Sex) {
    zone.create_character(
        player,
        ClassChoice {
            class: PlayerClass::Ranger,
            sex,
        },
    )
    .unwrap();
}

fn look() -> Appearance {
    Appearance {
        physique: Physique::NEUTRAL
            .with(PhysiqueParam::GluteFullness, 9_000)
            .unwrap()
            .with(PhysiqueParam::Frame, 10_000)
            .unwrap(),
        hair: HairStyle::Buzzed,
        hair_colour: HairColour::Black,
        face: Face::from_codes([1, 2, 1, 2]).unwrap(),
        facial_hair: mmorpg_core::FacialHair::Goatee,
        facial_hair_colour: Some(HairColour::Grey),
        // A deep skin, hazel eyes, an old, freckled face with full cheeks (#1372).
        skin_tone: 240,
        detail: FaceDetail {
            controls: {
                let mut controls = FaceDetail::DEFAULT.controls;
                controls[FaceControl::CheekFullness as usize] = 230;
                controls[FaceControl::NoseLength as usize] = 20;
                controls
            },
            iris: Iris::Hazel,
            age: Age::Old,
            marks: [180, 0, 0, 0, 0, 0],
        },
    }
}

#[test]
fn a_look_edit_is_the_senders_own_and_changes_no_gameplay() {
    let mut zone = zone();
    choose(&mut zone, 1, Sex::Female);
    choose(&mut zone, 2, Sex::Male);
    let before = zone.project_for_player(1).unwrap().snapshot;
    let other = zone.player_appearance(2);

    zone.apply_command(1, 1, ZoneCommand::CustomizeAppearance(look()))
        .unwrap();
    assert_eq!(
        zone.player_appearance(1),
        Some(look().cosmetic()),
        "retired physique values are held neutral"
    );
    assert_eq!(zone.player_appearance(2), other, "nobody else's look moves");

    let after = zone.project_for_player(1).unwrap().snapshot;
    assert_eq!(
        (
            after.viewer.max_health,
            after.viewer.health,
            after.viewer.damage
        ),
        (
            before.viewer.max_health,
            before.viewer.health,
            before.viewer.damage
        ),
        "health and damage are untouched"
    );
    assert_eq!(
        after.entities[0].position, before.entities[0].position,
        "the body stands where it stood"
    );

    // A stale sequence fails closed and changes nothing.
    let bald = Appearance {
        hair: HairStyle::Bald,
        ..look()
    };
    assert!(
        zone.apply_command(1, 1, ZoneCommand::CustomizeAppearance(bald))
            .is_err()
    );
    assert_eq!(zone.player_appearance(1), Some(look().cosmetic()));
}

#[test]
fn a_look_survives_the_canonical_snapshot_and_the_record() {
    let mut zone = zone();
    choose(&mut zone, 1, Sex::Female);
    zone.customize_appearance(1, look()).unwrap();
    let restored =
        ZoneSimulation::from_snapshot(zone.snapshot().unwrap(), Arc::clone(zone.content()))
            .unwrap();
    assert_eq!(restored.player_appearance(1), Some(look().cosmetic()));
    let record = zone
        .capture_character(1, CharacterId::new("look").unwrap())
        .unwrap();
    let mut admitted = self::zone();
    admitted.admit_character(5, &record).unwrap();
    assert_eq!(admitted.player_appearance(5), Some(look().cosmetic()));
}

#[test]
fn the_projection_lists_the_visible_classed_players_looks() {
    let mut zone = zone();
    choose(&mut zone, 1, Sex::Female);
    choose(&mut zone, 2, Sex::Male);
    zone.add_player(3).unwrap();
    zone.customize_appearance(2, look()).unwrap();
    let projection = zone.project_for_player(1).unwrap();
    let looks = &projection.snapshot.looks;
    assert_eq!(
        looks.iter().map(|look| look.player).collect::<Vec<_>>(),
        vec![1, 2],
        "the viewer and the other classed player, in ID order; the unclassed one has no body yet"
    );
    assert_eq!(looks[0].look, AppearanceView::DEFAULT);
    assert_eq!(looks[1].look, look().view());
    assert_eq!(projection.work.looks_listed, 2);
    assert!(projection.work.looks_listed <= projection.work.entity_records_built);
}

/// The face detail (#1372) travels for the viewer and its nearest players only: every look
/// keeps its skin tone, the others' detail is the default.
#[test]
fn only_the_nearest_looks_carry_their_face_detail() {
    let mut zone = zone();
    let players = u32::try_from(mmorpg_core::MAX_FACE_DETAILS).unwrap() + 3;
    for player in 1..=players {
        choose(&mut zone, player, Sex::Male);
        zone.customize_appearance(player, look()).unwrap();
    }
    let projection = zone.project_for_player(1).unwrap();
    let snapshot = &projection.snapshot;
    let looks = &snapshot.looks;
    assert_eq!(looks.len(), usize::try_from(players).unwrap());
    let detailed = looks
        .iter()
        .filter(|view| view.look.detail == look().detail)
        .count();
    assert_eq!(detailed, mmorpg_core::MAX_FACE_DETAILS);
    assert!(looks.iter().all(|view| view.look.skin_tone == 240));
    let viewer = looks.iter().find(|view| view.player == 1).unwrap();
    assert_eq!(viewer.look.detail, look().detail, "the viewer's own always");
    // The detailed ones lead the entities' priority order.
    let nearest: Vec<u32> = snapshot
        .entities
        .iter()
        .filter(|entity| entity.kind == mmorpg_core::EntityKind::Player)
        .take(mmorpg_core::MAX_FACE_DETAILS)
        .map(|entity| entity.id)
        .collect();
    for view in looks {
        assert_eq!(
            view.look.detail == look().detail,
            nearest.contains(&view.player),
            "player {}",
            view.player
        );
    }
}
