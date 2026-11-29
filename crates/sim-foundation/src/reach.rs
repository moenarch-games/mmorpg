//! Horizontal distances and reach tests every interaction shares (#1253).
//!
//! Positions are integer units. Each test widens before subtracting, so it is exact for every
//! `i32` position, including recovered extreme ones.

use crate::trig;

/// The squared XZ distance from `a` to `b`, saturating at `i64::MAX` (only offsets beyond
/// about 2^31 on both axes reach it). Steering and nearest-unit searches compare it.
#[must_use]
pub const fn xz_distance_squared(a: [i32; 2], b: [i32; 2]) -> i64 {
    let dx = b[0] as i64 - a[0] as i64;
    let dz = b[1] as i64 - a[1] as i64;
    dx.saturating_mul(dx).saturating_add(dz.saturating_mul(dz))
}

/// The floor of the XZ distance between `a` and `b` in units, saturating at `i64::MAX`: the
/// rounded metric routes, carts, crossings, supply patrols, escorts and flocks measure with.
#[must_use]
pub const fn xz_distance(a: [i32; 2], b: [i32; 2]) -> i64 {
    let (dx, dz) = (b[0] as i64 - a[0] as i64, b[1] as i64 - a[1] as i64);
    if dx >= i32::MIN as i64
        && dx <= i32::MAX as i64
        && dz >= i32::MIN as i64
        && dz <= i32::MAX as i64
    {
        let length = trig::xz_length(dx as i32, dz as i32);
        if length <= i64::MAX as u64 {
            return length as i64;
        }
    }
    i64::MAX
}

/// Whether `b` lies within `radius` units of `a` horizontally (the boundary counts), exactly.
#[must_use]
pub const fn within_xz(a: [i32; 2], b: [i32; 2], radius: i32) -> bool {
    let dx = b[0] as i128 - a[0] as i128;
    let dz = b[1] as i128 - a[1] as i128;
    let radius = radius as i128;
    dx * dx + dz * dz <= radius * radius
}

/// Whether `b` lies within `radius` units of `a` in all three axes (the boundary counts),
/// exactly: corpses are looted, skinned and spent from this sphere.
#[must_use]
pub const fn within_sphere(a: [i32; 3], b: [i32; 3], radius: i32) -> bool {
    let dx = b[0] as i128 - a[0] as i128;
    let dy = b[1] as i128 - a[1] as i128;
    let dz = b[2] as i128 - a[2] as i128;
    let radius = radius as i128;
    dx * dx + dy * dy + dz * dz <= radius * radius
}

/// Whether feet at `feet` stand in the reach cylinder around `at`: within `radius` units
/// horizontally and within `height` units vertically (both boundaries count). Interaction
/// spots, caches, loads and mechanisms are reached this way.
#[must_use]
pub const fn within_cylinder(at: [i32; 3], radius: i32, height: i32, feet: [i32; 3]) -> bool {
    let rise = feet[1] as i64 - at[1] as i64;
    within_xz([at[0], at[2]], [feet[0], feet[2]], radius) && rise.abs() <= height as i64
}

/// The squared XZ distance from `point` to the segment `a`–`b`, rounded down to whole units²
/// (#1281): water currents, the brook's banks and scenery's lanes measure the same way. A
/// zero-length segment measures to its point.
///
/// Offsets below 2³⁰ units on each axis, which every world position is, measure in 64-bit
/// arithmetic and give the same value exactly (#855): WebAssembly has no 128-bit multiply, so
/// the scenery's road and relief tests spent most of their time in emulated `i128` products.
#[must_use]
pub const fn segment_distance_squared(point: [i32; 2], a: [i32; 2], b: [i32; 2]) -> u128 {
    const NARROW: i64 = 1 << 30;
    let (dx, dz) = (b[0] as i64 - a[0] as i64, b[1] as i64 - a[1] as i64);
    let (px, pz) = (point[0] as i64 - a[0] as i64, point[1] as i64 - a[1] as i64);
    if dx.abs() < NARROW && dz.abs() < NARROW && px.abs() < NARROW && pz.abs() < NARROW {
        narrow_segment_distance_squared([px, pz], [dx, dz])
    } else {
        wide_segment_distance_squared(point, a, b)
    }
}

/// [`segment_distance_squared`] for an offset and direction each below 2³⁰ units per axis:
/// every square, dot and cross product stays below 2⁶³, and the one product that may not, the
/// squared cross, widens only when it leaves 64 bits.
const fn narrow_segment_distance_squared(offset: [i64; 2], direction: [i64; 2]) -> u128 {
    let ([px, pz], [dx, dz]) = (offset, direction);
    let length = dx * dx + dz * dz;
    let along = px * dx + pz * dz;
    if along <= 0 {
        return (px * px + pz * pz) as u128;
    }
    if along >= length {
        return ((px - dx) * (px - dx) + (pz - dz) * (pz - dz)) as u128;
    }
    let cross = (px * dz - pz * dx).unsigned_abs();
    let length = length as u64;
    if cross <= u32::MAX as u64 {
        (cross * cross / length) as u128
    } else {
        cross as u128 * cross as u128 / length as u128
    }
}

