//! Stillwater's connected inflow, rim outlet and Greyhaven brook (#513): cascade, crossing and
//! low drainage culverts. Immutable content shared by physics and both presentations.
use mmorpg_core::{StaticCollider, WaterChannel, WaterVolume};

/// The brook's level: a terrain candidate's, else the adopted refinements' (#1598: Greyhaven
/// ground 4 lays it 0.55 m below the authored ground's carve), else the carve's own.
pub const SURFACE: i32 = match (
    super::candidate::BROOK_SURFACE,
    super::candidate::ADOPTED_BROOK_SURFACE,
) {
    (Some(surface), _) | (None, Some(surface)) => surface,
    (None, None) => GROUND_SURFACE,
};
/// The level the authored ground is carved to (`village_ground`): the brook's before the
/// refinements, which their offsets are measured from, whatever level they give the water.
const GROUND_SURFACE: i32 = -5;
/// The village water volume covers the broadest cut. The terrain sets the actual banks.
pub const HALF_WIDTH: i32 = 380;
const BANK_APRON: i32 = 270;

/// Upper water shares Stillwater's level and has an explicit direction through the lake.
pub const UPPER_SURFACE: i32 = super::lake::SURFACE;
pub const UPPER_HALF_WIDTH: i32 = 130;

/// Current speeds (units per second, #667), downstream along the authored points: the village
/// brook runs gently, the rim's inflow and outlet faster. Tuning, not approved numbers.
pub const CURRENT: i32 = 60;
pub const INFLOW_CURRENT: i32 = 90;
pub const OUTLET_CURRENT: i32 = 120;

/// Authored control points, shared by terrain, authoritative water and client scenery: the
/// accepted course, or a terrain candidate's (#1598).
pub fn village() -> &'static [[i32; 2]] {
    super::world_changes::brook_course().map_or_else(accepted_village, |course| &course.points)
}
/// The accepted course, which the authored ground is carved along ([`village_ground`]) whatever
/// course a candidate gives the water, and under whose end the sink's rock stands.
pub fn accepted_village() -> &'static [[i32; 2]] {
    &super::landscape::data().watercourses.village
}
/// The waterline half width and centre depth at each of [`village`]'s points.
fn village_bed() -> &'static [[i32; 2]] {
    super::world_changes::brook_course().map_or_else(
        || super::landscape::data().village_bed.as_slice(),
        |course| &course.bed,
    )
}
/// Where the accepted course runs ([`village_profile`]'s reach): a candidate's course is
/// looked up within its own points' bounds.
const ACCEPTED_REACH: ([i32; 2], [i32; 2]) = ([-4900, 1300], [1050, 9500]);
pub fn inflow() -> &'static [[i32; 2]] {
    &super::landscape::data().watercourses.inflow
}
pub fn outlet() -> &'static [[i32; 2]] {
    &super::landscape::data().watercourses.outlet
}

/// The timber crossing's deck and approaches, and its rails: bodies of the authored fort bundle,
/// which draws the crossing (`content/greyhaven/fort-bodies.json`, #683).
pub const BRIDGE: u32 = 680;
pub const RAILS: [u32; 2] = [681, 682];
/// The south palisade's culvert, drawn as its stones ([`placements`]).
pub const CULVERT_POST: u32 = 683;
pub const CULVERT_TOP: u32 = 684;
/// The rock the brook sinks under: the end of the watercourse for the player, drawn as the
/// limestone over the sink.
pub const SINK_ROCK: u32 = 690;

#[must_use]
pub fn channel() -> WaterChannel {
    WaterChannel {
        points: village().to_vec(),
        half_width: HALF_WIDTH,
        current: CURRENT,
    }
}

#[must_use]
pub fn waters() -> [WaterVolume; 3] {
    let volume = |name: &str, points: &[[i32; 2]], width, surface, current| WaterVolume {
        name: name.to_owned(),
        centre: points[0],
        radii: [width, width],
        surface,
        air_pockets: vec![],
        channel: Some(WaterChannel {
            points: points.to_vec(),
            half_width: width,
            current,
        }),
    };
    [
        volume("Greyhaven Brook", village(), HALF_WIDTH, SURFACE, CURRENT),
        volume(
            "Stillwater Inflow",
            inflow(),
            UPPER_HALF_WIDTH,
            UPPER_SURFACE,
            INFLOW_CURRENT,
        ),
        volume(
            "Stillwater Outlet",
            outlet(),
            UPPER_HALF_WIDTH,
            UPPER_SURFACE,
            OUTLET_CURRENT,
        ),
    ]
}

