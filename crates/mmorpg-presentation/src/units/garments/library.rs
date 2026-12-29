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

/// One material family: a texture array whose layers are its textures in order.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Family {
    pub id: String,
    /// The `humanoid-clothing.textures.<family>` entry whose quads carry the layers' images.
    pub entry: String,
    #[serde(default = "default_variant")]
    pub variant: String,
    /// Texture ids in array order: layer `i` is the entry's material named `textures[i]`.
    pub textures: Vec<String>,
}

/// One texture: a layer of its family's array.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Texture {
    pub id: String,
    pub family: String,
    /// Its layer in the family's array.
    #[serde(rename = "index")]
    pub layer: u32,
    /// The texture repeats every this many metres of the garment's `TEXCOORD_0`.
    pub metres_per_tile: f32,
    #[serde(default = "one")]
    pub roughness: f32,
    #[serde(default)]
    pub metallic: f32,
}

/// One material zone of a garment mesh: its primitives' material name and family.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Zone {
    pub id: String,
    pub family: String,
    /// The glTF material name of the zone's primitives.
    pub material: String,
}

/// A garment mesh fitted to one body.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct MeshVariant {
    /// The scene variant (`male`, `female`) of the mesh's entry.
    pub variant: String,
    /// Body region nodes (`body.torso`, …) it covers: the wearer stops drawing them.
    #[serde(default)]
    pub hides: Vec<String>,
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
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Descriptor {
    schema: String,
    families: Vec<Family>,
    textures: Vec<Texture>,
    palette: Vec<PaletteJson>,
    meshes: Vec<MeshJson>,
}

fn default_variant() -> String {
    "default".to_owned()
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
    zones: Vec<Zone>,
    variants: Vec<VariantJson>,
}

#[derive(Deserialize)]
struct VariantJson {
    figure: String,
    #[serde(flatten)]
    fitted: MeshVariant,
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
        let (families, textures) = (descriptor.families, descriptor.textures);
        for texture in &textures {
            let family = families
                .iter()
                .find(|family| family.id == texture.family)
                .ok_or_else(|| {
                    GarmentError::Descriptor(format!("texture {} has no family", texture.id))
                })?;
            if family.textures.get(texture.layer as usize) != Some(&texture.id) {
                return Err(GarmentError::Descriptor(format!(
                    "texture {} is not layer {} of {}",
                    texture.id, texture.layer, family.id
                )));
            }
            if texture.metres_per_tile <= 0. || !texture.metres_per_tile.is_finite() {
                return Err(GarmentError::Descriptor(format!(
                    "texture {} has no tile size",
                    texture.id
                )));
            }
        }
        let mut meshes = BTreeMap::new();
        for mesh in descriptor.meshes {
            for zone in &mesh.zones {
                if families.iter().all(|family| family.id != zone.family) {
                    return Err(GarmentError::Descriptor(format!(
                        "{} zone {} has no family {}",
                        mesh.id, zone.id, zone.family
                    )));
                }
            }
            let (mut male, mut female) = (None, None);
            for variant in mesh.variants {
                match Figure::of_body(&variant.figure) {
                    Some(Figure::Male) => male = Some(variant.fitted),
                    Some(Figure::Female) => female = Some(variant.fitted),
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
                    zones: mesh.zones,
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
