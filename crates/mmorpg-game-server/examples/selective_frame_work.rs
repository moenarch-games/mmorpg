//! Deterministic work samples of `zone-selective-frame` in `.performance/contract.json`
//! (#1548), printed as the `operations` part of `coding-tooling/work-evidence/v1`;
//! `scripts/operation-work.py` adds the envelope. Counters only; nothing is timed.
//!
//! One batch's outcome frame as a durable zone's storage worker decides and encodes it under
//! `MMORPG_CRASH_LOSS=selective` (`persistence::hosted`, as its `tick` runs `log_outcomes`
//! after the batch's cold steps): a Greyhaven zone with `players` in-zone characters, each
//! compared with the record last logged for it (`wal::classify`). The sample is the heaviest
//! batch, the one the transient interval comes round in: `changed` characters gained copper
//! (durable progress, logged at once in any batch) and every character moved (transient,
//! logged only with the interval), so the frame carries every character. The worker only
//! queues the frame: the WAL's writer thread writes and syncs it, and it takes no database
//! round trip.
use mmorpg_core::{CharacterId, ClassChoice, ZoneId, ZoneSimulation};
use mmorpg_game_server::persistence::{SelectiveWork, classify, evidence_outcome_frame};
use mmorpg_greyhaven::greyhaven_vale;

const ZONE: ZoneId = ZoneId::new(1);

type Error = Box<dyn std::error::Error>;

/// One batch's frame: `players` characters, of which the first `changed` gained copper and
/// all moved since they were last logged.
fn sample(players: usize, changed: usize) -> Result<String, Error> {
    let mut scratch = ZoneSimulation::with_content(ZONE, greyhaven_vale::content())?;
    scratch.create_character(1, ClassChoice::from_appearance(4).ok_or("no such class")?)?;
    let mut work = SelectiveWork::default();
    let mut logged = Vec::new();
    for index in 0..players {
        let id = CharacterId::new(format!("worker-{index}"))?;
        let before = scratch.capture_character(1, id)?;
        let mut latest = before.clone();
        latest.location.position[0] += 64;
        if index < changed {
            latest.copper += 1;
        }
        if classify(Some(&before), &latest, false, true, &mut work).is_some() {
            logged.push((u32::try_from(index + 1)?, 1, latest));
        }
    }
    evidence_outcome_frame(ZONE, 600, &logged, &mut work)?;
    assert_eq!(work.frames_encoded, 1, "one frame per batch with outcomes");
    assert_eq!(work.characters_classified, u64::try_from(players)?);
    assert_eq!(work.important_logged, u64::try_from(changed)?);
    assert_eq!(work.transient_logged, u64::try_from(players - changed)?);
    Ok(format!(
        "{{\"dimensions\":{{\"players\":{players},\"changed\":{changed}}},\"metrics\":{{\"characters_classified\":{},\"important_logged\":{},\"transient_logged\":{},\"frames_encoded\":{},\"frame_bytes\":{}}}}}",
        work.characters_classified,
        work.important_logged,
        work.transient_logged,
        work.frames_encoded,
        work.frame_bytes
    ))
}

fn main() -> Result<(), Error> {
    // The workload runs on Greyhaven's rules (#1633).
    mmorpg_greyhaven::install();
    let samples = [(4, 1), (16, 1), (64, 1), (16, 4), (16, 16)]
        .into_iter()
        .map(|(players, changed)| sample(players, changed))
        .collect::<Result<Vec<_>, _>>()?;
    println!(
        "{{\"operations\":[{{\"id\":\"zone-selective-frame\",\"samples\":[{}]}}]}}",
        samples.join(",")
    );
    Ok(())
}
