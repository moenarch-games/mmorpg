//! The local write-ahead log of the `selective` and `wal` crash-loss policies (ADR 0023,
//! #1548).
//!
//! One file format and one writer serve both. Under `selective` (the default) the storage
//! worker appends an *outcome* frame for a batch only when it has something to log: the
//! latest record of every in-zone character whose durable progress changed (items, copper,
//! experience, quests, …) or that earned a reward, and, once per transient interval
//! (`MMORPG_WAL_TRANSIENT_TICKS`, 5 s), of every character that only moved or regenerated.
//! Each entry carries the store revision the record follows and the reward grants no write
//! has carried yet. Recovery writes each character's latest entry to the store once (the
//! revision makes it idempotent) and continues the session from it; nothing is replayed.
//!
//! Under `wal` (a diagnostic baseline since #1548) the worker appends an *input* frame per
//! batch: the batch's accepted-input journal segment (game-server's replay records since the
//! previous batch), its sessions, and the worker's facts about every in-zone character (the
//! store revision it holds and the reward grants no write has carried yet), which recovery
//! replays after the snapshot.
//!
//! A writer thread owns the file: it appends frames as they arrive and syncs every
//! `MMORPG_WAL_SYNC_MS`, never on the zone's tick or acknowledgement path, and records how
//! long each frame waited from its queueing to its sync (the durability delay). A full queue
//! holds the worker back (and through game-server's uncommitted window, the zone), and a
//! writer that stays behind or fails fences the zone.
//!
//! One segment follows each committed snapshot, named by the stream's timeline, the
//! snapshot's position and the epoch of the writer that appends it. A committed snapshot
//! starts a new segment and deletes the others. A frame is `MWAL`, its payload length, the
//! payload and a SHA-256 over all three; recovery reads whole frames and truncates a torn
//! tail. Only the segment that follows the stream's current snapshot, written by an earlier
//! epoch of this zone, is used: every WAL writer snapshots before it serves, so a segment left
//! by a writer a later one superseded follows an older snapshot and is refused. A segment of
//! the other kind (the policy changed across a restart) is refused too. game-server's
//! recovery interpreter replays input frames; this module only frames them.
use super::postgres::{SessionEnvelope, StreamFence};
use crate::operations::ZoneOps;
use game_server::{PersistenceError, RecoveryImage, ReplayLog, ReplayRecord};
use mmorpg_core::CharacterRecord;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TrySendError},
    },
    thread,
    time::{Duration, Instant},
};

const MAGIC: &[u8; 4] = b"MWAL";
const VERSION: u8 = 1;
/// Frame header (magic, payload length) and trailer (checksum).
const HEADER_BYTES: usize = 4 + 4;
const CHECKSUM_BYTES: usize = 32;
/// The largest frame recovery reads; a batch's journal is bounded far below it by
/// game-server's batch byte limit.
const MAX_FRAME_BYTES: usize = 64 * 1024 * 1024;
/// A segment past this fences the zone: a snapshot should have started a new one long before.
const MAX_SEGMENT_BYTES: u64 = 1024 * 1024 * 1024;
/// Frames the writer thread may have queued.
const QUEUE_FRAMES: usize = 256;

/// Where the log lives, how often it is synced (`MMORPG_WAL_DIR`, `MMORPG_WAL_SYNC_MS`) and,
/// under `selective`, how often transient state is logged (`MMORPG_WAL_TRANSIENT_TICKS`).
#[derive(Clone, Debug)]
pub(crate) struct WalSettings {
    pub dir: PathBuf,
    pub sync: Duration,
    pub transient_ticks: u64,
}

/// What the storage worker holds of one in-zone character after a batch: the store revision
/// it last wrote or found, and the encoded reward receipts no write has carried yet. An
/// outcome frame also names the character's session, and carries its record in the frame's
/// body.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct WalCharacter {
    pub revision: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub grants: Vec<Vec<u8>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub player: Option<game_server::PlayerId>,
}

/// What a frame logs: a batch's inputs (`wal`) or characters' outcomes (`selective`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum FrameKind {
    #[default]
    Inputs,
    Outcomes,
}

