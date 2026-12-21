//! Traversal soft-locks (#1526): no body is left hanging airborne where no input moves it.
//!
//! A body that falls into a crease of two faces each too steep to stand on can neither stand
//! nor slide: physics grounds it on neither face and each blocks its slide down the other. It
//! rests cradled on them together (`sim_movement::cradle`): not airborne, its landing recovers,
//! and it jumps out as from the ground. PR #1349 found one such crease beside the Wolfrun
//! Climb's landing, a notch the basin rim's band left between the landing's edge and its rock
//! (`content/greyhaven/authoring/basin_rim.py`); the band now covers that face.
use std::sync::Arc;

use crate::support::arena;
use mmorpg_core::{
    CharacterId, ClassChoice, LandingState, PlayerClass, Ramp, RampRise, Sex, ZoneAreas,
    ZoneCommand, ZoneContent, ZoneId, ZoneSimulation,
};
use mmorpg_greyhaven::greyhaven_vale;

/// Yaw 0 faces +Z; half a turn faces -Z.
const SOUTH: u16 = 0;

fn player(zone: &ZoneSimulation) -> mmorpg_core::CanonicalPlayerSnapshot {
    zone.snapshot().unwrap().players.remove(0)
}

fn placed(content: Arc<ZoneContent>, centre: [f32; 3]) -> ZoneSimulation {
    let mut zone = ZoneSimulation::with_content(ZoneId::new(1), Arc::clone(&content)).unwrap();
    zone.add_player(1).unwrap();
    let mut state = zone.snapshot().unwrap();
    state.players[0].position = centre;
    ZoneSimulation::from_snapshot(state, content).unwrap()
}

struct Driver {
    zone: ZoneSimulation,
    sequence: u32,
}

impl Driver {
    fn command(&mut self, command: ZoneCommand) {
        self.sequence += 1;
        self.zone.apply_command(1, self.sequence, command).unwrap();
    }

    /// Advances `ticks`, returning each tick's landing state.
    fn run(&mut self, ticks: usize) -> Vec<LandingState> {
        (0..ticks)
            .map(|_| {
                self.zone.advance_tick().unwrap();
                player(&self.zone).combat.landing
            })
            .collect()
    }
}

