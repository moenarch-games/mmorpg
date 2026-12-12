//! Body-part hurt volumes (#1539, Atlas 5.2.i1539): every combatant's body as a small set of
//! capsules for its head, torso and limbs, so an attack has to reach the body it is drawn
//! hitting, and stepping, rolling or ducking a body part out of its path avoids it.
//!
//! - **The shapes.** [`hurt_volumes`] lists, per [`BodyPlan`] and [`HurtPose`], the capsules of
//!   one body in its own frame: feet at the origin, facing +Z, +X yaw 0's +X, in thousandths of
//!   the body's height. They are measured from the shipped models and clips by the native client
//!   like the blade sweeps (#1249): each volume is fitted to the skinned vertices its joints
//!   carry at the pose's frame. A training dummy's are authored from its procedural model.
//! - **The pose.** The game picks the pose from authoritative state (a roll, a jump, a strike or
//!   bite winding up, movement) and how far a wind-up has run, and [`place`] blends the resting
//!   pose toward it by that share, turns it to the facing and scales it to the body's height.
//! - **The tracks (#1604).** A humanoid's basic strikes, dodge roll and hit reactions (#1627,
//!   [`crate::reaction`]), and a beast's hit reactions (#1672), move the whole body through
//!   their clip, so a single pose cannot follow them: each has a [`HurtTrack`], its
//!   volumes every [`TRACK_STEP_TICKS`] ticks from the action's first tick, measured from the
//!   body the shared presenter draws at that tick of the zone's action (the strike fitted to the
//!   zone's contact, its recovery, a roll's tumble). [`PoseBlend::along`] blends the two keys
//!   either side of a tick, so the volumes follow the drawn body tick by tick.
//! - **The loops (#1645, #1692).** A humanoid's idle, walk and run, and a beast's walk and
//!   run, are measured evenly over their clip's cycle and keyed by the zone's clock (a beast's
//!   offset by its id, [`gait_clock`]), which both clients phase the drawn clip by, so the
//!   volumes swing with the drawn legs. A beast's two-joint legs are two volumes each.
//! - **The tests.** A placed body ([`PlacedHurt`]) answers whether a weapon's slash, a creature's
//!   striking body part, a swing's sector, an area or a projectile's flight reaches any of its
//!   volumes. Pure integer geometry, so every host and the browser resolve it alike.
//! - **The bounds (#1653).** Before placing a body, an attack tests its [`HurtBound`], a
//!   cylinder about its feet baked from every table its plan has, and passes over a body that
//!   bound rules out; only a body it may reach is placed and tested volume by volume.
//!
//! - **The body description (#1692).** [`body`] adds, per plan, the idle footprint, each
//!   attack's striking part and its path, each strike's drawn blade, and checks that every
//!   shape the zone simulates agrees with the drawn body.
//!
//! Movement and collision keep their bodies; these volumes only decide who an attack reaches.

use sim_foundation::physics::Vec3i;
use sim_foundation::trig;

use crate::melee::{StrikeVariant, WeaponFamily};

pub mod body;
mod bound;
mod shapes;
mod tracks;
pub use bound::{CAST_TRACK_IDS, HurtBound, PlanBound, ROUNDING_UNITS, plan_bound};
pub use shapes::{blow_point, measured_volumes};
pub use tracks::{
    ROLL_TURN, TRACK_STEP_TICKS, gait_track, get_up_ticks, loop_track, reaction_ticks, track_keys,
};

/// What a volume is part of; labels for debugging and review only, every part takes the same
/// damage.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, strum::VariantArray)]
pub enum BodyPart {
    Head,
    Torso,
    Arm,
    Leg,
    Tail,
    Wing,
}

impl BodyPart {
    /// Every part, in code order.
    pub const ALL: [Self; 6] = [
        Self::Head,
        Self::Torso,
        Self::Arm,
        Self::Leg,
        Self::Tail,
        Self::Wing,
    ];

    /// The wire code (#1817): its place in [`Self::ALL`].
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::Head => 0,
            Self::Torso => 1,
            Self::Arm => 2,
            Self::Leg => 3,
            Self::Tail => 4,
            Self::Wing => 5,
        }
    }

    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        if (code as usize) < Self::ALL.len() {
            Some(Self::ALL[code as usize])
        } else {
            None
        }
    }

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Head => "head",
            Self::Torso => "torso",
            Self::Arm => "arm",
            Self::Leg => "leg",
            Self::Tail => "tail",
            Self::Wing => "wing",
        }
    }
}

/// One capsule of a body in its own frame, in thousandths of its height: its axis's two ends
/// and its radius.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HurtVolume {
    pub part: BodyPart,
    pub ends: [[i16; 3]; 2],
    pub radius: i16,
}

impl HurtVolume {
    #[must_use]
    pub const fn new(part: BodyPart, ends: [[i16; 3]; 2], radius: i16) -> Self {
        Self { part, ends, radius }
    }
}

/// A body plan: the shapes one rig's models share.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, strum::VariantArray)]
pub enum BodyPlan {
    /// Players, humanoid enemies and NPCs: the one humanoid rig.
    Humanoid,
    Wolf,
    Boar,
    Rat,
    Bear,
    Spider,
    Lurker,
    Lynx,
    Adder,
    Bat,
    Crayfish,
    Stag,
    Badger,
    Ram,
    Toad,
    /// The Mirefin Lurker and Old Tarnjaw (#1704): the monsters kit's own upright rig.
    Mirefin,
    /// The Hill Ogre and the Shrine Warden (#1704).
    Ogre,
    /// A Necromancer's summoned skeleton (#1704).
    Skeleton,
    /// A practice dummy (Atlas 5.2.i1516): a post, a torso-wide body and a head.
    Dummy,
}

impl BodyPlan {
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Humanoid => "humanoid",
            Self::Wolf => "wolf",
            Self::Boar => "boar",
            Self::Rat => "rat",
            Self::Bear => "bear",
            Self::Spider => "spider",
            Self::Lurker => "lurker",
            Self::Lynx => "lynx",
            Self::Adder => "adder",
            Self::Bat => "bat",
            Self::Crayfish => "crayfish",
            Self::Stag => "stag",
            Self::Badger => "badger",
            Self::Ram => "ram",
            Self::Toad => "toad",
            Self::Mirefin => "mirefin",
            Self::Ogre => "ogre",
            Self::Skeleton => "skeleton",
            Self::Dummy => "dummy",
        }
    }
}

