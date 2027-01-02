//! Foes (#1916, Atlas 5.2.i1916): the creatures that fight on a skeleton, as the approved demo
//! has them. A humanoid foe (the bandit, the brute) is the fighter's skeleton holding a club,
//! and its attacks are motions of `motions.json` whose cut strikes with the club's line; the
//! brute's heavy smash shows a ring on the ground from its start and lands it as the cut ends.
//! A wolf has eight capsules in the demo and thirteen on the sampled rig. Its one
//! attack is a lunge: it crouches (the tell), springs along its facing and bites with its head.
//!
//! As with a [`crate::Fighter`], this crate owns what the body *does* and its host owns where
//! it is and what a hit costs. The host also owns *when* a foe attacks: its own AI picks the
//! target, closes in to the foe's reach ([`FoeKind::reach`]), waits out the cooldown
//! ([`FoeKind::cooldown`]), chooses the heavy attack by [`FoeKind::heavy_percent`] and calls
//! [`Foe::begin`]. From there, each tick:
//!
//! 1. [`Foe::steer`] says how fast the body may turn toward its target this tick and how far the
//!    attack carries it along its facing; the host turns it;
//! 2. [`Foe::tick`] with where the body now stands moves the attack on and reports what lands:
//!    a cut ([`FoeEvent::Cut`]: the host samples [`Foe::limb_line`] and strikes what it touches,
//!    [`crate::sweep::touch`]), a bite ([`FoeEvent::Bite`]: the head, [`Foe::head`], against its
//!    prey's capsules) or a ring ([`FoeEvent::Ring`]: what stands on the ground inside it);
//! 3. the host carries the body the steer's way and answers the events, one unit an attack
//!    ([`Foe::may_strike`], [`Foe::struck`]); with every move of the body it tells the foe its
//!    stride ([`Foe::stride`]).
//!
//! The humanoid's pose is posed and dressed by the same functions as a fighter's.

use std::collections::BTreeMap;

use crate::fighter::{Body, FALL_SECONDS, FLINCH_TICKS, acting, dressed, unspun};
use crate::figure::{self, Capsule, Channels, Ease, Gear, Line, Part, Parts, STRAIGHT, Stand, V};
use crate::motion::Motion;
use crate::rules::{Rules, Weight, centimetres, gear_of, parse, ticks, version};
use crate::source::{self, Reaction};
use crate::{SWEEP_STEPS, TICK_HZ};

/// A humanoid foe's stride, in radians a second at a full walk; a wolf's.
const HUMANOID_GAIT: f32 = 10.0;
const WOLF_GAIT: f32 = 16.0;
/// How fast a beast's crouch and stretch ease off between attacks, in shares a second.
const CROUCH_EASE: f32 = 4.0;
const STRETCH_EASE: f32 = 5.0;
/// The capsule of a wolf's head that bites: the neck and head.
const WOLF_HEAD: usize = 1;
/// How many capsules a wolf has.
pub const WOLF_BONES: usize = 8;

/// What a foe's body is.
#[derive(Clone, Debug, PartialEq)]
pub enum Build {
    /// The fighter's skeleton `height` metres tall, resting in `stance`, holding `gear`.
    Humanoid {
        stance: Channels,
        gear: Gear,
        height: f32,
    },
    /// A wolf's capsules.
    Wolf,
}

/// A beast's lunge, in whole ticks (real time: a lunge is not paced). Each phase ends on the
/// first tick at or past its length, as the demo's timer counts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lunge {
    /// Seconds to its full crouch.
    pub crouch: f32,
    /// It turns while its tick is below `turn`, at `turn_rate` degrees a second.
    pub turn: u16,
    pub turn_rate: f32,
    pub wind: u16,
    pub lunge: u16,
    /// Metres a second along its facing while it springs.
    pub speed: f32,
    /// Seconds out of the crouch and into full stretch.
    pub tense: f32,
    pub recover: u16,
    /// Seconds over which its stretch settles.
    pub settle: f32,
}

/// A heavy blow's ground ring.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RingRule {
    pub radius: f32,
    /// How far ahead of the foe it lies.
    pub ahead: f32,
    /// It follows the foe while the attack's tick is below this.
    pub follows_until: u16,
    pub damage_percent: u16,
    pub reaction: Reaction,
    pub throw_cm: u32,
}

