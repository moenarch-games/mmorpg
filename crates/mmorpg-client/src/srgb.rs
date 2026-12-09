//! sRGB transfer functions, and their 8-bit forms by table (#1803). A texel loop that called
//! `powf` per channel (a ground layer's mean colour, a painted head) costs seconds in WebAssembly,
//! whose `powf` is software: the tables give the very same values without it.

use std::sync::LazyLock;

/// An sRGB channel (0..=1) in linear light.
pub(crate) fn decode(c: f32) -> f32 {
    if c <= 0.040_45 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// A linear channel as sRGB: [`decode`] inverted.
pub(crate) fn encode(c: f32) -> f32 {
    if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1. / 2.4) - 0.055
    }
}

/// [`decode`] of an 8-bit channel (`byte / 255`).
pub(crate) fn decode_byte(byte: u8) -> f32 {
    static TABLE: LazyLock<[f32; 256]> =
        LazyLock::new(|| std::array::from_fn(|byte| decode(byte as f32 / 255.)));
    TABLE[usize::from(byte)]
}

/// [`encode`] of a non-negative linear channel as an 8-bit one, clamped at 1 and rounded:
/// `(encode(c).min(1.) * 255.).round()`, found among the 255 linear values where that byte
/// steps up instead of by `powf`.
pub(crate) fn encode_byte(c: f32) -> u8 {
    static STEPS: LazyLock<[f32; 255]> =
        LazyLock::new(|| std::array::from_fn(|k| first_reaching(k as u8 + 1)));
    // At most 255 by the table's length.
    #[allow(clippy::cast_possible_truncation)]
    let byte = STEPS.partition_point(|&step| step <= c) as u8;
    byte
}

/// `(encode(c).min(1.) * 255.).round()`, the byte [`encode_byte`] stands for.
fn rounded(c: f32) -> u8 {
    // In 0..=255 by the clamp.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let byte = (encode(c.max(0.)).min(1.) * 255.).round() as u8;
    byte
}

/// The least non-negative `f32` whose [`rounded`] byte is at least `byte`, by bisection over the
/// ordered bit patterns of non-negative floats ([`encode`] rises with its argument).
fn first_reaching(byte: u8) -> f32 {
    let (mut low, mut high) = (0_u32, 2_f32.to_bits());
    while low < high {
        let middle = low + (high - low) / 2;
        if rounded(f32::from_bits(middle)) >= byte {
            high = middle;
        } else {
            low = middle + 1;
        }
    }
    f32::from_bits(low)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_byte_table_is_decode() {
        for byte in 0..=u8::MAX {
            assert_eq!(
                decode_byte(byte).to_bits(),
                decode(f32::from(byte) / 255.).to_bits()
            );
        }
    }

    #[test]
    fn encode_byte_rounds_as_encode_does() {
        // Either side of every step, and a sweep of the floats up to past 1.
        for byte in 1..=u8::MAX {
            let step = first_reaching(byte);
            let below = f32::from_bits(step.to_bits() - 1);
            assert_eq!(encode_byte(step), rounded(step), "at {step}");
            assert_eq!(encode_byte(below), rounded(below), "below {step}");
        }
        let mut bits = 0_u32;
        while f32::from_bits(bits) < 1.5 {
            let c = f32::from_bits(bits);
            assert_eq!(encode_byte(c), rounded(c), "at {c}");
            bits += 4_093;
        }
        assert_eq!(encode_byte(f32::INFINITY), 255);
    }
}
