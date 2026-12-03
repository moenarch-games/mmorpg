use mmorpg_client::{camera::OrbitCamera, presentation::Presentation};
use mmorpg_core::{
    CreatureId, EntityFlags, EntityKind, EntityRef, EntitySnapshot, NpcId, TargetDetail,
    ViewerState, ZoneId, ZoneSnapshot, greyhaven_vale,
};
use mmorpg_scenery::greyhaven_vale_scenery;
use std::{
    f32::consts::TAU,
    time::{Duration, Instant},
};

fn snapshot(tick: u64, position: [i32; 3]) -> ZoneSnapshot {
    facing_snapshot(tick, position, 0)
}

fn facing_snapshot(tick: u64, position: [i32; 3], facing: u16) -> ZoneSnapshot {
    ZoneSnapshot {
        doors: Vec::new(),
        projectiles: Vec::new(),
        debris: Vec::new(),
        loads: Vec::new(),
        pieces: Vec::new(),
        depleted_veins: Vec::new(),
        seals: Vec::new(),
        wards: Vec::new(),
        summoned: Vec::new(),
        traps: Vec::new(),
        raid: None,
        party: None,
        depths_loot: None,
        looks: Vec::new(),
        loot: None,
        zone_id: ZoneId::new(1),
        tick,
        content_revision: greyhaven_vale::content().revision(),
        acknowledged_sequence: 1,
        viewer_id: 1,
        inventory_revision: 1,
        inventory: None,
        equipment: None,
        quests: None,
        viewer: ViewerState {
            experience: 0,
            experience_to_next_level: 100,
            health: 50,
            max_health: 50,
            level: 1,
            breath: mmorpg_core::water::BREATH_MAX_TICKS,
            ..ViewerState::default()
        },
        target_of_target: None,
        target_detail: TargetDetail::default(),
        cooldowns: Vec::new(),
        auras: Vec::new(),
        events: Vec::new(),
        chat: Vec::new(),
        entities: vec![EntitySnapshot {
            kind: EntityKind::Player,
            id: 1,
            appearance: 0,
            position,
            velocity: [21, 0, 0],
            facing,
            level: 1,
            health_percent: 100,
            flags: EntityFlags::default(),
        }],
    }
}

fn presentation(now: Instant) -> Presentation {
    Presentation::new(1, greyhaven_vale_scenery(), greyhaven_vale::content(), now).unwrap()
}

// Samples below move along the Hollow Road (x = 0), where relief is flat.

#[test]
fn interpolation_preserves_large_ticks_holds_on_loss_and_ignores_old_packets() {
    let now = Instant::now();
    let mut presentation = presentation(now);
    presentation
        .push(snapshot(u64::MAX - 4, [0, 50, 0]), now)
        .unwrap();
    presentation
        .push(snapshot(u64::MAX, [0, 50, 400]), now)
        .unwrap();
    assert_eq!(presentation.camera_target(now), [0.0, 0.5, 2.0]);
    assert_eq!(
        presentation.camera_target(now + Duration::from_secs(1)),
        [0.0, 0.5, 4.0]
    );
    assert!(
        !presentation
            .push(snapshot(u64::MAX - 1, [0, 0, -100]), now)
            .unwrap()
    );
    assert_eq!(presentation.camera_target(now), [0.0, 0.5, 2.0]);
}

#[test]
fn camera_target_tracks_the_shared_relief() {
    let now = Instant::now();
    let mut presentation = presentation(now);
    // A meadow south of the outpost, off every road and structure.
    let scenery = greyhaven_vale_scenery();
    let (x, z, relief) = (2_000..11_000)
        .step_by(100)
        .map(|x| (x, 9_000, scenery.height_at(x, 9_000)))
        .find(|(_, _, relief)| *relief != 0)
        .expect("meadows roll");
    presentation
        .push(facing_snapshot(1, [x, 90, z], 16_384), now)
        .unwrap();
    assert_eq!(
        presentation.camera_target(now),
        [
            x as f32 / 100.,
            (90 + relief) as f32 / 100.,
            z as f32 / 100.
        ]
    );
}

#[test]
fn facing_interpolates_along_the_shorter_arc() {
    let now = Instant::now();
    let mut presentation = presentation(now);
    presentation
        .push(facing_snapshot(10, [0, 90, 0], 65_000), now)
        .unwrap();
    presentation
        .push(facing_snapshot(14, [0, 90, 0], 500), now)
        .unwrap();
    // Two ticks of delay place the sample halfway: 65 000 + 518 steps.
    let halfway = presentation.players(now)[&1].yaw;
    let expected = 65_518.0 / 65_536.0 * TAU;
    assert!((halfway - expected).abs() < 1e-4, "{halfway} vs {expected}");
    let latest = presentation.players(now + Duration::from_secs(1))[&1].yaw;
    assert!((latest - 500.0 / 65_536.0 * TAU).abs() < 1e-4, "{latest}");
}

