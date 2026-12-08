//! Graphics quality presets (#1383): low, medium and high, one table both clients read
//! (`content/settings/graphics-quality.json`; the browser imports the same file), and the first
//! suggestion for a device.
//!
//! A preset only tunes what is drawn, never what is simulated: shadow detail (render-engine's
//! and three-lighting's quality profiles, render-engine #202), the level-of-detail bias of the
//! placed scenery ([`crate::lod::Lods::update`]'s `bias`), world detail (the browser's grass
//! field, the ambient creatures and the lamps' light), the ambient particles (campfire smoke
//! and mist and the ambient life of [`crate::ambient_life`], never combat impacts), screen-space
//! ambient occlusion and emissive bloom (render-engine's, #1698; WebGL 2 has neither), the
//! foliage look and colour grade ([`crate::foliage`], [`crate::grading`], #1705), the
//! light shafts through the ground mist (#1713; WebGL 2 draws its glow without), the
//! render scale and texture filtering. Collision,
//! targeting, authoritative visibility and gameplay cues (climbing grips, gathering nodes,
//! impact effects) are the same at every preset.
//!
//! The `graphics.quality` setting is `auto` (this module's [`suggest`] for the device) or a
//! preset; `graphics.world_detail` and `graphics.render_scale` follow it unless the player
//! overrides them.
use serde::Deserialize;
use std::sync::LazyLock;

/// The shared table, also imported by the browser's settings.
pub const TABLE_JSON: &str = include_str!("../../../content/settings/graphics-quality.json");

/// One of the three presets, lowest first.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GraphicsQuality {
    Low,
    #[default]
    Medium,
    High,
}

impl GraphicsQuality {
    pub const ALL: [Self; 3] = [Self::Low, Self::Medium, Self::High];

    /// Its name in the settings catalog and the table: `low`, `medium` or `high`.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
        }
    }

    /// The preset named `name`.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|quality| quality.name() == name)
    }

    /// What this preset draws.
    #[must_use]
    pub fn preset(self) -> &'static QualityPreset {
        let table = &*TABLE;
        match self {
            Self::Low => &table.presets.low,
            Self::Medium => &table.presets.medium,
            Self::High => &table.presets.high,
        }
    }
}

/// What a preset draws.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct QualityPreset {
    /// The renderer's shadow profile (render-engine `QualityProfile`, three-lighting
    /// `resolveQuality`), by the same name.
    pub shadows: GraphicsQuality,
    /// The browser's `graphics.world_detail` when the player leaves it to the preset: the
    /// WebGL 2 grass field's view (the [`Self::grass`] of the preset of that name), ambient
    /// creatures and lamp light. Natively and on the WebGPU page `low` leaves out the ambient
    /// creatures.
    pub world_detail: GraphicsQuality,
    /// The grass field's view (#1760): render-engine's and three-lighting's `GrassView` of the
    /// same name, how far and how densely the blades grow; low the cheapest.
    pub grass: GraphicsQuality,
    /// Multiplies every level of detail's `minScreenSize` ([`crate::lod::Lods::update`]):
    /// above 1 the placed scenery switches to coarser levels nearer the camera.
    pub lod_bias: f64,
    /// Whether campfire smoke and mist and the ambient life ([`crate::ambient_life`]) are
    /// simulated. Combat impact particles always are.
    pub ambient_particles: bool,
    /// render-engine's screen-space ambient occlusion at this quality, or none (#1698): `Medium`
    /// on high and `Low` on medium since render-engine #287 stopped the rebuild stalls (#1705).
    /// About 2.1–2.5 ms at 1080p on an RTX 3060 Ti in the Wolfrun ruins, most of it the prepass,
    /// which its quality does not change.
    pub ambient_occlusion: Occlusion,
    /// render-engine's emissive bloom: lamps, campfires, fireflies and spells glow (#1698).
    pub bloom: bool,
    /// render-engine's light shafts through the ground mist's sun glow ([`crate::mist`],
    /// #1713): off, half or full resolution. WebGL 2 draws the glow without shafts.
    pub light_shafts: Shafts,
    /// Trees, bushes and the meadow's cards move in the day's wind ([`crate::foliage`], #1705),
    /// their shadows too.
    pub foliage_wind: bool,
    /// Trees' and bushes' leaves let the light through ([`crate::foliage::backlight`], #1705): backlit
    /// foliage glows instead of reading as dark cut-outs. High only: about 1.2–2 ms in the
    /// Wolfrun ruins.
    pub backlit_leaves: bool,
    /// Masked leaves and grass anti-alias their edges by alpha-to-coverage under the main
    /// pass's multisampling (#1705) instead of cutting out hard and shimmering.
    pub alpha_to_coverage: bool,
    /// Greyhaven's colour grade over the day ([`crate::grading`], #1705).
    pub color_grading: bool,
    /// The 3D scene's share of the output resolution per axis when the player leaves
    /// `graphics.render_scale` to the preset.
    pub render_scale: f64,
    /// Anisotropic filtering of the ground's textures (the browser's; render-engine's sampler
    /// is its own).
    pub texture_anisotropy: u8,
}

