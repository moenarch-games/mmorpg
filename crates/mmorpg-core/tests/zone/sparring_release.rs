//! The `sparring-release` work bounds (#1584, `.performance/contract.json`): the release step
//! looks the courtyard sparring partner up once a tick and checks only its threat table, one
//! entry per recruit it spars with, so it never follows the idle population.
#[path = "../support/sparring_release.rs"]
mod workload;

use workload::{SCALE_POINTS, measure};

#[test]
fn sparring_release_follows_the_partners_threat_table_and_not_the_idle_population() {
    for (recruits, idle) in SCALE_POINTS {
        let run = measure(recruits, idle).unwrap();
        // Recruits in the lesson keep sparring: the release step drops none of them.
        assert_eq!(run.sparring, recruits, "{recruits}/{idle}: {run:?}");
        assert_eq!(run.sparring_lookups, 1, "{recruits}/{idle}: {run:?}");
        assert_eq!(
            run.sparring_threat_scanned, recruits,
            "{recruits}/{idle}: {run:?}"
        );
    }
}