/// How an attack goes.
#[derive(Clone, Debug, PartialEq)]
pub enum Way {
    /// A motion of the skeleton, whose cut strikes with the weapon.
    Motion(Motion),
    Lunge(Lunge),
}

/// One attack of a foe.
#[derive(Clone, Debug, PartialEq)]
pub struct Attack {
    pub name: String,
    pub heavy: bool,
    pub damage_percent: u16,
    pub reaction: Reaction,
    pub throw_cm: u32,
    pub way: Way,
    pub ring: Option<RingRule>,
}

impl Attack {
    /// How many ticks it lasts.
    #[must_use]
    pub fn ticks(&self) -> u16 {
        match &self.way {
            Way::Motion(motion) => motion.ticks,
            Way::Lunge(lunge) => lunge.wind + lunge.lunge + lunge.recover,
        }
    }

    /// The tick at which its blow is over, hit or miss, and only its recovery is left.
    #[must_use]
    pub fn carried_through(&self) -> u16 {
        match &self.way {
            Way::Motion(motion) => motion.cut.map_or(motion.ticks, |cut| cut.to),
            Way::Lunge(lunge) => lunge.wind + lunge.lunge,
        }
    }
}

/// One kind of foe, compiled.
#[derive(Clone, Debug, PartialEq)]
pub struct FoeKind {
    pub sampled_wolf: bool,
    pub name: String,
    pub build: Build,
    /// How near (centre to centre, metres) its host's AI brings it before it attacks.
    pub reach: f32,
    /// Metres a second it closes in at, and degrees a second it turns at meanwhile.
    pub speed: f32,
    pub turn: f32,
    /// Ticks after an attack began before the next may, at least and at most.
    pub cooldown: [u16; 2],
    pub heavy_percent: u8,
    /// Whether it is heavy: a light hit leaves it its attack and its place (#2115), and a
    /// finisher does while it is braced (#2145). The host, which owns what a hit does, asks
    /// [`Foe::shrugs`].
    pub shrugs_light_hits: bool,
    /// Degrees a second a humanoid still turns while its motion winds up, until `turn_stops`
    /// ticks before its cut.
    pub windup_turn: f32,
    pub turn_stops: u16,
    pub attacks: Vec<Attack>,
    /// Only the wind-up. The host resolves the spell, signal or area effect exactly once.
    pub special: Option<Motion>,
}

impl FoeKind {
    /// The attack its host begins: the first heavy one when `heavy`, else the first that is not.
    #[must_use]
    pub fn pick(&self, heavy: bool) -> Option<u8> {
        let index = self
            .attacks
            .iter()
            .position(|attack| attack.heavy == heavy)
            .or_else(|| self.attacks.iter().position(|attack| !attack.heavy))?;
        u8::try_from(index).ok()
    }

    #[must_use]
    pub fn attack(&self, index: u8) -> Option<&Attack> {
        self.attacks.get(usize::from(index))
    }

    /// The body's height in metres: what its stand is scaled by.
    #[must_use]
    pub fn height(&self) -> f32 {
        match self.build {
            Build::Humanoid { height, .. } => height,
            Build::Wolf => 1.0,
        }
    }
}

/// Every foe of `foes.json`, by name.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Foes {
    kinds: BTreeMap<String, FoeKind>,
}

/// Whole ticks of real time `ms` lasts, counted up: the first tick at or past it.
fn ticks_after(ms: u32) -> u16 {
    let ticks = (u64::from(ms) * u64::from(TICK_HZ)).div_ceil(1000);
    u16::try_from(ticks).unwrap_or(u16::MAX)
}

impl Foes {
    /// Opt wolf bodies into the sampled rig without changing the demo rules.
    pub fn sample_wolves(&mut self) {
        for kind in self.kinds.values_mut() {
            kind.sampled_wolf = matches!(kind.build, Build::Wolf);
        }
    }

