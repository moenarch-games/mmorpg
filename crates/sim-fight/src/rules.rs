//! The fight data compiled for play: motions in ticks, weapons with their move tables, class
//! slots, and the [`Kit`] one fighter plays by.
//!
//! [`Rules::from_json`] takes the files' texts (this crate never opens a file) and compiles
//! every time into whole 60 Hz ticks at the data's pace ([`ticks`]). [`Rules::kit`] pairs a
//! weapon with a class: the weapon's stance, gear and moves, the class's four slots with what
//! the weapon changes in them, and each cutting move's forward reach, measured on the skeleton
//! itself. Which weapon goes with which class is the host's choice.

use std::collections::BTreeMap;

use crate::figure::{self, Channels, Ease, Gear, GearKind, Limb, Patch, STRAIGHT, Stand, channel};
use crate::motion::{Cut, Key, Motion};
use crate::source::{self, AimHelp, Reaction};
use crate::{SLOTS, TICK_HZ};

/// Milliseconds of the data files as whole ticks at `pace_percent`, rounded to the nearest
/// (a half rounds up).
#[must_use]
pub fn ticks(ms: u32, pace_percent: u16) -> u16 {
    // In f64 and in this order, so a time on a rounding edge lands where the approved demo
    // puts it.
    let exact = f64::from(ms) * f64::from(pace_percent) / 100.0 * f64::from(TICK_HZ) / 1000.0;
    let whole = (exact + 0.5).floor();
    if whole >= f64::from(u16::MAX) {
        u16::MAX
    } else {
        whole as u16
    }
}

/// The weapon's own blow, as the data states it. What it costs its target is the host's.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct Strike {
    pub damage_percent: u16,
    /// How many units one motion strikes at most.
    pub cleave: u8,
    pub reaction: Reaction,
    pub throw_cm: u32,
}

/// One move a press can begin.
#[derive(Clone, Debug, PartialEq)]
pub struct Move {
    pub motion: Motion,
    /// The weapon's own blow on what the motion's cut sweeps through.
    pub strike: Option<Strike>,
    /// The ability the motion looses at its release, or lands with on what its cut sweeps
    /// through, by the string ID the host resolves.
    pub ability: Option<String>,
    pub aim: AimHelp,
    /// Loosed this many times at once, `spread_degrees` apart.
    pub shots: u8,
    pub spread_degrees: u16,
    /// Ticks from its start until the next basic move may begin; for a charged or slot move,
    /// until any move may.
    pub recovery: u16,
    /// A hit of it gives the opening gain and opens the window.
    pub opens: bool,
    /// A charge tier alone: held longer than this many ticks, the release strikes with it.
    pub hold: u16,
    /// A weapon move, whose hits fill the class bar; a slot's move is not.
    pub basic: bool,
    /// How far ahead of a body of the reference height its cut reaches, with its step, in
    /// metres; 0 for a move that does not cut.
    pub reach: f32,
}

/// A weapon: what it is on the skeleton and the moves its basic and heavy inputs begin.
#[derive(Clone, Debug, PartialEq)]
pub struct Weapon {
    pub gear: Gear,
    /// How far its shots fly and its aim reaches, in metres.
    pub range: f32,
    /// Whether its chain looses abilities instead of striking with the weapon.
    pub ranged: bool,
    /// The basic chain: three moves, the last its finisher; none in empty hands
    /// ([`Rules::unarmed_kit`]).
    pub chain: Vec<Move>,
    pub running: Option<Move>,
    pub backing: Option<Move>,
    pub airborne: Option<Move>,
    /// The charged move's tiers, shortest hold first.
    pub charged: Vec<Move>,
}

impl Weapon {
    /// Whether a shield may be carried beside it: a weapon that strikes, held in one hand with
    /// the other free.
    #[must_use]
    pub fn takes_shield(&self) -> bool {
        let gear = &self.gear;
        !self.chain.is_empty() && !self.ranged && !gear.dual && !gear.two_handed
    }
}

/// One class slot as a kit plays it.
#[derive(Clone, Debug, PartialEq)]
pub struct Slot {
    pub plain: Move,
    /// The stronger version an opening turns the slot into.
    pub empowered: Option<Move>,
    /// Class bar spent, in percent of the bar.
    pub cost: u16,
    pub cooldown_ms: u32,
    /// Placed on the ground: the press holds a ring, the release casts where it lies.
    pub placed: bool,
}

