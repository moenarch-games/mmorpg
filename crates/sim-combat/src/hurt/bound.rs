//! Whole-body bounds (#1653, Atlas 5.2.i1653): one cheap shape per body that encloses every
//! volume it can be placed with, so an attack rules a body out before placing its volumes.
//!
//! - **The shape.** A vertical cylinder about the body's feet: an XZ radius from its axis and a
//!   height span. Every volume turns with the facing about that axis, so the cylinder needs no
//!   turning, and the attacks' own reach, arc, band, ball and flight tests compare against it
//!   with one distance each.
//! - **Baked from the tables.** [`plan_bound`] takes, per [`BodyPlan`], the furthest any end of
//!   any volume of any of its poses, tracks and loops reaches, in thousandths of the height like
//!   the volumes, once per process. A blend of two keys lies between them, so it stays inside.
//!   [`HurtBound::of_plan`] scales it to a body's height and stands it on its feet.
//! - **Conservative.** A bound may pass a body no volume of which an attack reaches; it never
//!   rules out one that it reaches. The detailed tests stay the only ones that decide a hit.

use std::sync::LazyLock;

use sim_foundation::physics::Vec3i;
use sim_foundation::trig;
use strum::VariantArray;

use super::{
    BodyPlan, Gait, Heading, HurtLoop, HurtPose, HurtTrack, HurtVolume, LoopMotion, PlacedHurt,
    gait_track, hurt_volumes, loop_track, track_keys,
};
use crate::melee::{StrikeVariant, WeaponFamily};
use crate::reaction::HitReaction;

/// The ability codes whose casts the hurt tracks may measure: the generator (`mmorpg-client`'s
/// `hurt_volumes`) measures every class cast of these.
pub const CAST_TRACK_IDS: std::ops::RangeInclusive<u32> = 1..=255;

/// Units every bound widens by for the integer rounding of scaling, blending and turning.
pub const ROUNDING_UNITS: i32 = 4;

/// One plan's bound in thousandths of its height: how far from its feet's vertical axis any
/// volume's surface reaches, and the lowest and highest it reaches above its feet.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PlanBound {
    pub reach: i32,
    pub span: [i32; 2],
}

impl PlanBound {
    const EMPTY: Self = Self {
        reach: 0,
        span: [0, 0],
    };

    /// Widened to enclose `volumes`, and each pressed toward the feet as a body held low is
    /// ([`PlacedHurt::held_below`]): its ends between where they were and the feet.
    fn enclose(&mut self, volumes: &[HurtVolume]) {
        for volume in volumes {
            let radius = i32::from(volume.radius).max(1);
            for [x, y, z] in volume.ends {
                let (x, y, z) = (i32::from(x), i32::from(y), i32::from(z));
                // Both a few thousand at most: the length fits i32.
                #[allow(clippy::cast_possible_truncation)]
                let across = trig::xz_length(x, z) as i32 + 1;
                self.reach = self.reach.max(across + radius);
                self.span = [
                    self.span[0].min(y.min(0) - radius),
                    self.span[1].max(y.max(0) + radius),
                ];
            }
        }
    }
}

/// Every volume list `plan` may be placed from: its poses, its creature attack and hit reaction
/// tracks (#1672), a beast's walk and run (#1692) and, for the humanoid, its strikes, roll,
/// jump, landing, casts and loops.
fn each_list(plan: BodyPlan, mut each: impl FnMut(&'static [HurtVolume])) {
    each_named_list(plan, |_, _, volumes| each(volumes));
}

/// What [`each_named_list`] hands each list to: what the list is a key of, the key's index and
/// the list.
type EachNamed<'a> = dyn FnMut(&dyn std::fmt::Debug, usize, &'static [HurtVolume]) + 'a;

