#![cfg(feature = "postgres")]
//! The hosted multiplayer and recovery journey (#1524): two players on one real durable
//! Greyhaven host (`mmorpg-zone-host` on the trusted-LAN PostgreSQL store, playtest
//! diagnostics on) form a party over party control, share *Rats in the Granary*'s kill
//! credit, mark the moment for #1496's capture and run the replay tooling on its private
//! replay slice, then lose the host to `SIGKILL`. After the restart both claim their characters
//! again and find the committed kill, the party and the shared credit going on.
//!
//! The crash keeps what the last committed snapshot held (ADR 0023), whichever crash-loss
//! policy the host runs: the test waits for both committed records to carry the kill before
//! it kills the host, and asserts nothing about the window after that snapshot.
//!
//! Needs `MMORPG_CHARACTERS_POSTGRES_URL` (a login that may create databases); each run uses
//! a database of its own. Without it the test does nothing. With
//! `MMORPG_JOURNEY_ARTIFACTS=DIR` it copies the incident bundle, the replay answer and the
//! exported slice there for review.
mod support;

use std::{
    path::{Path, PathBuf},
    process::{Child, Command},
    time::Duration,
};

use game_server::{SnapshotReassembler, WELCOME_BYTES, Welcome};
use mmorpg_characters::{CharacterStore, PostgresEntries};
use mmorpg_core::{
    CharacterId, CharacterLocation, CharacterRecord, ClassChoice, EntityKind, EntityRef,
    PLAYER_HALF_EXTENTS_UNITS, PartyRefusal, PlayerClass, QuestEntry, QuestId, Sex, ZoneCommand,
    ZoneSimulation, ZoneSnapshot,
};
use mmorpg_greyhaven::{GREYHAVEN_ZONE, greyhaven_vale};
use mmorpg_protocol::party::{PartyRequest, decode_party_reply};
use wtransport::{ClientConfig, Connection, Endpoint, Identity};

const CLASS: ClassChoice = ClassChoice {
    class: PlayerClass::Warden,
    sex: Sex::Female,
};
/// *Rats in the Granary*: defeat eight Grain Rats.
const RATS: QuestId = QuestId::new(30);