/// The feel of commitment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Feel {
    pub pace_percent: u16,
    /// Degrees per second the body may turn toward the aim while a move winds up, and while it
    /// cuts.
    pub windup_turn: f32,
    pub cut_turn: f32,
    pub strike_move_percent: u16,
    pub air_control_percent: u16,
    pub back_move_percent: u16,
    pub strike_pitch_percent: u16,
}

/// The tuning every kit shares.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tuning {
    /// The aim help's cones, for the host's aiming: half-angles in degrees, and how far it
    /// looks in metres.
    pub magnet_degrees: u16,
    pub sticky_degrees: u16,
    pub aim_range: f32,
    /// What a basic hit, and a hit that opens, gives the class bar, in percent of the bar.
    pub gain_percent: u16,
    pub opening_gain_percent: u16,
    /// Ticks an opening lasts.
    pub opening: u16,
    /// Ticks after a chain move's recovery in which the next press continues the chain.
    pub chain_window: u16,
    pub feel: Feel,
}

/// What one fighter plays by: a weapon with a class.
#[derive(Clone, Debug, PartialEq)]
pub struct Kit {
    pub weapon_name: String,
    pub class_name: String,
    /// The pose the fighter rests in.
    pub stance: Channels,
    pub weapon: Weapon,
    /// The class's slots, in input order: [`SLOTS`] of them, or none for a kit without a
    /// class.
    pub slots: Vec<Slot>,
    pub tuning: Tuning,
    /// How near an enemy must be for the basic chain to land: the weapon's range when it is
    /// ranged, else the shortest reach of its chain, in metres.
    pub reach: f32,
}

/// A move of a kit, named by what begins it.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum MoveRef {
    /// The basic chain's move at this step, from 0.
    Chain(u8),
    /// The basic move while running forward, backing off, and in the air.
    Running,
    Backing,
    Airborne,
    /// The charged move's tier, from 0.
    Charged(u8),
    /// A class slot, from 0, in its plain or its stronger version.
    Slot {
        slot: u8,
        empowered: bool,
    },
}

impl Kit {
    /// The move `named`, if this kit has it.
    #[must_use]
    pub fn mv(&self, named: MoveRef) -> Option<&Move> {
        let weapon = &self.weapon;
        match named {
            MoveRef::Chain(step) => weapon.chain.get(usize::from(step)),
            MoveRef::Running => weapon.running.as_ref(),
            MoveRef::Backing => weapon.backing.as_ref(),
            MoveRef::Airborne => weapon.airborne.as_ref(),
            MoveRef::Charged(tier) => weapon.charged.get(usize::from(tier)),
            MoveRef::Slot { slot, empowered } => {
                let slot = self.slots.get(usize::from(slot))?;
                if empowered {
                    slot.empowered.as_ref()
                } else {
                    Some(&slot.plain)
                }
            }
        }
    }

    /// Every move of the kit with its name, in a fixed order.
    pub fn moves(&self) -> impl Iterator<Item = (MoveRef, &Move)> {
        let weapon = &self.weapon;
        let chain = (0..3).map(MoveRef::Chain);
        let states = [MoveRef::Running, MoveRef::Backing, MoveRef::Airborne];
        let charged = (0..weapon.charged.len()).map(|tier| MoveRef::Charged(tier as u8));
        let slots = (0..SLOTS).flat_map(|slot| {
            [false, true].map(|empowered| MoveRef::Slot {
                slot: slot as u8,
                empowered,
            })
        });
        chain
            .chain(states)
            .chain(charged)
            .chain(slots)
            .filter_map(|named| Some((named, self.mv(named)?)))
    }
}

/// The compiled fight data.
#[derive(Clone, Debug)]
pub struct Rules {
    pub tuning: Tuning,
    motions: BTreeMap<String, Motion>,
    stances: BTreeMap<String, Channels>,
    weapons: BTreeMap<String, (Weapon, Vec<source::SlotChange>)>,
    classes: BTreeMap<String, [source::Slot; SLOTS]>,
}

/// The data's format this crate reads.
const VERSION: u32 = 1;
/// The stance of empty hands, among `motions.json`'s stances.
const UNARMED: &str = "unarmed";

fn parse<'a, T: serde::Deserialize<'a>>(what: &str, text: &'a str) -> Result<T, String> {
    serde_json::from_str(text).map_err(|error| format!("{what}: {error}"))
}