impl FrameKind {
    fn is_inputs(&self) -> bool {
        *self == Self::Inputs
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct FrameMeta {
    version: u8,
    zone: u32,
    world: String,
    timeline: u64,
    epoch: u64,
    position: u64,
    tick: u64,
    #[serde(default, skip_serializing_if = "FrameKind::is_inputs")]
    kind: FrameKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sessions: Option<SessionEnvelope>,
    characters: BTreeMap<String, WalCharacter>,
}

/// A frame's body after its metadata.
enum Body {
    /// The batch's journal segment.
    Inputs(ReplayLog),
    /// The records of the metadata's characters, in its order.
    Outcomes(Vec<CharacterRecord>),
}

/// One frame as recovery reads it back.
pub(super) struct Frame {
    meta: FrameMeta,
    body: Body,
}

impl Frame {
    /// Whether the batch ends on its tick's checkpoint. A batch the live host captured
    /// while a commit was in flight may carry inputs accepted after its tick's checkpoint,
    /// for the tick after it; replay ends on a whole tick, so it stops at the last frame
    /// that does. An outcome frame is always whole.
    pub(super) fn clean(&self) -> bool {
        match &self.body {
            Body::Inputs(journal) => ends_on_tick(journal, self.meta.tick),
            Body::Outcomes(_) => true,
        }
    }
}

/// Whether `journal` ends with the checkpoint of `tick`.
pub(super) fn ends_on_tick(journal: &ReplayLog, tick: u64) -> bool {
    match journal.records().last() {
        Some(ReplayRecord::Checkpoint { snapshot }) => snapshot.tick == tick,
        Some(ReplayRecord::DigestCheckpoint { tick: at, .. }) => *at == tick,
        _ => false,
    }
}

/// What encoding one batch's frame costs the storage worker (`zone-wal-frame` in
/// `.performance/contract.json`, `examples/wal_frame_work.rs`). Counters only.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct WalWork {
    /// Frames encoded: one per batch.
    pub frames_encoded: u64,
    /// Journal records the frames carry: one per accepted input and per tick checkpoint.
    pub journal_records: u64,
    /// Sessions the frames record: one per admitted player.
    pub sessions_recorded: u64,
    /// In-zone characters the frames record (revision and unwritten grants).
    pub characters_recorded: u64,
    /// Bytes of the encoded frames, header and checksum included.
    pub frame_bytes: u64,
}

/// The frame the storage worker encodes for a batch, for the `zone-wal-frame` work evidence
/// (`examples/wal_frame_work.rs`): zone `zone`'s writer at epoch 1, with each character of
/// `revisions` in the zone at that store revision and no unwritten grants.
pub fn evidence_frame(
    zone: mmorpg_core::ZoneId,
    journal: &ReplayLog,
    image: &RecoveryImage,
    revisions: &BTreeMap<String, u64>,
    work: &mut WalWork,
) -> Result<Vec<u8>, PersistenceError> {
    let fence = evidence_fence(zone)?;
    let characters = revisions
        .iter()
        .map(|(id, &revision)| {
            let character = WalCharacter {
                revision,
                grants: Vec::new(),
                player: None,
            };
            (id.clone(), character)
        })
        .collect();
    encode_frame(&fence, 0, journal, image, characters, work)
}

/// Encodes one input frame of the batch that ended at `image.current_tick` (`wal`).
pub(super) fn encode_frame(
    fence: &StreamFence,
    position: u64,
    journal: &ReplayLog,
    image: &RecoveryImage,
    characters: BTreeMap<String, WalCharacter>,
    work: &mut WalWork,
) -> Result<Vec<u8>, PersistenceError> {
    let records = journal.records().len() as u64;
    let sessions = image.sessions.sessions.len() as u64;
    let character_count = characters.len() as u64;
    let meta = FrameMeta {
        version: VERSION,
        zone: fence.lease.zone_id.get(),
        world: fence.world_id.clone(),
        timeline: fence.timeline,
        epoch: fence.lease.epoch,
        position,
        tick: image.current_tick,
        kind: FrameKind::Inputs,
        sessions: Some(SessionEnvelope::capture(image)),
        characters,
    };
    let frame = seal(&meta, &journal.encode().map_err(error)?)?;
    work.frames_encoded += 1;
    work.journal_records += records;
    work.sessions_recorded += sessions;
    work.characters_recorded += character_count;
    work.frame_bytes += frame.len() as u64;
    Ok(frame)
}

/// `MWAL`, the payload's length, the metadata's length, the metadata, `body` and the
/// checksum over all of it.
fn seal(meta: &FrameMeta, body: &[u8]) -> Result<Vec<u8>, PersistenceError> {
    let meta = serde_json::to_vec(meta).map_err(error)?;
    let length = 4 + meta.len() + body.len();
    if length > MAX_FRAME_BYTES {
        return Err(error("a WAL frame exceeds its size limit"));
    }
    let mut frame = Vec::with_capacity(HEADER_BYTES + length + CHECKSUM_BYTES);
    frame.extend_from_slice(MAGIC);
    frame.extend_from_slice(&(length as u32).to_be_bytes());
    frame.extend_from_slice(&(meta.len() as u32).to_be_bytes());
    frame.extend_from_slice(&meta);
    frame.extend_from_slice(body);
    let checksum = Sha256::digest(&frame);
    frame.extend_from_slice(&checksum);
    Ok(frame)
}

/// What deciding and encoding one batch's outcome frame costs the storage worker under
/// `selective` (`zone-selective-frame` in `.performance/contract.json`,
/// `examples/selective_frame_work.rs`). Counters only.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct SelectiveWork {
    /// In-zone characters whose latest record was compared with the one last logged.
    pub characters_classified: u64,
    /// Records the frame carries because durable progress changed or a reward was paid.
    pub important_logged: u64,
    /// Records the frame carries because the transient interval came round and only
    /// transient state (position, health, resources, cooldowns) changed.
    pub transient_logged: u64,
    /// Frames encoded: at most one per batch, none when nothing changed.
    pub frames_encoded: u64,
    /// Bytes of the encoded frames, header and checksum included.
    pub frame_bytes: u64,
}

