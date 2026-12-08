//! The garment library's runtime path for the browser (#1332, #1338 e): the shared resolver,
//! merge and cache of `mmorpg_presentation::units::garments`, over primitives the page decoded
//! with three.js. The page registers each garment scene's primitives once, then asks
//! [`GarmentWardrobe::dress`] for an appearance and uploads each merged part's arrays once per
//! [`AppearanceKey`]; identical outfits share them. Presentation only.

use mmorpg_presentation::units::garments::{
    self, AppearanceCache, AppearanceKey, Grouping, Library, Merged, SourcePrimitive, SourceScene,
    SourceTarget,
};
use mmorpg_presentation::units::imported::{Figure, Hat};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use wasm_bindgen::prelude::{JsError, wasm_bindgen};

/// The garment library, its decoded scenes and the merges drawn from them.
#[wasm_bindgen]
pub struct GarmentWardrobe {
    library: Library,
    scenes: HashMap<(String, String), SourceScene>,
    rigs: HashMap<Figure, Vec<String>>,
    cache: AppearanceCache<Merged>,
    /// The merges the page currently draws, by key, so the cache keeps them.
    held: HashMap<AppearanceKey, Arc<Merged>>,
}

fn figure_of(figure: &str) -> Result<Figure, JsError> {
    match figure {
        "male" => Ok(Figure::Male),
        "female" => Ok(Figure::Female),
        other => Err(JsError::new(&format!("no body figure {other}"))),
    }
}

fn chunks<const N: usize>(values: &[f32]) -> Vec<[f32; N]> {
    values.as_chunks::<N>().0.to_vec()
}

fn key_of(key: &str) -> Result<AppearanceKey, JsError> {
    u64::from_str_radix(key, 16)
        .map(AppearanceKey)
        .map_err(|_| JsError::new(&format!("no appearance key {key}")))
}

#[wasm_bindgen]
impl GarmentWardrobe {
    /// The wardrobe of the library whose `humanoid-clothing-descriptor` is `descriptor`.
    ///
    /// # Errors
    /// When the descriptor is not a garment library.
    #[wasm_bindgen(constructor)]
    pub fn new(descriptor: &str) -> Result<Self, JsError> {
        Ok(Self {
            library: Library::parse(descriptor)
                .map_err(|error| JsError::new(&error.to_string()))?,
            scenes: HashMap::new(),
            rigs: HashMap::new(),
            cache: AppearanceCache::default(),
            held: HashMap::new(),
        })
    }

    /// Sets the joint names, in palette order, the merged meshes of `figure` bind to.
    ///
    /// # Errors
    /// When `figure` is not `male` or `female`.
    #[wasm_bindgen(js_name = setRig)]
    pub fn set_rig(&mut self, figure: &str, joints: Vec<String>) -> Result<(), JsError> {
        self.rigs.insert(figure_of(figure)?, joints);
        Ok(())
    }

