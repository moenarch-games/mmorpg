//! asset-tooling's humanoid garment library as both clients read it (#1338, asset-tooling
//! `docs/humanoid-clothing.md`): its `humanoid-garment-library-v1` descriptor, with the three
//! independent axes (garment meshes with material zones, one texture array per material family
//! and a palette) and nothing else. The library holds no outfits; what a character wears is game
//! data ([`super::items`]).

use super::GarmentError;
use crate::units::imported::Figure;
use serde::Deserialize;
use std::collections::BTreeMap;

/// The descriptor schema this reader understands.
pub const SCHEMA: &str = "humanoid-garment-library-v1";

/// The rolling release and the kit directory both clients fetch it into.
pub const RELEASE: &str = "humanoid-clothing";
/// The kit's directory under `characters/`.
pub const KIT: &str = "humanoid.clothing";

/// One material family: a texture array whose layers are its textures in order.
#[derive(Clone, Debug, PartialEq)]
pub struct Family {
    pub id: String,
    /// The `humanoid-clothing.textures.<family>` entry whose quads carry the layers' images.
    pub entry: String,
    pub variant: String,
    /// Texture ids in array order: layer `i` is the entry's material named `textures[i]`.
    pub textures: Vec<String>,
    /// The tint channel (1–3) the family's zones are coloured through.
    pub tint: u8,
}

/// One texture: a layer of its family's array.
#[derive(Clone, Debug, PartialEq)]
pub struct Texture {
    pub id: String,
    pub family: String,
    /// Its layer in the family's array.
    pub layer: u32,
    /// The texture repeats every this many metres of the garment's `TEXCOORD_0`.
    pub metres_per_tile: f32,
    /// The average shading of its neutral base colour (it scales a tint).
    pub mean_shade: f32,
    pub roughness: f32,
    pub metallic: f32,
}

/// One material zone of a garment mesh: its primitives' material name and family.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Zone {
    pub id: String,
    pub family: String,
    /// The glTF material name of the zone's primitives.
    pub material: String,
}

/// A garment mesh fitted to one body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MeshVariant {
    /// The scene variant (`male`, `female`) of the mesh's entry.
    pub variant: String,
    /// Body region nodes (`body.torso`, …) it covers: the wearer stops drawing them.
    pub hides: Vec<String>,
    /// The glTF nodes drawing it.
    pub nodes: Vec<String>,
    /// The morph targets it carries, under the body's names.
    pub morphs: Vec<String>,
}

/// A garment mesh: one shape in one slot, fitted to both bodies.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mesh {
    pub id: String,
    pub entry: String,
    pub slot: String,
    /// Parts it hides besides body regions: the hood forces the hair off.
    pub forces_off: Vec<String>,
    pub zones: Vec<Zone>,
    pub male: Option<MeshVariant>,
    pub female: Option<MeshVariant>,
}

impl Mesh {
    /// Its variant fitted to `figure`.
    #[must_use]
    pub const fn fitted(&self, figure: Figure) -> Option<&MeshVariant> {
        match figure {
            Figure::Male => self.male.as_ref(),
            Figure::Female => self.female.as_ref(),
        }
    }
}