/// Why a `selective` frame logs a character's latest record, if it does.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Logged {
    /// Durable progress changed, or the batch paid it a reward: logged in this batch.
    Important,
    /// Only transient state changed, and the transient interval came round.
    Transient,
}

/// Whether a `selective` frame logs `latest` (ADR 0023, #1548): at once when its durable
/// progress differs from `logged` (the record last logged or stored) or it earned a grant no
/// frame carried yet; with the transient interval when only transient state differs.
pub fn classify(
    logged: Option<&CharacterRecord>,
    latest: &CharacterRecord,
    new_grants: bool,
    transient_due: bool,
    work: &mut SelectiveWork,
) -> Option<Logged> {
    work.characters_classified += 1;
    let logged = match logged {
        Some(logged) if !new_grants && !progress_changed(logged, latest) => logged,
        _ => {
            work.important_logged += 1;
            return Some(Logged::Important);
        }
    };
    (transient_due && logged != latest).then(|| {
        work.transient_logged += 1;
        Logged::Transient
    })
}

/// Whether anything but transient state differs between two records of one character:
/// level, experience, copper, inventory, equipment, quests and the other durable facts are
/// logged at once; position, facing, health, resources and cooldowns (Reset Character's too,
/// #1588), which recover by themselves, wait for the transient interval. Every field is named,
/// so a new one must be classified here.
pub(crate) fn progress_changed(logged: &CharacterRecord, latest: &CharacterRecord) -> bool {
    let CharacterRecord {
        character_id,
        class,
        level,
        experience,
        copper,
        inventory,
        equipment,
        quests,
        waystones,
        discoveries,
        caches,
        rares,
        mastery,
        depths,
        appearance,
        // Transient: recovers by itself, logged with the interval.
        health: _,
        resource: _,
        resource_ticks: _,
        mana_delay: _,
        global_cooldown: _,
        cooldowns: _,
        reset_cooldown: _,
        location: _,
    } = latest;
    *character_id != logged.character_id
        || *class != logged.class
        || *level != logged.level
        || *experience != logged.experience
        || *copper != logged.copper
        || *inventory != logged.inventory
        || *equipment != logged.equipment
        || *quests != logged.quests
        || *waystones != logged.waystones
        || *discoveries != logged.discoveries
        || *caches != logged.caches
        || *rares != logged.rares
        || *mastery != logged.mastery
        || *depths != logged.depths
        || *appearance != logged.appearance
}

/// Encodes one outcome frame (`selective`) at `tick`: each character's revision, grants and
/// session in the metadata, its record in the body.
pub(super) fn encode_outcomes(
    fence: &StreamFence,
    position: u64,
    tick: u64,
    characters: BTreeMap<String, (WalCharacter, &CharacterRecord)>,
    work: &mut SelectiveWork,
) -> Result<Vec<u8>, PersistenceError> {
    let mut body = Vec::new();
    let mut entries = BTreeMap::new();
    for (id, (character, record)) in characters {
        if record.character_id.as_str() != id || character.player.is_none() {
            return Err(error("an outcome names another character or no session"));
        }
        let encoded = mmorpg_protocol::encode_character_record(record).map_err(error)?;
        body.extend_from_slice(&(encoded.len() as u32).to_be_bytes());
        body.extend_from_slice(&encoded);
        entries.insert(id, character);
    }
    let meta = FrameMeta {
        version: VERSION,
        zone: fence.lease.zone_id.get(),
        world: fence.world_id.clone(),
        timeline: fence.timeline,
        epoch: fence.lease.epoch,
        position,
        tick,
        kind: FrameKind::Outcomes,
        sessions: None,
        characters: entries,
    };
    let frame = seal(&meta, &body)?;
    work.frames_encoded += 1;
    work.frame_bytes += frame.len() as u64;
    Ok(frame)
}

/// The outcome frame the storage worker encodes for a batch, for the `zone-selective-frame`
/// work evidence (`examples/selective_frame_work.rs`): zone `zone`'s writer at epoch 1 logging
/// each of `characters` (session, store revision, latest record).
pub fn evidence_outcome_frame(
    zone: mmorpg_core::ZoneId,
    tick: u64,
    characters: &[(game_server::PlayerId, u64, CharacterRecord)],
    work: &mut SelectiveWork,
) -> Result<Vec<u8>, PersistenceError> {
    let fence = evidence_fence(zone)?;
    let characters = characters
        .iter()
        .map(|(player, revision, record)| {
            let character = WalCharacter {
                revision: *revision,
                grants: Vec::new(),
                player: Some(*player),
            };
            (record.character_id.as_str().to_owned(), (character, record))
        })
        .collect();
    encode_outcomes(&fence, 0, tick, characters, work)
}

