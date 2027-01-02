//! A move goes where the reticle points, while the keys walk from the camera (#2098, Atlas
//! 5.2.i2098), and a blow lands on what the reticle is on (#2153, Atlas 5.2.i2153). The fighter
//! is driven as the clients drive it: a camera beside its shoulder that a hand turns onto the
//! enemy, a movement command along the camera every tick, and the aim beside it while the
//! fighter reads one.
use crate::support;

use std::collections::BTreeMap;
use std::sync::Arc;

use mmorpg_core::sim_fight::MoveRef;
use mmorpg_core::{
    CanonicalZoneSnapshot, EntityRef, Equipment, FightAim, FightInput, ItemId, PlayerClass,
    ZoneCommand, ZoneContent, ZoneEvent, ZoneSimulation, trig,
};
use mmorpg_greyhaven::sandbox;
use support::classes;

/// The clients' camera (`mmorpg-client-model`'s `camera`): how far its pivot stands right of the
/// character and above its middle, how far behind the pivot the eye is, in units, and how far up
/// and down it looks, in radians.
const SHOULDER: f32 = 65.0;
const ABOVE: f32 = 60.0;
const BEHIND: f32 = 350.0;
const LOOKS: [f32; 2] = [-1.0, 1.2];
/// The most a hand turns the camera in a tick, in radians.
const HAND: f32 = 0.12;
/// Yaw units of a degree.
const DEGREE: f32 = 65_536.0 / 360.0;

/// A level 4 enemy, or the nearest level it comes in.
fn fight(name: &str, count: u8, distance: u16) -> Arc<ZoneContent> {
    spawn(name, 4, count, distance)
}

/// `count` enemies named `name` ahead of the fighter, on the bodies and moves the world plays.
fn spawn(name: &str, level: u8, count: u8, distance: u16) -> Arc<ZoneContent> {
    let (template, _, [low, high]) = sandbox::opponent_templates()
        .into_iter()
        .find(|(_, other, _)| other == name)
        .expect("a Greyhaven creature");
    let opponents = [sandbox::Opponent {
        template,
        level: level.clamp(low, high),
        count,
        distance,
        bearing: 0,
    }];
    sandbox::content_with_clips(&opponents, true, true).expect("a sandbox fight")
}

/// A yaw as an angle in radians, and back.
fn radians(yaw: u16) -> f32 {
    f32::from(yaw) / DEGREE / 180.0 * core::f32::consts::PI
}

/// How far `yaw` lies off `from`, in degrees.
fn off(yaw: u16, from: u16) -> f32 {
    f32::from(yaw.wrapping_sub(from) as i16) / DEGREE
}

/// One of a fighter's moves.
#[derive(Clone, Copy, Debug)]
struct Blow {
    mv: MoveRef,
    /// It hurt an enemy.
    hit: bool,
    /// While it cut, an enemy the camera was on stood in front of the fighter within its reach,
    /// and not over its head, where a bat hovers out of every sword's reach.
    fair: bool,
}

/// One client: its camera, its keys and what its zone answers.
struct Client {
    zone: ZoneSimulation,
    sequence: u32,
    /// The camera's heading and how far down it looks, in radians.
    look: [f32; 2],
    /// Where the centred reticle points, as the zone reads it from the fighter.
    aim: FightAim,
    keys: (i8, i8),
    /// The fighter's blows that hurt an enemy.
    blows: usize,
    /// The move in progress and how far into it the fighter was in the last tick.
    doing: Option<(MoveRef, u16)>,
    /// Every move begun.
    begun: Vec<Blow>,
}

impl Client {
    /// A level 6 fighter before enemies that begin no attack for a long while.
    fn new(content: Arc<ZoneContent>, class: PlayerClass) -> Self {
        Self::at_level(content, class, 6, 7, 6_000)
    }

