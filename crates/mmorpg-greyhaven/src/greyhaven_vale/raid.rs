//! Greyhaven's first night raid target (#530, Atlas 5.1.57, 5.1.67): Millbrook Farm's barn.
//!
//! Redbrand raiders stand up at three outskirts staging lines out of the farmyard's sight. The
//! north line is on the Stillwater Rim Trail, the east line is in the open rim east of the farm,
//! and the south-east line is beyond the field fence's corner. From there they walk to the barn's
//! west and east walls. Survivors withdraw down the Millbrook Climb to the valley floor,
//! pass through the Outpost's central gates, then follow the Hollow Climb to Redbrand's camp.

use mmorpg_core::CreatureSpawn;
use mmorpg_core::{AidKind, AidTask, CreatureId, NpcId, RaidApproach, RaidSite};

use super::ids;
use super::units::templates::REDBRAND_BANDIT;

/// Raiders are Redbrand bandits at the low end of the Hollow's levels.
pub(super) const RAIDER_LEVELS: [u8; 2] = [3, 4];
/// Raiders reserved per approach.
pub(super) const SLOTS: u32 = 6;

/// `(first raider ID, first staging slot, slot step, facing, route to the barn, spread at it, way
/// out to the retreat route)`.
pub(super) type ApproachRow = (
    u32,
    [i32; 2],
    [i32; 2],
    u16,
    &'static [[i32; 2]],
    [i32; 2],
    &'static [[i32; 2]],
);

#[rustfmt::skip]
const APPROACHES: [ApproachRow; 3] = [
    // North: on the Rim Trail, into the farmyard and to the barn's west wall, clear of the crates
    // at its north-west corner.
    (960, [6_100, 600], [120, 0], 0, &[[6_400, 2_900], [6_900, 3_800], [7_280, 3_900]], [0, 110], &[[6_900, 3_800]]),
    // East: across the open rim to the barn's east wall, its north half. Both east lines leave
    // round the barn's north side, north of the crates by its corners.
    (966, [11_200, 3_500], [0, 120], 49_152, &[[9_300, 3_900], [8_720, 3_800]], [0, 110], &[[8_900, 3_700], [8_900, 3_000]]),
    // South-east: beyond the field fence's corner, to the east wall's south half.
    (972, [10_800, 6_600], [120, 0], 32_768, &[[9_900, 5_300], [8_720, 4_550]], [0, 110], &[[9_000, 4_600], [9_000, 3_000]]),
];

/// From the barn to the camp, last point the camp.
#[rustfmt::skip]
const RETREAT: [[i32; 2]; 20] = [
    [6_400, 3_000],
    [5_400, 1_400],
    [5_400, -1_800],
    [4_200, -1_800],
    [4_200, 2_400],
    [3_400, 2_400],
    [3_400, 2_000],
    [0, 2_000],
    [0, -2_800],
    [0, -6_200],
    [-3_600, -6_200],
    [-3_600, -7_000],
    [0, -7_000],
    // Along the quarry's south wall and in through its gateway (#1195).
    [-600, -7_650],
    [-2_000, -7_800],
    [-3_000, -8_200],
    [-3_700, -9_400],
    [-3_900, -10_800],
    [-3_000, -11_300],
    [-1_800, -11_300],
];

fn slot(row: &ApproachRow, index: u32) -> [i32; 2] {
    let step = i32::try_from(index).unwrap_or(0);
    [row.1[0] + row.2[0] * step, row.1[1] + row.2[1] * step]
}

/// The reserved raiders' content spawns at their staging slots.
pub(super) fn raider_spawns() -> Vec<CreatureSpawn> {
    staged_raiders(&APPROACHES)
}

/// The raiders every Redbrand raid site (Millbrook, Ena's granary) reserves at its staging
/// slots, one approach row each (#1231).
pub(super) fn staged_raiders(approaches: &[ApproachRow]) -> Vec<CreatureSpawn> {
    approaches
        .iter()
        .flat_map(|row| {
            (0..SLOTS).map(move |index| CreatureSpawn {
                id: CreatureId::new(row.0 + index),
                template: REDBRAND_BANDIT,
                position: slot(row, index),
                facing: row.3,
                wander_radius: super::units::WANDER_RADIUS_UNITS,
                levels: Some(RAIDER_LEVELS),
            })
        })
        .collect()
}

/// Each approach row as the site's raid approach: its reserved raiders, route, spread and exit.
pub(super) fn raid_approaches(approaches: &[ApproachRow]) -> Vec<RaidApproach> {
    approaches
        .iter()
        .map(|row| RaidApproach {
            raiders: (0..SLOTS)
                .map(|index| CreatureId::new(row.0 + index))
                .collect(),
            route: row.4.to_vec(),
            spread: row.5,
            exit: row.6.to_vec(),
        })
        .collect()
}

/// Millbrook Farm's barn as the raid target.
#[must_use]
pub fn millbrook_barn() -> RaidSite {
    RaidSite {
        name: "Millbrook Farm".to_owned(),
        objective: ids::BARN,
        footprint: [[7_400, 3_600], [8_600, 5_200]],
        approaches: raid_approaches(&APPROACHES),
        retreat: RETREAT.to_vec(),
        camp_spread: [100, 0],
        aid: aid_tasks(),
        tracks: TRACKS,
        lookout: NpcId::new(ALARM_GUARDS[0]),
        braces: BRACES.to_vec(),
        // The farmfolk who hold the barn's doors in a defence (#1019).
        civilians: super::millbrook_defence::civilians(),
        // Farmer Osric Mill starts its defence (#1019).
        steward: Some(super::quests::OSRIC_MILL),
        night_only: false,
    }
}

/// On a forewarned evening (#532, Atlas 5.1.61) the scouting party's tracks lie on the Rim Trail,
/// on the north approach between its staging line and the farmyard.
const TRACKS: [i32; 2] = [6_250, 1_750];

/// Once the east gate guard, the lookout, is warned, helpers can brace the barn's west and east
/// walls, where the raiders strike (#532, Atlas 5.1.59).
const BRACES: [[i32; 2]; 2] = [[7_250, 4_300], [8_750, 4_700]];

/// The gate guards who answer the farm's alarm (#531): the east gate's, on the Millbrook Road, and
/// the south gate's.
const ALARM_GUARDS: [u32; 2] = [9, 7];

/// What a lost raid leaves (#531, Atlas 5.1.50–5.1.51), in the order it settles on its own: a
/// breach in the barn's north wall, one in its west wall, the east gate guard, a breach in the east
/// wall, and the south gate guard last. Until they recover, both guards lie injured west of
/// Millbrook's farmhouse instead of standing at their gates.
fn aid_tasks() -> Vec<AidTask> {
    let [east, south] = ALARM_GUARDS.map(NpcId::new);
    vec![
        AidTask {
            kind: AidKind::MendBreach,
            at: [8_000, 3_450],
        },
        AidTask {
            kind: AidKind::MendBreach,
            at: [7_250, 4_800],
        },
        AidTask {
            kind: AidKind::TendGuard(east),
            at: [5_700, 4_500],
        },
        AidTask {
            kind: AidKind::MendBreach,
            at: [8_750, 4_000],
        },
        AidTask {
            kind: AidKind::TendGuard(south),
            at: [5_700, 4_800],
        },
    ]
}
