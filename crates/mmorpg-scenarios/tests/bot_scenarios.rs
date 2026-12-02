//! One trial per checked-in bot scenario (`scenarios/bots/<name>.toml`, #540), so nextest runs
//! them in parallel and a failure names its scenario. Each trial runs the scenario twice: the
//! runs must agree (determinism), pass and reproduce `<name>.expected` byte for byte. After an
//! intentional behavior change, regenerate with:
//!
//! ```sh
//! MMORPG_SCENARIOS_UPDATE=1 cargo test -p mmorpg-scenarios --locked
//! ```

mod support;

use std::path::Path;

use libtest_mimic::{Arguments, Failed, Trial};
use mmorpg_scenarios::bots;

/// Ticks at which [`captures_agree`] compares the records (#1449), besides each run's last.
const CAPTURE_SAMPLE_TICKS: u64 = 40;

/// A durable host's storage reads each committed tick's records straight from the canonical
/// snapshot (#1449). They must equal what the live zone captures, and on the run's last tick
/// what the zone restored from that snapshot captures, for every player.
fn captures_agree(
    tick: u64,
    last: bool,
    adapter: &mmorpg_game_server::ZoneGameServerAdapter,
) -> Result<usize, String> {
    if !tick.is_multiple_of(CAPTURE_SAMPLE_TICKS) && !last {
        return Ok(0);
    }
    let zone = adapter.zone();
    let snapshot = zone.snapshot().map_err(|error| error.to_string())?;
    let restored = last
        .then(|| {
            mmorpg_core::ZoneSimulation::from_snapshot(snapshot.clone(), zone.content().clone())
        })
        .transpose()
        .map_err(|error| error.to_string())?;
    let mut compared = 0;
    for player in &snapshot.players {
        let id = mmorpg_core::CharacterId::new(format!("sampled-{}", player.player_id))
            .map_err(|error| error.to_string())?;
        let live = zone.capture_character(player.player_id, id.clone()).ok();
        let read = snapshot
            .capture_character(zone.content(), player.player_id, id.clone())
            .ok();
        if live != read {
            return Err(format!(
                "t={tick} player {}: snapshot record differs from the live zone's",
                player.player_id
            ));
        }
        if let Some(restored) = &restored
            && restored.capture_character(player.player_id, id).ok() != read
        {
            return Err(format!(
                "t={tick} player {}: snapshot record differs from the restored zone's",
                player.player_id
            ));
        }
        compared += usize::from(read.is_some());
    }
    Ok(compared)
}

fn check(path: &Path) -> Result<(), Failed> {
    let text = std::fs::read_to_string(path)?;
    let run = || bots::load(&text).and_then(|scenario| bots::run(&scenario));
    let mut disagreement = None;
    let mut observe = |tick, last, adapter: &_| {
        if disagreement.is_none()
            && let Err(error) = captures_agree(tick, last, adapter)
        {
            disagreement = Some(error);
        }
    };
    let report =
        bots::load(&text).and_then(|scenario| bots::run_observed(&scenario, Some(&mut observe)))?;
    if let Some(error) = disagreement {
        return Err(error.into());
    }
    if report.to_json_lines() != run()?.to_json_lines() {
        return Err("two runs of the scenario differ".into());
    }
    let actual = report.to_text();
    let expected_path = path.with_extension("expected");
    if support::updating() {
        std::fs::write(&expected_path, &actual)?;
    } else {
        let expected = std::fs::read_to_string(&expected_path).unwrap_or_default();
        if expected != actual {
            return Err(format!(
                "scenario output changed; rerun with MMORPG_SCENARIOS_UPDATE=1 if intentional:\n\
                 --- expected\n{expected}--- actual\n{actual}"
            )
            .into());
        }
    }
    if !report.passed() {
        return Err(format!("checked-in scenario must pass:\n{actual}").into());
    }
    support::check_json_matches_text(&report);
    Ok(())
}

fn main() {
    let arguments = Arguments::from_args();
    let trials = support::scenario_files("bots")
        .into_iter()
        .map(|path| {
            let name = path
                .file_stem()
                .and_then(|stem| stem.to_str())
                .expect("scenario file names are UTF-8")
                .to_owned();
            Trial::test(name, move || check(&path))
        })
        .collect();
    libtest_mimic::run(&arguments, trials).exit();
}
