//! Reset Character (#1525, Atlas 5.2.12.i1525): a character nothing else frees returns to its
//! release spot through the ordinary respawn, keeping everything it earned.
//!
//! PR #1349 recorded a character left hanging "Airborne" beside the Wolfrun Climb's landing,
//! where no input moved it and a reload kept it there; a cage of walls too tall to jump stands
//! in for any such spot now that #1526 closed that one.
use std::sync::Arc;

use crate::support::arena;
use mmorpg_core::{
    CharacterId, CharacterRecord, ClassChoice, ErrorCode, PlayerClass, QuestId,
    RESET_CHARACTER_COOLDOWN_TICKS, Sex, StaticCollider, ZoneAreas, ZoneCommand, ZoneContent,
    ZoneDefinition, ZoneEvent, ZoneId, ZoneSimulation,
};
use mmorpg_greyhaven::greyhaven_vale;

const SOUTH: u16 = 0;
const WOLFRUN_NOTCH: [i32; 3] = [-4_664, 716, -2_025];

struct Driver {
    zone: ZoneSimulation,
    sequence: u32,
}

impl Driver {
    fn send(&mut self, command: ZoneCommand) {
        self.sequence += 1;
        self.zone.apply_command(1, self.sequence, command).unwrap();
    }

    /// Advances `ticks`, returning every event the player saw.
    fn run(&mut self, ticks: usize) -> Vec<ZoneEvent> {
        let mut events = Vec::new();
        for _ in 0..ticks {
            self.zone.advance_tick().unwrap();
            events.extend(self.zone.snapshot_for_player(1).unwrap().events);
        }
        events
    }

    fn player(&self) -> mmorpg_core::CanonicalPlayerSnapshot {
        self.zone.snapshot().unwrap().players.remove(0)
    }

    fn xz(&self) -> [f32; 2] {
        let [x, _, z] = self.player().position;
        [x, z]
    }

    /// How far (units, XZ) the player gets walking south for a second, then stands again.
    fn walked(&mut self) -> f32 {
        let [x, z] = self.xz();
        self.send(arena::walk(SOUTH));
        self.run(30);
        self.send(arena::stand(SOUTH));
        // The stop ramp (#1763) settles the body before it is measured.
        self.run(10);
        let [x1, z1] = self.xz();
        (x1 - x).hypot(z1 - z)
    }
}

fn warden() -> ClassChoice {
    ClassChoice {
        class: PlayerClass::Warden,
        sex: Sex::Female,
    }
}

/// A level-5 Warden with copper, experience and two turned-in quests, saved at `position`.
fn earned_record(content: &Arc<ZoneContent>, position: [i32; 3]) -> CharacterRecord {
    let mut zone = ZoneSimulation::with_content(ZoneId::new(1), Arc::clone(content)).unwrap();
    zone.create_character(1, warden()).unwrap();
    let mut record = zone
        .capture_character(1, CharacterId::new("stuck-warden").unwrap())
        .unwrap();
    record.level = 5;
    record.experience = 1_234;
    record.copper = 777;
    record.quests.completed = [QuestId::new(1), QuestId::new(3)].into();
    record.location.position = position;
    record
}

/// What a reset must never change: everything but where the character stands, its health and
/// the reset's own cooldown (#1588).
fn earned(record: &CharacterRecord) -> CharacterRecord {
    let mut earned = record.clone();
    earned.reset_cooldown = 0;
    earned.location.position = [0; 3];
    earned.location.facing = 0;
    earned.health = 0;
    earned
}

fn admitted(content: &Arc<ZoneContent>, record: &CharacterRecord) -> Driver {
    let mut zone = ZoneSimulation::with_content(ZoneId::new(1), Arc::clone(content)).unwrap();
    zone.admit_character(1, record).unwrap();
    Driver { zone, sequence: 0 }
}

