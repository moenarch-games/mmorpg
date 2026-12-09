//! The `hurt-test` work bounds (#1539, `.performance/contract.json`): every attack's resolution
//! places only the bodies near enough for it to reach and tests their few volumes, so the work
//! follows the fights and never the sleeping creatures or the fights elsewhere; and a crowd
//! round a fighter costs a whole-body bound test each, never a placed body (#1653).
#[path = "../support/hurt_step.rs"]
mod workload;

use workload::{SCALE_POINTS, measure, measure_with};

#[test]
fn hurt_work_follows_the_fights_and_not_the_sleepers() {
    for (pairs, idle, crowd) in SCALE_POINTS {
        let run = measure(pairs, idle, crowd).unwrap();
        let label = format!("{pairs}/{idle}/{crowd}");
        assert!(run.landed >= pairs, "{label}: blows land: {run:?}");
        // A strike or a bite places its one fight's bodies, whatever else the interest cell
        // holds or stands round the fight.
        assert!(run.hurt_bodies_placed <= 2 * pairs, "{label}: {run:?}");
        assert!(run.hurt_volume_tests <= 16 * pairs, "{label}: {run:?}");
        assert!(
            run.hurt_distance_evaluations <= 96 * pairs,
            "{label}: {run:?}"
        );
        // One bound test per candidate the strike or bite considers.
        assert!(
            run.hurt_bound_tests <= (2 + crowd) * pairs,
            "{label}: {run:?}"
        );
        // Each struck wolf flinches (#1627); the sleepers never react.
        assert!(
            (1..=pairs).contains(&run.reactions_advanced),
            "{label}: {run:?}"
        );
        // Each fighter's landing tail is visited until its strike ends it (#1692); the wolves
        // have none.
        assert_eq!(run.tails_advanced, pairs, "{label}: {run:?}");
        // The aim magnetism (#1764) traces a strike again at most once for each body it placed.
        assert!(
            run.strike_retraces <= run.hurt_bodies_placed,
            "{label}: {run:?}"
        );
    }
}

/// The crowded fight with the bounds off places every bystander the strikes consider and tests
/// it volume by volume; with them on the same blows land and the bystanders are ruled out
/// (#1653). Prints both, the evidence the bounds are kept for.
#[test]
fn whole_body_bounds_rule_out_the_crowd_before_placing_it() {
    let (pairs, idle, crowd) = (4, 16, 8);
    let on = measure_with(pairs, idle, crowd, true).unwrap();
    let off = measure_with(pairs, idle, crowd, false).unwrap();
    println!("bounds on:  {on:?}\nbounds off: {off:?}");
    assert_eq!(on.landed, off.landed);
    assert_eq!(on.reactions_advanced, off.reactions_advanced);
    assert_eq!(off.hurt_bound_tests, 0, "{off:?}");
    assert!(on.hurt_bound_rejections >= crowd / 2 * pairs, "{on:?}");
    assert!(
        on.hurt_bodies_placed < off.hurt_bodies_placed,
        "{on:?} {off:?}"
    );
    assert!(
        on.hurt_distance_evaluations < off.hurt_distance_evaluations,
        "{on:?} {off:?}"
    );
}
