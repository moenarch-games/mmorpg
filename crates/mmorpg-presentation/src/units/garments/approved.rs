//! The one exact approved LOD revision of the dressed male Ranger (#1436, Atlas 6.3.i1436): the
//! welded figure asset-tooling built (asset-tooling#896) and a reviewer approved in the
//! Production Studio, integrated only by its bytes.
//!
//! [`record`] is `content/approved/humanoid.ranger.male.dressed/integration.json`: the studio task,
//! revision and review identity, the candidate's SHA-256s, the switch distances and the
//! composition it replaces. `levels.bin` beside it holds the levels' index arrays, the only part
//! of `lod1.glb` and `lod2.glb` the game ships (`content/approved/integrate.py` derives both from
//! the approved files and proves the levels are index-only). The clients fetch the welded LOD0
//! (`scripts/fetch-bundles.sh`) and hand its bytes to [`Approved::load`], which refuses any other
//! bytes: a figure without them keeps the library merge, the accepted content before this
//! integration.
//!
//! The approved figure replaces the library merge only for the exact composition it was built
//! from ([`Approved::dresses`]): the man's body wearing the seven Ranger garments, the regions they
//! hide hidden. Its garments then merge from the welded primitives, each zone keeping its texture
//! layer and colour, and every merged part carries its levels' indices over the same vertices
//! ([`super::MergedPart::levels`]); the body's visible parts take their levels by node
//! ([`Approved::body_levels`]). [`Record::level`] picks the level a figure draws at its camera
//! distance. Presentation only: collision, hit volumes, sockets and clips never change with a
//! level.

use super::{GarmentError, Resolved, SourcePrimitive, SourceScene, SourceTarget};
use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::sync::OnceLock;

/// The integration record both clients read.
pub const RECORD_JSON: &str =
    include_str!("../../../../../content/approved/humanoid.ranger.male.dressed/integration.json");
/// The approved levels' index arrays (`MMLODIX1`).
pub const LEVEL_INDICES: &[u8] =
    include_bytes!("../../../../../content/approved/humanoid.ranger.male.dressed/levels.bin");
/// Where `scripts/fetch-bundles.sh` puts the approved files under `characters/`.
pub const DIRECTORY: &str = "humanoid.ranger.male.dressed";

const MAGIC: &[u8; 8] = b"MMLODIX1";

/// The Production Studio revision the integration is bound to.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Studio {
    pub project: String,
    pub task: u64,
    pub revision: u64,
    /// The approved revision's review identity (SHA-256).
    pub identity: String,
    /// The reviewer actor the studio recorded for the approval.
    pub approved_by: String,
}

/// The candidate manifest the revision reviewed.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Candidate {
    pub manifest_sha256: String,
    pub candidate_sha256: String,
    /// `repository@revision` of the producer.
    pub producer: String,
    /// Where the fetch downloads `candidate.json` and `lod0.glb`.
    pub source_url: String,
}

/// One file, by path, SHA-256 and size.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Artifact {
    pub path: String,
    pub sha256: String,
    pub bytes: usize,
}

/// One lower level: its approved GLB's hash (its indices are in `levels.bin`), where it starts
/// and its triangles.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Level {
    pub artifact: String,
    pub sha256: String,
    pub switch_distance_m: f64,
    pub triangles: usize,
}

/// A garment of the composition: the library mesh, its entry and scene variant.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Garment {
    pub mesh: String,
    pub entry: String,
    pub variant: String,
}

/// A geometry source the candidate was built from, as the fetched bundles hold it.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Source {
    pub role: String,
    pub path: String,
    pub sha256: String,
}

/// `integration.json`.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Record {
    pub schema: String,
    pub asset: String,
    pub studio: Studio,
    pub candidate: Candidate,
    pub lod0: Artifact,
    pub levels: Vec<Level>,
    pub lod0_triangles: usize,
    pub lod0_vertices: usize,
    /// The vertical field of view the switch distances were measured on.
    pub camera_fov_degrees: f64,
    pub indices: Artifact,
    /// The body the figure is dressed on (`humanoid.body.male`).
    pub figure: String,
    pub garments: Vec<Garment>,
    /// The body's visible parts in the welded figure, by node.
    pub body: Vec<String>,
    /// The body regions the composition hides, sorted.
    pub hidden: Vec<String>,
    /// Per welded garment node (`<mesh>/<node>`), its primitives' material zones in order.
    pub zones: BTreeMap<String, Vec<String>>,
    pub sources: Vec<Source>,
}