    /// A fighter of `class` with its starter items whose enemies wait `calm` ticks to attack.
    fn at_level(
        content: Arc<ZoneContent>,
        class: PlayerClass,
        level: u8,
        seed: u64,
        calm: u16,
    ) -> Self {
        let mut zone = ZoneSimulation::with_world_seed(sandbox::ZONE_ID, content, seed).unwrap();
        zone.add_player(1).unwrap();
        let zone = classes::at_level(zone, 1, level);
        let mut state = zone.snapshot().unwrap();
        let [x, z] = sandbox::START;
        state.players[0].position = [x as f32, 90.0, z as f32];
        state.players[0].facing = sandbox::START_FACING;
        for creature in &mut state.creatures {
            creature.swing_timer = calm;
        }
        let zone = ZoneSimulation::from_snapshot(state, Arc::clone(zone.content())).unwrap();
        let mut client = Self {
            zone,
            sequence: 0,
            look: [radians(sandbox::START_FACING), 0.12],
            aim: FightAim::default(),
            keys: (0, 0),
            blows: 0,
            doing: None,
            begun: Vec::new(),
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

    /// Changes the zone's state as a set-up.
    fn set_up(&mut self, edit: impl FnOnce(&mut CanonicalZoneSnapshot)) {
        let mut state = self.zone.snapshot().unwrap();
        edit(&mut state);
        self.zone = ZoneSimulation::from_snapshot(state, Arc::clone(self.zone.content())).unwrap();
    }

    /// Puts catalog `items` in the main and the off hand, or empties them.
    fn arm(&mut self, items: [Option<u32>; 2]) {
        self.set_up(|state| {
            let mut slots = *state.players[0].equipment.slots();
            slots[..2].copy_from_slice(&items.map(|item| item.map(ItemId::new)));
            state.players[0].equipment = Equipment::from_slots(slots).unwrap();
        });
    }

    fn player(&self) -> [f32; 3] {
        self.zone.snapshot().unwrap().players[0].position
    }

    fn facing(&self) -> u16 {
        self.zone.snapshot().unwrap().players[0].facing
    }

    /// The nearest enemy alive.
    fn enemy(&self) -> Option<[f32; 3]> {
        let state = self.zone.snapshot().unwrap();
        let [x, _, z] = state.players[0].position;
        let away = |at: [f32; 3]| libm::hypotf(at[0] - x, at[2] - z);
        state
            .creatures
            .iter()
            .filter(|one| one.health > 0)
            .map(|one| one.position)
            .min_by(|&a, &b| away(a).total_cmp(&away(b)))
    }

    /// The camera's heading.
    fn camera(&self) -> u16 {
        let yaw = self.look[0];
        trig::yaw_from_vector(
            (libm::sinf(yaw) * 10_000.0) as i32,
            (libm::cosf(yaw) * 10_000.0) as i32,
        )
        .unwrap()
    }

    /// Turns the camera toward `target` for one tick, as a player's hand does, and reads the
    /// reticle.
    fn steer(&mut self, target: [f32; 3]) {
        let eye = self.eye();
        let line: [f32; 3] = core::array::from_fn(|i| target[i] - eye[i]);
        let turn = libm::atan2f(line[0], line[2]) - self.look[0];
        let turn = libm::atan2f(libm::sinf(turn), libm::cosf(turn));
        let tilt = libm::atan2f(-line[1], libm::hypotf(line[0], line[2])) - self.look[1];
        self.look[0] += (turn * 0.5).clamp(-HAND, HAND);
        self.look[1] = (self.look[1] + (tilt * 0.5).clamp(-HAND, HAND)).clamp(LOOKS[0], LOOKS[1]);
        let (eye, ahead) = (self.eye(), self.ahead());
        let toward = core::array::from_fn(|i| eye[i] + ahead[i] * 1_000.0);
        self.aim = self.zone.fight_reticle(1, eye, toward).expect("a reticle");
    }

    /// The direction the camera looks in.
    fn ahead(&self) -> [f32; 3] {
        let [yaw, down] = self.look;
        let level = libm::cosf(down);
        [
            libm::sinf(yaw) * level,
            -libm::sinf(down),
            libm::cosf(yaw) * level,
        ]
    }

    /// The camera's eye, behind a pivot over the character's right shoulder.
    fn eye(&self) -> [f32; 3] {
        let ([x, y, z], yaw) = (self.player(), self.look[0]);
        let pivot = [
            x - libm::cosf(yaw) * SHOULDER,
            y + ABOVE,
            z + libm::sinf(yaw) * SHOULDER,
        ];
        let ahead = self.ahead();
        core::array::from_fn(|i| pivot[i] - ahead[i] * BEHIND)
    }

    /// Turns the camera until its centre lies on `target`.
    fn look_at(&mut self, target: [f32; 3]) {
        for _ in 0..200 {
            self.steer(target);
        }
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
            facing: self.camera(),
        });
        self.zone.advance_tick().unwrap();
        let doing = self.zone.fight_tell(1).and_then(|tell| tell.doing);
        if let Some((mv, at)) = doing
            && self
                .doing
                .is_none_or(|(before, was)| before != mv || at <= was)
        {
            self.begun.push(Blow {
                mv,
                hit: false,
                fair: false,
            });
        }
        self.doing = doing;
        let events = self.zone.snapshot_for_player(1).unwrap().events;
        let hits = events
            .iter()
            .filter(|event| {
                matches!(
                    event,
                    ZoneEvent::DamageDealt {
                        source: EntityRef::Player(1),
                        target: EntityRef::Creature(_),
                        ..
                    }
                )
            })
            .count();
        self.blows += hits;
        let fair = self.before_the_blade();
        if let Some(blow) = self.begun.last_mut() {
            blow.hit |= hits > 0;
            blow.fair |= fair;
        }
    }

