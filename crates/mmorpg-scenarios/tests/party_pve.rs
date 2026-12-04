//! The client-coordinated party PvE experiment (#1512) keeps the zone the one writer: the
//! candidate pays out what the baseline does, every run's authoritative log replays to the same
//! state, and each fault falls back (or changes nothing) without an outcome the accepted commands
//! do not produce. `docs/reviews/party-pve/README.md` records the full comparison.

use mmorpg_scenarios::party_pve::{self, Case, FAULTS, Fault, Mode, Script};

const RTT_MS: u32 = 100;
/// 100 ms at 60 Hz.
const BATCH_TICKS: u64 = 6;

fn case(mode: Mode, fault: Fault) -> Case {
    Case {
        party: 2,
        rtt_ms: RTT_MS,
        mode,
        batch_ticks: BATCH_TICKS,
        fault,
        verify_replay: true,
    }
}

fn script() -> Script {
    party_pve::record(2).expect("the party's reference fight records")
}

#[test]
fn the_candidate_pays_what_the_zone_pays_without_coordination() {
    let script = script();
    let baseline = party_pve::run(case(Mode::Baseline, Fault::None), &script).unwrap();
    let candidate = party_pve::run(case(Mode::Candidate, Fault::None), &script).unwrap();
    assert!(baseline.fight_ended_at.is_some() && candidate.fight_ended_at.is_some());
    assert!(
        baseline.rewards.equivalent(&candidate.rewards),
        "{:?} != {:?}",
        baseline.rewards,
        candidate.rewards
    );
    assert_eq!(baseline.replay_verified, Some(true));
    assert_eq!(candidate.replay_verified, Some(true));
    // The fight was coordinated, verified by the shadow replay and never fell back.
    assert!(candidate.coordinated_ticks > 0);
    assert_eq!(candidate.fallback, None);
    assert!(candidate.server.shadow_digest_checks > 0);
    assert_eq!(candidate.server.shadow_mismatches, 0);
    // Coordination moves no simulation off the zone: it still steps the whole fight.
    assert!(candidate.server.step.ticks >= baseline.server.step.ticks.min(candidate.ticks));
    // Repeating a run reproduces every deterministic counter.
    let again = party_pve::run(case(Mode::Candidate, Fault::None), &script).unwrap();
    assert_eq!(again.deterministic(), candidate.deterministic());
}

fn faults_hold(faults: &[Fault]) {
    let script = script();
    let clean = party_pve::run(case(Mode::Candidate, Fault::None), &script).unwrap();
    for &fault in faults {
        let run = party_pve::run(case(Mode::Candidate, fault), &script).unwrap();
        let verdict = party_pve::fault_verdict(&clean, &run);
        assert_eq!(verdict["passed"], true, "{}: {verdict}", fault.name());
    }
}

#[test]
fn forged_lost_reordered_and_repeated_batches_change_no_outcome() {
    faults_hold(&FAULTS[..4]);
}

#[test]
fn colluders_third_parties_coordinator_loss_and_host_recovery_change_no_outcome() {
    faults_hold(&FAULTS[4..]);
}
