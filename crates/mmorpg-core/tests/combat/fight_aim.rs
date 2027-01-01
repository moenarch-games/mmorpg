//! A move goes where the reticle points, while the keys walk from the camera (#2098, Atlas
//! 5.2.i2098). The fighter is driven as the clients drive it: a camera beside its shoulder with
//! the reticle on the enemy, a movement command along the camera every tick, and the aim beside
//! it while the fighter reads one.
use crate::support;

use std::sync::Arc;

use mmorpg_core::{
    CreatureId, EntityRef, Equipment, FightAim, FightInput, ItemId, PlayerClass, ZoneCommand,
    ZoneContent, ZoneEvent, ZoneSimulation, trig,
};
use mmorpg_greyhaven::sandbox;
use support::classes;

const ENEMY: EntityRef = EntityRef::Creature(CreatureId::new(1));
/// How far the camera stands right of the character, above its middle and behind, in units.
const SHOULDER: f32 = 65.0;
const ABOVE: f32 = 60.0;
const BEHIND: f32 = 400.0;
/// Yaw units of a degree.
const DEGREE: f32 = 65_536.0 / 360.0;

fn fight(name: &str, count: u8, distance: u16) -> Arc<ZoneContent> {
    let (template, _, [low, high]) = sandbox::opponent_templates()
        .into_iter()
        .find(|(_, other, _)| other == name)
        .expect("a Greyhaven creature");
    let opponents = [sandbox::Opponent {
        template,
        level: 4_u8.clamp(low, high),
        count,
        distance,
        bearing: 0,
    }];
    sandbox::content_with(&opponents, true).expect("a sandbox fight")
}

/// A yaw as an angle in radians, and back.
fn radians(yaw: u16) -> f32 {
    f32::from(yaw) / DEGREE / 180.0 * core::f32::consts::PI
}

/// How far `yaw` lies off `from`, in degrees.
fn off(yaw: u16, from: u16) -> f32 {
    f32::from(yaw.wrapping_sub(from) as i16) / DEGREE
}

/// One client: its camera, its keys and what its zone answers.
struct Client {
    zone: ZoneSimulation,
    sequence: u32,
    /// The camera's heading.
    camera: u16,
    /// Where the centred reticle points, as the zone reads it from the fighter.
    aim: FightAim,
    keys: (i8, i8),
    blows: usize,
}

impl Client {
    fn new(content: Arc<ZoneContent>, class: PlayerClass) -> Self {
        let mut zone = ZoneSimulation::with_world_seed(sandbox::ZONE_ID, content, 7).unwrap();
        zone.add_player(1).unwrap();
        let zone = classes::at_level(zone, 1, 6);
        let mut state = zone.snapshot().unwrap();
        let [x, z] = sandbox::START;
        state.players[0].position = [x as f32, 90.0, z as f32];
        state.players[0].facing = sandbox::START_FACING;
        // The enemy stands: it begins no attack for a long while.
        for creature in &mut state.creatures {
            creature.swing_timer = 6_000;
        }
        let zone = ZoneSimulation::from_snapshot(state, Arc::clone(zone.content())).unwrap();
        let mut client = Self {
            zone,
            sequence: 0,
            camera: sandbox::START_FACING,
            aim: FightAim::default(),
            keys: (0, 0),
            blows: 0,
        };
        client.send(ZoneCommand::ChooseClass {
            class: class.code(),
            sex: 0,
        });
        client.tick();
        client
    }

    fn send(&mut self, command: ZoneCommand) {
        self.sequence += 1;
        self.zone.apply_command(1, self.sequence, command).unwrap();
    }

    /// Puts catalog item `item` alone in the hands, or empties them.
    fn arm(&mut self, item: Option<u32>) {
        let mut state = self.zone.snapshot().unwrap();
        let mut slots = *state.players[0].equipment.slots();
        slots[..2].copy_from_slice(&[item.map(ItemId::new), None]);
        state.players[0].equipment = Equipment::from_slots(slots).unwrap();
        self.zone = ZoneSimulation::from_snapshot(state, Arc::clone(self.zone.content())).unwrap();
    }

    fn player(&self) -> [f32; 3] {
        self.zone.snapshot().unwrap().players[0].position
    }

    fn facing(&self) -> u16 {
        self.zone.snapshot().unwrap().players[0].facing
    }

    fn enemy(&self) -> [f32; 3] {
        self.zone.snapshot().unwrap().creatures[0].position
    }

