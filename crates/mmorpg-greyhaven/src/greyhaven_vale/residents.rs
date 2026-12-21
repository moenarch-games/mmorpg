//! Greyhaven's people and their days (#819, Atlas 5.1.45–5.1.47). Each resident works at its
//! post by day, walks home at dusk and back at dawn ([`mmorpg_core::NpcRoutine`]), and runs errands
//! at set hours ([`mmorpg_core::Errand`]): to the well, the alehouse, the market, the fields, the
//! fishing shore or the woods. The Outpost's residents (NPCs 10–20) live in its houses; the
//! region's settlements (#818) and the farmland's hamlets (#424) have their own people
//! (NPCs 22–41). Where each stands is in its area's `content/greyhaven/spawns/<area>.json` (#1564).
//!
//! Every point here is an open spot: a doorstep a little in front of a house, a well's side, a
//! road's line. Placement is a pure function of the zone tick, so no state needs saving.

use mmorpg_core::{Errand, HOUR_TICKS, NpcId, NpcRoutine};

use mmorpg_core::trig::facing::{EAST, NORTH, SOUTH, WEST};

/// `tenths` of an hour after midnight, in ticks.
const fn at(tenths: u32) -> u32 {
    tenths * HOUR_TICKS / 10
}

/// An errand leaving at `leave` (tenths of an hour), walking `path`, staying `stay` tenths of an
/// hour facing `facing`.
fn errand(leave: u32, path: &[[i32; 2]], stay: u32, facing: u16) -> Errand {
    Errand {
        leave: at(leave),
        path: path.to_vec(),
        stay: at(stay),
        facing,
        seat: None,
    }
}

/// A routine home along `home` (ending on the doorstep), facing `facing` there, with errands.
fn routine(npc: u32, home: &[[i32; 2]], facing: u16, errands: Vec<Errand>) -> NpcRoutine {
    NpcRoutine {
        npc: NpcId::new(npc),
        path: home.to_vec(),
        home_facing: facing,
        door: None,
        home_seat: None,
        work_seat: None,
        errands,
    }
}

/// The Outpost's well, by the bridge over the brook.
const OUTPOST_WELL: [i32; 2] = [-400, 2_700];
/// In front of the inn's door.
const INN_FRONT: [i32; 2] = [1_450, 620];
/// Doorsteps on the square's west and east houses.
const WEST_HOUSE: [i32; 2] = [-2_400, 1_840];
const EAST_HOUSE: [i32; 2] = [2_400, 1_840];

