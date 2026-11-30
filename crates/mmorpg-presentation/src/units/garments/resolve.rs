//! The appearance resolver (#1338 e): a body, its morph weights and what it wears become the
//! garment meshes to draw, a texture layer, tile scale and colour per zone, and the body regions
//! and parts to hide. Its [`Resolved::key`] identifies the merged meshes, so identical outfits
//! share one merge ([`super::cache`]).

use super::GarmentError;
use super::items::Worn;
use super::library::Library;
use crate::units::imported::Figure;
use std::collections::{BTreeMap, BTreeSet};

/// Morph weights are kept to this step (1/256), so a slider jitter re-merges nothing.
const MORPH_STEP: f32 = 256.;

/// One zone of a worn garment, resolved against the library.
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedZone {
    /// The glTF material name of the zone's primitives.
    pub material: String,
    pub family: String,
    /// The texture's layer in the family's array.
    pub layer: u32,
    /// `1 / metresPerTile`: the merge scales `TEXCOORD_0` by it, so the layer is sampled at
    /// `TEXCOORD_0 / metresPerTile` as the library prescribes.
    pub tiles_per_metre: f32,
    /// The palette colour, linear RGB.
    pub colour: [f32; 3],
}

/// One worn garment mesh in the variant fitted to the body.
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedGarment {
    pub mesh: String,
    pub slot: String,
    /// Its library entry and scene variant (`humanoid-clothing.ranger.tunic`, `male`).
    pub entry: String,
    pub variant: String,
    pub zones: Vec<ResolvedZone>,
}

/// A resolved appearance: everything the merge and the clients need, nothing more.
#[derive(Clone, Debug, PartialEq)]
pub struct Resolved {
    pub figure: Figure,
    /// The worn garments, by slot.
    pub garments: Vec<ResolvedGarment>,
    /// Body region nodes the garments cover, sorted.
    pub hidden: Vec<String>,
    /// Other parts the garments force off (`hair`), sorted.
    pub forces_off: Vec<String>,
    /// Non-zero morph weights by target name, sorted and quantised: baked into the merged
    /// garments, never set per frame.
    pub morphs: Vec<(String, f32)>,
}

/// A resolved appearance's identity: equal keys merge to equal meshes.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct AppearanceKey(pub u64);

impl std::fmt::Display for AppearanceKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:016x}", self.0)
    }
}

/// FNV-1a: stable across runs and targets, unlike `DefaultHasher`.
struct Fnv(u64);

impl Fnv {
    fn bytes(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.0 ^= u64::from(*byte);
            self.0 = self.0.wrapping_mul(0x0100_0000_01b3);
        }
        // A separator, so "ab"+"c" and "a"+"bc" differ.
        self.0 ^= 0xff;
        self.0 = self.0.wrapping_mul(0x0100_0000_01b3);
    }

    fn f32(&mut self, value: f32) {
        self.bytes(&value.to_bits().to_le_bytes());
    }
}

impl Resolved {
    /// The appearance's key: the figure, each garment's mesh, variant and zones, and the morphs.
    #[must_use]
    pub fn key(&self) -> AppearanceKey {
        let mut hash = Fnv(0xcbf2_9ce4_8422_2325);
        hash.bytes(self.figure.body().as_bytes());
        for garment in &self.garments {
            hash.bytes(garment.entry.as_bytes());
            hash.bytes(garment.variant.as_bytes());
            for zone in &garment.zones {
                hash.bytes(zone.material.as_bytes());
                hash.bytes(&zone.layer.to_le_bytes());
                hash.f32(zone.tiles_per_metre);
                zone.colour.iter().for_each(|c| hash.f32(*c));
            }
        }
        for (name, weight) in &self.morphs {
            hash.bytes(name.as_bytes());
            hash.f32(*weight);
        }
        AppearanceKey(hash.0)
    }

    /// Whether the garments force `part` (`hair`) off.
    #[must_use]
    pub fn forces_off(&self, part: &str) -> bool {
        self.forces_off.iter().any(|forced| forced == part)
    }
}

/// Resolves `worn` on `figure` with the body's morph weights `morphs` (physique, build, age).
/// A later item in a slot replaces an earlier one: one mesh per slot.
///
/// # Errors
/// When an item names a mesh the library lacks or that has no variant for the figure, or a
/// zone's texture or colour the library does not offer, or leaves a zone without a look.
pub fn resolve(
    library: &Library,
    figure: Figure,
    worn: &[Worn],
    morphs: &BTreeMap<String, f32>,
) -> Result<Resolved, GarmentError> {
    let mut by_slot: BTreeMap<String, ResolvedGarment> = BTreeMap::new();
    let mut hidden = BTreeSet::new();
    let mut forces_off = BTreeSet::new();
    let mut slots: Vec<String> = Vec::new();
    for item in worn {
        let mesh = library
            .meshes
            .get(item.item.mesh)
            .ok_or_else(|| GarmentError::Missing(format!("garment mesh {}", item.item.mesh)))?;
        if mesh.slot != item.item.slot {
            return Err(GarmentError::Missing(format!(
                "{} in the {} slot",
                mesh.id, item.item.slot
            )));
        }
        let fitted = mesh.fitted(figure).ok_or_else(|| {
            GarmentError::Missing(format!("{} fitted to {}", mesh.id, figure.body()))
        })?;
        let zones = mesh
            .zones
            .iter()
            .map(|zone| {
                let (texture, colour) = item.look(&zone.id).ok_or_else(|| {
                    GarmentError::Missing(format!("a look for {} zone {}", mesh.id, zone.id))
                })?;
                let texture = library.texture(&zone.family, texture).ok_or_else(|| {
                    GarmentError::Missing(format!("{} texture {texture}", zone.family))
                })?;
                let colour = *library
                    .palette
                    .get(colour)
                    .ok_or_else(|| GarmentError::Missing(format!("palette colour {colour}")))?;
                Ok(ResolvedZone {
                    material: zone.material.clone(),
                    family: zone.family.clone(),
                    layer: texture.layer,
                    tiles_per_metre: 1. / texture.metres_per_tile,
                    colour,
                })
            })
            .collect::<Result<Vec<_>, GarmentError>>()?;
        if !slots.contains(&mesh.slot) {
            slots.push(mesh.slot.clone());
        }
        by_slot.insert(
            mesh.slot.clone(),
            ResolvedGarment {
                mesh: mesh.id.clone(),
                slot: mesh.slot.clone(),
                entry: mesh.entry.clone(),
                variant: fitted.variant.clone(),
                zones,
            },
        );
    }
    // In first-worn slot order, so the key and the merged layout follow the outfit's order.
    let garments: Vec<ResolvedGarment> = slots
        .iter()
        .filter_map(|slot| by_slot.remove(slot))
        .collect();
    for garment in &garments {
        let mesh = &library.meshes[&garment.mesh];
        if let Some(fitted) = mesh.fitted(figure) {
            hidden.extend(fitted.hides.iter().cloned());
        }
        forces_off.extend(mesh.forces_off.iter().cloned());
    }
    let morphs = morphs
        .iter()
        .map(|(name, weight)| {
            (
                name.clone(),
                (weight.clamp(-1., 1.) * MORPH_STEP).round() / MORPH_STEP,
            )
        })
        .filter(|(_, weight)| *weight != 0.)
        .collect();
    Ok(Resolved {
        figure,
        garments,
        hidden: hidden.into_iter().collect(),
        forces_off: forces_off.into_iter().collect(),
        morphs,
    })
}
