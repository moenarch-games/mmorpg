//! Greyhaven's rare enemies (#1388, owner decisions 2026-12-01: hybrid territorial and wandering
//! rares, rewarded with distinctive equipment and a journal entry). Names and places are
//! provisional (Atlas 5.1.i1388).
//!
//! - **Ironback**, the territorial rare: a great scarred boar in a rock hollow on Southwood's
//!   western side, among the Southwood Stones and some 200 m off the Southwood Trail. Gouged
//!   earth and scattered bones mark the way in. A level 5 elite with the boar's bites, it rears
//!   and stamps the ground around it (Stomp's telegraphed ring), so a player steps out of reach
//!   or takes the blow.
//! - **The Redbrand Deserter**, the wandering rare: a former Redbrand enforcer who keeps to three
//!   abandoned camps beside the Westwood Track between Southwood and the Westmere Road. He rests
//!   a while at each camp, then walks the track to the next, round and round on the zone's clock
//!   ([`crate::RoamRoute`]): where he is follows from the time of day, never from who is looking.
//!   Cold fire rings, a dropped bedroll's rags and a torn red band mark each camp, so the
//!   track's signs tell a player he passes here. A level 5 elite with a heavy blade, he smashes
//!   down the arc before him (Overhead Smash), so a player steps aside.
//!
//! Both drop their named piece every time and return after the rares' long wait
//! (`respawn_ms` in `content/greyhaven/creatures.json`). The camps' and the hollow's signs are world dressing
//! (`content/greyhaven/dressing/rares.json`, no colliders). Spawn IDs 3300–3319 are the rares'.

use crate::content::CreatureSpawn;
use crate::{CreatureId, RareEncounter, RareHabit, RoamRoute, RoamStop};

use super::units::templates::{IRONBACK, REDBRAND_DESERTER};

/// The rares' creature spawn IDs.
pub const SPAWN_IDS: std::ops::RangeInclusive<u32> = 3_300..=3_319;
/// Ironback's spawn and its rare ID.
pub const IRONBACK_SPAWN: CreatureId = CreatureId::new(3_300);
pub const IRONBACK_RARE: u32 = 1;
/// The Deserter's spawn and its rare ID.
pub const DESERTER_SPAWN: CreatureId = CreatureId::new(3_301);
pub const DESERTER_RARE: u32 = 2;

/// Ironback's hollow, feet XZ in units.
pub const IRONBACK_HOLLOW: [i32; 2] = [-70_000, 66_000];
/// Ironback roots about within 5 m of its hollow.
const IRONBACK_WANDER: i32 = 500;

/// The Deserter's three camps beside the Westwood Track, north to south, feet XZ in units.
pub const DESERTER_CAMPS: [[i32; 2]; 3] = [[-46_700, 56_000], [-52_300, 44_800], [-52_500, 31_000]];
/// The Westwood Track's bends between them, in units.
const TRACK: [[i32; 2]; 2] = [[-48_000, 50_000], [-53_000, 38_000]];
/// He lingers 4 min at a camp and paces within 2 m of it.
const CAMP_TICKS: u32 = crate::long_ticks_from_ms(240_000);
const DESERTER_WANDER: i32 = 200;
/// Route points on the way lie at most this far apart (30 m), inside the creature routing span.
const LEG_UNITS: i64 = 3_000;

/// Yaw 0 faces +Z (south), 16 384 east, 32 768 north and 49 152 west.
const NORTH_EAST: u16 = 24_576;
const SOUTH: u16 = 0;

/// The rares' creature spawns: Ironback in its hollow, the Deserter at his first camp.
pub(super) fn spawns() -> Vec<CreatureSpawn> {
    vec![
        CreatureSpawn {
            id: IRONBACK_SPAWN,
            template: IRONBACK,
            position: IRONBACK_HOLLOW,
            facing: NORTH_EAST,
            wander_radius: IRONBACK_WANDER,
            levels: Some([5, 5]),
        },
        CreatureSpawn {
            id: DESERTER_SPAWN,
            template: REDBRAND_DESERTER,
            position: DESERTER_CAMPS[0],
            facing: SOUTH,
            wander_radius: DESERTER_WANDER,
            levels: Some([5, 5]),
        },
    ]
}

