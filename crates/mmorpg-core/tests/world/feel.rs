//! Movement feel (#1763) through the public zone API, under the tuning file's feel: the run's
//! ramps, a turn at speed, jump buffering and coyote time, the roll's cancel, and a restored zone
//! continuing a ramp exactly.
use std::sync::Arc;

use mmorpg_core::{
    PLAYER_HALF_EXTENTS_UNITS, RUN_SPEED_SUBUNITS_PER_TICK, Roll, StaticCollider, ZoneCommand,
    ZoneContent, ZoneDefinition, ZoneId, ZoneSimulation,
};

const REST_Y: f32 = PLAYER_HALF_EXTENTS_UNITS[1] as f32;
/// Yaw 16 384 faces +X.
const EAST: u16 = 16_384;

/// Flat ground, and a block 2 m high whose east edge is at x = -4000 (its top at y = 200).
fn content() -> Arc<ZoneContent> {
    let ground = StaticCollider {
        id: 1,
        position: [0, -50, 0],
        half_extents: [20_000, 50, 20_000],
    };
    let block = StaticCollider {
        id: 2,
        position: [-5_000, 100, 0],
        half_extents: [1_000, 100, 1_000],
    };
    let definition =
        ZoneDefinition::new(mmorpg_core::STANDARD_GRAVITY, vec![ground, block]).unwrap();
    Arc::new(
        ZoneContent::from_definition(definition)
            .with_movement_feel(mmorpg_core::movement_feel().walk),
    )
}

struct Player {
    zone: ZoneSimulation,
    sequence: u32,
}

impl Player {
    /// A player standing at `feet` (x, y, z units).
    fn at(feet: [f32; 3]) -> Self {
        let content = content();
        let mut zone = ZoneSimulation::with_content(ZoneId::new(1), Arc::clone(&content)).unwrap();
        zone.add_player(1).unwrap();
        let mut state = zone.snapshot().unwrap();
        state.players[0].position = [feet[0], feet[1] + REST_Y, feet[2]];
        let mut player = Self {
            zone: ZoneSimulation::from_snapshot(state, content).unwrap(),
            sequence: 0,
        };
        player.ticks(20);
        player
    }

    fn send(&mut self, command: ZoneCommand) {
        self.sequence += 1;
        self.zone.apply_command(1, self.sequence, command).unwrap();
    }

    fn hold(&mut self, forward: i8, strafe: i8, facing: u16) {
        self.send(ZoneCommand::Move {
            forward,
            strafe,
            facing,
        });
    }

    fn ticks(&mut self, count: u16) {
        for _ in 0..count {
            self.zone.advance_tick().unwrap();
        }
    }

    fn state(&self) -> mmorpg_core::CanonicalPlayerSnapshot {
        self.zone.snapshot().unwrap().players[0].clone()
    }

    /// Horizontal speed, subunits per tick.
    fn speed(&self) -> i32 {
        let [x, _, z] = self.state().velocity;
        let scale = mmorpg_core::physics::SUBUNITS_PER_UNIT as f32;
        ((x * scale).hypot(z * scale)).round() as i32
    }
}

fn feel() -> mmorpg_core::WalkFeel {
    mmorpg_core::movement_feel().walk
}

#[test]
fn a_run_ramps_up_and_down_on_the_feel_s_ticks() {
    let feel = feel();
    assert!(feel.accelerate_ticks > 1 && feel.stop_ticks > 1, "{feel:?}");
    let mut player = Player::at([2_000.0, 0.0, 0.0]);
    player.hold(1, 0, EAST);
    player.ticks(1);
    let first = player.speed();
    assert!(first > 0 && first < RUN_SPEED_SUBUNITS_PER_TICK, "{first}");
    player.ticks(feel.accelerate_ticks - 1);
    assert_eq!(player.speed(), RUN_SPEED_SUBUNITS_PER_TICK);
    // A quarter turn at a run keeps the speed.
    player.hold(0, 1, EAST);
    player.ticks(1);
    assert_eq!(player.speed(), feel.speeds().strafe);
    player.hold(0, 0, EAST);
    player.ticks(1);
    assert!(player.speed() > 0, "a stop takes the stop ramp");
    player.ticks(feel.stop_ticks - 1);
    assert_eq!(player.speed(), 0);
}

