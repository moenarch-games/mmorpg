//! Greyhaven's ground layer materials (#525) from the embedded `greyhaven-terrain` bundle:
//! per [`Layer`], the base colour (alpha = height), normal and occlusion-roughness-metal
//! textures of its glTF material. They ship as KTX2 (Basis Universal, asset-tooling#475) with
//! their mip chains, transcoded here to RGBA8 by the pure-Rust `basisu` transcoder. A layer the
//! bundle lacks is absent, and its draws stay flat in their vertex colours
//! (`mmorpg_presentation::ground`'s fallback). Presentation only.
use std::sync::OnceLock;

use mmorpg_presentation::ground::Layer;
use render_engine::{
    glam::Vec3,
    material::{
        HexRotation, HexTiling, HexWeight, MacroVariation, Mapping, Sampler, Sampling, Stochastic,
        TextureData,
    },
};

use crate::nature::{resolve, texture};

mod bundle {
    include!(concat!(env!("OUT_DIR"), "/terrain_bundle.rs"));
}

mod descriptor {
    include!(concat!(env!("OUT_DIR"), "/terrain_descriptor.rs"));
}

/// A layer's `sampling` in the bundle's `terrain-descriptor` (asset-tooling#951,
/// `docs/material-sampling.md`): how its texture breaks up its repeat.
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct KitSampling {
    stochastic: String,
    rotation: Option<String>,
    weight: Option<String>,
    lattice_scale_repeats: Option<f32>,
    macro_metres: Option<f32>,
    macro_strength: Option<f32>,
}

#[derive(serde::Deserialize)]
struct DescriptorLayer {
    layer: String,
    sampling: Option<KitSampling>,
}

#[derive(serde::Deserialize)]
struct Descriptor {
    layers: Vec<DescriptorLayer>,
}

/// The layer's non-repetitive sampling (#1676) as its kit declares it: hex tiling and macro
/// variation (render-engine#263), or `None` for a layer that declares none (it repeats as
/// before). The lattice follows the mesh's UVs, which `mmorpg_presentation::ground` lays in
/// world metres per layer (the forest floor turned, rock box-projected), so it runs on across
/// tiles. A `masked` overlay weighs its copies by luminance instead of height: under height
/// weights render-engine reads the texture's alpha as height only, while an overlay's mask is
/// weight × that height alpha.
pub fn sampling(layer: Layer, masked: bool) -> Option<Sampling> {
    static LAYERS: OnceLock<Vec<(Layer, Option<Sampling>)>> = OnceLock::new();
    let layers = LAYERS.get_or_init(|| {
        let descriptor: Descriptor = serde_json::from_str(descriptor::DESCRIPTOR)
            .expect("the terrain bundle's descriptor is JSON");
        Layer::ALL
            .into_iter()
            .map(|layer| {
                let kit = descriptor
                    .layers
                    .iter()
                    .find(|entry| entry.layer == layer.name())
                    .and_then(|entry| entry.sampling.as_ref());
                (layer, kit.and_then(|kit| kit_sampling(layer, kit)))
            })
            .collect()
    });
    let (_, sampling) = layers.iter().find(|(entry, _)| *entry == layer)?;
    let mut sampling = (*sampling)?;
    if let (true, Stochastic::Hex(hex)) = (masked, &mut sampling.stochastic) {
        hex.weight = HexWeight::Luminance;
    }
    Some(sampling)
}

fn kit_sampling(layer: Layer, kit: &KitSampling) -> Option<Sampling> {
    let stochastic = match kit.stochastic.as_str() {
        "hex" => Stochastic::Hex(HexTiling {
            scale: kit.lattice_scale_repeats.unwrap_or(1.),
            rotation: match kit.rotation.as_deref() {
                Some("flip") => HexRotation::Flip,
                Some("none") => HexRotation::None,
                _ => HexRotation::Free,
            },
            weight: match kit.weight.as_deref() {
                Some("height") => HexWeight::HeightAlpha,
                _ => HexWeight::Luminance,
            },
            // One lattice per layer, so overlapping layers do not turn their copies alike.
            seed: layer as u32 + 1,
            ..HexTiling::default()
        }),
        _ => Stochastic::None,
    };
    let macro_variation = match (kit.macro_metres, kit.macro_strength) {
        (Some(scale_m), Some(strength)) if scale_m > 0. && strength > 0. => {
            MacroVariation::Noise { scale_m, strength }
        }
        _ => MacroVariation::None,
    };
    let sampling = Sampling {
        mapping: Mapping::Uv0,
        stochastic,
        macro_variation,
    };
    (!sampling.is_plain()).then_some(sampling)
}

/// One layer's textures.
pub struct LayerTextures {
    pub base_color: TextureData,
    pub normal: Option<TextureData>,
    /// Occlusion in red, roughness in green, metal in blue (glTF).
    pub occlusion_roughness_metal: Option<TextureData>,
    /// The base colour texture's mean in linear light: the material divides by it, so the
    /// texture adds detail around the vertex colours' palette.
    pub mean: Vec3,
}

fn file(path: &str) -> Option<&'static [u8]> {
    bundle::files().get(path)
}