/// The ticks a walk of `units` takes at a creature's walk, with half again to spare.
fn walk_ticks(units: i64) -> u32 {
    let speed = i64::from(crate::CREATURE_WALK_SPEED_SUBUNITS_PER_TICK);
    let subunits = units * i64::from(crate::physics::SUBUNITS_PER_UNIT);
    let speed = speed.max(1);
    let ticks = (subunits * 3 / 2 + speed - 1) / speed;
    u32::try_from(ticks.max(1)).unwrap_or(u32::MAX)
}

/// Points strictly between `from` and `to`, at most [`LEG_UNITS`] apart.
fn between(from: [i32; 2], to: [i32; 2]) -> Vec<[i32; 2]> {
    let (dx, dz) = (i64::from(to[0] - from[0]), i64::from(to[1] - from[1]));
    let legs = ((crate::reach::xz_distance(from, to) + LEG_UNITS - 1) / LEG_UNITS).max(1);
    (1..legs)
        .map(|leg| {
            [
                from[0] + i32::try_from(dx * leg / legs).unwrap_or(0),
                from[1] + i32::try_from(dz * leg / legs).unwrap_or(0),
            ]
        })
        .collect()
}

/// The Deserter's round: he lingers at each camp, then walks the track to the next, and from the
/// last camp back up the track to the first. A point on the way is his home for as long as the
/// walk to it takes.
#[must_use]
pub fn deserter_route() -> RoamRoute {
    let [north, middle, south] = DESERTER_CAMPS;
    let [upper, lower] = TRACK;
    let legs: [&[[i32; 2]]; 3] = [
        &[north, upper, middle],
        &[middle, lower, south],
        &[south, lower, upper, north],
    ];
    let mut stops = Vec::new();
    for path in legs {
        stops.push(RoamStop {
            at: path[0],
            ticks: CAMP_TICKS,
        });
        let mut points = Vec::new();
        for pair in path.windows(2) {
            points.extend(between(pair[0], pair[1]));
            points.push(pair[1]);
        }
        // The next camp opens the next leg.
        points.pop();
        let mut from = path[0];
        for at in points {
            stops.push(RoamStop {
                at,
                ticks: walk_ticks(crate::reach::xz_distance(from, at)),
            });
            from = at;
        }
    }
    RoamRoute { stops }
}

/// The rares and their journal texts.
#[must_use]
pub fn rares() -> Vec<RareEncounter> {
    vec![
        RareEncounter {
            id: IRONBACK_RARE,
            name: "Ironback".to_owned(),
            creature: IRONBACK_SPAWN,
            habit: RareHabit::Territorial,
            rumour: "Southwood's woodcutters will not go near the rocks on the wood's west side: \
                     the earth there is torn up and the bark scored a man's height up, by tusks."
                .to_owned(),
            entry: "Ironback, the great boar of the Southwood rocks. Its hide turned blades like \
                    iron, and every stamp of its forefeet shook the ground. It will not trouble \
                    the woodcutters for a while."
                .to_owned(),
        },
        RareEncounter {
            id: DESERTER_RARE,
            name: "Redbrand Deserter".to_owned(),
            creature: DESERTER_SPAWN,
            habit: RareHabit::Wandering(deserter_route()),
            rumour: "Travellers on the Westwood Track find cold fires and red rags in camps that \
                     no one admits to keeping. Some say a Redbrand enforcer walked away from the \
                     band and lives out there still."
                .to_owned(),
            entry: "The Redbrand Deserter, once an enforcer of the band, who left it for the \
                    camps of the Westwood Track. He fought as if he still had something to \
                    prove. His red cowl is faded now."
                .to_owned(),
        },
    ]
}