/// [`each_list`] with what each list is a key of (a track, pose, gait or loop) and its key's
/// index (0 for a pose), for a check to name (#1718).
pub(super) fn each_named_list(
    plan: BodyPlan,
    mut each: impl FnMut(&dyn std::fmt::Debug, usize, &'static [HurtVolume]),
) {
    fn track(track: HurtTrack, each: &mut EachNamed<'_>) {
        for (index, &key) in track_keys(track).iter().enumerate() {
            each(&track, index, key);
        }
    }
    for heavy in [false, true] {
        track(HurtTrack::Bite(plan, heavy), &mut each);
    }
    for &reaction in HitReaction::VARIANTS {
        track(HurtTrack::Reaction(plan, reaction), &mut each);
    }
    if plan == BodyPlan::Humanoid {
        for track_of in [HurtTrack::Roll, HurtTrack::Jump, HurtTrack::Land] {
            track(track_of, &mut each);
        }
        for family in WeaponFamily::ALL {
            for variant in StrikeVariant::ALL {
                track(HurtTrack::Strike(family, variant), &mut each);
            }
            for id in CAST_TRACK_IDS {
                track(HurtTrack::Cast(id, family), &mut each);
            }
        }
    }
    for pose in HurtPose::ALL {
        each(&pose, 0, hurt_volumes(plan, pose));
    }
    for gait in Gait::ALL {
        if let Some(measured) = gait_track(plan, gait) {
            for (index, &key) in measured.keys.iter().enumerate() {
                each(&gait, index, key);
            }
        }
    }
    if plan != BodyPlan::Humanoid {
        return;
    }
    let mut motions = vec![LoopMotion::Idle];
    for heading in Heading::ALL {
        motions.extend([LoopMotion::Walk(heading), LoopMotion::Run(heading)]);
    }
    for motion in motions {
        for family in WeaponFamily::ALL {
            for drawn in [false, true] {
                let of = HurtLoop {
                    motion,
                    family,
                    drawn,
                };
                if let Some(measured) = loop_track(of) {
                    for (index, &key) in measured.keys.iter().enumerate() {
                        each(&of, index, key);
                    }
                }
            }
        }
    }
}

static PLAN_BOUNDS: LazyLock<Vec<PlanBound>> = LazyLock::new(|| {
    BodyPlan::VARIANTS
        .iter()
        .map(|&plan| {
            let mut bound = PlanBound::EMPTY;
            each_list(plan, |volumes| bound.enclose(volumes));
            bound
        })
        .collect()
});

/// The bound of every body of `plan` in thousandths of its height (#1653).
#[must_use]
pub fn plan_bound(plan: BodyPlan) -> PlanBound {
    PLAN_BOUNDS
        .get(plan as usize)
        .copied()
        .unwrap_or(PlanBound::EMPTY)
}

/// A placed body's bound (#1653): a vertical cylinder of `radius` about the XZ `axis`, from
/// `span[0]` up to `span[1]`, that every volume of the body lies inside.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HurtBound {
    pub axis: [i32; 2],
    pub radius: i32,
    pub span: [i32; 2],
}

/// `value` thousandths of `height`, rounded outward.
fn of_height(value: i32, height: i32) -> i32 {
    let scaled = i64::from(value) * i64::from(height);
    let whole = scaled.div_euclid(1_000) + i64::from(scaled.rem_euclid(1_000) != 0);
    i32::try_from(whole).unwrap_or(if value < 0 {
        i32::MIN / 2
    } else {
        i32::MAX / 2
    })
}

impl HurtBound {
    /// A `plan` body standing on `feet`, `height` units tall, in any pose and facing.
    #[must_use]
    pub fn of_plan(plan: BodyPlan, feet: Vec3i, height: i32) -> Self {
        let bound = plan_bound(plan);
        let height = height.max(0);
        Self {
            axis: [feet.x, feet.z],
            radius: of_height(bound.reach, height) + ROUNDING_UNITS,
            span: [
                feet.y + of_height(bound.span[0], height) - ROUNDING_UNITS,
                feet.y + of_height(bound.span[1], height) + ROUNDING_UNITS,
            ],
        }
    }