/// What a body is doing, read from authoritative state.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum HurtPose {
    /// Standing, or anything without its own pose.
    Stand,
    /// Running or walking: the run's mid-stride.
    Move,
    /// A humanoid in the air.
    Air,
    /// A humanoid's jumping strike with a `family` weapon at its touchdown frame, which the
    /// clients hold while the body is still in the air (#900).
    JumpStrike(WeaponFamily),
    /// A creature's attack at its contact frame: its quick one, or its heavy one.
    Attack { heavy: bool },
}

impl HurtPose {
    /// Every pose a generated table lists, in order.
    pub const ALL: [Self; 13] = [
        Self::Stand,
        Self::Move,
        Self::Air,
        Self::JumpStrike(WeaponFamily::Unarmed),
        Self::JumpStrike(WeaponFamily::Sword),
        Self::JumpStrike(WeaponFamily::Mace),
        Self::JumpStrike(WeaponFamily::Dagger),
        Self::JumpStrike(WeaponFamily::Staff),
        Self::JumpStrike(WeaponFamily::Spear),
        Self::JumpStrike(WeaponFamily::Bow),
        Self::JumpStrike(WeaponFamily::TwoHanded),
        Self::Attack { heavy: false },
        Self::Attack { heavy: true },
    ];

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Stand => "stand",
            Self::Move => "move",
            Self::Air => "air",
            Self::JumpStrike(_) => "jump-strike",
            Self::Attack { heavy: false } => "attack-quick",
            Self::Attack { heavy: true } => "attack-heavy",
        }
    }
}

/// An action whose volumes a measured track follows tick by tick (#1604).
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum HurtTrack {
    /// A humanoid's basic standing or running strike with a `family` weapon, from its press
    /// through its wind-up, contact and recovery.
    Strike(WeaponFamily, StrikeVariant),
    /// A humanoid's dodge roll (#516), from its first tick, in the frame of the roll's travel.
    Roll,
    /// A humanoid's jump (#1645) from its take-off: the jump's start rising, then the air
    /// loop until it lands.
    Jump,
    /// A humanoid's landing (#1645) from its touchdown.
    Land,
    /// A humanoid's cast or channel of the ability with this code (#1645), from its first
    /// tick, holding a `family` weapon.
    Cast(u32, WeaponFamily),
    /// A creature's `heavy` or quick attack (#1645) from the first tick of its wind-up to its
    /// contact, its body posed by the clips both clients play over it.
    Bite(BodyPlan, bool),
    /// A loop a humanoid plays over and over (#1645): its key is the zone tick, which phases
    /// the loop's clip in both the zone and the clients ([`loop_phase`]).
    Loop(HurtLoop),
    /// A `plan` body's hit reaction (#1627; a beast's, #1672), from the tick of the blow, in
    /// the frame of its facing.
    Reaction(BodyPlan, crate::reaction::HitReaction),
    /// A `plan` beast's walk or run (#1692): a loop like a humanoid's, its key the beast's
    /// gait clock ([`gait_clock`]), which both clients phase the drawn gait by too.
    Gait(BodyPlan, Gait),
}

/// How a beast travels (#1692), as both clients pick its gait clip from the projected motion:
/// faster than [`RUN_GAIT_UNITS_PER_SECOND`] and not backing away it runs, else it walks.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum Gait {
    Walk,
    Run,
}

impl Gait {
    pub const ALL: [Self; 2] = [Self::Walk, Self::Run];

    /// The gait of a body travelling `x` and `z` whole units a tick (as projected), `backing`
    /// away from its facing or not; `None` standing still.
    #[must_use]
    pub const fn of(x: i64, z: i64, backing: bool) -> Option<Self> {
        if x == 0 && z == 0 {
            return None;
        }
        let tick_hz = sim_foundation::TICK_HZ as i64;
        let per_second = (x * x + z * z) * tick_hz * tick_hz;
        let run = RUN_GAIT_UNITS_PER_SECOND as i64;
        Some(if per_second > run * run && !backing {
            Self::Run
        } else {
            Self::Walk
        })
    }
}

/// The clock a beast's gait loop is phased by (#1692): the zone tick, offset by a spread of
/// its `unit` id, so a pack does not stride in lockstep. The zone keys the beast's volumes and
/// both clients the drawn gait by it.
#[must_use]
pub const fn gait_clock(tick: u64, unit: u32) -> u64 {
    tick.wrapping_add((unit as u64).wrapping_mul(2_654_435_761) % 65_536)
}

/// Which way a gait travels from the body's facing (#1645), as the clients pick its clip:
/// within 60° of the facing forward, beyond 120° back, else to a side.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum Heading {
    Forward,
    Back,
    Left,
    Right,
}

impl Heading {
    pub const ALL: [Self; 4] = [Self::Forward, Self::Back, Self::Left, Self::Right];

    /// The heading of travel `forward` along the facing and `left` across it (any scale).
    #[must_use]
    pub const fn of(forward: i64, left: i64) -> Self {
        // tan 60° = √3: within it when the cross component's square is at most 3 times the
        // along one's.
        if left.saturating_mul(left) <= forward.saturating_mul(forward).saturating_mul(3) {
            if forward >= 0 {
                Self::Forward
            } else {
                Self::Back
            }
        } else if left > 0 {
            Self::Left
        } else {
            Self::Right
        }
    }
}

/// Ground speed (units per second) above which a humanoid's travel runs rather than walks
/// (#515, #1645): the player's 6.3 m/s run does, a snared one walks. The clients pick the run
/// clip by it and the zone the run's loop.
pub const RUN_GAIT_UNITS_PER_SECOND: i32 = 320;

/// What a looping humanoid body does (#1645).
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum LoopMotion {
    /// Standing still.
    Idle,
    /// Travelling at or below the walk's speed (a snared run), `Heading` from the facing.
    Walk(Heading),
    /// Travelling faster: the run, a strafe or the backpedal.
    Run(Heading),
}

/// A looping humanoid body (#1645): its motion, holding a `family` weapon, drawn or not.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct HurtLoop {
    pub motion: LoopMotion,
    pub family: WeaponFamily,
    pub drawn: bool,
}

/// A measured loop (#1645): its keys evenly over one cycle of its clip, the cycle's length in
/// thousandths of a tick of clip time and the rate the clip plays at, in thousandths.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LoopTrack {
    pub keys: &'static [&'static [HurtVolume]],
    pub cycle: u32,
    pub rate: u16,
}

/// A loop clip `seconds` long as a cycle in thousandths of a tick (#1645): the one rounding
/// the zone's tables and the clients' clocks share, so their phases never drift apart.
#[must_use]
pub fn loop_cycle(seconds: f32) -> u32 {
    // A clip is a few seconds: far inside u32.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let cycle = (f64::from(seconds) * f64::from(sim_foundation::TICK_HZ) * 1_000.).round() as u32;
    cycle.max(1)
}