/// [`segment_distance_squared`] in 128-bit arithmetic, for offsets too far apart for 64 bits.
const fn wide_segment_distance_squared(point: [i32; 2], a: [i32; 2], b: [i32; 2]) -> u128 {
    let (dx, dz) = (b[0] as i128 - a[0] as i128, b[1] as i128 - a[1] as i128);
    let (px, pz) = (
        point[0] as i128 - a[0] as i128,
        point[1] as i128 - a[1] as i128,
    );
    let length = dx * dx + dz * dz;
    let along = px * dx + pz * dz;
    let squared = if along <= 0 {
        px * px + pz * pz
    } else if along >= length {
        (px - dx) * (px - dx) + (pz - dz) * (pz - dz)
    } else {
        let cross = px * dz - pz * dx;
        cross * cross / length
    };
    squared.unsigned_abs()
}

/// The least [`segment_distance_squared`] from `point` to the polyline `points`, or `None`
/// without a segment.
///
/// A segment whose bounding box is no nearer than the best so far is skipped (#855): the box is
/// never farther than the segment, so the least value is the same.
#[must_use]
pub fn polyline_distance_squared(point: [i32; 2], points: &[[i32; 2]]) -> Option<u128> {
    let mut best: Option<u128> = None;
    for segment in points.windows(2) {
        let (a, b) = (segment[0], segment[1]);
        if best.is_some_and(|best| box_distance_squared(point, a, b) >= best) {
            continue;
        }
        let squared = segment_distance_squared(point, a, b);
        best = Some(best.map_or(squared, |best| best.min(squared)));
    }
    best
}

/// The squared XZ distance from `point` to the bounding box of `a`–`b`, zero inside it or where
/// an offset is too large to square in 64 bits: never more than [`segment_distance_squared`].
const fn box_distance_squared(point: [i32; 2], a: [i32; 2], b: [i32; 2]) -> u128 {
    const NARROW: u64 = 1 << 31;
    let (x, z) = (
        axis_gap(point[0], a[0], b[0]),
        axis_gap(point[1], a[1], b[1]),
    );
    if x >= NARROW || z >= NARROW {
        return 0;
    }
    (x * x + z * z) as u128
}

/// How far `value` lies outside the span between `a` and `b`, zero within it.
const fn axis_gap(value: i32, a: i32, b: i32) -> u64 {
    let (low, high) = if a < b { (a, b) } else { (b, a) };
    if value < low {
        (low as i64 - value as i64) as u64
    } else if value > high {
        (value as i64 - high as i64) as u64
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extreme_positions_neither_overflow_nor_wrap() {
        let (low, high) = ([i32::MIN, i32::MIN], [i32::MAX, i32::MAX]);
        assert_eq!(xz_distance_squared(low, high), i64::MAX);
        assert_eq!(xz_distance(low, high), i64::MAX);
        assert!(!within_xz(low, high, i32::MAX));
        assert!(!within_cylinder(
            [i32::MIN, 0, 0],
            100,
            100,
            [i32::MAX, 0, 0]
        ));
    }

    #[test]
    fn boundaries_count_as_within() {
        assert!(within_xz([0, 0], [300, 400], 500));
        assert!(!within_xz([0, 0], [300, 401], 500));
        assert_eq!(xz_distance([0, 0], [300, 400]), 500);
        assert_eq!(xz_distance_squared([10, 10], [13, 14]), 25);
        assert!(within_cylinder([0, 50, 0], 500, 200, [300, 250, 400]));
        assert!(!within_cylinder([0, 50, 0], 500, 200, [300, 251, 400]));
        assert!(within_cylinder([0, 50, 0], 500, 200, [0, -150, 0]));
    }
}

#[cfg(test)]
mod segment_tests {
    use super::*;
    use crate::rng::splitmix64;

    /// The 64-bit path measures exactly what the 128-bit one does (#855), near and far from
    /// the segment, beyond its ends, on zero-length segments and at the narrow path's edge.
    #[test]
    fn narrow_segments_measure_like_wide_ones() {
        let mut state = 0x855_u64;
        let mut next = |span: i64| {
            state = splitmix64(state);
            (state % (2 * span as u64 + 1)) as i64 - span
        };
        for span in [10, 1_000, 100_000, 10_000_000, (1 << 29) - 1] {
            for _ in 0..20_000 {
                let [x, z, ax, az, bx, bz] = [(); 6].map(|()| i32::try_from(next(span)).unwrap());
                let (point, a) = ([x, z], [ax, az]);
                let b = if next(4) == 0 { a } else { [bx, bz] };
                assert_eq!(
                    segment_distance_squared(point, a, b),
                    wide_segment_distance_squared(point, a, b),
                    "{point:?} to {a:?}–{b:?}"
                );
            }
        }
        let polyline: Vec<[i32; 2]> = (0..40)
            .map(|_| [0; 2].map(|_| i32::try_from(next(50_000)).unwrap()))
            .collect();
        for _ in 0..5_000 {
            let point = [0; 2].map(|_| i32::try_from(next(80_000)).unwrap());
            let every = polyline
                .windows(2)
                .map(|segment| wide_segment_distance_squared(point, segment[0], segment[1]))
                .min();
            assert_eq!(polyline_distance_squared(point, &polyline), every);
        }
        assert_eq!(polyline_distance_squared([0, 0], &[[5, 5]]), None);
        let edge = (1 << 30) - 1;
        for (point, a, b) in [
            ([edge, edge], [0, 0], [-edge, edge]),
            ([edge, -edge], [0, 0], [edge, edge]),
            ([0, edge], [0, 0], [edge, 0]),
            (
                [i32::MAX, i32::MAX],
                [i32::MIN, i32::MIN],
                [i32::MIN, i32::MAX],
            ),
        ] {
            assert_eq!(
                segment_distance_squared(point, a, b),
                wide_segment_distance_squared(point, a, b)
            );
        }
    }
}