/// The integration record compiled into both clients.
///
/// # Panics
/// Never for the committed record: a test parses it.
#[must_use]
pub fn record() -> &'static Record {
    static RECORD: OnceLock<Record> = OnceLock::new();
    RECORD.get_or_init(|| {
        serde_json::from_str(RECORD_JSON).expect("the committed integration record is valid")
    })
}

/// A level switch only happens this fraction past its distance ([`crate::lod::HYSTERESIS`]), so a
/// figure standing at a switch does not flicker between levels.
const HYSTERESIS: f64 = crate::lod::HYSTERESIS;

impl Record {
    /// The level (0 finest) a figure draws `distance` metres from the eye under a vertical field
    /// of view of `fov_y` radians. The switch distances hold the figure's projected size at the
    /// approved camera's field of view, so a narrower view keeps detail farther. `bias` scales
    /// them (1 as approved, above 1 keeps detail farther: the quality presets' LOD bias, #1383);
    /// `previous`, the level drawn last frame, adds hysteresis.
    #[must_use]
    pub fn level(&self, distance: f64, fov_y: f64, bias: f64, previous: Option<usize>) -> usize {
        let approved = (self.camera_fov_degrees.to_radians() / 2.).tan();
        let view = (fov_y / 2.).tan().max(1e-6);
        let scale = bias.max(0.) * approved / view;
        self.levels
            .iter()
            .enumerate()
            .take_while(|(index, level)| {
                let switch = level.switch_distance_m * scale;
                let switch = match previous {
                    Some(previous) if previous > *index => switch * (1. - HYSTERESIS),
                    Some(_) => switch * (1. + HYSTERESIS),
                    None => switch,
                };
                distance >= switch
            })
            .count()
    }

    /// Whether a figure in `resolved` is exactly the approved composition.
    #[must_use]
    pub fn dresses(&self, resolved: &Resolved) -> bool {
        if resolved.figure.body() != self.figure
            || resolved.garments.len() != self.garments.len()
            || resolved.hidden != self.hidden
        {
            return false;
        }
        resolved.garments.iter().all(|worn| {
            self.garments
                .iter()
                .any(|garment| garment.entry == worn.entry && garment.variant == worn.variant)
        })
    }
}

/// A body part's levels over its own vertices: per lower level, its indices.
#[derive(Clone, Debug, PartialEq)]
pub struct BodyLevels {
    pub vertices: usize,
    /// LOD0's index count, which the client's own decoding of the part must match.
    pub indices: usize,
    pub levels: Vec<Vec<u32>>,
}

/// The approved figure, loaded from its verified bytes.
#[derive(Debug)]
pub struct Approved {
    record: &'static Record,
    /// The welded garments by `(entry, variant)`, in the library scenes' node names.
    scenes: BTreeMap<(String, String), SourceScene>,
    /// The garments' skin: joint names and inverse bind matrices (column-major) in order.
    joints: Vec<String>,
    inverses: Vec<[f32; 16]>,
    body: BTreeMap<String, BodyLevels>,
}

/// The work one [`Approved::load`] did: what the levels hold.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ApprovedWork {
    pub primitives: usize,
    pub vertices: usize,
    /// Triangles per level, finest first.
    pub triangles: [usize; 3],
}

impl Approved {
    /// The approved figure from the welded LOD0 `lod0` and the committed level indices.
    ///
    /// # Errors
    /// [`GarmentError::Unapproved`] when `lod0` or the level indices are not the approved bytes,
    /// or their primitives do not agree with each other or the record: the clients then keep the
    /// library merge.
    pub fn load(lod0: &[u8]) -> Result<Self, GarmentError> {
        Self::load_with(record(), lod0, LEVEL_INDICES)
    }