    /// `count` ticks with the reticle kept on the nearest enemy.
    fn track(&mut self, count: u32) {
        for _ in 0..count {
            if let Some(enemy) = self.enemy() {
                self.steer(enemy);
            }
            self.tick();
        }
    }

    /// Whether a limb of the fighter cuts now and the nearest enemy is where it could be met.
    fn before_the_blade(&self) -> bool {
        let cuts = self
            .zone
            .fight_skeleton(1)
            .is_some_and(|skeleton| !skeleton.swept.is_empty());
        let (true, Some([x, y, z])) = (cuts, self.enemy()) else {
            return false;
        };
        let at = self.player();
        let yaw = radians(self.facing());
        let (x, z) = (x - at[0], z - at[2]);
        let ahead = x * libm::sinf(yaw) + z * libm::cosf(yaw);
        let away = libm::hypotf(x, z);
        ahead > away * 0.7 && away < 130.0 && y - (at[1] - 90.0) < 190.0
    }

    fn begun(&self) -> bool {
        self.zone.fight_tell(1).unwrap().doing.is_some()
    }
}

/// Hits, fair blows ([`Blow::fair`]) and all blows by move.
type Tally = BTreeMap<String, [u32; 3]>;

fn count(tally: &mut Tally, blows: &[Blow]) {
    for blow in blows {
        let one = tally.entry(format!("{:?}", blow.mv)).or_default();
        one[0] += u32::from(blow.hit);
        one[1] += u32::from(blow.hit || blow.fair);
        one[2] += 1;
    }
}

/// Fights as the play-test of 2027-01-01 fought them (#2153): a level 1 fighter with its class's
/// starter walks up to the nearest enemy and holds attack with the reticle on it, and the
/// enemies fight back. How many fights it won, and the hits of its blows by move.
fn hold_attack(
    class: PlayerClass,
    (name, level, enemies): (&str, u8, u8),
    near: f32,
    fights: u16,
) -> (u16, Tally) {
    let (mut won, mut tally) = (0, Tally::new());
    for fight in 0..fights {
        let content = spawn(name, level, enemies, 600 + 30 * (fight % 5));
        let mut client = Client::at_level(content, class, 1, 7 + u64::from(fight), 0);
        let mut held = false;
        for _ in 0..90 * 60 {
            let Some(enemy) = client.enemy() else {
                won += 1;
                break;
            };
            let state = client.zone.snapshot().unwrap();
            if state.players[0].combat.health == 0 {
                break;
            }
            client.steer(enemy);
            let [x, _, z] = state.players[0].position;
            let away = libm::hypotf(enemy[0] - x, enemy[2] - z);
            client.keys = (i8::from(away > near + 25.0), 0);
            if (away < near + 100.0) != held {
                held = !held;
                client.press(if held {
                    FightInput::Basic
                } else {
                    FightInput::BasicUp
                });
            }
            client.tick();
        }
        count(&mut tally, &client.begun);
    }
    println!("{class:?} against {enemies} {name}: won {won} of {fights}, {tally:?}");
    (won, tally)
}

/// A level 1 fighter of every melee class who only holds attack beats two rats at its feet: no blow
/// goes over the one in front of it.
#[test]
fn whoever_only_holds_attack_beats_two_rats() {
    for (class, near) in [
        (PlayerClass::Warden, 170.0),
        (PlayerClass::Cleric, 160.0),
        (PlayerClass::Druid, 200.0),
        (PlayerClass::Rogue, 140.0),
    ] {
        let (won, tally) = hold_attack(class, ("Grain Rat", 1, 2), near, 15);
        assert!(won >= 14, "{class:?} won {won} of 15");
        for (mv, [hits, fair, _]) in tally {
            assert!(hits * 20 >= fair * 19, "{class:?} {mv}: {hits} of {fair}");
        }
    }
}