const KTX2_IDENTIFIER: [u8; 12] = *b"\xABKTX 20\xBB\r\n\x1A\n";

/// Whether `bytes` are a KTX2 file.
pub(crate) fn is_ktx2(bytes: &[u8]) -> bool {
    bytes.starts_with(&KTX2_IDENTIFIER)
}

/// Makes each `KHR_texture_basisu` texture of a glTF's JSON name its KTX2 image as the core
/// `source` and drops the extension, so the `gltf` crate, which does not know it, reads the
/// document; the reader then decodes that image itself ([`is_ktx2`], [`transcode_ktx2`]).
pub(crate) fn basisu_as_core(json: &mut serde_json::Value) {
    for texture in json
        .get_mut("textures")
        .and_then(serde_json::Value::as_array_mut)
        .into_iter()
        .flatten()
    {
        let basisu = texture
            .get_mut("extensions")
            .and_then(serde_json::Value::as_object_mut)
            .and_then(|extensions| extensions.remove("KHR_texture_basisu"));
        if let Some(source) = basisu.map(|basisu| basisu["source"].clone()) {
            texture["source"] = source;
        }
    }
    for list in ["extensionsUsed", "extensionsRequired"] {
        if let Some(names) = json.get_mut(list).and_then(serde_json::Value::as_array_mut) {
            names.retain(|name| name != "KHR_texture_basisu");
        }
    }
}

/// A KTX2 (Basis Universal) texture's base size and its first `levels` mip levels (all when
/// `None`), each transcoded to RGBA8.
pub(crate) fn transcode_ktx2(
    bytes: &[u8],
    levels: Option<u32>,
) -> Option<(u32, u32, Vec<Vec<u8>>)> {
    let transcoder = basisu::Transcoder::new(bytes).ok()?;
    let (width, height) = transcoder.base_dimensions();
    let count = levels.map_or(transcoder.level_count(), |levels| {
        levels.min(transcoder.level_count())
    });
    let levels = (0..count)
        .map(|level| {
            transcoder
                .transcode(
                    level,
                    basisu::TargetFormat::Rgba32,
                    basisu::DecodeFlags::NONE,
                )
                .ok()
        })
        .collect::<Option<Vec<_>>>()?;
    Some((width, height, levels))
}

const RGBA_MIPS: &[u8; 4] = b"RGM1";

/// Transferable RGBA8 levels from the page's texture worker. The terrain importer
/// uses the whole authored mip chain, while skinned models read the base level.
#[cfg(target_arch = "wasm32")]
pub fn encoded_mips(bytes: &[u8], levels: Option<u32>) -> Option<Vec<u8>> {
    let (width, height, levels) = transcode_ktx2(bytes, levels)?;
    Some(encoded(width, height, levels))
}

/// [`encoded_mips`] of the base level and the mip chain filtered from it, which an imported
/// model's textures are drawn with.
#[cfg(target_arch = "wasm32")]
pub fn encoded_filtered_mips(bytes: &[u8]) -> Option<Vec<u8>> {
    let (width, height, levels) = transcode_ktx2(bytes, Some(1))?;
    let format = render_engine::wgpu::TextureFormat::Rgba8Unorm;
    let base = levels.into_iter().next()?;
    let filtered = crate::nature::mipmapped(width, height, base, format);
    Some(encoded(width, height, filtered.levels))
}

#[cfg(target_arch = "wasm32")]
fn encoded(width: u32, height: u32, levels: Vec<Vec<u8>>) -> Vec<u8> {
    let mut out = Vec::with_capacity(12 + levels.iter().map(Vec::len).sum::<usize>());
    out.extend_from_slice(RGBA_MIPS);
    out.extend_from_slice(&width.to_le_bytes());
    out.extend_from_slice(&height.to_le_bytes());
    for level in levels {
        out.extend(level);
    }
    out
}

pub(crate) fn decoded_mips(bytes: &[u8]) -> Option<(u32, u32, Vec<Vec<u8>>)> {
    let bytes = bytes.strip_prefix(RGBA_MIPS)?;
    let (width, bytes) = bytes.split_first_chunk::<4>()?;
    let (height, mut bytes) = bytes.split_first_chunk::<4>()?;
    let (width, height) = (u32::from_le_bytes(*width), u32::from_le_bytes(*height));
    let (mut w, mut h) = (width, height);
    let mut levels = Vec::new();
    if w == 0 || h == 0 {
        return None;
    }
    while !bytes.is_empty() {
        let size = (w as usize).checked_mul(h as usize)?.checked_mul(4)?;
        let (level, rest) = bytes.split_at_checked(size)?;
        levels.push(level.to_vec());
        bytes = rest;
        if w == 1 && h == 1 && !bytes.is_empty() {
            return None;
        }
        w = (w / 2).max(1);
        h = (h / 2).max(1);
    }
    (!levels.is_empty()).then_some((width, height, levels))
}