    /// The capsule [`PlacedHurt::from_box`] makes of the box `centre ± half`.
    #[must_use]
    pub fn of_box(centre: [i32; 3], half: [i32; 3]) -> Self {
        // The capsule runs along the longest axis and is as thick as the larger other half
        // extent, so it may stand out of the box across its thinnest axis.
        let long = (0..3)
            .max_by_key(|&axis| (half[axis], 3 - axis))
            .unwrap_or(1);
        let radius = (0..3)
            .filter(|&axis| axis != long)
            .map(|axis| half[axis])
            .max()
            .unwrap_or(0)
            .max(1);
        let mut extent = [radius; 3];
        extent[long] = half[long].max(radius);
        // Both far inside i32.
        #[allow(clippy::cast_possible_truncation)]
        let across = trig::xz_length(extent[0], extent[2]) as i32 + 1;
        Self {
            axis: [centre[0], centre[2]],
            radius: across + ROUNDING_UNITS,
            span: [
                centre[1] - extent[1] - ROUNDING_UNITS,
                centre[1] + extent[1] + ROUNDING_UNITS,
            ],
        }
    }

    /// Whether every volume of `body` lies inside the bound: the property the bound keeps, for
    /// tests and debug builds.
    #[must_use]
    pub fn encloses(&self, body: &PlacedHurt) -> bool {
        body.volumes().all(|volume| {
            let radius = i64::from(volume.capsule.radius);
            volume.capsule.ends.iter().all(|end| {
                let across = self.xz_distance_squared([end[0], end[2]]).isqrt();
                across + radius <= i64::from(self.radius)
                    && i64::from(end[1]) - radius >= i64::from(self.span[0])
                    && i64::from(end[1]) + radius <= i64::from(self.span[1])
            })
        })
    }

    /// The squared XZ distance from `point` to the axis.
    #[must_use]
    pub fn xz_distance_squared(&self, point: [i32; 2]) -> i64 {
        let [dx, dz] = [0, 1].map(|axis| i64::from(point[axis]) - i64::from(self.axis[axis]));
        dx * dx + dz * dz
    }

    /// Whether the heights `low..=high` overlap the span.
    #[must_use]
    pub const fn overlaps_heights(&self, low: i32, high: i32) -> bool {
        low <= self.span[1] && high >= self.span[0]
    }

    /// Whether a ball at `centre` of `radius` may touch a volume
    /// ([`PlacedHurt::touches_ball`]).
    #[must_use]
    pub fn may_touch_ball(&self, centre: [i32; 3], radius: i32) -> bool {
        let reach = i64::from(self.radius) + i64::from(radius.max(0));
        self.xz_distance_squared([centre[0], centre[2]]) <= reach * reach
            && self.overlaps_heights(
                centre[1].saturating_sub(radius),
                centre[1].saturating_add(radius),
            )
    }

    /// Whether an area of `radius` about `centre` (XZ) may reach a volume
    /// ([`PlacedHurt::xz_distance_squared`]).
    #[must_use]
    pub fn may_reach_xz(&self, centre: [i32; 2], radius: i32) -> bool {
        let reach = i64::from(self.radius) + i64::from(radius.max(0));
        self.xz_distance_squared(centre) <= reach * reach
    }

    /// Whether a point within `radius` of the flight `from`–`to` may meet a volume
    /// ([`PlacedHurt::flight_entry`]).
    #[must_use]
    pub fn may_meet_flight(&self, from: [i32; 3], to: [i32; 3], radius: i32) -> bool {
        let low = from[1].min(to[1]).saturating_sub(radius);
        let high = from[1].max(to[1]).saturating_add(radius);
        if !self.overlaps_heights(low, high) {
            return false;
        }
        let p = [i64::from(self.axis[0]), 0, i64::from(self.axis[1])];
        let [a, b] = [from, to].map(|[x, _, z]| [i64::from(x), 0, i64::from(z)]);
        let reach = i64::from(self.radius) + i64::from(radius.max(0));
        super::point_segment_squared(p, a, b) <= reach * reach
    }

