//! Greyhaven's colour grade (#1705, render plan phase 1; art direction #1306, "emerald and
//! amber"): Bevy's `ColorGrading` terms as render-engine (`Viewport::set_color_grading`) and
//! three-lighting (`Lighting.colorGrading`) apply them in the tone-mapping pass, blended over
//! the day and darker and warmer under the Wolfrun ruins' canopy. Renderer-neutral numbers; each
//! client maps them field for field. Presentation only.

/// One section's terms (Bevy `ColorGradingSection`): saturation, contrast, then the ASC CDL
/// `(i × gain + lift)^(1 / gamma)`.
#[derive(Clone, Copy, Debug, PartialEq, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Section {
    pub saturation: f32,
    pub contrast: f32,
    pub gamma: f32,
    pub gain: f32,
    pub lift: f32,
}

impl Section {
    pub const IDENTITY: Self = Self {
        saturation: 1.,
        contrast: 1.,
        gamma: 1.,
        gain: 1.,
        lift: 0.,
    };

    fn lerp(&self, other: &Self, t: f32) -> Self {
        let l = |a: f32, b: f32| a + (b - a) * t;
        Self {
            saturation: l(self.saturation, other.saturation),
            contrast: l(self.contrast, other.contrast),
            gamma: l(self.gamma, other.gamma),
            gain: l(self.gain, other.gain),
            lift: l(self.lift, other.lift),
        }
    }

    fn to_array(self) -> [f32; 5] {
        [
            self.saturation,
            self.contrast,
            self.gamma,
            self.gain,
            self.lift,
        ]
    }
}

impl Default for Section {
    fn default() -> Self {
        Self::IDENTITY
    }
}

/// The whole frame's grade (Bevy `ColorGrading`, its default midtones range).
#[derive(Clone, Copy, Debug, PartialEq, serde::Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct Grade {
    /// Exposure offset in stops.
    pub exposure: f32,
    /// White balance: positive warms.
    pub temperature: f32,
    /// White balance: negative towards green.
    pub tint: f32,
    /// Saturation after tone mapping.
    pub post_saturation: f32,
    pub shadows: Section,
    pub midtones: Section,
    pub highlights: Section,
}

impl Default for Grade {
    fn default() -> Self {
        Self::IDENTITY
    }
}

/// How many floats [`Grade::to_array`] packs: four globals, then three sections of five.
pub const PACKED: usize = 19;

impl Grade {
    pub const IDENTITY: Self = Self {
        exposure: 0.,
        temperature: 0.,
        tint: 0.,
        post_saturation: 1.,
        shadows: Section::IDENTITY,
        midtones: Section::IDENTITY,
        highlights: Section::IDENTITY,
    };

    /// Every term blended from `self` (t = 0) to `other` (t = 1).
    #[must_use]
    pub fn lerp(&self, other: &Self, t: f32) -> Self {
        let l = |a: f32, b: f32| a + (b - a) * t;
        Self {
            exposure: l(self.exposure, other.exposure),
            temperature: l(self.temperature, other.temperature),
            tint: l(self.tint, other.tint),
            post_saturation: l(self.post_saturation, other.post_saturation),
            shadows: self.shadows.lerp(&other.shadows, t),
            midtones: self.midtones.lerp(&other.midtones, t),
            highlights: self.highlights.lerp(&other.highlights, t),
        }
    }

    /// Exposure, temperature, tint, post saturation, then the shadows', midtones' and
    /// highlights' saturation, contrast, gamma, gain and lift: the browser's layout.
    #[must_use]
    pub fn to_array(&self) -> [f32; PACKED] {
        let mut out = [0.; PACKED];
        out[..4].copy_from_slice(&[
            self.exposure,
            self.temperature,
            self.tint,
            self.post_saturation,
        ]);
        for (i, section) in [self.shadows, self.midtones, self.highlights]
            .into_iter()
            .enumerate()
        {
            out[4 + 5 * i..9 + 5 * i].copy_from_slice(&section.to_array());
        }
        out
    }
}

