//! What a striking limb touches: one line of the limb against the capsules of a body.
//!
//! A cut samples its limb's line several times a tick ([`crate::SWEEP_STEPS`]); the host tests
//! each sample against the capsules of every unit near enough, its own choice of which. The
//! capsules are plain, so any unit's will do, whatever skeleton it stands on.

use crate::figure::{Capsule, Line, V, add, dot, length, scaled, sub};

/// Where two segments come closest.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gap {
    pub distance: f32,
    /// The point of the first segment nearest the second.
    pub on_first: V,
    /// The point of the second segment nearest the first.
    pub on_second: V,
}

/// Below this squared length a segment is a point.
const POINT: f32 = 1e-9;

/// The closest points of the segments `first` and `second`.
#[must_use]
pub fn segment_gap(first: Line, second: Line) -> Gap {
    let (d1, d2, r) = (
        sub(first[1], first[0]),
        sub(second[1], second[0]),
        sub(first[0], second[0]),
    );
    let (aa, ee, f) = (dot(d1, d1), dot(d2, d2), dot(d2, r));
    // `s` runs along the first segment, `t` along the second, each from 0 to 1.
    let (s, t);
    if aa <= POINT && ee <= POINT {
        (s, t) = (0.0, 0.0);
    } else if aa <= POINT {
        (s, t) = (0.0, (f / ee).clamp(0.0, 1.0));
    } else {
        let c = dot(d1, r);
        if ee <= POINT {
            (s, t) = ((-c / aa).clamp(0.0, 1.0), 0.0);
        } else {
            let b = dot(d1, d2);
            let denominator = aa * ee - b * b;
            let on_lines = if denominator > POINT {
                ((b * f - c * ee) / denominator).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let across = (b * on_lines + f) / ee;
            // Past an end of the second segment, the nearest point of the first is the one
            // nearest that end.
            (s, t) = if across < 0.0 {
                ((-c / aa).clamp(0.0, 1.0), 0.0)
            } else if across > 1.0 {
                (((b - c) / aa).clamp(0.0, 1.0), 1.0)
            } else {
                (on_lines, across)
            };
        }
    }
    let on_first = add(first[0], scaled(d1, s));
    let on_second = add(second[0], scaled(d2, t));
    Gap {
        distance: length(sub(on_first, on_second)),
        on_first,
        on_second,
    }
}

/// A limb's line touching a body.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Touch {
    /// Which of the capsules was touched.
    pub capsule: usize,
    /// The point on that capsule's surface nearest the line.
    pub point: V,
}

/// The first of `capsules` that `line`, `thick` to each side, reaches into.
#[must_use]
pub fn touch(line: Line, capsules: &[Capsule], thick: f32) -> Option<Touch> {
    capsules.iter().enumerate().find_map(|(index, capsule)| {
        let gap = segment_gap(line, [capsule.a, capsule.b]);
        (gap.distance <= capsule.r + thick).then(|| {
            let out = sub(gap.on_first, gap.on_second);
            let far = length(out);
            // A line through the capsule's own axis has no side to surface on.
            let point = if far * far > 1e-8 {
                add(gap.on_second, scaled(out, capsule.r / far))
            } else {
                gap.on_second
            };
            Touch {
                capsule: index,
                point,
            }
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crossing_segments_touch_and_parallel_ones_keep_their_gap() {
        let gap = segment_gap(
            [[-1.0, 0.0, 0.0], [1.0, 0.0, 0.0]],
            [[0.0, -1.0, 0.0], [0.0, 1.0, 0.0]],
        );
        assert!(gap.distance < 1e-5);
        let gap = segment_gap(
            [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0]],
            [[0.0, 2.0, 0.0], [1.0, 2.0, 0.0]],
        );
        assert!((gap.distance - 2.0).abs() < 1e-5);
        let gap = segment_gap(
            [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0]],
            [[3.0, 0.0, 0.0], [4.0, 0.0, 0.0]],
        );
        assert!((gap.distance - 2.0).abs() < 1e-5);
        assert_eq!(gap.on_second, [3.0, 0.0, 0.0]);
        assert_eq!(gap.on_first, [1.0, 0.0, 0.0]);
    }

    #[test]
    fn a_line_touches_the_first_capsule_within_its_thickness_on_its_surface() {
        let upright = |x: f32| Capsule {
            a: [x, 0.0, 0.0],
            b: [x, 2.0, 0.0],
            r: 0.25,
        };
        let capsules = [upright(5.0), upright(1.0), upright(1.2)];
        let line = [[0.0, 1.0, -1.0], [0.0, 1.0, 1.0]];
        assert_eq!(touch(line, &capsules, 0.1), None, "0.75 m short");
        let touched = touch(line, &capsules, 0.8).expect("within the thickness");
        assert_eq!(touched.capsule, 1);
        assert!((touched.point[0] - 0.75).abs() < 1e-5, "{touched:?}");
        assert!((touched.point[1] - 1.0).abs() < 1e-5);
    }
}
