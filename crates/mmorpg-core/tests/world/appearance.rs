//! The durable cosmetic appearance (#1371): only a session's own command edits its player's look,
//! the edit changes no authoritative number, it survives the canonical snapshot and the durable
//! record, and the projection lists the visible classed players' public looks from the records it
//! already built.

use std::sync::Arc;

use mmorpg_core::{
    Appearance, AppearanceView, CharacterId, ClassChoice, Face, HairColour, HairStyle, Physique,
    PhysiqueParam, PlayerClass, Sex, ZoneCommand, ZoneId, ZoneSimulation, greyhaven_vale,
};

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
