//! The fight driver of one fighter: what a press does, and what the body does over a move.
//!
//! A [`Fighter`] owns what its body *does*: which move runs and how far it is, the basic
//! chain, recovery, the charge, a placed slot's ring, the press that waits, and the pose all of
//! that gives. Its host owns where the body *is* and what a hit *costs*. Each tick the host
//! hands in the presses and the facts it alone knows ([`Input`], [`Facts`]) and gets back how
//! far the body may turn and move ([`Steer`]) and what happened ([`Event`]): a move began, a
//! shot leaves, the limb cuts, a roll or jump is granted.
//!
//! Commitment is the rule every press obeys: from the press until the motion's cut is over or
//! its shot has left, nothing else begins and a roll waits. What cannot begin yet waits its
//! turn, and a newer press replaces it.

use crate::figure::{self, Channels, Ease, Limb, Lines, Parts, Stand, V, channel, mix};
use crate::motion::Motion;
use crate::rules::{Kit, Move, MoveRef};
use crate::{SLOTS, SWEEP_STEPS, TICK_HZ, stoop};

/// Ticks a new move blends in from the pose it started from.
const BLEND_TICKS: f32 = 4.0;
/// Ticks before its end over which a strike's lean into the look fades out.
const DIP_FADE_TICKS: f32 = 6.0;
/// A charge stops growing here.
const MAX_CHARGE: u16 = 600;
/// A held basic keeps chaining once it was held longer than this (0.2 s).
const HELD_BASIC_TICKS: u16 = 12;
/// Forward held longer than this (0.25 s) on the ground is running forward.
const RUN_FORWARD_TICKS: u16 = 15;
/// Back held longer than this (0.12 s) on the ground is backing off.
const BACK_OFF_TICKS: u16 = 7;
/// What a hasted fighter's basic recovery shrinks to.
const HASTED_RECOVERY: f64 = 0.65;
/// The most bar one use of a move gives, however many it hits, in percent of the bar.
const GAIN_PER_USE: u16 = 40;
/// A flinch lasts this long (0.25 s).
pub(crate) const FLINCH_TICKS: u8 = 15;
/// A falling body is down after this long, in seconds.
pub(crate) const FALL_SECONDS: f32 = 0.35;
/// How thick a bashing forearm strikes, each side of its line, in metres.
const BASH_THICK: f32 = 0.14;
/// A move without a measured reach leans as if it reached this far, in metres.
const DEFAULT_REACH: f32 = 1.5;
/// Degrees per second the body turns toward the aim: at rest, after a move's cut, and while
/// charging.
const REST_TURN: f32 = 600.0;
const FOLLOW_TURN: f32 = 300.0;
const CHARGE_TURN: f32 = 240.0;
/// The share of running speed left while a move recovers, and while charging or placing.
const RECOVERY_MOVE: f32 = 0.5;
const CHARGE_MOVE: f32 = 0.45;
/// How fast the stride swings at a full run, in radians per second.
const GAIT_RATE: f32 = 11.0;
/// How many uses of a move may still have shots in flight.
pub const TOKENS: usize = 8;
/// How many units one motion strikes at most.
pub const MAX_CLEAVE: usize = 8;

/// Where a placed slot lands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ground {
    pub point: V,
    /// Whether the host allows the cast there. The demo refuses only a leap without a clear
    /// landing; a thrown pot or a called fire lands regardless.
    pub ok: bool,
}

/// An input edge.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Press {
    BasicDown,
    BasicUp,
    HeavyDown,
    HeavyUp,
    SlotDown(u8),
    /// The release of a slot; it matters only for a placed slot whose ring is held.
    SlotUp {
        slot: u8,
        ground: Ground,
    },
    Roll,
    Jump,
}

/// What the player does this tick.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Input<'a> {
    /// The edges of this tick, in the order they were pressed.
    pub presses: &'a [Press],
    /// The movement keys: right and forward, each from -1 to 1.
    pub ix: f32,
    pub iz: f32,
}

/// What only the host knows about the body this tick.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Facts {
    pub grounded: bool,
    /// Stunned or staggered: no move may begin, and the body sags.
    pub stunned: bool,
    /// Carried by a leap or any other forced move: no move may begin and the body does not
    /// turn.
    pub leaping: bool,
    /// How far through a roll the body is, from 0 to 1, while it rolls.
    pub rolling: Option<f32>,
    /// Whether a roll may start now: its wait since the last one is over.
    pub roll_ready: bool,
    /// The class bar, in percent of the bar.
    pub bar: u16,
    /// Which slots' abilities are cooling down.
    pub cooling: [bool; SLOTS],
    /// Hasted: basic moves recover faster.
    pub hasted: bool,
    /// The body's speed over the ground as a share of running speed, from 0 to 1: its stride.
    pub moving: f32,
}

