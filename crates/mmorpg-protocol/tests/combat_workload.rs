#[path = "support/combat_workload.rs"]
mod combat_workload;
#[path = "../../mmorpg-core/tests/support/greyhaven_workload.rs"]
mod greyhaven_workload;

use combat_workload::{FIXTURES, TICKS, measure};
use mmorpg_protocol::MAX_PLAYER_PROJECTION_BYTES;

#[test]
fn greyhaven_combat_work_and_wire_budgets_are_ratcheted() {
    // Recorded counts in fixture order: AI, physics body visits, projection
    // candidates and total encoded player-projection bytes. The gate allows
    // `HEADROOM_PERCENT` above each (#895), so ordinary content (a few creatures,
    // props or projection bytes more) passes while a real regression still fails.
    // Re-record a row from the `combat_workload` example when a reviewed change moves
    // a counter past its headroom, or to tighten it after a welcome decrease.
    const HEADROOM_PERCENT: usize = 5;
    let recorded: [[usize; 4]; FIXTURES.len()] = [
        [11_772, 99_360, 328_320, 6_203_424],
        [14_947, 96_480, 92_160, 2_155_025],
        [17_945, 105_038, 506_880, 9_261_649],
        [14_212, 117_732, 2_472_084, 24_526_127],
    ];
    for (fixture, recorded) in FIXTURES.into_iter().zip(recorded) {
        let ceiling = recorded.map(|count| count + count * HEADROOM_PERCENT / 100);
        let report = measure(fixture).unwrap();
        assert_eq!(
            report,
            measure(fixture).unwrap(),
            "{} cold replay",
            fixture.name
        );
        assert_eq!(report.physics_steps, TICKS);
        assert_eq!(report.projections, fixture.players * TICKS);
        // Every player steps every tick; awake creatures step whether or not they decide (#814).
        assert!(report.dynamic_body_visits >= fixture.players * TICKS);
        assert_eq!(report.maintenance_inspections, report.dynamic_body_visits);
        // A step visits its awake movers, its asleep ones and its platforms (#895).
        assert!(report.physics_body_visits >= report.dynamic_body_visits);
        assert!(report.max_projection_bytes <= MAX_PLAYER_PROJECTION_BYTES);
        let actual = [
            report.ai_evaluations,
            report.physics_body_visits,
            report.candidates_tested,
            report.projection_bytes,
        ];
        for (index, (actual, ceiling)) in actual.into_iter().zip(ceiling).enumerate() {
            assert!(
                actual <= ceiling,
                "{} counter {index}: {actual} exceeds {ceiling}",
                fixture.name
            );
        }
        if fixture.fighting {
            // A cheap or truncated script with no real combat cannot pass.
            assert!(report.damage_records >= fixture.players);
            // The 8-bot fight trades blows with wolves at their own bite (#1307) but its 6 s
            // ends before a kill; the larger fights still kill.
            assert!(report.death_records > 0 || fixture.players < 32);
        } else {
            assert_eq!(report.event_records, 0);
            // Far land creatures sleep and near idle ones decide one tick in ten (#814).
            assert!(report.ai_evaluations < 137 * TICKS / 4);
        }
        if fixture.crowded {
            // Whole 14-byte events and 27-byte records beside the fixed part
            // and the door section, a 93-byte self sheet, an 18-byte copper-only
            // corpse sheet, the projectile, debris and piece counts fill the 1,077 bytes
            // (#424: `i32` positions): no further 27-byte record fits.
            assert!(report.max_projection_bytes + 27 > MAX_PLAYER_PROJECTION_BYTES);
            assert!(report.candidates_tested > 1_000_000);
        }
    }
}
