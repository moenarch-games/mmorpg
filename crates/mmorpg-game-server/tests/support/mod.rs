//! What the process-level tests share: a database, a run directory with a TLS identity, and a
//! WebTransport client that plays characters on the hosts they start.
// Every test file is a binary of its own and uses only part of this.
#![allow(dead_code)]
pub mod database;

use std::{
    path::PathBuf,
    process::{Child, Command},
    time::Duration,
};

use database::Database;
use game_server::{SnapshotReassembler, WELCOME_BYTES, Welcome};
use mmorpg_characters::{CharacterStore, Committed, LeaseHolder, PostgresEntries};
use mmorpg_core::{
    CharacterId, CharacterLocation, CharacterRecord, ClassChoice, PLAYER_HALF_EXTENTS_UNITS,
    PlayerClass, Sex, WaystoneSet, ZoneCommand, ZoneId, ZoneSimulation, ZoneSnapshot,
};
use mmorpg_protocol::{
    RedirectNotice, decode_redirect_notice, decode_snapshot, is_redirect_notice,
};
use wtransport::{ClientConfig, Connection, Identity};

pub type Endpoint = wtransport::Endpoint<wtransport::endpoint::endpoint_side::Client>;

pub const CLASS: ClassChoice = ClassChoice {
    class: PlayerClass::Warden,
    sex: Sex::Female,
};

/// A [`Database`] migrated by the zone host's own migration step.
pub fn migrated_database(prefix: &str) -> Option<Database> {
    Database::create(prefix, |url| {
        let migrated = Command::new(env!("CARGO_BIN_EXE_mmorpg-zone-host"))
            .env("MMORPG_PERSISTENCE_MODE", "migrate")
            .env("MMORPG_MIGRATION_DATABASE_URL", url)
            .output()
            .unwrap();
        assert!(
            migrated.status.success(),
            "migration failed: {}",
            String::from_utf8_lossy(&migrated.stderr)
        );
    })
}

/// A test run's directory for logs, checkpoints and certificates; kept when the test fails.
pub struct Directory(pub PathBuf);
impl Drop for Directory {
    fn drop(&mut self) {
        if std::thread::panicking() {
            eprintln!("host logs: {}", self.0.display());
            return;
        }
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A host process, killed with its test.
pub struct Process(pub Child);
impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// One test run: its number, its directory, the hosts' TLS identity in it and a client
/// endpoint that trusts that identity.
pub struct Run {
    pub number: u128,
    pub directory: Directory,
    pub cert: PathBuf,
    pub key: PathBuf,
    pub endpoint: Endpoint,
}

impl Run {
    pub async fn new(prefix: &str) -> Self {
        let number = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let directory = Directory(
            std::env::temp_dir().join(format!("{prefix}-{}-{number}", std::process::id())),
        );
        std::fs::create_dir_all(&directory.0).unwrap();
        let identity = Identity::self_signed(["localhost", "127.0.0.1"]).unwrap();
        let cert = directory.0.join("cert.pem");
        let key = directory.0.join("key.pem");
        let chain = identity.certificate_chain();
        chain.store_pemfile(&cert).await.unwrap();
        identity
            .private_key()
            .store_secret_pemfile(&key)
            .await
            .unwrap();
        let endpoint = Endpoint::client(
            ClientConfig::builder()
                .with_bind_default()
                .with_server_certificate_hashes([chain.as_slice()[0].hash()])
                .build(),
        )
        .unwrap();
        Self {
            number,
            directory,
            cert,
            key,
            endpoint,
        }
    }
}

pub fn udp_port() -> u16 {
    let socket = std::net::UdpSocket::bind(("127.0.0.1", 0)).unwrap();
    socket.local_addr().unwrap().port()
}

pub fn tcp_port() -> u16 {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.local_addr().unwrap().port()
}

pub fn session_route(port: u16, zone: ZoneId) -> String {
    format!("https://127.0.0.1:{port}/game/matches/zone-{}", zone.get())
}

/// A Seam Test warden placed at `position` in `zone`, with `waystones`.
pub fn record(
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

/// Commits `records`, each unleased.
pub async fn seed(url: &str, records: Vec<CharacterRecord>) {
    let url = url.to_owned();
    tokio::task::spawn_blocking(move || {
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

/// The store's committed record of `id`.
pub async fn committed(url: &str, id: &CharacterId) -> Committed {
    let url = url.to_owned();
    let id = id.clone();
    tokio::task::spawn_blocking(move || {
        CharacterStore::new(PostgresEntries::connect(&url, Duration::from_secs(5)).unwrap())
            .committed(&id)
            .unwrap()
            .unwrap()
    })
    .await
    .unwrap()
}

pub async fn control(connection: &Connection, payload: &[u8]) -> game_server::ControlResponse {
    tokio::time::timeout(Duration::from_secs(10), async {
        let (mut send, mut receive) = connection.open_bi().await.unwrap().await.unwrap();
        send.write_all(&game_server::encode_control_request(payload).unwrap())
            .await
            .unwrap();
        send.finish().await.unwrap();
        let mut header = [0; game_server::CONTROL_HEADER_BYTES];
        receive.read_exact(&mut header).await.unwrap();
        let length = usize::from(u16::from_be_bytes([header[6], header[7]]));
        assert!(length <= game_server::MAX_CONTROL_PAYLOAD_BYTES);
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
pub async fn connect(endpoint: &Endpoint, route: &str) -> (Connection, Welcome) {
    let connection = tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            if let Ok(connection) = endpoint.connect(route).await {
                return connection;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .expect("the host serves");
    let mut stream = connection.accept_uni().await.unwrap();
    let mut welcome = [0; WELCOME_BYTES];
    stream.read_exact(&mut welcome).await.unwrap();
    let welcome = game_server::decode_welcome(&welcome).unwrap();
    assert!(control(&connection, &[1, 0]).await.accepted);
    (connection, welcome)
}

pub fn claim_request(id: &CharacterId) -> Vec<u8> {
    let mut claim = vec![1, 1, u8::try_from(CLASS.appearance()).unwrap()];
    claim.extend_from_slice(id.as_str().as_bytes());
    claim
}

/// Claims `id` on `connection`; a claim waiting for a cutover or for a crashed session to leave
/// is retried.
pub async fn claim(connection: &Connection, id: &CharacterId) {
    let claim = claim_request(id);
    for _ in 0..100 {
        let reply = control(connection, &claim).await;
        if reply.accepted {
            return;
        }
        eprintln!("claim: {}", String::from_utf8_lossy(&reply.payload));
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("claim of {} never succeeded", id.as_str());
}

/// [`connect`], then [`claim`].
pub async fn join(endpoint: &Endpoint, route: &str, id: &CharacterId) -> Connection {
    let (connection, _) = connect(endpoint, route).await;
    claim(&connection, id).await;
    connection
}

pub enum Frame {
    Projection(Box<ZoneSnapshot>),
    Redirect(RedirectNotice),
}

pub async fn next_frame(connection: &Connection, reassembler: &mut SnapshotReassembler) -> Frame {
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
pub async fn redirected(connection: &Connection, command: Option<ZoneCommand>) -> RedirectNotice {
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
pub async fn arrived(connection: &Connection, zone: ZoneId) -> [i32; 3] {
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