/// A KTX2 (Basis Universal) texture transcoded to RGBA8 with the file's own mip chain, or a
/// PNG or JPEG mipmapped here.
fn decode(bytes: &[u8], srgb: bool) -> Option<TextureData> {
    let (width, height, levels) = if bytes.starts_with(RGBA_MIPS) {
        decoded_mips(bytes)?
    } else if is_ktx2(bytes) {
        transcode_ktx2(bytes, None)?
    } else {
        return Some(texture(bytes, srgb));
    };
    Some(TextureData {
        width,
        height,
        format: if srgb {
            render_engine::wgpu::TextureFormat::Rgba8UnormSrgb
        } else {
            render_engine::wgpu::TextureFormat::Rgba8Unorm
        },
        levels,
        sampler: Sampler::default(),
    })
}

/// The layer's material from its bundle entry, or `None` when the bundle lacks it. The glTF
/// is read as JSON: its textures are `KHR_texture_basisu` (KTX2) sources, which the `gltf`
/// crate does not resolve.
fn import(layer: Layer) -> Option<LayerTextures> {
    let key = layer.key();
    let path = bundle::ENTRIES
        .iter()
        .find(|(name, _)| *name == key)
        .map(|(_, path)| *path)?;
    let gltf: serde_json::Value = serde_json::from_slice(file(path)?).ok()?;
    let material = &gltf["materials"][0];
    let image = |info: &serde_json::Value, srgb: bool| {
        let texture = &gltf["textures"][usize::try_from(info["index"].as_u64()?).ok()?];
        let source = texture["extensions"]["KHR_texture_basisu"]["source"]
            .as_u64()
            .or_else(|| texture["source"].as_u64())?;
        let uri = gltf["images"][usize::try_from(source).ok()?]["uri"].as_str()?;
        decode(file(&resolve(path, uri))?, srgb)
    };
    let pbr = &material["pbrMetallicRoughness"];
    let base_color = image(&pbr["baseColorTexture"], true)?;
    let texels = &base_color.levels[0];
    let mut sum = Vec3::ZERO;
    // By table, not `powf` per texel (#1803).
    let linear = crate::srgb::decode_byte;
    for texel in texels.as_chunks::<4>().0 {
        sum += Vec3::new(linear(texel[0]), linear(texel[1]), linear(texel[2]));
    }
    let mean = (sum / (texels.len() / 4).max(1) as f32).max(Vec3::splat(1e-3));
    Some(LayerTextures {
        normal: image(&material["normalTexture"], false),
        occlusion_roughness_metal: image(&pbr["metallicRoughnessTexture"], false),
        base_color,
        mean,
    })
}

/// One layer's independent texture slot. Its bundle closure includes the glTF and the
/// declared images; a missing file leaves the slot empty for the next arrival.
pub fn layer(layer: Layer) -> Option<&'static LayerTextures> {
    static LAYERS: [OnceLock<LayerTextures>; Layer::ALL.len()] =
        [const { OnceLock::new() }; Layer::ALL.len()];
    let (_, path) = bundle::ENTRIES
        .iter()
        .find(|(key, _)| *key == layer.key())?;
    if !bundle::files().ready(path) {
        return None;
    }
    let slot = &LAYERS[layer as usize];
    if let Some(textures) = slot.get() {
        return Some(textures);
    }
    let textures = crate::bundled::whole(|| import(layer))??;
    Some(slot.get_or_init(|| textures))
}

/// Warms every layer on a client that holds the bundle.
pub fn library() {
    for entry in Layer::ALL {
        let _ = layer(entry);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_layer_samples_as_its_kit_declares() {
        for entry in Layer::ALL {
            let base = sampling(entry, false).expect("every Greyhaven layer is stochastic");
            assert_eq!(
                base.mapping,
                Mapping::Uv0,
                "{entry:?} keeps its world-metre UVs"
            );
            assert_eq!(base.macro_variation, MacroVariation::NOISE, "{entry:?}");
            let Stochastic::Hex(hex) = base.stochastic else {
                panic!("{entry:?} is hex-tiled");
            };
            assert_eq!(
                (hex.scale, hex.rotation, hex.weight),
                (1., HexRotation::Free, HexWeight::HeightAlpha),
                "{entry:?}"
            );
            let Some(Sampling {
                stochastic: Stochastic::Hex(overlay),
                ..
            }) = sampling(entry, true)
            else {
                panic!("{entry:?}'s overlay is hex-tiled");
            };
            assert_eq!(
                overlay.weight,
                HexWeight::Luminance,
                "{entry:?} keeps its mask"
            );
        }
    }

    #[test]
    fn every_layer_imports_its_three_textures_with_full_mip_chains() {
        for entry in Layer::ALL {
            let textures = layer(entry).expect("a listed ground layer");
            let maps = [
                Some(&textures.base_color),
                textures.normal.as_ref(),
                textures.occlusion_roughness_metal.as_ref(),
            ];
            for map in maps {
                let map = map.expect("every layer has its normal and AO/roughness/metal maps");
                assert_eq!(
                    map.levels.len() as u32,
                    map.width.max(map.height).ilog2() + 1
                );
                assert_eq!(map.levels[0].len() as u32, map.width * map.height * 4);
            }
        }
    }
}
