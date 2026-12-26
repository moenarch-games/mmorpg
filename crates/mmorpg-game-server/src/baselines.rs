//! Stored baselines of a world hosted without a database (ADR 0026).
//!
//! game-server's recovery bundle (`recovery/`) is written only by a graceful stop and is
//! consumed as the next run starts serving. Between those two moments the world lives in
//! the files here: `<recovery>.baselines/<sequence>.baseline`. Each holds every zone of the
//! host as a recovery image: a baseline, and the inputs accepted after it.
//!
//! The host moves to a newer baseline every few seconds ([`Baselines::cut`]), which also
//! starts the runtime's own replay history again: neither a running host's memory nor the
//! bundle of a stopped one grows with the age of the world. It does so only from a state it
//! has just restored into a spare zone, because a live zone can be in a state its snapshot
//! does not restore from. Until such a state passes, the older baseline and the inputs after
//! it stay, and a replay goes through it like the live zone did.
//!
//! A file is written under another name, synced and renamed, and sealed with a SHA-256, so a
//! crash leaves whole older files and at most a leftover temporary one. [`restore`] starts
//! from the newest state that loads and says so when that is not the newest one there is; it
//! never starts a fresh world over a saved one.
use crate::character_admission::StoredCharacter;
use crate::{ZoneGameServerAdapter, match_zone};
use game_server::{
    GameSimulation, LiveMatchHost, MatchId, PlayerId, PreparedLiveMatchHost, ReconnectToken,
    RecoverableSession, RecoveryImage, ReplayLog, ReplayRecord, SessionRecoverySnapshot,
    SimulationSnapshot,
};
use mmorpg_core::{CharacterId, CharacterRecord};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

type Failure = Box<dyn std::error::Error + Send + Sync>;
type Result<T> = std::result::Result<T, Failure>;
/// Per character each zone holds, the store revision its record is at.
pub(crate) type Revisions = BTreeMap<(MatchId, PlayerId), u64>;
/// Sessions of a baseline whose characters' records moved on after it, with the store
/// revision the baseline knew.
pub(crate) type Ended = Revisions;

/// Reads a character's stored revision and record.
pub(crate) type Committed<'a> =
    dyn Fn(&CharacterId) -> std::result::Result<Option<(u64, CharacterRecord)>, String> + Sync + 'a;

/// How often a host stores the world while a session is in it: with every pass that saves
/// the characters, so a crash takes the world and its characters back together.
pub(crate) const INTERVAL: Duration = Duration::from_secs(1);
/// How often it does while nobody is there: only the world itself moves on.
const EMPTY_INTERVAL: Duration = Duration::from_secs(10);
/// How often it moves to a newer baseline: what a start then replays at most.
const CUT_INTERVAL: Duration = Duration::from_secs(10);
/// It does so earlier once the history holds this many records (many busy players), because
/// each pass copies the history while it holds the zone.
const CUT_RECORDS: usize = 8_000;
/// The most a host writes on average. Only a history that cannot be cut reaches it.
const BYTES_PER_SECOND: u64 = 1024 * 1024;
/// The newest files kept, besides the newest one known to load.
const NEWEST_KEPT: usize = 2;

const MAGIC: &[u8; 4] = b"MWBL";
const VERSION: u8 = 1;
const PREFIX_BYTES: usize = 4 + 1 + 4;
const CHECKSUM_BYTES: usize = 32;
const EXTENSION: &str = "baseline";