/// Day: the emerald half. A touch of green in the white balance, richer greens in the
/// midtones, lifted and slightly saturated shadows, soft highlights (render-engine's
/// `color_grading_emerald_amber` oracle, without its warmth or exposure).
pub const DAY: Grade = Grade {
    exposure: 0.,
    temperature: 0.004,
    tint: -0.008,
    post_saturation: 1.06,
    shadows: Section {
        saturation: 1.1,
        lift: 0.008,
        gamma: 1.04,
        ..Section::IDENTITY
    },
    midtones: Section {
        contrast: 1.06,
        saturation: 1.05,
        ..Section::IDENTITY
    },
    highlights: Section {
        saturation: 0.92,
        gain: 1.03,
        ..Section::IDENTITY
    },
};

/// Golden hour: the amber half. Warm white balance, warmer highlights' gain, the greens kept.
pub const GOLDEN: Grade = Grade {
    exposure: 0.,
    temperature: 0.02,
    tint: -0.004,
    post_saturation: 1.08,
    shadows: Section {
        saturation: 1.05,
        lift: 0.01,
        gamma: 1.03,
        ..Section::IDENTITY
    },
    midtones: Section {
        contrast: 1.06,
        ..Section::IDENTITY
    },
    highlights: Section {
        saturation: 0.9,
        gain: 1.03,
        ..Section::IDENTITY
    },
};

/// Night: cool, quieter colour, the shadows kept deep.
pub const NIGHT: Grade = Grade {
    exposure: 0.,
    temperature: -0.02,
    tint: 0.,
    post_saturation: 0.85,
    shadows: Section {
        lift: 0.004,
        ..Section::IDENTITY
    },
    midtones: Section::IDENTITY,
    highlights: Section::IDENTITY,
};

/// `outdoors` under the Wolfrun ruins' canopy with `daylight` (0 to 1) of the sun up: by day a
/// third of a stop darker, deeper and richer shadows and a little more midtone contrast, and
/// always warmer, over whatever the hour's grade is, so the precinct keeps the day's emerald and
/// the evening's amber. From dusk the woods are dark enough: only the warmth stays.
#[must_use]
pub fn forest_interior(outdoors: &Grade, daylight: f32) -> Grade {
    let day = daylight.clamp(0., 1.);
    Grade {
        exposure: outdoors.exposure - 0.3 * day,
        temperature: outdoors.temperature + 0.012,
        tint: outdoors.tint - 0.003,
        post_saturation: outdoors.post_saturation,
        shadows: Section {
            saturation: outdoors.shadows.saturation * (1. + 0.06 * day),
            gamma: outdoors.shadows.gamma * (1. - 0.08 * day),
            lift: outdoors.shadows.lift * (1. - day),
            ..outdoors.shadows
        },
        midtones: Section {
            contrast: outdoors.midtones.contrast * (1. + 0.04 * day),
            ..outdoors.midtones
        },
        highlights: outdoors.highlights,
    }
}

/// The Wolfrun ruins' precinct (#1693) in metres, x and z, and the radii where its interior
/// grade is whole and gone.
const RUINS: [f64; 2] = [-92., 48.];
const RUINS_RADII: [f64; 2] = [16., 36.];

/// How far a camera at `x`, `z` (metres) looks from inside a forest interior: 1 in the Wolfrun
/// ruins' precinct, fading to 0 over its woods. The camera's eye, unlike the Outpost's grade
/// ([`crate::lighting::outpost_weight`]): the view is what lies under the canopy, and the 20 m
/// fade keeps an orbit round the character from moving it noticeably.
#[must_use]
pub fn forest_weight(x: f64, z: f64) -> f32 {
    let distance = (x - RUINS[0]).hypot(z - RUINS[1]);
    let t = ((RUINS_RADII[1] - distance) / (RUINS_RADII[1] - RUINS_RADII[0])).clamp(0., 1.);
    (t * t * (3. - 2. * t)) as f32
}