/// How far into its cycle (thousandths of a tick of clip time) a loop playing at `rate`
/// thousandths with a `cycle` stands at zone tick `tick` (#1645): the zone's tick is the one
/// clock of every loop, so the volumes and the drawn clip keep the same phase.
#[must_use]
pub const fn loop_phase(tick: u64, rate: u16, cycle: u32) -> u32 {
    let cycle = if cycle == 0 { 1 } else { cycle as u64 };
    ((tick % cycle) * rate as u64 % cycle) as u32
}

/// [`loop_phase`] at a fractional tick, in seconds of clip time: where the clients pin a
/// loop's clip between two ticks.
#[must_use]
pub fn loop_seconds(tick: f64, rate: u16, cycle: u32) -> f64 {
    let cycle = f64::from(cycle.max(1));
    let whole = tick.floor();
    // The whole ticks' phase exactly, then the fraction's.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let base = f64::from(loop_phase(whole.max(0.) as u64, rate, cycle as u32));
    let phase = (base + (tick - whole) * f64::from(rate)).rem_euclid(cycle);
    phase / 1_000. / f64::from(sim_foundation::TICK_HZ)
}

/// Ticks between two keys of `track`: every tick for a hit reaction (#1627) and a creature's
/// attack (#1692), whose short, quick clip (a beast's thin shins swinging) a blend over several
/// ticks would trail, for a dodge roll, whose tumble turns the body
/// over faster than a blend of keys three ticks apart follows, and for a running strike, whose
/// first ticks blend the drawn body out of the run's stride within three ticks (#1692);
/// [`TRACK_STEP_TICKS`] for the others.
#[must_use]
pub const fn track_step(track: HurtTrack) -> u16 {
    match track {
        HurtTrack::Reaction(..)
        | HurtTrack::Bite(..)
        | HurtTrack::Roll
        | HurtTrack::Strike(_, StrikeVariant::Running) => 1,
        _ => TRACK_STEP_TICKS,
    }
}

/// The yaw a humanoid's dodge roll's tail (#1692) turns its keys to `since` ticks after the
/// roll ended: the facing, turned by the share of `turn` (the drawn heading's turn off the
/// facing as the roll ended, signed yaw units) both clients still draw then ([`ROLL_TURN`]).
#[must_use]
pub fn roll_tail_yaw(facing: u16, turn: i16, since: u64) -> u16 {
    let share = usize::try_from(since)
        .ok()
        .and_then(|at| ROLL_TURN.get(at))
        .copied()
        .unwrap_or(0);
    let off = i32::from(turn) * i32::from(share) / 1_000;
    facing.wrapping_add_signed(i16::try_from(off).unwrap_or(turn))
}

/// The most volumes one body has.
pub const MAX_VOLUMES: usize = 20;

/// A practice dummy (Atlas 5.2.i1516): its post, its torso-wide body and its head, from its
/// procedural model's proportions. It never moves, so every pose is this one.
const DUMMY: [HurtVolume; 3] = [
    HurtVolume::new(BodyPart::Leg, [[0, 60, 0], [0, 300, 0]], 60),
    HurtVolume::new(BodyPart::Torso, [[0, 420, 0], [0, 700, 0]], 160),
    HurtVolume::new(BodyPart::Head, [[0, 880, 0], [0, 880, 0]], 110),
];

/// The volumes of `plan` in `pose`: the measured shape, else its standing one, which every
/// plan has.
#[must_use]
pub fn hurt_volumes(plan: BodyPlan, pose: HurtPose) -> &'static [HurtVolume] {
    if plan == BodyPlan::Dummy {
        return &DUMMY;
    }
    measured_volumes(plan, pose)
        .or_else(|| measured_volumes(plan, HurtPose::Stand))
        .unwrap_or(&[])
}

/// Where a creature's attack strikes from at its contact frame, in its own frame like a
/// volume: the end of the body part reaching furthest ahead (its muzzle, a claw, its antlers)
/// and that part's radius.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BlowPoint {
    pub part: BodyPart,
    pub at: [i16; 3],
    pub radius: i16,
}

/// A body's pose: the volumes `from` blended toward `to` by `permille`, two lists of a plan's
/// volumes in the same order.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PoseBlend {
    pub from: &'static [HurtVolume],
    pub to: &'static [HurtVolume],
    pub permille: u16,
}

impl PoseBlend {
    /// `plan` in `pose`.
    #[must_use]
    pub fn at(plan: BodyPlan, pose: HurtPose) -> Self {
        Self::of(hurt_volumes(plan, pose))
    }

    /// Exactly `volumes`.
    #[must_use]
    pub const fn of(volumes: &'static [HurtVolume]) -> Self {
        Self {
            from: volumes,
            to: volumes,
            permille: 1_000,
        }
    }

    /// `from` toward `to`, `done` of `whole` of the way.
    #[must_use]
    pub const fn toward(
        from: &'static [HurtVolume],
        to: &'static [HurtVolume],
        done: u32,
        whole: u32,
    ) -> Self {
        let permille = if whole == 0 || done >= whole {
            1_000
        } else {
            (done * 1_000 / whole) as u16
        };
        Self { from, to, permille }
    }

    /// `tick` ticks into `track`: its two keys either side, blended. `None` once the track has
    /// run out, when the body is back in its resting pose.
    ///
    /// A [`HurtTrack::Loop`]'s `tick` is the zone tick, a [`HurtTrack::Gait`]'s the beast's
    /// [`gait_clock`]: its keys wrap round its cycle and it
    /// never runs out, `None` only when it was not measured. A jump holds its last key while
    /// the body is still falling.
    #[must_use]
    pub fn along(track: HurtTrack, tick: u64) -> Option<Self> {
        if let HurtTrack::Loop(motion) = track {
            return Self::looping(loop_track(motion)?, tick);
        }
        if let HurtTrack::Gait(plan, gait) = track {
            return Self::looping(gait_track(plan, gait)?, tick);
        }
        let keys = track_keys(track);
        let step = u64::from(track_step(track));
        let tick = if track == HurtTrack::Jump {
            tick.min((keys.len() as u64).saturating_sub(1) * step)
        } else {
            tick
        };
        let key = usize::try_from(tick / step).ok()?;
        let from = *keys.get(key)?;
        let to = keys.get(key + 1).copied().unwrap_or(from);
        // Below the step, so a u32.
        #[allow(clippy::cast_possible_truncation)]
        Some(Self::toward(from, to, (tick % step) as u32, step as u32))
    }

