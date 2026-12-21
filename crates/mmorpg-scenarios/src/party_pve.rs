//! Client-coordinated party PvE against authoritative server simulation (#1512):
//! `mmorpg-scenario party-pve`.
//!
//! An experiment, never a production path. It drives the hosted zone composition
//! (`ZoneGameServerAdapter` in `game-server`'s `MatchRuntime`, as the `bots` runner does) through
//! one ordinary fight: a Warden party of 1, 2 or 5 against the Eastwater Fen wolf pack. Every run
//! replays the same scripted inputs, recorded once per party size from a zero-latency run, with a
//! simulated round trip in both directions.
//!
//! - **Baseline** is production: every command reaches the zone when it arrives, the zone steps
//!   every tick and every member receives a projection every tick.
//! - **Candidate** is the client-coordinated model. Once the zone classifies the fight as an
//!   isolated party claim (`ZoneSimulation::claimed_encounter`, #1513), the leader's client is
//!   seeded with the zone's canonical state and runs the fight locally, applying its own and its
//!   peers' inputs as they reach it; members send their commands to the zone in batches and the
//!   zone confirms the party every batch instead of every tick. The zone stays the one writer: it
//!   still applies each command on its own present timeline when it arrives, owns RNG, health,
//!   death and rewards, and never reads a client's state, timestamp or proposed outcome. It may
//!   additionally re-simulate the batch in a shadow zone (full replay verification) so that cost
//!   is counted. It falls back to the baseline for the rest of the fight on a contested claim, a
//!   disconnected participant, a rejected, reordered or missing command, a content identity
//!   mismatch, or host recovery.
//!
//! Faults (tampered, missing, reordered and duplicate batches, colluding clients, a third party,
//! coordinator loss and host recovery) run on the candidate. Every run ends with `game-server`'s
//! replay verification of the authoritative log, so no outcome exists that the accepted commands
//! do not reproduce. Work counters are deterministic; wall-clock times are supporting evidence.

use std::collections::{BTreeMap, BTreeSet};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::{Duration, Instant};

use game_server::{
    CommandOutcome, MatchRuntime, RECONNECT_TOKEN_BYTES, ReconnectToken, SessionLease,
};
use mmorpg_core::{
    CanonicalZoneSnapshot, CharacterId, CharacterRecord, ClassChoice, CreatureId, CreatureLife,
    EntityKind, EntityRef, PLAYER_HALF_EXTENTS_UNITS, PartyMember, PartyRoster, PartyState,
    PlayerClass, Sex, TICK_HZ, ZoneCommand, ZoneContent, ZoneId, ZoneSimulation, ZoneSnapshot,
    ZoneTickWork, trig,
};
use mmorpg_game_server::{ZoneGameServerAdapter, build_zone_matches, party::party_input};
use mmorpg_greyhaven::{content_for_zone, greyhaven_vale::fen_pack};
use mmorpg_protocol::{
    SnapshotDecoder, encode_acknowledged_command, encode_canonical_snapshot, encode_command,
    encode_snapshot,
};
use serde_json::{Value, json};

pub const SCHEMA: &str = "mmorpg.party-pve/v1";
const USAGE: &str = "usage: mmorpg-scenario party-pve [--party 1,2,5] [--rtt 50,100,150] [--repeats N] [--batch-ms MS] [--faults] [--no-replay-verify] [--out FILE]";

const ZONE: ZoneId = ZoneId::new(1);
/// The Eastwater Fen pack: three level 2 timber wolves inside one assist radius on a level,
/// clear meadow, so one pull brings all three (#932).
const PACK: [CreatureId; 3] = [fen_pack::LEAD, fen_pack::FOLLOWER, fen_pack::FLANKER];
/// The party gathers 9 m north of the lead wolf, facing it.
const GATHER_NORTH_UNITS: i32 = 900;
const MEMBER_SPACING_UNITS: i32 = 110;
const LEVEL: u8 = 4;
/// The Militia Spear's stable item ID (`content/greyhaven/items/weapons.json`).
const MILITIA_SPEAR: u32 = 23;
/// Close in to this distance before swinging; within the sword's reach.
const ENGAGE_UNITS: i64 = 150;
const SWING_UNITS: i64 = 220;
const SWING_EVERY_TICKS: u64 = 30;
/// A recorded script ends this long after the last wolf dies, or at [`MAX_SCRIPT_TICKS`].
const SETTLE_TICKS: u64 = 120;
const MAX_SCRIPT_TICKS: u64 = 60 * TICK_HZ as u64;
/// A run continues this long past its script so late inputs land and the fight can end.
const RUN_MARGIN_TICKS: u64 = 30 * TICK_HZ as u64;
/// A correction is positional when a unit is further than this from the zone's position.
const POSITION_TOLERANCE_CM: i64 = 30;
/// Coordinator loss lasts this long before the leader's client reconnects.
const COORDINATOR_OUTAGE_TICKS: u64 = 120;
/// The third party joins the fight this long after coordination starts.
const INTRUSION_DELAY_TICKS: u64 = 30;
/// Client-side faults hit the target member's batch with this ordinal.
const FAULT_BATCH: u32 = 4;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Mode {
    Baseline,
    Candidate,
}

impl Mode {
    const fn name(self) -> &'static str {
        match self {
            Self::Baseline => "baseline",
            Self::Candidate => "candidate",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Fault {
    None,
    /// One batch carries a corrupted command.
    Tampered,
    /// One batch never reaches the zone.
    Missing,
    /// One batch arrives with its commands in reverse order.
    Reordered,
    /// One batch arrives twice.
    Duplicate,
    /// The leader's client forges a weakened pack and two members claim kills.
    Colluding,
    /// A player outside the party strikes a pack wolf.
    ThirdParty,
    /// The leader disconnects and reconnects later.
    CoordinatorLoss,
    /// The host freezes and recovers the zone from its recovery image mid-fight.
    HostRecovery,
}

pub const FAULTS: [Fault; 8] = [
    Fault::Tampered,
    Fault::Missing,
    Fault::Reordered,
    Fault::Duplicate,
    Fault::Colluding,
    Fault::ThirdParty,
    Fault::CoordinatorLoss,
    Fault::HostRecovery,
];

impl Fault {
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Tampered => "tampered",
            Self::Missing => "missing",
            Self::Reordered => "reordered",
            Self::Duplicate => "duplicate",
            Self::Colluding => "colluding",
            Self::ThirdParty => "third-party",
            Self::CoordinatorLoss => "coordinator-loss",
            Self::HostRecovery => "host-recovery",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Case {
    pub party: usize,
    pub rtt_ms: u32,
    pub mode: Mode,
    pub batch_ticks: u64,
    pub fault: Fault,
    pub verify_replay: bool,
}

/// One member's command at a client tick.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Scripted {
    pub tick: u64,
    pub member: usize,
    pub command: ZoneCommand,
}

/// The identical inputs every mode and round trip replays for one party size.
#[derive(Clone, Debug)]
pub struct Script {
    pub party: usize,
    pub commands: Vec<Scripted>,
    pub ticks: u64,
}

/// Deterministic zone step work (`ZoneTickWork`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct StepWork {
    pub ticks: u64,
    pub ai_evaluations: u64,
    pub creatures_visited: u64,
    pub physics_visited: u64,
    pub physics_moved: u64,
    pub mover_pairs: u64,
    /// Combat steps the zone advanced: player swings and casts, projectiles and damage
    /// applications (`ZoneTickWork`, #1496), the counters the playtest diagnostics sample.
    pub combat: u64,
}

impl StepWork {
    fn add(&mut self, work: &ZoneTickWork) {
        self.ticks += 1;
        self.ai_evaluations += work.creature_ai_evaluations as u64;
        self.creatures_visited += work.creatures_visited as u64;
        if let Some(physics) = work.physics {
            self.physics_visited += physics.visited as u64;
            self.physics_moved += physics.moved_bodies as u64;
            self.mover_pairs += physics.mover_pairs as u64;
        }
        self.combat += (work.player_swings_advanced
            + work.player_casts_advanced
            + work.projectiles_advanced
            + work.damage_applications) as u64;
    }

    /// One scalar for comparisons: the sum of the visit counters.
    #[must_use]
    pub const fn units(&self) -> u64 {
        self.ai_evaluations
            + self.creatures_visited
            + self.physics_visited
            + self.physics_moved
            + self.mover_pairs
            + self.combat
    }

    fn json(&self) -> Value {
        json!({
            "ticks": self.ticks,
            "ai_evaluations": self.ai_evaluations,
            "creatures_visited": self.creatures_visited,
            "physics_visited": self.physics_visited,
            "physics_moved": self.physics_moved,
            "mover_pairs": self.mover_pairs,
            "combat": self.combat,
            "units": self.units(),
        })
    }
}

/// What the zone host did for the encounter, by deterministic count.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ServerWork {
    pub step: StepWork,
    /// Canonical encodings the runtime makes every tick (replay checkpoint/digest).
    pub canonical_bytes: u64,
    pub projections: u64,
    pub projection_bytes: u64,
    pub projection_entities: u64,
    pub command_messages: u64,
    pub commands: u64,
    pub command_bytes: u64,
    pub commands_applied: u64,
    pub commands_stale: u64,
    pub commands_rejected: u64,
    /// `claimed_encounter` queries and the edges they read (`EncounterWork`).
    pub classifications: u64,
    pub classification_edges: u64,
    pub validations: u64,
    pub seeds: u64,
    pub seed_bytes: u64,
    /// Full replay verification in a shadow zone.
    pub shadow: StepWork,
    pub shadow_restores: u64,
    pub shadow_digest_checks: u64,
    pub shadow_mismatches: u64,
    pub claims_ignored: u64,
    pub claim_bytes: u64,
}