/// How far the body may turn and move this tick.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Steer {
    /// The most the facing may turn toward the look, in degrees per second.
    pub turn_rate: f32,
    /// The share of running speed the keys still give.
    pub move_share: f32,
    /// The share of ground steering left in the air.
    pub air_control: f32,
    /// How far the motion carries the body along its facing this tick (back, when negative),
    /// in metres on a body of the reference height: scale it by the body's height over
    /// [`figure::REFERENCE_HEIGHT`]. The host leaves it out when a body stands in the way.
    pub step_ahead: f32,
}

/// One use of a move, shared by everything it hits: it caps what the use gives the bar and
/// opens the window once. It outlives the motion, for shots still in flight.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct Token(pub u32);

/// Why a slot press did nothing.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Refusal {
    /// Its ability is cooling down.
    NotReady,
    NotEnoughBar,
    /// The host's [`Ground::ok`] said no.
    NoLanding,
}

/// What happened this tick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    /// A move began. The host turns the body to face the look at once (the press faces the
    /// aim; from here the move commits), spends `cost` percent of the bar and starts the
    /// slot's cooldown.
    Began {
        mv: MoveRef,
        cost: u16,
        cooldown_ms: u32,
        /// For a motion that cuts: how far ahead the strike reaches, in metres. The host
        /// answers with [`Fighter::set_dip`] so the strike follows the look up and down.
        lean_reach: Option<f32>,
    },
    /// The motion's shot or spell leaves now: the host looses the move's ability, a shot from
    /// [`Fighter::shot_origin`], a placed one at `ground`.
    Released {
        mv: MoveRef,
        token: Option<Token>,
        ground: Option<V>,
    },
    /// The limb cuts this tick: the host takes its lines at each sample of
    /// [`Fighter::limb_lines`] and strikes what they touch ([`crate::sweep::touch`]), `thick`
    /// to each side, as long as [`Fighter::may_strike`] allows.
    Cut {
        mv: MoveRef,
        /// For a weapon move: what its hits report to [`Fighter::landed`].
        token: Option<Token>,
        thick: f32,
    },
    /// The fighter has dropped what it did and the host starts the roll.
    RollGranted,
    /// The host starts the jump.
    JumpGranted,
    Refused {
        why: Refusal,
    },
}

/// The move in progress.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Act {
    pub mv: MoveRef,
    /// Ticks into the motion.
    pub tick: u16,
    /// The pose the move began from, which its first ticks blend out of.
    pub from_pose: Option<Channels>,
    /// How far the strike stoops (rears, when negative) to follow the look, in degrees
    /// ([`crate::stoop`]).
    pub dip: f32,
    pub token: Option<Token>,
    /// Where a placed move lands.
    pub ground: Option<V>,
    /// The units this motion's cut has struck, by the host's own IDs.
    pub struck: [u64; MAX_CLEAVE],
    pub struck_count: u8,
}

/// A press that could not begin yet.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Queued {
    Basic,
    /// The charge's release.
    Release,
    Slot {
        slot: u8,
        ground: Option<Ground>,
    },
    Roll,
}

/// What is left of one use of a move.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub struct Ledger {
    /// The token's number; 0 is no use at all.
    pub id: u32,
    /// Bar it may still give, in percent of the bar.
    pub left: u16,
    /// Whether its hits open the window, and whether one already has.
    pub opens: bool,
    pub opened: bool,
}

/// What the pose shows of the body beyond its move, as the host last told it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Body {
    pub air: bool,
    pub moving: f32,
    pub rolling: Option<f32>,
    pub stunned: bool,
}

/// One fighter's fight state. All of it is plain data, so a host may store or send it as it
/// likes; between the calls below it is consistent.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fighter {
    pub alive: bool,
    pub act: Option<Act>,
    /// The next step of the basic chain, and the ticks left in which a press takes it.
    pub chain: u8,
    pub chain_window: u16,
    /// Ticks until a basic move may begin, and until any move may.
    pub recovery: u16,
    pub lock: u16,
    /// Ticks left in which a slot is its stronger version.
    pub opening: u16,
    /// Ticks the heavy input has been held, from 1; 0 is no charge.
    pub charge: u16,
    /// The placed slot whose ring is held.
    pub ring: Option<u8>,
    pub queued: Option<Queued>,
    /// The basic input is down, and for how many ticks nothing waited.
    pub basic_held: bool,
    pub basic_held_ticks: u16,
    /// Ticks forward, and back, has been held on the ground.
    pub run_ticks: u16,
    pub back_ticks: u16,
    /// The stride's phase, in radians.
    pub gait: f32,
    /// Ticks left of a flinch.
    pub flinch: u8,
    /// Ticks since death.
    pub fallen: u16,
    pub body: Body,
    pub tokens: [Ledger; TOKENS],
    pub next_token: u32,
}

impl Default for Fighter {
    fn default() -> Self {
        Self {
            alive: true,
            act: None,
            chain: 0,
            chain_window: 0,
            recovery: 0,
            lock: 0,
            opening: 0,
            charge: 0,
            ring: None,
            queued: None,
            basic_held: false,
            basic_held_ticks: 0,
            run_ticks: 0,
            back_ticks: 0,
            gait: 0.0,
            flinch: 0,
            fallen: 0,
            body: Body::default(),
            tokens: [Ledger::default(); TOKENS],
            next_token: 1,
        }
    }
}