/// Greyhaven's grade with the sun at `elevation` degrees, `forest` of the way into a forest
/// interior ([`forest_weight`]) and `interior` of the way into a cave or building, where the
/// grade fades out (their own exposure is the cave adaptation's).
#[must_use]
pub fn greyhaven(elevation: f32, forest: f32, interior: f32) -> Grade {
    graded(&GREYHAVEN, elevation, forest, interior)
}

/// A look's grade at three hours of the day, blended by the sun's height as Greyhaven's is.
#[derive(Clone, Copy, Debug, PartialEq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hours {
    pub day: Grade,
    pub golden: Grade,
    pub night: Grade,
}

/// Greyhaven's shipped hours: emerald, amber, cool.
pub const GREYHAVEN: Hours = Hours {
    day: DAY,
    golden: GOLDEN,
    night: NIGHT,
};

/// [`greyhaven`] over another look's `hours` (#1722, `crate::look`): the same blend by the
/// sun's height, the same canopy and the same fade indoors.
#[must_use]
pub fn graded(hours: &Hours, elevation: f32, forest: f32, interior: f32) -> Grade {
    let smooth = |edge0: f32, edge1: f32, x: f32| {
        let t = ((x - edge0) / (edge1 - edge0)).clamp(0., 1.);
        t * t * (3. - 2. * t)
    };
    let golden = 1. - smooth(4., 30., elevation);
    // Dusk keeps the amber; night's cool grade comes with the deepening twilight.
    let night = 1. - smooth(-12., -3., elevation);
    let outdoors = hours
        .day
        .lerp(&hours.golden, golden)
        .lerp(&hours.night, night);
    // The canopy's warmth by day; by night the ruins grade as the woods do.
    let forest = forest.clamp(0., 1.) * (1. - night);
    outdoors
        .lerp(
            &forest_interior(&outdoors, smooth(0., 12., elevation)),
            forest,
        )
        .lerp(&Grade::IDENTITY, interior.clamp(0., 1.))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_grade_is_emerald_by_day_amber_at_golden_hour_and_cool_at_night() {
        let noon = greyhaven(60., 0., 0.);
        let golden = greyhaven(3., 0., 0.);
        let night = greyhaven(-20., 0., 0.);
        assert_eq!(noon, DAY);
        assert!(noon.tint < 0., "emerald: towards green");
        assert!(golden.temperature > noon.temperature, "amber: warmer");
        assert!((night.post_saturation - NIGHT.post_saturation).abs() < 1e-6);
        assert!(night.temperature < 0.);
    }

    #[test]
    fn the_ruins_grade_warmer_and_darker_and_fades_over_the_woods() {
        assert_eq!(forest_weight(-92., 48.), 1.);
        assert_eq!(forest_weight(-92., 48. + 40.), 0.);
        let between = forest_weight(-92., 48. + 26.);
        assert!(between > 0. && between < 1.);
        let woods = greyhaven(40., 0., 0.);
        let ruins = greyhaven(40., 1., 0.);
        assert!(ruins.exposure < woods.exposure);
        assert!(ruins.temperature > woods.temperature);
    }

    #[test]
    fn caves_and_buildings_draw_ungraded() {
        let inside = greyhaven(60., 1., 1.).to_array();
        for (graded, identity) in inside.iter().zip(Grade::IDENTITY.to_array()) {
            assert!((graded - identity).abs() < 1e-6);
        }
    }

    #[test]
    fn the_packed_layout_is_globals_then_sections() {
        let packed = DAY.to_array();
        assert_eq!(packed[2], DAY.tint);
        assert_eq!(packed[4], DAY.shadows.saturation);
        assert_eq!(packed[9 + 1], DAY.midtones.contrast);
        assert_eq!(packed[PACKED - 1], DAY.highlights.lift);
    }
}