/// The Wolfrun Climb record of PR #1349, reset through the menu's command: the character stands
/// at the graveyard, walks, keeps its progress, and a reload enters it there.
#[test]
fn the_wolfrun_notch_record_resets_to_the_graveyard_with_its_progress() {
    let content = greyhaven_vale::content();
    let record = earned_record(&content, WOLFRUN_NOTCH);
    let mut driver = admitted(&content, &record);
    driver.run(30);
    // Until #1526 this spot held the body airborne for good; either way the reset frees it.
    eprintln!(
        "wolfrun notch before the reset: airborne {}, walked {:.1}",
        driver.player().combat.landing.airborne,
        driver.walked()
    );
    let before = driver
        .zone
        .capture_character(1, record.character_id.clone())
        .unwrap();

    driver.send(ZoneCommand::ResetCharacter);
    let events = driver.run(30);
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, ZoneEvent::Error { .. } | ZoneEvent::Died { .. })),
        "{events:?}"
    );
    let reset = driver.player();
    let graveyard = content.graveyard();
    assert_eq!(driver.xz(), [graveyard[0] as f32, graveyard[1] as f32]);
    assert!(!reset.combat.landing.airborne, "{:?}", reset.position);
    assert!(reset.combat.health > 0 && reset.combat.health <= before.health);

    let after = driver
        .zone
        .capture_character(1, record.character_id.clone())
        .unwrap();
    assert_eq!(earned(&after), earned(&before), "nothing earned changes");
    assert!(driver.walked() > 100.0, "it walks again");

    // A reload enters the character where the reset left it.
    let saved = driver
        .zone
        .capture_character(1, record.character_id.clone())
        .unwrap();
    let mut reloaded = admitted(&content, &saved);
    reloaded.run(10);
    let [x, _, z] = reloaded.player().position;
    let [sx, _, sz] = saved.location.position;
    assert!((x - sx as f32).hypot(z - sz as f32) < 2.0);
    assert!(reloaded.walked() > 100.0);
    assert_eq!(
        earned(
            &reloaded
                .zone
                .capture_character(1, saved.character_id.clone())
                .unwrap()
        ),
        earned(&before)
    );
}