/// A level 1 Warden who only holds attack beats a level 3 bat. Half the time it hovers over its
/// head, and at its chest a chop passes beyond it, but the other blows meet it.
#[test]
fn a_warden_who_only_holds_attack_beats_a_bat() {
    let (won, tally) = hold_attack(PlayerClass::Warden, ("Cave Bat", 3, 1), 170.0, 10);
    assert!(won >= 9, "{won} of 10");
    for (mv, [hits, fair, _]) in tally {
        let least = match mv.as_str() {
            "Chain(1)" => 10,
            "Chain(2)" => 4,
            _ => 17,
        };
        assert!(hits * 20 >= fair * least, "{mv}: {hits} of {fair}");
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
                // A strike turns to the enemy the reticle is on, a shot to the reticle.
                let goal = if class == PlayerClass::Warden {
                    let ([x, _, z], [from_x, _, from_z]) =
                        (client.enemy().expect("an enemy"), client.player());
                    trig::yaw_from_vector((x - from_x) as i32, (z - from_z) as i32).unwrap()
                } else {
                    client.aim.yaw
                };
                let off = off(client.facing(), goal);
                assert!(
                    off.abs() < 6.0,
                    "{class:?} move {begun} began {off} degrees off"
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
    let (camera, aim) = (client.camera(), client.aim);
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

/// Every melee weapon lands each blow of a held chain, its running blow and both charges on the man,
/// wolf or rat under the reticle at the distances fights happen at: no blade passes beside or over
/// the body its move is aimed at. The Warden's sword comes with its buckler, as the class holds it.
#[test]
fn every_melee_weapon_lands_every_blow_on_what_the_reticle_is_on() {
    // Catalog items of each melee fight weapon; none are the fists.
    let weapons = [
        ("sword and buckler", [Some(62), Some(66)]),
        ("sword", [Some(62), None]),
        ("dagger", [Some(2), None]),
        ("daggers", [Some(68), None]),
        ("mace", [Some(64), None]),
        ("axes", [Some(69), None]),
        ("fists", [None, None]),
        ("spear", [Some(23), None]),
        ("staff", [Some(65), None]),
        ("maul", [Some(33), None]),
        ("greataxe", [Some(34), None]),
        ("greatsword", [Some(35), None]),
    ];
    // The press, how long it is held (a charge past the hold of the first tier or the full one),
    // and the blows it gives.
    let blows = [
        ("chain", FightInput::Basic, FightInput::BasicUp, 150, 3),
        ("running", FightInput::Basic, FightInput::BasicUp, 3, 1),
        ("charged", FightInput::Hold, FightInput::Release, 60, 1),
        ("full", FightInput::Hold, FightInput::Release, 130, 1),
    ];
    let mut missed = Vec::new();
    for (enemy, distances) in [
        ("Redbrand Horn Scout", [80, 100, 120]),
        ("Timber Wolf", [80, 100, 120]),
        ("Grain Rat", [65, 80, 100]),
    ] {
        for (weapon, items) in weapons {
            for (blow, down, up, held, count) in blows {
                for distance in distances {
                    let runs = blow == "running";
                    // A run begins further out.
                    let start = distance + if runs { 400 } else { 0 };
                    let content = fight(enemy, 1, start);
                    let mut client = Client::at_level(content, PlayerClass::Warden, 1, 7, 6_000);
                    client.arm(items);
                    let whole = client.zone.snapshot().unwrap().creatures[0].health;
                    client.track(20);
                    if runs {
                        client.keys = (1, 0);
                        for _ in 0..120 {
                            let ([x, _, z], [to_x, _, to_z]) =
                                (client.player(), client.enemy().expect("an enemy"));
                            if libm::hypotf(to_x - x, to_z - z)
                                < f32::from(distance.min(100)) + 40.0
                            {
                                break;
                            }
                            client.track(1);
                        }
                    }
                    client.begun.clear();
                    client.press(down);
                    for _ in 0..held {
                        client.track(1);
                        // The enemy heals, so that a whole chain is fought.
                        if client.blows > 0 {
                            client.blows = 0;
                            client.set_up(|state| state.creatures[0].health = whole);
                        }
                    }
                    client.press(up);
                    client.keys = (0, 0);
                    client.track(80);
                    client.begun.truncate(count);
                    // A chain may fell a rat before its last blow.
                    let lands =
                        client.begun[0].hit && client.begun.iter().all(|one| one.hit || !one.fair);
                    if client.begun.len() < count || !lands {
                        let begun = &client.begun;
                        missed.push(format!(
                            "{weapon} {blow}: {enemy} at {distance} cm {begun:?}"
                        ));
                    }
                }
            }
        }
    }
    assert!(missed.is_empty(), "{missed:#?}");
}