/// The garment library: meshes, textures by family and the palette.
#[derive(Clone, Debug, PartialEq)]
pub struct Library {
    pub families: Vec<Family>,
    pub textures: Vec<Texture>,
    /// Named linear RGB tints.
    pub palette: BTreeMap<String, [f32; 3]>,
    pub meshes: BTreeMap<String, Mesh>,
    /// Every body region node a garment may hide.
    pub regions: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Descriptor {
    schema: String,
    families: Vec<FamilyJson>,
    textures: Vec<TextureJson>,
    palette: Vec<PaletteJson>,
    meshes: Vec<MeshJson>,
    #[serde(default)]
    regions: Vec<String>,
}

#[derive(Deserialize)]
struct FamilyJson {
    id: String,
    entry: String,
    #[serde(default = "default_variant")]
    variant: String,
    textures: Vec<String>,
    tint: u8,
}

fn default_variant() -> String {
    "default".to_owned()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TextureJson {
    id: String,
    family: String,
    index: u32,
    metres_per_tile: f32,
    #[serde(default = "one")]
    mean_shade: f32,
    #[serde(default = "one")]
    roughness: f32,
    #[serde(default)]
    metallic: f32,
}

const fn one() -> f32 {
    1.
}

#[derive(Deserialize)]
struct PaletteJson {
    id: String,
    rgb: [f32; 3],
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MeshJson {
    id: String,
    entry: String,
    slot: String,
    #[serde(default)]
    forces_off: Vec<String>,
    zones: Vec<ZoneJson>,
    variants: Vec<VariantJson>,
}

#[derive(Deserialize)]
struct ZoneJson {
    id: String,
    family: String,
    material: String,
}

#[derive(Deserialize)]
struct VariantJson {
    figure: String,
    variant: String,
    #[serde(default)]
    hides: Vec<String>,
    #[serde(default)]
    nodes: Vec<String>,
    #[serde(default)]
    morphs: Vec<String>,
}

impl Library {
    /// Reads the `humanoid-clothing-descriptor` attachment.
    ///
    /// # Errors
    /// When it is not JSON of [`SCHEMA`], or a texture, zone or family names a family, layer or
    /// figure the descriptor does not declare.
    pub fn parse(json: &str) -> Result<Self, GarmentError> {
        let descriptor: Descriptor = serde_json::from_str(json)
            .map_err(|error| GarmentError::Descriptor(error.to_string()))?;
        if descriptor.schema != SCHEMA {
            return Err(GarmentError::Descriptor(format!(
                "schema {} is not {SCHEMA}",
                descriptor.schema
            )));
        }
        let families: Vec<Family> = descriptor
            .families
            .into_iter()
            .map(|family| Family {
                id: family.id,
                entry: family.entry,
                variant: family.variant,
                textures: family.textures,
                tint: family.tint,
            })
            .collect();
        let textures = descriptor
            .textures
            .into_iter()
            .map(|texture| {
                let family = families
                    .iter()
                    .find(|family| family.id == texture.family)
                    .ok_or_else(|| {
                        GarmentError::Descriptor(format!("texture {} has no family", texture.id))
                    })?;
                if family.textures.get(texture.index as usize) != Some(&texture.id) {
                    return Err(GarmentError::Descriptor(format!(
                        "texture {} is not layer {} of {}",
                        texture.id, texture.index, family.id
                    )));
                }
                if texture.metres_per_tile <= 0. || !texture.metres_per_tile.is_finite() {
                    return Err(GarmentError::Descriptor(format!(
                        "texture {} has no tile size",
                        texture.id
                    )));
                }
                Ok(Texture {
                    id: texture.id,
                    family: texture.family,
                    layer: texture.index,
                    metres_per_tile: texture.metres_per_tile,
                    mean_shade: texture.mean_shade,
                    roughness: texture.roughness,
                    metallic: texture.metallic,
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        let mut meshes = BTreeMap::new();
        for mesh in descriptor.meshes {
            let zones = mesh
                .zones
                .into_iter()
                .map(|zone| {
                    if families.iter().all(|family| family.id != zone.family) {
                        return Err(GarmentError::Descriptor(format!(
                            "{} zone {} has no family {}",
                            mesh.id, zone.id, zone.family
                        )));
                    }
                    Ok(Zone {
                        id: zone.id,
                        family: zone.family,
                        material: zone.material,
                    })
                })
                .collect::<Result<Vec<_>, _>>()?;
            let (mut male, mut female) = (None, None);
            for variant in mesh.variants {
                let fitted = MeshVariant {
                    variant: variant.variant,
                    hides: variant.hides,
                    nodes: variant.nodes,
                    morphs: variant.morphs,
                };
                match Figure::of_body(&variant.figure) {
                    Some(Figure::Male) => male = Some(fitted),
                    Some(Figure::Female) => female = Some(fitted),
                    None => {}
                }
            }
            meshes.insert(
                mesh.id.clone(),
                Mesh {
                    id: mesh.id,
                    entry: mesh.entry,
                    slot: mesh.slot,
                    forces_off: mesh.forces_off,
                    zones,
                    male,
                    female,
                },
            );
        }
        Ok(Self {
            families,
            textures,
            palette: descriptor
                .palette
                .into_iter()
                .map(|colour| (colour.id, colour.rgb))
                .collect(),
            meshes,
            regions: descriptor.regions,
        })
    }

    /// The family named `id`.
    #[must_use]
    pub fn family(&self, id: &str) -> Option<&Family> {
        self.families.iter().find(|family| family.id == id)
    }

    /// The texture named `id` of family `family`.
    #[must_use]
    pub fn texture(&self, family: &str, id: &str) -> Option<&Texture> {
        self.textures
            .iter()
            .find(|texture| texture.family == family && texture.id == id)
    }
}
