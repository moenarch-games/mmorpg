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
    // The history below explains how the counts moved.
    // Rapier physics (#271) replaced the first-party engine's pair, TOI and contact
    // counters; these ceilings were recorded on the switch. Sliding around other
    // characters (#273) moved the spread 32-player fight slightly. The outer valley
    // (content revision 12, #159) adds 15 creatures and about 700 trunks, so every
    // step's Rapier world holds more bodies. Its hills (revision 13) moved the spread
    // 32-player fight's creatures slightly, and so did sliding around off-axis contacts.
    // The Greyfang cave (revision 14) adds eight rock boxes to every step's world. Snapshot v25
    // (#286) adds a projectile count byte to every projection. Content revision 15 (#288) stands 17
    // breakable props on fixed bodies in every step's world; projections show the props near
    // the players after every other unit, and snapshot v26 adds a debris count byte. Content
    // revision 17 (#297) adds the hill ogre: one more creature for AI and physics every tick,
    // and the spread fights' players stand by shifted spawns of the longer spawn table. Content
    // revision 18 (#56) adds the mill hoist's platform body to every step's world, and
    // revision 19 (#59) the mill's loading dock and its two ramps. Revision 20 (#305) adds the
    // Redbrand watch post's three pieces to every step's world, and snapshot v27 a piece count
    // byte to every projection. Creature navigation (#307) routes blocked chases around
    // walls, which moves the spread and crowded fights. Revision 21 (#58) stands two heavy crates
    // in every step's world, and the spread fights push and see them. Revision 22 (#276) gives
    // Garrick his telegraphed Redbrand Whirl, whose cast events the camp fight's players see.
    // Revision 23 (#274) deepens Stillwater Lake, so its creatures stop at the basin, and
    // snapshot v32 adds the viewer's two breath bytes to every projection; the basin's edge
    // keeps its flat cells in the heightfield, which moves the crowded fight a little.
    // Revision 24 (#274) adds the Sunken Shrine's 28 boxes to every step's world, and its
    // lurkers swim, which shifts the zone RNG and so the fights' creatures. Revision 25 (#160)
    // garrisons the Greyfang cave with six more creatures for AI and physics every tick and
    // adds its sealed threshold box, which shifts the zone RNG and the fights again. Revision 26
    // (#431) rebuilds the shrine on the asset-tooling kit with 15 more boxes in every step.
    // Revision 28 (#423) lifts the lake onto the basin terrace, which shifts the zone RNG and
    // keeps the spread and crowded fights' creatures thinking and testing a little more. The
    // 60 Hz zone (#379) covers half the time in the same ticks; its creatures run on subunit
    // steering, which moves the crowded fights a little. Farmland and Hamlets (#424) adds its
    // buildings, fences and trees to every step's world, and `i32` positions grow every
    // entity record by six bytes. The Bandit Highlands (#425) add their stronghold, crags and
    // pines to every step's world, and the Marsh-Lake Wetlands (#426) their island, cottage and
    // trees. The three towers' ladders (#490) add three boxes to every step's world. Free-aim swings
    // (#517) replace auto-attack: swings turn their bots and whiffs are seen, which moves the
    // spread and crowded fights a little. The night raid (#530) reserves 18 raider spawns, which
    // reseeds the zone RNG and moves the fights, and adds its signal byte to every projection.
    // Elden's walk-in house (#158) trades house 103's box for its 16 wall and furniture boxes and
    // its door leaf in every step's world, and its door record joins every projection. No
    // fixture places a player inside geometry (#534): the fights' players stand on the first free
    // slot near their spawns, which moves who meets which creature. Sheets sent until acknowledged (#544)
    // leave the bag, quest, loot and ability sheets out of a quiet projection; entities take the room.
    // Solid dressing (#577) adds 361 fixed boxes (lamps, signposts, barrels, carts, the dock, the
    // market square's proxies and the loose rocks) and the dock's ramp to every step's world:
    // 362 more body visits a tick, and nothing else moves. The climbing ropes (#621) add three
    // columns: 3 more body visits a tick. The authored landscape/collision stack (#644)
    // adds 580 fixed bodies including the mill gallery, then clears seven intersecting
    // trunks at the moved shore/shrine: a net 206,280 visits per 360 ticks.
    // Engine capsule navigation and changed visible geography move the spread fights;
    // the existing example records exact deterministic operation/byte evidence.
    // The appended western/northern canopy and hideout add 534 net fixed bodies
    // (192,240 visits per 360 ticks). The dry ridge trail admits five additional trunks
    // (1,800 visits); the brook mill adds 16 more bodies (5,760 visits).
    // AI and projection ceilings are unchanged; the byte ceilings grew one byte per projection for
    // the summoned-terrain count (#293). The boulder trap (#299) stands one more prop on a fixed
    // sphere in every step's world: 360 more body visits per 360 ticks.
    // World traps (#300) add one count byte to every projection. The Bandit Highlands garrison
    // (#502) adds 25 creatures for AI and physics every tick (9,000 of each per 360 ticks); the
    // spread fights' bots stay on the Vale's part of the spawn table. The rock the brook sinks
    // under adds one fixed body: 360 more body visits per 360 ticks. The Marsh-Lake Wetlands'
    // creatures (#506) add 31 more (11,160 of each per 360 ticks), and the bots keep off them too.
    // Three cave supplies (#719) add fixed prop bodies and shift the spread fixtures' sampled
    // spawn indices: fights-8 emits 1,825,497 bytes and fights-32 tests 431,424 candidates.
    // Refresh only those exceeded ceilings; the idle/crowded fixtures keep their ceilings.
    // The whole Greyhaven region (#810) trades the eight boundary wall boxes for wall mesh
    // pieces along its outline: 36 more body visits a tick (12,960 per 360 ticks).
    // Sleeping far creatures and idle ones deciding one tick in ten (#814) cut AI evaluations
    // (49,320 to 9,972 idle; swimmers still decide every tick), and the changed wandering moves
    // fights-32's candidates a little.
    // The redesigned region (#816) stands its forests, rock fields and new creatures in every
    // step's world (about 10,500 more admitted bodies a tick); its far creatures sleep, but the
    // Westmere Tarn's three lurkers swim and decide every tick (1,080 more per 360 ticks).
    // The spread fixtures leave the wild sub-regions' creatures out (#816), and the Vale's heart
    // (#816) moves fights-32's candidates a little: 434,117 tested.
    // Residents walking their day (#819) cross fights-8's projections: 1,833,583 bytes.
    // The hamlets' rats, boars and wolves (#859) keep out of the bots' spread but share the zone:
    // fights-8 evaluates 17,004 AI decisions, and the hamlets' three quest givers' markers join
    // every quest sheet: 1,841,725 bytes.
    // Per-creature random streams (#861) re-roll every creature's level, wander and fight once:
    // fights-8 evaluates 17,156 AI decisions and crowded-fights-64 13,344. From here on a new
    // spawn moves no other creature's rolls, so content alone no longer shifts these counters.
    // 32-bit content IDs and the world and waystone sheets (#882) widen the projections:
    // 6,151,648, 1,915,421, 8,176,453 and 24,553,949 bytes.
    // Movement-state strikes (#885) wind up, chain and announce each strike: fights-8 evaluates
    // 17,264 AI decisions, and fights-8 and fights-32 project 1,934,086 and 8,204,294 bytes.
    // The second settlement props batch (#891) stands 84 proxy boxes in every step's world:
    // 30,240 more body visits per 360 ticks, and nothing else moves.
    // Beasts wind up their bites (#889), so their fights last a little longer: fights-8
    // evaluates 17,372 AI decisions and projects 1,934,120 bytes, and fights-32 evaluates 25,530,
    // tests 438,211 candidates and projects 8,288,034 bytes, and crowded-fights-64 visits 5,154,372
    // bodies.
    // Static colliders leave the count (#895): counter 1 now sums the bodies each step
    // visits (moving bodies and platforms), not every admitted body, so scenery no longer
    // moves it; static colliders cost a step only through the engine's query tree. The
    // rows are re-recorded at their measured counts with the headroom above.
    // The Greyfang Ridge Redbrand patrol (#911) adds three movers to every step and fights-8's
    // patrol AI tests 90,240 candidates.
    // The `u16` sheet mask (#897) adds one byte to every projection, inside the headroom.
    // The Eastwater Fen wolf pack (#932) lengthens the Vale's spawn table, which moves the
    // fights-8 bots' sampled spawns: they test 103,956 candidates; the rows are re-recorded as
    // measured.
    // The Rimewood scouts (#933) lengthen the spawn table, so the fights fixtures pair players
    // with shifted creatures: fights-8 tests 87,504 candidates. Every row is re-recorded.
    // The spread fights pin their creatures (#960): pairs of bots by 16 listed level 1–2 wolves,
    // boars and rats on level ground, so new spawns elsewhere move no bot. Pairs kill their
    // creatures, and no bot dies to a Redbrand: fights-8 and fights-32 are re-recorded as measured.
    // The optional discoveries (#913) add five guards: every step visits 1,800 more bodies.
    // Every row is re-recorded as measured.
    // The two Greyfang cave bats (#995) hold their flight height every tick, so they never sleep:
    // each fixture gains their 720 AI evaluations and 3,960 body visits. Re-recorded as measured.
    // Millbrook's three farmfolk (#1019) stand beside fights-8's farm fights: each player tests
    // them every tick, 4,320 candidates more, and sees their records in its projections. Its
    // candidate and projection byte counts are re-recorded as measured.
    // Basic strikes hit where their weapon's slash goes (#1315), aimed down at low creatures, so the
    // crowded fight's bots trade a few different blows and kills: its row is re-recorded as
    // measured.
    // Stillwater's lurkers float over its deeper basin (#1343): they hold their floating depth
    // every tick, so their bodies never sleep, and the idle players' interest reaches more of
    // them. The idle row is re-recorded as measured.
    // The rare enemies (#1388) add two bodies to every step (720 visits per fixture) and lengthen
    // the spawn table, which moves the spread fights' creatures; the waystone sheet carries the
    // viewer's recorded rares. Every row is re-recorded as measured.
    // The three Outpost practice targets (#1466) each add one interest candidate for every
    // idle viewer each tick: 3 targets × 16 viewers × 360 ticks = 17,280 candidate checks.
    // With the tougher creatures (#1765) and the movement ramps (#1763) no level 1 bot of the
    // crowd finished its rat within the horizon, so its bots are level 2 (`CROWD_LEVEL`) and kill
    // again; its row is re-recorded as measured.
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
