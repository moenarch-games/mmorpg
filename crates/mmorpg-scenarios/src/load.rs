//! Sustained multiplayer load against real zone hosts (#1359): `mmorpg-scenario load`.
//!
//! Unlike the deterministic `bots` runner, which steps the zone host composition in-process,
//! this opens one real WebTransport session per bot to running `mmorpg-zone-host` processes
//! (through [`relay`], which counts UDP bytes and can add delay and loss), claims a durable
//! character per bot over the character control, and drives the bots with the same session
//! frames and zone commands the native client sends. It measures what players would see:
//! join time, command→acknowledgement latency, projection cadence, bandwidth, reconnects,
//! cross-zone handoffs, errors, and the progression each character was last shown before it
//! logged out (which `scripts/load-capacity.py` compares with the committed profiles).
//!
//! It owns no rules: the hosts decide everything. Timings are wall-clock evidence for the
//! capacity report (`docs/reviews/capacity/README.md`), never correctness gates.

mod relay;

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use game_server::{
    BrowserRoutePrefix, MatchId, ReconnectToken, SnapshotReassembler, WELCOME_BYTES, Welcome,
};
use mmorpg_core::{
    EntityKind, EntityRef, EntitySnapshot, PlayerClass, Sex, ZoneCommand, ZoneId, ZoneSnapshot,
    content_for_zone, trig,
};
use mmorpg_protocol::{RedirectNotice, SnapshotDecoder};
use serde_json::{Value, json};
use wtransport::endpoint::endpoint_side::Client;
use wtransport::tls::Certificate;
use wtransport::{ClientConfig, Connection, Endpoint, VarInt};

use relay::{Impairment, Rng};