#[derive(Serialize, Deserialize)]
struct Header {
    zones: Vec<HeaderZone>,
    /// [`bundle_digest`] of the recovery bundle this baseline was carried over from: that
    /// bundle holds nothing this file does not.
    source: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct HeaderZone {
    id: String,
    bytes: usize,
    /// Per stored character of the zone, the revision its record had in the character
    /// store. The pass that stored the baseline then wrote at most one more.
    revisions: BTreeMap<PlayerId, u64>,
}

/// One baseline file.
struct Baseline {
    images: BTreeMap<MatchId, Vec<u8>>,
    revisions: Revisions,
    source: Option<String>,
}

fn sibling(recovery: &Path, suffix: &str) -> PathBuf {
    let mut name = recovery
        .file_name()
        .map_or_else(|| "recovery".into(), std::ffi::OsStr::to_os_string);
    name.push(suffix);
    recovery.with_file_name(name)
}

/// Where a host recovering from `recovery` keeps its baselines: beside the recovery
/// directory, which the shared recovery host owns whole.
fn directory_for(recovery: &Path) -> PathBuf {
    sibling(recovery, ".baselines")
}

/// Everything of a saved world beside `recovery` itself, for the owner's archive (#1600).
pub(crate) fn saved_beside(recovery: &Path) -> [PathBuf; 3] {
    [
        directory_for(recovery),
        aside(recovery),
        sibling(recovery, ".consumed"),
    ]
}

/// Whether a world is saved at `recovery`, as a bundle or as a baseline.
pub(crate) fn saved(recovery: &Path) -> io::Result<bool> {
    Ok(exists(recovery)? || exists(&aside(recovery))? || !files(recovery)?.is_empty())
}

/// Where a bundle waits while a start tries a baseline in its place.
fn aside(recovery: &Path) -> PathBuf {
    sibling(recovery, ".aside")
}

fn exists(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

/// The baseline files of `recovery` by sequence.
fn files(recovery: &Path) -> io::Result<BTreeMap<u64, PathBuf>> {
    let entries = match fs::read_dir(directory_for(recovery)) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
        Err(error) => return Err(error),
    };
    let mut found = BTreeMap::new();
    for entry in entries {
        let path = entry?.path();
        if path.extension().is_some_and(|name| name == EXTENSION)
            && let Some(sequence) = path
                .file_stem()
                .and_then(|name| name.to_str())
                .and_then(|name| name.parse().ok())
        {
            found.insert(sequence, path);
        }
    }
    Ok(found)
}

fn sync_directory(path: &Path) -> io::Result<()> {
    File::open(path)?.sync_all()
}

fn sync_parent(path: &Path) -> io::Result<()> {
    match path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        Some(parent) => sync_directory(parent),
        None => sync_directory(Path::new(".")),
    }
}