    fn load_with(
        record: &'static Record,
        lod0: &[u8],
        levels: &[u8],
    ) -> Result<Self, GarmentError> {
        let refuse = |why: String| GarmentError::Unapproved(why);
        check(&record.lod0, lod0).map_err(refuse)?;
        check(&record.indices, levels).map_err(refuse)?;
        let (document, binary) = glb(lod0).map_err(refuse)?;
        let levels = parse_levels(levels).map_err(refuse)?;
        let gltf = Gltf {
            document: &document,
            binary,
        };
        let primitives = gltf.primitives().map_err(refuse)?;
        if levels.len() != record.levels.len()
            || levels.iter().any(|level| level.len() != primitives.len())
        {
            return Err(refuse(format!(
                "the level indices list {} levels of {} primitives, the welded figure {} primitives",
                levels.len(),
                levels.first().map_or(0, Vec::len),
                primitives.len()
            )));
        }
        let mut approved = Self {
            record,
            scenes: BTreeMap::new(),
            joints: Vec::new(),
            inverses: Vec::new(),
            body: BTreeMap::new(),
        };
        let mut triangles = vec![0_usize; levels.len() + 1];
        for (index, (node, mesh, ordinal, skin, primitive)) in primitives.iter().enumerate() {
            let own: Vec<Vec<u32>> = levels.iter().map(|level| level[index].clone()).collect();
            let decoded = gltf
                .primitive(node, mesh, primitive, *skin, own)
                .map_err(|why| refuse(format!("{node}: {why}")))?;
            triangles[0] += decoded.indices.len() / 3;
            for (total, level) in triangles[1..].iter_mut().zip(&decoded.levels) {
                *total += level.len() / 3;
            }
            if let Some((garment, source_node)) = node.split_once('/') {
                let worn = record
                    .garments
                    .iter()
                    .find(|worn| worn.mesh == garment)
                    .ok_or_else(|| refuse(format!("{node} is no garment of the record")))?;
                let zone = record
                    .zones
                    .get(node.as_str())
                    .and_then(|zones| zones.get(*ordinal))
                    .ok_or_else(|| refuse(format!("{node} has no zone for primitive {ordinal}")))?;
                if approved.joints.is_empty() {
                    let (joints, inverses) = gltf.skin(*skin).map_err(refuse)?;
                    approved.joints = joints;
                    approved.inverses = inverses;
                }
                approved
                    .scenes
                    .entry((worn.entry.clone(), worn.variant.clone()))
                    .or_default()
                    .primitives
                    .push(SourcePrimitive {
                        node: source_node.to_owned(),
                        material: zone.clone(),
                        ..decoded
                    });
            } else {
                approved.body.insert(
                    node.clone(),
                    BodyLevels {
                        vertices: decoded.positions.len(),
                        indices: decoded.indices.len(),
                        levels: decoded.levels,
                    },
                );
            }
        }
        let declared: Vec<usize> = std::iter::once(record.lod0_triangles)
            .chain(record.levels.iter().map(|level| level.triangles))
            .collect();
        if triangles != declared {
            return Err(refuse(format!(
                "the welded figure's levels hold {triangles:?} triangles, the record {declared:?}"
            )));
        }
        let missing: Vec<&str> = record
            .garments
            .iter()
            .filter(|garment| {
                !approved
                    .scenes
                    .contains_key(&(garment.entry.clone(), garment.variant.clone()))
            })
            .map(|garment| garment.mesh.as_str())
            .chain(
                record
                    .body
                    .iter()
                    .filter(|node| !approved.body.contains_key(node.as_str()))
                    .map(String::as_str),
            )
            .collect();
        if !missing.is_empty() {
            return Err(refuse(format!("the welded figure lacks {missing:?}")));
        }
        Ok(approved)
    }

    /// The integration record the figure was verified against.
    #[must_use]
    pub const fn record(&self) -> &'static Record {
        self.record
    }

    /// Whether a figure in `resolved` is drawn from the approved figure ([`Record::dresses`]).
    #[must_use]
    pub fn dresses(&self, resolved: &Resolved) -> bool {
        self.record.dresses(resolved)
    }

    /// The welded garment scene `entry`/`variant`, its primitives carrying their levels.
    #[must_use]
    pub fn scene(&self, entry: &str, variant: &str) -> Option<&SourceScene> {
        self.scenes.get(&(entry.to_owned(), variant.to_owned()))
    }

    /// The welded garments' skin: joint names and inverse bind matrices, column-major.
    #[must_use]
    pub fn skin(&self) -> (&[String], &[[f32; 16]]) {
        (&self.joints, &self.inverses)
    }

    /// The levels of the body's visible part `node` (`SuperHero_Male`, `body.hands`).
    #[must_use]
    pub fn body_levels(&self, node: &str) -> Option<&BodyLevels> {
        self.body.get(node)
    }

    /// What the levels hold, for the work evidence.
    #[must_use]
    pub fn work(&self) -> ApprovedWork {
        let garments = self.scenes.values().flat_map(|scene| &scene.primitives);
        let mut work = ApprovedWork::default();
        for primitive in garments {
            work.primitives += 1;
            work.vertices += primitive.positions.len();
            work.triangles[0] += primitive.indices.len() / 3;
            for (total, level) in work.triangles[1..].iter_mut().zip(&primitive.levels) {
                *total += level.len() / 3;
            }
        }
        for part in self.body.values() {
            work.primitives += 1;
            work.vertices += part.vertices;
            work.triangles[0] += part.indices / 3;
            for (total, level) in work.triangles[1..].iter_mut().zip(&part.levels) {
                *total += level.len() / 3;
            }
        }
        work
    }

    /// A merge key for `resolved` dressed from the approved figure: never the library merge's.
    #[must_use]
    pub fn key(&self, resolved: &Resolved) -> super::AppearanceKey {
        let salt = self
            .record
            .lod0
            .sha256
            .bytes()
            .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
                (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
            });
        super::AppearanceKey(resolved.key().0.rotate_left(29) ^ salt)
    }
}

