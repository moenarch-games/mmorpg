#[path = "support/combat_workload.rs"]
mod combat_workload;
#[path = "../../mmorpg-core/tests/support/greyhaven_workload.rs"]
mod greyhaven_workload;

use combat_workload::{FIXTURES, TICKS, measure};
use mmorpg_protocol::{ENTITY_RECORD_BYTES, MAX_PLAYER_PROJECTION_BYTES};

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
        [11_772, 100_800, 339_840, 6_191_973],
        [14_638, 97_609, 92_880, 2_524_025],
        [17_682, 106_209, 526_320, 10_040_693],
        [13_393, 116_933, 2_470_968, 24_502_550],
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
        assert_eq!(report.projections, fixture.players * TICKS);
        // Every player steps every tick; awake creatures step whether or not they decide (#814).
        assert!(report.dynamic_body_visits >= fixture.players * TICKS);
        assert_eq!(report.maintenance_inspections, report.dynamic_body_visits);
        // A step visits its awake movers, its asleep ones and its platforms (#895).
        assert!(report.physics_body_visits >= report.dynamic_body_visits);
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
            // The fresh rules' slower, committed strikes land less often than one a player.
            assert!(report.damage_records >= fixture.players / 2);
            // The 8-bot fight trades blows with wolves at their own bite (#1307) but its 6 s
            // ends before a kill; the larger fights still kill.
            assert!(report.death_records > 0 || fixture.players < 32);
        } else {
            assert_eq!(report.event_records, 0);
            // Far land creatures sleep and near idle ones decide one tick in ten (#814).
            assert!(report.ai_evaluations < 137 * TICKS / 4);
        }
        if fixture.crowded {
            // No further whole entity record fits the largest projection.
            assert!(
                report.max_projection_bytes + ENTITY_RECORD_BYTES > MAX_PLAYER_PROJECTION_BYTES
            );
            assert!(report.candidates_tested > 1_000_000);
        }
    }
}
