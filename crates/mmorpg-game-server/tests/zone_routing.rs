#![cfg(feature = "postgres")]
//! Authorized global zone routing (#1356, ADR 0018) over two real durable zone hosts:
//! Seam Test West (901) and East (902) share one PostgreSQL directory and publish their
//! routes; the route service answers through its read-only login and checks each request's
//! OpenID Connect ID token against the account rosters. A client resolves its character's
//! route, connects directly and follows it through a seam crossing, the loss and restart of
//! East, an explicit relocation of East's zone to another host and a waystone teleport,
//! while forged, foreign, revoked and unauthenticated requests are refused and no host
//! serves a zone placed elsewhere.
//!
//! Needs `MMORPG_CHARACTERS_POSTGRES_URL` (a login that may create databases and roles);
//! without it the test does nothing.
mod support;

use std::{
    path::PathBuf,
    process::{Child, Command},
    sync::Arc,
    time::Duration,
};

use base64::Engine as _;
use game_server::{SnapshotReassembler, WELCOME_BYTES};
use jsonwebtoken::{Algorithm, EncodingKey, Header, jwk::JwkSet};
use mmorpg_characters::{
    AccountId, AccountRoster, AccountStatus, CharacterStore, LeaseHolder, PostgresEntries,
    PostgresRoster,
};
use mmorpg_core::{
    CharacterId, CharacterLocation, CharacterRecord, ClassChoice, PLAYER_HALF_EXTENTS_UNITS,
    PlayerClass, Sex, WaystoneSet, ZoneCommand, ZoneId, ZoneSimulation,
};
use mmorpg_game_server::accounts::{IdTokenVerifier, OidcSettings, unix_now};
use mmorpg_game_server::routing::service::{
    RouteAuthorization, RouteService, RouteServiceConfig, serve, tls_config,
};
use mmorpg_game_server::routing::{RouteAnswer, RouteClient, RouteFailure};
use mmorpg_greyhaven::{SEAM_TEST_EAST, SEAM_TEST_WEST, seam_test};
use mmorpg_protocol::{
    RedirectNotice, decode_redirect_notice, decode_snapshot, is_redirect_notice,
};
use ring::{
    rand::SystemRandom,
    signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair},
};
use wtransport::{ClientConfig, Connection, Endpoint, Identity};

const ISSUER: &str = "https://id.example";
const AUDIENCE: &str = "greyhaven-world";
const CLASS: ClassChoice = ClassChoice {
    class: PlayerClass::Warden,
    sex: Sex::Female,
};
const WEST: ZoneId = seam_test::WEST_ZONE;
const EAST: ZoneId = seam_test::EAST_ZONE;