/// Fails unless `bytes` are `artifact`'s: its size and SHA-256.
fn check(artifact: &Artifact, bytes: &[u8]) -> Result<(), String> {
    let digest: String = Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    if bytes.len() != artifact.bytes || digest != artifact.sha256 {
        return Err(format!(
            "{} is not the approved file: {} bytes with SHA-256 {digest}, approved {} bytes with {}",
            artifact.path,
            bytes.len(),
            artifact.bytes,
            artifact.sha256
        ));
    }
    Ok(())
}

/// A GLB's JSON document and binary chunk.
fn glb(bytes: &[u8]) -> Result<(Value, &[u8]), String> {
    let word = |at: usize| -> Result<usize, String> {
        bytes
            .get(at..at + 4)
            .and_then(|b| b.try_into().ok())
            .map(|b| u32::from_le_bytes(b) as usize)
            .ok_or_else(|| "a truncated GLB".to_owned())
    };
    if bytes.get(..4) != Some(b"glTF") {
        return Err("not a GLB".to_owned());
    }
    let length = word(12)?;
    let text = bytes.get(20..20 + length).ok_or("a truncated GLB")?;
    let document: Value = serde_json::from_slice(text).map_err(|e| e.to_string())?;
    let at = 20 + length;
    let size = word(at)?;
    let binary = bytes.get(at + 8..at + 8 + size).ok_or("a truncated GLB")?;
    Ok((document, binary))
}

/// `MMLODIX1` level indices: per lower level, per primitive, its indices.
fn parse_levels(bytes: &[u8]) -> Result<Vec<Vec<Vec<u32>>>, String> {
    let word = |at: usize| -> Result<usize, String> {
        bytes
            .get(at..at + 4)
            .and_then(|b| b.try_into().ok())
            .map(|b| u32::from_le_bytes(b) as usize)
            .ok_or_else(|| "truncated level indices".to_owned())
    };
    if bytes.get(..8) != Some(MAGIC) {
        return Err("the level indices are not MMLODIX1".to_owned());
    }
    let (levels, primitives) = (word(8)?, word(12)?);
    let counts = (0..levels * primitives)
        .map(|i| word(16 + 4 * i))
        .collect::<Result<Vec<_>, _>>()?;
    let mut at = 16 + 4 * levels * primitives;
    let mut out = Vec::with_capacity(levels);
    for level in counts.chunks(primitives.max(1)).take(levels) {
        let mut each = Vec::with_capacity(primitives);
        for &count in level {
            let span = bytes
                .get(at..at + 2 * count)
                .ok_or("truncated level indices")?;
            each.push(
                span.as_chunks::<2>()
                    .0
                    .iter()
                    .map(|pair| u32::from(u16::from_le_bytes(*pair)))
                    .collect(),
            );
            at += 2 * count;
        }
        out.push(each);
    }
    if at != bytes.len() {
        return Err("the level indices have trailing bytes".to_owned());
    }
    Ok(out)
}

/// A minimal reader of the welded figure: plain (optionally quantized, sparse) accessors only,
/// as asset-tooling's candidates store them.
struct Gltf<'a> {
    document: &'a Value,
    binary: &'a [u8],
}

/// One primitive in mesh order: its node, mesh, ordinal in the mesh, skin and glTF primitive.
type Located<'a> = (String, &'a Value, usize, usize, &'a Value);