struct Directory(PathBuf);
impl Drop for Directory {
    fn drop(&mut self) {
        if std::thread::panicking() {
            eprintln!("party journey logs: {}", self.0.display());
            return;
        }
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Process(Child);
impl Drop for Process {
    fn drop(&mut self) {
        if self.0.try_wait().ok().flatten().is_none() {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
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

/// One durable Greyhaven host's settings, storage and client endpoint.
struct Host {
    database: support::Database,
    directory: Directory,
    cert: PathBuf,
    key: PathBuf,
    port: u16,
    link: u16,
    endpoint: Endpoint<wtransport::endpoint::endpoint_side::Client>,
    run: u128,
}

impl Host {
    async fn new() -> Option<Self> {
        let database = support::Database::create("mmorpg_party_journey")?;
        let run = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let directory = Directory(
            std::env::temp_dir().join(format!("mmorpg-party-journey-{}-{run}", std::process::id())),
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
        .unwrap();
        Some(Self {
            database,
            directory,
            cert,
            key,
            port: port(true),
            link: port(false),
            endpoint,
            run,
        })
    }

    fn path(&self, name: &str) -> PathBuf {
        self.directory.0.join(name)
    }

    fn route(&self) -> String {
        format!(
            "https://127.0.0.1:{}/game/matches/zone-{}",
            self.port,
            GREYHAVEN_ZONE.get()
        )
    }

    fn character(&self, name: &str) -> CharacterId {
        CharacterId::new(format!("{name}-{}", self.run)).unwrap()
    }

    /// Starts the host; a restart vouches that the previous process stopped.
    fn start(&self, restart: bool) -> Process {
        let log = self.path(if restart { "restart.log" } else { "first.log" });
        let mut command = Command::new(env!("CARGO_BIN_EXE_mmorpg-zone-host"));
        command
            .env_remove("MMORPG_CHARACTER_DIR")
            .env_remove("MMORPG_RECOVERY_DIR")
            .env_remove("MMORPG_PERSISTENCE_MODE")
            .env_remove("MMORPG_CRASH_AT")
            .env_remove("MMORPG_CONFIRM_SOURCE_STOPPED")
            .env("MMORPG_HANDOFF_DATABASE_URL", &self.database.url)
            .env("MMORPG_HOST_ID", "party-journey")
            .env("MMORPG_ZONE_IDS", GREYHAVEN_ZONE.get().to_string())
            .env("MMORPG_PORT", self.port.to_string())
            .env("MMORPG_STATUS_PORT", "0")
            .env("MMORPG_DRAIN_GRACE_MS", "0")
            // A crashed session's unit leaves its recovered zone after half a second.
            .env("MMORPG_RECONNECT_GRACE_TICKS", "30")
            // Snapshots every half second, so the kill reaches the store soon.
            .env("MMORPG_CHECKPOINT_INTERVAL_TICKS", "30")
            .env("MMORPG_CERT_PEM", &self.cert)
            .env("MMORPG_KEY_PEM", &self.key)
            .env("MMORPG_CHECKPOINT_DIR", self.path("checkpoints"))
            // The default crash-loss policy, `selective` (#1581), logs to the host's own disk.
            .env_remove("MMORPG_CRASH_LOSS")
            .env("MMORPG_WAL_DIR", self.path("wal"))
            .env("MMORPG_TRANSFER_LINK", format!("127.0.0.1:{}", self.link))
            .env("MMORPG_OPERATOR_DIR", self.path("operator"))
            .env("MMORPG_DIAGNOSTICS_DIR", self.path("diagnostics"))
            .env("MMORPG_DIAGNOSTICS_AUTO", "0")
            .env("MMORPG_DIAGNOSTICS_CPU_STACKS", "0")
            .env("MMORPG_DIAGNOSTICS_REPLAY", "1");
        if restart {
            command.env("MMORPG_CONFIRM_SOURCE_STOPPED", "1");
        }
        Process(
            command
                .stdout(std::fs::File::create(&log).unwrap())
                .stderr(std::fs::File::create(log.with_extension("stderr")).unwrap())
                .spawn()
                .unwrap(),
        )
    }

    /// `mmorpg-zone-host ARGS` on this host's machine, its standard output.
    fn tool(&self, arguments: &[&std::ffi::OsStr]) -> String {
        let output = Command::new(env!("CARGO_BIN_EXE_mmorpg-zone-host"))
            .args(arguments)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "mmorpg-zone-host {arguments:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    }
}

/// A level 5 Warden beside a Grain Rat's spawn with *Rats in the Granary* taken: the
/// chain before it (*The Wolfrun Cart*, *The Missing Farmhand*, *Marauders in the Fields*,
/// *The Hamlets*) turned in, as a recovered quest log must show.
fn record(id: &CharacterId, at: [i32; 2]) -> CharacterRecord {
    let content = greyhaven_vale::content();
    let mut simulation = ZoneSimulation::with_content(GREYHAVEN_ZONE, content.clone()).unwrap();
    simulation.create_character(1, CLASS).unwrap();
    // The chain leaves a level 5 character; full health at that level, no experience yet.
    let mut state = simulation.snapshot().unwrap();
    state.players[0].combat.level = 5;
    state.players[0].combat.health = mmorpg_core::unit::player_max_health(5);
    let simulation = ZoneSimulation::from_snapshot(state, content).unwrap();
    let mut record = simulation.capture_character(1, id.clone()).unwrap();
    record.location = CharacterLocation {
        zone_id: GREYHAVEN_ZONE,
        position: [
            at[0],
            simulation.content().definition().ground_at(at[0], at[1])
                + PLAYER_HALF_EXTENTS_UNITS[1],
            at[1],
        ],
        facing: 0,
    };
    record
        .quests
        .completed
        .extend([1, 3, 4, 29].map(QuestId::new));
    record.quests.entries.push(QuestEntry {
        quest: RATS,
        progress: [0; 3],
    });
    record
}

async fn seed(url: &str, records: Vec<CharacterRecord>) {
    let url = url.to_owned();
    tokio::task::spawn_blocking(move || {
        let mut store =
            CharacterStore::new(PostgresEntries::connect(&url, Duration::from_secs(5)).unwrap());
        for record in records {
            let lease = store
                .acquire(
                    &record.character_id,
                    mmorpg_characters::LeaseHolder {
                        zone_id: GREYHAVEN_ZONE,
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
async fn committed(url: &str, id: &CharacterId) -> mmorpg_characters::Committed {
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

/// One player's session: its connection, welcome and latest projection.
struct Player {
    connection: Connection,
    welcome: Welcome,
    reassembler: SnapshotReassembler,
    sequence: u32,
    view: Option<ZoneSnapshot>,
}

impl Player {
    /// Connects once the host serves and claims `id`, retrying while a crashed session of
    /// the character still holds it.
    async fn join(host: &Host, id: &CharacterId, name: &str) -> Self {
        let (connection, welcome) = tokio::time::timeout(Duration::from_secs(30), async {
            loop {
                if let Ok(connection) = host.endpoint.connect(host.route()).await {
                    let mut stream = connection.accept_uni().await.unwrap();
                    let mut bytes = [0; WELCOME_BYTES];
                    stream.read_exact(&mut bytes).await.unwrap();
                    return (connection, game_server::decode_welcome(&bytes).unwrap());
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        })
        .await
        .expect("the host serves");
        assert!(control(&connection, &[1, 0]).await.accepted);
        let mut claim = vec![1, 1, u8::try_from(CLASS.appearance()).unwrap()];
        claim.extend_from_slice(id.as_str().as_bytes());
        let mut claimed = false;
        for _ in 0..100 {
            if control(&connection, &claim).await.accepted {
                claimed = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(claimed, "the claim of {} succeeded", id.as_str());
        let player = Self {
            connection,
            welcome,
            reassembler: SnapshotReassembler::new(),
            sequence: 0,
            view: None,
        };
        assert_eq!(
            player
                .party(&PartyRequest::Hello { name: name.into() })
                .await,
            Ok(())
        );
        player
    }

    async fn party(&self, request: &PartyRequest) -> Result<(), PartyRefusal> {
        let reply = control(&self.connection, &request.encode().unwrap()).await;
        assert!(reply.accepted, "the host offers parties");
        decode_party_reply(&reply.payload).unwrap()
    }

    /// [`Self::party`], retried while the party service has not yet bound this character or
    /// the one the request names (it reconciles every 100 ms after a claim).
    async fn party_when_bound(&self, request: &PartyRequest) -> Result<(), PartyRefusal> {
        for _ in 0..50 {
            match self.party(request).await {
                Err(PartyRefusal::Unavailable | PartyRefusal::NotFound) => {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
                answer => return answer,
            }
        }
        Err(PartyRefusal::Unavailable)
    }

    fn send(&mut self, command: ZoneCommand) {
        self.sequence += 1;
        let payload = mmorpg_protocol::encode_command(command);
        let _ = self
            .connection
            .send_datagram(game_server::encode_command(self.sequence, &payload).unwrap());
    }

    /// The next projection the session receives.
    async fn next(&mut self) -> &ZoneSnapshot {
        loop {
            let datagram = self.connection.receive_datagram().await.unwrap();
            if let Some(frame) = self.reassembler.accept(&datagram).unwrap() {
                let view = mmorpg_protocol::decode_snapshot(&frame.payload).unwrap();
                // Sheets travel on change: keep the last one of each.
                let previous = self.view.take();
                self.view = Some(merge(previous, view));
                return self.view.as_ref().unwrap();
            }
        }
    }

    /// Waits up to `seconds` for a projection where `done` holds.
    async fn until(
        &mut self,
        what: &str,
        seconds: u64,
        done: impl Fn(&ZoneSnapshot) -> bool,
    ) -> ZoneSnapshot {
        tokio::time::timeout(Duration::from_secs(seconds), async {
            loop {
                let view = self.next().await;
                if done(view) {
                    return view.clone();
                }
            }
        })
        .await
        .unwrap_or_else(|_| panic!("{what}: last view {:?}", self.view.as_ref().map(brief)))
    }

    /// Runs to the creature `rat` and swings at it until `done` holds for this player.
    async fn fight(&mut self, rat: u32, done: impl Fn(&ZoneSnapshot) -> bool) {
        let unit = EntityRef::new(EntityKind::Creature, rat);
        self.send(ZoneCommand::SelectTarget(Some(unit)));
        let mut last_swing = 0;
        let (mut walking, mut aim) = (0_i8, 0_u16);
        let mut seen = String::from("never seen");
        let mut heard = std::collections::BTreeSet::new();
        let fought = tokio::time::timeout(Duration::from_secs(120), async {
            loop {
                let view = self.next().await.clone();
                if done(&view) {
                    self.send(ZoneCommand::Move {
                        forward: 0,
                        strafe: 0,
                        facing: view.entities[0].facing,
                    });
                    return;
                }
                heard.extend(view.events.iter().map(|event| format!("{event:?}")));
                let me = view.entities[0].position;
                let Some(foe) = view.entities.iter().find(|e| e.entity() == unit) else {
                    continue;
                };
                seen = format!(
                    "tick {} me {me:?} foe {:?} health {}% events {:?}",
                    view.tick, foe.position, foe.health_percent, view.events
                );
                let [dx, dz] = [
                    f64::from(foe.position[0] - me[0]),
                    f64::from(foe.position[2] - me[2]),
                ];
                let facing =
                    ((dx.atan2(dz) / std::f64::consts::TAU).rem_euclid(1.0) * 65_536.0) as u16;
                // Within a sword's reach (#1249: 1.55 m centre to centre) it stands and swings,
                // stepping in when the rat runs and back when it crowds the blade.
                let range = dx.hypot(dz);
                let forward = if range > 140.0 {
                    1
                } else if range < 70.0 {
                    -1
                } else {
                    0
                };
                // A held move changes only when it must, as a player's keys would.
                if forward != walking || (forward != 0 && aim.abs_diff(facing) > 1_024) {
                    (walking, aim) = (forward, facing);
                    self.send(ZoneCommand::Move {
                        forward,
                        strafe: 0,
                        facing,
                    });
                }
                if forward == 0 && view.tick >= last_swing + 30 {
                    last_swing = view.tick;
                    self.send(ZoneCommand::Swing { facing, aim: None });
                }
            }
        })
        .await;
        assert!(
            fought.is_ok(),
            "the fight with creature {rat} ended: {seen}; events {heard:?}"
        );
    }
}

/// `view` with the sheets it left out filled from `previous` (they travel on change).
fn merge(previous: Option<ZoneSnapshot>, mut view: ZoneSnapshot) -> ZoneSnapshot {
    if let Some(previous) = previous {
        if view.quests.is_none() {
            view.quests = previous.quests;
        }
        if view.party.is_none() {
            view.party = previous.party;
        }
    }
    view
}

fn brief(view: &ZoneSnapshot) -> String {
    format!(
        "tick {} at {:?} health {} quests {:?} party {:?}",
        view.tick,
        view.entities.first().map(|e| e.position),
        view.viewer.health,
        view.quests.as_ref().map(|q| &q.entries),
        view.party
            .as_ref()
            .map(|p| (p.roster.is_some(), p.invite.is_some()))
    )
}

fn rats_killed(view: &ZoneSnapshot) -> Option<u8> {
    view.quests
        .as_ref()?
        .entries
        .iter()
        .find(|entry| entry.quest == RATS)
        .map(|entry| entry.progress[0])
}

/// The Grain Rats `view` shows, for a failure message.
fn rats(view: &ZoneSnapshot) -> String {
    let rats: Vec<_> = view
        .entities
        .iter()
        .filter(|unit| unit.appearance == greyhaven_vale::units::templates::GRAIN_RAT.get())
        .map(|unit| (unit.id, unit.position, unit.health_percent))
        .collect();
    format!("me {:?}, rats {rats:?}", view.entities[0].position)
}

/// The nearest living Grain Rat in `view` other than `except`, at about the viewer's height.
fn reachable_rat(view: &ZoneSnapshot, except: Option<u32>) -> Option<u32> {
    let me = view.entities[0].position;
    view.entities
        .iter()
        .filter(|unit| {
            unit.kind == EntityKind::Creature
                && unit.appearance == greyhaven_vale::units::templates::GRAIN_RAT.get()
                && unit.health_percent > 0
                && Some(unit.id) != except
                && (unit.position[1] - me[1]).abs() < 150
        })
        .min_by_key(|unit| {
            let [dx, dz] = [unit.position[0] - me[0], unit.position[2] - me[2]];
            i64::from(dx).pow(2) + i64::from(dz).pow(2)
        })
        .map(|unit| unit.id)
}

fn in_party_of_two(view: &ZoneSnapshot) -> bool {
    view.party
        .as_ref()
        .and_then(|party| party.roster.as_ref())
        .is_some_and(|roster| roster.members.len() == 2)
}

/// Waits up to `seconds` for a file under `directory` whose path ends with `suffix`.
fn find(directory: &Path, suffix: &str, seconds: u64) -> PathBuf {
    for _ in 0..seconds * 10 {
        let mut pending = vec![directory.to_owned()];
        while let Some(at) = pending.pop() {
            for entry in std::fs::read_dir(&at).into_iter().flatten().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    pending.push(path);
                } else if path.to_string_lossy().ends_with(suffix) {
                    return path;
                }
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    panic!("no {suffix} under {}", directory.display());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_party_shares_a_kill_marks_it_replays_it_and_keeps_it_through_a_host_crash() {
    let Some(host) = Host::new().await else {
        return;
    };
    let content = greyhaven_vale::content();
    // Two Wardens by the first Grain Rat spawn in the catalogue, among Millbrook's rats.
    let [x, z] = content
        .creature_spawns()
        .iter()
        .find(|spawn| spawn.template == greyhaven_vale::units::templates::GRAIN_RAT)
        .expect("Greyhaven has Grain Rats")
        .position;
    let (ashe, brin) = (host.character("ashe"), host.character("brin"));
    seed(
        &host.database.url,
        vec![
            record(&ashe, [x - 250, z]),
            record(&brin, [x - 250, z + 150]),
        ],
    )
    .await;
    let mut serving = host.start(false);
    let mut leader = Player::join(&host, &ashe, "Ashe").await;
    let mut mate = Player::join(&host, &brin, "Brin").await;

    // The party forms over party control, once the service has bound both characters; an
    // invite to nobody is refused.
    let invite_mate = PartyRequest::InvitePlayer {
        player: mate.welcome.player_id,
    };
    assert_eq!(leader.party_when_bound(&invite_mate).await, Ok(()));
    assert_eq!(
        leader
            .party(&PartyRequest::InviteName {
                name: "Nobody".into()
            })
            .await,
        Err(PartyRefusal::NotFound)
    );
    let invited = mate
        .until("the invite", 10, |view| {
            view.party.as_ref().is_some_and(|p| p.invite.is_some())
        })
        .await;
    let invite = invited.party.unwrap().invite.unwrap();
    assert_eq!(invite.from, "Ashe");
    assert_eq!(
        mate.party_when_bound(&PartyRequest::Accept {
            invite: invite.invite
        })
        .await,
        Ok(())
    );
    leader
        .until("the leader's party", 10, in_party_of_two)
        .await;
    let before = mate.until("the mate's party", 10, in_party_of_two).await;
    assert_eq!(rats_killed(&before), Some(0));

    // Both fight one rat. Alone, only its tapper would earn the kill, so two credits from the
    // one kill are the party's share (Atlas 5.4.5).
    let here = leader.until("the leader's view", 10, |_| true).await;
    let rat = reachable_rat(&here, None)
        .unwrap_or_else(|| panic!("no Grain Rat in reach: {}", rats(&here)));
    let one = |view: &ZoneSnapshot| rats_killed(view) == Some(1);
    tokio::join!(leader.fight(rat, one), mate.fight(rat, one));
    let shared = mate.until("the shared kill credit", 10, one).await;
    let experience = shared.viewer.experience;
    assert!(experience > 0, "the kill's experience is shared");

    // #1496's loop: mark the moment, wait for the bundle and the private replay slice, and
    // reproduce the zone's simulation from it with the existing replay tooling.
    let operator = host.path("operator");
    let diagnostics = host.path("diagnostics");
    host.tool(&[
        "--operator".as_ref(),
        operator.as_os_str(),
        "mark".as_ref(),
        "party-kill-credit".as_ref(),
    ]);
    let summary = find(&diagnostics, "-manual/summary.json", 40);
    let summary_text = std::fs::read_to_string(&summary).unwrap();
    let summary_json: serde_json::Value = serde_json::from_str(&summary_text).unwrap();
    assert!(summary_text.contains("party-kill-credit"), "the label");
    for private in [ashe.as_str(), brin.as_str(), "Ashe", "Brin"] {
        assert!(
            !summary_text.contains(private),
            "the bundle names {private}"
        );
    }
    let slice = find(&diagnostics, "-zone-1.slice", 40);
    let replayed = host.tool(&["--replay".as_ref(), slice.as_os_str()]);
    let answer: serde_json::Value = serde_json::from_str(&replayed).unwrap();
    assert_eq!(answer["zone"], GREYHAVEN_ZONE.get(), "{answer:#}");
    // A slice is a recent baseline and every input the zone accepted after it, which the
    // storage worker records under MMORPG_DIAGNOSTICS_REPLAY=1 whatever the crash-loss policy
    // (#1583): the party's fight replays to the live zone's canonical state.
    let slices = &summary_json["reproduction"]["deterministic"]["slices"];
    assert_eq!(slices["slices"][0]["replayableInputs"], true, "{slices:#}");
    assert!(answer["records"].as_u64() > Some(1), "{answer:#}");
    assert_eq!(answer["sameCanonicalState"], true, "{answer:#}");
    let export = host.path("exported.slice");
    let manifest = host.tool(&[
        "--replay-export".as_ref(),
        slice.as_os_str(),
        export.as_os_str(),
    ]);
    let manifest_json: serde_json::Value = serde_json::from_str(&manifest).unwrap();
    let contents = &manifest_json["contents"];
    assert!(
        contents["commands"].as_u64() > Some(0),
        "the slice holds the fight's commands: {contents:#}"
    );
    if let Ok(keep) = std::env::var("MMORPG_JOURNEY_ARTIFACTS") {
        let keep = PathBuf::from(keep);
        std::fs::create_dir_all(&keep).unwrap();
        std::fs::write(keep.join("summary.json"), &summary_text).unwrap();
        std::fs::write(keep.join("replay.json"), &replayed).unwrap();
        std::fs::write(keep.join("export-manifest.json"), &manifest).unwrap();
        std::fs::copy(&export, keep.join("exported.slice")).unwrap();
    }
    eprintln!("incident {} replayed: {answer}", summary_json["trigger"]);

    // The kill reaches the store with a snapshot; then the host dies without stopping.
    for id in [&ashe, &brin] {
        let mut stored = 0;
        for _ in 0..100 {
            let record = committed(&host.database.url, id).await.record;
            stored = record
                .quests
                .entry(RATS)
                .map_or(0, |entry| entry.progress[0]);
            if stored == 1 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert_eq!(stored, 1, "{}'s committed kill", id.as_str());
    }
    serving.0.kill().unwrap();
    serving.0.wait().unwrap();
    drop((leader, mate));

    // Recovery: both claim again and find the kill, its experience once, and their party.
    let _restarted = host.start(true);
    let mut leader = Player::join(&host, &ashe, "Ashe").await;
    let mut mate = Player::join(&host, &brin, "Brin").await;
    let recovered = mate
        .until("the recovered mate", 20, |view| {
            rats_killed(view).is_some() && in_party_of_two(view)
        })
        .await;
    assert_eq!(rats_killed(&recovered), Some(1));
    assert_eq!(recovered.viewer.experience, experience, "paid once");
    leader
        .until("the recovered leader", 20, in_party_of_two)
        .await;

    // The shared objective goes on: the next rat counts for both.
    let next = reachable_rat(&recovered, Some(rat)).expect("another Grain Rat in reach");
    // Both run to it this time; whoever taps it, both are credited once.
    let two = |view: &ZoneSnapshot| rats_killed(view) == Some(2);
    tokio::join!(leader.fight(next, two), mate.fight(next, two));
    for player in [&leader, &mate] {
        assert!(control(&player.connection, &[1, 2]).await.accepted);
    }
    for id in [&ashe, &brin] {
        let stored = committed(&host.database.url, id).await;
        assert!(stored.leased_by.is_none(), "{} logged out", id.as_str());
        assert_eq!(stored.record.quests.entry(RATS).unwrap().progress[0], 2);
    }
}