struct Directory(PathBuf);
impl Drop for Directory {
    fn drop(&mut self) {
        if std::thread::panicking() {
            eprintln!("zone routing logs: {}", self.0.display());
            return;
        }
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A host process and its standard error log.
struct Process(Child, PathBuf);
impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl Process {
    /// The graceful stop (`SIGTERM`): checkpoint, withdraw the routes, retire the grants.
    fn stop(mut self) {
        let _ = Command::new("kill")
            .args(["-TERM", &self.0.id().to_string()])
            .status();
        let status = self.0.wait().unwrap();
        assert!(status.success(), "the host stopped gracefully: {status}");
        // Its cleanup ran to the end (#1430): nothing panicked on the way down.
        let log = std::fs::read_to_string(&self.1).unwrap();
        assert!(
            !log.contains("panicked"),
            "the graceful stop panicked:\n{log}"
        );
        assert!(
            log.contains("ops event=routes-withdrawn"),
            "the stopping host withdrew its routes:\n{log}"
        );
    }
}

fn port(udp: bool) -> u16 {
    if udp {
        std::net::UdpSocket::bind(("127.0.0.1", 0))
            .unwrap()
            .local_addr()
            .unwrap()
            .port()
    } else {
        std::net::TcpListener::bind(("127.0.0.1", 0))
            .unwrap()
            .local_addr()
            .unwrap()
            .port()
    }
}

fn session_route(port: u16, zone: ZoneId) -> String {
    format!("https://127.0.0.1:{port}/game/matches/zone-{}", zone.get())
}

/// An ES256 issuer key: the private key and its key set.
struct Issuer {
    private: Vec<u8>,
    keys: JwkSet,
}

impl Issuer {
    fn new() -> Self {
        let random = SystemRandom::new();
        let pkcs8 =
            EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &random).unwrap();
        let pair =
            EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, pkcs8.as_ref(), &random)
                .unwrap();
        let point = pair.public_key().as_ref();
        let b64 = |bytes: &[u8]| base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes);
        let keys = serde_json::from_value(serde_json::json!({"keys": [{
            "kty": "EC", "crv": "P-256", "use": "sig", "alg": "ES256", "kid": "k1",
            "x": b64(&point[1..33]), "y": b64(&point[33..65]),
        }]}))
        .unwrap();
        Self {
            private: pkcs8.as_ref().to_vec(),
            keys,
        }
    }

    /// An ID token of `subject`, issued `age` seconds ago for `audience`.
    fn token(&self, subject: &str, audience: &str, age: u64) -> String {
        let issued = unix_now() - age;
        let mut header = Header::new(Algorithm::ES256);
        header.kid = Some("k1".into());
        jsonwebtoken::encode(
            &header,
            &serde_json::json!({
                "iss": ISSUER, "sub": subject, "aud": audience,
                "iat": issued, "exp": issued + 3600,
            }),
            &EncodingKey::from_ec_der(&self.private),
        )
        .unwrap()
    }
}

/// A Seam Test warden placed at `position` in `zone`, with both Seam Test waystones.
fn record(id: &CharacterId, zone: ZoneId, position: [i32; 2]) -> CharacterRecord {
    let mut simulation =
        ZoneSimulation::with_content(zone, mmorpg_greyhaven::content_for_zone(zone)).unwrap();
    simulation.create_character(1, CLASS).unwrap();
    let mut record = simulation.capture_character(1, id.clone()).unwrap();
    record.location = CharacterLocation {
        zone_id: zone,
        position: [position[0], PLAYER_HALF_EXTENTS_UNITS[1], position[1]],
        facing: 0,
    };
    record.waystones = WaystoneSet::EMPTY.with(SEAM_TEST_WEST).with(SEAM_TEST_EAST);
    record
}

