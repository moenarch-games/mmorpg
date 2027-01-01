//! A tiny host for the fight tests and the parity example: one fighter alone on flat ground.
//!
//! It stands in for what a zone owns: where the body is, its roll, jump and leap, the class
//! bar and the cooldowns. Its numbers are the approved demo's, so a scripted fight here can be
//! held against the same script there. It is test scaffolding, not a world: nothing in the
//! crate depends on it.
#![allow(dead_code)]

use sim_fight::figure::REFERENCE_HEIGHT;
use sim_fight::{
    Event, Facts, Fighter, Ground, Input, Kit, MoveRef, Press, Rules, SLOTS, Stand, Steer, V,
};

/// The demo's ten kits: a weapon, the class whose slots it borrows, and whether it carries a
/// shield.
pub const KITS: [(&str, &str, bool); 10] = [
    ("sword", "warden", true),
    ("bow", "ranger", false),
    ("staff", "warden", false),
    ("wand", "arcanist", false),
    ("daggers", "warden", false),
    ("greatsword", "warden", false),
    ("axes", "warden", false),
    ("sword", "warden", false),
    ("dagger", "warden", false),
    ("mace", "warden", false),
];

/// A kit's name in the parity dump: its weapon, marked when it carries a shield.
pub fn kit_label(weapon: &str, shield: bool) -> String {
    format!("{weapon}{}", if shield { "+shield" } else { "" })
}

/// The rules from the repository's `content/fight/`.
pub fn rules() -> Rules {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../content/fight");
    let read = |path: String| {
        std::fs::read_to_string(format!("{root}/{path}")).unwrap_or_else(|error| {
            panic!("content/fight/{path}: {error}");
        })
    };
    let named = |directory: &str| {
        let mut files: Vec<(String, String)> = std::fs::read_dir(format!("{root}/{directory}"))
            .expect("the directory lists")
            .map(|entry| entry.expect("an entry").file_name().into_string().unwrap())
            .filter_map(|file| Some(file.strip_suffix(".json")?.to_owned()))
            .map(|stem| {
                let text = read(format!("{directory}/{stem}.json"));
                (stem, text)
            })
            .collect();
        files.sort();
        files
    };
    fn borrowed(files: &[(String, String)]) -> Vec<(&str, &str)> {
        files
            .iter()
            .map(|(name, text)| (name.as_str(), text.as_str()))
            .collect()
    }
    let (weapons, classes) = (named("weapons"), named("classes"));
    Rules::from_json(
        &read("tuning.json".to_owned()),
        &read("motions.json".to_owned()),
        &borrowed(&weapons),
        &borrowed(&classes),
    )
    .expect("the fight data compiles")
}

const TICK: f32 = 1.0 / 60.0;
const RUN: f32 = 5.2;
const ROLL_TICKS: u16 = 36;
const ROLL_WAIT_TICKS: u16 = 97;
const ROLL_SPEED: f32 = 7.5;
const LEAP_TICKS: u16 = 30;
const JUMP_SPEED: f32 = 7.2;
const GRAVITY: f32 = 22.0;

/// One fighter on flat ground, looking level along -Z.
pub struct Host {
    pub kit: Kit,
    pub fighter: Fighter,
    pub feet: V,
    pub velocity: [f32; 2],
    pub rise: f32,
    pub grounded: bool,
    pub roll: u16,
    pub roll_wait: u16,
    pub leap: u16,
    pub bar: u16,
    pub cooling: [u32; SLOTS],
    pub hasted: bool,
    pub stunned: bool,
    /// The movement keys: right, forward.
    pub keys: [f32; 2],
    pub steer: Steer,
    /// The ticks run so far, and every event with the tick it happened in.
    pub ticks: u32,
    pub log: Vec<(u32, Event)>,
}

impl Host {
    pub fn new(kit: Kit) -> Self {
        Self {
            kit,
            fighter: Fighter::default(),
            feet: [0.0; 3],
            velocity: [0.0; 2],
            rise: 0.0,
            grounded: true,
            roll: 0,
            roll_wait: 0,
            leap: 0,
            bar: 100,
            cooling: [0; SLOTS],
            hasted: false,
            stunned: false,
            keys: [0.0; 2],
            // At rest the keys give the whole run.
            steer: Steer {
                move_share: 1.0,
                ..Steer::default()
            },
            ticks: 0,
            log: Vec::new(),
        }
    }