#[test]
fn a_restored_zone_continues_a_ramp_exactly() {
    let mut player = Player::at([2_000.0, 0.0, 0.0]);
    player.hold(1, 0, EAST);
    player.ticks(2);
    let state = player.zone.snapshot().unwrap();
    assert_ne!(state.players[0].combat.footing, mmorpg_core::Footing::STILL);
    let mut restored =
        ZoneSimulation::from_snapshot(state, Arc::clone(player.zone.content())).unwrap();
    for _ in 0..10 {
        player.zone.advance_tick().unwrap();
        restored.advance_tick().unwrap();
        assert_eq!(
            restored.snapshot().unwrap(),
            player.zone.snapshot().unwrap()
        );
    }
}

#[test]
fn a_jump_pressed_just_before_landing_fires_on_landing() {
    let feel = feel();
    assert!(feel.jump_buffer_ticks > 1);
    let mut player = Player::at([2_000.0, 0.0, 0.0]);
    player.send(ZoneCommand::Jump);
    player.ticks(1);
    // Wait until the fall is a couple of ticks from the ground, then press again.
    let mut ticks = 0;
    while player.state().position[1] > REST_Y + 25.0 || player.state().velocity[1] > 0.0 {
        player.ticks(1);
        ticks += 1;
        assert!(ticks < 120, "never came down");
    }
    assert!(player.state().combat.landing.airborne);
    player.send(ZoneCommand::Jump);
    let mut fired = false;
    for _ in 0..feel.jump_buffer_ticks {
        player.ticks(1);
        if player.state().velocity[1] > 0.0 {
            fired = true;
            break;
        }
    }
    assert!(fired, "the buffered jump fires on landing");
}

#[test]
fn a_jump_just_after_walking_off_an_edge_still_fires() {
    let feel = feel();
    assert!(feel.coyote_ticks > 1);
    // On the block, half a metre west of its east edge at x = -4000.
    let mut player = Player::at([-4_050.0, 200.0, 0.0]);
    player.hold(1, 0, EAST);
    let mut ticks = 0;
    while !player.state().combat.landing.airborne {
        player.ticks(1);
        ticks += 1;
        assert!(ticks < 60, "never left the edge");
    }
    // Off the edge and falling, within the grace.
    assert!(player.state().velocity[1] <= 0.0);
    player.send(ZoneCommand::Jump);
    player.ticks(1);
    assert!(
        player.state().velocity[1] > 0.0,
        "{:?}",
        player.state().velocity
    );
}

#[test]
fn a_jump_late_in_a_roll_ends_it() {
    let feel = feel();
    let mut player = Player::at([2_000.0, 0.0, 0.0]);
    player.hold(1, 0, EAST);
    player.send(ZoneCommand::Roll);
    player.ticks(1);
    assert!(player.state().combat.roll.rolling().is_some());
    // Before the cancel tick a jump does nothing; from it, it ends the roll and jumps.
    player.send(ZoneCommand::Jump);
    player.ticks(1);
    assert!(player.state().combat.roll.rolling().is_some());
    assert!(player.state().velocity[1] <= 0.0);
    while !matches!(
        player.state().combat.roll,
        Roll::Rolling { ticks, .. } if ticks >= feel.roll_cancel_ticks
    ) {
        player.ticks(1);
    }
    player.send(ZoneCommand::Jump);
    player.ticks(1);
    assert!(matches!(
        player.state().combat.roll,
        Roll::Recovering { .. }
    ));
    assert!(player.state().velocity[1] > 0.0);
}