/// Rosters: alice owns the walker and the traveller, bob his own character; then the
/// committed records.
async fn seed(url: &str, walker: &CharacterId, traveller: &CharacterId, bobs: &CharacterId) {
    let (url, walker, traveller, bobs) = (
        url.to_owned(),
        walker.clone(),
        traveller.clone(),
        bobs.clone(),
    );
    tokio::task::spawn_blocking(move || {
        let mut roster = PostgresRoster::connect(&url, Duration::from_secs(5)).unwrap();
        let alice = AccountId::new(ISSUER, "alice").unwrap();
        roster.create(&alice, &walker, CLASS).unwrap();
        roster.create(&alice, &traveller, CLASS).unwrap();
        roster
            .create(&AccountId::new(ISSUER, "bob").unwrap(), &bobs, CLASS)
            .unwrap();
        let mut store =
            CharacterStore::new(PostgresEntries::connect(&url, Duration::from_secs(5)).unwrap());
        let east_stone = mmorpg_core::waystone(SEAM_TEST_EAST).unwrap().arrival;
        for record in [
            // Standing in West's crossing strip: it departs on its first tick there.
            record(&walker, WEST, [5_200, 0]),
            // Standing at East's waystone.
            record(&traveller, EAST, east_stone),
            record(&bobs, WEST, [0, 0]),
        ] {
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

/// A login holding only the route service's read-only role.
async fn routes_login(url: &str) -> String {
    let url = url.to_owned();
    tokio::task::spawn_blocking(move || {
        let mut client = postgres::Client::connect(&url, postgres::NoTls).unwrap();
        client
            .batch_execute(
                "DO $$ BEGIN
                   IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'mmorpg_routes_test') THEN
                     CREATE ROLE mmorpg_routes_test LOGIN PASSWORD 'routes-test';
                   END IF;
                 END $$;
                 GRANT mmorpg_zone_routes TO mmorpg_routes_test;",
            )
            .unwrap();
        let mut login = url::Url::parse(&url).unwrap();
        login.set_username("mmorpg_routes_test").unwrap();
        login.set_password(Some("routes-test")).unwrap();
        login.to_string()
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

/// Connects directly to the resolved route and claims `id` there; a claim waiting for a
/// cutover is retried.
async fn join(
    endpoint: &Endpoint<wtransport::endpoint::endpoint_side::Client>,
    route: &RouteAnswer,
    id: &CharacterId,
) -> Connection {
    let connection = tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            if let Ok(connection) = endpoint.connect(&route.url).await {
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
    let mut claim = vec![1, 1, u8::try_from(CLASS.appearance()).unwrap()];
    claim.extend_from_slice(id.as_str().as_bytes());
    for _ in 0..100 {
        if control(&connection, &claim).await.accepted {
            return connection;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("claim of {} at {} never succeeded", id.as_str(), route.url);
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

/// Waits until the session's own unit is live in `zone`.
async fn arrived(connection: &Connection, zone: ZoneId) {
    let mut reassembler = SnapshotReassembler::new();
    tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            if let Frame::Projection(snapshot) = next_frame(connection, &mut reassembler).await
                && snapshot.zone_id == zone
                && snapshot.viewer.class == Some(CLASS)
            {
                return;
            }
        }
    })
    .await
    .expect("the character went live");
}

struct Fleet {
    database: support::Database,
    directory: Directory,
    cert: PathBuf,
    key: PathBuf,
    /// West, East and East's replacement host's WebTransport ports.
    ports: [u16; 3],
    /// West's and East's transfer links; the replacement takes over East's.
    links: [u16; 2],
}

const NAMES: [&str; 3] = ["west", "east", "east-2"];
const ZONES: [ZoneId; 3] = [WEST, EAST, EAST];

impl Fleet {
    fn url(&self, host: usize) -> String {
        session_route(self.ports[host], ZONES[host])
    }

    fn host_command(&self, host: usize, name: &str) -> Command {
        let link = self.links[host.min(1)];
        let peer = if host == 0 { 1 } else { 0 };
        let log = self.directory.0.join(format!("{name}.log"));
        let mut command = Command::new(env!("CARGO_BIN_EXE_mmorpg-zone-host"));
        command
            .env_remove("MMORPG_CHARACTER_DIR")
            .env_remove("MMORPG_RECOVERY_DIR")
            .env_remove("MMORPG_PERSISTENCE_MODE")
            .env_remove("MMORPG_CRASH_AT")
            .env_remove("MMORPG_CONFIRM_SOURCE_STOPPED")
            .env_remove("MMORPG_OIDC_ISSUER")
            .env("MMORPG_HANDOFF_DATABASE_URL", &self.database.url)
            .env("MMORPG_HOST_ID", format!("routing-{}", NAMES[host]))
            .env("MMORPG_ZONE_IDS", ZONES[host].get().to_string())
            .env("MMORPG_PORT", self.ports[host].to_string())
            .env(
                "MMORPG_PUBLIC_URL",
                format!("https://127.0.0.1:{}", self.ports[host]),
            )
            .env("MMORPG_HOST_HEARTBEAT_TTL_MS", "1500")
            .env("MMORPG_STATUS_PORT", "0")
            .env("MMORPG_DRAIN_GRACE_MS", "0")
            .env("MMORPG_RECONNECT_GRACE_TICKS", "30")
            .env("MMORPG_CERT_PEM", &self.cert)
            .env("MMORPG_KEY_PEM", &self.key)
            // One checkpoint directory: a relocated zone's checkpoints are where its new
            // host looks (S3 in production).
            .env(
                "MMORPG_CHECKPOINT_DIR",
                self.directory.0.join("checkpoints"),
            )
            // The default crash-loss policy, `selective`, keeps a local log (ADR 0023) on
            // the host's own disk.
            .env("MMORPG_WAL_DIR", self.directory.0.join("wal"))
            .env("MMORPG_TRANSFER_LINK", format!("127.0.0.1:{link}"))
            // The redirect notice's URL is the static peer route; a routed client
            // resolves the destination from the directory instead.
            .env(
                "MMORPG_ZONE_ROUTES",
                format!(
                    "{}=127.0.0.1:{}@{}",
                    ZONES[peer].get(),
                    self.links[peer],
                    self.url(peer)
                ),
            )
            .stdout(std::fs::File::create(&log).unwrap())
            .stderr(std::fs::File::create(log.with_extension("stderr")).unwrap());
        command
    }

    fn start(&self, host: usize, restart: bool) -> Process {
        let mut command = self.host_command(host, NAMES[host]);
        if restart {
            command.env("MMORPG_CONFIRM_SOURCE_STOPPED", "1");
        }
        let log = self.directory.0.join(format!("{}.stderr", NAMES[host]));
        Process(command.spawn().unwrap(), log)
    }

    /// The operator's routes command, `mmorpg-zone-host --routes …`.
    fn routes(&self, arguments: &[&str]) -> std::process::Output {
        Command::new(env!("CARGO_BIN_EXE_mmorpg-zone-host"))
            .arg("--routes")
            .args(arguments)
            .env_remove("MMORPG_HANDOFF_DATABASE_URL")
            .env("MMORPG_COORDINATOR_DATABASE_URL", &self.database.url)
            .output()
            .unwrap()
    }
}

/// Resolves until `accept` holds for the answer (30 s), returning it.
async fn resolve_until(
    client: &RouteClient,
    token: &str,
    character: &CharacterId,
    accept: impl Fn(&Result<RouteAnswer, RouteFailure>) -> bool,
) -> Result<RouteAnswer, RouteFailure> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
    loop {
        let answer = client.resolve(Some(token), Some(character)).await;
        if accept(&answer) {
            return answer;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "route never reached the expected state; last: {answer:?}"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

fn refused(answer: &Result<RouteAnswer, RouteFailure>, code: &str) -> bool {
    matches!(answer, Err(RouteFailure::Refused(body)) if body.error == code)
}

fn served(answer: &Result<RouteAnswer, RouteFailure>, zone: ZoneId, url: &str) -> bool {
    matches!(answer, Ok(route) if route.zone == zone.get() && route.url == url)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_authorized_client_follows_its_route_across_hosts_restarts_and_a_relocation() {
    let Some(database) = support::Database::create("mmorpg_zone_routing") else {
        return;
    };
    let run = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let directory = Directory(
        std::env::temp_dir().join(format!("mmorpg-zone-routing-{}-{run}", std::process::id())),
    );
    std::fs::create_dir_all(&directory.0).unwrap();
    let identity = Identity::self_signed(["localhost", "127.0.0.1"]).unwrap();
    let (cert, key) = (directory.0.join("cert.pem"), directory.0.join("key.pem"));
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
    .unwrap();
    let fleet = Fleet {
        database,
        directory,
        cert: cert.clone(),
        key: key.clone(),
        ports: [port(true), port(true), port(true)],
        links: [port(false), port(false)],
    };
    let walker = CharacterId::new(format!("route-walker-{run}")).unwrap();
    let traveller = CharacterId::new(format!("route-traveller-{run}")).unwrap();
    let bobs = CharacterId::new(format!("route-bob-{run}")).unwrap();
    seed(&fleet.database.url, &walker, &traveller, &bobs).await;

    // The route service: read-only login, accounts of the test issuer.
    let issuer = Issuer::new();
    let verifier = IdTokenVerifier::with_keys(
        OidcSettings {
            issuer: ISSUER.into(),
            audience: AUDIENCE.into(),
            jwks_uri: None,
        },
        issuer.keys.clone(),
    );
    let login = routes_login(&fleet.database.url).await;
    let service = tokio::task::spawn_blocking(move || {
        RouteService::connect(RouteServiceConfig {
            database_url: login,
            timeout: Duration::from_secs(5),
            start_zone: WEST,
            authorization: RouteAuthorization::Accounts(Arc::new(verifier)),
        })
    })
    .await
    .unwrap()
    .unwrap();
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let service_url = format!(
        "https://127.0.0.1:{}",
        listener.local_addr().unwrap().port()
    );
    tokio::spawn(serve(
        listener,
        tls_config(&cert, &key).unwrap(),
        Arc::new(service),
        std::future::pending(),
    ));
    let client = RouteClient::new(&service_url, Some(&std::fs::read(&cert).unwrap())).unwrap();
    let alice = issuer.token("alice", AUDIENCE, 5);
    let bob = issuer.token("bob", AUDIENCE, 5);

    // Nothing is placed yet: no route, and no guess.
    assert!(refused(
        &client.resolve(Some(&alice), Some(&walker)).await,
        "unplaced"
    ));
    // Unauthenticated, forged, other-world and foreign requests are refused for good.
    for (token, code) in [
        (None, "unauthenticated"),
        (Some("not-a-token".to_owned()), "unauthenticated"),
        (
            Some(issuer.token("alice", "another-world", 5)),
            "unauthenticated",
        ),
        (
            Some(issuer.token("alice", AUDIENCE, 7200)),
            "unauthenticated",
        ),
        (Some(bob.clone()), "not-your-character"),
    ] {
        let answer = client.resolve(token.as_deref(), Some(&walker)).await;
        assert!(refused(&answer, code), "{code}: {answer:?}");
        assert!(!answer.unwrap_err().retryable());
    }

    let west = fleet.start(0, false);
    let east = fleet.start(1, false);

    // Initial join: the walker's route is West; the client connects to it directly.
    let route = resolve_until(&client, &alice, &walker, |answer| {
        served(answer, WEST, &fleet.url(0))
    })
    .await
    .unwrap();
    assert_eq!(route.host, "routing-west");
    let source = join(&endpoint, &route, &walker).await;
    // A host never serves a zone placed on another: an intruder on West's zone refuses to
    // start before taking any grant.
    let intruder = fleet
        .host_command(0, "intruder")
        .env("MMORPG_HOST_ID", "routing-intruder")
        .env("MMORPG_PORT", port(true).to_string())
        .env("MMORPG_TRANSFER_LINK", format!("127.0.0.1:{}", port(false)))
        .status()
        .unwrap();
    assert!(!intruder.success());
    let refusal = std::fs::read_to_string(fleet.directory.0.join("intruder.stderr")).unwrap();
    assert!(
        refusal.contains("not placed on this host"),
        "the intruder was refused for its placement: {refusal}"
    );

    // Walking through the seam: the client follows the directory, not the notice, to East
    // once the transfer reached its cutover there.
    let notice = redirected(&source, None).await;
    assert_eq!((notice.zone_id, notice.destination), (WEST, EAST));
    let route = resolve_until(&client, &alice, &walker, |answer| {
        served(answer, EAST, &fleet.url(1))
    })
    .await
    .unwrap();
    assert_eq!(route.url, notice.route);
    let first_epoch = route.epoch;
    let destination = join(&endpoint, &route, &walker).await;
    arrived(&destination, EAST).await;
    drop(source);

    // East dies: its heartbeat lapses and the stale route is refused, never handed out.
    drop(destination);
    drop(east);
    resolve_until(&client, &alice, &walker, |answer| {
        refused(answer, "host-unavailable")
    })
    .await
    .unwrap_err();
    // Its restart serves the zone under the next epoch; the client rejoins its character.
    let east = fleet.start(1, true);
    let route = resolve_until(&client, &alice, &walker, |answer| {
        served(answer, EAST, &fleet.url(1))
    })
    .await
    .unwrap();
    assert!(route.epoch > first_epoch, "a restart serves a newer epoch");
    let rejoined = join(&endpoint, &route, &walker).await;
    arrived(&rejoined, EAST).await;
    let restarted_epoch = route.epoch;

    // An explicit relocation of East's zone: only from its current host; while the old host
    // still holds the grant the zone is unrouted; once it stopped, the new host serves it.
    let wrong = fleet.routes(&[
        "place",
        &EAST.get().to_string(),
        "routing-east-2",
        "--from",
        "routing-west",
        "--actor",
        "ops",
        "--reason",
        "test",
    ]);
    assert!(!wrong.status.success());
    let moved = fleet.routes(&[
        "place",
        &EAST.get().to_string(),
        "routing-east-2",
        "--from",
        "routing-east",
        "--actor",
        "ops",
        "--reason",
        "relocation test",
    ]);
    assert!(
        moved.status.success(),
        "{}",
        String::from_utf8_lossy(&moved.stderr)
    );
    resolve_until(&client, &alice, &walker, |answer| {
        refused(answer, "relocating")
    })
    .await
    .unwrap_err();
    drop(rejoined);
    east.stop();
    let _east_2 = fleet.start(2, false);
    let route = resolve_until(&client, &alice, &walker, |answer| {
        served(answer, EAST, &fleet.url(2))
    })
    .await
    .unwrap();
    assert_eq!(route.host, "routing-east-2");
    assert!(route.epoch > restarted_epoch);
    let relocated = join(&endpoint, &route, &walker).await;
    arrived(&relocated, EAST).await;

    // Teleporting by waystone from the relocated zone to West: the traveller, saved at East's
    // stone, is routed to East's new host, and its route moves with its lease to West.
    let route = resolve_until(&client, &alice, &traveller, |answer| {
        served(answer, EAST, &fleet.url(2))
    })
    .await
    .unwrap();
    let source = join(&endpoint, &route, &traveller).await;
    let notice = redirected(
        &source,
        Some(ZoneCommand::UseWaystone {
            waystone: SEAM_TEST_WEST,
        }),
    )
    .await;
    assert_eq!((notice.zone_id, notice.destination), (EAST, WEST));
    let route = resolve_until(&client, &alice, &traveller, |answer| {
        served(answer, WEST, &fleet.url(0))
    })
    .await
    .unwrap();
    let back = join(&endpoint, &route, &traveller).await;
    arrived(&back, WEST).await;
    drop((relocated, source));

    // Bob's own character resolves for bob, until the operator revokes his sign-ins.
    assert!(served(
        &client.resolve(Some(&bob), Some(&bobs)).await,
        WEST,
        &fleet.url(0)
    ));
    let url = fleet.database.url.clone();
    tokio::task::spawn_blocking(move || {
        PostgresRoster::connect(&url, Duration::from_secs(5))
            .unwrap()
            .set_status(
                &AccountId::new(ISSUER, "bob").unwrap(),
                AccountStatus {
                    blocked: false,
                    revoked_before: Some(unix_now()),
                },
            )
            .unwrap();
    })
    .await
    .unwrap();
    assert!(refused(
        &client.resolve(Some(&bob), Some(&bobs)).await,
        "account-refused"
    ));
    drop(back);
    drop(west);
}
