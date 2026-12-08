//! Surface detail on kit stone (#1745, asset-tooling#1007): a kit's descriptor may carry a
//! top-level `surfaceDetail` block (schema `surface-detail-fields-v1`) naming, per glTF material,
//! a tiling detail normal map from the shared `surface-detail` bundle with its repeat, strength
//! and fade, and moss with its mask (render-engine's `DetailNormal` and `Moss`, three-lighting's
//! `LitMaterial({ detailNormal, moss })`, render-engine#316). Each entry may give its own
//! `surfaceDetail` repeat per material, since pieces baked into one atlas differ in texel
//! density. A client that makes a material per entry (native, the WebGPU page) uses the entry's
//! repeat; one that shares a material across the kit (WebGL 2) the kit-wide one. A kit without
//! the block draws as before. Presentation only.
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// The bundle (`scripts/bundles.json`) holding the detail maps, one swatch entry per map whose
/// normal texture is the map.
pub const BUNDLE: &str = "surface-detail";

/// Where a moss mask is read (render-engine `SurfaceMask`, three-lighting's mask strings).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mask {
    /// No mask: everywhere the surface faces up.
    None,
    /// A channel (0 R … 3 A) of the vertex colour, `"vertexColor.<c>"`.
    VertexColor(u8),
}

impl Mask {
    fn parse(text: Option<&str>) -> Result<Self, String> {
        let Some(text) = text else {
            return Ok(Self::None);
        };
        let channel = text
            .strip_prefix("vertexColor.")
            .and_then(|c| ["r", "g", "b", "a"].iter().position(|&n| n == c))
            .ok_or_else(|| format!("surfaceDetail: unsupported moss mask {text:?}"))?;
        Ok(Self::VertexColor(channel as u8))
    }

    /// three-lighting's mask string, or `None` for no mask.
    #[must_use]
    pub fn three_lighting(self) -> Option<String> {
        match self {
            Self::None => None,
            Self::VertexColor(c) => {
                Some(format!("vertexColor.{}", ["r", "g", "b", "a"][c as usize]))
            }
        }
    }
}

/// A material's detail normal map.
#[derive(Clone, Debug, PartialEq)]
pub struct DetailMap {
    /// The `surface-detail` swatch entry whose normal texture is the map.
    pub key: String,
    /// Repeats per unit of `TEXCOORD_0`, kit-wide.
    pub uv_scale: f32,
    pub strength: f32,
    pub fade_start: f32,
    pub fade_end: f32,
}

/// A material's moss (render-engine `Moss`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Moss {
    /// Linear RGB albedo.
    pub color: [f32; 3],
    pub perceptual_roughness: f32,
    pub amount: f32,
    pub facing: f32,
    pub softness: f32,
    pub flatten: f32,
    pub mask: Mask,
}

/// One material's surface detail.
#[derive(Clone, Debug, PartialEq)]
pub struct MaterialDetail {
    pub detail_normal: Option<DetailMap>,
    pub moss: Option<Moss>,
}