    /// Whether a swing from `origin` toward `facing` may cover a volume
    /// ([`PlacedHurt::in_swing`]): a point within `reach` (XZ), within `half_width` of the
    /// facing and, with a `band`, overlapping it above the origin.
    #[must_use]
    pub fn may_be_in_swing(
        &self,
        origin: [i32; 3],
        facing: u16,
        reach: i32,
        half_width: u16,
        band: Option<[i32; 2]>,
    ) -> bool {
        if let Some([low, high]) = band
            && !self.overlaps_heights(
                origin[1].saturating_add(low),
                origin[1].saturating_add(high),
            )
        {
            return false;
        }
        let offset = [0, 1].map(|axis| i64::from(self.axis[axis]) - i64::from(origin[axis * 2]));
        let distance = (offset[0] * offset[0] + offset[1] * offset[1]).isqrt();
        if distance > i64::from(reach.max(0)) + i64::from(self.radius) {
            return false;
        }
        self.may_be_in_arc(offset, facing, half_width)
    }

    /// Whether a point within the bound's radius of the axis at `offset` from a swing's origin
    /// may bear within `half_width` of `facing` ([`crate::swing::within_arc`]): the axis does, or
    /// the arc's edges pass within that radius, widened by how far outside an edge the integer
    /// bearing test may still take a point in.
    fn may_be_in_arc(&self, offset: [i64; 2], facing: u16, half_width: u16) -> bool {
        // A quarter turn or more either side: every bearing the arc leaves out is behind.
        if half_width >= 16_384 {
            return true;
        }
        let [dx, dz] = offset;
        if let (Ok(x), Ok(z)) = (i32::try_from(dx), i32::try_from(dz))
            && crate::swing::within_arc([x, z], facing, half_width)
        {
            return true;
        }
        let (sin, cos) = (
            i64::from(trig::sin(half_width)),
            i64::from(trig::cos(half_width)),
        );
        if sin <= 0 {
            return true;
        }
        // Flooring a length takes in a point up to the cotangent outside an edge.
        let slack = (cos + sin - 1) / sin + i64::from(ROUNDING_UNITS);
        let reach = i64::from(self.radius) + slack;
        let one = i64::from(trig::TRIG_ONE);
        [
            facing.wrapping_add(half_width),
            facing.wrapping_sub(half_width),
        ]
        .into_iter()
        .any(|edge| {
            let (ex, ez) = trig::direction(edge);
            let (ex, ez) = (i64::from(ex), i64::from(ez));
            let along = dx * ex + dz * ez;
            if along <= 0 {
                return dx * dx + dz * dz <= reach * reach;
            }
            let across = (dx * ez - dz * ex).abs();
            across <= reach * one
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hurt::{PoseBlend, place};

    /// Every list `plan` may be placed from, once each.
    fn lists(plan: BodyPlan) -> Vec<&'static [HurtVolume]> {
        let mut found: Vec<&'static [HurtVolume]> = Vec::new();
        each_list(plan, |volumes| {
            if !found.iter().any(|known| std::ptr::eq(*known, volumes)) {
                found.push(volumes);
            }
        });
        found
    }

    #[test]
    fn every_placed_body_lies_inside_its_plans_bound() {
        let heights = [18, 90, 180, 251, 420];
        let facings = [0_u16, 5_000, 16_384, 30_001, 47_000, 65_535];
        let feet = Vec3i::new(-1_234, 77, 5_678);
        for &plan in BodyPlan::VARIANTS {
            let lists = lists(plan);
            assert!(!lists.is_empty(), "{plan:?} has volumes");
            for (index, &from) in lists.iter().enumerate() {
                // Each list blended toward itself and toward a few others of the same count.
                let toward = lists
                    .iter()
                    .skip(index)
                    .filter(|to| to.len() == from.len())
                    .take(3);
                for &to in toward {
                    for permille in [0, 333, 500, 1_000] {
                        let pose = PoseBlend { from, to, permille };
                        for height in heights {
                            let bound = HurtBound::of_plan(plan, feet, height);
                            for facing in facings {
                                let body = place(pose, feet, facing, height);
                                assert!(
                                    bound.encloses(&body),
                                    "{plan:?} {height} {facing} {permille}: {bound:?}"
                                );
                                let held = body.held_below(feet.y, feet.y + height / 3);
                                assert!(bound.encloses(&held), "{plan:?} held low");
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_box_lies_inside_its_bound() {
        for half in [
            [40, 45, 40],
            [10, 200, 30],
            [300, 20, 50],
            [5, 5, 90],
            [1, 1, 1],
        ] {
            let centre = [100, -40, 900];
            let body = PlacedHurt::from_box(centre, half);
            let bound = HurtBound::of_box(centre, half);
            assert!(bound.encloses(&body), "{half:?}: {bound:?} {body:?}");
        }
    }

    #[test]
    fn the_bound_reaches_out_with_a_humanoids_limbs() {
        let bound = plan_bound(BodyPlan::Humanoid);
        let stand = hurt_volumes(BodyPlan::Humanoid, HurtPose::Stand);
        let mut standing = PlanBound::EMPTY;
        standing.enclose(stand);
        assert!(bound.reach > standing.reach, "{bound:?} {standing:?}");
        // Well inside the zone's broad reach for a player-sized body.
        assert!(of_height(bound.reach, 180) < 200, "{bound:?}");
    }

    /// A ball, flight or swing the bound rules out never touches the placed body, over a grid of
    /// placements around the body, including its outstretched limbs' edge.
    #[test]
    fn what_the_bound_rules_out_never_touches_the_body() {
        let feet = Vec3i::new(0, 0, 0);
        let plan = BodyPlan::Humanoid;
        let height = 180;
        let bound = HurtBound::of_plan(plan, feet, height);
        let keys = track_keys(HurtTrack::Strike(
            WeaponFamily::TwoHanded,
            StrikeVariant::Finisher,
        ));
        let mut ruled_out = 0;
        let mut touched = 0;
        for (index, &key) in keys.iter().enumerate().step_by(4) {
            let facing = u16::try_from(index * 7_919 % 65_536).unwrap_or(0);
            let body = place(PoseBlend::of(key), feet, facing, height);
            let mut work = crate::hurt::HurtWork::default();
            for x in (-320..=320).step_by(16) {
                for z in (-320..=320).step_by(16) {
                    for y in [-60, 0, 90, 180, 260] {
                        let centre = [x, y, z];
                        let ball = body.touches_ball(centre, 20, &mut work);
                        if !bound.may_touch_ball(centre, 20) {
                            ruled_out += 1;
                            assert!(!ball, "ball {centre:?}");
                        }
                        touched += usize::from(ball);
                        let to = [x + 37, y + 11, z - 53];
                        let flight = body.flight_entry(centre, to, 8, &mut work).is_some();
                        if !bound.may_meet_flight(centre, to, 8) {
                            assert!(!flight, "flight {centre:?}");
                        }
                        let facing =
                            u16::try_from((x * 31 + z * 17).rem_euclid(65_536)).unwrap_or(0);
                        for half_width in [1_000_u16, 5_461, 12_000, 20_000] {
                            for band in [None, Some([20, 150])] {
                                let swing =
                                    body.in_swing(centre, facing, 120, half_width, band, &mut work);
                                if !bound.may_be_in_swing(centre, facing, 120, half_width, band) {
                                    assert!(!swing, "swing {centre:?} {half_width} {band:?}");
                                }
                            }
                        }
                        let area = body.xz_distance_squared([x, z], &mut work) <= 60 * 60;
                        if !bound.may_reach_xz([x, z], 60) {
                            assert!(!area, "area {centre:?}");
                        }
                    }
                }
            }
        }
        assert!(ruled_out > 0 && touched > 0, "{ruled_out} {touched}");
    }
}
