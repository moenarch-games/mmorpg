//! Deterministic work samples of `zone-replay-recording` in `.performance/contract.json`
//! (#1583), printed as the `operations` part of `coding-tooling/work-evidence/v1`;
//! `scripts/operation-work.py` adds the envelope. Counters only; nothing is timed.
//!
//! One committed batch as a durable zone's storage worker records it for diagnostics replay
//! under `MMORPG_DIAGNOSTICS_REPLAY=1` (`persistence::hosted`, as its `tick` runs
//! `ReplayRecorder::record` after the batch's cold steps): a Greyhaven zone with `players`
//! admitted characters, `inputs` of whom moved during the batch's tick. The sample is the
//! heaviest batch, one that also starts a generation: the recorder's bound is set so that the
//! batch takes its history to half of it, so its checkpoint becomes the next baseline (an
//! earlier batch of moving ticks holds the rest). Recording stays in memory, off the
//! tick path, and takes no storage I/O.
use game_server::{MatchRuntime, ReconnectToken, ReplayLog};
use mmorpg_core::{CharacterId, ClassChoice, ZoneCommand, ZoneId, ZoneSimulation};
use mmorpg_game_server::ZoneGameServerAdapter;
use mmorpg_game_server::diagnostics::replay::{RecorderWork, ReplayRecorder};
use mmorpg_greyhaven::greyhaven_vale;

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
        let record =
            scratch.capture_character(1, CharacterId::new(format!("worker-{index:03}"))?)?;
        runtime.submit_host_input(
            lease.player_id,
            &ZoneGameServerAdapter::character_admission_input(&record)?,
        )?;
        sessions.push(lease);
    }
    // Everyone paces east and west across the spawn line, turning every tick: a reversal
    // restarts the walk from rest (#1763), so the crowd stays on the plaza however long the
    // batch runs, and no player's state (a waystone or area found off it) depends on its length.
    let commands = [16_384, 49_152].map(|facing| {
        mmorpg_protocol::encode_command(ZoneCommand::Move {
            forward: 1,
            strafe: 0,
            facing,
        })
    });
    let command = |sequence: u32| &commands[usize::from(sequence % 2 == 1)];
    runtime.advance_tick()?;
    let first = after_baseline(runtime.replay_log().ok_or("no replay")?)?;
    let first_checkpoint = runtime.checkpoint_replay()?;
    let baseline = first_checkpoint.replay.encode()?.len();
    // One batch of ticks in which everyone moves, until the record holds twice the
    // baseline: a recorder whose half-bound the sampled batch reaches takes a baseline
    // that size.
    let mut sequence = 0;
    let pad = loop {
        sequence += 1;
        for lease in &sessions {
            runtime.submit_command(
                lease.player_id,
                lease.connection_epoch,
                sequence,
                command(sequence),
            )?;
        }
        runtime.advance_tick()?;
        let pad = after_baseline(runtime.replay_log().ok_or("no replay")?)?;
        if pad.encode()?.len() >= 2 * baseline {
            break pad;
        }
    };
    let pad_checkpoint = runtime.checkpoint_replay()?;
    for lease in sessions.iter().take(inputs) {
        runtime.submit_command(
            lease.player_id,
            lease.connection_epoch,
            sequence + 1,
            command(sequence + 1),
        )?;
    }
    runtime.advance_tick()?;
    let journal = after_baseline(runtime.replay_log().ok_or("no replay")?)?;
    let checkpoint = runtime.checkpoint_replay()?;
    // The sampled batch takes the record's history to exactly half the bound.
    let mut recorder = ReplayRecorder::new(2 * (pad.encode()?.len() + journal.encode()?.len()));
    recorder.record(&first, &first_checkpoint, &mut RecorderWork::default());
    recorder.record(&pad, &pad_checkpoint, &mut RecorderWork::default());
    let mut work = RecorderWork::default();
    recorder.record(&journal, &checkpoint, &mut work);
    assert!(recorder.gap().is_none(), "{:?}", recorder.gap());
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
    // The workload runs on Greyhaven's rules (#1633).
    mmorpg_greyhaven::install();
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