/// Owner-only: an image holds the sessions' reconnect tokens.
fn write_synced(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Identifies the zones' images of the recovery bundle in `directory`.
fn bundle_digest(directory: &Path) -> Result<String> {
    Ok(Baseline::placed(directory)?.digest())
}

impl Baseline {
    /// The zones' images of the recovery bundle in `directory`.
    fn placed(directory: &Path) -> Result<Self> {
        let mut images = BTreeMap::new();
        for entry in fs::read_dir(directory)? {
            let path = entry?.path();
            if path.extension().is_some_and(|name| name == "recovery")
                && let Some(id) = path.file_stem().and_then(|name| name.to_str())
            {
                let id = MatchId::new(id).map_err(|error| error.to_string())?;
                images.insert(id, fs::read(&path)?);
            }
        }
        Ok(Self {
            images,
            revisions: Revisions::new(),
            source: None,
        })
    }

    fn digest(&self) -> String {
        let mut digest = Sha256::new();
        for (id, image) in &self.images {
            digest.update((id.as_str().len() as u64).to_be_bytes());
            digest.update(id.as_str());
            digest.update((image.len() as u64).to_be_bytes());
            digest.update(image);
        }
        hex(&digest.finalize())
    }

    fn encode(&self) -> Result<Vec<u8>> {
        let header = serde_json::to_vec(&Header {
            zones: self
                .images
                .iter()
                .map(|(id, image)| HeaderZone {
                    id: id.as_str().to_owned(),
                    bytes: image.len(),
                    revisions: self
                        .revisions
                        .iter()
                        .filter(|((zone, _), _)| zone == id)
                        .map(|((_, player), revision)| (*player, *revision))
                        .collect(),
                })
                .collect(),
            source: self.source.clone(),
        })?;
        let mut bytes = Vec::with_capacity(
            PREFIX_BYTES
                + header.len()
                + self.images.values().map(Vec::len).sum::<usize>()
                + CHECKSUM_BYTES,
        );
        bytes.extend_from_slice(MAGIC);
        bytes.push(VERSION);
        bytes.extend_from_slice(&u32::try_from(header.len())?.to_be_bytes());
        bytes.extend_from_slice(&header);
        for image in self.images.values() {
            bytes.extend_from_slice(image);
        }
        let checksum = Sha256::digest(&bytes);
        bytes.extend_from_slice(&checksum);
        Ok(bytes)
    }

    /// Fails for a file that is cut off, changed or of another version.
    fn read(path: &Path) -> Result<Self> {
        let bytes = fs::read(path)?;
        let (body, checksum) = bytes
            .len()
            .checked_sub(CHECKSUM_BYTES)
            .filter(|body| *body >= PREFIX_BYTES)
            .map(|body| bytes.split_at(body))
            .ok_or("the baseline file is cut off")?;
        if &body[..4] != MAGIC {
            return Err("not a baseline file".into());
        }
        if Sha256::digest(body).as_slice() != checksum {
            return Err("the baseline file is damaged or cut off".into());
        }
        if body[4] != VERSION {
            return Err(format!("unsupported baseline version {}", body[4]).into());
        }
        let header = u32::from_be_bytes([body[5], body[6], body[7], body[8]]) as usize;
        let body = &body[PREFIX_BYTES..];
        let (header, mut rest) = body
            .split_at_checked(header)
            .ok_or("the baseline header is cut off")?;
        let header: Header = serde_json::from_slice(header)?;
        let mut baseline = Self {
            images: BTreeMap::new(),
            revisions: BTreeMap::new(),
            source: header.source,
        };
        for zone in header.zones {
            let id = MatchId::new(&zone.id).map_err(|error| error.to_string())?;
            let (image, tail) = rest
                .split_at_checked(zone.bytes)
                .ok_or("a baseline image is cut off")?;
            rest = tail;
            baseline.revisions.extend(
                zone.revisions
                    .into_iter()
                    .map(|(player, revision)| ((id.clone(), player), revision)),
            );
            baseline.images.insert(id, image.to_vec());
        }
        Ok(baseline)
    }

    fn decoded(&self) -> Result<BTreeMap<MatchId, RecoveryImage>> {
        self.images
            .iter()
            .map(|(id, image)| Ok((id.clone(), RecoveryImage::decode(image)?)))
            .collect()
    }

    /// Writes this baseline as game-server's own recovery bundle at `recovery`.
    fn place(&self, recovery: &Path) -> Result<()> {
        let temporary = sibling(recovery, ".tmp");
        if exists(&temporary)? {
            fs::remove_dir_all(&temporary)?;
        }
        fs::create_dir_all(&temporary)?;
        let mut manifest = format!("GSHR {}\n", game_server::HOST_RECOVERY_BUNDLE_VERSION);
        for (id, image) in &self.images {
            manifest.push_str(id.as_str());
            manifest.push('\n');
            write_synced(&temporary.join(format!("{id}.recovery")), image)?;
        }
        write_synced(&temporary.join("manifest"), manifest.as_bytes())?;
        sync_directory(&temporary)?;
        fs::rename(&temporary, recovery)?;
        sync_parent(recovery)?;
        Ok(())
    }

    fn tick(&self) -> String {
        self.decoded().map_or_else(
            |_| "unknown".into(),
            |images| {
                images
                    .iter()
                    .map(|(id, image)| format!("{id} at tick {}", image.current_tick))
                    .collect::<Vec<_>>()
                    .join(", ")
            },
        )
    }
}

fn stored_characters(id: &MatchId, state: &SimulationSnapshot) -> Result<Vec<StoredCharacter>> {
    let content = mmorpg_greyhaven::content_for_zone(match_zone(id)?);
    Ok(ZoneGameServerAdapter::decode_stored_snapshot(&state.payload, &content)?.1)
}

/// The sessions that cannot continue from a stored file: the character store wrote their
/// characters again after the pass that stored it, so the store's record is the newer one
/// (ADR 0023's rule). Taking the world back must not take those characters back.
fn ended(
    states: &BTreeMap<MatchId, SimulationSnapshot>,
    revisions: &Revisions,
    committed: &Committed<'_>,
) -> Result<Ended> {
    let mut ended = Ended::new();
    for (id, state) in states {
        for stored in stored_characters(id, state)? {
            let key = (id.clone(), stored.player);
            let known = revisions.get(&key).copied().unwrap_or(0);
            if let Some((revision, record)) = committed(&stored.record.character_id)?
                && revision > known.saturating_add(1)
                && record != stored.record
            {
                ended.insert(key, known);
            }
        }
    }
    Ok(ended)
}

async fn states(
    host: &LiveMatchHost<ZoneGameServerAdapter>,
    ids: &[MatchId],
) -> Result<BTreeMap<MatchId, SimulationSnapshot>> {
    let mut states = BTreeMap::new();
    for id in ids {
        let state = host.inspect(id, |runtime| runtime.snapshot()).await??;
        states.insert(id.clone(), state);
    }
    Ok(states)
}

/// Fails for a state a start could not restore from, or not exactly.
fn check_restores(id: &MatchId, state: &SimulationSnapshot) -> Result<()> {
    let zone = match_zone(id)?;
    let mut spare =
        ZoneGameServerAdapter::with_content(zone, mmorpg_greyhaven::content_for_zone(zone))?;
    spare.restore_checkpoint(state)?;
    if spare.snapshot()? != *state {
        return Err(format!("the state of {id} changes when it is restored").into());
    }
    Ok(())
}

/// `log` up to its last completed tick. A live log also ends in inputs accepted since,
/// which a recovery image cannot end on; nothing of theirs has been simulated.
///
/// The replay codec frames each record, after a magic and version, with its kind, tick and
/// body length. Decoding the cut log checks that this still holds.
fn whole_ticks(log: &ReplayLog) -> Result<ReplayLog> {
    let whole = log
        .records()
        .iter()
        .rposition(|record| {
            matches!(
                record,
                ReplayRecord::Baseline { .. }
                    | ReplayRecord::Checkpoint { .. }
                    | ReplayRecord::DigestCheckpoint { .. }
            )
        })
        .map_or(0, |last| last + 1);
    if whole == log.records().len() {
        return Ok(log.clone());
    }
    let bytes = log.encode()?;
    let mut end = 4 + 1;
    for _ in 0..whole {
        let length = bytes
            .get(end + 9..end + 13)
            .and_then(|field| field.try_into().ok())
            .map(u32::from_be_bytes)
            .ok_or("the replay framing changed")?;
        end += 13 + length as usize;
    }
    let cut = ReplayLog::decode(bytes.get(..end).ok_or("the replay framing changed")?)?;
    if cut.records() != &log.records()[..whole] {
        return Err("the replay framing changed".into());
    }
    Ok(cut)
}

/// The sessions at the end of `log`: those `known` when it was last cut, without the ones
/// removed since. Only the runtime knows the reconnect token of a session admitted since
/// then, so its slot is free again at once and its player enters anew, as the same character.
fn sessions_after(
    log: &ReplayLog,
    known: &SessionRecoverySnapshot,
) -> Result<SessionRecoverySnapshot> {
    let known_sessions: BTreeMap<_, _> = known
        .sessions
        .iter()
        .map(|session| (session.player_id, *session))
        .collect();
    let mut players = BTreeSet::new();
    let mut next_player_id = known.next_player_id;
    for record in log.records() {
        match record {
            ReplayRecord::Baseline { baseline } => {
                next_player_id = next_player_id.max(baseline.highest_player_id + 1);
                players.extend(baseline.players.iter().map(|player| player.player_id));
            }
            ReplayRecord::PlayerAdmitted { player_id, .. } => {
                next_player_id = next_player_id.max(player_id + 1);
                players.insert(*player_id);
            }
            ReplayRecord::PlayerRemoved { player_id, .. } => {
                players.remove(player_id);
            }
            _ => {}
        }
    }
    let sessions = players
        .into_iter()
        .map(|player_id| {
            if let Some(session) = known_sessions.get(&player_id) {
                return Ok(*session);
            }
            let mut token = [0; game_server::RECONNECT_TOKEN_BYTES];
            getrandom::fill(&mut token).map_err(|error| error.to_string())?;
            Ok(RecoverableSession {
                player_id,
                reconnect_token: ReconnectToken(token),
                connection_epoch: 1,
                remaining_grace_ticks: 0,
            })
        })
        .collect::<Result<_>>()?;
    Ok(SessionRecoverySnapshot {
        next_player_id,
        sessions,
    })
}

/// Takes a new baseline of every zone in `ids` between two ticks. The runtime's own replay
/// history starts again at it.
async fn capture(
    host: &LiveMatchHost<ZoneGameServerAdapter>,
    ids: &[MatchId],
) -> Result<BTreeMap<MatchId, RecoveryImage>> {
    let mut images = BTreeMap::new();
    for id in ids {
        images.insert(id.clone(), host.checkpoint(id).await?);
    }
    Ok(images)
}

/// The sessions of a zone when its history was last cut, and the host's reconnect grace.
struct Known {
    sessions: SessionRecoverySnapshot,
    grace: u64,
}

impl From<&RecoveryImage> for Known {
    fn from(image: &RecoveryImage) -> Self {
        Self {
            sessions: image.sessions.clone(),
            grace: image.reconnect_grace_ticks,
        }
    }
}

/// A live zone as a recovery image, from its last baseline to its last tick.
fn image_of(log: &ReplayLog, known: &Known) -> Result<RecoveryImage> {
    let replay = whole_ticks(log)?;
    Ok(RecoveryImage {
        current_tick: replay.records().last().ok_or("an empty history")?.tick(),
        reconnect_grace_ticks: known.grace,
        sessions: sessions_after(&replay, &known.sessions)?,
        replay,
    })
}

/// The stored baselines of one running host.
pub(crate) struct Baselines {
    recovery: PathBuf,
    ids: Vec<MatchId>,
    known: BTreeMap<MatchId, Known>,
    next: u64,
    /// The newest file known to load; it stays until a newer one is.
    loads: u64,
    /// Whether the baseline the current files start from is known to restore.
    restores: bool,
    cut_at: Instant,
    stored_at: Instant,
    stored_bytes: u64,
    occupied: bool,
    /// Sessions the zone ends at its first tick; until then a file still holds them.
    ended: Ended,
    /// Passes in a row that stored nothing, and moves to a newer baseline refused in a row.
    failures: u32,
    refused: u32,
}

impl Baselines {
    /// Stores the live world if that is due; `revisions` is read just before. A failure is
    /// logged and tried again with the next pass: the files already stored stay, and so does
    /// the world in memory.
    ///
    /// Runs on a blocking worker. Only copying the history or taking a baseline holds a
    /// zone, between two ticks.
    pub(crate) fn store_due(
        &mut self,
        host: &LiveMatchHost<ZoneGameServerAdapter>,
        runtime: &tokio::runtime::Handle,
        revisions: impl FnOnce() -> Revisions,
    ) {
        let occupied = runtime
            .block_on(host.statuses())
            .iter()
            .any(|status| status.occupied_player_slots > 0);
        let since = self.stored_at.elapsed();
        if (!occupied && !self.occupied && since < EMPTY_INTERVAL)
            || since < Duration::from_secs(self.stored_bytes / BYTES_PER_SECOND)
        {
            return;
        }
        match runtime.block_on(self.store_live(host, &revisions())) {
            Ok(()) => {
                if self.failures > 0 {
                    eprintln!("the world is stored again");
                }
                self.failures = 0;
                self.occupied = occupied;
            }
            Err(error) => {
                if self.failures.is_multiple_of(60) {
                    eprintln!(
                        "the world was not stored ({} failed in a row before it), a crash now would lose what happened since the last time: {error}",
                        self.failures
                    );
                }
                self.failures = self.failures.saturating_add(1);
            }
        }
    }

    async fn store_live(
        &mut self,
        host: &LiveMatchHost<ZoneGameServerAdapter>,
        revisions: &Revisions,
    ) -> Result<()> {
        let mut records = 0;
        for id in &self.ids {
            records += host
                .inspect(id, |runtime| {
                    runtime.replay_log().map_or(0, |log| log.records().len())
                })
                .await?;
        }
        let due = self.cut_at.elapsed();
        if (due >= CUT_INTERVAL || (records >= CUT_RECORDS && due >= INTERVAL))
            && self.cut(host, revisions, None).await?
        {
            return Ok(self.prune()?);
        }
        let images = self.images(host).await?;
        self.store(&images, revisions, None)?;
        Ok(self.prune()?)
    }

    /// Moves to a new baseline and stores it, if the live state restores. The older files
    /// stay until the new one was read back and restored as well: a tick may lie between the
    /// state that was checked and the baseline.
    async fn cut(
        &mut self,
        host: &LiveMatchHost<ZoneGameServerAdapter>,
        revisions: &Revisions,
        source: Option<String>,
    ) -> Result<bool> {
        self.cut_at = Instant::now();
        let checked = states(host, &self.ids)
            .await?
            .iter()
            .try_for_each(|(id, state)| check_restores(id, state));
        if let Err(error) = checked {
            self.refuse(&error);
            return Ok(false);
        }
        if self.restores {
            self.loads = self.next - 1;
        }
        let images = capture(host, &self.ids).await?;
        for (id, image) in &images {
            self.known.insert(id.clone(), image.into());
        }
        self.restores = false;
        self.store(&images, revisions, source)?;
        let written = self.next - 1;
        let checked = Baseline::read(&self.path(written))
            .and_then(|stored| stored.decoded())
            .and_then(|stored| {
                stored
                    .iter()
                    .try_for_each(|(id, image)| match image.replay.records() {
                        [ReplayRecord::Baseline { baseline }] => {
                            check_restores(id, &baseline.snapshot)
                        }
                        _ => Err("a new baseline holds more than itself".into()),
                    })
            });
        match checked {
            Ok(()) => {
                self.restores = true;
                self.loads = written;
                self.refused = 0;
            }
            Err(error) => self.refuse(&error),
        }
        Ok(true)
    }

    fn refuse(&mut self, error: &Failure) {
        if self.refused.is_multiple_of(60) {
            eprintln!(
                "the world is in a state that does not restore, so its history is kept since the last one that does ({} refused before): {error}",
                self.refused
            );
        }
        self.refused = self.refused.saturating_add(1);
    }

    /// The live zones from their last baseline to their last tick.
    async fn images(
        &self,
        host: &LiveMatchHost<ZoneGameServerAdapter>,
    ) -> Result<BTreeMap<MatchId, RecoveryImage>> {
        let mut images = BTreeMap::new();
        for id in &self.ids {
            let log = host
                .inspect(id, |runtime| runtime.replay_log().cloned())
                .await?
                .ok_or("the host keeps no replay history")?;
            let known = self.known.get(id).ok_or("an unknown zone")?;
            images.insert(id.clone(), image_of(&log, known)?);
        }
        Ok(images)
    }

    /// Writes one file, whole or not at all.
    fn store(
        &mut self,
        images: &BTreeMap<MatchId, RecoveryImage>,
        revisions: &Revisions,
        source: Option<String>,
    ) -> Result<()> {
        let mut revisions = revisions.clone();
        revisions.extend(self.ended.clone());
        let bytes = Baseline {
            images: images
                .iter()
                .map(|(id, image)| Ok((id.clone(), image.encode()?)))
                .collect::<Result<_>>()?,
            revisions,
            source,
        }
        .encode()?;
        let directory = directory_for(&self.recovery);
        if !exists(&directory)? {
            fs::create_dir_all(&directory)?;
            sync_parent(&directory)?;
        }
        let path = self.path(self.next);
        let temporary = path.with_extension("tmp");
        write_synced(&temporary, &bytes)?;
        fs::rename(&temporary, &path)?;
        sync_directory(&directory)?;
        self.next += 1;
        self.stored_at = Instant::now();
        self.stored_bytes = bytes.len() as u64;
        Ok(())
    }

    fn path(&self, sequence: u64) -> PathBuf {
        directory_for(&self.recovery).join(format!("{sequence:020}.{EXTENSION}"))
    }

    fn prune(&self) -> io::Result<()> {
        let files = files(&self.recovery)?;
        let kept = files.len().saturating_sub(NEWEST_KEPT);
        for (sequence, path) in files.into_iter().take(kept) {
            if sequence != self.loads {
                fs::remove_file(path)?;
            }
        }
        Ok(())
    }
}

/// A host restored from its save, not yet serving.
pub(crate) struct Restored {
    pub(crate) prepared: PreparedLiveMatchHost<ZoneGameServerAdapter>,
    pub(crate) baselines: Baselines,
    /// Sessions the zones end at their first tick; the adapters already know them.
    pub(crate) ended: Ended,
}

/// Why a host did not start from its save.
#[derive(Debug)]
pub(crate) enum RestoreError {
    /// Nothing saved could be loaded; everything is where it was.
    Load(Failure),
    /// The world loaded, but its baseline could not be stored; everything is where it was.
    Store(Failure),
}

impl std::fmt::Display for RestoreError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Load(error) => error.fmt(formatter),
            Self::Store(error) => write!(
                formatter,
                "the world was loaded but its new baseline could not be stored: {error}. Free some space or make the save writable, then start again; saved data is kept"
            ),
        }
    }
}
impl std::error::Error for RestoreError {}