fn version(what: &str, version: u32) -> Result<(), String> {
    if version == VERSION {
        Ok(())
    } else {
        Err(format!("{what}: version {version} is not {VERSION}"))
    }
}

impl Rules {
    /// The rules from the files' texts: `tuning.json`, `motions.json`, and each weapon and
    /// class file with its name (the file's stem).
    ///
    /// # Errors
    ///
    /// Names the file and what is wrong with it: JSON that does not parse or holds an unknown
    /// key, a motion or stance that is named but not written, a span out of order.
    pub fn from_json(
        tuning: &str,
        motions: &str,
        weapons: &[(&str, &str)],
        classes: &[(&str, &str)],
    ) -> Result<Self, String> {
        let weapons = weapons
            .iter()
            .map(|&(name, text)| Ok((name.to_owned(), parse(&format!("weapon {name}"), text)?)))
            .collect::<Result<_, String>>()?;
        let classes = classes
            .iter()
            .map(|&(name, text)| Ok((name.to_owned(), parse(&format!("class {name}"), text)?)))
            .collect::<Result<_, String>>()?;
        Self::compile(
            &parse("tuning", tuning)?,
            &parse("motions", motions)?,
            &weapons,
            &classes,
        )
    }

    /// The rules from the parsed files.
    ///
    /// # Errors
    ///
    /// As [`Self::from_json`], without the parse errors.
    pub fn compile(
        tuning: &source::Tuning,
        motions: &source::Motions,
        weapons: &BTreeMap<String, source::Weapon>,
        classes: &BTreeMap<String, source::Class>,
    ) -> Result<Self, String> {
        version("tuning", tuning.version)?;
        version("motions", motions.version)?;
        let feel = &tuning.feel;
        let pace = feel.pace_percent;
        let tuning = Tuning {
            magnet_degrees: tuning.aim.magnet_degrees,
            sticky_degrees: tuning.aim.sticky_degrees,
            aim_range: centimetres(tuning.aim.range_cm),
            gain_percent: tuning.bar.gain_percent,
            opening_gain_percent: tuning.bar.opening_gain_percent,
            opening: ticks(tuning.opening.window_ms, pace),
            chain_window: ticks(tuning.chain.window_ms, pace),
            feel: Feel {
                pace_percent: pace,
                windup_turn: f32::from(feel.windup_turn_degrees_per_second),
                cut_turn: f32::from(feel.cut_turn_degrees_per_second),
                strike_move_percent: feel.strike_move_percent,
                air_control_percent: feel.air_control_percent,
                back_move_percent: feel.back_move_percent,
                strike_pitch_percent: feel.strike_pitch_percent,
            },
        };
        let mut rules = Self {
            tuning,
            motions: BTreeMap::new(),
            stances: BTreeMap::new(),
            weapons: BTreeMap::new(),
            classes: BTreeMap::new(),
        };
        for (name, source) in &motions.motions {
            let motion = compile_motion(name, source, pace)?;
            rules.motions.insert(name.clone(), motion);
        }
        for (name, pose) in &motions.stances {
            rules
                .stances
                .insert(name.clone(), patch(pose).over(&STRAIGHT));
        }
        for (name, source) in weapons {
            let what = format!("weapon {name}");
            version(&what, source.version)?;
            if !rules.stances.contains_key(name) {
                return Err(format!("{what}: no stance is written for it"));
            }
            let weapon = rules
                .compile_weapon(source)
                .map_err(|error| format!("{what}: {error}"))?;
            for change in &source.slots {
                for motion in [&change.motion, &change.empowered_motion]
                    .into_iter()
                    .flatten()
                {
                    rules
                        .motion(motion)
                        .map_err(|error| format!("{what}: {error}"))?;
                }
            }
            if source.slots.len() > SLOTS {
                return Err(format!("{what}: it changes more than {SLOTS} slots"));
            }
            rules
                .weapons
                .insert(name.clone(), (weapon, source.slots.clone()));
        }
        for (name, source) in classes {
            let what = format!("class {name}");
            version(&what, source.version)?;
            for slot in &source.slots {
                rules
                    .compile_slot(slot)
                    .map_err(|error| format!("{what}: {error}"))?;
            }
            rules.classes.insert(name.clone(), source.slots.clone());
        }
        Ok(rules)
    }

