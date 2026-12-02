//! The garment library's runtime path for the browser (#1332, #1338 e): the shared resolver,
//! merge and cache of `mmorpg_presentation::units::garments`, over primitives the page decoded
//! with three.js. The page registers each garment scene's primitives once, then asks
//! [`GarmentWardrobe::dress`] for an appearance and uploads each merged part's arrays once per
//! [`AppearanceKey`]; identical outfits share them. Presentation only.

use mmorpg_core::PlayerClass;
use mmorpg_presentation::units::garments::approved::Approved;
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
    /// The approved dressed Ranger LOD figure (#1436), once its verified bytes were handed over.
    approved: Option<Approved>,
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
            approved: None,
        })
    }

    /// Hands over the fetched welded LOD0 of the approved dressed Ranger (#1436): checked against
    /// the integration record compiled in, then used for every figure in exactly that look. JSON
    /// `{"asset", "studio": {task, revision, identity}, "body": [nodes], "skin": {joints,
    /// inverses}, "work": {vertices, triangles}}`.
    ///
    /// # Errors
    /// When the bytes are not the approved ones: the page keeps the library merge.
    #[wasm_bindgen(js_name = setApproved)]
    pub fn set_approved(&mut self, lod0: &[u8]) -> Result<String, JsError> {
        let approved = Approved::load(lod0).map_err(|error| JsError::new(&error.to_string()))?;
        let record = approved.record();
        let (joints, inverses) = approved.skin();
        let work = approved.work();
        let summary = serde_json::json!({
            "asset": record.asset,
            "studio": {
                "task": record.studio.task,
                "revision": record.studio.revision,
                "identity": record.studio.identity,
            },
            "body": record.body,
            "skin": { "joints": joints, "inverses": inverses.as_flattened() },
            "work": { "vertices": work.vertices, "triangles": work.triangles },
        });
        self.approved = Some(approved);
        Ok(summary.to_string())
    }

    /// Level `level` (1 or coarser) of the approved body part `node`: its indices over the part's
    /// own vertices, and in front of them LOD0's index count, which the page's decoding of the
    /// part must match.
    ///
    /// # Errors
    /// Before [`Self::set_approved`], or for a part or level the figure does not have.
    #[wasm_bindgen(js_name = approvedBodyLevel)]
    pub fn approved_body_level(&self, node: &str, level: usize) -> Result<Vec<u32>, JsError> {
        let part = self
            .approved
            .as_ref()
            .and_then(|approved| approved.body_levels(node))
            .ok_or_else(|| JsError::new(&format!("the approved figure has no part {node}")))?;
        let indices = level
            .checked_sub(1)
            .and_then(|level| part.levels.get(level))
            .ok_or_else(|| JsError::new(&format!("{node} has no level {level}")))?;
        Ok(
            std::iter::once(u32::try_from(part.indices).unwrap_or(u32::MAX))
                .chain(indices.iter().copied())
                .collect(),
        )
    }

    /// The levels a frame's approved figures draw, one call per frame (#1436): per figure its
    /// camera `distances` (metres) and the level it drew last frame (`previous`, 255 for none),
    /// under a vertical field of view of `fov_y` radians and the LOD `bias` (1 as approved).
    #[wasm_bindgen(js_name = approvedLevels)]
    #[must_use]
    pub fn approved_levels(
        &self,
        distances: &[f64],
        previous: &[u8],
        fov_y: f64,
        bias: f64,
    ) -> Vec<u8> {
        let record = garments::approved::record();
        distances
            .iter()
            .enumerate()
            .map(|(i, &distance)| {
                let previous = previous.get(i).copied().filter(|&level| level != u8::MAX);
                let level = record.level(distance, fov_y, bias, previous.map(usize::from));
                u8::try_from(level).unwrap_or(u8::MAX - 1)
            })
            .collect()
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
    /// when given, normal) offsets concatenated in that order.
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
                levels: Vec::new(),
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
    /// the unclassed look) with the armour `drops` (catalog item ids) under the headwear `hat`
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
        // The approved dressed Ranger (#1436) for exactly its look; the library merge otherwise.
        let approved = self
            .approved
            .as_ref()
            .filter(|approved| approved.dresses(&resolved));
        let rig = match approved {
            Some(approved) => approved.skin().0,
            None => self
                .rigs
                .get(&figure)
                .ok_or_else(|| JsError::new(&format!("no rig for {}", figure.body())))?,
        };
        let key = approved.map_or_else(|| resolved.key(), |approved| approved.key(&resolved));
        let before = self.cache.work().merges;
        let scenes = &self.scenes;
        let merged = self
            .cache
            .get_or_merge(key, || {
                garments::merge(
                    &resolved,
                    rig,
                    |entry, variant| match approved {
                        Some(approved) => approved.scene(entry, variant),
                        None => scenes.get(&(entry.to_owned(), variant.to_owned())),
                    },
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
            .map(|part| {
                serde_json::json!({ "family": part.family, "layer": part.layer, "levels": part.levels.len() })
            })
            .collect();
        self.held.insert(key, merged);
        Ok(Some(
            serde_json::json!({
                "key": key.to_string(),
                "merged": fresh,
                "approved": approved.is_some(),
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

    /// Part `part`'s level `level` (1 or coarser, #1436): its triangle indices over the same
    /// vertices.
    ///
    /// # Errors
    /// When the merge is not held or the part has no such level.
    #[wasm_bindgen(js_name = partLevelIndices)]
    pub fn part_level_indices(
        &self,
        key: &str,
        part: usize,
        level: usize,
    ) -> Result<Vec<u32>, JsError> {
        level
            .checked_sub(1)
            .and_then(|level| self.part(key, part).ok()?.levels.get(level).cloned())
            .ok_or_else(|| JsError::new(&format!("merge {key} part {part} has no level {level}")))
    }

    /// Whether `figure` of class `class` with `drops` under `hat` is the approved figure's exact
    /// look (#1436): it then waits for the approved figure rather than the library's scenes.
    ///
    /// # Errors
    /// When `figure` is not `male` or `female`, or an item is missing from the library.
    #[wasm_bindgen(js_name = approvedLook)]
    pub fn approved_look(
        &self,
        figure: &str,
        class: &str,
        drops: &[u32],
        hat: Option<String>,
    ) -> Result<bool, JsError> {
        let figure = figure_of(figure)?;
        let Some(worn) = worn(class, drops, hat.as_deref()) else {
            return Ok(false);
        };
        let resolved = garments::resolve(&self.library, figure, &worn, &BTreeMap::new())
            .map_err(|error| JsError::new(&error.to_string()))?;
        Ok(garments::approved::record().dresses(&resolved))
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

/// What a player of class `class` (empty: unclassed) wears from the library with `drops`
/// equipped under `hat`, or `None` when the class or a drop is not in it.
fn worn(class: &str, drops: &[u32], hat: Option<&str>) -> Option<Vec<garments::Worn>> {
    let class = if class.is_empty() {
        None
    } else {
        Some(
            (0..=u8::MAX)
                .map_while(PlayerClass::from_code)
                .find(|candidate| candidate.name().eq_ignore_ascii_case(class))?,
        )
    };
    let hat = hat.map(Hat::of_name);
    garments::items::player_wardrobe(
        class,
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