    /// Adds one decoded primitive of scene `entry`/`variant`: rest-space attributes as flat
    /// arrays, its skin's joint names, and its morph targets' names with their position (and,
    /// when given, normal) offsets concatenated in that order, and its authored levels of
    /// detail after lod0 (#1735): their indices concatenated, `level_counts` long each (empty where
    /// a level leaves it out, none without levels).
    #[wasm_bindgen(js_name = addPrimitive)]
    #[expect(
        clippy::too_many_arguments,
        reason = "one typed array per glTF attribute"
    )]
    pub fn add_primitive(
        &mut self,
        entry: &str,
        variant: &str,
        node: &str,
        material: &str,
        joint_names: Vec<String>,
        positions: &[f32],
        normals: &[f32],
        uvs: &[f32],
        joints: &[u16],
        weights: &[f32],
        indices: &[u32],
        target_names: Vec<String>,
        target_positions: &[f32],
        target_normals: &[f32],
        level_indices: &[u32],
        level_counts: &[u32],
    ) {
        let count = positions.len() / 3;
        let targets = target_names
            .into_iter()
            .enumerate()
            .map(|(i, name)| {
                let slice = |values: &[f32]| {
                    values
                        .get(i * count * 3..(i + 1) * count * 3)
                        .map(chunks::<3>)
                        .unwrap_or_default()
                };
                SourceTarget {
                    name,
                    positions: slice(target_positions),
                    normals: slice(target_normals),
                }
            })
            .collect();
        self.scenes
            .entry((entry.to_owned(), variant.to_owned()))
            .or_default()
            .primitives
            .push(SourcePrimitive {
                node: node.to_owned(),
                material: material.to_owned(),
                positions: chunks::<3>(positions),
                normals: chunks::<3>(normals),
                uvs: chunks::<2>(uvs),
                colors: Vec::new(),
                joints: joints.as_chunks::<4>().0.to_vec(),
                weights: chunks::<4>(weights),
                indices: indices.to_vec(),
                targets,
                joint_names,
                levels: level_counts
                    .iter()
                    .scan(0, |at, &count| {
                        let start = *at;
                        *at += count as usize;
                        Some(level_indices.get(start..*at).unwrap_or_default().to_vec())
                    })
                    .collect(),
            });
    }

    /// Whether scene `entry`/`variant` has been added.
    #[wasm_bindgen(js_name = hasScene)]
    #[must_use]
    pub fn has_scene(&self, entry: &str, variant: &str) -> bool {
        self.scenes
            .contains_key(&(entry.to_owned(), variant.to_owned()))
    }

    /// The garment scenes (`entry/variant`) `figure` wears for class `class` (its id; empty for
    /// the unclassed look) or the resident whose key it is (`Resident::key`, #1646) with the
    /// armour `drops` (catalog item ids) under the headwear `hat`
    /// (`class`, `wayfarer-hood`, `ranger-cap`,
    /// `ironcrest-helm`, `none`; undefined for anyone but the viewer). Empty when that look is
    /// or a drop is not in the library: the figure keeps its `humanoid-ranger-*` outfit.
    ///
    /// # Errors
    /// When `figure` is not `male` or `female`, or an item is missing from the library.
    #[wasm_bindgen(js_name = scenesFor)]
    pub fn scenes_for(
        &self,
        figure: &str,
        class: &str,
        drops: &[u32],
        hat: Option<String>,
    ) -> Result<Vec<String>, JsError> {
        let figure = figure_of(figure)?;
        let Some(worn) = worn(class, drops, hat.as_deref()) else {
            return Ok(Vec::new());
        };
        let resolved = garments::resolve(&self.library, figure, &worn, &BTreeMap::new())
            .map_err(|error| JsError::new(&error.to_string()))?;
        Ok(resolved
            .garments
            .iter()
            .map(|garment| format!("{}/{}", garment.entry, garment.variant))
            .collect())
    }

    /// Resolves and merges what `figure` wears (see [`Self::scenes_for`]) shaped by the morph
    /// weights `morphs` (JSON `{"build.heavy": 0.4, …}`), and holds the merge until
    /// [`Self::release`]. JSON `{"key", "merged", "hidden", "forcesOff", "parts": [{"family",
    /// "layer"}], "work": {…}}`, or `null` when the look is not in the library; `merged` is true
    /// when this call merged it (no other character wore it).
    ///
    /// # Errors
    /// When the figure has no rig, a scene is missing, or the merge cannot bind.
    pub fn dress(
        &mut self,
        figure: &str,
        class: &str,
        drops: &[u32],
        hat: Option<String>,
        morphs: &str,
    ) -> Result<Option<String>, JsError> {
        let figure = figure_of(figure)?;
        let Some(worn) = worn(class, drops, hat.as_deref()) else {
            return Ok(None);
        };
        let morphs: BTreeMap<String, f32> = serde_json::from_str(morphs)?;
        let resolved = garments::resolve(&self.library, figure, &worn, &morphs)
            .map_err(|error| JsError::new(&error.to_string()))?;
        let rig = self
            .rigs
            .get(&figure)
            .ok_or_else(|| JsError::new(&format!("no rig for {}", figure.body())))?;
        let key = resolved.key();
        let before = self.cache.work().merges;
        let scenes = &self.scenes;
        let merged = self
            .cache
            .get_or_merge(key, || {
                garments::merge(
                    &resolved,
                    rig,
                    |entry, variant| scenes.get(&(entry.to_owned(), variant.to_owned())),
                    None,
                    Grouping::Family,
                )
            })
            .map_err(|error| JsError::new(&error.to_string()))?;
        let fresh = self.cache.work().merges > before;
        let work = merged.work;
        let parts: Vec<serde_json::Value> = merged
            .parts
            .iter()
            .map(|part| serde_json::json!({ "family": part.family, "layer": part.layer }))
            .collect();
        self.held.insert(key, merged);
        Ok(Some(
            serde_json::json!({
                "key": key.to_string(),
                "merged": fresh,
                "hidden": resolved.hidden,
                "forcesOff": resolved.forces_off,
                "parts": parts,
                "work": {
                    "primitives": work.primitives,
                    "vertices": work.vertices,
                    "triangles": work.triangles,
                    "morphTerms": work.morph_terms,
                    "parts": work.parts,
                },
            })
            .to_string(),
        ))
    }

    /// Part `part` of merge `key`: `attribute` is `position`, `normal`, `tangent`, `uv`, `color`,
    /// `layer` or `weight` (floats), copied out once for the upload.
    ///
    /// # Errors
    /// When the merge is not held or has no such part or attribute.
    #[wasm_bindgen(js_name = partFloats)]
    pub fn part_floats(
        &self,
        key: &str,
        part: usize,
        attribute: &str,
    ) -> Result<Vec<f32>, JsError> {
        let part = self.part(key, part)?;
        Ok(match attribute {
            "position" => part.positions.as_flattened().to_vec(),
            "normal" => part.normals.as_flattened().to_vec(),
            "tangent" => part.tangents.as_flattened().to_vec(),
            "uv" => part.uvs.as_flattened().to_vec(),
            "color" => part.colors.as_flattened().to_vec(),
            "layer" => part.layers.clone(),
            "weight" => part.weights.as_flattened().to_vec(),
            other => return Err(JsError::new(&format!("no float attribute {other}"))),
        })
    }

    /// Part `part`'s joints (four per vertex, into the rig).
    ///
    /// # Errors
    /// When the merge is not held or has no such part.
    #[wasm_bindgen(js_name = partJoints)]
    pub fn part_joints(&self, key: &str, part: usize) -> Result<Vec<u16>, JsError> {
        Ok(self.part(key, part)?.joints.as_flattened().to_vec())
    }

    /// Part `part`'s triangle indices.
    ///
    /// # Errors
    /// When the merge is not held or has no such part.
    #[wasm_bindgen(js_name = partIndices)]
    pub fn part_indices(&self, key: &str, part: usize) -> Result<Vec<u32>, JsError> {
        Ok(self.part(key, part)?.indices.clone())
    }

    /// Part `part`'s levels of detail after lod0 (#1735): how many it has.
    ///
    /// # Errors
    /// When the merge is not held or has no such part.
    #[wasm_bindgen(js_name = partLevels)]
    pub fn part_levels(&self, key: &str, part: usize) -> Result<usize, JsError> {
        Ok(self.part(key, part)?.levels.len())
    }

    /// Part `part`'s triangle indices at level of detail `level` past lod0 (1 for lod1, #1735)
    /// over its vertices; empty where the level leaves it out.
    ///
    /// # Errors
    /// When the merge is not held or has no such part or level.
    #[wasm_bindgen(js_name = partLevelIndices)]
    pub fn part_level_indices(
        &self,
        key: &str,
        part: usize,
        level: usize,
    ) -> Result<Vec<u32>, JsError> {
        self.part(key, part)?
            .levels
            .get(level.wrapping_sub(1))
            .cloned()
            .ok_or_else(|| JsError::new(&format!("merge {key} part {part} has no level {level}")))
    }

    /// Lets the cache drop merge `key` once nothing else holds it (no character wears it).
    ///
    /// # Errors
    /// When `key` is not a key.
    pub fn release(&mut self, key: &str) -> Result<(), JsError> {
        self.held.remove(&key_of(key)?);
        self.cache.sweep();
        Ok(())
    }

    /// The cache's work so far: JSON `{"hits", "merges", "evictions", "cached"}`.
    #[must_use]
    pub fn work(&self) -> String {
        let work = self.cache.work();
        serde_json::json!({
            "hits": work.hits,
            "merges": work.merges,
            "evictions": work.evictions,
            "cached": self.cache.len(),
        })
        .to_string()
    }

    fn part(&self, key: &str, part: usize) -> Result<&garments::MergedPart, JsError> {
        self.held
            .get(&key_of(key)?)
            .and_then(|merged| merged.parts.get(part))
            .ok_or_else(|| JsError::new(&format!("merge {key} has no part {part}")))
    }
}

