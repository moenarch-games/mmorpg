//! Player appearance on the frame actually consumed by the renderer, with real
//! core class selection and the native scene submitted to the GPU. Every class is
//! drawn on the generic body of its body base (the woman's since #1371, Atlas
//! 5.1.i1371), each class in its own
//! starter outfit with its armour plates and props (asset-tooling #379): the
//! Warden's sword and shield (#156), the Ranger's stowed bow and quiver and the
//! Arcanist's crystal staff and tome.
use mmorpg_client::{camera::OrbitCamera, presentation::Presentation};
use mmorpg_core::{ZoneId, ZoneSimulation};
use mmorpg_greyhaven::greyhaven_vale;
use mmorpg_scenery::greyhaven_vale_scenery;
use std::{sync::Arc, time::Instant};

#[test]
fn every_class_and_sex_is_drawn_as_the_ranger_humanoid() {
    let content = greyhaven_vale::content();
    let now = Instant::now();
    let mut scenes = Vec::new();
    for class in 0..3 {
        for sex in 0..2 {
            let mut zone =
                ZoneSimulation::with_content(ZoneId::new(1), Arc::clone(&content)).unwrap();
            let choice = mmorpg_core::ClassChoice {
                class: mmorpg_core::PlayerClass::from_code(class).unwrap(),
                sex: mmorpg_core::Sex::from_code(sex).unwrap(),
            };
            zone.create_character(1, choice).unwrap();
            zone.advance_tick().unwrap();
            let projection = zone.snapshot_for_player(1).unwrap();
            let mut presentation =
                Presentation::new(1, greyhaven_vale_scenery(), Arc::clone(&content), now).unwrap();
            presentation.push(projection, now).unwrap();
            let view = OrbitCamera::default().view(presentation.camera_target(now));
            scenes.push(((class, sex), presentation.unit_draws(now, view)));
        }
    }
    let scene = |class: u8, sex: u8| {
        &scenes
            .iter()
            .find(|(choice, _)| *choice == (class, sex))
            .expect("every choice is drawn")
            .1
    };
    let warden = scene(0, 0);
    let ranger = scene(1, 0);
    let arcanist = scene(2, 0);
    assert!(!ranger.is_empty(), "the player is drawn");
    // The woman is drawn on her own body (#1371); each class wears its own outfit.
    for class in 0..3 {
        assert!(!scene(class, 1).is_empty(), "class {class}'s man is drawn");
        assert_ne!(
            scene(class, 0),
            scene(class, 1),
            "class {class}'s woman is drawn on her own body"
        );
    }
    assert_ne!(warden, ranger, "the Warden and Ranger outfits differ");
    assert_ne!(arcanist, ranger, "the Arcanist and Ranger outfits differ");
    assert_ne!(arcanist, warden, "the Arcanist and Warden outfits differ");
    // Every class carries its two socket items and wears its merged garment library outfit;
    // the residents in view wear theirs too (#1646), so no unit draws Ranger-figure plates.
    for (class, draws) in [0, 1, 2]
        .into_iter()
        .flat_map(|class| [(class, scene(class, 0)), (class, scene(class, 1))])
    {
        assert!(
            draws
                .iter()
                .any(|draw| draw.id.to_string().contains("-item-0-")),
            "class {class}'s first item"
        );
        // Hands hold what is equipped (#1908): only the Warden starts with a shield, whose place
        // is after a second weapon's.
        let shield = draws
            .iter()
            .any(|draw| draw.id.to_string().contains("-item-2-"));
        assert_eq!(shield, class == 0, "class {class}'s shield");
        assert!(
            draws
                .iter()
                .any(|draw| draw.id.to_string().starts_with("unit-player-1-mesh-")),
            "class {class}'s garments"
        );
    }
}