fn evidence_fence(zone: mmorpg_core::ZoneId) -> Result<StreamFence, PersistenceError> {
    Ok(StreamFence {
        lease: mmorpg_control_plane::ZoneLease {
            zone_id: zone,
            host_id: mmorpg_control_plane::HostId::new("wal-evidence").map_err(error)?,
            epoch: 1,
            expires_at_tick: u64::MAX,
        },
        world_id: "wal-evidence".into(),
        timeline: 0,
    })
}

/// The whole frames at the start of `bytes` and where the last one ends: a torn or corrupt
/// frame ends the log.
fn decode_frames(bytes: &[u8]) -> (Vec<Frame>, usize) {
    let mut frames = Vec::new();
    let mut offset = 0;
    while let Some((frame, end)) = decode_frame(bytes, offset) {
        frames.push(frame);
        offset = end;
    }
    (frames, offset)
}

fn decode_frame(bytes: &[u8], offset: usize) -> Option<(Frame, usize)> {
    let header = bytes.get(offset..offset.checked_add(HEADER_BYTES)?)?;
    if &header[..4] != MAGIC {
        return None;
    }
    let length = u32::from_be_bytes(header[4..8].try_into().ok()?) as usize;
    if !(4..=MAX_FRAME_BYTES).contains(&length) {
        return None;
    }
    let body = offset + HEADER_BYTES;
    let end = body.checked_add(length)?.checked_add(CHECKSUM_BYTES)?;
    let checksum = bytes.get(end - CHECKSUM_BYTES..end)?;
    if Sha256::digest(&bytes[offset..end - CHECKSUM_BYTES]).as_slice() != checksum {
        return None;
    }
    let payload = &bytes[body..end - CHECKSUM_BYTES];
    let meta_length = u32::from_be_bytes(payload[..4].try_into().ok()?) as usize;
    let meta = payload.get(4..4usize.checked_add(meta_length)?)?;
    let meta: FrameMeta = serde_json::from_slice(meta).ok()?;
    let rest = &payload[4 + meta_length..];
    let body = match meta.kind {
        FrameKind::Inputs => Body::Inputs(ReplayLog::decode(rest).ok()?),
        FrameKind::Outcomes => Body::Outcomes(decode_records(rest, &meta)?),
    };
    Some((Frame { meta, body }, end))
}

/// The records of an outcome frame's body, one per character of its metadata, in order.
fn decode_records(mut bytes: &[u8], meta: &FrameMeta) -> Option<Vec<CharacterRecord>> {
    let mut records = Vec::with_capacity(meta.characters.len());
    for id in meta.characters.keys() {
        let length = u32::from_be_bytes(bytes.get(..4)?.try_into().ok()?) as usize;
        let encoded = bytes.get(4..4usize.checked_add(length)?)?;
        let record = mmorpg_protocol::decode_character_record(encoded).ok()?;
        if record.character_id.as_str() != id {
            return None;
        }
        records.push(record);
        bytes = &bytes[4 + length..];
    }
    bytes.is_empty().then_some(records)
}

/// A segment's identity, from its file name.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct SegmentName {
    timeline: u64,
    position: u64,
    epoch: u64,
}

impl SegmentName {
    fn file(self) -> String {
        format!("t{}-p{}-e{}.wal", self.timeline, self.position, self.epoch)
    }
    fn parse(name: &str) -> Option<Self> {
        let rest = name.strip_prefix('t')?.strip_suffix(".wal")?;
        let (timeline, rest) = rest.split_once("-p")?;
        let (position, epoch) = rest.split_once("-e")?;
        Some(Self {
            timeline: timeline.parse().ok()?,
            position: position.parse().ok()?,
            epoch: epoch.parse().ok()?,
        })
    }
}

/// The zone's own directory under the WAL directory.
fn zone_dir(settings: &WalSettings, fence: &StreamFence) -> PathBuf {
    settings
        .dir
        .join(&fence.world_id)
        .join(format!("zone-{}", fence.lease.zone_id.get()))
}

/// What recovery finds in the zone's WAL directory for the snapshot at `position`.
pub(super) enum Found {
    /// No segment follows that snapshot: recovery stops at the snapshot (policy 2).
    Absent,
    /// A segment that may not be replayed, and why; recovery stops at the snapshot.
    Refused(String),
    /// The segment's whole frames, in order; a torn tail was truncated.
    Frames {
        path: PathBuf,
        frames: Vec<Frame>,
        truncated: u64,
    },
}