    /// The foes of `foes.json`'s text, with their motions and stances from `rules`.
    ///
    /// # Errors
    ///
    /// Names the foe and what is wrong: JSON that does not parse, a motion or stance that is
    /// not written, a motion without a cut, an attack that is neither a motion nor a lunge.
    pub fn from_json(rules: &Rules, text: &str) -> Result<Self, String> {
        Self::compile(rules, &parse("foes", text)?)
    }

    /// The foes of the parsed file.
    ///
    /// # Errors
    ///
    /// As [`Self::from_json`], without the parse errors.
    pub fn compile(rules: &Rules, source: &source::Foes) -> Result<Self, String> {
        version("foes", source.version)?;
        let mut kinds = BTreeMap::new();
        for (name, foe) in &source.foes {
            let what = format!("foe {name}");
            let build = match &foe.body {
                source::FoeBody::Humanoid {
                    stance,
                    height_cm,
                    gear,
                } => Build::Humanoid {
                    stance: *rules
                        .stance(stance)
                        .ok_or_else(|| format!("{what}: {stance:?} names no stance"))?,
                    gear: gear_of(gear),
                    height: centimetres(*height_cm),
                },
                source::FoeBody::Wolf {} => Build::Wolf,
            };
            let special = foe
                .special_motion
                .as_deref()
                .map(|name| {
                    let motion = rules.motion(name).map_err(|e| format!("{what}: {e}"))?;
                    if !matches!(build, Build::Humanoid { .. })
                        || motion.strikes_from().unwrap_or(0) == 0
                    {
                        return Err(format!(
                            "{what}: a special needs a humanoid motion with a wind-up"
                        ));
                    }
                    Ok(motion.clone())
                })
                .transpose()?;
            let mut attacks = Vec::new();
            for attack in &foe.attacks {
                let what = format!("{what} attack {}", attack.name);
                let way = match (&attack.motion, &attack.lunge) {
                    (Some(motion), None) => {
                        let motion = rules.motion(motion).map_err(|e| format!("{what}: {e}"))?;
                        if motion.cut.is_none() || !matches!(build, Build::Humanoid { .. }) {
                            return Err(format!("{what}: a humanoid's motion that cuts"));
                        }
                        Way::Motion(motion.clone())
                    }
                    (None, Some(lunge)) => Way::Lunge(Lunge {
                        crouch: lunge.crouch_ms as f32 / 1000.0,
                        turn: ticks_after(lunge.turn_ms),
                        turn_rate: lunge.turn_degrees_per_second,
                        wind: ticks_after(lunge.wind_ms),
                        lunge: ticks_after(lunge.lunge_ms),
                        speed: centimetres(lunge.lunge_cm_per_second),
                        tense: lunge.tense_ms as f32 / 1000.0,
                        recover: ticks_after(lunge.recover_ms),
                        settle: lunge.settle_ms as f32 / 1000.0,
                    }),
                    _ => return Err(format!("{what}: names either a motion or a lunge")),
                };
                let ring = match (&attack.ring, &way) {
                    (None, _) => None,
                    (Some(ring), Way::Motion(motion)) => {
                        let cut = motion.cut.map_or(0, |cut| cut.from);
                        Some(RingRule {
                            radius: centimetres(ring.radius_cm),
                            ahead: centimetres(ring.ahead_cm),
                            follows_until: cut
                                .saturating_sub(ticks(ring.follows_until_before_cut_ms, 100)),
                            damage_percent: ring.damage_percent,
                            reaction: ring.reaction,
                            throw_cm: ring.throw_cm,
                        })
                    }
                    (Some(_), Way::Lunge(_)) => {
                        return Err(format!("{what}: only a motion lands a ring"));
                    }
                };
                attacks.push(Attack {
                    name: attack.name.clone(),
                    heavy: attack.heavy,
                    damage_percent: attack.damage_percent,
                    reaction: attack.reaction,
                    throw_cm: attack.throw_cm,
                    way,
                    ring,
                });
            }
            if attacks.is_empty() || attacks.len() > usize::from(u8::MAX) {
                return Err(format!("{what}: it needs between 1 and 255 attacks"));
            }
            let [least, most] = foe.cooldown_ms;
            if least > most {
                return Err(format!("{what}: its cooldown's least is above its most"));
            }
            kinds.insert(
                name.clone(),
                FoeKind {
                    sampled_wolf: false,
                    special,
                    name: name.clone(),
                    build,
                    reach: centimetres(foe.reach_cm),
                    speed: centimetres(foe.speed_cm_per_second),
                    turn: foe.turn_degrees_per_second,
                    cooldown: [ticks(least, 100), ticks(most, 100)],
                    heavy_percent: foe.heavy_percent.min(100),
                    shrugs_light_hits: foe.shrugs_light_hits,
                    windup_turn: foe.windup_turn_degrees_per_second,
                    turn_stops: ticks(foe.turn_stops_before_cut_ms, 100),
                    attacks,
                },
            );
        }
        Ok(Self { kinds })
    }

