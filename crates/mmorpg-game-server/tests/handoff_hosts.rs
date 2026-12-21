#![cfg(feature = "postgres")]
//! Two real zone-host processes hand characters to each other (#145 part 3b):
//! Seam Test West (901) and East (902) share one PostgreSQL database for the
//! zone grants, journals, characters and handoff records, and talk over the
//! trusted-LAN transfer link. A walker crosses the seam West → East and a
//! traveller teleports East → West by waystone; each session receives a
//! redirect notice, reconnects to the destination's route and continues
//! there, with the character's lease held by the destination zone.
//!
//! The hosts are durable (#1139): each crash test kills one host at a transfer
//! phase (`MMORPG_CRASH_AT`), restarts it under its host ID from its journal and
//! checkpoints, and checks that the character ends up live in exactly one zone.
//!
//! Needs `MMORPG_CHARACTERS_POSTGRES_URL` (a login that may create databases);
//! each test runs in a database of its own. Without it the tests do nothing.
mod support;

use std::{
    path::PathBuf,
    process::{Child, Command},
    time::Duration,
};

use game_server::{SnapshotReassembler, WELCOME_BYTES};
use mmorpg_characters::{CharacterStore, LeaseHolder, PostgresEntries};
use mmorpg_core::{
    CharacterId, CharacterLocation, CharacterRecord, ClassChoice, PLAYER_HALF_EXTENTS_UNITS,
    PlayerClass, Sex, WaystoneSet, ZoneCommand, ZoneId, ZoneSimulation, waystone,
};
use mmorpg_greyhaven::{SEAM_TEST_EAST, SEAM_TEST_WEST, seam_test};
use mmorpg_protocol::{
    RedirectNotice, decode_redirect_notice, decode_snapshot, is_redirect_notice,
};
use wtransport::{ClientConfig, Connection, Endpoint, Identity};