/// Reads the segment of `kind` that follows the snapshot at `position` for a writer of `fence`'s
/// epoch recovering it. Segments of other snapshots or kinds are refused and left for the next
/// rotation to delete.
pub(super) fn find(
    settings: &WalSettings,
    fence: &StreamFence,
    position: u64,
    kind: FrameKind,
) -> Result<Found, PersistenceError> {
    let directory = zone_dir(settings, fence);
    let entries = match fs::read_dir(&directory) {
        Ok(entries) => entries,
        Err(cause) if cause.kind() == std::io::ErrorKind::NotFound => return Ok(Found::Absent),
        Err(cause) => return Err(error(cause)),
    };
    let mut current = Vec::new();
    let mut stale = Vec::new();
    for entry in entries {
        let entry = entry.map_err(error)?;
        let Some(name) = entry.file_name().to_str().and_then(SegmentName::parse) else {
            continue;
        };
        if name.timeline == fence.timeline && name.position == position {
            current.push((name, entry.path()));
        } else {
            stale.push(name);
        }
    }
    let (name, path) = match current.as_slice() {
        [] if stale.is_empty() => return Ok(Found::Absent),
        [] => {
            let names: Vec<_> = stale.iter().map(|name| name.file()).collect();
            return Ok(Found::Refused(format!(
                "segments {} follow another snapshot than the current one (timeline {}, position {position}): a later writer superseded them",
                names.join(","),
                fence.timeline
            )));
        }
        [(name, path)] => (*name, path.clone()),
        _ => {
            return Ok(Found::Refused(format!(
                "{} segments follow the same snapshot",
                current.len()
            )));
        }
    };
    if name.epoch == 0 || name.epoch >= fence.lease.epoch {
        return Ok(Found::Refused(format!(
            "segment {} is from epoch {}, not an earlier writer of epoch {}",
            name.file(),
            name.epoch,
            fence.lease.epoch
        )));
    }
    let length = fs::metadata(&path).map_err(error)?.len();
    if length > MAX_SEGMENT_BYTES {
        return Ok(Found::Refused(format!(
            "segment {} exceeds its size limit",
            name.file()
        )));
    }
    let bytes = fs::read(&path).map_err(error)?;
    let (frames, end) = decode_frames(&bytes);
    let mut previous = None;
    for frame in &frames {
        let meta = &frame.meta;
        if meta.version != VERSION
            || meta.zone != fence.lease.zone_id.get()
            || meta.world != fence.world_id
            || meta.timeline != fence.timeline
            || meta.position != position
            || meta.epoch != name.epoch
            || previous.is_some_and(|tick| meta.tick <= tick)
        {
            return Ok(Found::Refused(format!(
                "segment {} holds a frame of another zone, writer or order",
                name.file()
            )));
        }
        if meta.kind != kind {
            return Ok(Found::Refused(format!(
                "segment {} holds {:?} frames, not {kind:?}: the crash-loss policy changed",
                name.file(),
                meta.kind
            )));
        }
        previous = Some(meta.tick);
    }
    let truncated = (bytes.len() - end) as u64;
    if truncated > 0 {
        // The torn tail of a crash: the last whole frame ends the log.
        OpenOptions::new()
            .write(true)
            .open(&path)
            .and_then(|file| file.set_len(end as u64).and_then(|()| file.sync_all()))
            .map_err(error)?;
    }
    Ok(Found::Frames {
        path,
        frames,
        truncated,
    })
}

/// Renames a segment recovery could not replay, so no later recovery tries it again; the
/// next rotation deletes nothing but `.wal` segments, so it stays for diagnosis.
pub(super) fn set_aside(path: &Path) {
    let mut aside = path.as_os_str().to_owned();
    aside.push(".refused");
    let _ = fs::rename(path, aside);
}

/// What [`apply`] replayed: the image through the last frame that ends on a whole tick,
/// how many frames that took, and the worker's character facts as of that frame.
pub(super) struct Applied {
    pub image: RecoveryImage,
    pub frames: usize,
    pub characters: Option<BTreeMap<String, WalCharacter>>,
}

/// Applies input `frames` to the snapshot `image` through the last frame that ends on a whole
/// tick; game-server's recovery interpreter checks the result when the zone is restored.
pub(super) fn apply(
    mut image: RecoveryImage,
    frames: Vec<Frame>,
) -> Result<Applied, PersistenceError> {
    let Some(last) = frames.iter().rposition(Frame::clean) else {
        return Ok(Applied {
            image,
            frames: 0,
            characters: None,
        });
    };
    let mut characters = None;
    for frame in frames.into_iter().take(last + 1) {
        if frame.meta.tick <= image.current_tick {
            return Err(error("a WAL frame does not follow its snapshot"));
        }
        let Frame {
            meta,
            body: Body::Inputs(journal),
        } = frame
        else {
            return Err(error("an outcome frame in an input log"));
        };
        let sessions = meta
            .sessions
            .ok_or_else(|| error("an input frame without sessions"))?;
        image.replay.append_journal(&journal).map_err(error)?;
        let (grace, sessions) = sessions.restore().map_err(error)?;
        image.current_tick = meta.tick;
        image.reconnect_grace_ticks = grace;
        image.sessions = sessions;
        characters = Some(meta.characters);
    }
    Ok(Applied {
        image,
        frames: last + 1,
        characters,
    })
}

/// A character's latest logged outcome under `selective`: its session, the store revision
/// the record follows, the record and the reward grants (encoded receipts) no write carried.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Outcome {
    pub player: game_server::PlayerId,
    pub revision: u64,
    pub grants: Vec<Vec<u8>>,
    pub record: CharacterRecord,
}

