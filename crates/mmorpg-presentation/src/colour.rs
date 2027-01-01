//! Packed `0xrrggbb` sRGB colours both clients draw (#1268): one owner for the channel maths,
//! so a world prop, a unit and the native fog shade and blend alike.

/// The colour's channels in `[0, 1]`.
#[must_use]
pub fn rgb(c: u32) -> [f32; 3] {
    [16, 8, 0].map(|shift| ((c >> shift) & 255) as f32 / 255.)
}

/// An sRGB channel (0..=1) in linear light.
#[must_use]
pub fn decode(c: f32) -> f32 {
    if c <= 0.040_45 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// A linear channel as sRGB: [`decode`] inverted.
#[must_use]
pub fn encode(c: f32) -> f32 {
    if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1. / 2.4) - 0.055
    }
}

/// Every channel scaled by `f`, rounded to the nearest step and kept in `[0, 255]`.
#[must_use]
pub fn shade(c: u32, f: f64) -> u32 {
    [16, 8, 0].into_iter().fold(0, |out, shift| {
        out | ((round(f64::from((c >> shift) & 255) * f).clamp(0., 255.) as u32) << shift)
    })
}

/// `x.round()`, halves away from zero, exactly, from `trunc` (#855): wasm has no instruction
/// for it, and its library call cost the browser's scene derivation ~40 ms. `x - x.trunc()` is
/// exact, as is the step to the next whole number below 2⁵³; larger values are whole already.
fn round(x: f64) -> f64 {
    let whole = x.trunc();
    let part = x - whole;
    if part >= 0.5 {
        whole + 1.
    } else if part <= -0.5 {
        whole - 1.
    } else {
        whole
    }
}

/// `a` blended towards `b` by `t`, clamped to `[0, 1]`, each channel rounded to the nearest
/// step: the browser's quantised palette interpolation.
#[must_use]
pub fn mix(a: u32, b: u32, t: f64) -> u32 {
    let t = t.clamp(0., 1.);
    [16, 8, 0].into_iter().fold(0, |out, shift| {
        let x = f64::from((a >> shift) & 255);
        let y = f64::from((b >> shift) & 255);
        out | ((round(x + (y - x) * t) as u32) << shift)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shading_rounds_and_saturates_and_mixing_clamps() {
        assert_eq!(rgb(0xff0080), [1., 0., 128. / 255.]);
        assert_eq!(shade(0x808080, 0.5), 0x404040);
        assert_eq!(shade(0x808080, 4.), 0xffffff);
        assert_eq!(shade(0x808080, -1.), 0);
        assert_eq!(mix(0x000000, 0xffffff, 0.5), 0x808080);
        assert_eq!(mix(0x102030, 0xffffff, 2.), 0xffffff);
        assert_eq!(mix(0x102030, 0xffffff, -1.), 0x102030);
    }

    #[test]
    fn rounding_matches_the_library() {
        let mut values = vec![
            0.,
            -0.,
            0.5,
            -0.5,
            1.5,
            -2.5,
            0.499_999_999_999_999_94,
            -0.499_999_999_999_999_94,
            4_503_599_627_370_495.5,
            9_007_199_254_740_993.,
            f64::MAX,
            f64::MIN_POSITIVE,
            f64::INFINITY,
            f64::NEG_INFINITY,
        ];
        values.extend((-4000..4000).map(|i| f64::from(i) * 0.125 + f64::from(i % 7) * 1e-9));
        values.extend((0..2000).map(|i| f64::from(i) * 0.317 * f64::from(i % 3 * 2 - 1)));
        for x in values {
            assert_eq!(round(x).to_bits(), x.round().to_bits(), "{x}");
        }
        assert!(round(f64::NAN).is_nan());
    }
}