    /// The kit of the weapon `weapon` in the hands of the class `class`, carrying a `shield`
    /// on the off arm or not.
    ///
    /// # Errors
    ///
    /// When no such weapon or class is written.
    pub fn kit(&self, weapon: &str, class: &str, shield: bool) -> Result<Kit, String> {
        let (arms, changes) = self
            .weapons
            .get(weapon)
            .ok_or_else(|| format!("{weapon:?} names no weapon"))?;
        let slots = self
            .classes
            .get(class)
            .ok_or_else(|| format!("{class:?} names no class"))?;
        let mut arms = arms.clone();
        arms.gear.shield = shield;
        // A weapon may change its class's slots: one without a shield bashes with what it has.
        // A change marked `without_shield` holds only while no shield is on the off arm.
        let slot = |index: usize| {
            let change = changes
                .get(index)
                .filter(|change| slots[index].weapon_override && !(change.without_shield && shield))
                .cloned()
                .unwrap_or_default();
            self.compile_slot(&slots[index].changed(&change))
                .map_err(|error| format!("{weapon} with {class}, slot {index}: {error}"))
        };
        let mut kit = Kit {
            weapon_name: weapon.to_owned(),
            class_name: class.to_owned(),
            stance: self.stances[weapon],
            weapon: arms,
            slots: vec![slot(0)?, slot(1)?, slot(2)?, slot(3)?],
            tuning: self.tuning,
            reach: 0.0,
        };
        measure(&mut kit);
        Ok(kit)
    }

    /// The kit of the weapon `weapon` in the hands of a fighter without a class: the weapon's
    /// own moves and no slots.
    ///
    /// # Errors
    ///
    /// When no such weapon is written.
    pub fn unclassed_kit(&self, weapon: &str, shield: bool) -> Result<Kit, String> {
        let (arms, _) = self
            .weapons
            .get(weapon)
            .ok_or_else(|| format!("{weapon:?} names no weapon"))?;
        let mut arms = arms.clone();
        arms.gear.shield = shield;
        let mut kit = Kit {
            weapon_name: weapon.to_owned(),
            class_name: String::new(),
            stance: self.stances[weapon],
            weapon: arms,
            slots: Vec::new(),
            tuning: self.tuning,
            reach: 0.0,
        };
        measure(&mut kit);
        Ok(kit)
    }

    /// The kit of a fighter whose hands hold nothing it can fight with: its body in the stance
    /// written as `unarmed` (standing straight without one), and no move. A basic, heavy or
    /// slot press begins nothing; it still rolls, jumps, flinches and falls.
    #[must_use]
    pub fn unarmed_kit(&self) -> Kit {
        Kit {
            weapon_name: String::new(),
            class_name: String::new(),
            stance: self.stances.get(UNARMED).copied().unwrap_or(STRAIGHT),
            weapon: Weapon {
                gear: Gear {
                    kind: GearKind::None,
                    length: 0.0,
                    thick: 0.0,
                    butt: 0.0,
                    dual: false,
                    two_handed: false,
                    off_grip: 0.0,
                    shield: false,
                },
                // It still looks where it aims, as far as the aim help does.
                range: self.tuning.aim_range,
                ranged: false,
                chain: Vec::new(),
                running: None,
                backing: None,
                airborne: None,
                charged: Vec::new(),
            },
            slots: Vec::new(),
            tuning: self.tuning,
            reach: 0.0,
        }
    }

    /// The weapons and the classes written, by name.
    pub fn weapons(&self) -> impl Iterator<Item = &str> {
        self.weapons.keys().map(String::as_str)
    }

    pub fn classes(&self) -> impl Iterator<Item = &str> {
        self.classes.keys().map(String::as_str)
    }

    /// The motion `name`.
    ///
    /// # Errors
    ///
    /// When no such motion is written.
    pub fn motion(&self, name: &str) -> Result<&Motion, String> {
        self.motions
            .get(name)
            .ok_or_else(|| format!("{name:?} names no motion"))
    }

    /// The pose a fighter holding the weapon `name` rests in.
    #[must_use]
    pub fn stance(&self, name: &str) -> Option<&Channels> {
        self.stances.get(name)
    }