/// What the clients did beyond the baseline client.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ClientWork {
    pub local: StepWork,
    pub local_restores: u64,
    pub resimulated_ticks: u64,
    pub peer_messages: u64,
    pub peer_input_bytes: u64,
    pub peer_state_bytes: u64,
    pub rss_growth_kib: i64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Latency {
    pub samples: Vec<u64>,
}

impl Latency {
    fn json(&self) -> Value {
        let mut sorted = self.samples.clone();
        sorted.sort_unstable();
        let ms = |ticks: u64| ticks as f64 * 1_000.0 / f64::from(TICK_HZ);
        let mean = if sorted.is_empty() {
            0.0
        } else {
            sorted.iter().sum::<u64>() as f64 / sorted.len() as f64
        };
        let p95 = sorted
            .get((sorted.len() * 95).div_ceil(100).saturating_sub(1))
            .copied()
            .unwrap_or_default();
        json!({
            "samples": sorted.len(),
            "mean_ms": (ms(1) * mean * 10.0).round() / 10.0,
            "p95_ms": (ms(p95) * 10.0).round() / 10.0,
            "max_ms": (ms(sorted.last().copied().unwrap_or_default()) * 10.0).round() / 10.0,
        })
    }

    #[must_use]
    pub fn mean_ticks(&self) -> f64 {
        if self.samples.is_empty() {
            return 0.0;
        }
        self.samples.iter().sum::<u64>() as f64 / self.samples.len() as f64
    }
}

/// Rewards and the state that decides them, from the final canonical snapshot.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Rewards {
    /// Per member: level, current-level experience, alive.
    pub members: Vec<(u8, u32, bool)>,
    /// Per wolf: dead, tapper member index, members sharing the corpse.
    pub wolves: Vec<(bool, Option<usize>, Vec<usize>)>,
    pub copper: Vec<u32>,
}

impl Rewards {
    /// What a fight paid, independent of which member happened to strike first: each member's
    /// progression and copper, and per wolf whether it died and which members may claim it.
    #[must_use]
    pub fn equivalent(&self, other: &Self) -> bool {
        let eligible = |rewards: &Self| -> Vec<(bool, Vec<usize>)> {
            rewards
                .wolves
                .iter()
                .map(|(dead, tapper, shared)| {
                    let mut members: Vec<usize> = shared.iter().copied().chain(*tapper).collect();
                    members.sort_unstable();
                    (*dead, members)
                })
                .collect()
        };
        self.members == other.members
            && self.copper == other.copper
            && eligible(self) == eligible(other)
    }
}

#[derive(Clone, Debug, Default)]
pub struct Run {
    pub party: usize,
    pub rtt_ms: u32,
    pub mode: Option<Mode>,
    pub fault: Option<Fault>,
    pub batch_ticks: u64,
    pub ticks: u64,
    pub fight_ended_at: Option<u64>,
    pub coordinated_at: Option<u64>,
    pub coordinated_ticks: u64,
    pub fallback: Option<(u64, String)>,
    pub coordination_ended: Option<u64>,
    pub server: ServerWork,
    pub client: ClientWork,
    pub feedback: Latency,
    pub confirmation: Latency,
    pub confirmations_compared: u64,
    pub outcome_corrections: u64,
    pub position_corrections: u64,
    /// Ticks from a fault to the members' per-tick confirmations resuming.
    pub recovery_ticks: Option<u64>,
    /// Commands the closed-loop policy added after the identical script to finish the fight.
    pub tail_commands: u64,
    pub rewards: Rewards,
    pub final_digest: u64,
    pub trace_digest: u64,
    pub replay_verified: Option<bool>,
    pub server_wall: Duration,
    pub shadow_wall: Duration,
    pub client_wall: Duration,
}

impl Run {
    #[must_use]
    pub fn json(&self) -> Value {
        let server = &self.server;
        let client = &self.client;
        json!({
            "schema": SCHEMA,
            "type": "run",
            "party": self.party,
            "rtt_ms": self.rtt_ms,
            "mode": self.mode.map(Mode::name),
            "fault": self.fault.map(Fault::name),
            "batch_ticks": self.batch_ticks,
            "ticks": self.ticks,
            "fight_ended_at": self.fight_ended_at,
            "coordinated_at": self.coordinated_at,
            "coordinated_ticks": self.coordinated_ticks,
            "fallback": self.fallback.as_ref().map(|(tick, reason)| json!({"tick": tick, "reason": reason})),
            "coordination_ended": self.coordination_ended,
            "server": {
                "step": server.step.json(),
                "canonical_bytes": server.canonical_bytes,
                "projections": server.projections,
                "projection_bytes": server.projection_bytes,
                "projection_entities": server.projection_entities,
                "command_messages": server.command_messages,
                "commands": server.commands,
                "command_bytes": server.command_bytes,
                "commands_applied": server.commands_applied,
                "commands_stale": server.commands_stale,
                "commands_rejected": server.commands_rejected,
                "classifications": server.classifications,
                "classification_edges": server.classification_edges,
                "validations": server.validations,
                "seeds": server.seeds,
                "seed_bytes": server.seed_bytes,
                "shadow": server.shadow.json(),
                "shadow_restores": server.shadow_restores,
                "shadow_digest_checks": server.shadow_digest_checks,
                "shadow_mismatches": server.shadow_mismatches,
                "claims_ignored": server.claims_ignored,
                "claim_bytes": server.claim_bytes,
                "wall_ms": ms(self.server_wall),
                "shadow_wall_ms": ms(self.shadow_wall),
            },
            "client": {
                "local": client.local.json(),
                "local_restores": client.local_restores,
                "resimulated_ticks": client.resimulated_ticks,
                "peer_messages": client.peer_messages,
                "peer_input_bytes": client.peer_input_bytes,
                "peer_state_bytes": client.peer_state_bytes,
                "rss_growth_kib": client.rss_growth_kib,
                "wall_ms": ms(self.client_wall),
            },
            "feedback": self.feedback.json(),
            "confirmation": self.confirmation.json(),
            "confirmations_compared": self.confirmations_compared,
            "outcome_corrections": self.outcome_corrections,
            "position_corrections": self.position_corrections,
            "recovery_ticks": self.recovery_ticks,
            "tail_commands": self.tail_commands,
            "rewards": {
                "members": self.rewards.members.iter().map(|(level, xp, alive)| json!({"level": level, "experience": xp, "alive": alive})).collect::<Vec<_>>(),
                "wolves": self.rewards.wolves.iter().map(|(dead, tapper, party)| json!({"dead": dead, "tapper": tapper, "shared_with": party})).collect::<Vec<_>>(),
                "copper": self.rewards.copper,
            },
            "final_digest": format!("{:016x}", self.final_digest),
            "trace_digest": format!("{:016x}", self.trace_digest),
            "replay_verified": self.replay_verified,
        })
    }

    /// The deterministic part of a run: everything but wall-clock and memory evidence.
    #[must_use]
    pub fn deterministic(&self) -> Value {
        let mut value = self.json();
        if let Some(server) = value.get_mut("server").and_then(Value::as_object_mut) {
            server.remove("wall_ms");
            server.remove("shadow_wall_ms");
        }
        if let Some(client) = value.get_mut("client").and_then(Value::as_object_mut) {
            client.remove("wall_ms");
            client.remove("rss_growth_kib");
        }
        value
    }
}

fn ms(duration: Duration) -> f64 {
    (duration.as_secs_f64() * 10_000.0).round() / 10.0
}

const fn one_way_ticks(rtt_ms: u32) -> u64 {
    (rtt_ms as u64 / 2 * TICK_HZ as u64).div_ceil(1_000)
}

fn fnv(hash: &mut u64, bytes: &[u8]) {
    for byte in bytes {
        *hash = (*hash ^ u64::from(*byte)).wrapping_mul(0x100_0000_01b3);
    }
}

fn digest(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325;
    fnv(&mut hash, bytes);
    hash
}

fn token(member: usize, generation: u8) -> ReconnectToken {
    let mut bytes = [0; RECONNECT_TOKEN_BYTES];
    bytes[0] = 0x15;
    bytes[1] = u8::try_from(member).unwrap_or(u8::MAX);
    bytes[2] = generation;
    ReconnectToken(bytes)
}

fn rss_kib() -> i64 {
    std::fs::read_to_string("/proc/self/statm")
        .ok()
        .and_then(|text| text.split_whitespace().nth(1)?.parse::<i64>().ok())
        .map_or(0, |pages| pages * 4)
}

/// The encounter as one client or the zone sees it at a tick: health, life and position.
#[derive(Clone, Debug, Eq, PartialEq)]
struct Summary {
    units: Vec<(u32, bool, [i64; 3])>,
}

