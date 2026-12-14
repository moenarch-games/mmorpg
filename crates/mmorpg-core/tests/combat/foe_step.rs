//! The `foe-step` work bounds (#1916, `.performance/contract.json`): under the fresh fighting
//! rules each foe in a fight ticks its attack once, a cutting foe samples its club a fixed
//! number of times against the units it fights, and a foe at rest costs nothing.
#[path = "../support/foe_step.rs"]
mod workload;

use workload::{SCALE_POINTS, measure};

#[test]
fn foe_work_follows_the_foes_in_a_fight_and_not_those_at_rest() {
    for (fighters, near, far) in SCALE_POINTS {
        let run = measure(fighters, near, far).unwrap();
        let label = format!("{fighters}/{near}/{far}");
        let fighting = fighters * near;
        assert!(run.landed >= fighters, "{label}: blows land: {run:?}");
        // Every brute round a player engaged it, and none far away ticked.
        assert_eq!(run.foe_attacks_ticked, fighting, "{label}: {run:?}");
        let samples = usize::from(mmorpg_core::sim_fight::SWEEP_STEPS);
        assert!(
            run.foe_sweep_samples > 0 && run.foe_sweep_samples <= samples * fighting,
            "{label}: {run:?}"
        );
        // A cut places the one player its foe fights.
        assert!(
            run.foe_cut_bodies > 0 && run.foe_cut_bodies <= fighting,
            "{label}: {run:?}"
        );
    }
}