#[test]
fn incompatible_content_zones_and_duplicate_entities_fail_closed() {
    let now = Instant::now();
    let mut presentation = presentation(now);
    presentation.push(snapshot(1, [0; 3]), now).unwrap();
    let mut wrong_content = snapshot(2, [0; 3]);
    wrong_content.content_revision += 1;
    assert!(presentation.push(wrong_content, now).is_err());
    let mut wrong_zone = snapshot(2, [0; 3]);
    wrong_zone.zone_id = ZoneId::new(2);
    assert!(presentation.push(wrong_zone, now).is_err());
    let mut duplicate = snapshot(2, [0; 3]);
    duplicate.entities.push(duplicate.entities[0].clone());
    assert!(presentation.push(duplicate, now).is_err());
    let mut other_viewer = snapshot(2, [0; 3]);
    other_viewer.viewer_id = 2;
    assert!(presentation.push(other_viewer, now).is_err());
}

#[test]
fn a_resumed_connection_discards_old_interpolation_even_when_ticks_regress() {
    let now = Instant::now();
    let mut presentation = presentation(now);
    presentation.push(snapshot(100, [0, 50, 0]), now).unwrap();
    presentation.push(snapshot(104, [0, 50, 400]), now).unwrap();
    presentation.reset(now);
    assert!(presentation.players(now).is_empty());
    assert!(presentation.push(snapshot(2, [0, 50, 900]), now).unwrap());
    assert_eq!(presentation.camera_target(now), [0.0, 0.5, 9.0]);
}

fn creature(id: u32, template: u32, position: [i32; 3], flags: EntityFlags) -> EntitySnapshot {
    EntitySnapshot {
        kind: EntityKind::Creature,
        id,
        appearance: template,
        position,
        velocity: [0; 3],
        facing: 0,
        level: 2,
        health_percent: if flags.dead { 0 } else { 43 },
        flags,
    }
}

#[test]
fn creatures_and_npcs_supply_target_status_and_names() {
    let now = Instant::now();
    let mut presentation = presentation(now);
    let hostile = EntityFlags {
        hostile: true,
        attackable: true,
        ..EntityFlags::default()
    };
    let mut snapshot = snapshot(1, [0, 90, -2_000]);
    let wolf = EntityRef::Creature(CreatureId::new(108));
    snapshot.viewer.target = Some(wolf);
    snapshot.viewer.in_combat = true;
    snapshot.viewer.health = 38;
    snapshot.entities.extend([
        creature(108, 1, [0, 45, -1_800], hostile),
        creature(
            120,
            2,
            [300, 45, -2_000],
            EntityFlags {
                attackable: true,
                ..EntityFlags::default()
            },
        ),
        creature(
            109,
            1,
            [-300, 45, -2_000],
            EntityFlags {
                dead: true,
                hostile: true,
                ..EntityFlags::default()
            },
        ),
        EntitySnapshot {
            kind: EntityKind::Npc,
            id: 6,
            appearance: 6,
            position: [0, 90, -2_600],
            velocity: [0; 3],
            facing: 0,
            level: 10,
            health_percent: 100,
            flags: EntityFlags::default(),
        },
    ]);
    presentation.push(snapshot, now).unwrap();
    assert_eq!(
        presentation.status().unwrap(),
        "Health 38/50 · Level 1 · In combat · Target: Timber Wolf (level 2, 43%)"
    );
    let mut caster = presentation.latest().unwrap().clone();
    caster.tick += 1;
    caster.viewer.resource = Some(mmorpg_core::ResourceView {
        kind: mmorpg_core::ResourceKind::Mana,
        value: 85,
        max: 110,
    });
    caster.viewer.cast = Some(mmorpg_core::CastView {
        ability: mmorpg_core::AbilityId::new(9),
        elapsed: mmorpg_core::golden::t30(20) as _,
        total: mmorpg_core::golden::t30(60) as _,
        channel: false,
    });
    presentation.push(caster, now).unwrap();
    assert_eq!(
        presentation.status().unwrap(),
        "Health 38/50 · Mana 85/110 · Level 1 · Casting Firebolt 40/120 · In combat · Target: Timber Wolf (level 2, 43%)"
    );
    assert_eq!(
        presentation.unit_name(EntityRef::Npc(NpcId::new(6))),
        "Greyhaven Guard"
    );
    // Tab cycles through living attackable creatures, nearest first.
    assert_eq!(
        presentation.next_tab_target(),
        Some(EntityRef::Creature(CreatureId::new(120)))
    );
}

#[test]
fn a_followed_redirect_presents_the_destination_zone_without_greyhavens_kits() {
    let now = Instant::now();
    let mut presentation = presentation(now);
    presentation.push(snapshot(40, [0, 0, 0]), now).unwrap();
    let zone = mmorpg_core::seam_test::EAST_ZONE;
    let content = mmorpg_core::content_for_zone(zone);
    presentation
        .enter_zone(
            1,
            mmorpg_scenery::scenery_for_zone(zone),
            content.clone(),
            now,
        )
        .unwrap();
    let mut east = snapshot(2, [-4_800, 0, 0]);
    east.zone_id = zone;
    east.content_revision = content.revision();
    assert!(presentation.push(east, now).unwrap());
    let view = OrbitCamera::default().view(presentation.camera_target(now));
    assert!(!presentation.unit_draws(now, view).is_empty());
}