/// The mill race's half width (#1598, candidate 4): its accepted bed's broadest cut.
const MILL_RACE_HALF_WIDTH: i32 = 250;

/// A terrain candidate's mill race (#1598, candidate 4): the brook from the rim's cascade to the
/// western mill's wheel at its own level, beside the brook that falls at the wheel. None in an
/// ordinary build.
#[must_use]
pub fn mill_race() -> Option<WaterVolume> {
    let race = super::world_changes::brook_course()?.mill_race.as_ref()?;
    Some(WaterVolume {
        name: "Greyhaven Mill Race".to_owned(),
        centre: race.points[0],
        radii: [MILL_RACE_HALF_WIDTH; 2],
        surface: race.surface,
        air_pockets: vec![],
        channel: Some(WaterChannel {
            points: race.points.clone(),
            half_width: MILL_RACE_HALF_WIDTH,
            current: CURRENT,
        }),
    })
}

/// Centimetres to the closest authored centreline, using the same segment metric as water.
fn distance(points: &[[i32; 2]], x: i32, z: i32) -> i32 {
    let squared =
        mmorpg_core::reach::polyline_distance_squared([x, z], points).unwrap_or(i128::MAX as u128);
    mmorpg_core::trig::isqrt_wide(squared).min(i32::MAX as u128) as i32
}

/// Clear scenery relief and trunk placement from the authored water banks too.
#[must_use]
pub fn wet_ground(x: i32, z: i32) -> bool {
    village_profile(village(), village_bed(), x, z).is_some_and(|(distance, width, _)| {
        let legacy_bank = (-4800..=900).contains(&x)
            && (1400..=9400).contains(&z)
            && !((-1600..=1600).contains(&x) && (1200..=2800).contains(&z));
        distance
            < if legacy_bank {
                (width + BANK_APRON).max(550)
            } else {
                width + BANK_APRON
            }
    }) || super::world_changes::brook_course()
        .and_then(|course| course.mill_race.as_ref())
        .and_then(|race| village_profile(&race.points, &race.bed, x, z))
        .is_some_and(|(distance, width, _)| distance < width + BANK_APRON)
        || upper_distance(x, z) < 650
        || super::lake::near_shore(x, z, 250)
        || under_sink(x, z)
}

/// The ground under the rock the brook sinks beneath, which stays level and free of scatter.
fn under_sink(x: i32, z: i32) -> bool {
    (-1540..=-220).contains(&x) && (8060..=8750).contains(&z)
}

fn upper_distance(x: i32, z: i32) -> i32 {
    if !(-14900..=-4100).contains(&x) || !(-10200..=3100).contains(&z) {
        return i32::MAX;
    }
    distance(inflow(), x, z).min(distance(outlet(), x, z))
}

/// Carve a connected upper river into the rim, leaving the deep lake basin untouched.
#[must_use]
pub fn upper_ground(x: i32, z: i32, base: i32) -> i32 {
    let d = upper_distance(x, z);
    if d >= 650 {
        return base;
    }
    let bed = UPPER_SURFACE - 90;
    let weight = i64::from(650 - d);
    let cut = bed + i32::try_from(i64::from(base - bed).max(0) * (650 - weight) / 650).unwrap_or(0);
    base.min(cut)
}