    /// The foe named `name`.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&FoeKind> {
        self.kinds.get(name)
    }

    /// Every foe's name, in name order.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.kinds.keys().map(String::as_str)
    }
}

/// The attack in progress.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FoeAct {
    /// Which of its kind's attacks.
    pub attack: u8,
    /// Ticks into it.
    pub tick: u16,
    /// The pose a humanoid's motion began from, which its first ticks blend out of.
    pub from_pose: Option<Channels>,
    /// The unit it struck, by the host's own ID: an attack strikes one unit.
    pub struck: Option<u64>,
    /// Where its ground ring lies, while it has one.
    pub ring: Option<V>,
}

/// One foe's fight state: plain data, consistent between the calls below.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Foe {
    pub alive: bool,
    pub act: Option<FoeAct>,
    /// A beast's crouch and stretch, each from 0 to 1.
    pub crouch: f32,
    pub lunge: f32,
    /// Stride phase (source frames on a sampled wolf, radians otherwise) and speed share.
    pub gait: f32,
    pub moving: f32,
    /// Ticks left of a flinch.
    pub flinch: u8,
    /// Stunned: no attack runs and the body sags.
    pub stunned: bool,
    /// A heavy foe that was staggered, stunned or thrown and has carried no attack through since:
    /// a finisher does not interrupt it again ([`Self::shrugs`], #2145).
    pub braced: bool,
    /// Ticks since death.
    pub fallen: u16,
}

impl Foe {
    /// A foe standing at rest.
    pub const REST: Self = Self {
        alive: true,
        act: None,
        crouch: 0.0,
        lunge: 0.0,
        gait: 0.0,
        moving: 0.0,
        flinch: 0,
        stunned: false,
        braced: false,
        fallen: 0,
    };
}

impl Default for Foe {
    fn default() -> Self {
        Self::REST
    }
}

/// What only the host knows about the body this tick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FoeFacts {
    /// Where the body stands now: after the host turned it, before it carries it on.
    pub stand: Stand,
    /// Stunned or staggered: the attack ends and the body sags.
    pub stunned: bool,
    /// The attack does not move on this tick (a chill holds it).
    pub held: bool,
}

/// How far the body may turn and move this tick.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FoeSteer {
    /// Whether the host's AI moves the body: no attack is in progress.
    pub free: bool,
    /// The most it may turn toward its target, in degrees a second.
    pub turn_rate: f32,
    /// How far the attack carries it along its facing this tick, in metres. The host leaves it
    /// out when a body stands in the way.
    pub ahead: f32,
}

/// What happened this tick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FoeEvent {
    /// The weapon cuts this tick: the host takes its line at each sample of
    /// [`Foe::limb_line`] and strikes the first unit it touches ([`crate::sweep::touch`]),
    /// `thick` to each side.
    Cut { thick: f32 },
    /// The head is driven at its prey this tick: the host tests [`Foe::head`] against the prey's
    /// capsules.
    Bite,
    /// The ring lands: everything that stands on the ground within `radius` of `centre` and
    /// was not struck by the attack.
    Ring { centre: V, radius: f32 },
}

/// A heavy blow's ring as it shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RingView {
    pub centre: V,
    pub radius: f32,
    /// How far the blow has wound up, from 0 to 1.
    pub fill: f32,
}

/// A foe's body as it stands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FoeFigure {
    /// The fighter's skeleton with its gear.
    Humanoid(Parts),
    Wolf([Capsule; WOLF_BONES]),
    SampledWolf([Capsule; crate::wolf::PARTS.len()]),
}