#[test]
fn scenery_and_content_of_different_revisions_are_refused() {
    let mut scenery = greyhaven_vale_scenery();
    scenery.content_revision += 1;
    assert!(Presentation::new(1, scenery, greyhaven_vale::content(), Instant::now()).is_err());
}

#[test]
fn health_bars_follow_the_latest_health_and_clear_on_reset_or_death() {
    let now = Instant::now();
    let mut presentation = presentation(now);
    let sampled = now + Duration::from_secs(1);
    let view = OrbitCamera::default().view(presentation.camera_target(now));
    let fill_width = |presentation: &mut Presentation| {
        presentation
            .unit_draws(sampled, view)
            .into_iter()
            .find(|draw| draw.id == "unit-player-1-health-1".into())
            .map(|draw| {
                let m = draw.model.elements;
                m[0].hypot(m[2])
            })
    };
    presentation.push(snapshot(10, [0, 90, 0]), now).unwrap();
    let full = fill_width(&mut presentation).unwrap();
    let mut damaged = snapshot(12, [0, 90, 0]);
    damaged.entities[0].health_percent = 20;
    presentation.push(damaged, now).unwrap();
    assert!(!presentation.push(snapshot(11, [0, 90, 0]), now).unwrap());
    assert!((fill_width(&mut presentation).unwrap() - full * 0.2).abs() < 1e-5);
    presentation.reset(sampled);
    assert_eq!(fill_width(&mut presentation), None);
    presentation.push(snapshot(1, [0, 90, 0]), sampled).unwrap();
    assert_eq!(fill_width(&mut presentation), Some(full));
    let mut dead = snapshot(2, [0, 90, 0]);
    dead.entities[0].flags.dead = true;
    dead.entities[0].health_percent = 0;
    presentation.push(dead, sampled).unwrap();
    assert!(
        presentation
            .unit_draws(sampled + Duration::from_secs(1), view)
            .iter()
            .all(|draw| !draw.id.starts_with("unit-player-1-health-"))
    );
}

#[test]
fn maximum_projection_is_accepted_and_larger_input_is_refused() {
    let now = Instant::now();
    let mut presentation = presentation(now);
    let mut sample = snapshot(1, [0, 90, 0]);
    for id in 2..=u32::try_from(mmorpg_core::MAX_VISIBLE_ENTITIES).unwrap() {
        let mut player = sample.entities[0].clone();
        player.id = id;
        sample.entities.push(player);
    }
    sample.viewer.target = Some(EntityRef::Player(2));
    presentation.push(sample.clone(), now).unwrap();
    sample.tick += 1;
    let mut extra = sample.entities[0].clone();
    extra.id = 100;
    sample.entities.push(extra);
    assert!(presentation.push(sample, now).is_err());
    assert_eq!(presentation.latest().unwrap().tick, 1);
}

#[test]
fn the_inn_draws_its_bundle_hides_the_roof_inside_and_swings_its_door() {
    let now = Instant::now();
    let mut presentation = presentation(now);
    let world = mmorpg_client::world::WorldScene::new(&greyhaven_vale_scenery());
    let inn_keys = |presentation: &mut Presentation, at: [i32; 3], open: bool, later: u64| {
        let when = now + Duration::from_millis(later);
        let mut state = snapshot(later + 1, at);
        state.doors = vec![mmorpg_core::DoorView {
            door: greyhaven_vale::inn::DOOR,
            open,
        }];
        presentation.push(state, when).unwrap();
        let view = OrbitCamera::default().view(presentation.camera_target(when));
        presentation
            .frame(&world, when, view)
            .draws
            .into_iter()
            .filter(|draw| draw.id.starts_with("greyhaven.inn."))
            .map(|draw| (draw.id, draw.model.elements))
            .collect::<Vec<_>>()
    };
    let outside = inn_keys(&mut presentation, [1_500, 90, 900], false, 0);
    for entry in ["shell", "furniture", "ceiling", "roof", "door"] {
        let prefix = format!("greyhaven.inn.{entry}-");
        assert!(
            outside.iter().any(|(id, _)| id.starts_with(&prefix)),
            "{entry} drawn"
        );
    }
    let closed_leaf = outside
        .iter()
        .find(|(id, _)| id.starts_with("greyhaven.inn.door-"))
        .unwrap()
        .1;
    // Inside with the door open: no roof or ceiling, and the leaf has swung.
    let inside = inn_keys(&mut presentation, [1_500, 90, 0], true, 1_000);
    assert!(
        !inside
            .iter()
            .any(|(id, _)| id.starts_with("greyhaven.inn.roof-")
                || id.starts_with("greyhaven.inn.ceiling-"))
    );
    let open_leaf = inside
        .iter()
        .find(|(id, _)| id.starts_with("greyhaven.inn.door-"))
        .unwrap()
        .1;
    assert!(
        open_leaf[0].abs() < 1e-3 && (closed_leaf[0] - 1.).abs() < 1e-3,
        "a quarter turn"
    );
}
