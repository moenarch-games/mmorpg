//! Bounded deterministic replay slices of a playtest incident (#1496).
//!
//! A slice is what crash recovery would replay for one zone at the end of a capture: its
//! last published checkpoint object (the baseline) and every journal row committed after
//! it, read and verified by the zone's persistence worker exactly as recovery reads them,
//! as game-server's own [`ReplayLog`]: every admission, command, host input and removal,
//! with the canonical checkpoint or digest the runtime recorded after each tick. Replaying it is
//! game-server's [`verify_replay`] over a fresh adapter of the same zone, the same
//! interpreter recovery uses: every per-tick checkpoint must match, so a slice that
//! replays ends in the live zone's canonical state. No other simulator is involved.
//!
//! A slice is the game's private replay material, never part of a profiler bundle. A
//! host writes one only under `MMORPG_DIAGNOSTICS_REPLAY=1`, into its private diagnostics
//! directory (0600 files). It carries no sessions, reconnect tokens, account identity,
//! names, addresses or logs: those live in the recovery image and the world's storage,
//! never in the journal. It does carry what determinism needs: opaque character IDs,
//! character records, commands and any chat said during the slice, because they are part
//! of the canonical state the slice proves. [`export`] makes the copy that leaves the
//! host: it verifies the slice, refuses one with spoken chat unless the operator includes
//! it explicitly, and reports what the copy holds.
//!
//! Replay reproduces the simulation's work only, never disk, network or CPU contention.
use crate::ZoneGameServerAdapter;
use game_server::{ReplayLog, ReplayRecord, verify_replay};
use mmorpg_core::{ChatMessage, PlayerIntent, ZoneCommand, ZoneId};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{fs, io::Write, path::Path};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

const MAGIC: &[u8; 4] = b"MMRS";
const VERSION: u8 = 1;
const HEADER_BYTES: usize = 4 + 1 + 4 + 4 + 8;
/// The largest slice a host writes or a command reads.
pub const MAX_SLICE_BYTES: usize = 64 * 1024 * 1024;
pub const EXPORT_SCHEMA: &str = "mmorpg/replay-slice-export/v1";
pub const EXTERNAL_CONDITIONS: &str = "Replay reproduces the simulation's work, not disk, network or CPU contention: repeat those with the scenario's injected conditions and compare the incident summaries.";

/// One zone's journal slice and the build it replays on.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReplaySlice {
    pub zone: ZoneId,
    pub protocol_id: u32,
    pub content_revision: u64,
    pub journal: ReplayLog,
}

/// What a slice holds besides simulation state: the export's disclosure.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct SliceContents {
    pub players_at_baseline: usize,
    pub admissions: usize,
    pub removals: usize,
    pub commands: usize,
    pub host_inputs: usize,
    /// Say and yell commands: free text a player typed.
    pub chat_commands: usize,
    /// Spoken lines and pending chat intents inside the slice's full snapshots.
    pub chat_in_snapshots: usize,
    pub checkpoints: usize,
}

fn content_revision(zone: ZoneId) -> u64 {
    mmorpg_core::content_for_zone(zone).revision()
}

fn spoken(message: &ChatMessage) -> bool {
    !matches!(message, ChatMessage::Emote(_))
}

impl ReplaySlice {
    /// A slice of `journal` for this build.
    #[must_use]
    pub fn new(zone: ZoneId, journal: ReplayLog) -> Self {
        Self {
            zone,
            protocol_id: mmorpg_protocol::PROTOCOL_ID,
            content_revision: content_revision(zone),
            journal,
        }
    }