/// Finishes what a start that died left half done: a bundle set aside for a baseline goes
/// back, and a bundle consumed after its baseline was stored is dropped.
fn settle(recovery: &Path) -> Result<()> {
    let waiting = aside(recovery);
    if exists(&waiting)? {
        // Whatever stands in its place was copied from a baseline file.
        if exists(recovery)? {
            fs::remove_dir_all(recovery)?;
        }
        fs::rename(&waiting, recovery)?;
    }
    let consumed = sibling(recovery, ".consumed");
    let stored = files(recovery)?;
    if exists(&consumed)? && !stored.is_empty() {
        let digest = bundle_digest(&consumed)?;
        if covering(&stored, &digest) {
            fs::remove_dir_all(&consumed)?;
        } else if exists(&consumed.join("manifest"))? && !exists(recovery)? {
            // An older build consumed it and died, so nothing newer exists.
            fs::rename(&consumed, recovery)?;
        } else {
            // Partly deleted. Only this build stores a baseline before it consumes.
            put_away(recovery, &consumed)?;
        }
    }
    if let Ok(entries) = fs::read_dir(directory_for(recovery)) {
        for path in entries.filter_map(|entry| entry.ok().map(|entry| entry.path())) {
            if path.extension().is_some_and(|name| name == "tmp") {
                fs::remove_file(path)?;
            }
        }
    }
    Ok(())
}

