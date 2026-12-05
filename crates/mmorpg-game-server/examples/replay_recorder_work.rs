//! Deterministic work samples of `zone-replay-recording` in `.performance/contract.json`
//! (#1583), printed as the `operations` part of `coding-tooling/work-evidence/v1`;
//! `scripts/operation-work.py` adds the envelope. Counters only; nothing is timed.
//!
//! One committed batch as a durable zone's storage worker records it for diagnostics replay
//! under `MMORPG_DIAGNOSTICS_REPLAY=1` (`persistence::hosted`, as its `tick` runs
//! `ReplayRecorder::record` after the batch's cold steps): a Greyhaven zone with `players`
//! admitted characters, `inputs` of whom moved during the batch's tick. The sample is the
//! heaviest batch, one that also starts a generation: the recorder's bound is zero, so the
//! batch's checkpoint becomes the next baseline at once. Recording stays in memory, off the
//! tick path, and takes no storage I/O.
use game_server::{MatchRuntime, ReconnectToken, ReplayLog};
use mmorpg_core::{CharacterId, ClassChoice, ZoneCommand, ZoneId, ZoneSimulation, greyhaven_vale};
use mmorpg_game_server::ZoneGameServerAdapter;
use mmorpg_game_server::diagnostics::replay::{RecorderWork, ReplayRecorder};

const ZONE: ZoneId = ZoneId::new(1);

type Error = Box<dyn std::error::Error>;

/// The records of `log` after its baseline, as the batch's journal segment: game-server's
/// replay framing is a 5-byte header, then per record a kind byte, its tick, its body's
/// length and the body.
fn after_baseline(log: &ReplayLog) -> Result<ReplayLog, Error> {
    let bytes = log.encode()?;
    let header = 4 + 1;
    let length = u32::from_be_bytes(bytes[header + 9..header + 13].try_into()?) as usize;
    let mut suffix = bytes[..header].to_vec();
    suffix.extend_from_slice(&bytes[header + 13 + length..]);
    let suffix = ReplayLog::decode(&suffix)?;
    assert_eq!(suffix.records(), &log.records()[1..]);
    Ok(suffix)
}

fn sample(players: usize, inputs: usize) -> Result<String, Error> {
    let mut adapter = ZoneGameServerAdapter::with_content(ZONE, greyhaven_vale::content())?;
    adapter.require_durable_character_claims();
    let mut runtime = MatchRuntime::new_with_replay_capture(adapter, 20);
    runtime.checkpoint_replay()?;
    let mut scratch = ZoneSimulation::with_content(ZONE, greyhaven_vale::content())?;
    scratch.create_character(1, ClassChoice::from_appearance(4).ok_or("no such class")?)?;
    let mut sessions = Vec::new();
    for index in 0..players {
        let lease = runtime.admit(ReconnectToken([u8::try_from(index % 250)? + 1; 16]))?;
        let record = scratch.capture_character(1, CharacterId::new(format!("worker-{index}"))?)?;
        runtime.submit_host_input(
            lease.player_id,
            &ZoneGameServerAdapter::character_admission_input(&record)?,
        )?;
        sessions.push(lease);
    }
    runtime.advance_tick()?;
    let mut recorder = ReplayRecorder::new(0);
    let journal = after_baseline(runtime.replay_log().ok_or("no replay")?)?;
    let checkpoint = runtime.checkpoint_replay()?;
    recorder.record(&journal, &checkpoint, &mut RecorderWork::default());
    for lease in sessions.iter().take(inputs) {
        let command = mmorpg_protocol::encode_command(ZoneCommand::Move {
            forward: 1,
            strafe: 0,
            facing: 0,
        });
        runtime.submit_command(lease.player_id, lease.connection_epoch, 1, &command)?;
    }
    runtime.advance_tick()?;
    let journal = after_baseline(runtime.replay_log().ok_or("no replay")?)?;
    let checkpoint = runtime.checkpoint_replay()?;
    let mut work = RecorderWork::default();
    recorder.record(&journal, &checkpoint, &mut work);
    assert_eq!(work.batches, 1, "one record per batch");
    assert_eq!(work.baselines, 1, "the batch starts a generation");
    assert_eq!(
        work.records_appended,
        u64::try_from(inputs + 1)?,
        "{work:?}"
    );
    Ok(format!(
        "{{\"dimensions\":{{\"players\":{players},\"inputs\":{inputs}}},\"metrics\":{{\"batches_recorded\":{},\"records_appended\":{},\"journal_bytes\":{},\"baselines_taken\":{},\"baseline_bytes\":{}}}}}",
        work.batches,
        work.records_appended,
        work.bytes_measured,
        work.baselines,
        work.baseline_bytes
    ))
}

fn main() -> Result<(), Error> {
    let samples = [(4, 1), (16, 1), (64, 1), (16, 4), (16, 16)]
        .into_iter()
        .map(|(players, inputs)| sample(players, inputs))
        .collect::<Result<Vec<_>, _>>()?;
    println!(
        "{{\"operations\":[{{\"id\":\"zone-replay-recording\",\"samples\":[{}]}}]}}",
        samples.join(",")
    );
    Ok(())
}