    pub fn stand(&self) -> Stand {
        Stand::new(self.feet, [0.0, -1.0], REFERENCE_HEIGHT)
    }

    /// Where a placed slot lands: straight ahead, on clear ground.
    pub fn ahead(&self) -> Ground {
        Ground {
            point: [self.feet[0], 0.0, self.feet[2] - 10.0],
            ok: true,
        }
    }

    /// One tick: the body moves as the last tick steered it, then the fighter ticks on the
    /// body as it now is.
    pub fn step(&mut self, presses: &[Press]) {
        self.travel();
        let facts = Facts {
            grounded: self.grounded,
            stunned: self.stunned,
            leaping: self.leap > 0,
            rolling: (self.roll > 0).then(|| 1.0 - f32::from(self.roll) / f32::from(ROLL_TICKS)),
            roll_ready: self.roll_wait == 0,
            bar: self.bar,
            cooling: self.cooling.map(|left| left > 0),
            hasted: self.hasted,
            moving: if self.grounded && self.roll == 0 {
                (self.velocity[0].hypot(self.velocity[1]) / RUN).clamp(0.0, 1.0)
            } else {
                0.0
            },
        };
        let input = Input {
            presses,
            ix: self.keys[0],
            iz: self.keys[1],
        };
        let mut events = Vec::new();
        self.steer = self.fighter.tick(&self.kit, &input, &facts, &mut events);
        for event in events {
            self.answer(event);
            self.log.push((self.ticks, event));
        }
        self.ticks += 1;
    }

    fn travel(&mut self) {
        self.roll_wait = self.roll_wait.saturating_sub(1);
        for left in &mut self.cooling {
            *left = left.saturating_sub(1);
        }
        if self.leap > 0 {
            self.leap -= 1;
            if self.leap == 0 {
                self.grounded = true;
                self.velocity = [0.0; 2];
            }
            return;
        }
        if self.roll > 0 {
            self.roll -= 1;
            self.feet[2] -= ROLL_SPEED * TICK;
            self.velocity = [0.0, -4.0];
        } else {
            let [right, forward] = self.keys;
            let keys = right.hypot(forward);
            let mut want = [0.0; 2];
            if keys > 0.0 && !self.stunned {
                let speed = RUN * self.steer.move_share / keys;
                want = [right * speed, -forward * speed];
            }
            let change = [want[0] - self.velocity[0], want[1] - self.velocity[1]];
            let most = TICK
                * if self.grounded {
                    70.0
                } else {
                    30.0 * self.steer.air_control
                };
            let scale = (most / change[0].hypot(change[1])).min(1.0);
            if scale.is_finite() {
                self.velocity[0] += change[0] * scale;
                self.velocity[1] += change[1] * scale;
            }
            self.feet[0] += self.velocity[0] * TICK;
            self.feet[2] += self.velocity[1] * TICK - self.steer.step_ahead;
        }
        self.fall();
    }

    fn fall(&mut self) {
        self.rise -= GRAVITY * TICK;
        self.feet[1] += self.rise * TICK;
        self.grounded = self.feet[1] <= 0.0;
        if self.grounded {
            self.feet[1] = 0.0;
            self.rise = 0.0;
        }
    }

    /// What the host owes each event.
    fn answer(&mut self, event: Event) {
        match event {
            Event::Began {
                mv,
                cost,
                cooldown_ms,
                lean_reach,
                ..
            } => {
                self.bar -= cost;
                if let MoveRef::Slot { slot, .. } = mv {
                    self.cooling[usize::from(slot)] = cooldown_ms * 60 / 1000;
                }
                // The look is level: the demo leans by the angle from the eyes to the camera's
                // height, a little above them, at the move's reach.
                if let Some(reach) = lean_reach {
                    let eyes = REFERENCE_HEIGHT * 0.89;
                    self.fighter
                        .set_dip((eyes - 1.72).atan2(reach).to_degrees());
                }
            }
            Event::Released { mv, .. } => {
                let ability = self.kit.mv(mv).and_then(|mv| mv.ability.as_deref());
                if ability == Some("heroic-leap") {
                    self.leap = LEAP_TICKS;
                    self.grounded = false;
                }
            }
            Event::RollGranted => {
                self.roll = ROLL_TICKS;
                self.roll_wait = ROLL_WAIT_TICKS;
            }
            Event::JumpGranted => {
                self.rise = JUMP_SPEED;
                self.grounded = false;
                self.fall();
            }
            Event::Cut { .. } | Event::Refused { .. } => {}
        }
    }
}