/// What a `selective` log holds: each character's latest outcome, the frames read and the
/// last frame's tick.
pub(super) struct Outcomes {
    pub latest: BTreeMap<String, Outcome>,
    pub frames: usize,
    pub tick: Option<u64>,
}

/// Each character's latest outcome across outcome `frames`, in log order. A later entry
/// carries everything an earlier one of the same character did: every frame logs the
/// character's latest record with every grant no write has carried yet.
pub(super) fn outcomes(frames: Vec<Frame>) -> Result<Outcomes, PersistenceError> {
    let mut latest = BTreeMap::new();
    let count = frames.len();
    let mut tick = None;
    for frame in frames {
        let Body::Outcomes(records) = frame.body else {
            return Err(error("an input frame in an outcome log"));
        };
        tick = Some(frame.meta.tick);
        for ((id, character), record) in frame.meta.characters.into_iter().zip(records) {
            let player = character
                .player
                .ok_or_else(|| error("an outcome names no session"))?;
            latest.insert(
                id,
                Outcome {
                    player,
                    revision: character.revision,
                    grants: character.grants,
                    record,
                },
            );
        }
    }
    Ok(Outcomes {
        latest,
        frames: count,
        tick,
    })
}

enum Command {
    /// A frame and when the storage worker queued it.
    Append(Vec<u8>, Instant),
    /// Starts the segment at this path and deletes every other segment of the zone.
    Rotate(PathBuf),
}

/// The zone's open segment: a writer thread appends and syncs; the storage worker queues.
pub(super) struct WalWriter {
    commands: Option<SyncSender<Command>>,
    failure: Arc<Mutex<Option<String>>>,
    thread: Option<thread::JoinHandle<()>>,
    directory: PathBuf,
    /// Bytes queued to the open segment.
    bytes: u64,
    /// How long a full queue may hold the worker before the zone is fenced.
    patience: Duration,
}

impl WalWriter {
    /// Opens the segment that follows the snapshot at `position` for `fence`'s writer and
    /// deletes the zone's other segments. The writer thread records its bytes, syncs and
    /// each frame's durability delay in `ops`.
    pub(super) fn open(
        settings: &WalSettings,
        fence: &StreamFence,
        position: u64,
        patience: Duration,
        ops: Option<Arc<ZoneOps>>,
    ) -> Result<Self, PersistenceError> {
        if settings.sync.is_zero() {
            return Err(error("the WAL sync interval must be positive"));
        }
        let directory = zone_dir(settings, fence);
        fs::create_dir_all(&directory).map_err(error)?;
        let first = directory.join(segment(fence, position).file());
        let file = start_segment(&directory, &first)?;
        let (commands, receiver) = mpsc::sync_channel(QUEUE_FRAMES);
        let failure = Arc::new(Mutex::new(None));
        let thread_failure = Arc::clone(&failure);
        let sync = settings.sync;
        let thread_directory = directory.clone();
        let thread = thread::Builder::new()
            .name("mmorpg-zone-wal".into())
            .spawn(move || {
                if let Err(cause) = write(file, &thread_directory, receiver, sync, ops.as_deref()) {
                    *thread_failure
                        .lock()
                        .unwrap_or_else(|poison| poison.into_inner()) = Some(cause);
                }
            })
            .map_err(error)?;
        Ok(Self {
            commands: Some(commands),
            failure,
            thread: Some(thread),
            directory,
            bytes: 0,
            patience,
        })
    }

    /// The writer thread's failure, which fences the zone.
    pub(super) fn failed(&self) -> Result<(), PersistenceError> {
        match &*self
            .failure
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
        {
            Some(cause) => Err(error(format!("the WAL writer failed: {cause}"))),
            None => Ok(()),
        }
    }

    pub(super) fn append(&mut self, frame: Vec<u8>) -> Result<(), PersistenceError> {
        self.bytes = self.bytes.saturating_add(frame.len() as u64);
        if self.bytes > MAX_SEGMENT_BYTES {
            return Err(error("the WAL segment exceeds its size limit"));
        }
        self.send(Command::Append(frame, Instant::now()))
    }

    /// A snapshot at `position` committed: its segment starts and the others go.
    pub(super) fn rotate(
        &mut self,
        fence: &StreamFence,
        position: u64,
    ) -> Result<(), PersistenceError> {
        self.bytes = 0;
        let path = self.directory.join(segment(fence, position).file());
        self.send(Command::Rotate(path))
    }

    fn send(&self, mut command: Command) -> Result<(), PersistenceError> {
        let started = Instant::now();
        let commands = self
            .commands
            .as_ref()
            .ok_or_else(|| error("the WAL writer stopped"))?;
        loop {
            self.failed()?;
            match commands.try_send(command) {
                Ok(()) => return Ok(()),
                Err(TrySendError::Full(again)) if started.elapsed() < self.patience => {
                    command = again;
                    thread::sleep(Duration::from_millis(1));
                }
                Err(TrySendError::Full(_)) => {
                    return Err(error("the WAL writer fell behind its queue"));
                }
                Err(TrySendError::Disconnected(_)) => {
                    self.failed()?;
                    return Err(error("the WAL writer stopped"));
                }
            }
        }
    }
}