/// Flat ground with a level V of two 60° ramps along X at the origin, each rising 0.87 m over
/// 0.5 m away from the crease; the spawn grid stands 30 m off.
fn steep_v() -> Arc<ZoneContent> {
    let mut ground = arena::ground();
    ground = mmorpg_core::ZoneDefinition::with_spawn_grid(
        mmorpg_core::STANDARD_GRAVITY,
        mmorpg_core::SpawnGrid {
            origin: [3_000, 0],
            columns: 32,
            spacing: 100,
        },
        ground.colliders().to_vec(),
    )
    .unwrap();
    let ramp = |body: u32, z: i32, rises: RampRise| Ramp {
        body,
        position: [0, 44, z],
        half_extents: [300, 44, 25],
        rises,
    };
    let content = ZoneContent::new(
        ground,
        ZoneAreas::default(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
        arena::GRAVEYARD,
    )
    .unwrap()
    .with_ramps(vec![
        ramp(2, -25, RampRise::NegZ),
        ramp(3, 25, RampRise::PosZ),
    ])
    .unwrap();
    Arc::new(content)
}

/// A body dropped into a crease of two faces too steep to stand on rests cradled: it is not
/// airborne, its fall ends, a restore continues it exactly, and it jumps out, lands with a
/// landing recovery that runs out, and walks on.
#[test]
fn a_body_in_a_steep_crease_rests_and_jumps_out() {
    let content = steep_v();
    let mut driver = Driver {
        zone: placed(Arc::clone(&content), [0.0, 250.0, 0.0]),
        sequence: 0,
    };
    let landings = driver.run(60);
    let resting = player(&driver.zone);
    assert_eq!(resting.combat.landing, LandingState::default());
    assert!(
        landings.iter().any(|landing| landing.airborne),
        "it fell in"
    );
    assert!(
        resting.position[1] < 200.0 && resting.position[2].abs() < 5.0,
        "in the crease, above the floor it cannot reach: {:?}",
        resting.position
    );
    // Held, not falling: no fall speed builds up while it rests.
    assert!(resting.velocity[1] >= -0.25, "{:?}", resting.velocity);
    driver.run(30);
    assert_eq!(player(&driver.zone).position, resting.position);

    // A restored zone answers as the unbroken run (the rule reads only the pose).
    let mut restored = Driver {
        zone: ZoneSimulation::from_snapshot(driver.zone.snapshot().unwrap(), content).unwrap(),
        sequence: driver.sequence,
    };
    for run in [&mut driver, &mut restored] {
        run.command(ZoneCommand::Jump);
        run.command(arena::walk(SOUTH));
    }
    let jumped = driver.run(90);
    assert_eq!(restored.run(90), jumped);
    assert_eq!(player(&restored.zone), player(&driver.zone));

    // Out of the crease and down onto the floor beyond the ramp: airborne, then a landing
    // whose recovery runs out.
    let up = jumped
        .iter()
        .position(|landing| landing.airborne)
        .expect("it jumped");
    let down = up
        + jumped[up..]
            .iter()
            .position(|landing| !landing.airborne)
            .expect("it landed");
    assert!(jumped[down].recovery > 0, "{:?}", jumped[down]);
    assert_eq!(jumped.last().unwrap().recovery, 0);
    let out = player(&driver.zone);
    assert!(
        out.position[2] > 200.0 && (out.position[1] - 90.0).abs() < 1.0,
        "on the floor south of the crease: {:?}",
        out.position
    );
}

/// The spot PR #1349 recorded beyond the Wolfrun Climb landing's north edge, where a jump at
/// the cliff left a character hanging airborne for good: a body there now stands, walks onto
/// the landing and jumps there with a landing that ends.
#[test]
fn the_wolfrun_landing_notch_holds_no_one() {
    let mut driver = Driver {
        zone: placed(greyhaven_vale::content(), [-4_664.0, 716.0, -2_025.0]),
        sequence: 0,
    };
    driver.run(30);
    let settled = player(&driver.zone);
    assert!(!settled.combat.landing.airborne, "{:?}", settled.position);
    let landing = greyhaven_vale::basin::LANDING_Y as f32;
    driver.command(arena::walk(SOUTH));
    driver.run(30);
    let on = player(&driver.zone);
    assert!(
        on.position[2] > -1_900.0 && (on.position[1] - 90.0 - landing).abs() < 2.0,
        "on the landing: {:?}",
        on.position
    );
    driver.command(arena::stand(SOUTH));
    driver.command(ZoneCommand::Jump);
    let jump = driver.run(90);
    assert!(jump.iter().any(|state| state.airborne));
    assert_eq!(*jump.last().unwrap(), LandingState::default());
}

/// A character saved in that notch (its record survived reloads) enters again where it was
/// saved and walks off; nothing resets it.
#[test]
fn a_character_saved_in_the_wolfrun_notch_enters_and_walks_off() {
    let content = greyhaven_vale::content();
    let mut zone = ZoneSimulation::with_content(ZoneId::new(1), Arc::clone(&content)).unwrap();
    let warden = ClassChoice {
        class: PlayerClass::Warden,
        sex: Sex::Female,
    };
    zone.create_character(1, warden).unwrap();
    let mut record = zone
        .capture_character(1, CharacterId::new("wolfrun-notch").unwrap())
        .unwrap();
    record.location.position = [-4_664, 716, -2_025];
    let mut again = ZoneSimulation::with_content(ZoneId::new(1), content).unwrap();
    again.admit_character(1, &record).unwrap();
    let mut driver = Driver {
        zone: again,
        sequence: 0,
    };
    driver.run(30);
    assert!(!player(&driver.zone).combat.landing.airborne);
    driver.command(arena::walk(SOUTH));
    driver.run(30);
    let walked = player(&driver.zone);
    assert!(
        walked.position[2] > -1_900.0 && !walked.combat.landing.airborne,
        "walked onto the landing: {:?}",
        walked.position
    );
}

/// A running jump west from the Wolfrun floor into the rim band's too-steep face (#1580) rides
/// up it, as an intent that rises may, and falls back off it at once: the run's push into the
/// face no longer cancels gravity's share of the slide, which held the body still in the air
/// for 30 ticks at the top (physics-engine #623).
#[test]
fn a_running_jump_into_the_wolfrun_rim_face_does_not_hang_on_it() {
    const WEST: u16 = 49_152;
    // The jump leaves at a run from a standstill: the instant walk's, before #1763's ramps.
    let content = (*greyhaven_vale::content())
        .clone()
        .with_movement_feel(mmorpg_core::WalkFeel::INSTANT);
    let mut driver = Driver {
        zone: placed(Arc::new(content), [-4_784.0, 90.0, -2_808.0]),
        sequence: 0,
    };
    driver.run(30);
    driver.command(arena::walk(WEST));
    driver.command(ZoneCommand::Jump);
    let mut last = player(&driver.zone).position;
    let (mut held, mut longest, mut peak) = (0, 0, last[1]);
    for _ in 0..90 {
        driver.zone.advance_tick().unwrap();
        let now = player(&driver.zone);
        let still = (0..3).all(|axis| (now.position[axis] - last[axis]).abs() < 0.01);
        held = if now.combat.landing.airborne && still {
            held + 1
        } else {
            0
        };
        longest = longest.max(held);
        peak = peak.max(now.position[1]);
        last = now.position;
    }
    assert!(peak > 300.0, "rode up the face: peak {peak}");
    assert!(longest <= 2, "held still in the air {longest} ticks");
    assert!(last[1] < peak - 50.0, "fell back down: {last:?}");
}

/// A crease between an edge and a side of Greyhaven's fortifications, over a bank that lies
/// below the floor's height (#1892, found by the load harness's crowd): a body resting there is
/// partly under y = 0, and the casts of its own capsule met the floor half-space its move
/// passes, so the cradle test saw no face and the body hung airborne for good, gathering fall
/// speed. It rests cradled and jumps out.
#[test]
fn a_crease_over_ground_below_the_floor_cradles() {
    let mut driver = Driver {
        zone: placed(
            greyhaven_vale::content(),
            [-3_265.736_8, 86.485_016, 2_049.25],
        ),
        sequence: 0,
    };
    let resting = driver.run(120);
    let settled = player(&driver.zone);
    assert!(
        !resting.last().unwrap().airborne && settled.velocity[1] > -1.0,
        "hangs at {:?}, falling at {:?}",
        settled.position,
        settled.velocity
    );
    driver.command(ZoneCommand::Jump);
    assert!(driver.run(30).iter().any(|state| state.airborne));
}
