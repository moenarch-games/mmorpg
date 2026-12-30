//! A page hands the presentation its unit art piece by piece (#1470): until a unit's files are
//! there it is not drawn (no model stands in), the files are asked for, and nothing reads one
//! before it was handed over. `bundled::withhold` makes this thread such a page: reading a
//! withheld file panics here as it does there.
use mmorpg_client::{bundled, camera::OrbitCamera, presentation::Presentation, world::WorldScene};
use mmorpg_core::{EntityRef, PlayerClass, Sex, ZoneCommand, ZoneId, ZoneSimulation};
use mmorpg_greyhaven::greyhaven_vale;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

/// The ids of a frame's draws, sorted: what is drawn, whatever the frame's animation time.
fn drawn(presentation: &mut Presentation, world: &WorldScene, now: Instant) -> Vec<String> {
    let view = presentation.camera_view(&mut OrbitCamera::default(), world, now);
    let mut ids: Vec<String> = presentation
        .frame(world, now, view)
        .draws
        .into_iter()
        .map(|draw| draw.id.to_string())
        .collect();
    ids.sort();
    ids
}

#[test]
fn units_are_drawn_once_their_art_is_handed_over_and_not_before() {
    let content = greyhaven_vale::content();
    let scenery = mmorpg_scenery::greyhaven_vale_scenery();
    let world = WorldScene::new(&scenery);
    let mut zone = ZoneSimulation::with_content(ZoneId::new(1), Arc::clone(&content)).unwrap();
    zone.add_player(1).unwrap();
    // A classed woman: her own body, garments and hair, beside the Outpost's residents.
    zone.apply_command(
        1,
        1,
        ZoneCommand::ChooseClass {
            class: PlayerClass::Warden.code(),
            sex: Sex::Female.code(),
        },
    )
    .unwrap();
    zone.advance_tick().unwrap();
    let snapshot = zone.snapshot_for_player(1).unwrap();
    let start = Instant::now();
    let at = |frame: u32| start + Duration::from_millis(100) * frame;

    bundled::withhold(true);
    let mut streamed = Presentation::new(1, scenery.clone(), Arc::clone(&content), start).unwrap();
    streamed.push(snapshot.clone(), start).unwrap();
    // Nothing is handed over: no unit is drawn, none has a stand-in, and their art is asked for.
    let first = drawn(&mut streamed, &world, at(1));
    // (The Outpost's training dummies and barrels have no imported art: they are drawn.)
    let early: std::collections::BTreeSet<String> = streamed
        .picked_draws()
        .iter()
        .filter(|(entity, _)| matches!(entity, EntityRef::Player(_) | EntityRef::Npc(_)))
        .map(|(entity, _)| format!("{entity:?}"))
        .collect();
    assert!(
        early.is_empty(),
        "no figure is drawn before its art: {early:?}"
    );
    assert!(
        streamed.viewer_awaits_art(),
        "the viewer's own figure is waited for"
    );
    assert!(streamed.pending_art() > 0, "art is still to come");
    // The page fetches what was asked for; each frame takes up what arrived and asks on.
    let mut frame = 1;
    loop {
        let handed = bundled::hand_over_asked();
        frame += 1;
        let _ = drawn(&mut streamed, &world, at(frame));
        if handed == 0 && streamed.pending_art() == 0 {
            break;
        }
        assert!(
            frame < 200,
            "the art never settles: {} pieces wait",
            streamed.pending_art()
        );
    }
    // Walk-in buildings decode a part or two a frame between them, and one asks for its files only
    // once an earlier one is done.
    for _ in 0..40 {
        bundled::hand_over_asked();
        frame += 1;
        let _ = drawn(&mut streamed, &world, at(frame));
    }
    let settled = drawn(&mut streamed, &world, at(frame + 1));
    assert!(!streamed.viewer_awaits_art());
    bundled::withhold(false);

    // With everything handed over it draws what a build that holds its files draws.
    let mut held = Presentation::new(1, scenery, content, start).unwrap();
    held.push(snapshot, start).unwrap();
    let _ = drawn(&mut held, &world, at(frame));
    let expected = drawn(&mut held, &world, at(frame + 1));
    assert_ne!(first, expected, "the units were missing at first");
    assert_eq!(settled, expected);
}

#[test]
fn the_page_can_build_the_world_and_request_a_single_coarse_level() {
    mmorpg_greyhaven::install();
    use mmorpg_client::{ground, nature};
    use mmorpg_presentation::ground::Layer;

    bundled::withhold(true);
    let scenery = mmorpg_scenery::greyhaven_vale_scenery();
    let _world = WorldScene::new(&scenery);
    assert_eq!(
        bundled::hand_over_asked(),
        0,
        "building the world reads placement metadata only"
    );
    let lods = nature::lods()
        .into_iter()
        .find(|lod| lod.levels.len() > 1 && lod.entry.starts_with("greyhaven.nature"))
        .expect("a multi-level nature entry");
    let entry = nature::entries()
        .iter()
        .position(|&name| name == lods.entry)
        .unwrap();
    let coarse = lods.levels.len() - 1;
    let mut decoder = nature::Decoder::default();
    assert!(decoder.level(entry, coarse).is_none());
    assert!(bundled::hand_over_asked() > 0);
    assert!(!decoder.level(entry, coarse).unwrap().is_empty());
    assert!(
        decoder.level(entry, 0).is_none(),
        "the coarse closure never fetched the detailed mesh"
    );
    assert!(ground::layer(Layer::Grass).is_none());
    assert!(bundled::hand_over_asked() > 0);
    assert!(!decoder.level(entry, 0).unwrap().is_empty());
    assert!(ground::layer(Layer::Grass).is_some());
    assert!(
        ground::layer(Layer::Rock).is_none(),
        "one ground material never requires the rest of the terrain bundle"
    );
    bundled::withhold(false);
}