impl Summary {
    fn of(snapshot: &CanonicalZoneSnapshot, players: &[u32]) -> Self {
        let cm = |position: [f32; 3]| position.map(|axis| (f64::from(axis) * 100.0).round() as i64);
        let mut units = Vec::new();
        for player in players {
            if let Some(state) = snapshot.players.iter().find(|p| p.player_id == *player) {
                units.push((
                    state.combat.health,
                    state.combat.health > 0,
                    cm(state.position),
                ));
            }
        }
        for wolf in PACK {
            if let Some(state) = snapshot.creatures.iter().find(|c| c.creature_id == wolf) {
                units.push((
                    state.health,
                    state.life == CreatureLife::Alive,
                    cm(state.position),
                ));
            }
        }
        Self { units }
    }

    /// (outcome differs, a position differs beyond tolerance)
    fn compare(&self, other: &Self) -> (bool, bool) {
        let mut outcome = self.units.len() != other.units.len();
        let mut position = false;
        for (mine, theirs) in self.units.iter().zip(&other.units) {
            outcome |= mine.0 != theirs.0 || mine.1 != theirs.1;
            let squared: i64 = mine
                .2
                .iter()
                .zip(&theirs.2)
                .map(|(a, b)| (a - b).pow(2))
                .sum();
            position |= squared > POSITION_TOLERANCE_CM.pow(2);
        }
        (outcome, position)
    }
}

struct Member {
    lease: SessionLease,
    token_generation: u8,
    next_sequence: u32,
    decoder: SnapshotDecoder,
    connected: bool,
    /// Commands sent and not yet confirmed: sequence → client send tick.
    pending: BTreeMap<u32, u64>,
    /// Commands whose provisional feedback the coordinator has scheduled: sequence → tick.
    fed_back: BTreeMap<u32, u64>,
    /// Batched while this client believes the fight is coordinated.
    outbox: Vec<(u32, ZoneCommand)>,
    coordinated: bool,
    batches: u32,
    view: Option<ZoneSnapshot>,
    /// What the client presents while the fight is coordinated.
    predicted: Option<ZoneSnapshot>,
    /// Recording policy state.
    last_move: Option<ZoneCommand>,
    next_swing: u64,
    target: Option<CreatureId>,
}

/// One message from a client to the zone.
struct Message {
    member: usize,
    epoch: u32,
    content_revision: u64,
    commands: Vec<(u32, Vec<u8>)>,
    /// A batch's header names the client's last sent sequence, so the zone sees lost inputs
    /// within one batch window. `None` for an ordinary datagram.
    last_sent: Option<u32>,
}

/// A batch header: content revision, last sent sequence and command count.
const BATCH_HEADER_BYTES: u64 = 8 + 4 + 1;

enum Delivery {
    Projection {
        member: usize,
        tick: u64,
        payload: Vec<u8>,
    },
    Seed {
        tick: u64,
        snapshot: Box<CanonicalZoneSnapshot>,
    },
    Coordinated(bool),
    /// The coordinator's predicted view of its fight for one member.
    Predicted(Box<ZoneSnapshot>),
}

struct Coordinator {
    zone: ZoneSimulation,
    /// Inputs it has applied, by local tick, for re-simulation after a correction.
    inputs: BTreeMap<u64, Vec<(u32, u32, ZoneCommand)>>,
    history: BTreeMap<u64, Summary>,
}

struct Shadow {
    zone: ZoneSimulation,
}

struct World<'a> {
    case: Case,
    script: Option<&'a Script>,
    content: Arc<ZoneContent>,
    runtime: MatchRuntime<ZoneGameServerAdapter>,
    members: Vec<Member>,
    players: Vec<u32>,
    outsider: Option<Member>,
    up: u64,
    down: u64,
    /// Client → zone messages by arrival tick.
    arrivals: BTreeMap<u64, Vec<Message>>,
    /// Zone → client deliveries by arrival tick.
    deliveries: BTreeMap<u64, Vec<(usize, Delivery)>>,
    /// Peer inputs reaching the coordinator by tick: (member, sequence, command, send tick).
    peer: BTreeMap<u64, Vec<(usize, u32, ZoneCommand, u64)>>,
    coordinated: bool,
    closed: bool,
    /// The zone's view of what may have gone wrong since the last validation.
    batch_failure: Option<String>,
    applied: BTreeMap<(usize, u32), u64>,
    /// The highest sequence the zone received from each member, applied or not.
    received: BTreeMap<usize, u32>,
    applied_now: Vec<(u32, u32, ZoneCommand)>,
    coordinator: Option<Coordinator>,
    shadow: Option<Shadow>,
    server_summaries: BTreeMap<u64, (Summary, Box<CanonicalZoneSnapshot>)>,
    fault_at: Option<u64>,
    reconnect_at: Option<u64>,
    intrusion_at: Option<u64>,
    recorded: Vec<Scripted>,
    script_index: usize,
    run: Run,
}

impl<'a> World<'a> {
    fn new(case: Case, script: Option<&'a Script>) -> Result<Self, String> {
        let (_, adapter) = build_zone_matches([ZONE])
            .map_err(|error| error.to_string())?
            .pop()
            .ok_or("no zone built")?;
        let content = content_for_zone(ZONE);
        let mut runtime = MatchRuntime::new_with_replay_capture(adapter, 600);
        let lead = content
            .creature_spawns()
            .iter()
            .find(|spawn| spawn.id == PACK[0])
            .ok_or("the fen pack is missing")?
            .position;
        let party = case.party;
        let mut members = Vec::new();
        let mut players = Vec::new();
        for index in 0..party + usize::from(case.fault == Fault::ThirdParty) {
            let outsider = index == party;
            let lease = runtime
                .admit(token(index, 0))
                .map_err(|error| format!("{error:?}"))?;
            let offset = i32::try_from(index).map_err(|e| e.to_string())? * MEMBER_SPACING_UNITS
                - i32::try_from(party.saturating_sub(1)).map_err(|e| e.to_string())?
                    * MEMBER_SPACING_UNITS
                    / 2;
            // The outsider waits 16 m east, out of the pack's notice.
            let [x, z] = if outsider {
                [lead[0] + 1_600, lead[1] - GATHER_NORTH_UNITS]
            } else {
                [lead[0] + offset, lead[1] - GATHER_NORTH_UNITS]
            };
            let y = runtime
                .simulation()
                .zone()
                .stand_y(x, z, PLAYER_HALF_EXTENTS_UNITS);
            let id = CharacterId::new(format!("party-pve-{index}")).map_err(|e| e.to_string())?;
            let mut record = CharacterRecord::fresh(
                ZONE,
                Arc::clone(&content),
                ClassChoice {
                    class: PlayerClass::Warden,
                    sex: Sex::Male,
                },
                id,
            )
            .map_err(|e| e.to_string())?;
            record.level = LEVEL;
            // The experiment measures coordination, not the sword's arcade cleave (#1802): a
            // sword's knockbacks and launches are forced moves, which the claim (#1513) counts as
            // world interference, so its Wardens fight with the Militia Spear, which throws nobody.
            let mut slots = *record.inventory.slots();
            let free = slots
                .iter()
                .position(Option::is_none)
                .ok_or("a free bag slot for the spear")?;
            slots[free] = Some(
                mmorpg_core::ItemStack::new(mmorpg_core::ItemId::new(MILITIA_SPEAR), 1)
                    .map_err(|e| format!("{e:?}"))?,
            );
            record.inventory = mmorpg_core::Inventory::from_slots(slots);
            record
                .equipment
                .equip(&mut record.inventory, free, Some(PlayerClass::Warden))
                .map_err(|e| format!("{e:?}"))?;
            record.health = mmorpg_core::unit::player_max_health(record.level)
                + record.equipment.totals().bonus_health();
            record.location.position = [x, y, z];
            let input = ZoneGameServerAdapter::character_admission_input(&record)
                .map_err(|e| e.to_string())?;
            runtime
                .submit_host_input(lease.player_id, &input)
                .map_err(|e| format!("{e:?}"))?;
            let member = Member {
                lease,
                token_generation: 0,
                next_sequence: 1,
                decoder: SnapshotDecoder::new(),
                connected: true,
                pending: BTreeMap::new(),
                fed_back: BTreeMap::new(),
                outbox: Vec::new(),
                coordinated: false,
                batches: 0,
                view: None,
                predicted: None,
                last_move: None,
                next_swing: 0,
                target: None,
            };
            if outsider {
                members.push(member);
            } else {
                players.push(lease.player_id);
                members.push(member);
            }
        }
        let outsider = (members.len() > party).then(|| members.pop()).flatten();
        if party > 1 {
            let roster = PartyRoster {
                party: 1_512,
                version: 1,
                members: (0..party)
                    .map(|index| PartyMember {
                        name: format!("Member {index}"),
                        player: Some(players[index]),
                        online: true,
                    })
                    .collect(),
            };
            let state = PartyState {
                revision: 1,
                roster: Some(roster),
                invite: None,
            };
            let input = party_input(&state).ok_or("party view does not encode")?;
            for player in &players {
                runtime
                    .submit_host_input(*player, &input)
                    .map_err(|e| format!("{e:?}"))?;
            }
        }
        let one_way = one_way_ticks(case.rtt_ms);
        Ok(Self {
            case,
            script,
            content,
            runtime,
            members,
            players,
            outsider,
            up: one_way,
            down: one_way,
            arrivals: BTreeMap::new(),
            deliveries: BTreeMap::new(),
            peer: BTreeMap::new(),
            coordinated: false,
            closed: case.mode == Mode::Baseline,
            batch_failure: None,
            received: BTreeMap::new(),
            applied: BTreeMap::new(),
            applied_now: Vec::new(),
            coordinator: None,
            shadow: None,
            server_summaries: BTreeMap::new(),
            fault_at: None,
            reconnect_at: None,
            intrusion_at: None,
            recorded: Vec::new(),
            script_index: 0,
            run: Run {
                party,
                rtt_ms: case.rtt_ms,
                mode: Some(case.mode),
                fault: Some(case.fault),
                batch_ticks: case.batch_ticks,
                trace_digest: 0xcbf2_9ce4_8422_2325,
                ..Run::default()
            },
        })
    }