    /// Turns the camera until its centre lies on `target`, as a player's hand does.
    fn look_at(&mut self, target: [f32; 3]) {
        let [x, y, z] = self.player();
        let mut yaw = libm::atan2f(target[0] - x, target[2] - z);
        let mut pivot = [x, y + ABOVE, z];
        for _ in 0..200 {
            // The character's right is the heading turned back a quarter.
            pivot = [
                x - libm::cosf(yaw) * SHOULDER,
                y + ABOVE,
                z + libm::sinf(yaw) * SHOULDER,
            ];
            yaw = libm::atan2f(target[0] - pivot[0], target[2] - pivot[2]);
        }
        self.camera = trig::yaw_from_vector(
            (libm::sinf(yaw) * 10_000.0) as i32,
            (libm::cosf(yaw) * 10_000.0) as i32,
        )
        .unwrap();
        let line: [f32; 3] = core::array::from_fn(|i| target[i] - pivot[i]);
        let length = line.iter().map(|n| n * n).sum::<f32>().sqrt();
        let eye = core::array::from_fn(|i| pivot[i] - line[i] / length * BEHIND);
        self.aim = self.zone.fight_reticle(1, eye, target).expect("a reticle");
    }

    fn press(&mut self, input: FightInput) {
        let aim = self.aim;
        self.send(ZoneCommand::Fight { input, aim });
    }

    /// One tick as a client plays it: the aim while the fighter reads it, then the movement.
    fn tick(&mut self) {
        if self.zone.fight_view(1).is_some_and(|view| view.aiming) {
            self.press(FightInput::Aim);
        }
        let (forward, strafe) = self.keys;
        self.send(ZoneCommand::Move {
            forward,
            strafe,
            facing: self.camera,
        });
        self.zone.advance_tick().unwrap();
        let events = self.zone.snapshot_for_player(1).unwrap().events;
        self.blows += events
            .iter()
            .filter(
                |event| matches!(event, ZoneEvent::DamageDealt { target, .. } if *target == ENEMY),
            )
            .count();
    }

    /// `count` ticks with the reticle kept on the enemy.
    fn track(&mut self, count: u32) {
        for _ in 0..count {
            self.look_at(self.enemy());
            self.tick();
        }
    }

    fn begun(&self) -> bool {
        self.zone.fight_tell(1).unwrap().doing.is_some()
    }
}

/// The reticle on a standing enemy hits it, from contact to twelve metres: a swing or a shot on
/// one press, and a charged one.
#[test]
fn the_reticle_on_a_standing_enemy_hits_it_at_every_distance() {
    let mut missed = Vec::new();
    let reached: [(PlayerClass, &[u16]); 6] = [
        (PlayerClass::Cleric, &[100, 130]),
        (PlayerClass::Rogue, &[100]),
        (PlayerClass::Warden, &[100, 150]),
        (PlayerClass::Ranger, &[100, 300, 500, 800, 1_200]),
        (PlayerClass::Arcanist, &[100, 300, 500, 800, 1_200]),
        (PlayerClass::Necromancer, &[300, 800]),
    ];
    for (class, distances) in reached {
        for &distance in distances {
            for charged in [false, true] {
                let mut client = Client::new(fight("Redbrand Horn Scout", 1, distance), class);
                client.track(20);
                let (down, up, held) = if charged {
                    (FightInput::Hold, FightInput::Release, 45)
                } else {
                    (FightInput::Basic, FightInput::BasicUp, 3)
                };
                client.press(down);
                client.track(held);
                client.press(up);
                client.track(110);
                if client.blows == 0 {
                    missed.push((class, distance, charged));
                }
            }
        }
    }
    assert!(missed.is_empty(), "{missed:?}");
}

/// A held chain follows the reticle blow by blow while the enemy goes round the fighter: the
/// player circles it, turning and walking all the time.
#[test]
fn every_blow_of_a_held_chain_follows_the_reticle_round() {
    for (class, distance) in [
        (PlayerClass::Warden, 130),
        (PlayerClass::Ranger, 400),
        (PlayerClass::Arcanist, 400),
    ] {
        let mut client = Client::new(fight("Redbrand Horn Scout", 1, distance), class);
        client.track(20);
        client.press(FightInput::Basic);
        client.keys = (0, 1);
        let (mut begun, mut before, mut turned) = (0, None, 0.0_f32);
        let first = client.aim.yaw;
        for _ in 0..360 {
            client.track(1);
            let doing = client.zone.fight_tell(1).unwrap().doing.map(|(mv, _)| mv);
            if doing.is_some() && doing != before {
                begun += 1;
                let facing = client.facing();
                assert!(
                    off(facing, client.aim.yaw).abs() < 6.0,
                    "{class:?} move {begun} began {} degrees off",
                    off(facing, client.aim.yaw)
                );
            }
            before = doing;
            turned = turned.max(off(client.aim.yaw, first).abs());
            if client.zone.snapshot().unwrap().creatures[0].health == 0 {
                break;
            }
        }
        assert!(begun >= 4, "{class:?} began {begun} moves");
        assert!(turned > 25.0, "{class:?} went round {turned} degrees");
        assert!(
            client.blows + 1 >= begun,
            "{class:?} landed {} of {begun}",
            client.blows
        );
    }
}