    fn compile_move(&self, source: &source::Move, basic: bool) -> Result<Move, String> {
        if source.strike.is_none() && source.ability.is_none() {
            return Err(format!(
                "the move of {:?} names neither a strike nor an ability",
                source.motion
            ));
        }
        let pace = self.tuning.feel.pace_percent;
        Ok(Move {
            motion: self.motion(&source.motion)?.clone(),
            strike: source.strike.map(|strike| Strike {
                damage_percent: strike.damage_percent,
                cleave: strike.cleave,
                reaction: strike.reaction,
                throw_cm: strike.throw_cm,
            }),
            ability: source.ability.clone(),
            aim: source.aim,
            shots: source.shots,
            spread_degrees: source.spread_degrees,
            recovery: ticks(source.recovery_ms, pace),
            opens: source.opens,
            hold: source.hold_ms.map_or(0, |ms| ticks(ms, pace)),
            basic,
            reach: 0.0,
        })
    }

    fn compile_weapon(&self, source: &source::Weapon) -> Result<Weapon, String> {
        let basic = |source: &source::Move| self.compile_move(source, true);
        let [first, second, third] = &source.chain;
        Ok(Weapon {
            gear: gear_of(&source.gear),
            range: centimetres(source.range_cm),
            ranged: first.ability.is_some(),
            chain: vec![basic(first)?, basic(second)?, basic(third)?],
            running: source.running.as_ref().map(basic).transpose()?,
            backing: source.backing.as_ref().map(basic).transpose()?,
            airborne: source.airborne.as_ref().map(basic).transpose()?,
            charged: source.charged.iter().map(basic).collect::<Result<_, _>>()?,
        })
    }

    fn compile_slot(&self, source: &source::Slot) -> Result<Slot, String> {
        let recovery = ticks(source.recovery_ms, self.tuning.feel.pace_percent);
        let version = |ability: &str, motion: &str| -> Result<Move, String> {
            Ok(Move {
                motion: self.motion(motion)?.clone(),
                strike: None,
                ability: Some(ability.to_owned()),
                aim: source.aim,
                shots: 1,
                spread_degrees: 0,
                recovery,
                opens: false,
                hold: 0,
                basic: false,
                reach: 0.0,
            })
        };
        let stronger = source.empowered_motion.as_deref().unwrap_or(&source.motion);
        Ok(Slot {
            plain: version(&source.ability, &source.motion)?,
            empowered: source
                .empowered
                .as_deref()
                .map(|ability| version(ability, stronger))
                .transpose()?,
            cost: source.cost_percent,
            cooldown_ms: source.cooldown_ms,
            placed: source.placed,
        })
    }
}

pub(crate) fn centimetres(cm: u32) -> f32 {
    cm as f32 / 100.0
}

/// What a weapon is on the skeleton, as `gear` writes it; never a shield.
pub(crate) fn gear_of(gear: &source::Gear) -> Gear {
    Gear {
        kind: match gear.kind {
            source::GearKind::Fists => GearKind::None,
            source::GearKind::Blade => GearKind::Blade,
            source::GearKind::Axe => GearKind::Axe,
            source::GearKind::Mace => GearKind::Mace,
            source::GearKind::Club => GearKind::Club,
            source::GearKind::Staff => GearKind::Staff,
            source::GearKind::Wand => GearKind::Wand,
            source::GearKind::Bow => GearKind::Bow,
        },
        length: centimetres(gear.length_cm),
        thick: centimetres(gear.thickness_cm),
        butt: centimetres(gear.butt_cm),
        dual: gear.dual,
        two_handed: gear.two_handed,
        off_grip: gear.off_grip_cm as f32 / 100.0,
        shield: false,
    }
}

pub(crate) fn patch(pose: &source::Pose) -> Patch {
    fn one(angle: &Option<i16>) -> &[i16] {
        angle.as_slice()
    }
    fn several<const N: usize>(angles: &Option<[i16; N]>) -> &[i16] {
        angles.as_ref().map_or(&[], |angles| angles)
    }
    let named = [
        (channel::LEAN, one(&pose.lean)),
        (channel::TWIST, one(&pose.twist)),
        (channel::TILT, one(&pose.tilt)),
        (channel::SPIN, one(&pose.spin)),
        (channel::TUMBLE, one(&pose.tumble)),
        (channel::ADVANCE, one(&pose.advance)),
        (channel::HEAD, one(&pose.head)),
        (channel::MAIN_ARM, several(&pose.main_arm)),
        (channel::OFF_ARM, several(&pose.off_arm)),
        (channel::WEAPON, several(&pose.weapon)),
        (channel::MAIN_LEG, several(&pose.main_leg)),
        (channel::OFF_LEG, several(&pose.off_leg)),
        (channel::OFF_WEAPON, several(&pose.off_weapon)),
    ];
    let mut patch = Patch::default();
    for (at, angles) in named {
        for (offset, &angle) in angles.iter().enumerate() {
            patch.set(at + offset, &[f32::from(angle)]);
        }
    }
    patch
}