/// A kit's `surfaceDetail`: per material name its detail, per entry its own repeats.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct KitSurfaceDetail {
    materials: BTreeMap<String, MaterialDetail>,
    entries: BTreeMap<String, BTreeMap<String, f32>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawDetail {
    key: String,
    uv_scale: f32,
    strength: f32,
    fade_start: f32,
    fade_end: f32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawMoss {
    color: [f32; 3],
    perceptual_roughness: f32,
    amount: f32,
    facing: f32,
    softness: f32,
    flatten: f32,
    #[serde(default)]
    mask: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawMaterial {
    #[serde(default)]
    detail_normal: Option<RawDetail>,
    #[serde(default)]
    moss: Option<RawMoss>,
}

#[derive(Deserialize)]
struct RawBlock {
    materials: BTreeMap<String, RawMaterial>,
}

#[derive(Deserialize)]
struct RawEntryScale {
    #[serde(rename = "uvScale")]
    uv_scale: f32,
}

#[derive(Deserialize)]
struct RawAsset {
    key: String,
    #[serde(default, rename = "surfaceDetail")]
    surface_detail: Option<BTreeMap<String, RawEntryScale>>,
}

#[derive(Deserialize)]
struct RawDescriptor {
    #[serde(default, rename = "surfaceDetail")]
    surface_detail: Option<RawBlock>,
    #[serde(default)]
    assets: Vec<RawAsset>,
}

impl KitSurfaceDetail {
    /// The surface detail a kit descriptor declares, or `None` without a `surfaceDetail` block.
    ///
    /// # Errors
    ///
    /// For malformed JSON, a malformed block or a mask other than a vertex colour channel.
    pub fn from_descriptor(json: &str) -> Result<Option<Self>, String> {
        let raw: RawDescriptor =
            serde_json::from_str(json).map_err(|error| format!("descriptor: {error}"))?;
        let Some(block) = raw.surface_detail else {
            return Ok(None);
        };
        let mut materials = BTreeMap::new();
        for (name, material) in block.materials {
            let moss = material
                .moss
                .map(|m| {
                    Ok::<_, String>(Moss {
                        color: m.color,
                        perceptual_roughness: m.perceptual_roughness,
                        amount: m.amount,
                        facing: m.facing,
                        softness: m.softness,
                        flatten: m.flatten,
                        mask: Mask::parse(m.mask.as_deref())?,
                    })
                })
                .transpose()?;
            let detail_normal = material.detail_normal.map(|d| DetailMap {
                key: d.key,
                uv_scale: d.uv_scale,
                strength: d.strength,
                fade_start: d.fade_start,
                fade_end: d.fade_end,
            });
            materials.insert(
                name,
                MaterialDetail {
                    detail_normal,
                    moss,
                },
            );
        }
        let entries = raw
            .assets
            .into_iter()
            .filter_map(|asset| {
                let scales = asset.surface_detail?;
                Some((
                    asset.key,
                    scales
                        .into_iter()
                        .map(|(material, scale)| (material, scale.uv_scale))
                        .collect(),
                ))
            })
            .collect();
        Ok(Some(Self { materials, entries }))
    }

    /// This detail in `look`: its moss in the look's colour where the look sets one.
    #[must_use]
    pub fn in_look(mut self, look: &crate::look::Look) -> Self {
        if let Some(color) = look.moss {
            for moss in self.materials.values_mut().filter_map(|m| m.moss.as_mut()) {
                moss.color = color;
            }
        }
        self
    }

    /// The detail of glTF material `name`, if the kit gives it any.
    #[must_use]
    pub fn material(&self, name: &str) -> Option<&MaterialDetail> {
        self.materials.get(name)
    }

    /// Every material with detail, by name.
    pub fn materials(&self) -> impl Iterator<Item = (&str, &MaterialDetail)> {
        self.materials.iter().map(|(name, m)| (name.as_str(), m))
    }

    /// The detail map's repeat for material `name` on kit entry `entry` (`<key>` or
    /// `<key>/<variant>`): the entry's own, else the kit-wide one.
    #[must_use]
    pub fn uv_scale(&self, entry: &str, name: &str) -> Option<f32> {
        let key = entry.split('/').next().unwrap_or(entry);
        self.entries
            .get(key)
            .and_then(|scales| scales.get(name))
            .copied()
            .or_else(|| {
                self.material(name)?
                    .detail_normal
                    .as_ref()
                    .map(|d| d.uv_scale)
            })
    }

    /// Every distinct detail map key, sorted.
    #[must_use]
    pub fn maps(&self) -> Vec<&str> {
        let mut keys: Vec<&str> = self
            .materials
            .values()
            .filter_map(|m| m.detail_normal.as_ref().map(|d| d.key.as_str()))
            .collect();
        keys.sort_unstable();
        keys.dedup();
        keys
    }
}

/// The kit-wide surface detail as three-lighting's `LitMaterial` options take it, for the
/// browser (`mmorpg-wasm`'s `kitSurfaceDetail`): per material name `detailNormal` (`key`,
/// `uvScale`, `strength`, `fadeStart`, `fadeEnd`) and `moss` (render-engine's fields, `mask` as
/// three-lighting's string).
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserMaterial {
    #[serde(skip_serializing_if = "Option::is_none")]
    detail_normal: Option<BrowserDetail>,
    #[serde(skip_serializing_if = "Option::is_none")]
    moss: Option<BrowserMoss>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct BrowserDetail {
    key: String,
    uv_scale: f32,
    strength: f32,
    fade_start: f32,
    fade_end: f32,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct BrowserMoss {
    color: [f32; 3],
    perceptual_roughness: f32,
    amount: f32,
    facing: f32,
    softness: f32,
    flatten: f32,
    mask: Option<String>,
}

/// The surface detail as the browser takes it: [`BrowserMaterial`]s by material name, and per
/// entry key its own repeats by material name.
#[derive(Serialize)]
pub struct Browser<'a> {
    pub materials: BTreeMap<&'a str, BrowserMaterial>,
    pub entries: &'a BTreeMap<String, BTreeMap<String, f32>>,
}

impl KitSurfaceDetail {
    /// The surface detail as the browser takes it ([`Browser`]).
    #[must_use]
    pub fn browser(&self) -> Browser<'_> {
        Browser {
            materials: self.browser_materials(),
            entries: &self.entries,
        }
    }

    fn browser_materials(&self) -> BTreeMap<&str, BrowserMaterial> {
        self.materials()
            .map(|(name, m)| {
                (
                    name,
                    BrowserMaterial {
                        detail_normal: m.detail_normal.as_ref().map(|d| BrowserDetail {
                            key: d.key.clone(),
                            uv_scale: d.uv_scale,
                            strength: d.strength,
                            fade_start: d.fade_start,
                            fade_end: d.fade_end,
                        }),
                        moss: m.moss.map(|moss| BrowserMoss {
                            color: moss.color,
                            perceptual_roughness: moss.perceptual_roughness,
                            amount: moss.amount,
                            facing: moss.facing,
                            softness: moss.softness,
                            flatten: moss.flatten,
                            mask: moss.mask.three_lighting(),
                        }),
                    },
                )
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DESCRIPTOR: &str = r#"{
        "surfaceDetail": {"release": "surface-detail", "materials": {
            "shrine-stone": {
                "detailNormal": {"key": "surface-detail.stone-coursed", "map": "stone-coursed",
                    "tileMetres": 0.6, "uvScale": 21.9, "strength": 0.85, "fadeStart": 8, "fadeEnd": 24},
                "moss": {"amount": 1, "color": [0.07, 0.1, 0.035], "facing": 0.35, "flatten": 0.6,
                    "mask": "vertexColor.a", "perceptualRoughness": 0.9, "softness": 0.25}},
            "shrine-rock": {
                "detailNormal": {"key": "surface-detail.stone-rough", "map": "stone-rough",
                    "tileMetres": 0.8, "uvScale": 4.72, "strength": 0.85, "fadeStart": 8, "fadeEnd": 24}}
        }},
        "assets": [
            {"key": "shrine.kit.arch", "surfaceDetail": {"shrine-stone": {"uvScale": 29.91}}},
            {"key": "shrine.kit.hanging-weed"}
        ]
    }"#;

    #[test]
    fn reads_materials_and_entry_repeats() {
        let detail = KitSurfaceDetail::from_descriptor(DESCRIPTOR)
            .unwrap()
            .unwrap();
        let stone = detail.material("shrine-stone").unwrap();
        let map = stone.detail_normal.as_ref().unwrap();
        assert_eq!(map.key, "surface-detail.stone-coursed");
        assert_eq!(map.strength, 0.85);
        assert_eq!(stone.moss.unwrap().mask, Mask::VertexColor(3));
        assert!(detail.material("shrine-rock").unwrap().moss.is_none());
        // The entry's own repeat, at every level, else the kit-wide one.
        assert_eq!(
            detail.uv_scale("shrine.kit.arch", "shrine-stone"),
            Some(29.91)
        );
        assert_eq!(
            detail.uv_scale("shrine.kit.arch/lod1", "shrine-stone"),
            Some(29.91)
        );
        assert_eq!(
            detail.uv_scale("shrine.kit.wall", "shrine-stone"),
            Some(21.9)
        );
        assert_eq!(detail.uv_scale("shrine.kit.arch", "other"), None);
        assert_eq!(
            detail.maps(),
            ["surface-detail.stone-coursed", "surface-detail.stone-rough"]
        );
        let browser = serde_json::to_value(detail.browser()).unwrap();
        let materials = &browser["materials"];
        assert_eq!(materials["shrine-stone"]["moss"]["mask"], "vertexColor.a");
        assert_eq!(
            materials["shrine-stone"]["detailNormal"]["uvScale"],
            21.9_f32
        );
        assert_eq!(materials["shrine-rock"].get("moss"), None);
        assert_eq!(
            browser["entries"]["shrine.kit.arch"]["shrine-stone"],
            29.91_f32
        );
    }

    #[test]
    fn a_kit_without_the_block_has_none() {
        assert_eq!(
            KitSurfaceDetail::from_descriptor(r#"{"assets": []}"#).unwrap(),
            None
        );
    }

    #[test]
    fn a_texture_mask_is_refused() {
        let json = DESCRIPTOR.replace("vertexColor.a", "texture.r");
        assert!(KitSurfaceDetail::from_descriptor(&json).is_err());
    }
}