/// A press that waits for the move before it begins where the reticle has moved to by then.
#[test]
fn a_queued_press_begins_where_the_reticle_is_by_then() {
    let mut client = Client::new(fight("Redbrand Horn Scout", 1, 1_200), PlayerClass::Warden);
    client.track(20);
    let start = client.aim.yaw;
    client.press(FightInput::Basic);
    client.press(FightInput::BasicUp);
    client.tick();
    let first = client.zone.fight_tell(1).unwrap().doing;
    client.press(FightInput::Basic);
    client.press(FightInput::BasicUp);
    let [x, y, z] = client.player();
    for _ in 0..200 {
        // The hand turns to a point a quarter turn left of the first.
        let side = radians(start.wrapping_add(16_384));
        client.look_at([
            x + libm::sinf(side) * 300.0,
            y,
            z + libm::cosf(side) * 300.0,
        ]);
        client.tick();
        let doing = client.zone.fight_tell(1).unwrap().doing;
        if doing.map(|(mv, _)| mv) != first.map(|(mv, _)| mv) && doing.is_some() {
            assert!(off(client.facing(), client.aim.yaw).abs() < 3.0);
            assert!(off(client.facing(), start) > 80.0);
            return;
        }
    }
    panic!("the queued press never began");
}

/// The keys walk from the camera, however far off it the reticle lies, and the body turns back
/// to the way it walks once the fight is over.
#[test]
fn the_keys_walk_from_the_camera_while_the_body_fights_along_the_reticle() {
    let mut client = Client::new(fight("Redbrand Horn Scout", 1, 1_200), PlayerClass::Ranger);
    // Something right in front of the shoulder: the reticle's yaw is far off the camera's.
    let [x, y, z] = client.player();
    let ahead = radians(sandbox::START_FACING);
    let near = [
        x + libm::sinf(ahead) * 90.0,
        y,
        z + libm::cosf(ahead) * 90.0,
    ];
    client.look_at(near);
    let (camera, aim) = (client.camera, client.aim);
    assert!(
        off(aim.yaw, camera).abs() > 20.0,
        "{}",
        off(aim.yaw, camera)
    );
    let heading = |client: &mut Client, ticks: u32| {
        let from = client.player();
        for _ in 0..ticks {
            client.tick();
        }
        let to = client.player();
        trig::yaw_from_vector((to[0] - from[0]) as i32, (to[2] - from[2]) as i32).expect("a walk")
    };
    client.press(FightInput::Hold);
    client.keys = (1, 0);
    client.tick();
    let walked = heading(&mut client, 40);
    assert!(off(walked, camera).abs() < 2.0, "{}", off(walked, camera));
    assert!(off(client.facing(), aim.yaw).abs() < 1.0, "the body aims");
    // Called off: nothing is attacked, so the body turns to where it walks.
    client.press(FightInput::Cancel);
    let walked = heading(&mut client, 40);
    assert!(off(walked, camera).abs() < 2.0, "{}", off(walked, camera));
    assert!(!client.begun());
    assert_eq!(client.facing(), camera, "the body faces its walk again");
}

/// Every melee weapon's opening blow, charged blow and full charge land on the man or wolf under the
/// reticle at fighting distance: no blade passes beside the body its move is aimed at.
#[test]
fn every_melee_weapon_lands_its_basic_and_both_charges_at_fighting_distance() {
    // A catalog item of each melee fight weapon; no item is the fists.
    let weapons = [
        ("sword", Some(62)),
        ("dagger", Some(2)),
        ("daggers", Some(68)),
        ("mace", Some(64)),
        ("axes", Some(69)),
        ("fists", None),
        ("spear", Some(23)),
        ("staff", Some(65)),
        ("maul", Some(33)),
        ("greataxe", Some(34)),
        ("greatsword", Some(35)),
    ];
    // How long the charge is held: past the first tier's hold and past the full one's.
    let blows = [("basic", None), ("charged", Some(60)), ("full", Some(130))];
    let mut missed = Vec::new();
    for enemy in ["Redbrand Horn Scout", "Timber Wolf"] {
        for distance in [80, 100, 120] {
            let content = fight(enemy, 1, distance);
            for (weapon, item) in weapons {
                for (blow, hold) in blows {
                    let mut client = Client::new(Arc::clone(&content), PlayerClass::Warden);
                    client.arm(item);
                    client.track(20);
                    if let Some(hold) = hold {
                        client.press(FightInput::Hold);
                        client.track(hold);
                        client.press(FightInput::Release);
                    } else {
                        client.press(FightInput::Basic);
                        client.track(3);
                        client.press(FightInput::BasicUp);
                    }
                    client.track(80);
                    if client.blows == 0 {
                        missed.push(format!("{weapon} {blow}: {enemy} at {distance} cm"));
                    }
                }
            }
        }
    }
    assert!(missed.is_empty(), "{missed:#?}");
}
