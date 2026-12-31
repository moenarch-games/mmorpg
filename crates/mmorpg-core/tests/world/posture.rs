//! What posture changes in play (#1605, `sim_movement::posture`): a jump's tucked legs clear a
//! wall a standing jump's feet cannot reach, a roll passes under a slab lower than a standing
//! body, the body stays low under it once the roll ends and stands again clear of it, and a
//! restored zone holds it as low as the unbroken run.
use crate::support::solo::{Solo, solo};
use crate::support::{arena, restored};

use std::sync::Arc;

use mmorpg_core::roll::ROLL_TICKS;
use mmorpg_core::trig::facing::EAST;
use mmorpg_core::{EntityRef, StaticCollider, ZoneCommand, ZoneDefinition, ZoneId, ZoneSimulation};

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

solo!(pub(super) Player);

impl Player {
    /// At rest at the lane's west end, facing east.
    pub(super) fn new(obstacles: &[StaticCollider]) -> Self {
        let mut player = Self(Solo::new(zone(obstacles)));
        player.send(arena::stand(EAST));
        player.ticks(5);
        player
    }

    fn run(&mut self, forward: i8) {
        self.send(ZoneCommand::Move {
            forward,
            strafe: 0,
            facing: EAST,
        });
    }

    pub(super) fn feet(&self) -> [i32; 3] {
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
    let restored = Player(Solo::new(restored(&player.zone, |_| ())));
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

/// Greyhaven's crowd for [`a_restored_crowd_moves_as_the_unbroken_one`].
const CROWD: u32 = 24;

/// A crowd that walks, jumps and rolls into itself and the village in Greyhaven, against a twin
/// restored from its own snapshot every 40 ticks (#1951): every capsule goes on as tall as it
/// was, so the two never part.
#[test]
fn a_restored_crowd_moves_as_the_unbroken_one() {
    let content = mmorpg_greyhaven::greyhaven_vale::content();
    // Seeds that parted within these ticks while a restored zone guessed its capsules.
    for seed in [9_u64, 18, 20] {
        let mut live = ZoneSimulation::with_content(ZoneId::new(1), Arc::clone(&content)).unwrap();
        for player in 1..=CROWD {
            live.add_player(player).unwrap();
        }
        let mut twin = restored(&live, |_| {});
        let mut dice = seed;
        let mut roll = |sides: u64| {
            // SplitMix64.
            dice = dice.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let mut mixed = dice;
            mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            (mixed ^ (mixed >> 31)) % sides
        };
        let mut sequence = 0;
        for tick in 0..240 {
            if tick % 40 == 0 {
                twin = restored(&twin, |_| {});
            }
            sequence += 1;
            for player in 1..=CROWD {
                let command = match roll(24) {
                    0 => ZoneCommand::Jump,
                    1 => ZoneCommand::Roll,
                    2 | 3 => ZoneCommand::Move {
                        forward: roll(3) as i8 - 1,
                        strafe: roll(3) as i8 - 1,
                        facing: roll(1 << 16) as u16,
                    },
                    _ => continue,
                };
                let sent = live.apply_command(player, sequence, command.clone());
                assert_eq!(twin.apply_command(player, sequence, command), sent);
            }
            live.advance_tick().unwrap();
            twin.advance_tick().unwrap();
            assert_eq!(
                twin.snapshot().unwrap(),
                live.snapshot().unwrap(),
                "seed {seed}, tick {tick}"
            );
        }
    }
}