    fn zone(&self) -> &ZoneSimulation {
        self.runtime.simulation().zone()
    }

    const fn coordinator_index() -> usize {
        0
    }

    fn fault_member(&self) -> usize {
        usize::from(self.case.party > 1)
    }

    fn drive(&mut self, horizon: u64) -> Result<(), String> {
        for tick in 0..horizon {
            self.receive(tick)?;
            self.faults(tick)?;
            self.send(tick)?;
            self.flush(tick);
            self.serve(tick)?;
            self.coordinate_locally(tick)?;
            self.step(tick)?;
            if let Some(ended) = self.run.fight_ended_at {
                let script_done = self.script.is_none_or(|script| tick >= script.ticks);
                if tick + 1 >= ended + SETTLE_TICKS && script_done && self.arrivals.is_empty() {
                    break;
                }
            }
        }
        Ok(())
    }

    // ---- clients -------------------------------------------------------------------------

    fn receive(&mut self, tick: u64) -> Result<(), String> {
        let Some(deliveries) = self.deliveries.remove(&tick) else {
            return Ok(());
        };
        for (member, delivery) in deliveries {
            match delivery {
                Delivery::Projection {
                    member: viewer,
                    tick: projected,
                    payload,
                } => self.receive_projection(member, viewer, projected, &payload, tick)?,
                Delivery::Seed {
                    tick: seeded,
                    snapshot,
                } => self.seed(*snapshot, seeded, tick)?,
                Delivery::Coordinated(on) => {
                    let client = self.member_mut(member);
                    client.coordinated = on;
                    if !on {
                        client.predicted = None;
                        if member == Self::coordinator_index() {
                            self.coordinator = None;
                        }
                    }
                }
                Delivery::Predicted(view) => {
                    let client = self.member_mut(member);
                    if client.coordinated && client.connected {
                        client.predicted = Some(*view);
                    }
                }
            }
        }
        Ok(())
    }

    fn member_mut(&mut self, member: usize) -> &mut Member {
        if member == usize::MAX {
            self.outsider.as_mut().expect("outsider")
        } else {
            &mut self.members[member]
        }
    }

    fn receive_projection(
        &mut self,
        member: usize,
        viewer: usize,
        projected: u64,
        payload: &[u8],
        tick: u64,
    ) -> Result<(), String> {
        debug_assert_eq!(member, viewer);
        let client = self.member_mut(member);
        if !client.connected {
            return Ok(());
        }
        let view = client
            .decoder
            .decode(payload)
            .map_err(|error| format!("projection decode: {error}"))?;
        let acknowledged = view.acknowledged_sequence;
        let entities = view.entities.len() as u64;
        let confirmed: Vec<_> = client
            .pending
            .range(..=acknowledged)
            .map(|(sequence, sent)| (*sequence, *sent))
            .collect();
        let mut samples = Vec::with_capacity(confirmed.len());
        for (sequence, sent) in confirmed {
            client.pending.remove(&sequence);
            let feedback = client.fed_back.remove(&sequence).unwrap_or(tick);
            samples.push((tick - sent, feedback.min(tick) - sent));
        }
        client.view = Some(view);
        if member != usize::MAX {
            self.run.server.projection_entities += entities;
            for (confirmation, feedback) in samples {
                self.run.confirmation.samples.push(confirmation);
                self.run.feedback.samples.push(feedback);
            }
        }
        if member == Self::coordinator_index() && projected.is_multiple_of(self.case.batch_ticks) {
            self.correct(projected, tick)?;
        }
        Ok(())
    }

    /// The coordinator compares its fight with the zone's confirmation and, when an outcome
    /// differs, reseeds from the zone's state and re-simulates its inputs since.
    fn correct(&mut self, projected: u64, tick: u64) -> Result<(), String> {
        let Some(coordinator) = &self.coordinator else {
            return Ok(());
        };
        let (Some(local), Some((server, canonical))) = (
            coordinator.history.get(&projected),
            self.server_summaries.get(&projected),
        ) else {
            return Ok(());
        };
        self.run.confirmations_compared += 1;
        let (outcome, position) = local.compare(server);
        self.run.position_corrections += u64::from(position && !outcome);
        if outcome {
            self.run.outcome_corrections += 1;
            // The zone encodes its state again for the coordinator's resynchronization.
            let encoding = Instant::now();
            let canonical = canonical.clone();
            let bytes = encode_canonical_snapshot(&canonical)
                .map_err(|e| e.to_string())?
                .len();
            self.run.server.seeds += 1;
            self.run.server.seed_bytes += bytes as u64;
            self.run.server_wall += encoding.elapsed();
            self.seed(*canonical, projected, tick)?;
        }
        Ok(())
    }

    fn seed(
        &mut self,
        mut snapshot: CanonicalZoneSnapshot,
        seeded: u64,
        tick: u64,
    ) -> Result<(), String> {
        if !self.members[Self::coordinator_index()].connected {
            return Ok(());
        }
        let started = Instant::now();
        let before = rss_kib();
        if self.case.fault == Fault::Colluding {
            // The colluding leader weakens the pack in its own copy of the fight.
            for creature in &mut snapshot.creatures {
                if PACK.contains(&creature.creature_id) && creature.life == CreatureLife::Alive {
                    creature.health = creature.health.min(1);
                }
            }
        }
        let mut zone = ZoneSimulation::from_snapshot(snapshot, Arc::clone(&self.content))
            .map_err(|e| e.to_string())?;
        let inputs = self
            .coordinator
            .take()
            .map(|coordinator| coordinator.inputs)
            .unwrap_or_default();
        self.run.client.local_restores += 1;
        let mut history = BTreeMap::new();
        for local_tick in seeded..tick {
            for (player, sequence, command) in inputs.get(&local_tick).into_iter().flatten() {
                let _ = zone.apply_command(*player, *sequence, *command);
            }
            zone.advance_tick().map_err(|e| e.to_string())?;
            self.run.client.local.add(&zone.tick_work());
            self.run.client.resimulated_ticks += 1;
            if (local_tick + 1).is_multiple_of(self.case.batch_ticks) {
                history.insert(
                    local_tick + 1,
                    Summary::of(&zone.snapshot().map_err(|e| e.to_string())?, &self.players),
                );
            }
        }
        self.run.client.rss_growth_kib = self.run.client.rss_growth_kib.max(rss_kib() - before);
        self.coordinator = Some(Coordinator {
            zone,
            inputs,
            history,
        });
        self.run.client_wall += started.elapsed();
        Ok(())
    }

    /// A client resumes its session with its reconnect token, as after any lost connection.
    fn reconnect(&mut self, member: usize) -> Result<(), String> {
        let client = &mut self.members[member];
        let previous = token(member, client.token_generation);
        client.token_generation += 1;
        let replacement = token(member, client.token_generation);
        let lease = self
            .runtime
            .reconnect(previous, replacement)
            .map_err(|e| format!("reconnect: {e:?}"))?;
        let client = &mut self.members[member];
        client.lease = lease;
        client.connected = true;
        client.decoder = SnapshotDecoder::new();
        client.coordinated = false;
        client.outbox.clear();
        client.pending.clear();
        client.fed_back.clear();
        Ok(())
    }