/// What `wearer` wears from the library with `drops` equipped under `hat`, or `None` when the
/// wearer or a drop is not in it: a player of the class `wearer` names (empty: unclassed) or
/// the resident whose key it is (`imported::Resident::key`, #1646).
fn worn(wearer: &str, drops: &[u32], hat: Option<&str>) -> Option<Vec<garments::Worn>> {
    let wearer = garments::items::Wearer::of_name(wearer)?;
    let hat = hat.map(Hat::of_name);
    garments::items::wearer_wardrobe(
        wearer,
        drops.iter().copied().map(mmorpg_core::ItemId::new),
        hat,
    )
}

/// The model scale every humanoid figure is drawn at for a collision `height` (#1332).
#[wasm_bindgen(js_name = figureScale)]
#[must_use]
pub fn figure_scale(height: f64) -> f64 {
    garments::figure_scale(height)
}

/// A generic body's levels of detail (asset-tooling #995, #1735), its descriptor's default
/// `lodChain` as the shared [`mmorpg_presentation::lod::body_lods`] reads it, for the page to
/// switch a dressed figure as a whole: JSON `{"radius", "centre", "minScreenSize", "maxBias"}`, per level
/// finest first its smallest projected size (before the preset's bias) and the largest bias
/// that draws it (null: every bias).
///
/// # Errors
/// When the descriptor is not JSON or has no default chain.
#[wasm_bindgen(js_name = bodyLodChain)]
pub fn body_lod_chain(descriptor: &str) -> Result<String, JsError> {
    let descriptor: serde_json::Value =
        serde_json::from_str(descriptor).map_err(|error| JsError::new(&error.to_string()))?;
    let chain = mmorpg_presentation::lod::body_lods(&descriptor, "default")
        .map_err(|error| JsError::new(&error))?;
    Ok(serde_json::json!({
        "radius": chain.radius,
        "centre": chain.centre,
        "minScreenSize": chain.levels.iter().map(|(_, min)| min).collect::<Vec<_>>(),
        "maxBias": (0..chain.levels.len()).map(|level| chain.max_bias.get(level)).collect::<Vec<_>>(),
    })
    .to_string())
}