struct Directory(PathBuf);
impl Drop for Directory {
    fn drop(&mut self) {
        if std::thread::panicking() {
            eprintln!("handoff host logs: {}", self.0.display());
            return;
        }
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Process(Child);
impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

const CLASS: ClassChoice = ClassChoice {
    class: PlayerClass::Warden,
    sex: Sex::Female,
};

fn udp_port() -> u16 {
    std::net::UdpSocket::bind(("127.0.0.1", 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

fn tcp_port() -> u16 {
    std::net::TcpListener::bind(("127.0.0.1", 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

fn session_route(port: u16, zone: ZoneId) -> String {
    format!("https://127.0.0.1:{port}/game/matches/zone-{}", zone.get())
}

/// A Seam Test warden placed at `position` in `zone`, with `waystones`.
fn record(
    id: &CharacterId,
    zone: ZoneId,
    position: [i32; 2],
    waystones: WaystoneSet,
) -> CharacterRecord {
    let mut simulation =
        ZoneSimulation::with_content(zone, mmorpg_greyhaven::content_for_zone(zone)).unwrap();
    simulation.create_character(1, CLASS).unwrap();
    let mut record = simulation.capture_character(1, id.clone()).unwrap();
    record.location = CharacterLocation {
        zone_id: zone,
        position: [position[0], PLAYER_HALF_EXTENTS_UNITS[1], position[1]],
        facing: 0,
    };
    record.waystones = waystones;
    record
}

async fn seed(url: &str, records: Vec<CharacterRecord>) {
    let url = url.to_owned();
    tokio::task::spawn_blocking(move || {
        let mut client = postgres::Client::connect(&url, postgres::NoTls).unwrap();
        mmorpg_control_plane::postgres::migrate(&mut client).unwrap();
        mmorpg_characters::postgres::migrate(&mut client).unwrap();
        let mut store =
            CharacterStore::new(PostgresEntries::connect(&url, Duration::from_secs(5)).unwrap());
        for record in records {
            let lease = store
                .acquire(
                    &record.character_id,
                    LeaseHolder {
                        zone_id: record.location.zone_id,
                        zone_epoch: 0,
                    },
                )
                .unwrap()
                .lease;
            store.release(&lease, Some(&record)).unwrap();
        }
    })
    .await
    .unwrap();
}

async fn holder(url: &str, id: &CharacterId) -> Option<LeaseHolder> {
    let url = url.to_owned();
    let id = id.clone();
    tokio::task::spawn_blocking(move || {
        CharacterStore::new(PostgresEntries::connect(&url, Duration::from_secs(5)).unwrap())
            .committed(&id)
            .unwrap()
            .unwrap()
            .leased_by
    })
    .await
    .unwrap()
}

async fn control(connection: &Connection, payload: &[u8]) -> game_server::ControlResponse {
    tokio::time::timeout(Duration::from_secs(10), async {
        let (mut send, mut receive) = connection.open_bi().await.unwrap().await.unwrap();
        send.write_all(&game_server::encode_control_request(payload).unwrap())
            .await
            .unwrap();
        send.finish().await.unwrap();
        let mut header = [0; game_server::CONTROL_HEADER_BYTES];
        receive.read_exact(&mut header).await.unwrap();
        let length = usize::from(u16::from_be_bytes([header[6], header[7]]));
        let mut frame = header.to_vec();
        frame.resize(header.len() + length, 0);
        receive
            .read_exact(&mut frame[header.len()..])
            .await
            .unwrap();
        game_server::decode_control_response(&frame).unwrap()
    })
    .await
    .unwrap()
}

/// Connects to `route` once its host serves it, as a new session.
async fn connect(
    endpoint: &Endpoint<wtransport::endpoint::endpoint_side::Client>,
    route: &str,
) -> Connection {
    let connection = tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            if let Ok(connection) = endpoint.connect(route).await {
                return connection;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .unwrap();
    let mut stream = connection.accept_uni().await.unwrap();
    let mut welcome = [0; WELCOME_BYTES];
    stream.read_exact(&mut welcome).await.unwrap();
    game_server::decode_welcome(&welcome).unwrap();
    assert!(control(&connection, &[1, 0]).await.accepted);
    connection
}

fn claim_request(id: &CharacterId) -> Vec<u8> {
    let mut claim = vec![1, 1, u8::try_from(CLASS.appearance()).unwrap()];
    claim.extend_from_slice(id.as_str().as_bytes());
    claim
}

/// Connects to `route` once its host serves it, and claims `id`; a claim
/// waiting for the cutover is retried.
async fn join(
    endpoint: &Endpoint<wtransport::endpoint::endpoint_side::Client>,
    route: &str,
    id: &CharacterId,
) -> Connection {
    let connection = connect(endpoint, route).await;
    let claim = claim_request(id);
    for _ in 0..50 {
        let reply = control(&connection, &claim).await;
        if reply.accepted {
            return connection;
        }
        eprintln!(
            "claim at {route}: {}",
            String::from_utf8_lossy(&reply.payload)
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("claim of {} at {route} never succeeded", id.as_str());
}

enum Frame {
    Projection(Box<mmorpg_core::ZoneSnapshot>),
    Redirect(RedirectNotice),
}

async fn next_frame(connection: &Connection, reassembler: &mut SnapshotReassembler) -> Frame {
    loop {
        let datagram = connection.receive_datagram().await.unwrap();
        if let Some(frame) = reassembler.accept(&datagram).unwrap() {
            return if is_redirect_notice(&frame.payload) {
                Frame::Redirect(decode_redirect_notice(&frame.payload).unwrap())
            } else {
                Frame::Projection(Box::new(decode_snapshot(&frame.payload).unwrap()))
            };
        }
    }
}

/// Waits for the session's redirect notice, sending `command` meanwhile.
async fn redirected(connection: &Connection, command: Option<ZoneCommand>) -> RedirectNotice {
    let mut reassembler = SnapshotReassembler::new();
    tokio::time::timeout(Duration::from_secs(20), async {
        let mut sequence = 0_u32;
        loop {
            if let Some(command) = command {
                sequence += 1;
                let payload = mmorpg_protocol::encode_command(command);
                let _ = connection
                    .send_datagram(game_server::encode_command(sequence, &payload).unwrap());
            }
            if let Frame::Redirect(notice) = next_frame(connection, &mut reassembler).await {
                return notice;
            }
        }
    })
    .await
    .expect("the session was redirected")
}

/// Waits for the session's own unit in `zone` and returns its position.
async fn arrived(connection: &Connection, zone: ZoneId) -> [i32; 3] {
    let mut reassembler = SnapshotReassembler::new();
    tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            if let Frame::Projection(snapshot) = next_frame(connection, &mut reassembler).await
                && snapshot.zone_id == zone
                && snapshot.viewer.class == Some(CLASS)
            {
                return snapshot.entities[0].position;
            }
        }
    })
    .await
    .expect("the character went live at the destination")
}

/// Whether the session stays live in `zone` for `period` without a redirect.
async fn stays(connection: &Connection, zone: ZoneId, period: Duration) {
    let mut reassembler = SnapshotReassembler::new();
    let watched = tokio::time::timeout(period, async {
        loop {
            match next_frame(connection, &mut reassembler).await {
                Frame::Projection(snapshot) => assert_eq!(snapshot.zone_id, zone),
                Frame::Redirect(notice) => panic!("redirected to {notice:?}"),
            }
        }
    })
    .await;
    assert!(watched.is_err(), "the session ended");
}

/// Seam Test West (901) and East (902) as two durable handoff hosts sharing one database,
/// each restartable under the same host ID, and the client endpoint that plays them.
struct Hosts {
    database: support::Database,
    directory: Directory,
    cert: PathBuf,
    key: PathBuf,
    ports: [u16; 2],
    links: [u16; 2],
    endpoint: std::sync::Arc<Endpoint<wtransport::endpoint::endpoint_side::Client>>,
    run: u128,
}

const WEST: usize = 0;
const EAST: usize = 1;
const ZONES: [ZoneId; 2] = [seam_test::WEST_ZONE, seam_test::EAST_ZONE];
const NAMES: [&str; 2] = ["west", "east"];

impl Hosts {
    async fn new() -> Option<Self> {
        let database = support::Database::create("mmorpg_handoff_hosts")?;
        let run = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let directory = Directory(
            std::env::temp_dir().join(format!("mmorpg-handoff-hosts-{}-{run}", std::process::id())),
        );
        std::fs::create_dir_all(&directory.0).unwrap();
        let identity = Identity::self_signed(["localhost", "127.0.0.1"]).unwrap();
        let cert = directory.0.join("cert.pem");
        let key = directory.0.join("key.pem");
        identity
            .certificate_chain()
            .store_pemfile(&cert)
            .await
            .unwrap();
        identity
            .private_key()
            .store_secret_pemfile(&key)
            .await
            .unwrap();
        let endpoint = Endpoint::client(
            ClientConfig::builder()
                .with_bind_default()
                .with_server_certificate_hashes([identity.certificate_chain().as_slice()[0].hash()])
                .build(),
        )
        .unwrap()
        .into();
        Some(Self {
            database,
            directory,
            cert,
            key,
            ports: [udp_port(), udp_port()],
            links: [tcp_port(), tcp_port()],
            endpoint,
            run,
        })
    }

    fn route(&self, host: usize) -> String {
        session_route(self.ports[host], ZONES[host])
    }

    /// Starts `host`; `crash_at` names the crash point it dies at (`MMORPG_CRASH_AT`). A
    /// restart vouches that its previous process stopped, so it takes its grant back at once.
    fn start(&self, host: usize, crash_at: Option<&str>, restart: bool) -> Process {
        self.start_with(host, crash_at, restart, &[])
    }

    /// [`Self::start`] with further host settings, which override the defaults.
    fn start_with(
        &self,
        host: usize,
        crash_at: Option<&str>,
        restart: bool,
        settings: &[(&str, &str)],
    ) -> Process {
        let peer = 1 - host;
        let name = NAMES[host];
        let log = self
            .directory
            .0
            .join(format!("{name}-{}.log", crash_at.unwrap_or("serving")));
        let mut command = Command::new(env!("CARGO_BIN_EXE_mmorpg-zone-host"));
        command
            .env_remove("MMORPG_CHARACTER_DIR")
            .env_remove("MMORPG_RECOVERY_DIR")
            .env_remove("MMORPG_PERSISTENCE_MODE")
            .env_remove("MMORPG_CRASH_AT")
            .env_remove("MMORPG_CONFIRM_SOURCE_STOPPED")
            .env("MMORPG_HANDOFF_DATABASE_URL", &self.database.url)
            .env("MMORPG_HOST_ID", format!("seam-test-{name}"))
            .env("MMORPG_ZONE_IDS", ZONES[host].get().to_string())
            .env("MMORPG_PORT", self.ports[host].to_string())
            .env("MMORPG_STATUS_PORT", "0")
            .env("MMORPG_DRAIN_GRACE_MS", "0")
            // A crashed session's unit leaves its recovered zone soon (one second).
            .env("MMORPG_RECONNECT_GRACE_TICKS", "30")
            .env("MMORPG_CERT_PEM", &self.cert)
            .env("MMORPG_KEY_PEM", &self.key)
            .env(
                "MMORPG_CHECKPOINT_DIR",
                self.directory.0.join(format!("{name}-checkpoints")),
            )
            // The default crash-loss policy, `selective`, keeps a local log (ADR 0023) on
            // each host's own disk.
            .env(
                "MMORPG_WAL_DIR",
                self.directory.0.join(format!("{name}-wal")),
            )
            .env(
                "MMORPG_TRANSFER_LINK",
                format!("127.0.0.1:{}", self.links[host]),
            )
            .env(
                "MMORPG_ZONE_ROUTES",
                format!(
                    "{}=127.0.0.1:{}@{}",
                    ZONES[peer].get(),
                    self.links[peer],
                    self.route(peer)
                ),
            );
        if let Some(point) = crash_at {
            command.env("MMORPG_CRASH_AT", point);
        }
        if restart {
            command.env("MMORPG_CONFIRM_SOURCE_STOPPED", "1");
        }
        command.envs(settings.iter().copied());
        Process(
            command
                .stdout(std::fs::File::create(&log).unwrap())
                .stderr(std::fs::File::create(log.with_extension("stderr")).unwrap())
                .spawn()
                .unwrap(),
        )
    }

    async fn join(&self, host: usize, id: &CharacterId) -> Connection {
        join(&self.endpoint, &self.route(host), id).await
    }

    async fn holder(&self, id: &CharacterId) -> Option<LeaseHolder> {
        holder(&self.database.url, id).await
    }

    fn character(&self, name: &str) -> CharacterId {
        CharacterId::new(format!("{name}-{}", self.run)).unwrap()
    }
}

/// Waits until a host that reached its crash point has died.
async fn crashed(process: &mut Process) {
    tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            if let Some(status) = process.0.try_wait().unwrap() {
                assert!(!status.success(), "the host stopped instead of crashing");
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the host reached its crash point");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_hosts_hand_characters_over_through_the_seam_and_by_waystone() {
    let Some(hosts) = Hosts::new().await else {
        return;
    };
    let (west, east) = (ZONES[WEST], ZONES[EAST]);
    let walker = hosts.character("seam-walker");
    let traveller = hosts.character("seam-traveller");
    let both = WaystoneSet::EMPTY.with(SEAM_TEST_WEST).with(SEAM_TEST_EAST);
    let east_stone = waystone(SEAM_TEST_EAST).unwrap().arrival;
    seed(
        &hosts.database.url,
        vec![
            // Standing in West's crossing strip: it departs on its first tick.
            record(&walker, west, [5_200, 0], WaystoneSet::EMPTY),
            record(&traveller, east, east_stone, both),
        ],
    )
    .await;
    let _west_host = hosts.start(WEST, None, false);
    let _east_host = hosts.start(EAST, None, false);

    // Walking through the seam: West → East.
    let source = hosts.join(WEST, &walker).await;
    let notice = redirected(&source, None).await;
    assert_eq!((notice.zone_id, notice.destination), (west, east));
    assert_eq!(notice.route, hosts.route(EAST));
    let destination = join(&hosts.endpoint, &notice.route, &walker).await;
    let position = arrived(&destination, east).await;
    assert!(
        (position[0] - (5_200 - seam_test::SHIFT)).abs() < 300,
        "the walker continues where it crossed: {position:?}"
    );
    assert_eq!(
        hosts.holder(&walker).await.map(|held| held.zone_id),
        Some(east)
    );
    drop(source);

    // Teleporting by waystone: East → West.
    let source = hosts.join(EAST, &traveller).await;
    let notice = redirected(
        &source,
        Some(ZoneCommand::UseWaystone {
            waystone: SEAM_TEST_WEST,
        }),
    )
    .await;
    assert_eq!((notice.zone_id, notice.destination), (east, west));
    let destination = join(&hosts.endpoint, &notice.route, &traveller).await;
    let position = arrived(&destination, west).await;
    let arrival = waystone(SEAM_TEST_WEST).unwrap().arrival;
    assert!(
        (position[0] - arrival[0]).abs() < 100 && (position[2] - arrival[1]).abs() < 100,
        "the traveller arrives at West's stone: {position:?}"
    );
    assert_eq!(
        hosts.holder(&traveller).await.map(|held| held.zone_id),
        Some(west)
    );
}

/// How a crossing West → East ends after a host died at a transfer phase and restarted.
#[derive(Clone, Copy, Debug)]
enum Outcome {
    /// The source kept the character; rejoining West crosses again, to East.
    CrossesAgain,
    /// The source kept the character live: it stays at West.
    StaysAtSource,
    /// The redirect came: the character continues at East.
    Redirected,
    /// The source died after the acceptance: the character continues at East.
    ContinuesAtDestination,
    /// The destination died after the arrival went live: its restart has it at East.
    Activated,
}

/// #1139: a crossing West → East between two durable handoff hosts, with one host killed at
/// `point` (`MMORPG_CRASH_AT`) and restarted under its host ID. Whatever the phase, the
/// character ends up live in exactly one zone, holding that zone's lease.
async fn crossing_survives_a_crash(point: &str, crashing: usize, outcome: Outcome) {
    let Some(hosts) = Hosts::new().await else {
        return;
    };
    let (west, east) = (ZONES[WEST], ZONES[EAST]);
    let walker = hosts.character(&format!("crash-{point}"));
    seed(
        &hosts.database.url,
        vec![record(&walker, west, [5_200, 0], WaystoneSet::EMPTY)],
    )
    .await;
    let mut running = [
        Some(hosts.start(WEST, (crashing == WEST).then_some(point), false)),
        Some(hosts.start(EAST, (crashing == EAST).then_some(point), false)),
    ];

    let source = hosts.join(WEST, &walker).await;
    let mut claiming = None;
    if let Outcome::Activated = outcome {
        // The destination dies once the arriving client's claim made it live there.
        let notice = redirected(&source, None).await;
        let (endpoint, route, id) = (
            std::sync::Arc::clone(&hosts.endpoint),
            notice.route,
            walker.clone(),
        );
        claiming = Some(tokio::spawn(async move {
            join(&endpoint, &route, &id).await;
        }));
    }
    let mut dying = running[crashing].take().unwrap();
    crashed(&mut dying).await;
    let log = std::fs::read_to_string(
        hosts
            .directory
            .0
            .join(format!("{}-{point}.stderr", NAMES[crashing])),
    )
    .unwrap();
    assert!(
        log.contains(&format!("crash point {point} reached")),
        "the host died elsewhere: {log}"
    );
    if let Some(claiming) = claiming {
        // Its claim got no answer: the host died under it.
        let _ = claiming.await;
    }
    drop(dying);
    running[crashing] = Some(hosts.start(crashing, None, true));

    let session = match outcome {
        Outcome::CrossesAgain => {
            drop(source);
            let source = hosts.join(WEST, &walker).await;
            let notice = redirected(&source, None).await;
            assert_eq!(notice.destination, east);
            join(&hosts.endpoint, &notice.route, &walker).await
        }
        Outcome::StaysAtSource => {
            stays(&source, west, Duration::from_secs(3)).await;
            assert_eq!(
                hosts.holder(&walker).await.map(|held| held.zone_id),
                Some(west)
            );
            return;
        }
        Outcome::Redirected => {
            let notice = redirected(&source, None).await;
            assert_eq!(notice.destination, east);
            join(&hosts.endpoint, &notice.route, &walker).await
        }
        Outcome::ContinuesAtDestination | Outcome::Activated => {
            drop(source);
            // The client goes to the destination it was sent to, or its old source's
            // answer (the character is in another zone) would send it.
            hosts.join(EAST, &walker).await
        }
    };
    let position = arrived(&session, east).await;
    assert!(
        (position[0] - (5_200 - seam_test::SHIFT)).abs() < 300,
        "the walker continues where it crossed: {position:?}"
    );
    assert_eq!(
        hosts.holder(&walker).await.map(|held| held.zone_id),
        Some(east)
    );
    drop(running);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_source_crash_after_the_freeze_keeps_the_character_at_the_source() {
    crossing_survives_a_crash("source-frozen", WEST, Outcome::CrossesAgain).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_source_crash_after_the_handoff_began_is_taken_back_by_its_restart() {
    crossing_survives_a_crash("source-begun", WEST, Outcome::CrossesAgain).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_source_crash_before_acceptance_aborts_the_transfer() {
    crossing_survives_a_crash("source-prepared", WEST, Outcome::CrossesAgain).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_destination_crash_before_acceptance_keeps_the_player_at_the_source() {
    crossing_survives_a_crash("destination-staged", EAST, Outcome::StaysAtSource).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_destination_crash_after_acceptance_completes_with_its_restart() {
    crossing_survives_a_crash("destination-accepted", EAST, Outcome::Redirected).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_destination_crash_after_the_lease_moved_completes_with_its_restart() {
    crossing_survives_a_crash("destination-lease-moved", EAST, Outcome::Redirected).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_source_crash_after_acceptance_lets_the_destination_go_live() {
    crossing_survives_a_crash("source-accepted", WEST, Outcome::ContinuesAtDestination).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_destination_crash_after_activation_recovers_the_arrived_character() {
    crossing_survives_a_crash("destination-activated", EAST, Outcome::Activated).await;
}

/// Review of #1366: a source dies after the destination accepted, so the destination
/// refuses to activate the arrival until the source retired. Each refused claim, and
/// a session that closes meanwhile, gives the arrival back; once the source's restart
/// retired it, a new session claims the character at the destination.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_arrival_refused_before_its_source_retired_is_claimed_by_a_new_session() {
    let Some(hosts) = Hosts::new().await else {
        return;
    };
    let (west, east) = (ZONES[WEST], ZONES[EAST]);
    let walker = hosts.character("early-arrival");
    seed(
        &hosts.database.url,
        vec![record(&walker, west, [5_200, 0], WaystoneSet::EMPTY)],
    )
    .await;
    let mut dying = hosts.start(WEST, Some("source-accepted"), false);
    let _east_host = hosts.start(EAST, None, false);
    let source = hosts.join(WEST, &walker).await;
    crashed(&mut dying).await;
    drop((dying, source));

    // West's grant is still current: East refuses to activate, and the session closes.
    // The host logs why it refused each claim; the client only learns that it did.
    let log = hosts.directory.0.join("east-serving.stderr");
    let refusals = |reason: &str| {
        // The line may land just after the answer.
        std::thread::sleep(Duration::from_millis(500));
        std::fs::read_to_string(&log)
            .unwrap()
            .matches(reason)
            .count()
    };
    let not_retired = "has not retired its source yet";
    let claim = claim_request(&walker);
    let early = connect(&hosts.endpoint, &hosts.route(EAST)).await;
    assert!(!control(&early, &claim).await.accepted);
    assert_eq!(refusals(not_retired), 1);
    early.close(0u32.into(), b"gone");
    // Another session is refused for the same reason, not as bound to the first.
    let second = connect(&hosts.endpoint, &hosts.route(EAST)).await;
    assert!(!control(&second, &claim).await.accepted);
    assert_eq!(
        refusals(not_retired),
        2,
        "{}",
        std::fs::read_to_string(&log).unwrap()
    );
    drop(second);

    // West restarts under its host ID: its old grant is retired, East activates.
    let _west_host = hosts.start(WEST, None, true);
    let session = hosts.join(EAST, &walker).await;
    arrived(&session, east).await;
    assert_eq!(
        hosts.holder(&walker).await.map(|held| held.zone_id),
        Some(east)
    );
}

/// The traveller's nondefault look (#1371, #1373) as seeded: blond box braids in her fit, a
/// narrow face with large eyes and full lips, and fuller glutes on the woman's body.
fn seeded_look() -> mmorpg_core::Appearance {
    mmorpg_core::Appearance {
        physique: mmorpg_core::Physique::NEUTRAL
            .with(mmorpg_core::PhysiqueParam::GluteFullness, 9_000)
            .unwrap(),
        hair: mmorpg_core::HairStyle::BoxBraids,
        hair_colour: mmorpg_core::HairColour::Blond,
        face: mmorpg_core::Face::from_codes([2, 1, 0, 1]).unwrap(),
        ..mmorpg_core::Appearance::DEFAULT
    }
}

/// The look the traveller's own session edits it to: grey short coils with black brows, and a
/// face detail (#1372) the other host's players see.
fn edited_look() -> mmorpg_core::Appearance {
    mmorpg_core::Appearance {
        physique: mmorpg_core::Physique::NEUTRAL
            .with(mmorpg_core::PhysiqueParam::JawWidth, 1_000)
            .unwrap(),
        hair: mmorpg_core::HairStyle::ShortCoils,
        hair_colour: mmorpg_core::HairColour::Grey,
        face: mmorpg_core::Face::from_codes([1, 2, 2, 0]).unwrap(),
        facial_hair: mmorpg_core::FacialHair::CleanShaven,
        facial_hair_colour: Some(mmorpg_core::HairColour::Black),
        // A deep skin, green eyes and a freckled, round face (#1372).
        skin_tone: 245,
        detail: mmorpg_core::FaceDetail {
            controls: {
                let mut controls = mmorpg_core::FaceDetail::DEFAULT.controls;
                controls[mmorpg_core::FaceControl::FaceWidth as usize] = 220;
                controls
            },
            iris: mmorpg_core::Iris::Green,
            age: mmorpg_core::Age::Young,
            marks: [255, 0, 0, 0, 0, 0],
        },
    }
}

/// Waits until `connection` sees another player wearing `look`, sending `command` meanwhile
/// (sequence numbers from `sequence` on).
async fn sees_look(
    connection: &Connection,
    look: mmorpg_core::AppearanceView,
    command: Option<ZoneCommand>,
) {
    let mut reassembler = SnapshotReassembler::new();
    tokio::time::timeout(Duration::from_secs(20), async {
        let mut sequence = 0_u32;
        loop {
            if let Some(command) = command {
                sequence += 1;
                let payload = mmorpg_protocol::encode_command(command);
                let _ = connection
                    .send_datagram(game_server::encode_command(sequence, &payload).unwrap());
            }
            if let Frame::Projection(snapshot) = next_frame(connection, &mut reassembler).await
                && snapshot
                    .looks
                    .iter()
                    .any(|seen| seen.player != snapshot.viewer_id && seen.look == look)
            {
                return;
            }
        }
    })
    .await
    .unwrap_or_else(|_| panic!("the look {look:?} was never seen"));
}

/// The session's own projected look once its looks sheet arrived in `zone`.
async fn own_look(connection: &Connection, zone: ZoneId) -> mmorpg_core::AppearanceView {
    let mut reassembler = SnapshotReassembler::new();
    tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            if let Frame::Projection(snapshot) = next_frame(connection, &mut reassembler).await
                && snapshot.zone_id == zone
                && let Some(own) = snapshot
                    .looks
                    .iter()
                    .find(|seen| seen.player == snapshot.viewer_id)
            {
                return own.look;
            }
        }
    })
    .await
    .expect("the session saw its own look")
}

/// #1371 acceptance: two hosted clients on real zone hosts see one durable look through an
/// authorized edit, a reconnect and a cross-zone transfer. The traveller's record carries a
/// nondefault look on the woman's body; a watcher in East sees it, then the traveller's own
/// session edits it and the watcher sees the edit; the traveller reconnects and still wears it;
/// it teleports to West, where a second watcher sees the same look, and the record the transfer
/// committed holds it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_hosted_clients_see_one_look_through_an_edit_a_reconnect_and_a_transfer() {
    let Some(hosts) = Hosts::new().await else {
        return;
    };
    let (west, east) = (ZONES[WEST], ZONES[EAST]);
    let traveller = hosts.character("look-traveller");
    let east_watcher = hosts.character("look-east-watcher");
    let west_watcher = hosts.character("look-west-watcher");
    let both = WaystoneSet::EMPTY.with(SEAM_TEST_WEST).with(SEAM_TEST_EAST);
    let east_stone = waystone(SEAM_TEST_EAST).unwrap().arrival;
    let west_stone = waystone(SEAM_TEST_WEST).unwrap().arrival;
    let mut dressed = record(&traveller, east, east_stone, both);
    dressed.appearance = seeded_look();
    let beside = |[x, z]: [i32; 2]| [x + 200, z];
    seed(
        &hosts.database.url,
        vec![
            dressed,
            record(&east_watcher, east, beside(east_stone), WaystoneSet::EMPTY),
            record(&west_watcher, west, beside(west_stone), WaystoneSet::EMPTY),
        ],
    )
    .await;
    let _west_host = hosts.start(WEST, None, false);
    let _east_host = hosts.start(EAST, None, false);

    // The seeded look, seen by another client.
    let watcher = hosts.join(EAST, &east_watcher).await;
    let session = hosts.join(EAST, &traveller).await;
    assert_eq!(own_look(&session, east).await, seeded_look().view());
    sees_look(&watcher, seeded_look().view(), None).await;

    // The owner's own session edits it; the watcher sees the edit.
    edit_look(&session, east, edited_look()).await;
    let edited = edited_look().cosmetic().view();
    sees_look(&watcher, edited, None).await;

    // A reconnect keeps it: a new session for the same character wears the edit.
    drop(session);
    let session = hosts.join(EAST, &traveller).await;
    assert_eq!(own_look(&session, east).await, edited);
    sees_look(&watcher, edited, None).await;

    // A cross-zone transfer keeps it: East → West by waystone, seen by West's watcher.
    let far_watcher = hosts.join(WEST, &west_watcher).await;
    let notice = redirected(
        &session,
        Some(ZoneCommand::UseWaystone {
            waystone: SEAM_TEST_WEST,
        }),
    )
    .await;
    assert_eq!((notice.zone_id, notice.destination), (east, west));
    let arrived_session = join(&hosts.endpoint, &notice.route, &traveller).await;
    assert_eq!(own_look(&arrived_session, west).await, edited);
    sees_look(&far_watcher, edited, None).await;
    assert_eq!(
        hosts.holder(&traveller).await.map(|held| held.zone_id),
        Some(west)
    );
    // The record the transfer committed holds the edited look.
    let url = hosts.database.url.clone();
    let id = traveller.clone();
    let stored = tokio::task::spawn_blocking(move || {
        CharacterStore::new(PostgresEntries::connect(&url, Duration::from_secs(5)).unwrap())
            .committed(&id)
            .unwrap()
            .unwrap()
            .record
            .appearance
    })
    .await
    .unwrap();
    assert_eq!(stored, edited_look().cosmetic());
    drop((watcher, far_watcher, arrived_session));
}

/// Sends the session's own look edit until its projection shows it in `zone`.
async fn edit_look(connection: &Connection, zone: ZoneId, look: mmorpg_core::Appearance) {
    let mut reassembler = SnapshotReassembler::new();
    let payload = mmorpg_protocol::encode_command(ZoneCommand::CustomizeAppearance(look));
    tokio::time::timeout(Duration::from_secs(20), async {
        let mut sequence = 0_u32;
        loop {
            sequence += 1;
            let _ =
                connection.send_datagram(game_server::encode_command(sequence, &payload).unwrap());
            if let Frame::Projection(snapshot) = next_frame(connection, &mut reassembler).await
                && snapshot.zone_id == zone
                && snapshot.looks.iter().any(|seen| {
                    seen.player == snapshot.viewer_id && seen.look == look.cosmetic().view()
                })
            {
                return;
            }
        }
    })
    .await
    .expect("the session's edit reached its projection");
}

/// Sets every directory under `root` (and `root`) to `mode`: the checkpoint directory
/// store writes new objects into nested directories.
#[cfg(unix)]
fn set_directory_modes(root: &std::path::Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    let mut pending = vec![root.to_owned()];
    while let Some(directory) = pending.pop() {
        if let Ok(entries) = std::fs::read_dir(&directory) {
            for entry in entries.flatten() {
                if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                    pending.push(entry.path());
                }
            }
        }
        std::fs::set_permissions(&directory, std::fs::Permissions::from_mode(mode)).unwrap();
    }
}

/// Asks West's operator control `request` (blocking client off the async runtime).
async fn operate(
    directory: &std::path::Path,
    request: mmorpg_game_server::operations::OperatorRequest,
    forged: bool,
) -> Result<serde_json::Value, String> {
    let directory = directory.to_owned();
    tokio::task::spawn_blocking(move || {
        let console = mmorpg_game_server::operations::OperatorConsole::open(&directory)
            .map_err(|error| error.to_string())?;
        if forged {
            console.request_forged(&request)
        } else {
            console.request(&request)
        }
        .map_err(|error| error.to_string())
    })
    .await
    .unwrap()
}

/// Polls West's operator status until `done` holds for it.
async fn status_until(
    directory: &std::path::Path,
    what: &str,
    done: impl Fn(&serde_json::Value) -> bool,
) -> serde_json::Value {
    use mmorpg_game_server::operations::OperatorRequest;
    let mut last = serde_json::Value::Null;
    for _ in 0..300 {
        if let Ok(status) = operate(directory, OperatorRequest::Status, false).await {
            if done(&status) {
                return status;
            }
            last = status;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("status never showed {what}: {last:#}");
}

/// #1358's incident exercise (ADR 0016, docs/DEPLOYMENT.md#incidents): an operator
/// diagnoses storage backpressure and a stuck transfer from West's status and log,
/// naming the zone and epoch, and releases a character stuck in a parked session through
/// the audited, fenced release; a forged capability and a stale epoch change nothing, a
/// repeated operation acts once, and an audited drain stops the host gracefully.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_operator_diagnoses_an_incident_and_intervenes_through_the_audit() {
    use mmorpg_game_server::operations::{Authorization, OperatorRequest};
    let Some(hosts) = Hosts::new().await else {
        return;
    };
    let west = ZONES[WEST];
    let operator = hosts.directory.0.join("west-operator");
    let checkpoints = hosts.directory.0.join("west-checkpoints");
    let log = hosts.directory.0.join("west-serving.stderr");
    let resident = hosts.character("resident");
    let traveller = hosts.character("traveller");
    seed(
        &hosts.database.url,
        vec![
            record(&resident, west, [2_000, 0], WaystoneSet::EMPTY),
            record(&traveller, west, [5_200, 0], WaystoneSet::EMPTY),
        ],
    )
    .await;
    // Only West runs: East's zone has no host. A parked session keeps its character for
    // ten minutes; checkpoints come every half second and the journal holds 300 batches.
    let operator_dir = operator.to_str().unwrap().to_owned();
    let mut west_host = hosts.start_with(
        WEST,
        None,
        false,
        &[
            ("MMORPG_OPERATOR_DIR", &operator_dir),
            ("MMORPG_RECONNECT_GRACE_TICKS", "18000"),
            ("MMORPG_CHECKPOINT_INTERVAL_TICKS", "15"),
            ("MMORPG_JOURNAL_MAX_BATCHES", "300"),
        ],
    );
    let status = status_until(&operator, "a live, ready host", |status| {
        status["live"] == true && status["ready"] == true
    })
    .await;
    assert_eq!(status["phase"], "serving");
    let epoch = status["zones"][0]["epoch"].as_u64().unwrap();
    assert_eq!(status["zones"][0]["zone"], west.get());
    let at = format!("zone={} epoch={epoch}", west.get());

    // A forged capability gets no answer.
    assert!(
        operate(&operator, OperatorRequest::Status, true)
            .await
            .is_err()
    );

    // Storage backpressure: the checkpoint store refuses writes, the journal grows.
    set_directory_modes(&checkpoints, 0o555);
    let status = status_until(&operator, "failing checkpoints", |status| {
        status["zones"][0]["storage"]["checkpoint"]["failingNow"]
            .as_u64()
            .is_some_and(|failing| failing >= 2)
    })
    .await;
    let degraded = status["degraded"][0].as_str().unwrap();
    assert!(
        degraded.contains(&format!("zone {} epoch {epoch}", west.get())),
        "{degraded}"
    );
    assert_eq!(status["ready"], true, "backpressure alone keeps serving");
    assert!(
        std::fs::read_to_string(&log)
            .unwrap()
            .contains(&format!("ops event=checkpoint-unavailable {at}")),
        "the log names the zone and epoch"
    );
    set_directory_modes(&checkpoints, 0o755);
    status_until(&operator, "checkpoints again", |status| {
        status["degraded"].as_array().is_some_and(Vec::is_empty)
            && status["zones"][0]["storage"]["checkpoint"]["failingNow"] == 0
    })
    .await;
    assert!(
        std::fs::read_to_string(&log)
            .unwrap()
            .contains(&format!("ops event=checkpoint-recovered {at}"))
    );

    // A stuck transfer: the traveller stands in the seam, but East's zone has no host.
    let crossing = hosts.join(WEST, &traveller).await;
    let status = status_until(&operator, "a failed departure", |status| {
        status["transfers"]["departureFailures"]
            .as_u64()
            .is_some_and(|failures| failures > 0)
    })
    .await;
    let failure = status["transfers"]["lastFailure"].as_str().unwrap();
    assert!(failure.contains("toward zone 902"), "{failure}");
    let east = operate(&operator, OperatorRequest::Zone { zone: 902 }, false)
        .await
        .unwrap();
    assert!(
        east["directory"]["grant"].is_null(),
        "no host ever took zone 902: {east:#}"
    );
    drop(crossing);

    // A stuck character: its session dropped and stays parked; a new session is refused.
    let parked = hosts.join(WEST, &resident).await;
    parked.close(0u32.into(), b"client crashed");
    drop(parked);
    tokio::time::sleep(Duration::from_millis(500)).await;
    let second = connect(&hosts.endpoint, &hosts.route(WEST)).await;
    assert!(!control(&second, &claim_request(&resident)).await.accepted);
    drop(second);
    let inspected = operate(
        &operator,
        OperatorRequest::Character {
            character: resident.as_str().to_owned(),
        },
        false,
    )
    .await
    .unwrap();
    assert_eq!(inspected["boundHere"]["zone"], west.get());
    assert_eq!(inspected["committed"]["leasedBy"]["epoch"], epoch);

    let release_in =
        |zone: u32, epoch: u64, operation: &str, reason: &str| OperatorRequest::Release {
            character: resident.as_str().to_owned(),
            zone,
            epoch,
            authorization: Authorization {
                actor: "ops-exercise".into(),
                reason: reason.into(),
                operation: operation.into(),
            },
        };
    let stuck = "guest reports the character is stuck after a client crash";
    let release = |epoch: u64, operation: &str| release_in(west.get(), epoch, operation, stuck);
    // Fail closed: a forged capability, a stale epoch and another host's zone.
    assert!(
        operate(&operator, release(epoch, "op-incident-forged"), true)
            .await
            .is_err()
    );
    let stale = operate(&operator, release(epoch + 1, "op-incident-stale"), false)
        .await
        .unwrap_err();
    assert!(stale.contains("stale epoch"), "{stale}");
    let elsewhere = operate(
        &operator,
        release_in(902, epoch, "op-incident-east", stuck),
        false,
    )
    .await
    .unwrap_err();
    assert!(elsewhere.contains("does not write zone 902"), "{elsewhere}");
    let unaudited = operate(
        &operator,
        release_in(west.get(), epoch, "op-incident-noreason", ""),
        false,
    )
    .await
    .unwrap_err();
    assert!(unaudited.contains("reason"), "{unaudited}");
    assert!(
        operate(
            &operator,
            OperatorRequest::Character {
                character: resident.as_str().to_owned(),
            },
            false,
        )
        .await
        .unwrap()["boundHere"]
            .is_object(),
        "nothing refused changed the character"
    );

    // The authorized release ends the parked session through the zone's own tick.
    let released = operate(&operator, release(epoch, "op-incident-0001"), false)
        .await
        .unwrap();
    assert_eq!(released["released"], true, "{released:#}");
    let rejoined = hosts.join(WEST, &resident).await;
    // A repeat of the same operation finds its record and does not act again.
    let repeated = operate(&operator, release(epoch, "op-incident-0001"), false)
        .await
        .unwrap();
    assert_eq!(repeated["repeat"], true, "{repeated:#}");
    assert_eq!(repeated["released"], true);
    arrived(&rejoined, west).await;

    let audit = operate(&operator, OperatorRequest::Audit { limit: 10 }, false)
        .await
        .unwrap();
    let rows = audit.as_array().unwrap();
    assert_eq!(
        rows.len(),
        1,
        "only the authorized release is recorded: {audit:#}"
    );
    assert_eq!(rows[0]["actor"], "ops-exercise");
    assert_eq!(rows[0]["epoch"], epoch);
    assert!(rows[0]["outcome"].as_str().unwrap().starts_with("released"));
    let ledger = operate(&operator, OperatorRequest::Ledger, false)
        .await
        .unwrap();
    assert!(
        ledger["zones"][0]["anomalies"]
            .as_array()
            .is_some_and(Vec::is_empty),
        "{ledger:#}"
    );

    // An audited drain stops the host gracefully.
    let drained = operate(
        &operator,
        OperatorRequest::Drain {
            authorization: Authorization {
                actor: "ops-exercise".into(),
                reason: "maintenance window".into(),
                operation: "op-incident-drain".into(),
            },
        },
        false,
    )
    .await
    .unwrap();
    assert_eq!(drained["repeat"], false);
    drop(rejoined);
    let exit = tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            if let Some(status) = west_host.0.try_wait().unwrap() {
                return status;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("the drained host stopped");
    assert!(exit.success(), "{}", std::fs::read_to_string(&log).unwrap());
    assert!(!operator.join("operator-control.json").exists());
    let url = hosts.database.url.clone();
    let actions = tokio::task::spawn_blocking(move || {
        let mut client = postgres::Client::connect(&url, postgres::NoTls).unwrap();
        client
            .query(
                "SELECT action, zone_epoch, outcome IS NOT NULL FROM mmorpg_persistence.operator_audit ORDER BY requested_at",
                &[],
            )
            .unwrap()
            .iter()
            .map(|row| (row.get::<_, String>(0), row.get::<_, i64>(1), row.get::<_, bool>(2)))
            .collect::<Vec<_>>()
    })
    .await
    .unwrap();
    let epoch = i64::try_from(epoch).unwrap();
    assert_eq!(
        actions,
        vec![
            ("release".into(), epoch, true),
            ("drain".into(), epoch, true)
        ]
    );
}