/// Flat ground with a well of walls too tall to jump out of around (1500, 1500).
fn caged() -> Arc<ZoneContent> {
    let wall = |id: u32, position: [i32; 2], half: [i32; 2]| StaticCollider {
        id,
        position: [position[0], 200, position[1]],
        half_extents: [half[0], 200, half[1]],
    };
    let mut colliders = arena::ground().colliders().to_vec();
    colliders.extend([
        wall(2, [1_500, 1_590], [120, 30]),
        wall(3, [1_500, 1_410], [120, 30]),
        wall(4, [1_590, 1_500], [30, 60]),
        wall(5, [1_410, 1_500], [30, 60]),
    ]);
    let ground = ZoneDefinition::with_spawn_grid(
        mmorpg_core::STANDARD_GRAVITY,
        mmorpg_core::SpawnGrid {
            origin: [3_000, 3_000],
            columns: 32,
            spacing: 100,
        },
        colliders,
    )
    .unwrap();
    Arc::new(
        ZoneContent::new(
            ground,
            ZoneAreas::default(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            arena::GRAVEYARD,
        )
        .unwrap(),
    )
}

fn in_cage() -> (Arc<ZoneContent>, Driver) {
    let content = caged();
    let mut zone = ZoneSimulation::with_content(ZoneId::new(1), Arc::clone(&content)).unwrap();
    zone.add_player(1).unwrap();
    let mut state = zone.snapshot().unwrap();
    state.players[0].position = [1_500.0, 90.0, 1_500.0];
    let zone = ZoneSimulation::from_snapshot(state, Arc::clone(&content)).unwrap();
    let mut driver = Driver { zone, sequence: 0 };
    driver.run(10);
    (content, driver)
}

/// A character no walk or jump frees leaves through the reset and moves again.
#[test]
fn a_caged_character_resets_out_and_moves_again() {
    let (_, mut driver) = in_cage();
    driver.send(ZoneCommand::Jump);
    assert!(driver.walked() < 70.0, "the walls hold it");
    let [x, z] = driver.xz();
    assert!((x - 1_500.0).abs() < 70.0 && (z - 1_500.0).abs() < 70.0);
    let full = driver.player().combat.health;

    // A held walk, a pending jump and a raised guard all end with the reset.
    driver.send(arena::walk(SOUTH));
    driver.send(ZoneCommand::ResetCharacter);
    driver.run(1);
    let reset = driver.player();
    assert_eq!(driver.xz(), arena::GRAVEYARD.map(|axis| axis as f32));
    assert_eq!(
        reset.combat.health,
        full.div_ceil(2),
        "half health, as a release"
    );
    assert_eq!(reset.velocity, [0.0; 3]);
    driver.run(10);
    assert_eq!(
        driver.xz(),
        arena::GRAVEYARD.map(|axis| axis as f32),
        "held movement ended"
    );
    assert!(driver.walked() > 100.0);
}

/// A reset never escapes a fight; a dead player's reset is the release; a duplicate or
/// replayed request fails closed or waits out the cooldown.
#[test]
fn resets_are_refused_in_combat_released_when_dead_and_bounded_when_repeated() {
    let (content, mut driver) = in_cage();
    let mut state = driver.zone.snapshot().unwrap();
    state.players[0].combat.combat_timer = 40;
    driver.zone = ZoneSimulation::from_snapshot(state, Arc::clone(&content)).unwrap();
    let at = driver.player().position;
    driver.send(ZoneCommand::ResetCharacter);
    let events = driver.run(1);
    assert!(events.contains(&ZoneEvent::Error {
        code: ErrorCode::InCombat,
        target: None,
    }));
    assert_eq!(driver.player().position, at, "refused in combat");

    // Combat ends on its own, and the same request then succeeds.
    driver.run(40);
    driver.send(ZoneCommand::ResetCharacter);
    driver.run(1);
    assert_eq!(driver.xz(), arena::GRAVEYARD.map(|axis| axis as f32));
    let once = driver.player();

    // A replayed sequence fails closed; a new request waits out the reset's cooldown (#1588).
    assert!(
        driver
            .zone
            .apply_command(1, driver.sequence, ZoneCommand::ResetCharacter)
            .is_err()
    );
    driver.send(ZoneCommand::ResetCharacter);
    let events = driver.run(1);
    assert!(events.contains(&ZoneEvent::Error {
        code: ErrorCode::ResetNotReady,
        target: None,
    }));
    let twice = driver.player();
    assert_eq!(twice.position, once.position);
    assert!(twice.combat.health <= once.combat.health.max(1) + 1);

    // A dead player's reset releases its spirit as the ordinary release does, cooldown or not.
    let mut state = driver.zone.snapshot().unwrap();
    state.players[0].combat.health = 0;
    state.players[0].position = [1_500.0, 90.0, 1_500.0];
    driver.zone = ZoneSimulation::from_snapshot(state, Arc::clone(&content)).unwrap();
    driver.send(ZoneCommand::ResetCharacter);
    driver.run(1);
    let released = driver.player();
    assert_eq!(driver.xz(), arena::GRAVEYARD.map(|axis| axis as f32));
    assert!(released.combat.health > 0);
}

/// Reset Character's two-minute cooldown (#1588, Atlas 5.2.12.i1588): a second reset at once is
/// refused and the viewer's projection says how long is left; the cooldown survives recovery
/// and a logout, and once two minutes have passed the reset works again.
#[test]
fn a_second_reset_waits_two_minutes_through_recovery_and_logout() {
    let content = greyhaven_vale::content();
    let record = earned_record(&content, WOLFRUN_NOTCH);
    let mut driver = admitted(&content, &record);
    driver.run(10);
    assert_eq!(record.reset_cooldown, 0, "a new character is ready");
    assert_eq!(
        driver
            .zone
            .snapshot_for_player(1)
            .unwrap()
            .viewer
            .reset_cooldown,
        0
    );

    driver.send(ZoneCommand::ResetCharacter);
    let events = driver.run(1);
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, ZoneEvent::Error { .. }))
    );
    let graveyard = content.graveyard();
    let at_graveyard = [graveyard[0] as f32, graveyard[1] as f32];
    assert_eq!(driver.xz(), at_graveyard);
    let cooldown = RESET_CHARACTER_COOLDOWN_TICKS;
    assert_eq!(driver.player().reset_cooldown, cooldown - 1);

    // At once again: refused, with the time left in the viewer's own projection.
    driver.walked();
    let away = driver.player().position;
    driver.send(ZoneCommand::ResetCharacter);
    let events = driver.run(1);
    assert!(events.contains(&ZoneEvent::Error {
        code: ErrorCode::ResetNotReady,
        target: None,
    }));
    assert_eq!(driver.player().position, away, "refused on its cooldown");
    let left = driver
        .zone
        .snapshot_for_player(1)
        .unwrap()
        .viewer
        .reset_cooldown;
    assert_eq!(left, driver.player().reset_cooldown);
    assert!(left > 0 && left < cooldown);

    // A recovered zone and a logged-out character both keep it running where it stood.
    let state = driver.zone.snapshot().unwrap();
    let recovered = ZoneSimulation::from_snapshot(state.clone(), Arc::clone(&content)).unwrap();
    assert_eq!(recovered.snapshot().unwrap(), state);
    let saved = driver
        .zone
        .capture_character(1, record.character_id.clone())
        .unwrap();
    assert_eq!(saved.reset_cooldown, left);
    let mut driver = admitted(&content, &saved);
    assert_eq!(driver.player().reset_cooldown, left);

    // One tick short of two minutes since the reset: still refused.
    driver.run(usize::from(left - 1));
    driver.send(ZoneCommand::ResetCharacter);
    let events = driver.run(1);
    assert!(events.contains(&ZoneEvent::Error {
        code: ErrorCode::ResetNotReady,
        target: None,
    }));
    assert_eq!(driver.player().reset_cooldown, 0);

    // Ready: the reset works again and starts a new cooldown.
    driver.walked();
    driver.send(ZoneCommand::ResetCharacter);
    let events = driver.run(1);
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, ZoneEvent::Error { .. }))
    );
    assert_eq!(driver.xz(), at_graveyard);
    assert_eq!(driver.player().reset_cooldown, cooldown - 1);
}