/// A preset's screen-space ambient occlusion: off, or render-engine's
/// `AmbientOcclusionQuality` of the same name.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Occlusion {
    #[default]
    Off,
    Low,
    Medium,
    High,
}

/// A preset's light shafts: off, or render-engine's `LightShafts` of the same name (marched at
/// half or full render resolution).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Shafts {
    #[default]
    Off,
    Half,
    Full,
}

/// The device's GPU as far as a suggestion needs it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GpuClass {
    Discrete,
    Integrated,
    /// A CPU rasteriser (SwiftShader, llvmpipe, lavapipe, Microsoft's basic renderer).
    Software,
    /// A masked or unrecognised renderer.
    Unknown,
}

/// Which client asks: the browser costs more per frame on the same GPU (#1381), so it is
/// suggested a lower preset.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Host {
    Native,
    Browser,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Presets {
    low: QualityPreset,
    medium: QualityPreset,
    high: QualityPreset,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Suggestions {
    discrete: GraphicsQuality,
    integrated: GraphicsQuality,
    software: GraphicsQuality,
    unknown: GraphicsQuality,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HostSuggestions {
    native: Suggestions,
    browser: Suggestions,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Table {
    presets: Presets,
    suggestions: HostSuggestions,
}

static TABLE: LazyLock<Table> = LazyLock::new(|| {
    serde_json::from_str(TABLE_JSON).expect("content/settings/graphics-quality.json is valid")
});

/// Renderer names (lower case) of CPU rasterisers.
const SOFTWARE: [&str; 6] = [
    "swiftshader",
    "llvmpipe",
    "lavapipe",
    "softpipe",
    "software",
    "basic render",
];
/// Renderer names of discrete GPUs, checked before [`INTEGRATED`]: an Arc A-series card names
/// Intel, a Radeon RX names Radeon.
const DISCRETE: [&str; 9] = [
    "nvidia",
    "geforce",
    "quadro",
    "radeon rx",
    "radeon pro",
    "radeon r9",
    "arc(tm) a",
    "arc a",
    "firepro",
];
/// Renderer names of integrated GPUs.
const INTEGRATED: [&str; 11] = [
    "intel",
    "apple",
    "mali",
    "adreno",
    "powervr",
    "radeon",
    "vega",
    "tegra",
    "videocore",
    "immortalis",
    "xclipse",
];

/// The GPU class a renderer name tells: the browser's `UNMASKED_RENDERER_WEBGL` (often
/// `ANGLE (vendor, device, driver)`) or a wgpu adapter's name.
#[must_use]
pub fn classify(renderer: &str) -> GpuClass {
    let name = renderer.to_ascii_lowercase();
    let any = |words: &[&str]| words.iter().any(|word| name.contains(word));
    if any(&SOFTWARE) {
        GpuClass::Software
    } else if any(&DISCRETE) {
        GpuClass::Discrete
    } else if any(&INTEGRATED) {
        GpuClass::Integrated
    } else {
        GpuClass::Unknown
    }
}

/// The preset first suggested for a `gpu` in `host`; the player may choose another.
#[must_use]
pub fn suggest(gpu: GpuClass, host: Host) -> GraphicsQuality {
    let table = &TABLE.suggestions;
    let host = match host {
        Host::Native => &table.native,
        Host::Browser => &table.browser,
    };
    match gpu {
        GpuClass::Discrete => host.discrete,
        GpuClass::Integrated => host.integrated,
        GpuClass::Software => host.software,
        GpuClass::Unknown => host.unknown,
    }
}

/// The preset the `graphics.quality` choice selects: `auto` (or an unknown value) is
/// `suggested`.
#[must_use]
pub fn chosen(choice: &str, suggested: GraphicsQuality) -> GraphicsQuality {
    GraphicsQuality::from_name(choice).unwrap_or(suggested)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_only_lower_detail_from_high_to_low() {
        let [low, medium, high] = GraphicsQuality::ALL.map(|q| *q.preset());
        for (quality, preset) in GraphicsQuality::ALL.into_iter().zip([low, medium, high]) {
            assert_eq!(preset.shadows, quality);
            assert_eq!(preset.world_detail, quality);
        }
        assert_eq!(high.lod_bias, 1.0, "high keeps the descriptors' own levels");
        assert!(low.lod_bias >= medium.lod_bias && medium.lod_bias >= high.lod_bias);
        assert!(low.render_scale <= medium.render_scale && medium.render_scale <= 1.0);
        assert!(low.render_scale >= 0.5);
        assert!(low.texture_anisotropy <= medium.texture_anisotropy);
        assert!(medium.texture_anisotropy <= high.texture_anisotropy);
        assert!(high.ambient_particles && !low.ambient_particles);
        assert_eq!(low.ambient_occlusion, Occlusion::Off);
        assert!(low.ambient_occlusion <= medium.ambient_occlusion);
        assert!(medium.ambient_occlusion <= high.ambient_occlusion);
        assert_eq!(
            [low, medium, high].map(|preset| preset.bloom),
            [false, true, true]
        );
        assert_eq!(
            [low, medium, high].map(|preset| preset.light_shafts),
            // Half resolution on high too (#1719): no visible change at the ruins, 0.5 ms less.
            [Shafts::Off, Shafts::Half, Shafts::Half]
        );
        for flag in [
            |p: &QualityPreset| p.foliage_wind,
            |p: &QualityPreset| p.alpha_to_coverage,
            |p: &QualityPreset| p.color_grading,
        ] {
            assert!(flag(&high) && flag(&medium), "high and medium draw phase 1");
            assert!(flag(&low) <= flag(&medium));
        }
        // Backlit leaves cost medium about 2 ms in the Wolfrun ruins' glade (#1705).
        assert_eq!(
            [low, medium, high].map(|preset| preset.backlit_leaves),
            [false, false, true]
        );
        assert_eq!(
            [low, medium, high].map(|preset| preset.ambient_occlusion),
            [Occlusion::Off, Occlusion::Low, Occlusion::Medium]
        );
        assert!(
            low.foliage_wind && low.color_grading,
            "cheap enough for low"
        );
    }

    #[test]
    fn renderer_names_classify_by_gpu() {
        for (name, class) in [
            (
                "ANGLE (NVIDIA, Vulkan 1.4.329 (NVIDIA NVIDIA GeForce RTX 3060 Ti (0x00002489)), NVIDIA)",
                GpuClass::Discrete,
            ),
            ("NVIDIA GeForce RTX 3060 Ti", GpuClass::Discrete),
            (
                "ANGLE (AMD, AMD Radeon RX 6700 XT Direct3D11 vs_5_0 ps_5_0, D3D11)",
                GpuClass::Discrete,
            ),
            (
                "ANGLE (AMD, AMD Radeon(TM) Graphics Direct3D11 vs_5_0 ps_5_0, D3D11)",
                GpuClass::Integrated,
            ),
            ("AMD Radeon 680M (radv)", GpuClass::Integrated),
            (
                "ANGLE (Intel, Intel(R) UHD Graphics 620 Direct3D11 vs_5_0 ps_5_0, D3D11)",
                GpuClass::Integrated,
            ),
            (
                "ANGLE (Intel, Intel(R) Arc(TM) A770 Graphics Direct3D11 vs_5_0 ps_5_0, D3D11)",
                GpuClass::Discrete,
            ),
            ("Apple M2", GpuClass::Integrated),
            (
                "ANGLE (Google, Vulkan 1.3.0 (SwiftShader Device (Subzero) (0x0000C0DE)), SwiftShader driver)",
                GpuClass::Software,
            ),
            ("llvmpipe (LLVM 19.1.7, 256 bits)", GpuClass::Software),
            ("WebKit WebGL", GpuClass::Unknown),
            ("", GpuClass::Unknown),
        ] {
            assert_eq!(classify(name), class, "{name}");
        }
    }

    #[test]
    fn the_browser_is_suggested_less_than_native_on_the_same_gpu() {
        for gpu in [
            GpuClass::Discrete,
            GpuClass::Integrated,
            GpuClass::Software,
            GpuClass::Unknown,
        ] {
            assert!(suggest(gpu, Host::Browser) <= suggest(gpu, Host::Native));
        }
        assert_eq!(
            suggest(GpuClass::Discrete, Host::Native),
            GraphicsQuality::High
        );
        assert_eq!(
            suggest(GpuClass::Software, Host::Browser),
            GraphicsQuality::Low
        );
    }

    #[test]
    fn auto_follows_the_suggestion_and_a_preset_overrides_it() {
        assert_eq!(chosen("auto", GraphicsQuality::Low), GraphicsQuality::Low);
        assert_eq!(chosen("high", GraphicsQuality::Low), GraphicsQuality::High);
        assert_eq!(
            chosen("bogus", GraphicsQuality::Medium),
            GraphicsQuality::Medium
        );
    }
}