    /// `track` at zone tick `tick`: its two keys either side of the loop's phase, blended.
    fn looping(track: LoopTrack, tick: u64) -> Option<Self> {
        let count = u64::try_from(track.keys.len()).ok().filter(|&n| n > 0)?;
        let cycle = u64::from(track.cycle.max(1));
        let at = u64::from(loop_phase(tick, track.rate, track.cycle)) * count;
        let key = usize::try_from(at / cycle).ok()?;
        let from = *track.keys.get(key)?;
        let to = track.keys[(key + 1) % track.keys.len()];
        // Both below the cycle, so u32.
        #[allow(clippy::cast_possible_truncation)]
        Some(Self::toward(from, to, (at % cycle) as u32, cycle as u32))
    }
}

/// One placed capsule, in world units.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Capsule {
    pub ends: [[i32; 3]; 2],
    pub radius: i32,
}

/// The part of a placed capsule, kept beside it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PlacedVolume {
    pub part: BodyPart,
    pub capsule: Capsule,
}

/// A body's volumes placed in the world: turned to its facing, scaled to its height and
/// standing on its feet. Fixed capacity, so placing one never allocates.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PlacedHurt {
    volumes: [Capsule; MAX_VOLUMES],
    parts: [BodyPart; MAX_VOLUMES],
    len: u8,
    /// Lowest and highest point of any volume.
    span: [i32; 2],
}

impl Default for PlacedHurt {
    fn default() -> Self {
        Self {
            volumes: [Capsule::default(); MAX_VOLUMES],
            parts: [BodyPart::Torso; MAX_VOLUMES],
            len: 0,
            span: [0, 0],
        }
    }
}

/// `value` thousandths of `height`.
const fn scaled(value: i16, height: i32) -> i64 {
    value as i64 * height as i64 / 1_000
}

/// The body in `pose`, standing on `feet`, facing `facing` and `height` units tall.
#[must_use]
pub fn place(pose: PoseBlend, feet: Vec3i, facing: u16, height: i32) -> PlacedHurt {
    let (from, to) = (pose.from, pose.to);
    // A pose of another volume count (never generated) holds its resting one.
    let (to, share) = if to.len() == from.len() {
        (to, i64::from(pose.permille.min(1_000)))
    } else {
        (from, 0)
    };
    let (sin_yaw, cos_yaw) = trig::direction(facing);
    let (sin_yaw, cos_yaw) = (i64::from(sin_yaw), i64::from(cos_yaw));
    let one = i64::from(trig::TRIG_ONE);
    let blend = |a: i16, b: i16| {
        scaled(a, height) + (scaled(b, height) - scaled(a, height)) * share / 1_000
    };
    let point = |a: [i16; 3], b: [i16; 3]| {
        let (x, y, z) = (blend(a[0], b[0]), blend(a[1], b[1]), blend(a[2], b[2]));
        let world_x = (x * cos_yaw + z * sin_yaw) / one;
        let world_z = (z * cos_yaw - x * sin_yaw) / one;
        // A body is a few metres at most, far inside i32.
        #[allow(clippy::cast_possible_truncation)]
        [
            feet.x + world_x as i32,
            feet.y + y as i32,
            feet.z + world_z as i32,
        ]
    };
    let mut placed = PlacedHurt::default();
    let mut span = [i32::MAX, i32::MIN];
    for (index, (a, b)) in from.iter().zip(to).take(MAX_VOLUMES).enumerate() {
        #[allow(clippy::cast_possible_truncation)]
        let radius = blend(a.radius, b.radius).max(1) as i32;
        let ends = [point(a.ends[0], b.ends[0]), point(a.ends[1], b.ends[1])];
        for end in ends {
            span = [span[0].min(end[1] - radius), span[1].max(end[1] + radius)];
        }
        placed.volumes[index] = Capsule { ends, radius };
        placed.parts[index] = a.part;
        #[allow(clippy::cast_possible_truncation)]
        {
            placed.len = index as u8 + 1;
        }
    }
    placed.span = if placed.len == 0 {
        [feet.y, feet.y]
    } else {
        span
    };
    placed
}

impl PlacedHurt {
    /// The body held down below height `top` (#1605): a body kept low under a ceiling, its
    /// volumes' ends drawn toward its feet at `feet_y` in proportion, and none reaching past
    /// `top`. A body that already fits is returned as it is.
    #[must_use]
    pub fn held_below(mut self, feet_y: i32, top: i32) -> Self {
        let (low, high) = (self.span[0], self.span[1]);
        if high <= top || high <= feet_y {
            return self;
        }
        let (room, tall) = (i64::from(top - feet_y).max(0), i64::from(high - feet_y));
        let mut span = [i32::MAX, i32::MIN];
        for volume in &mut self.volumes[..usize::from(self.len)] {
            for end in &mut volume.ends {
                let lifted = i64::from(end[1] - feet_y) * room / tall;
                // Within the body's own height, so within i32.
                #[allow(clippy::cast_possible_truncation)]
                let pressed = feet_y + lifted as i32;
                end[1] = pressed.min(top - volume.radius).max(feet_y.min(end[1]));
                span = [
                    span[0].min(end[1] - volume.radius),
                    span[1].max(end[1] + volume.radius),
                ];
            }
        }
        self.span = if self.len == 0 { [low, high] } else { span };
        self
    }
}

/// [`place`]s a creature's [`BlowPoint`]: where its blow strikes from in the world and how far
/// around it it reaches.
#[must_use]
pub fn place_blow(blow: BlowPoint, feet: Vec3i, facing: u16, height: i32) -> ([i32; 3], i32) {
    let (sin_yaw, cos_yaw) = trig::direction(facing);
    let (sin_yaw, cos_yaw) = (i64::from(sin_yaw), i64::from(cos_yaw));
    let one = i64::from(trig::TRIG_ONE);
    let [x, y, z] = blow.at.map(|axis| scaled(axis, height));
    let world_x = (x * cos_yaw + z * sin_yaw) / one;
    let world_z = (z * cos_yaw - x * sin_yaw) / one;
    #[allow(clippy::cast_possible_truncation)]
    (
        [
            feet.x + world_x as i32,
            feet.y + y as i32,
            feet.z + world_z as i32,
        ],
        scaled(blow.radius, height).max(1) as i32,
    )
}

type P = [i64; 3];

fn sub(a: P, b: P) -> P {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: P, b: P) -> i64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn wide(point: [i32; 3]) -> P {
    point.map(i64::from)
}