/// Every resident's day as authored, its walk home ending outside.
#[allow(clippy::too_many_lines)]
fn table() -> Vec<NpcRoutine> {
    vec![
        // The Outpost (NPCs 10–20): homes along the square's edges.
        routine(
            10,
            &[WEST_HOUSE],
            NORTH,
            vec![errand(120, &[[-1_200, 2_300], OUTPOST_WELL], 8, EAST)],
        ),
        routine(
            11,
            &[EAST_HOUSE],
            NORTH,
            vec![errand(95, &[[1_000, 1_100], [200, -600]], 12, NORTH)],
        ),
        routine(
            12,
            &[[650, 3_400], [1_200, 3_350]],
            SOUTH,
            vec![errand(
                140,
                &[[650, 3_400], [1_350, 3_300], [1_600, 2_600]],
                10,
                EAST,
            )],
        ),
        routine(
            13,
            &[[-1_100, 3_380]],
            SOUTH,
            vec![errand(90, &[[0, 1_800], [500, 800], INN_FRONT], 15, NORTH)],
        ),
        routine(
            14,
            &[[1_760, 2_950], [1_760, 3_230], [2_400, 3_230]],
            SOUTH,
            vec![errand(110, &[[800, 2_600], OUTPOST_WELL], 6, WEST)],
        ),
        // The miller walks to Millbrook Farm's windmill for the working day, up the Millbrook
        // Climb.
        routine(
            15,
            &[[1_700, 2_000], [1_700, 800], [2_300, 720]],
            EAST,
            vec![errand(
                75,
                &[
                    [1_600, 2_000],
                    [3_200, 2_000],
                    [4_200, 2_000],
                    [4_200, -1_800],
                    [5_400, -1_800],
                    [5_400, 1_200],
                    [5_400, 2_800],
                    [6_400, 3_300],
                    [7_400, 3_500],
                    [8_100, 2_550],
                ],
                75,
                EAST,
            )],
        ),
        // The herbalist gathers by the South Road below the gate each morning.
        routine(
            16,
            &[[1_200, 3_350]],
            SOUTH,
            vec![errand(
                70,
                &[[500, 2_600], [0, 4_500], [0, 5_600], [-600, 6_400]],
                30,
                WEST,
            )],
        ),
        // The peddler greets travellers at the south gate, then calls at the inn.
        routine(
            17,
            &[[1_650, 2_850], [1_650, 3_230], [2_400, 3_230]],
            SOUTH,
            vec![
                errand(90, &[[500, 2_600], [0, 4_500]], 20, SOUTH),
                errand(150, &[[1_000, 1_800], INN_FRONT], 15, NORTH),
            ],
        ),
        routine(
            18,
            &[[-1_750, 3_150], [-1_100, 3_360]],
            SOUTH,
            vec![errand(130, &[[-1_000, 2_600], OUTPOST_WELL], 8, EAST)],
        ),
        // The porter waits for loads at the north gate, then at the east gate. Errands start
        // after 08:40, when the zone's first scripted visitors have left the square.
        routine(
            19,
            &[WEST_HOUSE],
            NORTH,
            vec![
                errand(90, &[[-1_200, 1_600], [0, 600], [0, -700]], 20, NORTH),
                errand(140, &[[0, 1_900], [2_700, 2_000]], 20, EAST),
            ],
        ),
        // The washer does the washing at the brook below the bridge.
        routine(
            20,
            &[[1_700, 3_260], [2_400, 3_250]],
            SOUTH,
            vec![errand(100, &[[700, 3_300], [650, 3_650]], 15, WEST)],
        ),
        // Farmer Osric Mill sleeps in Millbrook's farmhouse, behind his post (#886).
        routine(4, &[[6_200, 4_150]], SOUTH, Vec::new()),
        // Barrowdown.
        routine(
            22,
            &[[55_700, 66_800], [56_400, 66_800]],
            SOUTH,
            vec![errand(130, &[[54_400, 65_000]], 5, WEST)],
        ),
        routine(
            23,
            &[[53_000, 68_000], [51_600, 67_050]],
            NORTH,
            vec![errand(125, &[[54_000, 68_200], [55_400, 67_400]], 10, EAST)],
        ),
        routine(
            24,
            &[[49_000, 62_000], [50_600, 62_400], [51_600, 62_950]],
            SOUTH,
            Vec::new(),
        ),
        routine(
            25,
            &[[53_000, 67_800], [53_000, 66_000], [56_600, 64_250]],
            NORTH,
            vec![errand(120, &[[54_400, 65_400]], 6, EAST)],
        ),
        routine(
            26,
            &[[52_400, 63_000], [51_600, 62_950]],
            SOUTH,
            vec![
                errand(100, &[[50_000, 61_800], [49_200, 60_400]], 10, WEST),
                errand(150, &[[55_000, 66_800], [55_400, 67_000]], 8, EAST),
            ],
        ),
        // Fenford.
        // The innkeeper sleeps at the Ford Inn (#886).
        routine(27, &[[105_300, 20_600]], EAST, Vec::new()),
        // Maren keeps her stall by the square and shuts it for the night (#826).
        routine(42, &[[100_200, 21_950]], SOUTH, Vec::new()),
        routine(
            28,
            &[[100_750, 23_000], [100_750, 22_400]],
            EAST,
            vec![errand(120, &[[102_800, 21_400]], 6, EAST)],
        ),
        routine(
            29,
            &[[105_000, 23_800], [104_000, 20_600], [100_750, 19_200]],
            EAST,
            vec![errand(
                140,
                &[[105_000, 23_800], [105_300, 20_700]],
                10,
                EAST,
            )],
        ),
        routine(
            30,
            &[[103_600, 19_650]],
            NORTH,
            vec![errand(
                110,
                &[[105_000, 20_800], [105_300, 20_400]],
                10,
                EAST,
            )],
        ),
        // Westmere Lodge: the fisher eats at the fire at noon.
        routine(
            31,
            &[[-66_000, 4_800], [-64_400, 4_400]],
            NORTH,
            vec![errand(120, &[[-66_600, 5_000]], 6, SOUTH)],
        ),
        // The hunters' camp: the trapper walks her lines in the woods by day.
        routine(32, &[[-46_400, 79_950]], SOUTH, Vec::new()),
        routine(
            33,
            &[[-47_400, 80_000], [-46_400, 79_950]],
            SOUTH,
            vec![errand(
                85,
                &[[-49_000, 77_600], [-51_000, 76_000], [-53_600, 74_200]],
                30,
                WEST,
            )],
        ),
        // Greyfang Watch: Pell walks the road north and back twice a day.
        routine(
            35,
            &[[12_400, -86_000]],
            SOUTH,
            vec![
                errand(90, &[[14_600, -88_000], [16_000, -90_000]], 10, NORTH),
                errand(150, &[[14_600, -88_000], [16_000, -90_000]], 10, NORTH),
            ],
        ),
        // The farmland's hamlets. The goodwife, Old Bertil and the farmhand live in their
        // hamlets' farmhouses (#886).
        routine(
            36,
            &[[-8_800, 34_800], [-7_900, 34_800]],
            NORTH,
            vec![errand(
                130,
                &[[-8_800, 35_100], [-8_000, 35_100], [-7_350, 35_600]],
                8,
                SOUTH,
            )],
        ),
        routine(37, &[[-11_200, 32_800], [-9_600, 33_000]], WEST, Vec::new()),
        routine(
            38,
            &[[12_000, 45_600]],
            NORTH,
            vec![errand(
                120,
                &[[12_000, 45_800], [13_000, 45_800], [13_000, 44_200]],
                6,
                EAST,
            )],
        ),
        routine(
            39,
            &[[14_000, 46_400], [14_000, 46_000]],
            NORTH,
            vec![errand(125, &[[12_800, 46_500], [12_200, 46_500]], 6, WEST)],
        ),
        routine(
            40,
            &[[-3_400, 56_000], [-3_400, 55_500]],
            NORTH,
            vec![errand(120, &[[-5_000, 54_200], [-6_200, 53_600]], 6, WEST)],
        ),
        routine(
            41,
            &[[-5_600, 54_000]],
            NORTH,
            vec![errand(140, &[[-6_400, 55_600], [-4_700, 56_000]], 10, EAST)],
        ),
    ]
}

/// Every resident's day. A walk home that ends at a walk-in cottage's doorstep (#843) carries on
/// through the doorway to the bed, or for the cottage's second resident to the hearth.
pub(super) fn routines() -> Vec<NpcRoutine> {
    let mut routines = table();
    let mut housed: Vec<u32> = Vec::new();
    for routine in &mut routines {
        let Some(cottage) = routine
            .path
            .last()
            .and_then(|&end| super::cottages::home_of(end))
        else {
            continue;
        };
        let second = housed.contains(&cottage.house);
        if !second {
            housed.push(cottage.house);
        }
        routine.home_facing = cottage.walk_in(&mut routine.path, second);
    }
    routines
}
