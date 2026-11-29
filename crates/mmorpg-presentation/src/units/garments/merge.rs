//! The merge (#1338 e): the worn garments' zones (and, for a client that wants it, the body's
//! visible skin) become one skinned mesh per material family, so a dressed character is a few
//! draws. Each vertex carries its zone's texture-array layer and colour; `TEXCOORD_0` is scaled
//! to tiles; the morph weights are baked into positions and normals here, once per appearance,
//! never per frame; every vertex is bound to the rig's joints by name.
//!
//! Pure data in, pure data out: each client decodes the glTF scenes with its own importer into
//! [`SourcePrimitive`]s and uploads the [`MergedPart`]s with its own renderer.

use super::GarmentError;
use super::resolve::Resolved;
use std::collections::{BTreeMap, HashMap};

/// One morph target of a source primitive: per-vertex offsets.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SourceTarget {
    pub name: String,
    pub positions: Vec<[f32; 3]>,
    /// Empty when the target moves no normals.
    pub normals: Vec<[f32; 3]>,
}

/// One decoded skinned primitive of a garment or body scene, in the rig's rest (bind) space.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SourcePrimitive {
    /// Its glTF node, so a body region can be left out.
    pub node: String,
    /// Its material's name: a garment zone's material, or the body's skin.
    pub material: String,
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    /// `COLOR_0`, linear; empty is white.
    pub colors: Vec<[f32; 3]>,
    /// Up to four joints per vertex, indices into `joint_names`.
    pub joints: Vec<[u16; 4]>,
    pub weights: Vec<[f32; 4]>,
    pub indices: Vec<u32>,
    pub targets: Vec<SourceTarget>,
    /// Its skin's joints, by name.
    pub joint_names: Vec<String>,
}

/// A decoded scene: its primitives.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SourceScene {
    pub primitives: Vec<SourcePrimitive>,
}

/// How the merge groups zones: by family (a texture array per family: one draw each), or by
/// family and texture layer (a renderer without texture arrays draws one 2D texture per draw).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Grouping {
    Family,
    FamilyLayer,
}

/// One merged mesh: the body's skin (`family` None) or a material family's zones.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MergedPart {
    pub family: Option<String>,
    /// The one layer every vertex samples, under [`Grouping::FamilyLayer`].
    pub layer: Option<u32>,
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    /// Garments: `TEXCOORD_0` in tiles. Skin: the authored UVs.
    pub uvs: Vec<[f32; 2]>,
    /// Linear: the zone's palette colour (times `COLOR_0`).
    pub colors: Vec<[f32; 3]>,
    /// The texture-array layer each vertex samples (0 for skin).
    pub layers: Vec<f32>,
    /// Joints into the rig's joint order.
    pub joints: Vec<[u16; 4]>,
    pub weights: Vec<[f32; 4]>,
    pub indices: Vec<u32>,
}

/// The deterministic work one merge did (`.performance/contract.json` `garment-merge`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct MergeWork {
    /// Source primitives copied.
    pub primitives: usize,
    pub vertices: usize,
    pub triangles: usize,
    /// Vertex × morph target terms baked.
    pub morph_terms: usize,
    /// Merged meshes produced: the draws a dressed character costs for its garments and skin.
    pub parts: usize,
}

/// A merged appearance.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Merged {
    pub parts: Vec<MergedPart>,
    pub work: MergeWork,
}

/// Merges `resolved`'s garments, found by `scene(entry, variant)`, bound to `rig` (the body's
/// joint names in palette order). With `body`, its primitives not in `resolved.hidden` merge
/// into one skin part first (their material must be one).
///
/// # Errors
/// When a garment's scene is missing, a zone has no primitive, or a vertex names a joint the
/// rig lacks.
pub fn merge<'a>(
    resolved: &Resolved,
    rig: &[String],
    scene: impl Fn(&str, &str) -> Option<&'a SourceScene>,
    body: Option<&SourceScene>,
    grouping: Grouping,
) -> Result<Merged, GarmentError> {
    let rig: HashMap<&str, u16> = rig
        .iter()
        .enumerate()
        .map(|(index, name)| (name.as_str(), u16::try_from(index).unwrap_or(u16::MAX)))
        .collect();
    let morphs: BTreeMap<&str, f32> = resolved
        .morphs
        .iter()
        .map(|(name, weight)| (name.as_str(), *weight))
        .collect();
    let mut work = MergeWork::default();
    let mut parts: BTreeMap<(String, Option<u32>), MergedPart> = BTreeMap::new();
    let mut skin: Option<MergedPart> = None;
    if let Some(body) = body {
        let mut part = MergedPart::default();
        for primitive in body
            .primitives
            .iter()
            .filter(|primitive| !resolved.hidden.contains(&primitive.node))
        {
            append(&mut part, primitive, &rig, &morphs, None, &mut work)?;
        }
        skin = Some(part);
    }
    for garment in &resolved.garments {
        let source = scene(&garment.entry, &garment.variant).ok_or_else(|| {
            GarmentError::Missing(format!("{} scene {}", garment.entry, garment.variant))
        })?;
        for zone in &garment.zones {
            let layer = (grouping == Grouping::FamilyLayer).then_some(zone.layer);
            let part = parts
                .entry((zone.family.clone(), layer))
                .or_insert_with(|| MergedPart {
                    family: Some(zone.family.clone()),
                    layer,
                    ..MergedPart::default()
                });
            for primitive in source
                .primitives
                .iter()
                .filter(|primitive| primitive.material == zone.material)
            {
                append(&mut *part, primitive, &rig, &morphs, Some(zone), &mut work)?;
            }
        }
    }
    let parts: Vec<MergedPart> = skin
        .into_iter()
        .chain(parts.into_values())
        .filter(|part| !part.indices.is_empty())
        .collect();
    work.parts = parts.len();
    Ok(Merged { parts, work })
}