/// The point of the segment `a`–`b` nearest `p`.
fn nearest_on_segment(p: P, a: P, b: P) -> P {
    let (d, ap) = (sub(b, a), sub(p, a));
    let length = dot(d, d);
    let along = dot(ap, d);
    if length == 0 || along <= 0 {
        return a;
    }
    if along >= length {
        return b;
    }
    [0, 1, 2].map(|axis| a[axis] + d[axis] * along / length)
}

/// Where an accepted weapon slash frame touches a body (#1817).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SegmentContact {
    /// On the accepted volume toward the blade, in the body's world units.
    pub point: [i32; 3],
    pub part: BodyPart,
}

/// The squared distance from `p` to the segment `a`–`b`.
fn point_segment_squared(p: P, a: P, b: P) -> i64 {
    let (d, ap) = (sub(b, a), sub(p, a));
    let length = dot(d, d);
    let along = dot(ap, d);
    if length == 0 || along <= 0 {
        return dot(ap, ap);
    }
    if along >= length {
        let bp = sub(p, b);
        return dot(bp, bp);
    }
    let away = i128::from(dot(ap, ap)) * i128::from(length) - i128::from(along).pow(2);
    // At most |ap|², an i64.
    #[allow(clippy::cast_possible_truncation)]
    {
        (away / i128::from(length)).max(0) as i64
    }
}

/// Steps along a segment for its nearest point to another.
const SEARCH_STEPS: i64 = 1_024;
/// The steps [`PlacedHurt::flight_entry`] counts along a flight.
pub const FLIGHT_STEPS: i64 = SEARCH_STEPS;

/// The point `step` of [`SEARCH_STEPS`] along `a`–`b`.
fn along(a: P, b: P, step: i64) -> P {
    [0, 1, 2].map(|axis| a[axis] + (b[axis] - a[axis]) * step / SEARCH_STEPS)
}

/// The nearest step along `a`–`b` to the segment `c`–`d` and its squared distance: the distance
/// along a segment to a convex set is convex, so a ternary search finds its minimum.
fn nearest_step(a: P, b: P, c: P, d: P) -> (i64, i64) {
    let at = |step: i64| point_segment_squared(along(a, b, step), c, d);
    let (mut low, mut high) = (0, SEARCH_STEPS);
    while high - low > 2 {
        let (left, right) = (low + (high - low) / 3, high - (high - low) / 3);
        if at(left) <= at(right) {
            high = right;
        } else {
            low = left;
        }
    }
    (low..=high)
        .map(|step| (at(step), step))
        .min()
        .map_or((0, i64::MAX), |(distance, step)| (step, distance))
}

/// Squared reach, saturating.
fn squared(value: i32) -> i64 {
    i64::from(value).saturating_mul(i64::from(value))
}

/// How many points along each axis a sector or band test checks: its ends and three between.
const AXIS_SAMPLES: i64 = 4;

/// The work one placed body's tests did, for the work contract (#1539).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct HurtWork {
    /// Volume tests run.
    pub volume_tests: u64,
    /// Point-to-segment distances evaluated.
    pub distance_evaluations: u64,
}

impl PlacedHurt {
    /// One capsule standing for the box `centre ± half` (a prop): along its longest axis, as
    /// thick as its larger other half extent.
    #[must_use]
    pub fn from_box(centre: [i32; 3], half: [i32; 3]) -> Self {
        let long = (0..3)
            .max_by_key(|&axis| (half[axis], 3 - axis))
            .unwrap_or(1);
        let radius = (0..3)
            .filter(|&axis| axis != long)
            .map(|axis| half[axis])
            .max()
            .unwrap_or(0)
            .max(1);
        let reach = (half[long] - radius).max(0);
        let mut ends = [centre, centre];
        ends[0][long] -= reach;
        ends[1][long] += reach;
        let mut placed = Self {
            len: 1,
            span: [centre[1] - half[1], centre[1] + half[1]],
            ..Self::default()
        };
        placed.volumes[0] = Capsule { ends, radius };
        placed
    }

    /// A body of `volumes` already placed in the world, in their order (mmorpg#1904): a body
    /// whose pose its own skeleton gives. At most [`MAX_VOLUMES`] are kept; a radius is at least
    /// one unit.
    #[must_use]
    pub fn from_volumes(volumes: impl IntoIterator<Item = PlacedVolume>) -> Self {
        let mut placed = Self::default();
        let mut span = [i32::MAX, i32::MIN];
        for (index, volume) in volumes.into_iter().take(MAX_VOLUMES).enumerate() {
            let capsule = Capsule {
                ends: volume.capsule.ends,
                radius: volume.capsule.radius.max(1),
            };
            for end in capsule.ends {
                span = [
                    span[0].min(end[1] - capsule.radius),
                    span[1].max(end[1] + capsule.radius),
                ];
            }
            placed.volumes[index] = capsule;
            placed.parts[index] = volume.part;
            #[allow(clippy::cast_possible_truncation)]
            {
                placed.len = index as u8 + 1;
            }
        }
        if placed.len > 0 {
            placed.span = span;
        }
        placed
    }