/// Distance, waterline half-width and centre depth at the closest point on the lower course
/// `points`, whose bed is `bed`. The authored widths and depths interpolate along the same
/// segments as the current.
fn village_profile(
    points: &[[i32; 2]],
    bed: &[[i32; 2]],
    x: i32,
    z: i32,
) -> Option<(i32, i32, i32)> {
    let (min, max) = if std::ptr::eq(points, accepted_village()) {
        ACCEPTED_REACH
    } else {
        let reach = |pick: fn(i32, i32) -> i32, from: i32| {
            [0, 1].map(|axis| points.iter().map(|p| p[axis]).fold(from, pick))
        };
        let [min, max] = [reach(i32::min, i32::MAX), reach(i32::max, i32::MIN)];
        (min.map(|v| v - 700), max.map(|v| v + 700))
    };
    if !(min[0]..=max[0]).contains(&x) || !(min[1]..=max[1]).contains(&z) {
        return None;
    }
    let (index, squared) = points
        .windows(2)
        .enumerate()
        .map(|(i, p)| {
            (
                i,
                mmorpg_core::reach::segment_distance_squared([x, z], p[0], p[1]),
            )
        })
        .min_by_key(|&(_, squared)| squared)?;
    let [ax, az] = points[index];
    let [bx, bz] = points[index + 1];
    let (dx, dz) = (bx - ax, bz - az);
    let length = dx * dx + dz * dz;
    let along = ((x - ax) * dx + (z - az) * dz).clamp(0, length);
    let [width, depth] = std::array::from_fn(|axis| {
        let a = bed[index][axis];
        let b = bed[index + 1][axis];
        a + (b - a) * along / length
    });
    Some((squared.isqrt() as i32, width, depth))
}

/// Cut the village river into the authoritative terrain. The curved bed rises to gravel at
/// its edges; a short apron connects it to the original ground. Retain the protected spawn
/// lattice and interpolation neighbours, and the original grades at the mill, culvert and sink.
#[must_use]
pub(super) fn village_ground(x: i32, z: i32, base: i32) -> i32 {
    if base >= 100 || ((-1600..=1600).contains(&x) && (1200..=2800).contains(&z)) {
        return base;
    }
    let Some((distance, width, depth)) = village_profile(
        accepted_village(),
        &super::landscape::data().village_bed,
        x,
        z,
    ) else {
        return base;
    };
    if (4800..=5200).contains(&z) || z >= 8000 || x <= -2800 {
        return base - 35 * (550 - distance).max(0) / 550;
    }
    // The approach timbers end at z=36 m. Keep their south landing dry.
    if (-400..=0).contains(&x) && z == 3600 {
        return base.max(GROUND_SURFACE + 16);
    }
    // At the Millbrook sluice the existing stone stop spans a narrow run, with its
    // control on the east bank. Shape the two rows that meet underneath it.
    if (6000..=6400).contains(&z) {
        match x {
            -800 => return base.min(GROUND_SURFACE - 22),
            -1200 | -400 => return base.max(GROUND_SURFACE + 47),
            _ => {}
        }
    }
    if distance <= width {
        let depth = depth * (width * width - distance * distance) / (width * width);
        return base.min(GROUND_SURFACE - depth);
    }
    let apron = (width + BANK_APRON - distance).max(0);
    // At grid samples just outside a narrow reach the bank stays at least ankle-dry. A
    // submerged adjoining sample then meets it before the physical channel's outer limit.
    let bank = base.max(GROUND_SURFACE + 10);
    base + (bank - base) * apron / BANK_APRON
}

/// The crossing's, culvert's and sink's placements: where they stand, which scenery levels and
/// keeps clear. Each collides as its art draws it (#683, `content/greyhaven/authoring/collision.py`):
/// the crossing as the fort bundle's deck, approaches and rails, the culvert as the stones drawn
/// at its boxes, the sink rock as its limestone.
#[must_use]
pub fn placements() -> Vec<StaticCollider> {
    vec![
        StaticCollider {
            id: BRIDGE,
            position: [0, 6, 3200],
            half_extents: [150, 6, 200],
        },
        StaticCollider {
            id: RAILS[0],
            position: [-180, 65, 3200],
            half_extents: [15, 55, 230],
        },
        StaticCollider {
            id: RAILS[1],
            position: [180, 65, 3200],
            half_extents: [15, 55, 230],
        },
        // The south palisade's small water opening: at most 1.1 m clear over the bed,
        // so it drains without becoming another player-sized gate.
        StaticCollider {
            id: CULVERT_POST,
            position: [-325, 150, 5000],
            half_extents: [25, 150, 30],
        },
        StaticCollider {
            id: CULVERT_TOP,
            position: [-500, 188, 5000],
            half_extents: [150, 112, 30],
        },
        StaticCollider {
            id: SINK_ROCK,
            position: [-880, 225, 8405],
            half_extents: [600, 225, 285],
        },
    ]
}
