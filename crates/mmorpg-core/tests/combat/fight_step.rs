//! The `fight-step` work bounds (#1904, `.performance/contract.json`): under the fresh fighting
//! rules each fighter ticks once, a cutting fighter samples its limb a fixed number of times,
//! and only the bodies standing near it are placed for those samples, never the rest of its
//! interest cells.
#[path = "../support/fight_step.rs"]
mod workload;

use workload::{SCALE_POINTS, measure};

#[test]
fn fight_work_follows_the_fighters_and_the_bodies_near_them() {
    mmorpg_greyhaven::install();
    for (fighters, near, far) in SCALE_POINTS {
        let run = measure(fighters, near, far).unwrap();
        let label = format!("{fighters}/{near}/{far}");
        // Each chain's three cuts land on the bandit before its fighter.
        assert!(run.landed >= 3 * fighters, "{label}: blows land: {run:?}");
        assert_eq!(run.player_cast_candidates, 0, "{label}: {run:?}");
        assert_eq!(run.fight_fighters_ticked, fighters, "{label}: {run:?}");
        assert_eq!(
            run.fight_sweep_samples,
            usize::from(mmorpg_core::sim_fight::SWEEP_STEPS) * fighters,
            "{label}: {run:?}"
        );
        // A cut places the bandits round its own fighter: not its neighbours', 10 m away in
        // the same interest cell, and not the far ones.
        assert_eq!(run.fight_cut_bodies, near * fighters, "{label}: {run:?}");
        // Only what a cut touched waits to land, at most the finisher's cleave of three.
        assert!(
            run.fight_blows_accepted >= fighters
                && run.fight_blows_accepted <= near.min(3) * fighters,
            "{label}: {run:?}"
        );
    }
}
