//! What posture changes in play (#1605, `sim_movement::posture`): a jump's tucked legs clear a
//! wall a standing jump's feet cannot reach, a roll passes under a slab lower than a standing
//! body, the body stays low under it once the roll ends and stands again clear of it, and a
//! restored zone holds it as low as the unbroken run.
use std::sync::Arc;

use mmorpg_core::roll::ROLL_TICKS;
use mmorpg_core::{EntityRef, StaticCollider, ZoneCommand, ZoneDefinition, ZoneId, ZoneSimulation};

/// Facing +x: yaw 16 384 points along `direction` = (sin, cos) = (1, 0).
const EAST: u16 = 16_384;

fn zone(obstacles: &[StaticCollider]) -> ZoneSimulation {
    let mut colliders = vec![StaticCollider {
        id: 1,
        position: [0, -50, 0],
        half_extents: [10_000, 50, 10_000],
    }];
    colliders.extend_from_slice(obstacles);
    let definition = ZoneDefinition::new(mmorpg_core::STANDARD_GRAVITY, colliders).unwrap();
    let mut zone = ZoneSimulation::with_definition(ZoneId::new(1), definition).unwrap();
    zone.add_player(1).unwrap();
    // The obstacles stand in a lane south of the spawn grid; the player starts at its west end.
    let mut snapshot = zone.snapshot().unwrap();
    snapshot.players[0].position = mmorpg_core::physics::from_units([0, 90, LANE]);
    ZoneSimulation::from_snapshot(snapshot, Arc::clone(zone.content())).unwrap()
}

/// The obstacles' lane, clear of the spawn grid's slots.
const LANE: i32 = -2_000;

struct Player {
    zone: ZoneSimulation,
    sequence: u32,
}

impl Player {
    fn new(obstacles: &[StaticCollider]) -> Self {
        let mut player = Self {
            zone: zone(obstacles),
            sequence: 0,
        };
        player.send(ZoneCommand::Move {
            forward: 0,
            strafe: 0,
            facing: EAST,
        });
        player.ticks(5);
        player
    }

    fn send(&mut self, command: ZoneCommand) {
        self.sequence += 1;
        self.zone.apply_command(1, self.sequence, command).unwrap();
    }

    fn run(&mut self, forward: i8) {
        self.send(ZoneCommand::Move {
            forward,
            strafe: 0,
            facing: EAST,
        });
    }

    fn ticks(&mut self, count: u16) {
        for _ in 0..count {
            self.zone.advance_tick().unwrap();
        }
    }

    fn feet(&self) -> [i32; 3] {
        let state = &self.zone.snapshot().unwrap().players[0];
        let [x, y, z] = mmorpg_core::physics::to_units(state.position);
        [x, y - mmorpg_core::PLAYER_HALF_EXTENTS_UNITS[1], z]
    }

    /// The top of the zone's own hurt volumes (#1604), which follow the posture.
    fn hurt_top(&self) -> i32 {
        let debug = self.zone.hitbox_debug();
        let body = debug
            .bodies
            .iter()
            .find(|body| body.entity == EntityRef::Player(1))
            .unwrap();
        body.volumes
            .iter()
            .map(|volume| volume.ends[0][1].max(volume.ends[1][1]) + volume.radius)
            .max()
            .unwrap()
    }

    /// The top of the collision capsule the zone moves the body with.
    fn capsule_top(&self) -> i32 {
        let debug = self.zone.hitbox_debug();
        let body = debug
            .bodies
            .iter()
            .find(|body| body.entity == EntityRef::Player(1))
            .unwrap();
        body.centre[1] + body.half[1] - body.trim[1]
    }
}

/// A standing jump's highest feet, starting from a run east of x = 0.
fn running_jump(obstacles: &[StaticCollider]) -> (i32, Vec<[i32; 3]>) {
    let mut player = Player::new(obstacles);
    player.run(1);
    player.ticks(10);
    player.send(ZoneCommand::Jump);
    let mut path = Vec::new();
    for _ in 0..90 {
        player.ticks(1);
        path.push(player.feet());
    }
    let apex = path.iter().map(|feet| feet[1]).max().unwrap();
    (apex, path)
}

#[test]
fn tucked_legs_clear_a_wall_the_feet_never_reach() {
    let (apex, path) = running_jump(&[]);
    assert!((120..=135).contains(&apex), "a jump's feet reach {apex}");
    // A 20 cm wall standing where the jump peaks, its top 18 above the highest feet: a full
    // capsule meets it, the legs tucked 30 pass over.
    let at = path.iter().find(|feet| feet[1] == apex).unwrap()[0];
    let wall = StaticCollider {
        id: 2,
        position: [at, (apex + 18) / 2, LANE],
        half_extents: [10, (apex + 18) / 2, 300],
    };
    let (_, over) = running_jump(&[wall]);
    let last = over.last().unwrap();
    assert!(last[0] > at + 200, "ran on past the wall at {at}: {last:?}");
    assert!(last[1].abs() <= 1, "landed on the ground: {last:?}");
    // The feet were never set on the wall, and never pushed into the ground.
    assert!(over.iter().all(|feet| feet[1] >= -1), "{over:?}");
}

/// A slab whose underside is 1.4 m up, 2 m to 6 m east of the start.
const SLAB: StaticCollider = StaticCollider {
    id: 2,
    position: [400, 190, LANE],
    half_extents: [200, 50, 300],
};

#[test]
fn a_roll_passes_under_a_slab_and_the_body_stands_again_clear_of_it() {
    // Standing, the slab stops a walk at its face.
    let mut walker = Player::new(&[SLAB]);
    walker.run(1);
    walker.ticks(90);
    assert!(walker.feet()[0] < 200 - 25, "{:?}", walker.feet());

    let mut player = Player::new(&[SLAB]);
    let start = player.feet();
    player.run(1);
    player.send(ZoneCommand::Roll);
    player.ticks(1);
    assert!(player.capsule_top() <= 120, "{}", player.capsule_top());
    player.run(0);
    player.ticks(ROLL_TICKS);
    let under = player.feet();
    assert!(
        (200..=600).contains(&under[0]) && under[0] - start[0] > 400,
        "rolled under the slab: {start:?} → {under:?}"
    );
    assert_eq!(under[1], start[1], "the feet stay on the ground");
    // Held low: never through the slab, its hurt volumes under it too.
    player.ticks(30);
    assert_eq!(player.feet(), under, "it rests where the roll ended");
    let top = player.capsule_top();
    assert!(
        (130..140).contains(&top),
        "as tall as the room allows: {top}"
    );
    assert!(player.hurt_top() <= 140, "hurt top {}", player.hurt_top());

    // A restored zone holds the body as low.
    let snapshot = player.zone.snapshot().unwrap();
    let restored = Player {
        zone: ZoneSimulation::from_snapshot(snapshot, Arc::clone(player.zone.content())).unwrap(),
        sequence: player.sequence,
    };
    assert_eq!(restored.capsule_top(), top);

    // Walking on east it comes out from under the slab and stands.
    player.run(1);
    player.ticks(60);
    assert!(player.feet()[0] > 600, "{:?}", player.feet());
    assert_eq!(player.feet()[1], start[1]);
    assert_eq!(player.capsule_top(), 180);
    // Stopped, it stands as tall as ever.
    player.run(0);
    player.ticks(5);
    assert!(player.hurt_top() > 165, "hurt top {}", player.hurt_top());
}