/// One tick's working view: the host's facts, and what this tick itself already changed.
struct Tick<'a> {
    kit: &'a Kit,
    facts: &'a Facts,
    events: &'a mut Vec<Event>,
    /// A roll or a jump was granted this tick, before the host could start it.
    rolled: bool,
    jumped: bool,
}

impl Tick<'_> {
    fn rolling(&self) -> bool {
        self.rolled || self.facts.rolling.is_some()
    }

    /// Nothing may begin: stunned, rolling or carried.
    fn busy(&self) -> bool {
        self.facts.stunned || self.facts.leaping || self.rolling()
    }

    fn grounded(&self) -> bool {
        self.facts.grounded && !self.jumped
    }
}

impl Fighter {
    /// The move in progress and how many ticks in it is.
    #[must_use]
    pub fn doing<'a>(&self, kit: &'a Kit) -> Option<(&'a Move, u16)> {
        let act = self.act.as_ref()?;
        Some((kit.mv(act.mv)?, act.tick))
    }

    /// Whether a move commits the fighter now: its cut is not over or its shot has not left.
    #[must_use]
    pub fn committed(&self, kit: &Kit) -> bool {
        self.doing(kit)
            .is_some_and(|(mv, tick)| tick < mv.motion.strikes_to().unwrap_or(0))
    }

    /// Whether the fighter reads where it is aimed: a move runs, recovers, waits, is held or
    /// charged, or its chain may still go on. At rest it has no aim, and looks where it walks.
    #[must_use]
    pub fn aiming(&self) -> bool {
        self.alive
            && (self.act.is_some()
                || self.queued.is_some()
                || self.basic_held
                || self.charge > 0
                || self.ring.is_some()
                || self.recovery > 0
                || self.chain_window > 0)
    }

    /// The move a basic press would begin for a body that stands on the ground or not: what
    /// the body does picks it (in the air, running forward, backing off), else the chain's
    /// next step. Whether a press may begin anything now is not asked here.
    #[must_use]
    pub fn next_basic(&self, kit: &Kit, grounded: bool) -> MoveRef {
        let weapon = &kit.weapon;
        if !grounded {
            if weapon.airborne.is_some() {
                return MoveRef::Airborne;
            }
        } else if self.run_ticks > RUN_FORWARD_TICKS && weapon.running.is_some() {
            return MoveRef::Running;
        } else if self.back_ticks > BACK_OFF_TICKS && weapon.backing.is_some() {
            return MoveRef::Backing;
        }
        MoveRef::Chain(if self.chain_window > 0 { self.chain } else { 0 })
    }

    /// One tick: the presses in their order, then the timers, the steering for the state the
    /// fighter is now in, the press that waited (or a held basic), and last the motion's own
    /// tick with its release and cut. What happened is pushed onto `events`, in that order.
    ///
    /// The facts are read once. A host that moves its bodies first and then ticks the fight
    /// hands in the body as it now is, and steers the next tick's movement by the answer; that
    /// is at most one tick from the approved demo, which moves the body between the timers and
    /// the waiting press.
    pub fn tick(
        &mut self,
        kit: &Kit,
        input: &Input,
        facts: &Facts,
        events: &mut Vec<Event>,
    ) -> Steer {
        if !self.alive {
            // A dead body presses nothing; its timers run out and it falls.
            self.count_down();
            self.fallen = self.fallen.saturating_add(1);
            return Steer::default();
        }
        let mut now = Tick {
            kit,
            facts,
            events,
            rolled: false,
            jumped: false,
        };
        self.body = Body {
            air: !facts.grounded,
            moving: if facts.grounded && facts.rolling.is_none() {
                facts.moving.clamp(0.0, 1.0)
            } else {
                0.0
            },
            rolling: facts.rolling,
            stunned: facts.stunned,
        };
        self.gait += GAIT_RATE / f32::from(TICK_HZ) * self.body.moving;
        for &press in input.presses {
            self.press(&mut now, press);
        }

        self.count_down();
        if self.charge > 0 {
            self.charge = if now.busy() {
                0
            } else {
                (self.charge + 1).min(MAX_CHARGE)
            };
        }
        let steer = self.steer(&now, input);

        let held = |ticks: u16, key: bool| {
            if key && now.grounded() && !now.rolling() {
                ticks.saturating_add(1)
            } else {
                0
            }
        };
        self.run_ticks = held(self.run_ticks, input.iz > 0.0);
        self.back_ticks = held(self.back_ticks, input.iz < 0.0);

        // What was pressed and could not begin yet waits; a held basic keeps chaining.
        if let Some(queued) = self.queued {
            let done = match queued {
                Queued::Roll => self.try_roll(&mut now),
                Queued::Basic => self.try_basic(&mut now),
                Queued::Release => self.try_release(&mut now),
                Queued::Slot { slot, ground } => self.try_slot(&mut now, slot, ground),
            };
            if done && self.queued == Some(queued) {
                self.queued = None;
            }
        } else if self.basic_held {
            self.basic_held_ticks = self.basic_held_ticks.saturating_add(1);
            if self.basic_held_ticks > HELD_BASIC_TICKS {
                self.try_basic(&mut now);
            }
        }
        // A held or buffered continuation may have replaced the exit since steering.
        let steer = if self
            .doing(kit)
            .is_some_and(|(mv, tick)| tick == 0 && mv.motion.clip.is_some())
        {
            self.steer(&now, input)
        } else {
            steer
        };
        self.advance(&mut now);
        steer
    }

    fn count_down(&mut self) {
        for timer in [
            &mut self.recovery,
            &mut self.lock,
            &mut self.opening,
            &mut self.chain_window,
        ] {
            *timer = timer.saturating_sub(1);
        }
        // A chain whose window ran out starts over.
        if self.chain_window == 0 {
            self.chain = 0;
        }
        self.flinch = self.flinch.saturating_sub(1);
    }

    /// How far the body may turn and move while the fighter is in its present state.
    fn steer(&self, now: &Tick, input: &Input) -> Steer {
        let feel = &now.kit.tuning.feel;
        let act = self.doing(now.kit);
        // Backing off is slower than running: the share of the keys that points backwards
        // costs speed.
        let mut move_share = 1.0;
        if input.iz < 0.0 {
            let keys = libm::sqrtf(input.ix * input.ix + input.iz * input.iz);
            let back = 1.0 - f32::from(feel.back_move_percent) / 100.0;
            move_share *= 1.0 - back * (-input.iz / keys);
        }
        if self.committed(now.kit) {
            move_share *= f32::from(feel.strike_move_percent) / 100.0;
        } else if act.is_some() && (self.recovery > 0 || self.lock > 0) {
            move_share *= RECOVERY_MOVE;
        } else if self.charge > 0 || self.ring.is_some() {
            move_share *= CHARGE_MOVE;
        }
        // The body turns toward the look freely at rest, slowly while a move winds up, hardly
        // at all while it cuts.
        let turn_rate = if now.rolling() || now.facts.leaping {
            0.0
        } else if let Some((mv, tick)) = act {
            let motion = &mv.motion;
            if motion.strikes_from().is_some_and(|from| tick < from) {
                feel.windup_turn
            } else if motion.strikes_to().is_some_and(|to| tick < to) {
                feel.cut_turn
            } else {
                FOLLOW_TURN
            }
        } else if self.charge > 0 {
            CHARGE_TURN
        } else {
            REST_TURN
        };
        // A sampled attack follows its recorded travel. Keyed motions step evenly until contact ends.
        let mut step_ahead = 0.0;
        if let Some((mv, tick)) = act
            && !now.facts.stunned
            && !now.facts.leaping
            && !now.rolling()
            && let Some(to) = mv.motion.strikes_to()
        {
            if let Some(clip) = mv.motion.clip {
                step_ahead = clip.travel(tick);
            } else if tick < to {
                step_ahead = mv.motion.step / f32::from(to);
            }
        }
        Steer {
            turn_rate,
            move_share,
            air_control: f32::from(feel.air_control_percent) / 100.0,
            step_ahead,
        }
    }

    fn press(&mut self, now: &mut Tick, press: Press) {
        match press {
            Press::BasicDown => {
                self.basic_held = true;
                self.basic_held_ticks = 0;
                if !self.try_basic(now) {
                    self.queued = Some(Queued::Basic);
                }
            }
            Press::BasicUp => self.basic_held = false,
            Press::HeavyDown => {
                // The heavy input calls a held ring off; else it starts the charge.
                if self.ring.take().is_some() {
                    return;
                }
                if !now.kit.weapon.charged.is_empty() && !now.busy() {
                    self.charge = 1;
                    self.queued = None;
                }
            }
            Press::HeavyUp => {
                if self.charge > 0 && !self.try_release(now) {
                    self.queued = Some(Queued::Release);
                }
            }
            Press::SlotDown(index) => {
                let Some(slot) = now.kit.slots.get(usize::from(index)) else {
                    return;
                };
                if !slot.placed {
                    if !self.try_slot(now, index, None) {
                        self.queued = Some(Queued::Slot {
                            slot: index,
                            ground: None,
                        });
                    }
                } else if !Self::refused(now, index) {
                    // A placed slot shows its ring while held; the release casts it.
                    self.ring = Some(index);
                    self.charge = 0;
                }
            }
            Press::SlotUp { slot, ground } => {
                if self.ring != Some(slot) {
                    return;
                }
                self.ring = None;
                if !self.try_slot(now, slot, Some(ground)) {
                    self.queued = Some(Queued::Slot {
                        slot,
                        ground: Some(ground),
                    });
                }
            }
            Press::Roll => {
                if !self.try_roll(now) {
                    self.queued = Some(Queued::Roll);
                }
            }
            Press::Jump => {
                if now.grounded() && !now.busy() && !self.committed(now.kit) {
                    self.body.air = true;
                    now.jumped = true;
                    now.events.push(Event::JumpGranted);
                }
            }
        }
    }

    /// Whether slot `index` cannot be paid for or is cooling down; the player is told.
    fn refused(now: &mut Tick, index: u8) -> bool {
        let slot = usize::from(index);
        let why = if now.facts.cooling[slot] {
            Refusal::NotReady
        } else if now.facts.bar < now.kit.slots[slot].cost {
            Refusal::NotEnoughBar
        } else {
            return false;
        };
        now.events.push(Event::Refused { why });
        true
    }

    // The `try_` presses answer whether the press is dealt with; one that is not waits.

    fn try_basic(&mut self, now: &mut Tick) -> bool {
        if self.charge > 0 || self.ring.is_some() {
            return true;
        }
        if now.busy() || self.committed(now.kit) || self.recovery > 0 || self.lock > 0 {
            return false;
        }
        // The first press precedes the timer decrement, held presses follow it.
        // Never skip the last frame of a sampled section when the timer runs out early.
        if self
            .doing(now.kit)
            .is_some_and(|(mv, tick)| mv.motion.clip.is_some() && tick < mv.recovery)
        {
            return false;
        }
        let named = self.next_basic(now.kit, now.grounded());
        let Some(mv) = now.kit.mv(named) else {
            return true;
        };
        let next = match named {
            MoveRef::Chain(step) => (step + 1) % 3,
            _ => 0,
        };
        self.begin(now, named, mv, None, 0, 0);
        self.recovery = if now.facts.hasted {
            (f64::from(mv.recovery) * HASTED_RECOVERY + 0.5).floor() as u16
        } else {
            mv.recovery
        };
        self.chain = next;
        self.chain_window = if next > 0 {
            self.recovery + now.kit.tuning.chain_window
        } else {
            0
        };
        true
    }

    fn try_release(&mut self, now: &mut Tick) -> bool {
        if self.charge == 0 {
            return true;
        }
        if now.busy() || self.committed(now.kit) {
            return false;
        }
        let held = core::mem::take(&mut self.charge);
        // The longest tier the hold passed; a hold short of the first strikes nothing.
        let Some((tier, mv)) = now
            .kit
            .weapon
            .charged
            .iter()
            .enumerate()
            .rfind(|(_, mv)| held > mv.hold)
        else {
            return true;
        };
        self.begin(now, MoveRef::Charged(tier as u8), mv, None, 0, 0);
        // The charge's wind-up already is the motion's first pose: nothing to blend out of.
        if let Some(act) = &mut self.act {
            act.from_pose = None;
        }
        self.recovery = mv.recovery;
        self.lock = mv.recovery;
        true
    }

    /// A class slot: it waits out a strike, cuts short a basic hit's recovery, spends the bar,
    /// and in an opening is its stronger version.
    fn try_slot(&mut self, now: &mut Tick, index: u8, ground: Option<Ground>) -> bool {
        let Some(slot) = now.kit.slots.get(usize::from(index)) else {
            return true;
        };
        if self.charge > 0 {
            return true;
        }
        if now.busy() || self.committed(now.kit) || self.lock > 0 {
            return false;
        }
        if Self::refused(now, index) {
            return true;
        }
        if ground.is_some_and(|ground| !ground.ok) {
            now.events.push(Event::Refused {
                why: Refusal::NoLanding,
            });
            return true;
        }
        let stronger = slot.empowered.as_ref().filter(|_| self.opening > 0);
        if stronger.is_some() {
            self.opening = 0;
        }
        let named = MoveRef::Slot {
            slot: index,
            empowered: stronger.is_some(),
        };
        let mv = stronger.unwrap_or(&slot.plain);
        let ground = ground.map(|ground| ground.point);
        self.begin(now, named, mv, ground, slot.cost, slot.cooldown_ms);
        self.recovery = mv.recovery;
        self.lock = mv.recovery;
        true
    }

    /// A roll cannot break a strike: a move commits until its cut is over, and the roll waits
    /// for that.
    fn try_roll(&mut self, now: &mut Tick) -> bool {
        if self.committed(now.kit) {
            return false;
        }
        if !now.grounded() || now.busy() || !now.facts.roll_ready {
            return true;
        }
        self.act = None;
        self.charge = 0;
        self.ring = None;
        self.chain = 0;
        self.chain_window = 0;
        self.queued = None;
        // The body tucks at once, before the host's next facts say so.
        self.body.rolling = Some(0.0);
        self.body.moving = 0.0;
        now.rolled = true;
        now.events.push(Event::RollGranted);
        true
    }

    fn begin(
        &mut self,
        now: &mut Tick,
        named: MoveRef,
        mv: &Move,
        ground: Option<V>,
        cost: u16,
        cooldown_ms: u32,
    ) {
        let token = mv.basic.then(|| self.token(mv.opens));
        self.act = Some(Act {
            mv: named,
            tick: 0,
            from_pose: Some(unspun(self.channels(now.kit, None))),
            dip: 0.0,
            token,
            ground,
            struck: [0; MAX_CLEAVE],
            struck_count: 0,
        });
        let cuts = mv.motion.cut.is_some();
        now.events.push(Event::Began {
            mv: named,
            cost,
            cooldown_ms,
            lean_reach: cuts.then_some(if mv.reach > 0.0 {
                mv.reach
            } else {
                DEFAULT_REACH
            }),
        });
        if mv.motion.release == Some(0) {
            now.events.push(Event::Released {
                mv: named,
                token,
                ground,
            });
        }
    }

    /// The motion's time runs in whole ticks: its release and each tick of its cut happen on
    /// a tick.
    fn advance(&mut self, now: &mut Tick) {
        let Some(act) = &mut self.act else { return };
        let Some(mv) = now.kit.mv(act.mv) else {
            // The kit changed under the move without `equip`: there is nothing to play.
            self.act = None;
            return;
        };
        act.tick += 1;
        let motion = &mv.motion;
        if act.tick > 0 && motion.release == Some(act.tick) {
            now.events.push(Event::Released {
                mv: act.mv,
                token: act.token,
                ground: act.ground,
            });
        }
        if let Some(cut) = motion.cut
            && act.tick > cut.from
            && act.tick <= cut.to
        {
            let bash = mv.strike.is_none() && cut.limb == Limb::OffArm;
            now.events.push(Event::Cut {
                mv: act.mv,
                token: act.token,
                thick: if bash {
                    BASH_THICK
                } else {
                    now.kit.weapon.gear.thick
                },
            });
        }
        if act.tick >= motion.ticks {
            self.act = None;
        }
    }

    fn token(&mut self, opens: bool) -> Token {
        let id = self.next_token;
        self.next_token = id.wrapping_add(1).max(1);
        // The oldest use gives way.
        self.tokens.rotate_right(1);
        self.tokens[0] = Ledger {
            id,
            left: GAIN_PER_USE,
            opens,
            opened: false,
        };
        Token(id)
    }

    /// The strike of the move in progress follows the look: `degrees` from
    /// [`crate::stoop::toward`], answered
    /// to [`Event::Began`].
    pub fn set_dip(&mut self, degrees: f32) {
        if let Some(act) = &mut self.act {
            act.dip = degrees;
        }
    }

    /// A hit of the use `token` landed: what it gives the class bar, in percent of the bar.
    /// A use that opens starts the opening with its first hit.
    pub fn landed(&mut self, kit: &Kit, token: Token) -> u16 {
        let Some(ledger) = self.tokens.iter_mut().find(|use_| use_.id == token.0) else {
            return 0;
        };
        let tuning = &kit.tuning;
        let gain = ledger.left.min(if ledger.opens {
            tuning.opening_gain_percent
        } else {
            tuning.gain_percent
        });
        ledger.left -= gain;
        if ledger.opens && !ledger.opened {
            ledger.opened = true;
            self.opening = tuning.opening;
        }
        gain
    }

    /// Whether the cut in progress may still strike the unit `id`: each unit once per motion,
    /// and no more units than the move cleaves.
    #[must_use]
    pub fn may_strike(&self, kit: &Kit, id: u64) -> bool {
        let Some(act) = &self.act else { return false };
        let cleave = kit
            .mv(act.mv)
            .and_then(|mv| mv.strike)
            .map_or(1, |strike| strike.cleave.max(1));
        let struck = &act.struck[..usize::from(act.struck_count)];
        struck.len() < usize::from(cleave).min(MAX_CLEAVE) && !struck.contains(&id)
    }

    /// The cut in progress struck the unit `id`.
    pub fn struck(&mut self, id: u64) {
        if let Some(act) = &mut self.act
            && usize::from(act.struck_count) < MAX_CLEAVE
        {
            act.struck[usize::from(act.struck_count)] = id;
            act.struck_count += 1;
        }
    }

    /// A blow landed on this fighter: its charge is lost and it flinches.
    pub fn on_hurt(&mut self) {
        self.flinch = FLINCH_TICKS;
        self.charge = 0;
    }

    /// The fighter was stunned or staggered: its move, charge, ring and waiting press end.
    pub fn on_stunned(&mut self) {
        self.act = None;
        self.charge = 0;
        self.ring = None;
        self.queued = None;
    }

    /// The player calls off what it holds: the charge, a placed slot's ring and the charge's
    /// release still waiting. A move in progress goes on.
    pub fn cancel(&mut self) {
        self.charge = 0;
        self.ring = None;
        if self.queued == Some(Queued::Release) {
            self.queued = None;
        }
    }

    /// The fighter died: it drops what it did and falls.
    pub fn on_death(&mut self) {
        self.alive = false;
        self.fallen = 0;
        // Whoever lets go of the button while dead sends no release.
        self.basic_held = false;
        self.basic_held_ticks = 0;
        self.on_stunned();
    }

    /// The fighter stands again.
    pub fn revive(&mut self) {
        self.alive = true;
        self.fallen = 0;
    }

    /// The fighter took another kit in hand: what it did with the old one ends.
    pub fn equip(&mut self) {
        self.on_stunned();
        self.chain = 0;
        self.chain_window = 0;
        self.recovery = 0;
        self.lock = 0;
    }

    /// The pose the fighter is in: its motion `at` ticks in (where it now is, without one),
    /// else its charge's wind-up or its stance; then what its legs do, a roll, a stagger, a
    /// flinch, a fall.
    #[must_use]
    pub fn channels(&self, kit: &Kit, at: Option<f32>) -> Channels {
        use channel::LEAN;
        let mut low = 0.0;
        let stance = &kit.stance;
        let act = self
            .act
            .as_ref()
            .and_then(|act| Some((act, kit.mv(act.mv)?)));
        let pose = if let Some((act, mv)) = act {
            let at = at.unwrap_or(f32::from(act.tick));
            let mut pose = acting(&mv.motion, stance, at, act.from_pose.as_ref());
            // A strike follows the look up and down: the body leans into it for as long as
            // the motion lasts.
            let stooped = act.dip * dip_share(&mv.motion, at);
            let (bow, up) = stoop::rise(stooped);
            // In the air there is no ground to crouch on.
            let (bow, drop) = if self.body.air {
                (bow, 0.0)
            } else {
                stoop::split(bow)
            };
            pose[LEAN] += bow;
            if let Some(cut) = mv.motion.cut {
                stoop::lift(&mut pose, cut.limb, up);
            }
            low = drop;
            pose
        } else if let (true, Some(tier)) = (self.charge > 0, kit.weapon.charged.first()) {
            let full = f32::from(tier.hold.max(1));
            let wound = tier.motion.wound(stance);
            mix(stance, &wound, Ease::Out.of(f32::from(self.charge) / full))
        } else {
            *stance
        };
        let life = (self.alive, self.fallen);
        let strikes = act.is_some_and(|(_, mv)| mv.motion.cut.is_some());
        let flinch = (self.flinch, strikes);
        let mut pose = dressed(pose, &self.body, self.gait, flinch, life);
        // A steep stoop crouches too, on whatever the legs do.
        figure::crouch(&mut pose, low);
        pose
    }
}