impl Drop for WalWriter {
    /// Closing the queue lets the writer drain, sync and stop.
    fn drop(&mut self) {
        drop(self.commands.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn segment(fence: &StreamFence, position: u64) -> SegmentName {
    SegmentName {
        timeline: fence.timeline,
        position,
        epoch: fence.lease.epoch,
    }
}

/// Creates the empty segment at `path`, durable before any other segment of the zone goes.
fn start_segment(directory: &Path, path: &Path) -> Result<File, PersistenceError> {
    let mut options = OpenOptions::new();
    options.create(true).truncate(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let file = options.open(path).map_err(error)?;
    file.sync_all().map_err(error)?;
    sync_directory(directory)?;
    for entry in fs::read_dir(directory).map_err(error)? {
        let entry = entry.map_err(error)?;
        let other = entry.path();
        if other != path
            && entry
                .file_name()
                .to_str()
                .and_then(SegmentName::parse)
                .is_some()
        {
            fs::remove_file(&other).map_err(error)?;
        }
    }
    sync_directory(directory)?;
    Ok(file)
}

fn sync_directory(directory: &Path) -> Result<(), PersistenceError> {
    #[cfg(unix)]
    File::open(directory)
        .and_then(|directory| directory.sync_all())
        .map_err(error)?;
    #[cfg(not(unix))]
    let _ = directory;
    Ok(())
}

/// The writer thread: appends queued frames and syncs at most `sync` after the first
/// unsynced one; a rotation syncs nothing of the segment it replaces, which its snapshot
/// covers. Ends, synced, when the queue closes. Each sync records, for every frame it made
/// durable, the time from its queueing to the sync's end: the log's share of the durability
/// delay, which the batch's own wait for the worker precedes.
fn write(
    mut file: File,
    directory: &Path,
    commands: Receiver<Command>,
    sync: Duration,
    ops: Option<&ZoneOps>,
) -> Result<(), String> {
    let mut unsynced: Option<Instant> = None;
    // When each unsynced frame was queued.
    let mut queued: Vec<Instant> = Vec::new();
    let flush = |file: &File, queued: &mut Vec<Instant>| -> Result<(), String> {
        let started = Instant::now();
        file.sync_data().map_err(|cause| cause.to_string())?;
        if let Some(ops) = ops {
            let done = Instant::now();
            ops.wal_synced(
                done - started,
                queued.iter().map(|at| done.saturating_duration_since(*at)),
            );
        }
        queued.clear();
        Ok(())
    };
    loop {
        let wait = unsynced.map_or(Duration::from_secs(3600), |since| {
            sync.saturating_sub(since.elapsed())
        });
        match commands.recv_timeout(wait) {
            Ok(Command::Append(frame, at)) => {
                file.write_all(&frame).map_err(|cause| cause.to_string())?;
                if let Some(ops) = ops {
                    ops.wal_written(frame.len() as u64);
                }
                queued.push(at);
                unsynced.get_or_insert_with(Instant::now);
            }
            Ok(Command::Rotate(path)) => {
                file = start_segment(directory, &path).map_err(|cause| cause.to_string())?;
                unsynced = None;
                queued.clear();
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        if unsynced.is_some_and(|since| since.elapsed() >= sync) {
            flush(&file, &mut queued)?;
            unsynced = None;
        }
    }
    if unsynced.is_some() {
        flush(&file, &mut queued)?;
    }
    Ok(())
}

fn error(cause: impl std::fmt::Display) -> PersistenceError {
    PersistenceError::new(cause.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn segment_names_round_trip_and_ignore_other_files() {
        let name = SegmentName {
            timeline: 2,
            position: 17,
            epoch: 5,
        };
        assert_eq!(name.file(), "t2-p17-e5.wal");
        assert_eq!(SegmentName::parse(&name.file()), Some(name));
        assert_eq!(SegmentName::parse("t2-p17-e5.wal.refused"), None);
        assert_eq!(SegmentName::parse("notes.txt"), None);
    }

    #[test]
    fn a_torn_or_corrupt_tail_ends_the_log_at_the_last_whole_frame() {
        let journal = ReplayLog::default();
        let mut bytes = Vec::new();
        let frame = |tick| {
            let meta = FrameMeta {
                version: VERSION,
                zone: 1,
                world: "w".into(),
                timeline: 0,
                epoch: 1,
                position: 0,
                tick,
                kind: FrameKind::Inputs,
                sessions: Some(
                    serde_json::from_value(serde_json::json!({
                        "version": 1, "reconnect_grace_ticks": 30, "next_player_id": 1, "sessions": []
                    }))
                    .unwrap(),
                ),
                characters: BTreeMap::new(),
            };
            let meta = serde_json::to_vec(&meta).unwrap();
            let journal = journal.encode().unwrap();
            let mut frame = Vec::new();
            frame.extend_from_slice(MAGIC);
            frame.extend_from_slice(&((4 + meta.len() + journal.len()) as u32).to_be_bytes());
            frame.extend_from_slice(&(meta.len() as u32).to_be_bytes());
            frame.extend_from_slice(&meta);
            frame.extend_from_slice(&journal);
            let checksum = Sha256::digest(&frame);
            frame.extend_from_slice(&checksum);
            frame
        };
        bytes.extend(frame(1));
        let whole = bytes.len();
        bytes.extend(frame(2));
        // Torn: the second frame lost its last bytes.
        let (frames, end) = decode_frames(&bytes[..bytes.len() - 5]);
        assert_eq!((frames.len(), end), (1, whole));
        // Corrupt: a flipped byte fails its checksum.
        let mut corrupt = bytes.clone();
        corrupt[whole + 20] ^= 1;
        let (frames, end) = decode_frames(&corrupt);
        assert_eq!((frames.len(), end), (1, whole));
        let (frames, end) = decode_frames(&bytes);
        assert_eq!((frames.len(), end), (2, bytes.len()));
        assert_eq!(frames[1].meta.tick, 2);
    }

    fn record(id: &str) -> CharacterRecord {
        let mut zone = mmorpg_core::ZoneSimulation::with_content(
            mmorpg_core::GREYHAVEN_ZONE,
            mmorpg_core::content_for_zone(mmorpg_core::GREYHAVEN_ZONE),
        )
        .unwrap();
        zone.create_character(
            1,
            mmorpg_core::ClassChoice {
                class: mmorpg_core::PlayerClass::Warden,
                sex: mmorpg_core::Sex::Female,
            },
        )
        .unwrap();
        zone.capture_character(1, mmorpg_core::CharacterId::new(id).unwrap())
            .unwrap()
    }

    /// `selective`: progress (here copper) and new grants are logged at once; movement and
    /// health wait for the transient interval; an unchanged record is never logged.
    #[test]
    fn progress_is_logged_at_once_and_transient_state_with_the_interval() {
        let logged = record("c");
        let mut work = SelectiveWork::default();
        let mut moved = logged.clone();
        moved.location.position[0] += 100;
        moved.health = moved.health.saturating_sub(1);
        assert_eq!(
            classify(Some(&logged), &logged, false, true, &mut work),
            None
        );
        assert_eq!(
            classify(Some(&logged), &moved, false, false, &mut work),
            None
        );
        assert_eq!(
            classify(Some(&logged), &moved, false, true, &mut work),
            Some(Logged::Transient)
        );
        let mut paid = moved.clone();
        paid.copper += 5;
        assert_eq!(
            classify(Some(&logged), &paid, false, false, &mut work),
            Some(Logged::Important)
        );
        assert_eq!(
            classify(Some(&logged), &logged, true, false, &mut work),
            Some(Logged::Important),
            "a grant no frame carried"
        );
        assert_eq!(
            classify(None, &logged, false, false, &mut work),
            Some(Logged::Important),
            "nothing logged or stored yet"
        );
        assert_eq!(
            (
                work.characters_classified,
                work.important_logged,
                work.transient_logged
            ),
            (6, 3, 1)
        );
    }

    /// Outcome frames round-trip, a torn tail ends the log, and each character's latest
    /// entry wins.
    #[test]
    fn outcome_frames_keep_each_characters_latest_entry() {
        let fence = evidence_fence(mmorpg_core::GREYHAVEN_ZONE).unwrap();
        let (mut a, b) = (record("a"), record("b"));
        let mut work = SelectiveWork::default();
        let entry = |player, revision| WalCharacter {
            revision,
            grants: Vec::new(),
            player: Some(player),
        };
        let mut bytes = encode_outcomes(
            &fence,
            3,
            10,
            BTreeMap::from([
                ("a".to_owned(), (entry(1, 4), &a)),
                ("b".to_owned(), (entry(2, 7), &b)),
            ]),
            &mut work,
        )
        .unwrap();
        a.copper += 9;
        let second = encode_outcomes(
            &fence,
            3,
            12,
            BTreeMap::from([("a".to_owned(), (entry(1, 4), &a))]),
            &mut work,
        )
        .unwrap();
        bytes.extend_from_slice(&second);
        let (frames, end) = decode_frames(&bytes[..bytes.len() - 1]);
        assert_eq!((frames.len(), end), (1, bytes.len() - second.len()));
        let (frames, _) = decode_frames(&bytes);
        assert!(
            frames
                .iter()
                .all(|frame| frame.meta.kind == FrameKind::Outcomes)
        );
        let read = outcomes(frames).unwrap();
        assert_eq!((read.frames, read.tick), (2, Some(12)));
        assert_eq!(read.latest["a"].record, a);
        assert_eq!(read.latest["b"].record, b);
        assert_eq!((read.latest["b"].player, read.latest["b"].revision), (2, 7));
        assert_eq!(work.frames_encoded, 2);
    }
}