/// What each of a wolf's capsules is.
pub const WOLF_PARTS: [Part; WOLF_BONES] = [
    Part::Torso,
    Part::Head,
    Part::Leg,
    Part::Leg,
    Part::Leg,
    Part::Leg,
    Part::Tail,
    Part::Head,
];

impl FoeFigure {
    /// What an attack lands on.
    #[must_use]
    pub fn capsules(&self) -> &[Capsule] {
        match self {
            Self::Humanoid(parts) => &parts.capsules,
            Self::Wolf(capsules) => capsules,
            Self::SampledWolf(capsules) => capsules,
        }
    }

    /// What each of [`Self::capsules`] is.
    #[must_use]
    pub fn parts(&self) -> &'static [Part] {
        match self {
            Self::Humanoid(_) => &figure::BONE_PARTS,
            Self::Wolf(_) => &WOLF_PARTS,
            Self::SampledWolf(_) => &crate::wolf::PARTS,
        }
    }
}

impl Foe {
    /// The attack in progress and how many ticks in it is.
    #[must_use]
    pub fn doing<'a>(&self, kind: &'a FoeKind) -> Option<(&'a Attack, u16)> {
        let act = self.act.as_ref()?;
        Some((kind.attack(act.attack)?, act.tick))
    }

    /// Begins `attack` where `stand` puts the body: a motion blends out of the pose the body is
    /// in, and a ring starts under it.
    pub fn begin(&mut self, kind: &FoeKind, attack: u8, stand: &Stand) {
        let Some(one) = kind.attack(attack) else {
            return;
        };
        let from_pose =
            matches!(one.way, Way::Motion(_)).then(|| unspun(self.channels(kind, None)));
        self.act = Some(FoeAct {
            attack,
            tick: 0,
            from_pose,
            struck: None,
            ring: one.ring.map(|_| stand.feet),
        });
    }

    /// How far the body may turn and move this tick, before [`Self::tick`].
    #[must_use]
    pub fn steer(&self, kind: &FoeKind) -> FoeSteer {
        let Some((attack, tick)) = self.doing(kind) else {
            return FoeSteer {
                free: true,
                turn_rate: kind.turn,
                ahead: 0.0,
            };
        };
        let held = FoeSteer::default();
        match &attack.way {
            Way::Motion(motion) => {
                let Some(cut) = motion.cut else { return held };
                let turning = i32::from(tick) < i32::from(cut.from) - i32::from(kind.turn_stops);
                let ahead = if tick < cut.to && cut.to > 0 {
                    motion.step * kind.height() / figure::REFERENCE_HEIGHT / f32::from(cut.to)
                } else {
                    0.0
                };
                FoeSteer {
                    free: false,
                    turn_rate: if turning { kind.windup_turn } else { 0.0 },
                    ahead,
                }
            }
            Way::Lunge(lunge) => {
                let next = tick + 1;
                FoeSteer {
                    free: false,
                    turn_rate: if next < lunge.turn {
                        lunge.turn_rate
                    } else {
                        0.0
                    },
                    ahead: if next > lunge.wind && next <= lunge.wind + lunge.lunge {
                        lunge.speed / f32::from(TICK_HZ)
                    } else {
                        0.0
                    },
                }
            }
        }
    }

    /// One tick: the attack moves on and reports what it lands. `facts.stand` is where the
    /// body stands after the host turned it and before it carries it on.
    pub fn tick(&mut self, kind: &FoeKind, facts: &FoeFacts, events: &mut Vec<FoeEvent>) {
        if !self.alive {
            self.fallen = self.fallen.saturating_add(1);
            return;
        }
        self.flinch = self.flinch.saturating_sub(1);
        self.stunned = facts.stunned;
        if facts.stunned {
            self.act = None;
        }
        match self.act {
            Some(act) if !facts.held => self.advance(kind, act, &facts.stand, events),
            Some(_) => {}
            None if !facts.stunned => {
                self.crouch = (self.crouch - CROUCH_EASE / f32::from(TICK_HZ)).max(0.0);
                self.lunge = (self.lunge - STRETCH_EASE / f32::from(TICK_HZ)).max(0.0);
            }
            None => {}
        }
    }

    /// The body walks `share` of a full walk this tick, from 0 to 1: its stride. The host calls it
    /// every tick it moves the body, with no attack in progress or not.
    pub fn stride(&mut self, kind: &FoeKind, share: f32) {
        self.moving = share.clamp(0.0, 1.0);
        if kind.sampled_wolf {
            // In source frames. Both cycles wrap evenly over 1040 frames.
            let speed = if self.moving > 0.05 { self.moving } else { 1. };
            self.gait = (self.gait + speed * 24. / f32::from(TICK_HZ)) % 1040.;
            return;
        }
        let rate = match kind.build {
            Build::Humanoid { .. } => HUMANOID_GAIT,
            Build::Wolf => WOLF_GAIT,
        };
        self.gait += rate / f32::from(TICK_HZ) * self.moving;
    }

    /// The host calls off the attack in progress (its fight is over): the body is left as it is.
    pub fn cancel(&mut self) {
        self.act = None;
    }

    fn advance(
        &mut self,
        kind: &FoeKind,
        mut act: FoeAct,
        stand: &Stand,
        events: &mut Vec<FoeEvent>,
    ) {
        let Some(attack) = kind.attack(act.attack) else {
            self.act = None;
            return;
        };
        let seconds = |ticks: u16| f32::from(ticks) / f32::from(TICK_HZ);
        if act.tick + 1 == attack.carried_through() {
            self.braced = false;
        }
        match &attack.way {
            Way::Motion(motion) => {
                if let (Some(rule), Some(_)) = (attack.ring, act.ring)
                    && act.tick < rule.follows_until
                {
                    act.ring = Some(stand.point([0.0, 0.0, rule.ahead / stand.height]));
                }
                act.tick += 1;
                if let Some(cut) = motion.cut {
                    if act.tick > cut.from && act.tick <= cut.to {
                        events.push(FoeEvent::Cut {
                            thick: match kind.build {
                                Build::Humanoid { gear, .. } => gear.thick,
                                Build::Wolf => 0.0,
                            },
                        });
                    }
                    if act.tick == cut.to
                        && let (Some(rule), Some(centre)) = (attack.ring, act.ring.take())
                    {
                        events.push(FoeEvent::Ring {
                            centre,
                            radius: rule.radius,
                        });
                    }
                }
                self.act = (act.tick < motion.ticks).then_some(act);
            }
            Way::Lunge(lunge) => {
                act.tick += 1;
                let tick = act.tick;
                if tick <= lunge.wind {
                    self.crouch = (seconds(tick) / lunge.crouch).min(1.0);
                } else if tick <= lunge.wind + lunge.lunge {
                    let into = seconds(tick - lunge.wind);
                    self.crouch = (1.0 - into / lunge.tense).max(0.0);
                    self.lunge = (into / lunge.tense).min(1.0);
                    if tick - lunge.wind < lunge.lunge && act.struck.is_none() {
                        events.push(FoeEvent::Bite);
                    }
                } else {
                    let into = seconds(tick - lunge.wind - lunge.lunge);
                    self.lunge = (1.0 - into / lunge.settle).max(0.0);
                }
                self.act = (tick < attack.ticks()).then_some(act);
            }
        }
    }

    /// Whether the attack in progress may still strike: it strikes one unit.
    #[must_use]
    pub fn may_strike(&self) -> bool {
        self.act.is_some_and(|act| act.struck.is_none())
    }

    /// The attack in progress struck the unit `id`, whether the host let the blow land or not.
    pub fn struck(&mut self, id: u64) {
        if let Some(act) = &mut self.act {
            act.struck = Some(id);
        }
    }

    /// The unit the attack in progress struck.
    #[must_use]
    pub fn struck_unit(&self) -> Option<u64> {
        self.act.and_then(|act| act.struck)
    }

    /// A blow landed on this foe: it flinches.
    pub fn on_hurt(&mut self, kind: &FoeKind) {
        // A hit after the bite replaces recovery. Never jump back into the
        // interrupted attack when the shorter reaction finishes.
        if kind.sampled_wolf
            && let Some((attack, tick)) = self.doing(kind)
            && let Way::Lunge(m) = &attack.way
            && tick > m.wind + m.lunge
        {
            self.cancel();
        }
        self.flinch = FLINCH_TICKS;
    }

    /// Something staggered, stunned or threw this foe: a heavy one is braced from now on.
    pub fn on_interrupted(&mut self, kind: &FoeKind) {
        self.braced = self.alive && kind.shrugs_light_hits;
    }

    /// Whether a hit of `weight` leaves it its attack and its place: a heavy foe's light ones
    /// always (#2115), a finisher while it is braced (#2145).
    #[must_use]
    pub fn shrugs(&self, kind: &FoeKind, weight: Weight) -> bool {
        kind.shrugs_light_hits
            && match weight {
                Weight::Light => true,
                Weight::Finisher => self.braced,
                Weight::Full => false,
            }
    }

    /// The foe died: it drops its attack and falls.
    pub fn on_death(&mut self) {
        self.alive = false;
        self.fallen = 0;
        self.act = None;
        self.braced = false;
    }

    /// The pose a humanoid foe is in, its motion `at` ticks in (where it now is, without one);
    /// the plain stance of a body without a skeleton.
    #[must_use]
    pub fn channels(&self, kind: &FoeKind, at: Option<f32>) -> Channels {
        self.pose(kind, at, None)
    }

    /// The host owns the elapsed and total ticks of a special. Its motion cannot
    /// start another cut and does not advance a second clock.
    #[must_use]
    pub fn pose(&self, kind: &FoeKind, at: Option<f32>, special: Option<(u16, u16)>) -> Channels {
        let Build::Humanoid { stance, .. } = &kind.build else {
            return STRAIGHT;
        };
        let pose = match self.doing(kind) {
            Some((
                Attack {
                    way: Way::Motion(motion),
                    ..
                },
                tick,
            )) => {
                let at = at.unwrap_or(f32::from(tick));
                acting(
                    motion,
                    stance,
                    at,
                    self.act.and_then(|act| act.from_pose).as_ref(),
                )
            }
            _ => match (&kind.special, special) {
                (Some(motion), Some((elapsed, total)))
                    if self.alive && !self.stunned && total > 0 =>
                {
                    let contact = motion.strikes_from().unwrap_or(0);
                    motion.pose(
                        stance,
                        f32::from(contact) * f32::from(elapsed.min(total)) / f32::from(total),
                    )
                }
                _ => *stance,
            },
        };
        let body = Body {
            air: false,
            moving: self.moving,
            rolling: None,
            stunned: self.stunned,
        };
        dressed(
            pose,
            &body,
            self.gait,
            (self.flinch, false),
            (self.alive, self.fallen),
        )
    }

    /// The stand of a body whose feet are at `feet`, facing the unit direction `forward`.
    #[must_use]
    pub fn stand(kind: &FoeKind, feet: V, forward: [f32; 2]) -> Stand {
        Stand::new(feet, forward, kind.height())
    }

    /// The body as it stands now where `stand` puts it.
    #[must_use]
    pub fn figure(&self, kind: &FoeKind, stand: &Stand) -> FoeFigure {
        self.figure_during(kind, stand, None)
    }

    /// The same body for contacts and for drawing during a host-timed special.
    #[must_use]
    pub fn figure_during(
        &self,
        kind: &FoeKind,
        stand: &Stand,
        special: Option<(u16, u16)>,
    ) -> FoeFigure {
        match &kind.build {
            Build::Humanoid { gear, .. } => {
                FoeFigure::Humanoid(figure::parts(&self.pose(kind, None, special), stand, gear))
            }
            Build::Wolf => match self.wolf_pose(kind, stand) {
                Some(pose) => FoeFigure::SampledWolf(pose.body(stand)),
                None => FoeFigure::Wolf(self.wolf(stand)),
            },
        }
    }

    /// The weapon's line at `sample` of [`SWEEP_STEPS`] between the last tick (0) and this one
    /// ([`SWEEP_STEPS`]). `None` without a motion that cuts.
    #[must_use]
    pub fn limb_line(&self, kind: &FoeKind, stand: &Stand, sample: u8) -> Option<Line> {
        let Build::Humanoid { gear, .. } = &kind.build else {
            return None;
        };
        let (attack, tick) = self.doing(kind)?;
        let Way::Motion(motion) = &attack.way else {
            return None;
        };
        let limb = motion.cut?.limb;
        let at = f32::from(tick) - 1.0 + f32::from(sample) / f32::from(SWEEP_STEPS);
        Some(figure::parts(&self.channels(kind, Some(at)), stand, gear).limb(limb)[0])
    }

    /// Biting volume at this tick. The original demo uses the whole neck and head.
    #[must_use]
    pub fn head(&self, kind: &FoeKind, stand: &Stand) -> Option<Capsule> {
        matches!(kind.build, Build::Wolf).then(|| {
            self.wolf_pose(kind, stand)
                .map_or_else(|| self.wolf(stand)[WOLF_HEAD], |p| p.jaw(stand))
        })
    }

    /// The ring the attack in progress shows.
    #[must_use]
    pub fn ring(&self, kind: &FoeKind) -> Option<RingView> {
        let act = self.act?;
        let (attack, tick) = self.doing(kind)?;
        let (Some(rule), Some(centre), Way::Motion(motion)) = (attack.ring, act.ring, &attack.way)
        else {
            return None;
        };
        let to = motion.cut.map_or(motion.ticks, |cut| cut.to).max(1);
        Some(RingView {
            centre,
            radius: rule.radius,
            fill: (f32::from(tick) / f32::from(to)).clamp(0.0, 1.0),
        })
    }

    /// A wolf's capsules where `stand` puts it: its crouch lowers it and draws the head in, its
    /// stretch throws the head and forelegs forward, its stride swings the legs, a fall tips it.
    fn wolf(&self, stand: &Stand) -> [Capsule; WOLF_BONES] {
        let (k, l) = (self.crouch, self.lunge);
        let tip = if self.alive {
            0.0
        } else {
            let seconds = 0.001 + f32::from(self.fallen) / f32::from(TICK_HZ);
            Ease::Out.of(seconds / FALL_SECONDS)
        };
        let s = libm::sinf(self.gait) * self.moving.clamp(0.0, 1.0) * 0.2;
        let bones: [([f32; 3], [f32; 3], f32); WOLF_BONES] = [
            (
                [0.0, 0.62 - 0.14 * k, -0.36],
                [0.0, 0.66 - 0.2 * k, 0.32 + 0.12 * l],
                0.17,
            ),
            (
                [0.0, 0.66 - 0.2 * k, 0.32 + 0.12 * l],
                [0.0, 0.8 - 0.3 * k + 0.08 * l, 0.66 + 0.5 * l - 0.12 * k],
                0.13,
            ),
            (
                [0.13, 0.55 - 0.18 * k, 0.3 + 0.1 * l],
                [0.13, 0.04, 0.32 + s + 0.2 * l],
                0.05,
            ),
            (
                [-0.13, 0.55 - 0.18 * k, 0.3 + 0.1 * l],
                [-0.13, 0.04, 0.32 - s + 0.2 * l],
                0.05,
            ),
            ([0.13, 0.52 - 0.1 * k, -0.34], [0.13, 0.04, -0.36 - s], 0.05),
            (
                [-0.13, 0.52 - 0.1 * k, -0.34],
                [-0.13, 0.04, -0.36 + s],
                0.05,
            ),
            (
                [0.0, 0.64 - 0.14 * k, -0.4],
                [0.0, 0.72 - 0.1 * k, -0.8],
                0.04,
            ),
            (
                [0.0, 0.86 - 0.3 * k + 0.08 * l, 0.6 + 0.5 * l - 0.12 * k],
                [0.0, 0.9 - 0.3 * k + 0.08 * l, 0.56 + 0.5 * l - 0.12 * k],
                0.05,
            ),
        ];
        let fallen = |v: [f32; 3]| -> [f32; 3] {
            if tip > 0.0 {
                let angle = tip * 1.5;
                [
                    v[0] + (v[1] - 0.1) * libm::sinf(angle),
                    0.1 + (v[1] - 0.1) * libm::cosf(angle),
                    v[2],
                ]
            } else {
                v
            }
        };
        bones.map(|(a, b, r)| Capsule {
            a: stand.point(fallen(a)),
            b: stand.point(fallen(b)),
            r,
        })
    }
}