/// Appends `primitive` to `part`: joints remapped to the rig, morphs baked, and for a garment
/// zone its UVs in tiles, its layer and colour.
fn append(
    part: &mut MergedPart,
    primitive: &SourcePrimitive,
    rig: &HashMap<&str, u16>,
    morphs: &BTreeMap<&str, f32>,
    zone: Option<&super::resolve::ResolvedZone>,
    work: &mut MergeWork,
) -> Result<(), GarmentError> {
    let count = primitive.positions.len();
    let base = u32::try_from(part.positions.len())
        .map_err(|_| GarmentError::Geometry("merged mesh too large".to_owned()))?;
    let remap = primitive
        .joint_names
        .iter()
        .map(|name| {
            rig.get(name.as_str())
                .copied()
                .ok_or_else(|| GarmentError::Geometry(format!("the rig has no joint {name}")))
        })
        .collect::<Result<Vec<u16>, _>>()?;
    let mut positions = primitive.positions.clone();
    let mut normals = if primitive.normals.len() == count {
        primitive.normals.clone()
    } else {
        vec![[0., 1., 0.]; count]
    };
    let mut moved_normals = false;
    for target in &primitive.targets {
        let Some(&weight) = morphs.get(target.name.as_str()) else {
            continue;
        };
        for (position, delta) in positions.iter_mut().zip(&target.positions) {
            for axis in 0..3 {
                position[axis] += weight * delta[axis];
            }
        }
        for (normal, delta) in normals.iter_mut().zip(&target.normals) {
            for axis in 0..3 {
                normal[axis] += weight * delta[axis];
            }
            moved_normals = true;
        }
        work.morph_terms += target.positions.len();
    }
    if moved_normals {
        for normal in &mut normals {
            let length = (normal[0] * normal[0] + normal[1] * normal[1] + normal[2] * normal[2])
                .sqrt()
                .max(1e-6);
            normal.iter_mut().for_each(|c| *c /= length);
        }
    }
    part.positions.extend(positions);
    part.normals.extend(normals);
    let scale = zone.map_or(1., |zone| zone.tiles_per_metre);
    part.uvs.extend((0..count).map(|i| {
        let [u, v] = primitive.uvs.get(i).copied().unwrap_or_default();
        [u * scale, v * scale]
    }));
    let tint = zone.map_or([1.; 3], |zone| zone.colour);
    part.colors.extend((0..count).map(|i| {
        let authored = primitive.colors.get(i).copied().unwrap_or([1.; 3]);
        [
            authored[0] * tint[0],
            authored[1] * tint[1],
            authored[2] * tint[2],
        ]
    }));
    let layer = zone.map_or(0., |zone| zone.layer as f32);
    part.layers.extend(std::iter::repeat_n(layer, count));
    for i in 0..count {
        let joints = primitive.joints.get(i).copied().unwrap_or_default();
        let weights = primitive
            .weights
            .get(i)
            .copied()
            .unwrap_or([1., 0., 0., 0.]);
        let mut mapped = [0_u16; 4];
        for slot in 0..4 {
            if weights[slot] > 0. {
                mapped[slot] = *remap.get(usize::from(joints[slot])).ok_or_else(|| {
                    GarmentError::Geometry(format!(
                        "{} names a joint its skin lacks",
                        primitive.node
                    ))
                })?;
            }
        }
        part.joints.push(mapped);
        part.weights.push(weights);
    }
    part.indices
        .extend(primitive.indices.iter().map(|index| base + index));
    work.primitives += 1;
    work.vertices += count;
    work.triangles += primitive.indices.len() / 3;
    Ok(())
}