/// The share of its stoop a strike has `at` ticks into its motion: it comes in with the blend
/// out of the pose before it, and eases off before the end.
pub(crate) fn dip_share(motion: &Motion, at: f32) -> f32 {
    Ease::Smooth.of(at / BLEND_TICKS) * dip_left(motion, at)
}

/// The share of a strike's lean left `at` ticks into its motion: it eases off before the end.
fn dip_left(motion: &Motion, at: f32) -> f32 {
    Ease::Smooth.of((f32::from(motion.ticks) - at) / DIP_FADE_TICKS)
}

/// The pose of `motion` `at` ticks in, over `stance`, blended out of `from` (the pose the
/// motion began in) through its first ticks. Every humanoid body's motion is posed here: a
/// fighter's and a foe's (#1916).
pub(crate) fn acting(
    motion: &Motion,
    stance: &Channels,
    at: f32,
    from: Option<&Channels>,
) -> Channels {
    let pose = motion.pose(stance, at);
    match from {
        Some(from) if at < BLEND_TICKS => mix(from, &pose, Ease::Smooth.of(at / BLEND_TICKS)),
        _ => pose,
    }
}

/// `pose` with what the body does beyond its motion: what its legs do in the air or in a
/// stride at the `gait` phase, a roll, a stagger, a flinch of `flinch` ticks (in a move that
/// strikes or not), and a fall
/// `life.1` ticks after death when `life.0` (alive) is false. Every humanoid body is dressed
/// here: a fighter's and a foe's (#1916).
pub(crate) fn dressed(
    mut pose: Channels,
    body: &Body,
    gait: f32,
    (flinch, strikes): (u8, bool),
    (alive, fallen): (bool, u16),
) -> Channels {
    use channel::{HEAD, LEAN, MAIN_ARM, MAIN_LEG, OFF_ARM, OFF_LEG, SPIN, TUMBLE, WEAPON};
    if body.air {
        pose[MAIN_LEG..MAIN_LEG + 3].copy_from_slice(&[38.0, 8.0, 62.0]);
        pose[OFF_LEG..OFF_LEG + 3].copy_from_slice(&[-6.0, 8.0, 46.0]);
    } else if body.moving > 0.05 {
        // The stride: the legs swing against each other and each knee lifts as its leg
        // comes forward.
        let (swing, lift) = (libm::sinf(gait), libm::cosf(gait));
        let share = body.moving.clamp(0.0, 1.0);
        pose[MAIN_LEG] = 34.0 * share * swing;
        pose[MAIN_LEG + 2] = 10.0 + 46.0 * share * lift.max(0.0);
        pose[OFF_LEG] = -34.0 * share * swing;
        pose[OFF_LEG + 2] = 10.0 + 46.0 * share * (-lift).max(0.0);
        pose[LEAN] += 6.0 * share;
    }
    if let Some(through) = body.rolling {
        // Tucked, and once head over heels.
        pose[LEAN] = 42.0;
        pose[HEAD] = 30.0;
        for arm in [MAIN_ARM, OFF_ARM] {
            pose[arm..arm + 4].copy_from_slice(&[60.0, 10.0, 100.0, 30.0]);
        }
        for leg in [MAIN_LEG, OFF_LEG] {
            pose[leg..leg + 3].copy_from_slice(&[72.0, 8.0, 125.0]);
        }
        pose[TUMBLE] = 360.0 * through;
        pose[SPIN] = 0.0;
    }
    if body.stunned {
        let mut sagged = pose;
        sagged[LEAN] = -18.0;
        sagged[HEAD] = 24.0;
        for arm in [MAIN_ARM, OFF_ARM] {
            sagged[arm..arm + 4].copy_from_slice(&[10.0, 16.0, 20.0, 0.0]);
        }
        sagged[WEAPON..WEAPON + 2].copy_from_slice(&[80.0, 0.0]);
        pose = mix(&pose, &sagged, 0.85);
    }
    if flinch > 0 {
        let mut flinched = pose;
        // A strike goes on through a blow that does not stagger: only the head gives way.
        if !strikes {
            flinched[LEAN] = -16.0;
        }
        flinched[HEAD] = -12.0;
        let seconds = f32::from(flinch) / f32::from(TICK_HZ);
        pose = mix(&pose, &flinched, (seconds * 4.0).clamp(0.0, 1.0));
    }
    if !alive {
        let seconds = 0.001 + f32::from(fallen) / f32::from(TICK_HZ);
        pose[TUMBLE] = -88.0 * Ease::Out.of(seconds / FALL_SECONDS);
    }
    pose
}