impl<'a> Gltf<'a> {
    fn list(&self, name: &str) -> &'a [Value] {
        self.document[name].as_array().map_or(&[], Vec::as_slice)
    }

    /// Every primitive in mesh order, with the node drawing its mesh and that node's skin.
    fn primitives(&self) -> Result<Vec<Located<'a>>, String> {
        let meshes = self.list("meshes");
        let mut owners: BTreeMap<usize, (String, usize)> = BTreeMap::new();
        for node in self.list("nodes") {
            if let Some(mesh) = node["mesh"].as_u64() {
                let skin = node["skin"]
                    .as_u64()
                    .ok_or_else(|| format!("{} is not skinned", node["name"]))?;
                owners.entry(mesh as usize).or_insert((
                    node["name"].as_str().unwrap_or_default().to_owned(),
                    skin as usize,
                ));
            }
        }
        let mut out = Vec::new();
        for (index, mesh) in meshes.iter().enumerate() {
            let (node, skin) = owners
                .get(&index)
                .cloned()
                .ok_or_else(|| format!("mesh {index} is drawn by no node"))?;
            for (ordinal, primitive) in mesh["primitives"]
                .as_array()
                .into_iter()
                .flatten()
                .enumerate()
            {
                out.push((node.clone(), mesh, ordinal, skin, primitive));
            }
        }
        Ok(out)
    }

    /// Skin `index`: its joints' names and inverse bind matrices.
    fn skin(&self, index: usize) -> Result<(Vec<String>, Vec<[f32; 16]>), String> {
        let skin = &self.list("skins").get(index).ok_or("a missing skin")?;
        let nodes = self.list("nodes");
        let joints = skin["joints"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|joint| {
                joint
                    .as_u64()
                    .and_then(|joint| nodes.get(joint as usize))
                    .and_then(|node| node["name"].as_str())
                    .map(str::to_owned)
                    .ok_or_else(|| "an unnamed joint".to_owned())
            })
            .collect::<Result<Vec<_>, _>>()?;
        let inverses = match skin["inverseBindMatrices"].as_u64() {
            Some(accessor) => self
                .floats(accessor as usize, 16)?
                .as_chunks::<16>()
                .0
                .to_vec(),
            None => vec![IDENTITY; joints.len()],
        };
        Ok((joints, inverses))
    }

    /// Decodes one primitive as the merge reads it (`COLOR_0` left out, as the library garments'
    /// decoders leave it), with its lower levels' indices checked against its vertices.
    fn primitive(
        &self,
        node: &str,
        mesh: &Value,
        primitive: &Value,
        skin: usize,
        levels: Vec<Vec<u32>>,
    ) -> Result<SourcePrimitive, String> {
        let attribute = |name: &str| primitive["attributes"][name].as_u64().map(|a| a as usize);
        let vec3 = |values: Vec<f32>| chunks::<3>(&values);
        let positions = vec3(self.floats(attribute("POSITION").ok_or("no POSITION")?, 3)?);
        let count = positions.len();
        let normals = attribute("NORMAL")
            .map(|a| self.floats(a, 3).map(vec3))
            .transpose()?
            .unwrap_or_default();
        let uvs = chunks::<2>(
            &attribute("TEXCOORD_0")
                .map(|a| self.floats(a, 2))
                .transpose()?
                .unwrap_or_default(),
        );
        let joints = attribute("JOINTS_0")
            .map(|a| self.integers(a, 4))
            .transpose()?
            .unwrap_or_default()
            .as_chunks::<4>()
            .0
            .iter()
            .map(|quad| quad.map(|joint| u16::try_from(joint).unwrap_or_default()))
            .collect();
        let weights = chunks::<4>(
            &attribute("WEIGHTS_0")
                .map(|a| self.floats(a, 4))
                .transpose()?
                .unwrap_or_default(),
        );
        let indices = match primitive["indices"].as_u64() {
            Some(accessor) => self.integers(accessor as usize, 1)?,
            None => (0..u32::try_from(count).map_err(|e| e.to_string())?).collect(),
        };
        let names: Vec<String> = mesh["extras"]["targetNames"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect();
        let targets = primitive["targets"]
            .as_array()
            .into_iter()
            .flatten()
            .enumerate()
            .map(|(index, target)| {
                let read = |name: &str| -> Result<Vec<[f32; 3]>, String> {
                    target[name]
                        .as_u64()
                        .map(|a| self.floats(a as usize, 3).map(vec3))
                        .transpose()
                        .map(Option::unwrap_or_default)
                };
                Ok(SourceTarget {
                    name: names
                        .get(index)
                        .cloned()
                        .ok_or_else(|| format!("morph target {index} has no name"))?,
                    positions: read("POSITION")?,
                    normals: read("NORMAL")?,
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        for level in std::iter::once(&indices).chain(&levels) {
            if level.len() % 3 != 0 || level.iter().any(|&i| i as usize >= count) {
                return Err("a level's indices do not fit its vertices".to_owned());
            }
        }
        let (joint_names, _) = self.skin(skin)?;
        Ok(SourcePrimitive {
            node: node.to_owned(),
            material: String::new(),
            positions,
            normals,
            uvs,
            colors: Vec::new(),
            joints,
            weights,
            indices,
            targets,
            joint_names,
            levels,
        })
    }

    /// Accessor `index`'s elements of `width` components as floats: normalized integers
    /// scaled to their range (glTF), others as they are; a sparse accessor's listed elements
    /// replace its base's.
    fn floats(&self, index: usize, width: usize) -> Result<Vec<f32>, String> {
        self.elements(index, width, |kind, bytes, normalized| {
            let value = read_component(kind, bytes);
            if !normalized {
                return value;
            }
            match kind {
                5120 => (value / 127.).max(-1.),
                5121 => value / 255.,
                5122 => (value / 32767.).max(-1.),
                5123 => value / 65535.,
                _ => value,
            }
        })
    }

    /// Accessor `index`'s elements as unsigned integers (indices, joints).
    fn integers(&self, index: usize, width: usize) -> Result<Vec<u32>, String> {
        let values = self.elements(index, width, |kind, bytes, _| read_component(kind, bytes))?;
        Ok(values.into_iter().map(|value| value as u32).collect())
    }

    fn elements(
        &self,
        index: usize,
        width: usize,
        read: impl Fn(u64, &[u8], bool) -> f32,
    ) -> Result<Vec<f32>, String> {
        let accessor = self
            .list("accessors")
            .get(index)
            .ok_or("a missing accessor")?;
        let kind = accessor["componentType"].as_u64().unwrap_or_default();
        let size = component_size(kind).ok_or("an unknown component type")?;
        let components = match accessor["type"].as_str() {
            Some("SCALAR") => 1,
            Some("VEC2") => 2,
            Some("VEC3") => 3,
            Some("VEC4") => 4,
            Some("MAT4") => 16,
            _ => return Err("an unknown accessor type".to_owned()),
        };
        if components != width {
            return Err(format!(
                "accessor {index} has {components} components, not {width}"
            ));
        }
        let count = accessor["count"].as_u64().unwrap_or_default() as usize;
        let normalized = accessor["normalized"].as_bool().unwrap_or(false);
        let element = size * components;
        let mut out = vec![0_f32; count * components];
        if let Some(view) = accessor["bufferView"].as_u64() {
            let (start, stride) = self.view(view as usize, accessor["byteOffset"].as_u64())?;
            let stride = stride.unwrap_or(element);
            for i in 0..count {
                let at = start + i * stride;
                let bytes = self
                    .binary
                    .get(at..at + element)
                    .ok_or("an accessor outside its buffer")?;
                for c in 0..components {
                    out[i * components + c] =
                        read(kind, &bytes[c * size..(c + 1) * size], normalized);
                }
            }
        }
        if let Some(sparse) = accessor.get("sparse") {
            let listed = sparse["count"].as_u64().unwrap_or_default() as usize;
            let where_kind = sparse["indices"]["componentType"]
                .as_u64()
                .unwrap_or_default();
            let where_size = component_size(where_kind).ok_or("an unknown sparse index type")?;
            let (at_indices, _) = self.view(
                sparse["indices"]["bufferView"]
                    .as_u64()
                    .ok_or("a sparse view")? as usize,
                sparse["indices"]["byteOffset"].as_u64(),
            )?;
            let (at_values, _) = self.view(
                sparse["values"]["bufferView"]
                    .as_u64()
                    .ok_or("a sparse view")? as usize,
                sparse["values"]["byteOffset"].as_u64(),
            )?;
            for k in 0..listed {
                let at = at_indices + k * where_size;
                let target = read_component(
                    where_kind,
                    self.binary
                        .get(at..at + where_size)
                        .ok_or("a sparse index outside its buffer")?,
                ) as usize;
                if target >= count {
                    return Err("a sparse index outside its accessor".to_owned());
                }
                let at = at_values + k * element;
                let bytes = self
                    .binary
                    .get(at..at + element)
                    .ok_or("a sparse value outside its buffer")?;
                for c in 0..components {
                    out[target * components + c] =
                        read(kind, &bytes[c * size..(c + 1) * size], normalized);
                }
            }
        }
        Ok(out)
    }

    /// Buffer view `index`'s start (plus `offset`) and stride.
    fn view(&self, index: usize, offset: Option<u64>) -> Result<(usize, Option<usize>), String> {
        let view = self
            .list("bufferViews")
            .get(index)
            .ok_or("a missing buffer view")?;
        if view["buffer"].as_u64().unwrap_or_default() != 0 {
            return Err("a view outside the GLB's binary chunk".to_owned());
        }
        let start = view["byteOffset"].as_u64().unwrap_or_default() + offset.unwrap_or_default();
        Ok((
            start as usize,
            view["byteStride"].as_u64().map(|stride| stride as usize),
        ))
    }
}

const IDENTITY: [f32; 16] = [
    1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1.,
];

const fn component_size(kind: u64) -> Option<usize> {
    match kind {
        5120 | 5121 => Some(1),
        5122 | 5123 => Some(2),
        5125 | 5126 => Some(4),
        _ => None,
    }
}

#[allow(clippy::cast_precision_loss)]
fn read_component(kind: u64, bytes: &[u8]) -> f32 {
    match (kind, bytes) {
        (5120, [b]) => f32::from(*b as i8),
        (5121, [b]) => f32::from(*b),
        (5122, [a, b]) => f32::from(i16::from_le_bytes([*a, *b])),
        (5123, [a, b]) => f32::from(u16::from_le_bytes([*a, *b])),
        (5125, [a, b, c, d]) => u32::from_le_bytes([*a, *b, *c, *d]) as f32,
        (5126, [a, b, c, d]) => f32::from_le_bytes([*a, *b, *c, *d]),
        _ => 0.,
    }
}

/// `values` as `N`-component elements.
fn chunks<const N: usize>(values: &[f32]) -> Vec<[f32; N]> {
    values.as_chunks::<N>().0.to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::units::imported::Figure;

    #[test]
    fn the_committed_record_and_level_indices_agree() {
        let record = record();
        assert_eq!(record.schema, "mmorpg-approved-figure/1");
        assert_eq!(record.asset, "humanoid.ranger.male.dressed");
        assert_eq!(record.garments.len(), 7);
        assert!(check(&record.indices, LEVEL_INDICES).is_ok());
        let levels = parse_levels(LEVEL_INDICES).expect("the committed levels parse");
        assert_eq!(levels.len(), record.levels.len());
        for (level, declared) in levels.iter().zip(&record.levels) {
            let triangles: usize = level.iter().map(|indices| indices.len() / 3).sum();
            assert_eq!(triangles, declared.triangles);
        }
        // A bit changed anywhere is not the approved file.
        let mut tampered = LEVEL_INDICES.to_vec();
        tampered[100] ^= 1;
        assert!(check(&record.indices, &tampered).is_err());
    }

    #[test]
    fn the_fetched_figure_merges_its_garments_with_their_levels() {
        let Some(lod0) =
            crate::fetched_bundles::read_bytes(&format!("characters/{DIRECTORY}/lod0.glb"))
        else {
            return;
        };
        let approved = Approved::load(&lod0).expect("the fetched figure is the approved one");
        let work = approved.work();
        let record = approved.record();
        assert_eq!(work.vertices, record.lod0_vertices);
        assert_eq!(
            work.triangles,
            [
                record.lod0_triangles,
                record.levels[0].triangles,
                record.levels[1].triangles
            ]
        );
        let tunic = approved
            .scene("humanoid-clothing.ranger.tunic", "male")
            .expect("the tunic");
        let zones: Vec<&str> = tunic
            .primitives
            .iter()
            .map(|primitive| primitive.material.as_str())
            .collect();
        assert_eq!(zones, ["cloth", "leather", "cloth", "leather", "metal"]);
        assert!(tunic.primitives.iter().all(|p| p.levels.len() == 2));
        assert_eq!(approved.skin().0.len(), approved.skin().1.len());
        let face = approved.body_levels("SuperHero_Male").expect("the head");
        assert!(face.levels[1].len() < face.levels[0].len() && face.levels[0].len() < face.indices);
        // The merge carries every level over the same vertices, a third of the triangles at lod2.
        let manifest: Value = serde_json::from_str(
            &crate::fetched_bundles::read("characters/humanoid.clothing/manifest.json")
                .expect("the garment library is fetched with the figure"),
        )
        .expect("the kit manifest is JSON");
        let descriptor = manifest["assets"]
            .as_array()
            .into_iter()
            .flatten()
            .flat_map(|asset| asset["attachments"].as_array().into_iter().flatten())
            .find(|attachment| attachment["name"] == "humanoid-clothing-descriptor")
            .and_then(|attachment| attachment["path"].as_str())
            .expect("the kit names its descriptor");
        let library = super::super::Library::parse(
            &crate::fetched_bundles::read(&format!("characters/humanoid.clothing/{descriptor}"))
                .expect("the descriptor is fetched with the kit"),
        )
        .expect("a valid descriptor");
        let worn = super::super::items::wardrobe(&super::super::items::RANGER_OUTFIT, [], None)
            .expect("the Ranger outfit");
        let resolved = super::super::resolve(&library, Figure::Male, &worn, &BTreeMap::new())
            .expect("resolves");
        assert!(approved.dresses(&resolved));
        let (joints, _) = approved.skin();
        let merged = super::super::merge(
            &resolved,
            joints,
            |entry, variant| approved.scene(entry, variant),
            None,
            super::super::Grouping::Family,
        )
        .expect("merges");
        let vertices: usize = merged.parts.iter().map(|part| part.positions.len()).sum();
        let triangles = |level: Option<usize>| -> usize {
            merged
                .parts
                .iter()
                .map(|part| level.map_or(&part.indices, |l| &part.levels[l]).len() / 3)
                .sum()
        };
        let garments = record.lod0_vertices
            - record
                .body
                .iter()
                .map(|node| approved.body_levels(node).map_or(0, |part| part.vertices))
                .sum::<usize>();
        assert_eq!(
            vertices, garments,
            "the merge copies the welded vertices once"
        );
        assert!(
            triangles(Some(1)) * 5 < triangles(None) * 2,
            "lod2 is under 40 % of lod0"
        );
        // A figure in another look keeps the library merge.
        let hoodless = super::super::items::wardrobe(
            &super::super::items::RANGER_OUTFIT,
            [],
            Some(Some(crate::units::imported::Hat::Helm)),
        )
        .expect("the Ranger outfit under the helm");
        let other = super::super::resolve(&library, Figure::Male, &hoodless, &BTreeMap::new())
            .expect("resolves");
        assert!(!approved.dresses(&other));
        // One changed byte is not the approved figure.
        let mut tampered = lod0;
        let last = tampered.len() - 1;
        tampered[last] ^= 1;
        assert!(matches!(
            Approved::load(&tampered),
            Err(GarmentError::Unapproved(_))
        ));
    }

    #[test]
    fn other_bytes_are_refused_before_anything_is_decoded() {
        let refused = Approved::load(b"glTF not the approved figure").unwrap_err();
        assert!(matches!(refused, GarmentError::Unapproved(_)), "{refused}");
    }

    #[test]
    fn levels_switch_at_the_approved_distances_with_hysteresis_and_bias() {
        let record = record();
        let fov = record.camera_fov_degrees.to_radians();
        assert_eq!(record.level(3.5, fov, 1., None), 0);
        assert_eq!(record.level(15., fov, 1., None), 1);
        assert_eq!(record.level(34.9, fov, 1., None), 1);
        assert_eq!(record.level(35., fov, 1., None), 2);
        // A figure at a switch keeps the level it had.
        assert_eq!(record.level(15.5, fov, 1., Some(0)), 0);
        assert_eq!(record.level(14.5, fov, 1., Some(1)), 1);
        assert_eq!(record.level(13., fov, 1., Some(1)), 0);
        // A narrower view or a higher bias keeps detail farther.
        assert_eq!(record.level(20., fov / 2., 1., None), 0);
        assert_eq!(record.level(20., fov, 2., None), 0);
        assert_eq!(record.level(20., fov, 0.5, None), 2);
    }
}