pub(crate) fn compile_motion(
    name: &str,
    source: &source::Motion,
    pace: u16,
) -> Result<Motion, String> {
    let length = ticks(source.ms, pace);
    let keys: Vec<Key> = source
        .keys
        .iter()
        .map(|key| Key {
            at: ticks(key.at_ms, pace),
            ease: match key.ease {
                source::Ease::Linear => Ease::Linear,
                source::Ease::In => Ease::In,
                source::Ease::Out => Ease::Out,
                source::Ease::Smooth => Ease::Smooth,
            },
            pose: patch(&key.pose),
        })
        .collect();
    if keys.windows(2).any(|pair| pair[0].at > pair[1].at) {
        return Err(format!("motion {name}: its keys are out of time order"));
    }
    let cut = source.cut.as_ref().map(|cut| Cut {
        from: ticks(cut.from_ms, pace),
        to: ticks(cut.to_ms, pace),
        limb: match cut.with {
            source::Limb::Weapon => Limb::Weapon,
            source::Limb::OffArm => Limb::OffArm,
            source::Limb::OffWeapon => Limb::OffWeapon,
            source::Limb::Both => Limb::Both,
        },
    });
    let release = source.release_ms.map(|ms| ticks(ms, pace));
    // The driver reports a cut and a release on a tick the motion still runs in.
    if let Some(cut) = cut
        && !(cut.from < cut.to && cut.to < length)
    {
        return Err(format!(
            "motion {name}: its cut must begin before it ends, and end before the motion does"
        ));
    }
    if release.is_some_and(|release| release >= length) {
        return Err(format!("motion {name}: its release is not before its end"));
    }
    Ok(Motion {
        clip: None,
        name: name.to_owned(),
        ticks: length,
        keys,
        cut,
        release,
        thrown: source.release_from == source::ReleaseFrom::MainHand,
        step: source.step_cm as f32 / 100.0,
    })
}

/// How far ahead of the body each cutting move of `kit` reaches: the motion is played on a
/// body of the reference height at rest, and the farthest point of its striking limb taken,
/// with as much of the motion's step as the body has made by then.
pub(crate) fn measure(kit: &mut Kit) {
    let (stance, gear) = (kit.stance, kit.weapon.gear);
    let stand = Stand::new([0.0; 3], [0.0, 1.0], figure::REFERENCE_HEIGHT);
    let reach = |motion: &Motion| {
        let Some(cut) = motion.cut else { return 0.0 };
        let mut best: f32 = 0.0;
        for tick in cut.from..=cut.to {
            let pose = motion.pose(&stance, f32::from(tick));
            let (stepped, parts) = if let Some(clip) = motion.clip {
                (
                    (0..tick).map(|t| clip.travel(t)).sum::<f32>(),
                    clip.parts(tick, 0., &stand, &gear),
                )
            } else {
                (
                    motion.step * f32::from(tick) / f32::from(cut.to),
                    figure::parts(&pose, &stand, &gear),
                )
            };
            for line in parts.limb(cut.limb).iter() {
                for point in line {
                    best = best.max(point[2] + stepped);
                }
            }
        }
        best
    };
    let weapon = &mut kit.weapon;
    let states = [
        &mut weapon.running,
        &mut weapon.backing,
        &mut weapon.airborne,
    ];
    let basic = weapon
        .chain
        .iter_mut()
        .chain(states.into_iter().flatten())
        .chain(&mut weapon.charged);
    let slots = kit
        .slots
        .iter_mut()
        .flat_map(|slot| core::iter::once(&mut slot.plain).chain(&mut slot.empowered));
    for mv in basic.chain(slots) {
        mv.reach = reach(&mv.motion);
    }
    kit.reach = if weapon.ranged {
        weapon.range
    } else {
        weapon
            .chain
            .iter()
            .map(|mv| mv.reach)
            .fold(f32::INFINITY, f32::min)
    };
}