    fn faults(&mut self, tick: u64) -> Result<(), String> {
        if self.reconnect_at == Some(tick) {
            self.reconnect(Self::coordinator_index())?;
        }
        if self.fault_at != Some(tick) {
            return Ok(());
        }
        match self.case.fault {
            Fault::CoordinatorLoss => {
                let lease = self.members[Self::coordinator_index()].lease;
                self.runtime
                    .disconnect(lease.player_id, lease.connection_epoch);
                let coordinator = &mut self.members[Self::coordinator_index()];
                coordinator.connected = false;
                coordinator.outbox.clear();
                self.coordinator = None;
                self.reconnect_at = Some(tick + COORDINATOR_OUTAGE_TICKS);
            }
            Fault::HostRecovery => {
                self.runtime.freeze_for_recovery();
                let image = self
                    .runtime
                    .recovery_image()
                    .map_err(|e| format!("recovery image: {e:?}"))?;
                let (_, adapter) = build_zone_matches([ZONE])
                    .map_err(|e| e.to_string())?
                    .pop()
                    .ok_or("no zone built")?;
                self.runtime = MatchRuntime::restore_from_recovery(adapter, image)
                    .map_err(|e| format!("restore: {e:?}"))?;
                // Coordination is host state, not canonical: a recovered host starts without it,
                // and every client resumes its session.
                self.end_coordination(tick, Some("host recovery".into()));
                self.closed = true;
                self.coordinator = None;
                for member in 0..self.members.len() {
                    self.reconnect(member)?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn send(&mut self, tick: u64) -> Result<(), String> {
        let commands = match self.script {
            Some(script) => {
                let mut commands = Vec::new();
                while let Some(scripted) = script.commands.get(self.script_index) {
                    if scripted.tick != tick {
                        break;
                    }
                    commands.push(*scripted);
                    self.script_index += 1;
                }
                // Past the identical script, every mode finishes the fight with the same policy.
                let last = script.commands.last().map_or(0, |scripted| scripted.tick);
                if self.run.fight_ended_at.is_none() && tick > last + SWING_EVERY_TICKS {
                    let tail = self.policy(tick);
                    self.run.tail_commands += tail.len() as u64;
                    commands.extend(tail);
                }
                commands
            }
            None => self.policy(tick),
        };
        for scripted in commands {
            if self.script.is_none() {
                self.recorded.push(scripted);
            }
            self.send_command(scripted.member, scripted.command, tick);
        }
        if self.intrusion_at.is_some_and(|at| tick >= at) {
            self.intrude(tick);
        }
        Ok(())
    }

    fn send_command(&mut self, member: usize, command: ZoneCommand, tick: u64) {
        let peer_delay = self.up;
        let up = self.up;
        let content_revision = self.content.revision();
        let client = self.member_mut(member);
        if !client.connected {
            return;
        }
        let sequence = client.next_sequence;
        client.next_sequence += 1;
        client.pending.insert(sequence, tick);
        let payload =
            encode_acknowledged_command(client.decoder.revisions(), &encode_command(command));
        let epoch = client.lease.connection_epoch;
        if client.coordinated && member != usize::MAX {
            client.outbox.push((sequence, command));
            let arrive = if member == Self::coordinator_index() {
                tick
            } else {
                self.run.client.peer_messages += 1;
                self.run.client.peer_input_bytes += payload.len() as u64;
                tick + peer_delay
            };
            self.peer
                .entry(arrive)
                .or_default()
                .push((member, sequence, command, tick));
        } else {
            self.arrivals.entry(tick + up).or_default().push(Message {
                member,
                epoch,
                content_revision,
                commands: vec![(sequence, payload)],
                last_sent: None,
            });
        }
    }

    fn flush(&mut self, tick: u64) {
        if !tick.is_multiple_of(self.case.batch_ticks) {
            return;
        }
        let up = self.up;
        let revision = self.content.revision();
        for member in 0..self.members.len() {
            let client = &mut self.members[member];
            // A coordinated client sends every window, empty or not: the header is its heartbeat.
            if !client.connected || (client.outbox.is_empty() && !client.coordinated) {
                continue;
            }
            let last_sent = client.next_sequence - 1;
            let batch = client.coordinated;
            client.batches += u32::from(!client.outbox.is_empty());
            let ordinal = client.batches;
            let epoch = client.lease.connection_epoch;
            let revisions = client.decoder.revisions();
            let mut commands: Vec<(u32, Vec<u8>)> = client
                .outbox
                .drain(..)
                .map(|(sequence, command)| {
                    (
                        sequence,
                        encode_acknowledged_command(revisions, &encode_command(command)),
                    )
                })
                .collect();
            let targeted = member == self.fault_member()
                && ordinal == FAULT_BATCH
                && !commands.is_empty()
                && matches!(
                    self.case.fault,
                    Fault::Tampered | Fault::Missing | Fault::Reordered | Fault::Duplicate
                );
            if targeted {
                self.fault_at.get_or_insert(tick);
            }
            let mut arrive = vec![tick + up];
            match self.case.fault {
                Fault::Tampered if targeted => {
                    if let Some((_, payload)) = commands.first_mut() {
                        payload.iter_mut().for_each(|byte| *byte ^= 0xa5);
                    }
                }
                Fault::Missing if targeted => arrive.clear(),
                Fault::Reordered if targeted => commands.reverse(),
                Fault::Duplicate if targeted => arrive.push(tick + up + 1),
                Fault::Colluding if member <= 1 => {
                    // Claimed kills and damage travel to the zone, which has no way to accept them.
                    self.run.server.claims_ignored += 1;
                    self.run.server.claim_bytes += 16 * PACK.len() as u64;
                }
                _ => {}
            }
            if self.case.fault == Fault::CoordinatorLoss
                && member == Self::coordinator_index()
                && ordinal == FAULT_BATCH
                && !commands.is_empty()
            {
                self.fault_at = Some(tick + 1);
            }
            for at in arrive {
                self.arrivals.entry(at).or_default().push(Message {
                    member,
                    epoch,
                    content_revision: revision,
                    commands: commands.clone(),
                    last_sent: batch.then_some(last_sent),
                });
            }
        }
    }

    /// The zero-latency reference policy the script is recorded from: each member closes on its
    /// wolf (member index modulo the pack, then the first one alive) and swings at it.
    fn policy(&mut self, tick: u64) -> Vec<Scripted> {
        let mut commands = Vec::new();
        for member in 0..self.members.len() {
            let player = self.players[member];
            let client = &mut self.members[member];
            if !client.connected {
                continue;
            }
            // A client acts on what it presents: the coordinator's prediction while coordinated.
            let view = if client.coordinated {
                client.predicted.as_ref().or(client.view.as_ref())
            } else {
                client.view.as_ref()
            };
            let Some(view) = view else {
                continue;
            };
            let Some(me) = view
                .entities
                .iter()
                .find(|entity| entity.kind == EntityKind::Player && entity.id == player)
            else {
                continue;
            };
            if me.health_percent == 0 {
                continue;
            }
            let alive = |id: CreatureId| {
                view.entities.iter().find(|entity| {
                    entity.kind == EntityKind::Creature
                        && entity.id == id.get()
                        && entity.health_percent > 0
                })
            };
            let preferred = PACK[member % PACK.len()];
            let target = alive(preferred)
                .or_else(|| PACK.iter().find_map(|id| alive(*id)))
                .cloned();
            let Some(target) = target else {
                let stop = ZoneCommand::Move {
                    forward: 0,
                    strafe: 0,
                    facing: client.last_move.map_or(0, |command| match command {
                        ZoneCommand::Move { facing, .. } => facing,
                        _ => 0,
                    }),
                };
                if client.last_move != Some(stop) {
                    client.last_move = Some(stop);
                    commands.push(Scripted {
                        tick,
                        member,
                        command: stop,
                    });
                }
                continue;
            };
            let (dx, dz) = (
                target.position[0] - me.position[0],
                target.position[2] - me.position[2],
            );
            let distance = (i64::from(dx).pow(2) + i64::from(dz).pow(2)).isqrt();
            let facing = trig::yaw_from_vector(dx, dz).unwrap_or(me.facing);
            let id = CreatureId::new(target.id);
            if client.target != Some(id) {
                client.target = Some(id);
                commands.push(Scripted {
                    tick,
                    member,
                    command: ZoneCommand::SelectTarget(Some(EntityRef::Creature(id))),
                });
            }
            let forward = i8::from(distance > ENGAGE_UNITS);
            let turned = client.last_move.is_none_or(|command| match command {
                ZoneCommand::Move {
                    forward: was,
                    facing: old,
                    ..
                } => {
                    was != forward
                        || old.abs_diff(facing).min(u16::MAX - old.abs_diff(facing)) > 1_024
                }
                _ => true,
            });
            if turned {
                let command = ZoneCommand::Move {
                    forward,
                    strafe: 0,
                    facing,
                };
                client.last_move = Some(command);
                commands.push(Scripted {
                    tick,
                    member,
                    command,
                });
            }
            if distance <= SWING_UNITS && tick >= client.next_swing {
                client.next_swing = tick + SWING_EVERY_TICKS;
                commands.push(Scripted {
                    tick,
                    member,
                    command: ZoneCommand::Swing { facing, aim: None },
                });
            }
        }
        commands
    }

    /// The third party: walks to the nearest living pack wolf and swings at it.
    fn intrude(&mut self, tick: u64) {
        let Some(outsider) = &self.outsider else {
            return;
        };
        let Some(view) = &outsider.view else {
            return;
        };
        let me = view.entities.iter().find(|entity| {
            entity.kind == EntityKind::Player && entity.id == outsider.lease.player_id
        });
        let wolf = view.entities.iter().find(|entity| {
            entity.kind == EntityKind::Creature
                && PACK.iter().any(|id| id.get() == entity.id)
                && entity.health_percent > 0
        });
        let (Some(me), Some(wolf)) = (me, wolf) else {
            return;
        };
        let (dx, dz) = (
            wolf.position[0] - me.position[0],
            wolf.position[2] - me.position[2],
        );
        let distance = (i64::from(dx).pow(2) + i64::from(dz).pow(2)).isqrt();
        let facing = trig::yaw_from_vector(dx, dz).unwrap_or(me.facing);
        let forward = i8::from(distance > ENGAGE_UNITS);
        if tick.is_multiple_of(6) {
            self.send_command(
                usize::MAX,
                ZoneCommand::Move {
                    forward,
                    strafe: 0,
                    facing,
                },
                tick,
            );
        }
        if distance <= SWING_UNITS && tick.is_multiple_of(SWING_EVERY_TICKS) {
            self.send_command(usize::MAX, ZoneCommand::Swing { facing, aim: None }, tick);
        }
    }

    // ---- the coordinator's local fight -----------------------------------------------------

    fn coordinate_locally(&mut self, tick: u64) -> Result<(), String> {
        let peer = self.peer.remove(&tick).unwrap_or_default();
        let Some(coordinator) = &mut self.coordinator else {
            return Ok(());
        };
        let started = Instant::now();
        for (member, sequence, command, _sent) in peer {
            let player = self.players[member];
            let _ = coordinator.zone.apply_command(player, sequence, command);
            coordinator
                .inputs
                .entry(tick)
                .or_default()
                .push((player, sequence, command));
            // The coordinator presents the result next tick; a peer sees it one way later.
            let shown = tick + 1 + if member == 0 { 0 } else { self.down };
            self.members[member].fed_back.insert(sequence, shown);
        }
        coordinator.zone.advance_tick().map_err(|e| e.to_string())?;
        self.run.client.local.add(&coordinator.zone.tick_work());
        // The coordinator presents its fight and streams it to each peer, as a projection.
        for (index, player) in self.players.iter().enumerate() {
            if self.members[index].connected {
                let projection = coordinator
                    .zone
                    .project_for_player(*player)
                    .map_err(|e| e.to_string())?;
                let mut shown = tick + 1;
                if index != Self::coordinator_index() {
                    self.run.client.peer_state_bytes += encode_snapshot(&projection.snapshot)
                        .map_err(|e| e.to_string())?
                        .len() as u64;
                    self.run.client.peer_messages += 1;
                    shown += self.down;
                }
                self.deliveries
                    .entry(shown)
                    .or_default()
                    .push((index, Delivery::Predicted(Box::new(projection.snapshot))));
            }
        }
        if (tick + 1).is_multiple_of(self.case.batch_ticks) {
            let summary = Summary::of(
                &coordinator.zone.snapshot().map_err(|e| e.to_string())?,
                &self.players,
            );
            coordinator.history.insert(tick + 1, summary);
        }
        let horizon = tick.saturating_sub(4 * self.case.batch_ticks + 4 * self.down);
        coordinator.inputs = coordinator.inputs.split_off(&horizon);
        coordinator.history = coordinator.history.split_off(&horizon);
        self.run.client_wall += started.elapsed();
        Ok(())
    }

    // ---- the zone host -------------------------------------------------------------------

    fn serve(&mut self, tick: u64) -> Result<(), String> {
        let started = Instant::now();
        self.applied_now.clear();
        for message in self.arrivals.remove(&tick).unwrap_or_default() {
            self.run.server.command_messages += 1;
            if message.content_revision != self.content.revision() {
                self.batch_failure
                    .get_or_insert_with(|| "content identity".into());
                continue;
            }
            let player = if message.member == usize::MAX {
                self.outsider.as_ref().map(|o| o.lease.player_id)
            } else {
                Some(self.players[message.member])
            }
            .ok_or("unknown sender")?;
            let batch = message.last_sent.is_some();
            if batch {
                self.run.server.command_bytes += BATCH_HEADER_BYTES;
                // A batch continues its member's sequence without a hole: a hole is a lost or
                // withheld batch, whatever order the batch's own commands arrive in.
                let received = self
                    .received
                    .get(&message.member)
                    .copied()
                    .unwrap_or_default();
                let mut fresh: Vec<u32> = message
                    .commands
                    .iter()
                    .map(|(sequence, _)| *sequence)
                    .filter(|sequence| *sequence > received)
                    .collect();
                fresh.sort_unstable();
                fresh.dedup();
                if fresh
                    .iter()
                    .zip(received + 1..)
                    .any(|(sequence, expected)| *sequence != expected)
                {
                    self.batch_failure
                        .get_or_insert_with(|| "missing commands".into());
                }
            }
            for (sequence, payload) in &message.commands {
                if message.member != usize::MAX {
                    let received = self.received.entry(message.member).or_default();
                    *received = (*received).max(*sequence);
                }
                self.run.server.commands += 1;
                self.run.server.command_bytes += payload.len() as u64;
                match self
                    .runtime
                    .submit_command(player, message.epoch, *sequence, payload)
                {
                    Ok(CommandOutcome::Applied) => {
                        self.run.server.commands_applied += 1;
                        let fingerprint = digest(payload);
                        if message.member != usize::MAX {
                            self.applied
                                .insert((message.member, *sequence), fingerprint);
                        }
                        if let Ok(envelope) = mmorpg_protocol::decode_command_envelope(payload) {
                            // The third party's first strike is the fault the zone must notice.
                            if message.member == usize::MAX
                                && matches!(envelope.command, ZoneCommand::Swing { .. })
                            {
                                self.fault_at.get_or_insert(tick);
                            }
                            self.applied_now.push((player, *sequence, envelope.command));
                        }
                    }
                    Ok(CommandOutcome::IgnoredStale) => {
                        self.run.server.commands_stale += 1;
                        // A repeated delivery of an applied command is harmless; a different
                        // command under an applied sequence was reordered or forged.
                        let repeated = message.member != usize::MAX
                            && self.applied.get(&(message.member, *sequence))
                                == Some(&digest(payload));
                        if batch && !repeated {
                            self.batch_failure
                                .get_or_insert_with(|| "reordered commands".into());
                        }
                    }
                    Err(_) => {
                        self.run.server.commands_rejected += 1;
                        if batch {
                            self.batch_failure
                                .get_or_insert_with(|| "rejected command".into());
                        }
                    }
                }
            }
            // The header names inputs the zone never received: they were lost or withheld.
            if let Some(last_sent) = message.last_sent
                && self
                    .received
                    .get(&message.member)
                    .copied()
                    .unwrap_or_default()
                    < last_sent
            {
                self.batch_failure
                    .get_or_insert_with(|| "missing commands".into());
            }
        }
        self.run.server_wall += started.elapsed();
        Ok(())
    }

    fn step(&mut self, tick: u64) -> Result<(), String> {
        let started = Instant::now();
        let snapshot = self
            .runtime
            .advance_tick()
            .map_err(|e| format!("advance: {e:?}"))?;
        let after = tick + 1;
        self.run.ticks = after;
        self.run.server.canonical_bytes += snapshot.payload.len() as u64;
        fnv(&mut self.run.trace_digest, &snapshot.payload);
        let work = self.zone().tick_work();
        self.run.server.step.add(&work);
        self.run.server_wall += started.elapsed();

        if let Some(shadow) = &mut self.shadow {
            let started = Instant::now();
            for (player, sequence, command) in &self.applied_now {
                let _ = shadow.zone.apply_command(*player, *sequence, *command);
            }
            shadow.zone.advance_tick().map_err(|e| e.to_string())?;
            self.run.server.shadow.add(&shadow.zone.tick_work());
            self.run.shadow_wall += started.elapsed();
        }

        let checkpoint = after.is_multiple_of(self.case.batch_ticks);
        if checkpoint {
            let canonical = self.zone().snapshot().map_err(|e| e.to_string())?;
            if self.run.fight_ended_at.is_none()
                && canonical.creatures.iter().all(|creature| {
                    !PACK.contains(&creature.creature_id) || creature.life != CreatureLife::Alive
                })
            {
                self.run.fight_ended_at = Some(after);
            }
            if self.case.mode == Mode::Candidate {
                self.server_summaries.insert(
                    after,
                    (
                        Summary::of(&canonical, &self.players),
                        Box::new(canonical.clone()),
                    ),
                );
                let keep = after.saturating_sub(8 * self.case.batch_ticks + 2 * self.down);
                self.server_summaries = self.server_summaries.split_off(&keep);
                self.validate(after, canonical)?;
            }
        }
        if self.coordinated {
            self.run.coordinated_ticks += 1;
        }

        let started = Instant::now();
        let every_tick = !self.coordinated;
        for member in 0..self.members.len() {
            if !self.members[member].connected || !(every_tick || checkpoint) {
                continue;
            }
            self.project(member, after)?;
        }
        if self.outsider.as_ref().is_some_and(|o| o.connected) {
            let player = self
                .outsider
                .as_ref()
                .map(|o| o.lease.player_id)
                .unwrap_or_default();
            let payload = self
                .runtime
                .snapshot_for(player)
                .map_err(|e| format!("project outsider: {e:?}"))?
                .payload;
            self.deliveries.entry(after + self.down).or_default().push((
                usize::MAX,
                Delivery::Projection {
                    member: usize::MAX,
                    tick: after,
                    payload,
                },
            ));
        }
        self.run.server_wall += started.elapsed();
        Ok(())
    }

    fn project(&mut self, member: usize, after: u64) -> Result<(), String> {
        let payload = self
            .runtime
            .snapshot_for(self.players[member])
            .map_err(|e| {
                format!(
                    "project {} at {after}: {e:?} zone says {:?}",
                    self.players[member],
                    self.zone().project_for_player(self.players[member]).err()
                )
            })?
            .payload;
        self.run.server.projections += 1;
        self.run.server.projection_bytes += payload.len() as u64;
        self.deliveries.entry(after + self.down).or_default().push((
            member,
            Delivery::Projection {
                member,
                tick: after,
                payload,
            },
        ));
        Ok(())
    }

    /// Grants, keeps or withdraws coordination at a batch boundary. The zone decides only from
    /// its own state and session facts: classification, connections and the commands it got.
    fn validate(&mut self, after: u64, canonical: CanonicalZoneSnapshot) -> Result<(), String> {
        if self.closed {
            return Ok(());
        }
        if self.coordinated {
            self.run.server.validations += 1;
        }
        let failure = self.batch_failure.take();
        let pack_alive: Vec<CreatureId> = canonical
            .creatures
            .iter()
            .filter(|c| PACK.contains(&c.creature_id) && c.life == CreatureLife::Alive)
            .map(|c| c.creature_id)
            .collect();
        if self.coordinated && pack_alive.is_empty() {
            self.end_coordination(after, None);
            self.closed = true;
            return Ok(());
        }
        let classifying = Instant::now();
        let before = self.zone().encounter_work();
        let mut verdict = Err("unclaimed".to_string());
        for wolf in &pack_alive {
            self.run.server.classifications += 1;
            match self.zone().claimed_encounter(*wolf) {
                Ok(encounter) => {
                    let party: BTreeSet<_> = self.players.iter().copied().collect();
                    verdict = if !encounter.players.iter().all(|p| party.contains(p)) {
                        Err("contested".into())
                    } else if !self.members.iter().all(|m| m.connected) {
                        Err("participant disconnected".into())
                    } else {
                        Ok(())
                    };
                    break;
                }
                Err(blocker) => verdict = Err(format!("{blocker:?}").to_lowercase()),
            }
        }
        let after_work = self.zone().encounter_work();
        self.run.server.classification_edges += (after_work.component_edges_read
            - before.component_edges_read
            + after_work.indexed_creatures
            - before.indexed_creatures) as u64;
        self.run.server_wall += classifying.elapsed();
        if !self.members.iter().all(|m| m.connected) {
            verdict = Err("participant disconnected".into());
        }
        if self.coordinated {
            // A disconnection or contest explains itself; otherwise the commands' failure does.
            if let (Ok(()), Some(failure)) = (&verdict, failure) {
                verdict = Err(failure);
            }
            if verdict.is_ok() && self.shadow.is_some() {
                let started = Instant::now();
                self.run.server.shadow_digest_checks += 1;
                let shadow = self.shadow.as_ref().map(|s| s.zone.snapshot());
                if let Some(shadow) = shadow {
                    let shadow = encode_canonical_snapshot(&shadow.map_err(|e| e.to_string())?)
                        .map_err(|e| e.to_string())?;
                    let zone = encode_canonical_snapshot(&canonical).map_err(|e| e.to_string())?;
                    if shadow != zone {
                        self.run.server.shadow_mismatches += 1;
                        verdict = Err("replay mismatch".into());
                    }
                }
                self.run.shadow_wall += started.elapsed();
            }
            if let Err(reason) = verdict {
                self.end_coordination(after, Some(reason));
                self.closed = true;
            }
            return Ok(());
        }
        if verdict.is_ok() {
            self.grant(after, canonical)?;
        }
        Ok(())
    }

    fn grant(&mut self, after: u64, canonical: CanonicalZoneSnapshot) -> Result<(), String> {
        let started = Instant::now();
        self.coordinated = true;
        self.run.coordinated_at = Some(after);
        let bytes = encode_canonical_snapshot(&canonical)
            .map_err(|e| e.to_string())?
            .len();
        self.run.server.seeds += 1;
        self.run.server.seed_bytes += bytes as u64;
        self.run.server_wall += started.elapsed();
        if self.case.verify_replay {
            let restoring = Instant::now();
            let shadow =
                ZoneSimulation::from_snapshot(canonical.clone(), Arc::clone(&self.content))
                    .map_err(|e| e.to_string())?;
            self.run.server.shadow_restores += 1;
            self.shadow = Some(Shadow { zone: shadow });
            self.run.shadow_wall += restoring.elapsed();
        }
        let started = Instant::now();
        let arrive = after + self.down;
        self.deliveries.entry(arrive).or_default().push((
            Self::coordinator_index(),
            Delivery::Seed {
                tick: after,
                snapshot: Box::new(canonical),
            },
        ));
        for member in 0..self.members.len() {
            self.deliveries
                .entry(arrive)
                .or_default()
                .push((member, Delivery::Coordinated(true)));
        }
        match self.case.fault {
            Fault::ThirdParty => self.intrusion_at = Some(after + INTRUSION_DELAY_TICKS),
            Fault::HostRecovery => self.fault_at = Some(after + 10 * self.case.batch_ticks),
            _ => {}
        }
        self.run.server_wall += started.elapsed();
        Ok(())
    }

    fn end_coordination(&mut self, after: u64, reason: Option<String>) {
        if !self.coordinated {
            return;
        }
        self.coordinated = false;
        self.shadow = None;
        self.run.coordination_ended = Some(after);
        if let Some(reason) = reason {
            self.run.fallback = Some((after, reason));
            let fault = self.fault_at.unwrap_or(after).min(after);
            self.run.recovery_ticks = Some(after + self.down - fault);
        }
        for member in 0..self.members.len() {
            self.deliveries
                .entry(after + self.down)
                .or_default()
                .push((member, Delivery::Coordinated(false)));
        }
    }

    fn finish(
        mut self,
    ) -> Result<(Run, Vec<Scripted>, MatchRuntime<ZoneGameServerAdapter>), String> {
        let canonical = self.zone().snapshot().map_err(|e| e.to_string())?;
        let index_of = |player: u32| self.players.iter().position(|p| *p == player);
        let mut rewards = Rewards::default();
        for player in &self.players {
            let state = canonical
                .players
                .iter()
                .find(|p| p.player_id == *player)
                .ok_or("member missing")?;
            rewards.members.push((
                state.combat.level,
                state.combat.experience,
                state.combat.health > 0,
            ));
            rewards.copper.push(state.copper);
        }
        for wolf in PACK {
            let state = canonical
                .creatures
                .iter()
                .find(|c| c.creature_id == wolf)
                .ok_or("wolf missing")?;
            rewards.wolves.push((
                state.life != CreatureLife::Alive,
                state.tapped_by.and_then(index_of),
                state
                    .loot_party
                    .iter()
                    .filter_map(|p| index_of(*p))
                    .collect(),
            ));
        }
        self.run.rewards = rewards;
        self.run.final_digest = digest(
            &self
                .runtime
                .snapshot()
                .map_err(|e| format!("{e:?}"))?
                .payload,
        );
        if self.case.verify_replay || self.case.fault != Fault::None {
            let (_, adapter) = build_zone_matches([ZONE])
                .map_err(|e| e.to_string())?
                .pop()
                .ok_or("no zone built")?;
            let log = self.runtime.replay_log().ok_or("replay capture is off")?;
            let verified = game_server::replay::verify_replay(adapter, log)
                .map(|verification| {
                    digest(&verification.final_snapshot.payload) == self.run.final_digest
                })
                .unwrap_or(false);
            self.run.replay_verified = Some(verified);
        }
        Ok((self.run, self.recorded, self.runtime))
    }
}

/// Records the zero-latency reference inputs for a party of `party`.
///
/// # Errors
///
/// The hosted zone could not be built or driven.
pub fn record(party: usize) -> Result<Script, String> {
    let case = Case {
        party,
        rtt_ms: 0,
        mode: Mode::Baseline,
        batch_ticks: 6,
        fault: Fault::None,
        verify_replay: false,
    };
    let mut world = World::new(case, None)?;
    world.drive(MAX_SCRIPT_TICKS)?;
    let ticks = world.run.ticks;
    let (_, commands, _) = world.finish()?;
    Ok(Script {
        party,
        commands,
        ticks,
    })
}

/// Replays `script` under `case`.
///
/// # Errors
///
/// The hosted zone could not be built or driven.
pub fn run(case: Case, script: &Script) -> Result<Run, String> {
    let mut world = World::new(case, Some(script))?;
    world.drive(script.ticks + RUN_MARGIN_TICKS)?;
    Ok(world.finish()?.0)
}

#[derive(Clone, Debug)]
struct Config {
    parties: Vec<usize>,
    rtts: Vec<u32>,
    repeats: usize,
    batch_ms: u32,
    faults: bool,
    verify_replay: bool,
    out: Option<std::path::PathBuf>,
}

fn list<T: std::str::FromStr>(text: &str) -> Result<Vec<T>, String> {
    text.split(',')
        .map(|item| {
            item.trim()
                .parse()
                .map_err(|_| format!("bad list item {item}"))
        })
        .collect()
}

fn parse(arguments: &[String]) -> Result<Config, String> {
    let mut config = Config {
        parties: vec![1, 2, 5],
        rtts: vec![50, 100, 150],
        repeats: 3,
        batch_ms: 100,
        faults: false,
        verify_replay: true,
        out: None,
    };
    let mut arguments = arguments.iter();
    while let Some(flag) = arguments.next() {
        let mut value = || {
            arguments
                .next()
                .cloned()
                .ok_or(format!("{flag} needs a value"))
        };
        match flag.as_str() {
            "--party" => config.parties = list(&value()?)?,
            "--rtt" => config.rtts = list(&value()?)?,
            "--repeats" => config.repeats = value()?.parse().map_err(|_| "bad --repeats")?,
            "--batch-ms" => config.batch_ms = value()?.parse().map_err(|_| "bad --batch-ms")?,
            "--faults" => config.faults = true,
            "--no-replay-verify" => config.verify_replay = false,
            "--out" => config.out = Some(value()?.into()),
            "-h" | "--help" => return Err(USAGE.into()),
            other => return Err(format!("unknown flag {other}\n{USAGE}")),
        }
    }
    if config.parties.iter().any(|p| !(1..=5).contains(p)) || config.repeats == 0 {
        return Err(USAGE.into());
    }
    Ok(config)
}

fn batch_ticks(batch_ms: u32) -> u64 {
    (u64::from(batch_ms) * u64::from(TICK_HZ))
        .div_ceil(1_000)
        .max(1)
}

/// `mmorpg-scenario party-pve ...`
pub fn main(arguments: &[String]) -> ExitCode {
    let config = match parse(arguments) {
        Ok(config) => config,
        Err(message) => {
            eprintln!("{message}");
            return ExitCode::from(2);
        }
    };
    match execute(&config) {
        Ok(passed) => {
            if passed {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        Err(message) => {
            eprintln!("party-pve: {message}");
            ExitCode::from(2)
        }
    }
}

fn execute(config: &Config) -> Result<bool, String> {
    let batch = batch_ticks(config.batch_ms);
    let mut lines = Vec::new();
    let mut summaries = Vec::new();
    let mut passed = true;
    for &party in &config.parties {
        let script = record(party)?;
        eprintln!(
            "party {party}: script of {} commands over {} ticks",
            script.commands.len(),
            script.ticks
        );
        for &rtt_ms in &config.rtts {
            let mut by_mode = Vec::new();
            for mode in [Mode::Baseline, Mode::Candidate] {
                let case = Case {
                    party,
                    rtt_ms,
                    mode,
                    batch_ticks: batch,
                    fault: Fault::None,
                    verify_replay: config.verify_replay,
                };
                let mut runs = Vec::new();
                for _ in 0..config.repeats {
                    let run = run(case, &script)?;
                    lines.push(run.json());
                    runs.push(run);
                }
                let repeatable = runs
                    .windows(2)
                    .all(|pair| pair[0].deterministic() == pair[1].deterministic());
                passed &= repeatable && runs[0].replay_verified != Some(false);
                by_mode.push((runs, repeatable));
            }
            let summary = compare(party, rtt_ms, &by_mode[0], &by_mode[1]);
            passed &= summary["rewards_equal"] == json!(true);
            eprintln!("{}", text_line(&summary));
            summaries.push(summary);
        }
        if config.faults && party > 1 {
            let clean = run(
                Case {
                    party,
                    rtt_ms: 100,
                    mode: Mode::Candidate,
                    batch_ticks: batch,
                    fault: Fault::None,
                    verify_replay: config.verify_replay,
                },
                &script,
            )?;
            for fault in FAULTS {
                let case = Case {
                    party,
                    rtt_ms: 100,
                    mode: Mode::Candidate,
                    batch_ticks: batch,
                    fault,
                    verify_replay: config.verify_replay,
                };
                let run = run(case, &script)?;
                let verdict = fault_verdict(&clean, &run);
                passed &= verdict["passed"] == json!(true);
                eprintln!("fault {:<16} party {party}: {}", fault.name(), verdict);
                lines.push(run.json());
                summaries.push(verdict);
            }
        }
    }
    let mut output = String::new();
    for line in lines.iter().chain(&summaries) {
        output.push_str(&line.to_string());
        output.push('\n');
    }
    match &config.out {
        Some(path) => std::fs::write(path, output).map_err(|e| e.to_string())?,
        None => print!("{output}"),
    }
    Ok(passed)
}

/// Checks a faulted candidate run against the clean one: replay verified, no outcome beyond
/// what the accepted commands produce, and the expected fallback.
#[must_use]
pub fn fault_verdict(clean: &Run, run: &Run) -> Value {
    let fault = run.fault.unwrap_or(Fault::None);
    let same_history = run.trace_digest == clean.trace_digest;
    // A grant is once per creature life: no member earns more than the clean fight paid.
    let no_extra_grant = run
        .rewards
        .members
        .iter()
        .zip(&clean.rewards.members)
        .all(|(faulted, clean)| (faulted.0, faulted.1) <= (clean.0, clean.1));
    let fell_back = run.fallback.is_some();
    // Duplicates and forged claims change nothing the zone decides. Every other fault loses or
    // refuses inputs (a recovered host's clients resume with new connection epochs, so their
    // inputs in flight are refused), so its fight may differ, but only through accepted commands.
    let (expect_same_history, expect_fallback) = match fault {
        Fault::Duplicate | Fault::None => (true, false),
        // Forged state stays on the colluders' clients; only their inputs reach the zone, so
        // there is nothing for it to refuse. Their claims are dropped unread.
        Fault::Colluding => (false, false),
        _ => (false, true),
    };
    let passed = run.replay_verified == Some(true)
        && no_extra_grant
        && (!expect_same_history || same_history)
        && fell_back == expect_fallback
        && (fault != Fault::Colluding || run.server.claims_ignored > 0)
        && run.server.shadow_mismatches == 0;
    json!({
        "schema": SCHEMA,
        "type": "fault",
        "fault": fault.name(),
        "party": run.party,
        "rtt_ms": run.rtt_ms,
        "passed": passed,
        "replay_verified": run.replay_verified,
        "same_history_as_clean": same_history,
        "no_extra_grant": no_extra_grant,
        "fallback": run.fallback.as_ref().map(|(tick, reason)| json!({"tick": tick, "reason": reason})),
        "recovery_ticks": run.recovery_ticks,
        "outcome_corrections": run.outcome_corrections,
        "claims_ignored": run.server.claims_ignored,
    })
}

fn mean<T>(runs: &[Run], value: impl Fn(&Run) -> T) -> f64
where
    T: Into<f64>,
{
    runs.iter().map(|run| value(run).into()).sum::<f64>() / runs.len() as f64
}

fn compare(
    party: usize,
    rtt_ms: u32,
    (baseline, baseline_repeatable): &(Vec<Run>, bool),
    (candidate, candidate_repeatable): &(Vec<Run>, bool),
) -> Value {
    let b = &baseline[0];
    let c = &candidate[0];
    let ratio = |c: u64, b: u64| {
        if b == 0 {
            0.0
        } else {
            ((c as f64 / b as f64) * 1_000.0).round() / 1_000.0
        }
    };
    let tick_ms = 1_000.0 / f64::from(TICK_HZ);
    let walls = |runs: &[Run], f: fn(&Run) -> Duration| {
        let mut values: Vec<f64> = runs.iter().map(|run| ms(f(run))).collect();
        values.sort_by(f64::total_cmp);
        values
    };
    // Server work without the shadow re-simulation, and with it (full replay verification).
    let candidate_units = c.server.step.units();
    let candidate_with_replay = candidate_units + c.server.shadow.units();
    json!({
        "schema": SCHEMA,
        "type": "comparison",
        "party": party,
        "rtt_ms": rtt_ms,
        "repeats": baseline.len(),
        "repeatable": baseline_repeatable & candidate_repeatable,
        "rewards_equal": b.rewards.equivalent(&c.rewards),
        "tail_commands": [b.tail_commands, c.tail_commands],
        "fight_ticks": [b.fight_ended_at, c.fight_ended_at],
        "coordinated_ticks": c.coordinated_ticks,
        "fallback": c.fallback.as_ref().map(|(_, reason)| reason.clone()),
        "step_units": [b.server.step.units(), candidate_units, candidate_with_replay],
        "step_units_ratio": ratio(candidate_units, b.server.step.units()),
        "step_units_ratio_with_replay": ratio(candidate_with_replay, b.server.step.units()),
        "projections": [b.server.projections, c.server.projections],
        "projection_bytes": [b.server.projection_bytes, c.server.projection_bytes],
        "command_messages": [b.server.command_messages, c.server.command_messages],
        "seed_bytes": c.server.seed_bytes,
        "peer_bytes": c.client.peer_input_bytes + c.client.peer_state_bytes,
        "server_bytes_ratio": ratio(c.server.projection_bytes + c.server.command_bytes + c.server.seed_bytes,
            b.server.projection_bytes + b.server.command_bytes),
        "classifications": c.server.classifications,
        "feedback_mean_ms": [b.feedback.mean_ticks() * tick_ms, c.feedback.mean_ticks() * tick_ms],
        "confirmation_mean_ms": [b.confirmation.mean_ticks() * tick_ms, c.confirmation.mean_ticks() * tick_ms],
        "outcome_corrections": c.outcome_corrections,
        "position_corrections": c.position_corrections,
        "confirmations_compared": c.confirmations_compared,
        "client_local_ticks": c.client.local.ticks,
        "client_restores": c.client.local_restores,
        "client_rss_growth_kib": c.client.rss_growth_kib,
        "server_wall_ms": [walls(baseline, |r| r.server_wall), walls(candidate, |r| r.server_wall)],
        "shadow_wall_ms": walls(candidate, |r| r.shadow_wall),
        "client_wall_ms": walls(candidate, |r| r.client_wall),
        "server_wall_ratio_mean": (mean(candidate, |r| r.server_wall.as_secs_f64()) / mean(baseline, |r| r.server_wall.as_secs_f64()) * 1_000.0).round() / 1_000.0,
    })
}

fn text_line(summary: &Value) -> String {
    format!(
        "party {} rtt {:>3}ms: rewards_equal={} step {} (x{} / x{} with replay) proj {} bytes {} msgs {} feedback {} confirm {} corrections {}",
        summary["party"],
        summary["rtt_ms"],
        summary["rewards_equal"],
        summary["step_units"],
        summary["step_units_ratio"],
        summary["step_units_ratio_with_replay"],
        summary["projections"],
        summary["projection_bytes"],
        summary["command_messages"],
        summary["feedback_mean_ms"],
        summary["confirmation_mean_ms"],
        summary["outcome_corrections"],
    )
}