pub const SCHEMA: &str = "mmorpg.load-run/v2";
const USAGE: &str = "usage: mmorpg-scenario load --zone ZONE=https://HOST:PORT/game/matches/zone-ZONE [--zone ...] --cert CERT.pem --players N [--mix crowd|dispersed|seam] [--seconds S] [--warmup S] [--join-rate PER_S] [--command-hz HZ] [--delay-ms MS] [--loss SHARE] [--churn-per-minute N] [--sites N] [--prefix ID] [--seed N] [--threads N] [--out FILE]";

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// No projection for this long ends a session (as in the native client).
const SNAPSHOT_TIMEOUT: Duration = Duration::from_secs(5);
const CLAIM_TIMEOUT: Duration = Duration::from_secs(60);
const RECONNECT_SETTLE: Duration = Duration::from_millis(250);
/// The generator's timer-lateness probe period (load-generator saturation, #1359).
const SCHEDULER_PROBE: Duration = Duration::from_millis(10);
const FOLLOW_TIMEOUT: Duration = Duration::from_secs(20);
/// How long a bot keeps resuming a session whose host went silent (crash and recovery).
const RECOVERY_RESUME_TIMEOUT: Duration = Duration::from_secs(45);
/// Fight creatures within 15 m; swing within reach.
const FIGHT_RADIUS: i64 = 1_500;
const SWING_REACH: i64 = 220;
const SWING_INTERVAL: Duration = Duration::from_millis(800);
const WAYPOINT_REACH: i64 = 300;
const STUCK_AFTER: Duration = Duration::from_secs(12);
/// Crowded bots share the creature sites nearest their gathering point; `--sites` changes how
/// many, the local-density dimension of the capacity sweeps (1 = everyone at one site).
const CROWD_SITES: usize = 3;
/// Greyhaven Vale's hub spawn, where a new character enters.
const VALE_HUB: [i32; 2] = [-1_550, 1_250];
/// The `vale-wolf-hunt` scenario's walk (XZ, cm) from the hub over the mill bank crossing and up
/// the Wolfrun Climb into the Wolfrun Woods den clearing. Straight lines from the hub to the
/// nearest creature sites run into the vale's banks and cliffs; this walk is known to be clear.
const WOLFRUN_ROUTE: [[i32; 2]; 9] = [
    [-1_555, 2_128],
    [-3_399, 2_138],
    [-3_410, 2_432],
    [-4_187, 2_421],
    [-4_195, -1_690],
    [-5_382, -1_679],
    [-5_394, 1_703],
    [-8_566, 1_697],
    [-8_566, 900],
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Mix {
    /// Everyone walks to the same creature sites and fights there: dense interest and combat.
    /// From the Greyhaven hub that is the Wolfrun Woods den ([`WOLFRUN_ROUTE`]); elsewhere the
    /// sites nearest the bot's spawn.
    Crowd,
    /// Bots roam between random creature sites and fight what they meet.
    Dispersed,
    /// Bots walk back and forth through a Seam Test seam: cross-zone handoffs.
    Seam,
}

#[derive(Clone, Debug)]
struct Config {
    zones: Vec<(ZoneId, String)>,
    cert: PathBuf,
    players: usize,
    mix: Mix,
    seconds: f64,
    warmup: f64,
    join_rate: f64,
    command_hz: f64,
    delay_ms: u64,
    loss: f64,
    churn_per_minute: f64,
    sites: usize,
    prefix: String,
    seed: u64,
    threads: usize,
    out: Option<PathBuf>,
}

fn parse(arguments: &[String]) -> Result<Config, String> {
    let mut config = Config {
        zones: Vec::new(),
        cert: PathBuf::new(),
        players: 0,
        mix: Mix::Crowd,
        seconds: 60.0,
        warmup: 10.0,
        join_rate: 32.0,
        command_hz: 10.0,
        delay_ms: 0,
        loss: 0.0,
        churn_per_minute: 0.0,
        sites: CROWD_SITES,
        prefix: format!(
            "load-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |time| time.as_secs())
        ),
        seed: 1359,
        threads: 4,
        out: None,
    };
    let mut iter = arguments.iter();
    while let Some(flag) = iter.next() {
        let mut value = || {
            iter.next()
                .cloned()
                .ok_or_else(|| format!("{flag} needs a value"))
        };
        let number = |text: String| {
            text.parse::<f64>()
                .map_err(|_| format!("{flag}: not a number"))
        };
        match flag.as_str() {
            "--zone" => {
                let text = value()?;
                let (zone, url) = text
                    .split_once('=')
                    .ok_or("--zone takes ZONE=URL".to_owned())?;
                let zone = zone.parse().map_err(|_| "--zone: bad zone".to_owned())?;
                config.zones.push((ZoneId::new(zone), url.to_owned()));
            }
            "--cert" => config.cert = PathBuf::from(value()?),
            "--players" => {
                config.players = value()?.parse().map_err(|_| "--players: bad count")?;
            }
            "--mix" => {
                config.mix = match value()?.as_str() {
                    "crowd" => Mix::Crowd,
                    "dispersed" => Mix::Dispersed,
                    "seam" => Mix::Seam,
                    other => return Err(format!("unknown mix {other}")),
                }
            }
            "--seconds" => config.seconds = number(value()?)?,
            "--warmup" => config.warmup = number(value()?)?,
            "--join-rate" => config.join_rate = number(value()?)?,
            "--command-hz" => config.command_hz = number(value()?)?,
            "--delay-ms" => config.delay_ms = value()?.parse().map_err(|_| "--delay-ms")?,
            "--loss" => config.loss = number(value()?)?,
            "--churn-per-minute" => config.churn_per_minute = number(value()?)?,
            "--sites" => config.sites = value()?.parse().map_err(|_| "--sites")?,
            "--prefix" => config.prefix = value()?,
            "--seed" => config.seed = value()?.parse().map_err(|_| "--seed")?,
            "--threads" => config.threads = value()?.parse().map_err(|_| "--threads")?,
            "--out" => config.out = Some(PathBuf::from(value()?)),
            other => return Err(format!("unknown flag {other}")),
        }
    }
    if config.zones.is_empty() || config.players == 0 || config.cert.as_os_str().is_empty() {
        return Err("--zone, --cert and --players are required".into());
    }
    if !(0.0..1.0).contains(&config.loss) || config.join_rate <= 0.0 || config.command_hz <= 0.0 {
        return Err("--loss must be in [0, 1); rates must be positive".into());
    }
    Ok(config)
}

/// Runs `mmorpg-scenario load ARGS`; prints the run report as one JSON object.
pub fn main(arguments: &[String]) -> ExitCode {
    if arguments
        .iter()
        .any(|argument| argument == "-h" || argument == "--help")
    {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    let config = match parse(arguments) {
        Ok(config) => config,
        Err(error) => {
            eprintln!("{error}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .worker_threads(config.threads.max(1))
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("tokio runtime: {error}");
            return ExitCode::from(2);
        }
    };
    let report = match runtime.block_on(run(config.clone())) {
        Ok(report) => report,
        Err(error) => {
            eprintln!("load run failed: {error}");
            return ExitCode::FAILURE;
        }
    };
    let text = serde_json::to_string_pretty(&report).unwrap_or_default();
    match &config.out {
        Some(path) => {
            if let Err(error) = std::fs::write(path, &text) {
                eprintln!("{}: {error}", path.display());
                return ExitCode::from(2);
            }
        }
        None => println!("{text}"),
    }
    ExitCode::SUCCESS
}

/// Where a bot connects: the relay in front of a host, and how host addresses map to relays.
#[derive(Debug)]
struct Routes {
    /// Host `ip:port` → relay `ip:port`.
    relays: HashMap<String, String>,
}

impl Routes {
    /// `url` with its host authority replaced by the relay in front of it.
    fn relayed(&self, url: &str) -> Result<String, String> {
        let rest = url
            .strip_prefix("https://")
            .ok_or_else(|| format!("{url}: not an https URL"))?;
        let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
        let relay = self
            .relays
            .get(authority)
            .ok_or_else(|| format!("no relay for {authority}"))?;
        Ok(format!("https://{relay}/{path}"))
    }
}

fn authority(url: &str) -> Result<String, String> {
    let rest = url
        .strip_prefix("https://")
        .ok_or_else(|| format!("{url}: not an https URL"))?;
    Ok(rest
        .split_once('/')
        .map_or(rest, |(host, _)| host)
        .to_owned())
}

/// Shared, per-second timeline of what all bots saw (for degradation over time).
struct Timeline {
    origin: Instant,
    snapshots: Vec<AtomicU64>,
    acks: Vec<AtomicU64>,
    ack_micros: Vec<AtomicU64>,
    ack_max_micros: Vec<AtomicU64>,
    errors: Vec<AtomicU64>,
}

impl Timeline {
    fn new(seconds: usize) -> Self {
        let make = || (0..seconds).map(|_| AtomicU64::new(0)).collect();
        Self {
            origin: Instant::now(),
            snapshots: make(),
            acks: make(),
            ack_micros: make(),
            ack_max_micros: make(),
            errors: make(),
        }
    }

    fn slot(&self) -> Option<usize> {
        let second = usize::try_from(self.origin.elapsed().as_secs()).ok()?;
        (second < self.snapshots.len()).then_some(second)
    }

    fn snapshot(&self) {
        if let Some(slot) = self.slot() {
            self.snapshots[slot].fetch_add(1, Ordering::Relaxed);
        }
    }

    fn ack(&self, latency: Duration) {
        if let Some(slot) = self.slot() {
            let micros = u64::try_from(latency.as_micros()).unwrap_or(u64::MAX);
            self.acks[slot].fetch_add(1, Ordering::Relaxed);
            self.ack_micros[slot].fetch_add(micros, Ordering::Relaxed);
            self.ack_max_micros[slot].fetch_max(micros, Ordering::Relaxed);
        }
    }

    fn error(&self) {
        if let Some(slot) = self.slot() {
            self.errors[slot].fetch_add(1, Ordering::Relaxed);
        }
    }

    fn report(&self) -> Value {
        let load = |values: &Vec<AtomicU64>| {
            values
                .iter()
                .map(|value| value.load(Ordering::Relaxed))
                .collect::<Vec<_>>()
        };
        let acks = load(&self.acks);
        let sums = load(&self.ack_micros);
        let mean: Vec<f64> = acks
            .iter()
            .zip(&sums)
            .map(|(&count, &sum)| {
                if count == 0 {
                    0.0
                } else {
                    millis_of(sum) / count as f64
                }
            })
            .collect();
        let max: Vec<f64> = load(&self.ack_max_micros)
            .into_iter()
            .map(millis_of)
            .collect();
        json!({
            "snapshots": load(&self.snapshots),
            "acks": acks,
            "ackMeanMs": mean,
            "ackMaxMs": max,
            "errors": load(&self.errors),
        })
    }
}

fn millis_of(micros: u64) -> f64 {
    #[allow(clippy::cast_precision_loss)]
    let value = micros as f64 / 1_000.0;
    value
}

/// The measurement window, shared by all bots.
#[derive(Clone, Copy)]
struct Window {
    start: Instant,
    end: Instant,
}

impl Window {
    fn contains(&self, now: Instant) -> bool {
        now >= self.start && now < self.end
    }
}

#[derive(Debug, Default)]
struct BotStats {
    joined: bool,
    join_ms: Option<f64>,
    /// Control exchanges (capability or claim) retried after a refusal or a lapsed deadline.
    claim_retries: u64,
    commands: u64,
    swings: u64,
    acks_ms: Vec<f32>,
    superseded: u64,
    snapshots: u64,
    snapshot_bytes: u64,
    interarrival_ms: Vec<f32>,
    missed_publications: u64,
    /// Zone ticks the projections advanced over the seconds they spanned (served tick rate).
    served_ticks: u64,
    served_seconds: f64,
    errors: BTreeMap<String, u64>,
    churn_attempts: u64,
    churn_resumed: u64,
    resume_ms: Vec<f32>,
    redirects: u64,
    arrivals: u64,
    handoff_ms: Vec<f32>,
    lost_session: bool,
    logged_out: bool,
    final_zone: u32,
    final_progress: Option<(u8, u32, u32)>,
    /// What a crash-and-recover run took back from this bot (#1548): zone ticks its
    /// projections went backwards in one zone, and progression it was shown and then lost
    /// (levels, experience within a level, copper).
    rolled_back_ticks: u64,
    /// How far (cm) the bot's own character stood from where it last saw itself when its
    /// zone came back at an earlier tick: what a recovery moved it back (#1548).
    position_back_cm: i64,
    lost_progress: [u64; 3],
    /// Where the bot spawned and ended, and the closest it came to a living creature (cm).
    home: Option<[i32; 2]>,
    final_feet: [i32; 2],
    closest_creature: Option<i64>,
}

impl BotStats {
    fn error(&mut self, kind: &str, timeline: &Timeline) {
        *self.errors.entry(kind.to_owned()).or_default() += 1;
        timeline.error();
    }
}

struct Bot {
    character: String,
    appearance: u8,
    endpoint: Endpoint<Client>,
    connection: Option<Connection>,
    welcome: Option<Welcome>,
    /// Host origin and match of the current session, for its reconnect URL.
    origin: String,
    match_id: MatchId,
    zone: ZoneId,
    reassembler: SnapshotReassembler,
    decoder: SnapshotDecoder,
    sequence: u32,
    pending: VecDeque<(u32, Instant)>,
    last_snapshot: Option<Instant>,
    /// When the current connection last delivered a datagram.
    last_heard: Instant,
    last_tick: Option<u64>,
    feet: [i32; 2],
    /// Where the character first stood (its spawn): crowded bots fight nearest it.
    home: Option<[i32; 2]>,
    dead: bool,
    /// Living creatures in the last projection: feet XZ and reference.
    creatures: Vec<([i32; 2], EntityRef)>,
    last_swing: Option<Instant>,
    last_release: Option<Instant>,
    waypoint: Option<[i32; 2]>,
    waypoint_since: Instant,
    waypoint_best: i64,
    /// The next leg of the crowd walk (`WOLFRUN_ROUTE`).
    route_step: usize,
    progress: Option<(u8, u32, u32)>,
    /// The highest tick a projection showed in the current zone, across resumes.
    highest_tick: Option<(ZoneId, u64)>,
    /// Whether the current rollback's position jump was measured.
    back_measured: bool,
    rng: Rng,
    stats: BotStats,
}

type BotResult<T> = Result<T, String>;

fn class_for(index: usize) -> (PlayerClass, Sex) {
    let classes = [
        PlayerClass::Warden,
        PlayerClass::Ranger,
        PlayerClass::Cleric,
        PlayerClass::Druid,
    ];
    let sex = if index.is_multiple_of(2) {
        Sex::Male
    } else {
        Sex::Female
    };
    (classes[index % classes.len()], sex)
}

fn distance(a: [i32; 2], b: [i32; 2]) -> i64 {
    let [dx, dz] = [i64::from(b[0] - a[0]), i64::from(b[1] - a[1])];
    (dx * dx + dz * dz).isqrt()
}

fn exponential(rng: &mut Rng, per_minute: f64) -> Option<Duration> {
    (per_minute > 0.0).then(|| {
        let u = rng.unit().max(1e-9);
        Duration::from_secs_f64(-u.ln() * 60.0 / per_minute)
    })
}

impl Bot {
    async fn control(&self, payload: &[u8]) -> BotResult<game_server::ControlResponse> {
        let connection = self.connection.as_ref().ok_or("no connection")?;
        tokio::time::timeout(Duration::from_secs(10), async {
            let (mut send, mut receive) = connection
                .open_bi()
                .await
                .map_err(|error| error.to_string())?
                .await
                .map_err(|error| error.to_string())?;
            let request =
                game_server::encode_control_request(payload).map_err(|error| error.to_string())?;
            send.write_all(&request)
                .await
                .map_err(|error| error.to_string())?;
            send.finish().await.map_err(|error| error.to_string())?;
            let mut header = [0_u8; game_server::CONTROL_HEADER_BYTES];
            receive
                .read_exact(&mut header)
                .await
                .map_err(|error| error.to_string())?;
            let length = usize::from(u16::from_be_bytes([header[6], header[7]]));
            if length > game_server::MAX_CONTROL_PAYLOAD_BYTES {
                return Err("oversized control response".to_owned());
            }
            let mut frame = header.to_vec();
            frame.resize(header.len() + length, 0);
            receive
                .read_exact(&mut frame[header.len()..])
                .await
                .map_err(|error| error.to_string())?;
            game_server::decode_control_response(&frame).map_err(|error| error.to_string())
        })
        .await
        .map_err(|_| "control request timed out".to_owned())?
    }

    async fn open(&mut self, url: &str) -> BotResult<Welcome> {
        let connection = tokio::time::timeout(CONNECT_TIMEOUT, self.endpoint.connect(url))
            .await
            .map_err(|_| "connect timed out".to_owned())?
            .map_err(|error| format!("connect: {error}"))?;
        let mut stream = tokio::time::timeout(CONNECT_TIMEOUT, connection.accept_uni())
            .await
            .map_err(|_| "welcome timed out".to_owned())?
            .map_err(|error| format!("welcome: {error}"))?;
        let mut bytes = [0_u8; WELCOME_BYTES];
        stream
            .read_exact(&mut bytes)
            .await
            .map_err(|error| format!("welcome: {error}"))?;
        let welcome = game_server::decode_welcome(&bytes).map_err(|error| error.to_string())?;
        self.connection = Some(connection);
        self.last_heard = Instant::now();
        self.reassembler = SnapshotReassembler::new();
        Ok(welcome)
    }

    /// Connects to `url` (already relayed) and claims this bot's character there.
    async fn enter(&mut self, url: &str, zone: ZoneId) -> BotResult<()> {
        let welcome = self.open(url).await?;
        self.welcome = Some(welcome);
        self.decoder = SnapshotDecoder::new();
        self.zone = zone;
        let (origin, path) = url
            .strip_prefix("https://")
            .and_then(|rest| rest.split_once('/'))
            .ok_or("bad route")?;
        self.origin = format!("https://{origin}");
        let match_name = path.rsplit('/').next().ok_or("bad route")?;
        self.match_id = MatchId::new(match_name).map_err(|error| error.to_string())?;
        // A control exchange the host does not answer within its deadline is retried on a
        // new stream, as a player would retry, until the claim deadline; each retry counts.
        let deadline = Instant::now() + CLAIM_TIMEOUT;
        let capability = loop {
            match self.control(&[1, 0]).await {
                Ok(answer) => break answer,
                Err(error) if Instant::now() >= deadline => return Err(error),
                Err(_) => self.stats.claim_retries += 1,
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        };
        if !capability.accepted || capability.payload != [1, 1] {
            return Err("host offers no development character service".into());
        }
        let mut request = vec![1, 1, self.appearance];
        request.extend_from_slice(self.character.as_bytes());
        loop {
            let outcome = self.control(&request).await;
            match &outcome {
                Ok(answer) if answer.accepted && answer.payload == [1, 1] => return Ok(()),
                _ if Instant::now() >= deadline => {
                    return Err(match outcome {
                        Ok(answer) => format!(
                            "claim refused: {}",
                            String::from_utf8_lossy(&answer.payload)
                        ),
                        Err(error) => error,
                    });
                }
                _ => self.stats.claim_retries += 1,
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    }

    fn send(&mut self, command: ZoneCommand) -> BotResult<()> {
        let connection = self.connection.as_ref().ok_or("no connection")?;
        let sequence = self.sequence.checked_add(1).ok_or("sequence exhausted")?;
        let payload = mmorpg_protocol::encode_acknowledged_command(
            self.decoder.revisions(),
            &mmorpg_protocol::encode_command(command),
        );
        let frame =
            game_server::encode_command(sequence, &payload).map_err(|error| error.to_string())?;
        connection
            .send_datagram(frame)
            .map_err(|error| format!("send: {error}"))?;
        self.sequence = sequence;
        self.pending.push_back((sequence, Instant::now()));
        if self.pending.len() > 256 {
            self.pending.pop_front();
        }
        self.stats.commands += 1;
        Ok(())
    }

    /// The next projection or redirect notice of the current session.
    async fn receive(&mut self) -> BotResult<Received> {
        let connection = self.connection.as_ref().ok_or("no connection")?;
        loop {
            let datagram = tokio::time::timeout(SNAPSHOT_TIMEOUT, connection.receive_datagram())
                .await
                .map_err(|_| "snapshot timeout".to_owned())?
                .map_err(|error| format!("receive: {error}"))?;
            self.last_heard = Instant::now();
            let bytes = datagram.len() as u64;
            let Some(frame) = self
                .reassembler
                .accept(&datagram)
                .map_err(|error| format!("reassembly: {error}"))?
            else {
                self.stats.snapshot_bytes += bytes;
                continue;
            };
            self.stats.snapshot_bytes += bytes;
            if mmorpg_protocol::is_redirect_notice(&frame.payload) {
                let notice = mmorpg_protocol::decode_redirect_notice(&frame.payload)
                    .map_err(|error| error.to_string())?;
                return Ok(Received::Redirect(Box::new(notice)));
            }
            let snapshot = self
                .decoder
                .decode(&frame.payload)
                .map_err(|error| format!("decode: {error}"))?;
            if snapshot.viewer.class.is_none() {
                continue;
            }
            return Ok(Received::Snapshot(Box::new(snapshot)));
        }
    }

    fn observe(&mut self, snapshot: &ZoneSnapshot, window: &Window, timeline: &Timeline) {
        let now = Instant::now();
        let measuring = window.contains(now);
        let feet_before = self.feet;
        if let Some(previous) = self.last_snapshot
            && measuring
        {
            #[allow(clippy::cast_possible_truncation)]
            self.stats
                .interarrival_ms
                .push((now - previous).as_secs_f64() as f32 * 1_000.0);
        }
        if let Some(tick) = self.last_tick
            && measuring
            && snapshot.tick > tick
        {
            // Every committed tick is published (60 Hz).
            let gap = snapshot.tick - tick;
            self.stats.missed_publications += gap.saturating_sub(1);
            self.stats.served_ticks += gap;
            if let Some(previous) = self.last_snapshot {
                self.stats.served_seconds += (now - previous).as_secs_f64();
            }
        }
        self.last_snapshot = Some(now);
        self.last_tick = Some(snapshot.tick);
        if measuring {
            self.stats.snapshots += 1;
            timeline.snapshot();
        }
        while let Some(&(sequence, sent)) = self.pending.front() {
            if sequence > snapshot.acknowledged_sequence {
                break;
            }
            self.pending.pop_front();
            if sequence == snapshot.acknowledged_sequence {
                if measuring {
                    #[allow(clippy::cast_possible_truncation)]
                    self.stats
                        .acks_ms
                        .push((now - sent).as_secs_f64() as f32 * 1_000.0);
                    timeline.ack(now - sent);
                }
            } else if measuring {
                self.stats.superseded += 1;
            }
        }
        if let Some(own) = snapshot
            .entities
            .iter()
            .find(|entity| entity.kind == EntityKind::Player && entity.id == snapshot.viewer_id)
        {
            self.feet = [own.position[0], own.position[2]];
            self.home.get_or_insert(self.feet);
        }
        self.dead = snapshot.viewer.dead;
        self.creatures.clear();
        self.creatures.extend(
            snapshot
                .entities
                .iter()
                .filter(|entity| {
                    entity.kind == EntityKind::Creature
                        && entity.flags.hostile
                        && entity.health_percent > 0
                })
                .map(|entity: &EntitySnapshot| {
                    ([entity.position[0], entity.position[2]], entity.entity())
                }),
        );
        if let Some(closest) = self
            .creatures
            .iter()
            .map(|&(position, _)| distance(self.feet, position))
            .min()
        {
            let best = self.stats.closest_creature.get_or_insert(closest);
            *best = (*best).min(closest);
        }
        // A recovered zone resumes at an earlier tick and an earlier copy of the character
        // (ADR 0023's crash-loss policies): count what went backwards.
        match self.highest_tick {
            Some((zone, highest)) if zone == snapshot.zone_id && snapshot.tick <= highest => {
                let back = highest - snapshot.tick;
                self.stats.rolled_back_ticks = self.stats.rolled_back_ticks.max(back);
                // The first snapshot after the zone went back (a resume consumes none): how
                // far the character stood from where it last saw itself.
                if !self.back_measured {
                    self.back_measured = true;
                    let moved = distance(feet_before, self.feet);
                    self.stats.position_back_cm = self.stats.position_back_cm.max(moved);
                }
            }
            _ => {
                self.highest_tick = Some((snapshot.zone_id, snapshot.tick));
                self.back_measured = false;
            }
        }
        let shown = (
            snapshot.viewer.level,
            snapshot.viewer.experience,
            snapshot.viewer.copper,
        );
        if let Some((level, experience, copper)) = self.progress {
            let lost = &mut self.stats.lost_progress;
            lost[0] += u64::from(level.saturating_sub(shown.0));
            if shown.0 == level {
                lost[1] += u64::from(experience.saturating_sub(shown.1));
            }
            lost[2] += u64::from(copper.saturating_sub(shown.2));
        }
        self.progress = Some(shown);
    }

    fn pick_waypoint(&mut self, mix: Mix, sites: usize) -> Option<[i32; 2]> {
        let content = content_for_zone(self.zone);
        let spawns = content.creature_spawns();
        if spawns.is_empty() {
            return None;
        }
        let index = match mix {
            Mix::Crowd => {
                let home = self.home.unwrap_or(self.feet);
                let plaza = if distance(home, VALE_HUB) <= WAYPOINT_REACH {
                    WOLFRUN_ROUTE[WOLFRUN_ROUTE.len() - 1]
                } else {
                    home
                };
                let mut nearest: Vec<_> = (0..spawns.len()).collect();
                nearest.sort_by_key(|&index| distance(plaza, spawns[index].position));
                let choice = usize::try_from(self.rng.next_u64() % sites.max(1) as u64).ok()?;
                nearest[choice.min(nearest.len() - 1)]
            }
            _ => usize::try_from(self.rng.next_u64() % spawns.len() as u64).ok()?,
        };
        Some(spawns[index].position)
    }

    /// Where a crowd bot from the Greyhaven hub walks next on [`WOLFRUN_ROUTE`], or None once
    /// it is through (or it did not start at the hub). The legs are axis-aligned and narrow
    /// (a bank crossing, a cliff ledge), so the bot walks along a leg's axis while it is pulled
    /// back onto the leg's line, instead of heading straight for the leg's end.
    fn route_aim(&mut self, now: Instant) -> Option<[i32; 2]> {
        if distance(self.home?, VALE_HUB) > WAYPOINT_REACH {
            return None;
        }
        loop {
            let end = *WOLFRUN_ROUTE.get(self.route_step)?;
            let start = self
                .route_step
                .checked_sub(1)
                .map_or(VALE_HUB, |previous| WOLFRUN_ROUTE[previous]);
            let axis = usize::from((end[0] - start[0]).abs() < (end[1] - start[1]).abs());
            let remaining = end[axis] - self.feet[axis];
            let passed = remaining.signum() != (end[axis] - start[axis]).signum();
            if passed || remaining.abs() <= 50 {
                self.route_step += 1;
                self.waypoint_since = now;
                self.waypoint_best = i64::MAX;
                continue;
            }
            // Give a blocked leg up after a while rather than pushing at a wall all run.
            if i64::from(remaining.abs()) + 100 < self.waypoint_best {
                self.waypoint_best = i64::from(remaining.abs());
                self.waypoint_since = now;
            } else if now - self.waypoint_since > STUCK_AFTER {
                self.route_step += 1;
                self.waypoint_since = now;
                self.waypoint_best = i64::MAX;
                continue;
            }
            let mut aim = end;
            aim[axis] = self.feet[axis] + remaining.signum() * remaining.abs().min(400);
            return Some(aim);
        }
    }

    /// One command of the bot's behaviour.
    fn act(&mut self, mix: Mix, sites: usize) -> BotResult<()> {
        let now = Instant::now();
        if self.dead {
            if self
                .last_release
                .is_none_or(|last| now - last > Duration::from_secs(2))
            {
                self.last_release = Some(now);
                return self.send(ZoneCommand::ReleaseSpirit);
            }
            return Ok(());
        }
        if mix == Mix::Seam {
            let content = content_for_zone(self.zone);
            let seam = content
                .handoff_corridors()
                .first()
                .ok_or("zone has no seam")?;
            let crossing = [
                (seam.crossing.min[0] + seam.crossing.max[0]) / 2,
                self.feet[1].clamp(seam.crossing.min[1] + 200, seam.crossing.max[1] - 200),
            ];
            let facing = trig::yaw_from_vector(crossing[0] - self.feet[0], 0).unwrap_or(0);
            return self.send(ZoneCommand::Move {
                forward: 1,
                strafe: 0,
                facing,
            });
        }
        let nearest = self
            .creatures
            .iter()
            .map(|&(position, entity)| (distance(self.feet, position), position, entity))
            .min_by_key(|&(range, _, entity)| (range, entity));
        if let Some((range, position, _)) = nearest
            && range <= FIGHT_RADIUS
        {
            let facing =
                trig::yaw_from_vector(position[0] - self.feet[0], position[1] - self.feet[1])
                    .unwrap_or(0);
            if range <= SWING_REACH {
                if self
                    .last_swing
                    .is_none_or(|last| now - last >= SWING_INTERVAL)
                {
                    self.last_swing = Some(now);
                    self.stats.swings += 1;
                    for command in (mmorpg_core::FightAim {
                        yaw: facing,
                        pitch: 0,
                    })
                    .basic_attack()
                    {
                        self.send(command)?;
                    }
                    return Ok(());
                }
                return self.send(ZoneCommand::Move {
                    forward: 0,
                    strafe: 0,
                    facing,
                });
            }
            return self.send(ZoneCommand::Move {
                forward: 1,
                strafe: 0,
                facing,
            });
        }
        if mix == Mix::Crowd
            && let Some(aim) = self.route_aim(now)
        {
            let facing =
                trig::yaw_from_vector(aim[0] - self.feet[0], aim[1] - self.feet[1]).unwrap_or(0);
            return self.send(ZoneCommand::Move {
                forward: 1,
                strafe: 0,
                facing,
            });
        }
        let reached = self
            .waypoint
            .is_some_and(|point| distance(self.feet, point) <= WAYPOINT_REACH);
        let stuck = now - self.waypoint_since > STUCK_AFTER;
        if self.waypoint.is_none() || reached || stuck {
            self.waypoint = self.pick_waypoint(mix, sites);
            self.waypoint_since = now;
            self.waypoint_best = i64::MAX;
        }
        let Some(point) = self.waypoint else {
            return self.send(ZoneCommand::Move {
                forward: 0,
                strafe: 0,
                facing: 0,
            });
        };
        let range = distance(self.feet, point);
        if range + 100 < self.waypoint_best {
            self.waypoint_best = range;
            self.waypoint_since = now;
        }
        let facing =
            trig::yaw_from_vector(point[0] - self.feet[0], point[1] - self.feet[1]).unwrap_or(0);
        self.send(ZoneCommand::Move {
            forward: 1,
            strafe: 0,
            facing,
        })
    }

    /// Drops the transport and resumes the same session with its reconnect token.
    async fn resume(&mut self) -> BotResult<Duration> {
        let started = Instant::now();
        let welcome = self.welcome.ok_or("no session to resume")?;
        if let Some(connection) = self.connection.take() {
            connection.close(VarInt::from_u32(0), b"load churn");
        }
        tokio::time::sleep(RECONNECT_SETTLE).await;
        let path = BrowserRoutePrefix::new("/game")
            .map_err(|error| error.to_string())?
            .reconnect_path(&self.match_id, ReconnectToken(welcome.reconnect_token));
        // The origin is already the relay's.
        let url = format!("{}{path}", self.origin);
        let resumed = self.open(&url).await?;
        if resumed.player_id != welcome.player_id
            || resumed.connection_epoch <= welcome.connection_epoch
        {
            return Err("host resumed another player or epoch".into());
        }
        self.welcome = Some(resumed);
        self.send(ZoneCommand::Move {
            forward: 0,
            strafe: 0,
            facing: 0,
        })?;
        let stopped = self.sequence;
        let deadline = Instant::now() + CONNECT_TIMEOUT;
        loop {
            if Instant::now() >= deadline {
                return Err("resume never acknowledged".into());
            }
            if let Received::Snapshot(snapshot) = self.receive().await?
                && snapshot.acknowledged_sequence >= stopped
            {
                self.last_snapshot = None;
                self.last_tick = None;
                return Ok(started.elapsed());
            }
        }
    }

    /// Follows a redirect notice to the destination host and claims the character there.
    async fn follow(&mut self, notice: &RedirectNotice, routes: &Routes) -> BotResult<Duration> {
        let started = Instant::now();
        if let Some(connection) = self.connection.take() {
            connection.close(VarInt::from_u32(0), b"followed redirect");
        }
        let url = routes.relayed(&notice.route)?;
        tokio::time::timeout(FOLLOW_TIMEOUT, async {
            loop {
                match self.enter(&url, notice.destination).await {
                    Ok(()) => break Ok::<(), String>(()),
                    Err(error) if started.elapsed() < FOLLOW_TIMEOUT => {
                        let _ = error;
                        tokio::time::sleep(RECONNECT_SETTLE).await;
                    }
                    Err(error) => break Err(error),
                }
            }
        })
        .await
        .map_err(|_| "destination did not take the character".to_owned())??;
        loop {
            if let Received::Snapshot(snapshot) = self.receive().await?
                && snapshot.zone_id == notice.destination
            {
                self.last_snapshot = None;
                self.last_tick = None;
                self.pending.clear();
                return Ok(started.elapsed());
            }
        }
    }
}

enum Received {
    Snapshot(Box<ZoneSnapshot>),
    Redirect(Box<RedirectNotice>),
}

struct Shared {
    config: Config,
    routes: Routes,
    window: Window,
    stop: Instant,
    timeline: Timeline,
}

async fn run_bot(index: usize, shared: Arc<Shared>, certificate: Certificate) -> BotStats {
    let config = &shared.config;
    let (zone, url) = config.zones[index % config.zones.len()].clone();
    let (class, sex) = class_for(index);
    let choice = mmorpg_core::ClassChoice { class, sex };
    let endpoint = match Endpoint::client(
        ClientConfig::builder()
            .with_bind_default()
            .with_server_certificate_hashes([certificate.hash()])
            .keep_alive_interval(Some(Duration::from_secs(1)))
            .build(),
    ) {
        Ok(endpoint) => endpoint,
        Err(error) => {
            let mut stats = BotStats::default();
            stats.error(&format!("endpoint: {error}"), &shared.timeline);
            return stats;
        }
    };
    let mut bot = Bot {
        character: format!("{}-{index:04}", config.prefix),
        appearance: choice.appearance() as u8,
        endpoint,
        connection: None,
        welcome: None,
        origin: String::new(),
        match_id: MatchId::new("zone-1").expect("valid match id"),
        zone,
        reassembler: SnapshotReassembler::new(),
        decoder: SnapshotDecoder::new(),
        sequence: 0,
        pending: VecDeque::new(),
        last_snapshot: None,
        last_heard: Instant::now(),
        last_tick: None,
        feet: [0, 0],
        home: None,
        dead: false,
        creatures: Vec::new(),
        last_swing: None,
        last_release: None,
        waypoint: None,
        waypoint_since: Instant::now(),
        waypoint_best: i64::MAX,
        route_step: 0,
        progress: None,
        highest_tick: None,
        back_measured: false,
        rng: Rng(config.seed ^ (index as u64).wrapping_mul(0x9E37_79B9)),
        stats: BotStats::default(),
    };
    let joined = Instant::now();
    let relayed = match shared.routes.relayed(&url) {
        Ok(url) => url,
        Err(error) => {
            bot.stats.error(&error, &shared.timeline);
            return bot.stats;
        }
    };
    if let Err(error) = bot.enter(&relayed, zone).await {
        bot.stats.error(&format!("join: {error}"), &shared.timeline);
        return bot.stats;
    }
    // Joined once the first claimed projection arrives.
    match bot.receive().await {
        Ok(Received::Snapshot(snapshot)) => {
            bot.observe(&snapshot, &shared.window, &shared.timeline);
            bot.stats.joined = true;
            bot.stats.join_ms = Some(joined.elapsed().as_secs_f64() * 1_000.0);
        }
        Ok(Received::Redirect(_)) => {
            bot.stats.error("join: redirected", &shared.timeline);
            return bot.stats;
        }
        Err(error) => {
            bot.stats.error(&format!("join: {error}"), &shared.timeline);
            return bot.stats;
        }
    }
    let period = Duration::from_secs_f64(1.0 / config.command_hz);
    let mut commands = tokio::time::interval(period);
    commands.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut next_churn =
        exponential(&mut bot.rng, config.churn_per_minute).map(|delay| Instant::now() + delay);
    let mut resumed_once = false;
    loop {
        let now = Instant::now();
        if now >= shared.stop {
            break;
        }
        if next_churn.is_some_and(|due| now >= due) {
            next_churn = exponential(&mut bot.rng, config.churn_per_minute)
                .map(|delay| Instant::now() + delay);
            let measuring = shared.window.contains(now);
            if measuring {
                bot.stats.churn_attempts += 1;
            }
            match bot.resume().await {
                Ok(took) if measuring => {
                    bot.stats.churn_resumed += 1;
                    #[allow(clippy::cast_possible_truncation)]
                    bot.stats
                        .resume_ms
                        .push(took.as_secs_f64() as f32 * 1_000.0);
                }
                Ok(_) => {}
                Err(error) => {
                    bot.stats
                        .error(&format!("churn resume: {error}"), &shared.timeline);
                    bot.stats.lost_session = true;
                    return bot.stats;
                }
            }
            continue;
        }
        // The command tick cancels `receive` every period, so its own timeout never runs out:
        // a host that went silent (crashed) is noticed here.
        let event = if bot.last_heard.elapsed() > SNAPSHOT_TIMEOUT {
            bot.last_heard = Instant::now();
            Some(Err("snapshot timeout".to_owned()))
        } else {
            tokio::select! {
                received = bot.receive() => Some(received),
                _ = commands.tick() => None,
            }
        };
        match event {
            None => {
                if let Err(error) = bot.act(config.mix, config.sites) {
                    bot.stats.error(&format!("act: {error}"), &shared.timeline);
                }
            }
            Some(Ok(Received::Snapshot(snapshot))) => {
                bot.observe(&snapshot, &shared.window, &shared.timeline);
            }
            Some(Ok(Received::Redirect(notice))) => {
                let measuring = shared.window.contains(Instant::now());
                if measuring {
                    bot.stats.redirects += 1;
                }
                match bot.follow(&notice, &shared.routes).await {
                    Ok(took) => {
                        if measuring {
                            bot.stats.arrivals += 1;
                            #[allow(clippy::cast_possible_truncation)]
                            bot.stats
                                .handoff_ms
                                .push(took.as_secs_f64() as f32 * 1_000.0);
                        }
                    }
                    Err(error) => {
                        bot.stats
                            .error(&format!("follow: {error}"), &shared.timeline);
                        bot.stats.lost_session = true;
                        return bot.stats;
                    }
                }
            }
            Some(Err(error)) => {
                let kind = if error.starts_with("snapshot timeout") {
                    "snapshot timeout".to_owned()
                } else {
                    error.clone()
                };
                bot.stats.error(&kind, &shared.timeline);
                // One bounded resume, as the native client does; a second loss ends the bot.
                if resumed_once {
                    bot.stats.lost_session = true;
                    return bot.stats;
                }
                resumed_once = true;
                // A crashed host is back after retirement and recovery (seconds): keep
                // resuming with the same token until it answers or the deadline passes.
                let deadline = Instant::now() + RECOVERY_RESUME_TIMEOUT;
                loop {
                    match bot.resume().await {
                        Ok(_) => break,
                        Err(error) if Instant::now() >= deadline => {
                            bot.stats
                                .error(&format!("recovery resume: {error}"), &shared.timeline);
                            bot.stats.lost_session = true;
                            return bot.stats;
                        }
                        Err(_) => tokio::time::sleep(Duration::from_secs(2)).await,
                    }
                }
            }
        }
    }
    // Stop, let the last swings and rewards settle, then log out: the profile committed on
    // logout must equal the progression the bot was last shown.
    let _ = bot.send(ZoneCommand::Move {
        forward: 0,
        strafe: 0,
        facing: 0,
    });
    let settle = Instant::now();
    let mut stable_since = Instant::now();
    let mut seen = bot.progress;
    // Logouts leave at the join rate, so a high `--join-rate` makes a simultaneous wave of
    // joins and logouts. Each waits for its commit; since #1449 a zone's logouts wait for
    // the same group commit at once instead of one by one (#1359).
    #[allow(clippy::cast_precision_loss)]
    let slot = shared.stop + Duration::from_secs_f64(index as f64 / config.join_rate);
    while (settle.elapsed() < Duration::from_secs(10)
        && stable_since.elapsed() < Duration::from_secs(2))
        || Instant::now() < slot
    {
        match tokio::time::timeout(Duration::from_millis(500), bot.receive()).await {
            Ok(Ok(Received::Snapshot(snapshot))) => {
                bot.observe(&snapshot, &shared.window, &shared.timeline);
                if bot.progress != seen {
                    seen = bot.progress;
                    stable_since = Instant::now();
                }
            }
            Ok(Ok(Received::Redirect(_))) => break,
            Ok(Err(_)) => break,
            Err(_) => {}
        }
    }
    bot.stats.final_progress = bot.progress;
    bot.stats.final_zone = bot.zone.get();
    bot.stats.home = bot.home;
    bot.stats.final_feet = bot.feet;
    match bot.control(&[1, 2]).await {
        Ok(answer) if answer.accepted => bot.stats.logged_out = true,
        Ok(_) => bot.stats.error("logout refused", &shared.timeline),
        Err(error) => bot
            .stats
            .error(&format!("logout: {error}"), &shared.timeline),
    }
    if let Some(connection) = bot.connection.take() {
        connection.close(VarInt::from_u32(0), b"load run over");
    }
    bot.stats
}

/// Nearest-rank percentiles of `samples` (milliseconds).
fn distribution(samples: &mut [f32]) -> Value {
    if samples.is_empty() {
        return json!({"count": 0});
    }
    samples.sort_by(f32::total_cmp);
    let last = samples.len() - 1;
    let rank = |p: f64| {
        #[allow(
            clippy::cast_precision_loss,
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss
        )]
        let index = ((p / 100.0) * last as f64).round() as usize;
        f64::from(samples[index.min(last)])
    };
    let mean = samples.iter().map(|&value| f64::from(value)).sum::<f64>() / samples.len() as f64;
    json!({
        "count": samples.len(),
        "mean": round(mean),
        "p50": round(rank(50.0)),
        "p95": round(rank(95.0)),
        "p99": round(rank(99.0)),
        "max": round(f64::from(samples[last])),
    })
}

fn round(value: f64) -> f64 {
    (value * 1_000.0).round() / 1_000.0
}

async fn run(config: Config) -> Result<Value, String> {
    let certificate = Certificate::load_pemfile(&config.cert)
        .await
        .map_err(|error| format!("{}: {error}", config.cert.display()))?;
    let impairment = Impairment {
        delay: Duration::from_millis(config.delay_ms),
        loss: config.loss,
    };
    // One relay per host: every route a bot may follow, including redirects between them.
    let mut relays = HashMap::new();
    let mut relay_counters = Vec::new();
    for (index, (_, url)) in config.zones.iter().enumerate() {
        let host = authority(url)?;
        if relays.contains_key(&host) {
            continue;
        }
        let upstream: SocketAddr = host
            .parse()
            .map_err(|_| format!("{host}: the load relay needs an ip:port host"))?;
        let relay = relay::start(upstream, impairment, config.seed ^ index as u64)
            .await
            .map_err(|error| format!("relay: {error}"))?;
        relays.insert(host, relay.address.to_string());
        relay_counters.push(relay.counters);
    }
    let started = Instant::now();
    let join_span = Duration::from_secs_f64(config.players as f64 / config.join_rate);
    let window_start = started + join_span + Duration::from_secs_f64(config.warmup);
    let window = Window {
        start: window_start,
        end: window_start + Duration::from_secs_f64(config.seconds),
    };
    let total = join_span.as_secs_f64() + config.warmup + config.seconds + 30.0;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let shared = Arc::new(Shared {
        config: config.clone(),
        routes: Routes { relays },
        window,
        stop: window.end,
        timeline: Timeline::new(total.ceil() as usize),
    });
    let mut tasks = Vec::new();
    for index in 0..config.players {
        let due = started + Duration::from_secs_f64(index as f64 / config.join_rate);
        let shared = Arc::clone(&shared);
        let certificate = certificate.clone();
        tasks.push(tokio::spawn(async move {
            tokio::time::sleep_until(due.into()).await;
            run_bot(index, shared, certificate).await
        }));
    }
    // Bandwidth over the measurement window only.
    let counters = relay_counters.clone();
    let bandwidth = tokio::spawn(async move {
        tokio::time::sleep_until(window.start.into()).await;
        let read = |counters: &[Arc<relay::Counters>]| {
            counters.iter().fold([0_u64; 5], |mut sums, counter| {
                sums[0] += counter.up_bytes.load(Ordering::Relaxed);
                sums[1] += counter.up_datagrams.load(Ordering::Relaxed);
                sums[2] += counter.down_bytes.load(Ordering::Relaxed);
                sums[3] += counter.down_datagrams.load(Ordering::Relaxed);
                sums[4] += counter.dropped.load(Ordering::Relaxed);
                sums
            })
        };
        let before = read(&counters);
        tokio::time::sleep_until(window.end.into()).await;
        let after = read(&counters);
        [
            after[0] - before[0],
            after[1] - before[1],
            after[2] - before[2],
            after[3] - before[3],
            after[4] - before[4],
        ]
    });
    // How late this generator's own timers fire over the window: a saturated load generator
    // delays its bots' commands and receipts, which would otherwise read as host latency.
    let probe = tokio::spawn(async move {
        tokio::time::sleep_until(window.start.into()).await;
        let mut lags = Vec::new();
        while Instant::now() < window.end {
            let due = Instant::now() + SCHEDULER_PROBE;
            tokio::time::sleep_until(due.into()).await;
            #[allow(clippy::cast_possible_truncation)]
            lags.push(due.elapsed().as_secs_f64() as f32 * 1_000.0);
        }
        lags
    });
    let mut bots = Vec::new();
    for task in tasks {
        bots.push(task.await.map_err(|error| error.to_string())?);
    }
    let bandwidth = bandwidth.await.map_err(|error| error.to_string())?;
    let mut lags = probe.await.map_err(|error| error.to_string())?;
    let mut report = summarize(&config, &shared, &mut bots, bandwidth);
    report["generator"] = json!({
        "threads": config.threads,
        "schedulerProbeMs": SCHEDULER_PROBE.as_millis(),
        "schedulerLagMs": distribution(&mut lags),
    });
    Ok(report)
}

fn summarize(
    config: &Config,
    shared: &Shared,
    bots: &mut [BotStats],
    bandwidth: [u64; 5],
) -> Value {
    let joined = bots.iter().filter(|bot| bot.joined).count();
    let mut join_ms: Vec<f32> = bots
        .iter()
        .filter_map(|bot| bot.join_ms)
        .map(|value| value as f32)
        .collect();
    let mut acks: Vec<f32> = bots.iter().flat_map(|bot| bot.acks_ms.clone()).collect();
    let mut gaps: Vec<f32> = bots
        .iter()
        .flat_map(|bot| bot.interarrival_ms.clone())
        .collect();
    let mut resumes: Vec<f32> = bots.iter().flat_map(|bot| bot.resume_ms.clone()).collect();
    let mut handoffs: Vec<f32> = bots.iter().flat_map(|bot| bot.handoff_ms.clone()).collect();
    let mut errors = BTreeMap::<String, u64>::new();
    for bot in bots.iter() {
        for (kind, count) in &bot.errors {
            *errors.entry(kind.clone()).or_default() += count;
        }
    }
    let sum = |field: fn(&BotStats) -> u64| bots.iter().map(field).sum::<u64>();
    let seconds = config.seconds;
    #[allow(clippy::cast_precision_loss)]
    let per_player = |bytes: u64| {
        if joined == 0 {
            0.0
        } else {
            round(bytes as f64 * 8.0 / 1_000.0 / seconds / joined as f64)
        }
    };
    let progression: Vec<Value> = bots
        .iter()
        .enumerate()
        .filter(|(_, bot)| bot.joined)
        .map(|(index, bot)| {
            json!({
                "character": format!("{}-{index:04}", config.prefix),
                "zone": bot.final_zone,
                "loggedOut": bot.logged_out,
                "lostSession": bot.lost_session,
                "level": bot.final_progress.map(|p| p.0),
                "experience": bot.final_progress.map(|p| p.1),
                "copper": bot.final_progress.map(|p| p.2),
                "home": bot.home,
                "feet": bot.final_feet,
                "closestCreatureCm": bot.closest_creature,
            })
        })
        .collect();
    let served_seconds: f64 = bots.iter().map(|bot| bot.served_seconds).sum();
    #[allow(clippy::cast_precision_loss)]
    let served_hz = if served_seconds > 0.0 {
        round(sum(|bot| bot.served_ticks) as f64 / served_seconds)
    } else {
        0.0
    };
    #[allow(clippy::cast_precision_loss)]
    let snapshot_hz = if joined == 0 {
        0.0
    } else {
        round(sum(|bot| bot.snapshots) as f64 / seconds / joined as f64)
    };
    json!({
        "schema": SCHEMA,
        "config": {
            "zones": config.zones.iter().map(|(zone, url)| json!({"zone": zone.get(), "url": url})).collect::<Vec<_>>(),
            "players": config.players,
            "mix": format!("{:?}", config.mix).to_lowercase(),
            "seconds": config.seconds,
            "warmupSeconds": config.warmup,
            "joinRate": config.join_rate,
            "commandHz": config.command_hz,
            "delayMs": config.delay_ms,
            "loss": config.loss,
            "churnPerMinute": config.churn_per_minute,
            "sites": config.sites,
            "prefix": config.prefix,
            "seed": config.seed,
            "threads": config.threads,
        },
        "joined": joined,
        "joinMs": distribution(&mut join_ms),
        "claimRetries": sum(|bot| bot.claim_retries),
        "lostSessions": bots.iter().filter(|bot| bot.lost_session).count(),
        "loggedOut": bots.iter().filter(|bot| bot.logged_out).count(),
        "commands": sum(|bot| bot.commands),
        "swings": sum(|bot| bot.swings),
        "commandAckMs": distribution(&mut acks),
        "supersededCommands": sum(|bot| bot.superseded),
        "snapshots": {
            "received": sum(|bot| bot.snapshots),
            "perPlayerHz": snapshot_hz,
            "missedPublications": sum(|bot| bot.missed_publications),
            "servedTickHz": served_hz,
            "interarrivalMs": distribution(&mut gaps),
            "payloadBytes": sum(|bot| bot.snapshot_bytes),
        },
        "udp": {
            "upBytes": bandwidth[0],
            "upDatagrams": bandwidth[1],
            "downBytes": bandwidth[2],
            "downDatagrams": bandwidth[3],
            "droppedByRelay": bandwidth[4],
            "perPlayerUpKbps": per_player(bandwidth[0]),
            "perPlayerDownKbps": per_player(bandwidth[2]),
        },
        "churn": {
            "attempts": sum(|bot| bot.churn_attempts),
            "resumed": sum(|bot| bot.churn_resumed),
            "resumeMs": distribution(&mut resumes),
        },
        "travel": {
            "redirects": sum(|bot| bot.redirects),
            "arrivals": sum(|bot| bot.arrivals),
            "handoffMs": distribution(&mut handoffs),
        },
        "rollback": {
            "bots": bots.iter().filter(|bot| bot.rolled_back_ticks > 0).count(),
            "ticksMax": bots.iter().map(|bot| bot.rolled_back_ticks).max().unwrap_or(0),
            "positionBackCmMax": bots.iter().map(|bot| bot.position_back_cm).max().unwrap_or(0),
            "positionBackCmMean": if bots.is_empty() { 0 } else { bots.iter().map(|bot| bot.position_back_cm).sum::<i64>() / i64::try_from(bots.len()).unwrap_or(1) },
            "botsLosingProgress": bots.iter().filter(|bot| bot.lost_progress.iter().any(|&lost| lost > 0)).count(),
            "levelsLost": sum(|bot| bot.lost_progress[0]),
            "experienceLost": sum(|bot| bot.lost_progress[1]),
            "copperLost": sum(|bot| bot.lost_progress[2]),
        },
        "errors": errors,
        "timeline": shared.timeline.report(),
        "progression": progression,
    })
}