/// Whether a stored baseline holds everything the bundle with `digest` does.
fn covering(stored: &BTreeMap<u64, PathBuf>, digest: &str) -> bool {
    stored.values().any(|path| {
        Baseline::read(path)
            .is_ok_and(|one| one.source.as_deref() == Some(digest) || one.digest() == digest)
    })
}

/// Keeps a bundle that does not load for diagnosis, out of every start's way.
fn put_away(recovery: &Path, bundle: &Path) -> Result<PathBuf> {
    let mut number = 1;
    loop {
        let target = sibling(recovery, &format!(".unloadable-{number}"));
        if !exists(&target)? {
            fs::rename(bundle, &target)?;
            return Ok(target);
        }
        number += 1;
    }
}

enum Source {
    Bundle,
    Stored(PathBuf),
}

/// Loads the placed file, and once more when sessions of it have to end: only the loaded
/// state tells which characters it holds.
async fn continued<A, F>(
    revisions: &Revisions,
    ids: &[MatchId],
    committed: &Committed<'_>,
    attempt: &mut A,
) -> Result<(PreparedLiveMatchHost<ZoneGameServerAdapter>, Ended)>
where
    A: FnMut(Ended) -> F,
    F: Future<Output = Result<PreparedLiveMatchHost<ZoneGameServerAdapter>>>,
{
    let prepared = attempt(Ended::new()).await?;
    let ended = ended(&states(&prepared.host(), ids).await?, revisions, committed)?;
    if ended.is_empty() {
        return Ok((prepared, ended));
    }
    drop(prepared);
    Ok((attempt(ended.clone()).await?, ended))
}