    pub fn encode(&self) -> Result<Vec<u8>> {
        let journal = self.journal.encode().map_err(|cause| cause.to_string())?;
        let mut bytes = Vec::with_capacity(HEADER_BYTES + journal.len());
        bytes.extend_from_slice(MAGIC);
        bytes.push(VERSION);
        bytes.extend_from_slice(&self.zone.get().to_be_bytes());
        bytes.extend_from_slice(&self.protocol_id.to_be_bytes());
        bytes.extend_from_slice(&self.content_revision.to_be_bytes());
        bytes.extend_from_slice(&journal);
        if bytes.len() > MAX_SLICE_BYTES {
            return Err(format!("slice of {} bytes exceeds {MAX_SLICE_BYTES}", bytes.len()).into());
        }
        Ok(bytes)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self> {
        if bytes.len() > MAX_SLICE_BYTES {
            return Err(format!("slice of {} bytes exceeds {MAX_SLICE_BYTES}", bytes.len()).into());
        }
        let header = bytes
            .get(..HEADER_BYTES)
            .ok_or("not a replay slice: truncated header")?;
        if &header[..4] != MAGIC {
            return Err("not a replay slice".into());
        }
        if header[4] != VERSION {
            return Err(format!("unsupported replay slice version {}", header[4]).into());
        }
        let word = |at: usize| u32::from_be_bytes(header[at..at + 4].try_into().expect("4 bytes"));
        Ok(Self {
            zone: ZoneId::new(word(5)),
            protocol_id: word(9),
            content_revision: u64::from_be_bytes(header[13..21].try_into().expect("8 bytes")),
            journal: ReplayLog::decode(&bytes[HEADER_BYTES..])
                .map_err(|cause| cause.to_string())?,
        })
    }

    /// The first and last tick the slice's records cover.
    #[must_use]
    pub fn ticks(&self) -> Option<(u64, u64)> {
        let records = self.journal.records();
        Some((records.first()?.tick(), records.last()?.tick()))
    }

    /// Counts what the slice holds besides simulation state.
    #[must_use]
    pub fn contents(&self) -> SliceContents {
        let mut contents = SliceContents::default();
        let content = mmorpg_core::content_for_zone(self.zone);
        let mut snapshot_chat = |payload: &[u8]| {
            // The adapter's own checkpoint layout: the canonical zone, then its characters. One
            // that does not decode fails replay, and export replays first.
            if let Ok((snapshot, _, _)) =
                ZoneGameServerAdapter::decode_character_checkpoint(payload, &content)
            {
                for player in &snapshot.players {
                    contents.chat_in_snapshots += player
                        .chat
                        .iter()
                        .filter(|line| spoken(&line.message))
                        .count()
                        + player
                            .combat
                            .intents
                            .iter()
                            .filter(|queued| {
                                matches!(&queued.intent, PlayerIntent::Chat(message) if spoken(message))
                            })
                            .count();
                }
            }
        };
        for record in self.journal.records() {
            match record {
                ReplayRecord::Baseline { baseline } => {
                    contents.players_at_baseline = baseline.players.len();
                    snapshot_chat(&baseline.snapshot.payload);
                }
                ReplayRecord::PlayerAdmitted { .. } => contents.admissions += 1,
                ReplayRecord::PlayerRemoved { .. } => contents.removals += 1,
                ReplayRecord::CommandApplied { payload, .. } => {
                    contents.commands += 1;
                    // Only applied commands are journaled, so each decodes; count one that
                    // does not as chat, so an export never misses free text.
                    let chat = mmorpg_protocol::decode_command_envelope(payload)
                        .map_or(true, |envelope| {
                            matches!(envelope.command, ZoneCommand::Chat { .. })
                        });
                    contents.chat_commands += usize::from(chat);
                }
                ReplayRecord::HostInputApplied { .. } => contents.host_inputs += 1,
                ReplayRecord::Checkpoint { snapshot } => {
                    contents.checkpoints += 1;
                    snapshot_chat(&snapshot.payload);
                }
                ReplayRecord::DigestCheckpoint { .. } => contents.checkpoints += 1,
            }
        }
        contents
    }

    /// Replays the slice with game-server's verifier on a fresh adapter of its zone. Every
    /// per-tick checkpoint must match the live zone's, or the replay fails.
    pub fn replay(&self) -> Result<Value> {
        if self.protocol_id != mmorpg_protocol::PROTOCOL_ID
            || self.content_revision != content_revision(self.zone)
        {
            return Err(format!(
                "the slice was recorded by protocol {:08x} with content {:016x}; this build is protocol {:08x} with content {:016x}: replay it with the incident's build",
                self.protocol_id,
                self.content_revision,
                mmorpg_protocol::PROTOCOL_ID,
                content_revision(self.zone)
            )
            .into());
        }
        let mut adapter = ZoneGameServerAdapter::with_content(
            self.zone,
            mmorpg_core::content_for_zone(self.zone),
        )?;
        // As on the durable host the slice came from.
        adapter.require_durable_character_claims();
        let verified = verify_replay(adapter, &self.journal).map_err(|cause| cause.to_string())?;
        let (from, to) = self.ticks().ok_or("the slice is empty")?;
        let last = self.journal.records().last();
        let ends_checked = matches!(
            last,
            Some(ReplayRecord::Checkpoint { .. } | ReplayRecord::DigestCheckpoint { .. })
        ) && verified.final_snapshot.tick == to;
        Ok(json!({
            "zone": self.zone.get(),
            "fromTick": from,
            "toTick": to,
            "records": verified.records_verified,
            "checkpointsVerified": verified.checkpoints_verified,
            "finalTick": verified.final_snapshot.tick,
            "finalStateHash": format!("{:016x}", verified.final_snapshot.state_hash),
            "sameCanonicalState": ends_checked,
            "externalConditions": EXTERNAL_CONDITIONS,
        }))
    }
}

/// Writes `bytes` to a new file only its owner can read.
pub fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

fn read(path: &Path) -> Result<(Vec<u8>, ReplaySlice)> {
    let length = fs::metadata(path)?.len();
    if length > MAX_SLICE_BYTES as u64 {
        return Err(format!("slice of {length} bytes exceeds {MAX_SLICE_BYTES}").into());
    }
    let bytes = fs::read(path)?;
    let slice = ReplaySlice::decode(&bytes)?;
    Ok((bytes, slice))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// `mmorpg-zone-host --replay SLICE`: replays one slice and reports the canonical state.
pub fn replay_file(path: &Path) -> Result<Value> {
    let (bytes, slice) = read(path)?;
    let mut answer = slice.replay()?;
    answer["sha256"] = json!(hex(&Sha256::digest(&bytes)));
    Ok(answer)
}

/// `mmorpg-zone-host --replay-export SLICE OUT [--include-chat]`: the explicit export of
/// a private slice. It replays the slice first, refuses one with spoken chat unless
/// `include_chat`, writes `destination` as a new 0600 file and answers with the manifest
/// of what the copy holds.
pub fn export(source: &Path, destination: &Path, include_chat: bool) -> Result<Value> {
    let (bytes, slice) = read(source)?;
    let verification = slice.replay()?;
    let contents = slice.contents();
    let chat = contents.chat_commands + contents.chat_in_snapshots;
    if chat > 0 && !include_chat {
        return Err(format!(
            "the slice holds {} chat commands and {} spoken lines in its snapshots, which its canonical state needs: export it with --include-chat only if every speaker agreed",
            contents.chat_commands, contents.chat_in_snapshots
        )
        .into());
    }
    write_private(destination, &bytes)?;
    Ok(json!({
        "schema": EXPORT_SCHEMA,
        "zone": slice.zone.get(),
        "sha256": hex(&Sha256::digest(&bytes)),
        "bytes": bytes.len(),
        "build": {
            "protocolId": format!("{:08x}", slice.protocol_id),
            "contentRevision": format!("{:016x}", slice.content_revision),
        },
        "verification": verification,
        "contents": {
            "playersAtBaseline": contents.players_at_baseline,
            "admissions": contents.admissions,
            "removals": contents.removals,
            "commands": contents.commands,
            "hostInputs": contents.host_inputs,
            "chatCommands": contents.chat_commands,
            "chatInSnapshots": contents.chat_in_snapshots,
            "checkpoints": contents.checkpoints,
        },
        "redaction": {
            "never": "sessions, reconnect tokens, account identity, character names, addresses, paths and logs: the journal holds none of them",
            "kept": "opaque character IDs, character records, commands and any included chat: the canonical state the replay proves depends on them",
            "chatIncluded": chat > 0,
        },
        "replayCommand": "mmorpg-zone-host --replay <file>",
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_server::{MatchRuntime, ReconnectToken};
    use mmorpg_core::{ChatChannel, ChatText, ClassChoice, ZoneSimulation, greyhaven_vale};

    /// A short journal of the real zone from a committed-style baseline: a stored
    /// character admitted, one chat line and a few ticks.
    fn journal() -> ReplayLog {
        journal_with(false)
    }

    /// With `checkpoint_after_chat` the baseline holds the queued chat line itself.
    fn journal_with(checkpoint_after_chat: bool) -> ReplayLog {
        let zone = ZoneId::new(1);
        let adapter = || {
            let mut adapter =
                ZoneGameServerAdapter::with_content(zone, greyhaven_vale::content()).unwrap();
            adapter.require_durable_character_claims();
            adapter
        };
        let mut runtime = MatchRuntime::new_with_replay_capture(adapter(), 20);
        runtime.checkpoint_replay().unwrap();
        let lease = runtime.admit(ReconnectToken([3; 16])).unwrap();
        let mut scratch = ZoneSimulation::with_content(zone, greyhaven_vale::content()).unwrap();
        scratch
            .create_character(99, ClassChoice::from_appearance(4).unwrap())
            .unwrap();
        let record = scratch
            .capture_character(99, mmorpg_core::CharacterId::new("slice-ranger").unwrap())
            .unwrap();
        let input = ZoneGameServerAdapter::character_admission_input(&record).unwrap();
        runtime.submit_host_input(lease.player_id, &input).unwrap();
        runtime.advance_tick().unwrap();
        let chat = mmorpg_protocol::encode_command(ZoneCommand::Chat {
            channel: ChatChannel::Say,
            text: ChatText::new("well met").unwrap(),
        });
        runtime
            .submit_command(lease.player_id, lease.connection_epoch, 1, &chat)
            .unwrap();
        if checkpoint_after_chat {
            runtime.checkpoint_replay().unwrap();
        }
        for _ in 0..3 {
            runtime.advance_tick().unwrap();
        }
        runtime.replay_log().unwrap().clone()
    }

    #[test]
    fn a_slice_round_trips_and_replays_to_the_live_state() {
        let slice = ReplaySlice::new(ZoneId::new(1), journal());
        let decoded = ReplaySlice::decode(&slice.encode().unwrap()).unwrap();
        assert_eq!(decoded, slice);
        let answer = decoded.replay().unwrap();
        assert_eq!(answer["sameCanonicalState"], true);
        assert_eq!(answer["finalTick"], answer["toTick"]);
        let contents = decoded.contents();
        assert_eq!((contents.admissions, contents.host_inputs), (1, 1));
        assert_eq!((contents.commands, contents.chat_commands), (1, 1));
    }

    /// A checkpoint of a seeded world with players moving replays onto a fresh adapter,
    /// as a durable host's slices do: the seed and the moves come from the baseline.
    #[test]
    fn a_moving_seeded_zone_replays_from_a_later_checkpoint() {
        let zone = ZoneId::new(100);
        let mut live = ZoneGameServerAdapter::with_world_seed(
            zone,
            mmorpg_core::content_for_zone(zone),
            0x5eed_1496,
        )
        .unwrap();
        live.require_durable_character_claims();
        let mut runtime = MatchRuntime::new_with_replay_capture(live, 20);
        let mut sessions = Vec::new();
        for index in 0..4u8 {
            let lease = runtime.admit(ReconnectToken([index + 1; 16])).unwrap();
            let mut scratch =
                ZoneSimulation::with_content(zone, mmorpg_core::content_for_zone(zone)).unwrap();
            scratch
                .create_character(99, ClassChoice::from_appearance(4).unwrap())
                .unwrap();
            let record = scratch
                .capture_character(
                    99,
                    mmorpg_core::CharacterId::new(format!("bot-{index}")).unwrap(),
                )
                .unwrap();
            runtime
                .submit_host_input(
                    lease.player_id,
                    &ZoneGameServerAdapter::character_admission_input(&record).unwrap(),
                )
                .unwrap();
            sessions.push(lease);
        }
        let mut sequence = 0;
        for tick in 0..300 {
            if tick % 6 == 0 {
                sequence += 1;
                for (index, lease) in sessions.iter().enumerate() {
                    let command = mmorpg_protocol::encode_command(ZoneCommand::Move {
                        forward: 1,
                        strafe: 0,
                        facing: 53000 + 1000 * index as u16,
                    });
                    runtime
                        .submit_command(lease.player_id, lease.connection_epoch, sequence, &command)
                        .unwrap();
                }
            }
            runtime.advance_tick().unwrap();
        }
        runtime.checkpoint_replay().unwrap();
        for _ in 0..10 {
            runtime.advance_tick().unwrap();
        }
        let slice = ReplaySlice::new(zone, runtime.replay_log().unwrap().clone());
        assert_eq!(slice.replay().unwrap()["sameCanonicalState"], true);
    }

    #[test]
    fn chat_inside_a_baseline_snapshot_is_counted() {
        let slice = ReplaySlice::new(ZoneId::new(1), journal_with(true));
        let contents = slice.contents();
        assert_eq!(contents.chat_commands, 0);
        assert!(contents.chat_in_snapshots > 0, "{contents:?}");
        assert_eq!(slice.replay().unwrap()["sameCanonicalState"], true);
    }

    #[test]
    fn a_tampered_or_foreign_slice_does_not_replay() {
        let slice = ReplaySlice::new(ZoneId::new(1), journal());
        let mut bytes = slice.encode().unwrap();
        bytes[4] = 9;
        assert!(ReplaySlice::decode(&bytes).is_err());
        let foreign = ReplaySlice {
            content_revision: slice.content_revision ^ 1,
            ..slice
        };
        assert!(foreign.replay().is_err());
    }

    #[test]
    fn export_refuses_chat_unless_included_and_writes_a_private_copy() {
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("zone-1.slice");
        write_private(
            &source,
            &ReplaySlice::new(ZoneId::new(1), journal())
                .encode()
                .unwrap(),
        )
        .unwrap();
        let out = directory.path().join("export.slice");
        let refused = export(&source, &out, false).unwrap_err().to_string();
        assert!(refused.contains("--include-chat"), "{refused}");
        assert!(!out.exists());
        let manifest = export(&source, &out, true).unwrap();
        assert_eq!(manifest["redaction"]["chatIncluded"], true);
        assert_eq!(manifest["verification"]["sameCanonicalState"], true);
        assert_eq!(replay_file(&out).unwrap()["sha256"], manifest["sha256"]);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&out).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
    }
}