impl Fighter {
    /// The fighter's body and gear where `stand` puts it, as it is now.
    #[must_use]
    pub fn parts(&self, kit: &Kit, stand: &Stand) -> Parts {
        if let Some((clip, tick)) = self.clip(kit) {
            let lean = self.clip_lean(kit, f32::from(tick));
            return clip.parts(tick, 0., lean, stand, &kit.weapon.gear);
        }
        figure::parts(&self.channels(kit, None), stand, &kit.weapon.gear)
    }

    /// How far a sampled strike leans to follow the look, `at` ticks in, in degrees: out of the
    /// lean the body had when the move began, as a posed strike blends out of its last pose.
    pub(crate) fn clip_lean(&self, kit: &Kit, at: f32) -> f32 {
        use channel::LEAN;
        let Some((act, mv)) = self
            .act
            .as_ref()
            .and_then(|act| Some((act, kit.mv(act.mv)?)))
        else {
            return 0.0;
        };
        let before = act
            .from_pose
            .as_ref()
            .map_or(0.0, |pose| pose[LEAN] - kit.stance[LEAN]);
        let into = Ease::Smooth.of(at / BLEND_TICKS);
        (before + (act.dip - before) * into) * dip_left(&mv.motion, at)
    }

    /// The lines the cutting limb lies along at `sample` of [`SWEEP_STEPS`] between the last
    /// tick (0) and this one ([`SWEEP_STEPS`]), on a body where `stand` puts it. `None`
    /// without a motion that cuts.
    #[must_use]
    pub fn limb_lines(&self, kit: &Kit, stand: &Stand, sample: u8) -> Option<Lines> {
        let (mv, tick) = self.doing(kit)?;
        let limb = mv.motion.cut?.limb;
        if let Some(clip) = mv.motion.clip {
            let (from, through) = (
                tick.saturating_sub(1),
                f32::from(sample) / f32::from(SWEEP_STEPS),
            );
            let lean = self.clip_lean(kit, f32::from(from) + through);
            let parts = clip.parts(from, through, lean, stand, &kit.weapon.gear);
            return Some(parts.limb(limb));
        }
        let at = f32::from(tick) - 1.0 + f32::from(sample) / f32::from(SWEEP_STEPS);
        let pose = self.channels(kit, Some(at));
        Some(figure::parts(&pose, stand, &kit.weapon.gear).limb(limb))
    }

    /// Where a shot of the move in progress leaves from, on a body where `stand` puts it: the
    /// weapon, or the main hand for a throw. Asked after the tick that reported the release,
    /// it is the pose of that tick.
    #[must_use]
    pub fn shot_origin(&self, kit: &Kit, stand: &Stand) -> V {
        let parts = self.parts(kit, stand);
        match self.doing(kit) {
            Some((mv, _)) if mv.motion.thrown => parts.hand,
            _ => parts.muzzle,
        }
    }
}

/// `pose` with its spin brought within half a turn, so a blend out of it takes the short way.
pub(crate) fn unspun(mut pose: Channels) -> Channels {
    let spin = &mut pose[channel::SPIN];
    *spin = ((*spin % 360.0) + 540.0) % 360.0 - 180.0;
    pose
}