/// Restores the host saved at `recovery` from the newest state that loads: the bundle of
/// its graceful stop, else its newest baseline, else an older one. A bundle a baseline
/// already covers is kept as the last choice. With nothing saved the host is fresh.
///
/// Before it returns, the restored world is stored as a new baseline, read back, restored
/// and compared, because serving consumes the bundle it came from. A state that does not
/// restore keeps the history it was replayed from instead. `attempt` prepares the
/// host from the bundle at `recovery`, ending the given sessions at its first tick;
/// `committed` reads a character's stored revision and record.
pub(crate) async fn restore<A, F>(
    recovery: &Path,
    ids: &[MatchId],
    committed: &Committed<'_>,
    mut attempt: A,
) -> std::result::Result<Restored, RestoreError>
where
    A: FnMut(Ended) -> F,
    F: Future<Output = Result<PreparedLiveMatchHost<ZoneGameServerAdapter>>>,
{
    let load = |error: Failure| RestoreError::Load(error);
    settle(recovery).map_err(load)?;
    let stored = files(recovery).map_err(|error| load(error.into()))?;
    let bundle = exists(recovery).map_err(|error| load(error.into()))?;
    // A bundle that cannot even be read is a bundle that does not load, tried first.
    let digest = bundle.then(|| bundle_digest(recovery).ok()).flatten();
    let covered = digest
        .as_ref()
        .is_some_and(|digest| covering(&stored, digest));
    let mut sources: Vec<_> = stored
        .values()
        .rev()
        .map(|path| Source::Stored(path.clone()))
        .collect();
    if covered {
        sources.push(Source::Bundle);
    } else if bundle || sources.is_empty() {
        // Without anything saved the shared host builds fresh zones.
        sources.insert(0, Source::Bundle);
    }
    let started = Instant::now();
    let mut failed: Vec<String> = Vec::new();
    let mut found = None;
    for source in sources {
        let (name, result) = match &source {
            Source::Bundle => {
                let name = format!("the recovery bundle {}", recovery.display());
                let ready = match exists(&aside(recovery)) {
                    Ok(true) => settle(recovery),
                    Ok(false) => Ok(()),
                    Err(error) => Err(error.into()),
                };
                match ready {
                    Ok(()) => (
                        name,
                        attempt(Ended::new()).await.map(|one| (one, Ended::new())),
                    ),
                    Err(error) => (name, Err(error)),
                }
            }
            Source::Stored(path) => {
                let name = format!("the baseline {}", path.display());
                let placed = (|| {
                    let baseline = Baseline::read(path)?;
                    if exists(recovery)? {
                        if bundle && !exists(&aside(recovery))? {
                            fs::rename(recovery, aside(recovery))?;
                        } else {
                            fs::remove_dir_all(recovery)?;
                        }
                    }
                    baseline.place(recovery)?;
                    Ok(baseline)
                })();
                match placed {
                    Ok(baseline) => (
                        format!("{name} ({})", baseline.tick()),
                        continued(&baseline.revisions, ids, committed, &mut attempt).await,
                    ),
                    Err(error) => (name, Err(error)),
                }
            }
        };
        match result {
            Ok(result) => {
                found = Some((name, result));
                break;
            }
            Err(error) => failed.push(format!("{name}: {error}")),
        }
    }
    let Some((name, (prepared, ended))) = found else {
        // Nothing loaded: put the save back exactly as it was, then report the newest.
        let mut undone = Ok(());
        if exists(&aside(recovery)).unwrap_or(false) {
            undone = settle(recovery);
        } else if !bundle && exists(recovery).unwrap_or(false) {
            undone = fs::remove_dir_all(recovery).map_err(Into::into);
        }
        if let Err(error) = undone {
            eprintln!("could not put {} back: {error}", recovery.display());
        }
        return Err(load(failed.join("; ").into()));
    };
    for failure in &failed {
        eprintln!("saved state not loaded: {failure}");
    }
    if !failed.is_empty() {
        eprintln!(
            "WARNING: the newest saved state could not be loaded; the world continues from {name}"
        );
    }
    let now = Instant::now();
    let mut baselines = Baselines {
        recovery: recovery.to_owned(),
        ids: ids.to_vec(),
        known: BTreeMap::new(),
        next: stored.keys().next_back().map_or(1, |newest| newest + 1),
        // Nothing older is deleted before the new file is known to load.
        loads: 0,
        restores: false,
        cut_at: now,
        stored_at: now,
        stored_bytes: 0,
        occupied: true,
        ended: ended.clone(),
        failures: 0,
        refused: 0,
    };
    let host = prepared.host();
    let carried = async {
        let states = states(&host, ids).await?;
        let mut revisions = Revisions::new();
        for (id, state) in &states {
            for stored in stored_characters(id, state)? {
                let committed = committed(&stored.record.character_id)?;
                revisions.insert(
                    (id.clone(), stored.player),
                    committed.map_or(0, |(revision, _)| revision),
                );
            }
        }
        let source = match exists(recovery)? {
            true => Some(bundle_digest(recovery)?),
            false => None,
        };
        if !baselines.cut(&host, &revisions, source.clone()).await? {
            // The state came out of a replay that just passed; so will a copy of it.
            let images = Baseline::placed(recovery)?.decoded()?;
            for (id, image) in &images {
                baselines.known.insert(id.clone(), image.into());
            }
            baselines.store(&images, &revisions, source)?;
            baselines.loads = baselines.next - 1;
            Baseline::read(&baselines.path(baselines.loads))?;
        } else if !baselines.restores {
            return Err("the new baseline does not restore".into());
        }
        baselines.prune()?;
        // The bundle that was passed over: covered, or not loadable.
        let passed_over = aside(recovery);
        if exists(&passed_over)? {
            if covered {
                fs::remove_dir_all(&passed_over)?;
            } else {
                let kept = put_away(recovery, &passed_over)?;
                eprintln!("the bundle that did not load is kept at {}", kept.display());
            }
        }
        Ok(states.values().map(|state| state.tick).max().unwrap_or(0))
    };
    let tick = carried.await.map_err(RestoreError::Store)?;
    if bundle || !stored.is_empty() {
        eprintln!(
            "world loaded at tick {tick} in {} ms",
            started.elapsed().as_millis()
        );
    }
    Ok(Restored {
        prepared,
        baselines,
        ended,
    })
}

/// Stores baselines of a host that keeps no characters until it is dropped or aborted.
pub(crate) async fn keep(host: LiveMatchHost<ZoneGameServerAdapter>, mut baselines: Baselines) {
    let mut interval = tokio::time::interval(INTERVAL);
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        interval.tick().await;
        if !host.is_serving() {
            continue;
        }
        let host = host.clone();
        let stored = tokio::task::spawn_blocking(move || {
            let runtime = tokio::runtime::Handle::current();
            baselines.store_due(&host, &runtime, Revisions::new);
            baselines
        })
        .await;
        match stored {
            Ok(one) => baselines = one,
            Err(error) => {
                eprintln!("world baselines stopped: {error}");
                return;
            }
        }
    }
}

/// The players of `id` among `ended`.
pub(crate) fn ended_in(ended: &Ended, id: &MatchId) -> Vec<PlayerId> {
    ended
        .keys()
        .filter(|(zone, _)| zone == id)
        .map(|(_, player)| *player)
        .collect()
}

#[cfg(test)]
#[path = "baselines_tests.rs"]
mod tests;
#[cfg(test)]
pub(crate) use tests::refuse_unrestorable;