    /// Its volumes, with their parts.
    pub fn volumes(&self) -> impl Iterator<Item = PlacedVolume> + '_ {
        self.volumes[..usize::from(self.len)]
            .iter()
            .zip(&self.parts)
            .map(|(&capsule, &part)| PlacedVolume { part, capsule })
    }

    /// How many volumes it has.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.len as usize
    }

    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// The lowest and highest point any volume reaches.
    #[must_use]
    pub const fn span(&self) -> [i32; 2] {
        self.span
    }

    /// A point inside its torso (or its first volume): where an aimed shot meets it.
    #[must_use]
    pub fn aim_point(&self) -> Option<[i32; 3]> {
        let index = (0..usize::from(self.len))
            .find(|&index| self.parts[index] == BodyPart::Torso)
            .or((self.len > 0).then_some(0))?;
        let [a, b] = self.volumes[index].ends;
        Some([0, 1, 2].map(|axis| a[axis] + (b[axis] - a[axis]) / 2))
    }

    /// First accepted capsule and nearest step, in authored volume order. Both coverage and
    /// contact extraction use the same squared-distance predicate and broad-phase rejection.
    fn segment_witness(
        &self,
        ends: [[i32; 3]; 2],
        radius: i32,
        work: &mut HurtWork,
    ) -> Option<(usize, i64)> {
        let [a, b] = ends.map(wide);
        let middle = along(a, b, SEARCH_STEPS / 2);
        let half = dot(sub(b, a), sub(b, a)).isqrt() / 2 + 1;
        self.volumes[..usize::from(self.len)]
            .iter()
            .enumerate()
            .find_map(|(index, capsule)| {
                work.volume_tests += 1;
                let [c, d] = capsule.ends.map(wide);
                let reach = i64::from(radius) + i64::from(capsule.radius);
                work.distance_evaluations += 1;
                if point_segment_squared(middle, c, d) > (reach + half).pow(2) {
                    return None;
                }
                let (step, distance) = nearest_step(a, b, c, d);
                work.distance_evaluations += 40;
                (distance <= reach * reach).then_some((index, step))
            })
    }

    /// Whether the segment `ends` passes within `radius` of any volume (a weapon's slash).
    #[must_use]
    pub fn touches_segment(&self, ends: [[i32; 3]; 2], radius: i32, work: &mut HurtWork) -> bool {
        self.segment_witness(ends, radius, work).is_some()
    }

    /// The accepted capsule's contact, or `None` if the segment misses every volume.
    #[must_use]
    pub fn segment_contact(
        &self,
        ends: [[i32; 3]; 2],
        radius: i32,
        work: &mut HurtWork,
    ) -> Option<SegmentContact> {
        let (index, step) = self.segment_witness(ends, radius, work)?;
        let [a, b] = ends.map(wide);
        let capsule = self.volumes[index];
        let [c, d] = capsule.ends.map(wide);
        let blade = along(a, b, step);
        let axis = nearest_on_segment(blade, c, d);
        let toward = sub(blade, axis);
        let length = dot(toward, toward).isqrt();
        let surface = if length == 0 {
            axis
        } else {
            [0, 1, 2].map(|i| axis[i] + toward[i] * i64::from(capsule.radius) / length)
        };
        Some(SegmentContact {
            point: surface.map(|v| i32::try_from(v).unwrap_or(0)),
            part: self.parts[index],
        })
    }

    /// Whether a ball at `centre` of `radius` touches any volume (a creature's striking part).
    #[must_use]
    pub fn touches_ball(&self, centre: [i32; 3], radius: i32, work: &mut HurtWork) -> bool {
        let p = wide(centre);
        self.volumes[..usize::from(self.len)].iter().any(|capsule| {
            work.volume_tests += 1;
            work.distance_evaluations += 1;
            let [c, d] = capsule.ends.map(wide);
            point_segment_squared(p, c, d) <= squared(radius.saturating_add(capsule.radius))
        })
    }

    /// Whether a swing from `origin` toward `facing` covers any volume: a point of its axis
    /// within `reach` (XZ), inside `half_width` either side of the facing and, with a `band`,
    /// the volume's height there overlapping it above `origin`'s height. A point on the origin
    /// is always inside the arc.
    #[must_use]
    pub fn in_swing(
        &self,
        origin: [i32; 3],
        facing: u16,
        reach: i32,
        half_width: u16,
        band: Option<[i32; 2]>,
        work: &mut HurtWork,
    ) -> bool {
        let reach = squared(reach);
        self.volumes[..usize::from(self.len)].iter().any(|capsule| {
            work.volume_tests += 1;
            let [a, b] = capsule.ends.map(wide);
            (0..=AXIS_SAMPLES).any(|sample| {
                work.distance_evaluations += 1;
                let p = [0, 1, 2].map(|axis| a[axis] + (b[axis] - a[axis]) * sample / AXIS_SAMPLES);
                let [dx, dz] = [p[0] - i64::from(origin[0]), p[2] - i64::from(origin[2])];
                if dx * dx + dz * dz > reach {
                    return false;
                }
                if let Some([low, high]) = band {
                    let y = p[1] - i64::from(origin[1]);
                    let r = i64::from(capsule.radius);
                    if y + r < i64::from(low) || y - r > i64::from(high) {
                        return false;
                    }
                }
                // Within reach, so the offset fits i32.
                #[allow(clippy::cast_possible_truncation)]
                crate::swing::within_arc([dx as i32, dz as i32], facing, half_width)
            })
        })
    }

    /// The squared XZ distance from `point` to the nearest volume's surface: zero inside one.
    #[must_use]
    pub fn xz_distance_squared(&self, point: [i32; 2], work: &mut HurtWork) -> i64 {
        let p = [i64::from(point[0]), 0, i64::from(point[1])];
        self.volumes[..usize::from(self.len)]
            .iter()
            .map(|capsule| {
                work.volume_tests += 1;
                work.distance_evaluations += 1;
                let [a, b] = capsule
                    .ends
                    .map(|[x, _, z]| [i64::from(x), 0, i64::from(z)]);
                let distance = point_segment_squared(p, a, b).isqrt();
                (distance - i64::from(capsule.radius)).max(0).pow(2)
            })
            .min()
            .unwrap_or(i64::MAX)
    }

    /// How far along the flight `from`–`to` (in [`SEARCH_STEPS`]ths) a point within `radius`
    /// first meets a volume, if it does.
    #[must_use]
    pub fn flight_entry(
        &self,
        from: [i32; 3],
        to: [i32; 3],
        radius: i32,
        work: &mut HurtWork,
    ) -> Option<i64> {
        let [a, b] = [from, to].map(wide);
        self.volumes[..usize::from(self.len)]
            .iter()
            .filter_map(|capsule| {
                work.volume_tests += 1;
                let [c, d] = capsule.ends.map(wide);
                let reach = squared(radius.saturating_add(capsule.radius));
                let (nearest, distance) = nearest_step(a, b, c, d);
                work.distance_evaluations += 40;
                if distance > reach {
                    return None;
                }
                // Before its nearest point the distance only falls: the first step within reach.
                let (mut low, mut high) = (0, nearest);
                while low < high {
                    work.distance_evaluations += 1;
                    let middle = (low + high) / 2;
                    if point_segment_squared(along(a, b, middle), c, d) <= reach {
                        high = middle;
                    } else {
                        low = middle + 1;
                    }
                }
                Some(low)
            })
            .min()
    }

    /// Whether any volume overlaps the box `centre ± half` (a trap's blade, a hazard).
    #[must_use]
    pub fn overlaps_box(&self, centre: [i32; 3], half: [i32; 3], work: &mut HurtWork) -> bool {
        self.volumes[..usize::from(self.len)].iter().any(|capsule| {
            work.volume_tests += 1;
            let [a, b] = capsule.ends.map(wide);
            (0..=AXIS_SAMPLES).any(|sample| {
                work.distance_evaluations += 1;
                let p = [0, 1, 2].map(|axis| a[axis] + (b[axis] - a[axis]) * sample / AXIS_SAMPLES);
                (0..3)
                    .map(|axis| {
                        let gap = ((p[axis] - i64::from(centre[axis])).abs()
                            - i64::from(half[axis]))
                        .max(0);
                        gap * gap
                    })
                    .sum::<i64>()
                    <= squared(capsule.radius)
            })
        })
    }
}

/// A placed body's position for [`place`]: the feet below a body centre `centre` whose half
/// height is `half_height`.
#[must_use]
pub const fn feet_below(centre: Vec3i, half_height: i32) -> Vec3i {
    Vec3i::new(centre.x, centre.y - half_height, centre.z)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contact_uses_the_accepted_capsule_not_a_rounded_near_miss() {
        let mut body = PlacedHurt::from_box([0, 0, 0], [10, 10, 10]);
        body.parts[0] = BodyPart::Head;
        let grazing = [[11, 1, 0]; 2];
        let mut work = HurtWork::default();
        assert!(!body.touches_segment(grazing, 1, &mut work));
        assert_eq!(body.segment_contact(grazing, 1, &mut work), None);

        body.len = 2;
        body.volumes[1] = Capsule {
            ends: [[11, 1, 5]; 2],
            radius: 5,
        };
        body.parts[1] = BodyPart::Arm;
        let mut coverage_work = HurtWork::default();
        let mut contact_work = HurtWork::default();
        assert!(body.touches_segment(grazing, 1, &mut coverage_work));
        let contact = body.segment_contact(grazing, 1, &mut contact_work).unwrap();
        assert_eq!(contact.part, BodyPart::Arm);
        assert_eq!(contact.point, [11, 1, 0]);
        assert_eq!(coverage_work, contact_work);
    }

    fn dummy(facing: u16) -> PlacedHurt {
        place(
            PoseBlend::at(BodyPlan::Dummy, HurtPose::Stand),
            Vec3i::ZERO,
            facing,
            1_000,
        )
    }

    #[test]
    fn a_placed_dummy_stands_on_its_feet_and_is_round() {
        let body = dummy(0);
        assert_eq!(body.len(), 3);
        assert_eq!(body.span(), [0, 990]);
        assert_eq!(
            dummy(12_345).span(),
            body.span(),
            "round, so turning keeps it"
        );
        assert_eq!(body.aim_point(), Some([0, 560, 0]));
    }

    #[test]
    fn a_slash_must_pass_near_a_volume() {
        let body = dummy(0);
        let mut work = HurtWork::default();
        // Level at chest height, from beside the body across it.
        assert!(body.touches_segment([[-500, 600, 0], [500, 600, 0]], 10, &mut work));
        // Above the head and in the gap past the torso's side.
        assert!(!body.touches_segment([[-500, 1_100, 0], [500, 1_100, 0]], 10, &mut work));
        assert!(!body.touches_segment([[300, 600, -500], [300, 600, 500]], 10, &mut work));
        assert!(
            body.touches_segment([[300, 600, -500], [300, 600, 500]], 150, &mut work),
            "a thick one"
        );
        assert!(work.volume_tests > 0 && work.distance_evaluations > 0);
    }

    #[test]
    fn a_ball_bites_what_it_touches() {
        let body = dummy(0);
        let mut work = HurtWork::default();
        assert!(body.touches_ball([0, 500, 200], 50, &mut work));
        assert!(!body.touches_ball([0, 500, 250], 50, &mut work));
        assert!(body.touches_ball([0, 100, 100], 50, &mut work), "the post");
    }

    #[test]
    fn a_swing_reaches_a_volume_inside_its_sector_and_band() {
        let body = dummy(0);
        let mut work = HurtWork::default();
        let from = [0, 0, -300];
        assert!(body.in_swing(from, 0, 300, 4_096, Some([0, 200]), &mut work));
        assert!(
            !body.in_swing(from, 0, 299, 4_096, Some([0, 200]), &mut work),
            "short"
        );
        assert!(
            !body.in_swing(from, 32_768, 300, 4_096, None, &mut work),
            "facing away"
        );
        assert!(
            !body.in_swing(from, 0, 300, 4_096, Some([1_000, 1_200]), &mut work),
            "over it"
        );
    }

    #[test]
    fn an_area_measures_to_the_nearest_surface() {
        let body = dummy(0);
        let mut work = HurtWork::default();
        assert_eq!(body.xz_distance_squared([0, 0], &mut work), 0);
        assert_eq!(body.xz_distance_squared([0, 500], &mut work), 340 * 340);
    }

    #[test]
    fn a_flight_enters_at_the_surface() {
        let body = dummy(0);
        let mut work = HurtWork::default();
        let entry = body.flight_entry([0, 600, -1_024], [0, 600, 0], 0, &mut work);
        // The torso's surface is 160 before its axis: 864 of 1024 steps along.
        assert_eq!(entry, Some(864));
        assert_eq!(
            body.flight_entry([400, 600, -1_024], [400, 600, 0], 0, &mut work),
            None
        );
    }

    #[test]
    fn a_pose_blends_and_turns() {
        let half = place(
            PoseBlend::toward(
                hurt_volumes(BodyPlan::Dummy, HurtPose::Stand),
                hurt_volumes(BodyPlan::Dummy, HurtPose::Move),
                1,
                2,
            ),
            Vec3i::new(100, 50, -100),
            0,
            2_000,
        );
        assert_eq!(half.span(), [50, 50 + 1_980]);
        assert!(
            half.volumes()
                .all(|volume| volume.capsule.ends.iter().all(|end| end[0] == 100))
        );
    }

    #[test]
    fn every_plan_has_a_standing_shape_within_capacity() {
        use strum::VariantArray;
        for &plan in BodyPlan::VARIANTS {
            let stand = hurt_volumes(plan, HurtPose::Stand);
            assert!(!stand.is_empty(), "{plan:?}");
            for pose in HurtPose::ALL {
                let volumes = hurt_volumes(plan, pose);
                assert!(volumes.len() <= MAX_VOLUMES, "{plan:?} {pose:?}");
                assert_eq!(volumes.len(), stand.len(), "{plan:?} {pose:?} blends");
            }
        }
    }

    #[test]
    fn every_track_follows_a_humanoid_and_runs_out() {
        let stand = hurt_volumes(BodyPlan::Humanoid, HurtPose::Stand).len();
        let mut tracks = vec![HurtTrack::Roll];
        let humanoid = BodyPlan::Humanoid;
        for &reaction in <crate::reaction::HitReaction as strum::VariantArray>::VARIANTS {
            tracks.push(HurtTrack::Reaction(humanoid, reaction));
            // A reaction keys each tick it runs.
            let keys = track_keys(HurtTrack::Reaction(humanoid, reaction)).len();
            assert_eq!(usize::from(reaction.ticks(humanoid)), keys, "{reaction:?}");
        }
        for family in WeaponFamily::ALL {
            for variant in [
                StrikeVariant::First,
                StrikeVariant::Second,
                StrikeVariant::Finisher,
                StrikeVariant::Running,
            ] {
                tracks.push(HurtTrack::Strike(family, variant));
            }
        }
        for track in tracks {
            let keys = track_keys(track);
            assert!(keys.len() >= 2, "{track:?}");
            assert!(keys.iter().all(|key| key.len() == stand), "{track:?}");
            let step = u64::from(track_step(track));
            let ticks = step * keys.len() as u64;
            let half = PoseBlend::along(track, step / 2).unwrap();
            assert_eq!((half.from, half.to), (keys[0], keys[1]), "{track:?}");
            assert!(PoseBlend::along(track, ticks - 1).is_some(), "{track:?}");
            assert!(PoseBlend::along(track, ticks).is_none(), "{track:?}");
        }
    }

    #[test]
    fn each_fighting_beast_reacts_along_its_own_track() {
        use crate::reaction::HitReaction;
        for plan in [
            BodyPlan::Wolf,
            BodyPlan::Rat,
            BodyPlan::Boar,
            BodyPlan::Bear,
            BodyPlan::Spider,
            BodyPlan::Lurker,
        ] {
            let stand = hurt_volumes(plan, HurtPose::Stand).len();
            for &reaction in <HitReaction as strum::VariantArray>::VARIANTS {
                let keys = track_keys(HurtTrack::Reaction(plan, reaction));
                // Its clip's length, a key each tick, each its plan's volumes.
                assert_eq!(usize::from(reaction.ticks(plan)), keys.len(), "{plan:?}");
                assert!(keys.iter().all(|key| key.len() == stand), "{plan:?}");
            }
            // Thrown down, it is held until it is up again, at the latest when its clip ends.
            let up = HitReaction::Knockback.hold_ticks(plan);
            assert!(up > HitReaction::Knockback.ticks(plan) / 2, "{plan:?} {up}");
            assert!(up <= HitReaction::Knockback.ticks(plan), "{plan:?} {up}");
        }
        // A beast without the clips runs the humanoid's lengths and follows no track.
        let lynx = HurtTrack::Reaction(BodyPlan::Lynx, HitReaction::Stagger);
        assert!(track_keys(lynx).is_empty());
        assert_eq!(
            HitReaction::Stagger.ticks(BodyPlan::Lynx),
            HitReaction::Stagger.ticks(BodyPlan::Humanoid)
        );
    }

    #[test]
    fn loops_keep_one_phase_in_the_zone_and_the_clients() {
        // A 0.7 s run cycle at 1.26: the zone's whole ticks and the clients' fractional clock
        // agree, and the phase wraps round the cycle.
        let cycle = loop_cycle(0.7);
        assert_eq!(cycle, 42_000);
        for tick in [0u64, 1, 33, 34, 1_000_003, 987_654_321_012] {
            let zone = f64::from(loop_phase(tick, 1_260, cycle)) / 60_000.;
            #[allow(clippy::cast_precision_loss)]
            let client = loop_seconds(tick as f64, 1_260, cycle);
            assert!((zone - client).abs() < 1e-9, "{tick}: {zone} {client}");
            assert!(client < 0.7);
        }
        let half = loop_seconds(10.5, 1_000, cycle);
        assert!((half - 10.5 / 60.).abs() < 1e-9, "{half}");
    }

    #[test]
    fn a_heading_splits_the_turn_at_sixty_and_a_hundred_and_twenty_degrees() {
        assert_eq!(Heading::of(10, 0), Heading::Forward);
        assert_eq!(Heading::of(10, 17), Heading::Forward);
        assert_eq!(Heading::of(10, 18), Heading::Left);
        assert_eq!(Heading::of(0, -5), Heading::Right);
        assert_eq!(Heading::of(-10, 17), Heading::Back);
        assert_eq!(Heading::of(-10, -18), Heading::Right);
    }

    #[test]
    fn every_measured_loop_wraps_round_its_cycle() {
        let stand = hurt_volumes(BodyPlan::Humanoid, HurtPose::Stand).len();
        let mut measured = 0;
        for family in WeaponFamily::ALL {
            for drawn in [false, true] {
                let mut motions = vec![LoopMotion::Idle];
                for heading in Heading::ALL {
                    motions.extend([LoopMotion::Walk(heading), LoopMotion::Run(heading)]);
                }
                for motion in motions {
                    let key = HurtLoop {
                        motion,
                        family,
                        drawn,
                    };
                    let Some(track) = loop_track(key) else {
                        continue;
                    };
                    measured += 1;
                    assert!(track.keys.len() >= 4, "{key:?}");
                    assert!(track.keys.iter().all(|k| k.len() == stand), "{key:?}");
                    assert!(track.rate > 0 && track.cycle > 0, "{key:?}");
                    for tick in [0, 1, 7, 1_000_000] {
                        assert!(PoseBlend::along(HurtTrack::Loop(key), tick).is_some());
                    }
                }
            }
        }
        assert!(measured > 0);
    }

    #[test]
    fn every_beast_gait_wraps_round_its_cycle() {
        use strum::VariantArray;
        let mut measured = 0;
        for &plan in BodyPlan::VARIANTS {
            let stand = hurt_volumes(plan, HurtPose::Stand).len();
            for gait in Gait::ALL {
                let Some(track) = gait_track(plan, gait) else {
                    continue;
                };
                measured += 1;
                assert!(track.keys.len() >= 4, "{plan:?} {gait:?}");
                assert!(track.keys.iter().all(|k| k.len() == stand), "{plan:?}");
                assert!(track.rate > 0 && track.cycle > 0, "{plan:?} {gait:?}");
                for tick in [0, 1, 7, gait_clock(1_000_000, u32::MAX)] {
                    assert!(PoseBlend::along(HurtTrack::Gait(plan, gait), tick).is_some());
                }
            }
        }
        assert!(measured > 0);
    }

    #[test]
    fn a_beast_runs_forward_past_the_run_speed_and_walks_otherwise() {
        // 6 units a tick is 3.6 m/s, past the 3.2 m/s run; 5 is 3 m/s.
        assert_eq!(Gait::of(0, 0, false), None);
        assert_eq!(Gait::of(6, 0, false), Some(Gait::Run));
        assert_eq!(Gait::of(4, -5, false), Some(Gait::Run));
        assert_eq!(Gait::of(6, 0, true), Some(Gait::Walk));
        assert_eq!(Gait::of(0, 5, false), Some(Gait::Walk));
        assert_eq!(Gait::of(1, 0, false), Some(Gait::Walk));
    }
}
