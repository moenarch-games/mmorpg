//! Players dressed from the garment library in the native client (#1332, #1338 e): the man's
//! generic body in underwear wearing the shared wardrobe's merge
//! (`mmorpg_presentation::units::garments`), as the browser draws him. The garment scenes are
//! decoded into the shared [`SourceScene`]s once; each resolved appearance is merged once (the
//! [`AppearanceCache`]) into a [`Model`] that keeps the body's skeleton, clips and sockets, the
//! body regions the garments cover dropped and one primitive per material family and texture
//! layer added. render-engine samples one 2D texture per draw, so the native merge groups by
//! family and layer ([`Grouping::FamilyLayer`]); the browser draws a family's layers in one
//! draw from its texture array. Without the body or the kit, players keep the Ranger figure.

use super::{
    Color3, DrawTexture, FigureLods, Kind, LevelIndices, M4, MaterialMap, Model, Primitive,
    bundle_glb, decode_glb_image, linear_texture_data, next_texture_id, ranger_clips,
    ranger_secondary, srgb, texture_data,
};
use mmorpg_core::ItemId;
use mmorpg_presentation::units::appearance::PlayerLook;
use mmorpg_presentation::units::face;
use mmorpg_presentation::units::garments::items::Wearer;
use mmorpg_presentation::units::garments::{
    self, AppearanceCache, Grouping, Library, SourcePrimitive, SourceScene, SourceTarget,
};
use mmorpg_presentation::units::imported::{Figure, Hat};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

/// The man's body entry and its files, embedded by `build.rs`; `BODY` is empty without it.
mod body_bundle {
    include!(concat!(env!("OUT_DIR"), "/body_bundle.rs"));
}

/// The garment library's entries and resources, embedded when fetched; empty otherwise.
mod clothing_bundle {
    include!(concat!(env!("OUT_DIR"), "/clothing_bundle.rs"));
}

/// The garment library's `humanoid-clothing-descriptor`; empty when it was not fetched.
mod clothing_descriptor {
    include!(concat!(env!("OUT_DIR"), "/clothing_descriptor.rs"));
}

/// The garment library, None when it or the body was not fetched before the build.
fn library() -> Option<&'static Library> {
    static LIBRARY: OnceLock<Option<Library>> = OnceLock::new();
    LIBRARY
        .get_or_init(|| {
            let text = clothing_descriptor::DESCRIPTOR;
            (!text.is_empty() && !body_bundle::BODY.is_empty()).then(|| {
                Library::parse(text).expect("the embedded garment library descriptor is valid")
            })
        })
        .as_ref()
}

/// Whether the garment library and the man's body were fetched before the build: without them
/// residents keep their presets on the Ranger figures (#1646).
pub(in crate::presentation) fn available() -> bool {
    library().is_some()
}

/// The woman's body entry, her own hair and their files (#1371); `BODY` is empty without it.
mod female_body_bundle {
    include!(concat!(env!("OUT_DIR"), "/female_body_bundle.rs"));
}

/// One generic body's embedded bundle.
struct Bundle {
    body: &'static str,
    appearance: &'static str,
    sockets: &'static str,
    /// The hair the body authors itself (the woman's), `(entry, glTF path)`.
    hair: &'static [(&'static str, &'static str)],
    /// The painted head skins' glTF path (#1373: the man's stubble), empty without them.
    head_skin: &'static str,
    /// The complexion's glTF path (#1372: irises and overlays), empty without it.
    complexion: &'static str,
    /// Its levels of detail's glTF path and chain (asset-tooling #995, #1735), empty without them.
    lods: &'static str,
    lod_chain: &'static str,
    files: fn() -> crate::bundled::Files,
}

const fn bundle(figure: Figure) -> Bundle {
    match figure {
        Figure::Male => Bundle {
            body: body_bundle::BODY,
            appearance: body_bundle::APPEARANCE,
            sockets: body_bundle::SOCKETS,
            hair: body_bundle::HAIR,
            head_skin: body_bundle::HEAD_SKIN,
            complexion: body_bundle::COMPLEXION,
            lods: body_bundle::LODS,
            lod_chain: body_bundle::LOD_CHAIN,
            files: body_bundle::files,
        },
        Figure::Female => Bundle {
            body: female_body_bundle::BODY,
            appearance: female_body_bundle::APPEARANCE,
            sockets: female_body_bundle::SOCKETS,
            hair: female_body_bundle::HAIR,
            head_skin: female_body_bundle::HEAD_SKIN,
            complexion: female_body_bundle::COMPLEXION,
            lods: female_body_bundle::LODS,
            lod_chain: female_body_bundle::LOD_CHAIN,
            files: female_body_bundle::files,
        },
    }
}

/// `figure`'s body `humanoid-appearance`: eyebrows, tints, face options and physique controls.
pub(in crate::presentation) fn descriptor(figure: Figure) -> &'static serde_json::Value {
    static DESCRIPTORS: [OnceLock<serde_json::Value>; 2] = [const { OnceLock::new() }; 2];
    DESCRIPTORS[figure as usize]
        .get_or_init(|| serde_json::from_str(bundle(figure).appearance).unwrap_or_default())
}

/// `figure`'s body `humanoid-sockets`: where its weapons, headwear and hair sit (#1371).
pub(in crate::presentation) fn sockets(figure: Figure) -> Option<&'static serde_json::Value> {
    static SOCKETS: [OnceLock<Option<serde_json::Value>>; 2] = [const { OnceLock::new() }; 2];
    SOCKETS[figure as usize]
        .get_or_init(|| serde_json::from_str(bundle(figure).sockets).ok())
        .as_ref()
}

/// The scale `figure`'s held and carried items take about their grips (#1371): the shared
/// `appearance::held_item_scale` of the body's descriptor, so they keep the man's world size on
/// the woman's body, drawn at the one player stature. 1 for the man.
pub(in crate::presentation) fn held_scale(figure: Figure) -> f32 {
    match figure {
        Figure::Male => 1.,
        Figure::Female => {
            mmorpg_presentation::units::appearance::held_item_scale(descriptor(figure))
        }
    }
}

/// The embedded files of `figure`'s body bundle.
pub(in crate::presentation) fn body_files(figure: Figure) -> crate::bundled::Files {
    (bundle(figure).files)()
}

/// The glTF path of the hair `entry` `figure`'s body authors itself (the woman's long hair).
pub(in crate::presentation) fn body_hair(figure: Figure, entry: &str) -> Option<&'static str> {
    bundle(figure)
        .hair
        .iter()
        .find(|(key, _)| *key == entry)
        .map(|(_, path)| *path)
}

/// `figure`'s generic body with its figure's shared clips, cloth chains and sockets, imported
/// once; None when its release was not fetched. The man plays the Ranger's clips, the woman the
/// female figure's (#1371), both by joint name on the one humanoid rig.
fn body(figure: Figure) -> Option<&'static Model> {
    static BODIES: [OnceLock<Option<Model>>; 2] = [const { OnceLock::new() }; 2];
    // A page fetches a body once a player needs it (#1470): until then there is none to wear.
    if BODIES[figure as usize].get().is_none()
        && !bundle(figure).body.is_empty()
        && !(body_files(figure).ready(bundle(figure).body)
            & (bundle(figure).lods.is_empty() || body_files(figure).ready(bundle(figure).lods)))
    {
        return None;
    }
    BODIES[figure as usize]
        .get_or_init(|| {
            let bundle = bundle(figure);
            if bundle.body.is_empty() {
                return None;
            }
            let (clips, secondary) = match figure {
                Figure::Male => (ranger_clips(), ranger_secondary()),
                Figure::Female => (
                    super::residents::clips(figure),
                    super::residents::secondary(figure),
                ),
            };
            let mut body = Model::parse_with_clips(
                &bundle_glb(bundle.body, (bundle.files)()),
                Kind::Ranger.clips().idle,
                Some(clips),
                false,
            )
            .expect("the embedded body is valid glTF")
            .with_secondary(secondary);
            // Both player bodies stand at the one player stature (#1370): the woman's is lifted by one
            // over her `ofMale`, and her held items take it back ([`held_scale`]).
            body.lift = 1. / held_scale(figure);
            Some(match figure_lods(&bundle) {
                Some((lods, levels)) => body.with_levels(lods, &levels),
                None => body,
            })
        })
        .as_ref()
}

/// A body's levels of detail (asset-tooling #995, #1735): its chain, from its default variant's
/// `lodChain`, and its levels' indices; None (logged) without them, when every figure on it
/// draws at lod0.
fn figure_lods(bundle: &Bundle) -> Option<(&'static FigureLods, LevelIndices)> {
    if bundle.lods.is_empty() {
        return None;
    }
    let chain = serde_json::from_str::<serde_json::Value>(bundle.lod_chain)
        .map_err(|error| error.to_string())
        .and_then(|descriptor| mmorpg_presentation::lod::body_lods(&descriptor, "default"));
    let chain = match chain {
        Ok(chain) => chain,
        Err(error) => {
            eprintln!("The body's levels of detail are not drawn: {error}");
            return None;
        }
    };
    let levels = LevelIndices::parse(&bundle_glb(bundle.lods, (bundle.files)()))?;
    Some((Box::leak(Box::new(FigureLods { chain })), levels))
}

/// The linear colour of `figure`'s hair tint `tint` (`tint.brown`).
pub(in crate::presentation) fn tint_colour(figure: Figure, tint: &str) -> Option<[f32; 3]> {
    descriptor(figure)["tints"]
        .as_array()
        .and_then(|tints| tints.iter().find(|candidate| candidate["id"] == tint))
        .and_then(|tint| tint["baseColorFactor"].as_array())
        .map(|c| std::array::from_fn(|i| c[i].as_f64().unwrap_or(1.) as f32))
}

/// The base-colour image of material `name` in the embedded entry glTF `path` of `figure`'s body
/// (its head skins or complexion), decoded once per process; None when the entry is not embedded
/// or has no such textured material.
fn material_image(
    figure: Figure,
    path: &'static str,
    name: &str,
) -> Option<&'static gltf::image::Data> {
    type Documents =
        HashMap<&'static str, Option<&'static (gltf::Document, Vec<gltf::buffer::Data>)>>;
    type Images = HashMap<(Figure, String), Option<&'static gltf::image::Data>>;
    static DOCUMENTS: OnceLock<Mutex<Documents>> = OnceLock::new();
    static IMAGES: OnceLock<Mutex<Images>> = OnceLock::new();
    if path.is_empty() || !body_files(figure).ready(path) {
        return None;
    }
    *IMAGES
        .get_or_init(Mutex::default)
        .lock()
        .expect("the material image cache is not poisoned")
        .entry((figure, name.to_owned()))
        .or_insert_with(|| {
            let (document, buffers) = (*DOCUMENTS
                .get_or_init(Mutex::default)
                .lock()
                .expect("the entry cache is not poisoned")
                .entry(path)
                .or_insert_with(|| {
                    let gltf =
                        gltf::Gltf::from_slice(&bundle_glb(path, body_files(figure))).ok()?;
                    let buffers = gltf::import_buffers(&gltf.document, None, gltf.blob).ok()?;
                    Some(&*Box::leak(Box::new((gltf.document, buffers))))
                }))?;
            let material = document.materials().find(|m| m.name() == Some(name))?;
            let texture = material.pbr_metallic_roughness().base_color_texture()?;
            let image = decode_glb_image(texture.texture().source(), buffers).ok()?;
            Some(&*Box::leak(Box::new(image)))
        })
}

/// The head material and base-colour image of `look`'s painted head (#1373, #1372): its age's
/// painted skin and, with stubble, the stubble's shade in the facial hair colour, on the skin the
/// body's default entry wears; None for the authored head, a body without head skins (the
/// woman's) or when they are not embedded.
fn head_skin(
    look: &PlayerLook,
) -> Option<(&'static str, &'static str, &'static gltf::image::Data)> {
    let (material, painted) = head_material(look)?;
    let image = material_image(look.figure, bundle(look.figure).head_skin, painted)?;
    Some((material, painted, image))
}

fn head_material(look: &PlayerLook) -> Option<(&'static str, &'static str)> {
    let descriptor = descriptor(look.figure);
    let skins = &descriptor["headSkins"];
    let shade = if look.stubble() {
        Some(skins["stubbleShades"][look.facial_tint()].as_str()?)
    } else {
        None
    };
    // The skin the default entry wears.
    let skin = descriptor["skins"]
        .as_array()?
        .iter()
        .find(|skin| skin["variant"] == "default")?["id"]
        .as_str()?;
    let age = face::age_skin(descriptor, look.detail.age);
    let painted = face::head_skin(descriptor, skin, age, shade)?;
    Some((skins["material"].as_str()?, painted))
}

/// `body` shaped and coloured for `look` (#1371, #1373, #1372): the face options, face controls,
/// age and cosmetic morphs baked in, the painted head of its age and stubble, the complexion marks
/// over it, the iris, the skin tone multiplying the skin, and the eyebrows (the tintable
/// near-white hair texture) in the facial hair colour, as the browser draws them. The head is
/// textured per fragment with its marks; the rest of the body and the iris keep vertex colours.
fn shaped(body: &Model, look: &PlayerLook) -> Model {
    let mut model = body.clone();
    let descriptor = descriptor(look.figure);
    model.morph(None, &look.morph_weights(descriptor));
    let painted = head_skin(look);
    if let Some((material, _, image)) = painted {
        model.reskin(material, image);
    }
    let complexion = bundle(look.figure).complexion;
    // The head textured per fragment (#1372), its painted skin or the authored one with the
    // complexion marks, so freckles and scars keep their detail; one upload per distinct head.
    if let Some((material, neutral)) = face::overlay_target(descriptor) {
        let (base_name, base) = match painted {
            Some((_, name, image)) => (name, Some(image)),
            None => (
                material,
                material_image(look.figure, bundle(look.figure).body, material),
            ),
        };
        let marks = face::overlays(descriptor, &look.detail);
        let overlays: Vec<(&gltf::image::Data, f32)> = marks
            .iter()
            .filter_map(|(name, weight)| {
                Some((material_image(look.figure, complexion, name)?, *weight))
            })
            .collect();
        if let Some(base) = base {
            let key = format!("{:?}|{base_name}|{marks:?}", look.figure);
            let nodes = super::strings(&descriptor["face"]["nodes"]);
            model.paint(material, &nodes, base, &overlays, neutral, &key);
        }
    }
    if let Some((eye, option)) = face::iris(descriptor, look.detail.iris)
        && let Some(image) = material_image(look.figure, complexion, option)
    {
        model.reskin(eye, image);
    }
    if let Some((tone, materials)) = face::skin_tone(descriptor, look.skin_tone_value()) {
        model.recolor(None, &materials, tone);
    }
    let brows = &descriptor["eyebrows"];
    if brows["followsHairTint"] == true
        && let Some(colour) = tint_colour(look.figure, look.facial_tint())
    {
        let nodes = super::strings(&brows["nodes"]);
        model.tint_nodes(
            Some(&nodes),
            &super::strings(&brows["tintMaterials"]),
            colour,
        );
    }
    model
}

/// FNV-1a of `text`: stable across runs, to fold a look into a merge key.
fn fxhash(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// The embedded glTF of the kit entry `key/variant` as one GLB.
fn kit_glb(key: &str, variant: &str) -> Option<Vec<u8>> {
    let id = if variant == "default" {
        key.to_owned()
    } else {
        format!("{key}/{variant}")
    };
    let path = clothing_bundle::ENTRIES
        .iter()
        .find(|(entry, _)| *entry == id)
        .map(|(_, path)| *path)?;
    // None too while its files are not at hand (#1470), the try around it having missed art.
    clothing_bundle::files()
        .ready(path)
        .then(|| bundle_glb(path, clothing_bundle::files()))
}

/// A decoded garment scene and its skin: joint names and inverse bind matrices in order.
struct Garment {
    scene: SourceScene,
    joints: Vec<String>,
    inverses: Vec<M4>,
}

/// Decodes the garment scene `key/variant` into the shared merge's source primitives.
fn decode(key: &str, variant: &str) -> Option<Garment> {
    let bytes = kit_glb(key, variant)?;
    // Its levels of detail (asset-tooling #995, #1735), when the kit publishes them.
    let levels =
        kit_glb(key, &format!("{variant}.lods")).and_then(|bytes| LevelIndices::parse(&bytes));
    let (document, buffers, _) = super::import_glb(&bytes).ok()?;
    let mut garment = Garment {
        scene: SourceScene::default(),
        joints: Vec::new(),
        inverses: Vec::new(),
    };
    for node in document.nodes() {
        let (Some(mesh), Some(skin)) = (node.mesh(), node.skin()) else {
            continue;
        };
        let joint_names: Vec<String> = skin
            .joints()
            .map(|joint| joint.name().unwrap_or_default().to_owned())
            .collect();
        if garment.joints.is_empty() {
            let reader = skin.reader(|b| Some(&buffers[b.index()]));
            garment.inverses = reader.read_inverse_bind_matrices().map_or_else(
                || vec![super::IDENTITY; joint_names.len()],
                |m| {
                    m.map(|c| std::array::from_fn(|i| c[i / 4][i % 4]))
                        .collect()
                },
            );
            garment.joints.clone_from(&joint_names);
        }
        let names: Vec<String> = mesh
            .extras()
            .as_ref()
            .and_then(|extras| serde_json::from_str::<serde_json::Value>(extras.get()).ok())
            .map(|extras| super::strings(&extras["targetNames"]))
            .unwrap_or_default();
        for primitive in mesh.primitives() {
            let reader = primitive.reader(|b| Some(&buffers[b.index()]));
            let Some(positions) = reader.read_positions() else {
                continue;
            };
            let positions: Vec<[f32; 3]> = positions.collect();
            garment.scene.primitives.push(SourcePrimitive {
                node: node.name().unwrap_or_default().to_owned(),
                material: primitive.material().name().unwrap_or_default().to_owned(),
                normals: reader
                    .read_normals()
                    .map_or_else(Vec::new, Iterator::collect),
                uvs: reader
                    .read_tex_coords(0)
                    .map_or_else(Vec::new, |uvs| uvs.into_f32().collect()),
                colors: Vec::new(),
                joints: reader
                    .read_joints(0)
                    .map_or_else(Vec::new, |joints| joints.into_u16().collect()),
                weights: reader
                    .read_weights(0)
                    .map_or_else(Vec::new, |weights| weights.into_f32().collect()),
                indices: reader.read_indices().map_or_else(
                    || (0..u32::try_from(positions.len()).unwrap_or(0)).collect(),
                    |indices| indices.into_u32().collect(),
                ),
                targets: reader
                    .read_morph_targets()
                    .zip(&names)
                    .map(|((positions, normals, _), name)| SourceTarget {
                        name: name.clone(),
                        positions: positions.map_or_else(Vec::new, Iterator::collect),
                        normals: normals.map_or_else(Vec::new, Iterator::collect),
                    })
                    .collect(),
                joint_names: joint_names.clone(),
                levels: levels.as_ref().map_or_else(Vec::new, |levels| {
                    levels.of(node.name().unwrap_or_default(), primitive.index())
                }),
                positions,
            });
        }
    }
    Some(garment)
}

/// The decoded garment scene `key/variant`, once per process.
fn garment(key: &str, variant: &str) -> Option<&'static Garment> {
    static SCENES: OnceLock<Mutex<HashMap<String, Option<&'static Garment>>>> = OnceLock::new();
    let scenes = SCENES.get_or_init(Mutex::default);
    let id = format!("{key}/{variant}");
    if let Some(scene) = scenes
        .lock()
        .expect("the garment scenes are not poisoned")
        .get(&id)
    {
        return *scene;
    }
    // Kept only when its files were at hand (#1470): a garment still to come is tried again.
    let decoded = crate::bundled::whole(|| decode(key, variant))?;
    *scenes
        .lock()
        .expect("the garment scenes are not poisoned")
        .entry(id)
        .or_insert_with(|| decoded.map(|garment| &*Box::leak(Box::new(garment))))
}

/// A family's texture layers as draw textures, in array order; None where a layer is missing.
type Layers = &'static [Option<DrawTexture>];

/// Family `family`'s texture layers, once per process.
fn layers(library: &Library, family: &str) -> Layers {
    static FAMILIES: OnceLock<Mutex<HashMap<String, Layers>>> = OnceLock::new();
    let families = FAMILIES.get_or_init(Mutex::default);
    if let Some(layers) = families
        .lock()
        .expect("the garment textures are not poisoned")
        .get(family)
    {
        return layers;
    }
    let Some(found) = library.family(family) else {
        return &[];
    };
    // Kept only when its files were at hand (#1470): none are layers of nothing meanwhile, and
    // the merge that asked has missed art.
    let Some(bytes) = crate::bundled::whole(|| kit_glb(&found.entry, &found.variant)) else {
        return &[];
    };
    families
        .lock()
        .expect("the garment textures are not poisoned")
        .entry(family.to_owned())
        .or_insert_with(|| {
            let decoded = bytes.and_then(|bytes| super::import_glb(&bytes).ok());
            let textures: Vec<Option<DrawTexture>> = found
                .textures
                .iter()
                .map(|id| {
                    let (document, _, images) = decoded.as_ref()?;
                    let material = document.materials().find(|m| m.name() == Some(id))?;
                    let info = material.pbr_metallic_roughness().base_color_texture()?;
                    let image = &images[info.texture().source().index()];
                    // The layer's normal map, drawn in the merge's tangent frame.
                    let normal = material.normal_texture().and_then(|normal| {
                        let image = &images[normal.texture().source().index()];
                        Some(MaterialMap {
                            id: next_texture_id(),
                            data: Arc::new(linear_texture_data(image)?),
                        })
                    });
                    Some(DrawTexture {
                        id: next_texture_id(),
                        data: Arc::new(texture_data(image)?),
                        roughness: library.texture(family, id).map_or(0.9, |t| t.roughness),
                        metallic: library.texture(family, id).map_or(0., |t| t.metallic),
                        normal,
                        metallic_roughness: None,
                        occlusion: None,
                        emissive: None,
                        alpha_cutoff: None,
                    })
                })
                .collect();
            Box::leak(textures.into_boxed_slice())
        })
}

/// A dressed look: its model and whether the garments force the hair off.
#[derive(Clone)]
pub(in crate::presentation) struct Dressed {
    pub model: Arc<Model>,
    pub hair_forced_off: bool,
}

/// The looks kept while nothing draws them. More than any view shows: a projection holds 64 units.
const KEPT_LOOKS: usize = 256;

/// What an ask resolved to, and when it was last asked for.
struct Asked {
    dressed: Option<Arc<Dressed>>,
    used: u64,
}

/// The looks asked for by `K`, the least recently used going first beyond [`KEPT_LOOKS`]: every
/// slider value of the character creator is a look of its own.
struct Looks<K> {
    asked: HashMap<K, Asked>,
    clock: u64,
}

impl<K> Default for Looks<K> {
    fn default() -> Self {
        Self {
            asked: HashMap::new(),
            clock: 0,
        }
    }
}

impl<K: Clone + Eq + std::hash::Hash> Looks<K> {
    fn get(&mut self, ask: &K) -> Option<Option<Arc<Dressed>>> {
        let asked = self.asked.get_mut(ask)?;
        self.clock += 1;
        asked.used = self.clock;
        Some(asked.dressed.clone())
    }

    /// Keeps `dressed` for `ask`; whether another look went for it.
    fn keep(&mut self, ask: K, dressed: Option<Arc<Dressed>>) -> bool {
        self.clock += 1;
        let used = self.clock;
        self.asked.insert(ask, Asked { dressed, used });
        let oldest = (self.asked.len() > KEPT_LOOKS)
            .then(|| self.asked.iter().min_by_key(|(_, asked)| asked.used))
            .flatten()
            .map(|(ask, _)| ask.clone());
        oldest.is_some_and(|ask| self.asked.remove(&ask).is_some())
    }
}

/// The cache of merged looks, and its work for the profile.
fn cache() -> &'static Mutex<AppearanceCache<Dressed>> {
    static CACHE: OnceLock<Mutex<AppearanceCache<Dressed>>> = OnceLock::new();
    CACHE.get_or_init(Mutex::default)
}

#[cfg(test)]
thread_local! {
    /// The merges this thread ran: the cache is the process's, shared by tests running in
    /// parallel, so a test counts its own (#1611).
    static THREAD_MERGES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The merges the calling thread ran into the shared cache.
#[cfg(test)]
fn thread_merges() -> usize {
    THREAD_MERGES.get()
}

/// A player of class `class` (None: unclassed) or a resident (#1646), the `wearer`, with the
/// armour `drops` equipped (the viewer's, head to feet) dressed from the library under the
/// viewer's headwear choice `hat` (None for everyone else) in its resolved `look` (#1371): the
/// man's or the woman's body, shaped and coloured for the look, wearing the merged garments.
/// None when the class or a drop is not in the library or the body or kit is missing.
pub(in crate::presentation) fn dressed(
    wearer: impl Into<Wearer>,
    drops: [Option<ItemId>; 4],
    hat: Option<Option<Hat>>,
    look: PlayerLook,
) -> Option<Dressed> {
    let wearer = wearer.into();
    // Each ask resolves once: a frame then costs one lookup per player, not a resolve.
    type Ask = (
        Wearer,
        [Option<u32>; 4],
        Option<Option<&'static str>>,
        PlayerLook,
    );
    static ASKED: OnceLock<Mutex<Looks<Ask>>> = OnceLock::new();
    let ask = (
        wearer,
        drops.map(|drop| drop.map(ItemId::get)),
        hat.map(|hat| hat.map(Hat::name)),
        look,
    );
    let asked = ASKED.get_or_init(Mutex::default);
    if let Some(dressed) = asked
        .lock()
        .expect("the dressed looks are not poisoned")
        .get(&ask)
    {
        return dressed.as_deref().cloned();
    }
    // Kept only when every file it needed was at hand (#1470): a look still to come is tried
    // again, not remembered as one the library cannot dress.
    let dressed = crate::bundled::whole(|| dress(wearer, drops, hat, &look))?;
    let shown = dressed.as_deref().cloned();
    if asked
        .lock()
        .expect("the dressed looks are not poisoned")
        .keep(ask, dressed)
    {
        cache()
            .lock()
            .expect("the garment cache is not poisoned")
            .sweep();
        super::sweep_painted();
    }
    shown
}

/// Whether the garment scene `key/variant` can be decoded now; an entry the kit lacks can
/// (decoding finds none).
fn garment_ready(key: &str, variant: &str) -> bool {
    let id = if variant == "default" {
        key.to_owned()
    } else {
        format!("{key}/{variant}")
    };
    let ready = |id: &str| {
        clothing_bundle::ENTRIES
            .iter()
            .find(|(entry, _)| *entry == id)
            .is_none_or(|(_, path)| clothing_bundle::files().ready(path))
    };
    // With its levels of detail (#1735), asked for at once.
    ready(&id) & ready(&format!("{key}/{variant}.lods"))
}

/// A reusable component of the viewer's outfit, decoded into the ordinary model cache in
/// its own animation frame while static art is still transferring.
#[cfg(target_arch = "wasm32")]
pub(crate) enum ViewerPiece {
    Body(Figure),
    Garment(String, String),
    Layers(String),
}

#[cfg(target_arch = "wasm32")]
impl ViewerPiece {
    pub(crate) fn prepare(&self) -> bool {
        crate::bundled::attempt(|| match self {
            Self::Body(figure) => {
                if super::figure_ready(*figure) {
                    let _ = body(*figure);
                }
            }
            Self::Garment(entry, variant) => {
                let _ = garment(entry, variant);
            }
            Self::Layers(family) => {
                if let Some(library) = library() {
                    let _ = layers(library, family);
                }
            }
        })
        .1
    }
}

/// Ask for a viewer's fitted wardrobe without decoding a model. The same resolved zones
/// name the texture families the eventual merge will draw.
#[cfg(target_arch = "wasm32")]
pub(in crate::presentation) fn request(
    outfit: &super::Outfit,
    hat: Option<Hat>,
    look: &PlayerLook,
    pieces: &mut std::collections::VecDeque<ViewerPiece>,
) {
    let Some(library) = library() else { return };
    let figure = bundle(look.figure);
    let files = (figure.files)();
    let _ = files.ready(figure.body);
    if !figure.lods.is_empty() {
        let _ = files.ready(figure.lods);
    }
    pieces.push_back(ViewerPiece::Body(look.figure));
    let descriptor = descriptor(look.figure);
    if head_material(look).is_some() {
        let _ = files.ready(figure.head_skin);
    }
    if face::iris(descriptor, look.detail.iris).is_some()
        || !face::overlays(descriptor, &look.detail).is_empty()
    {
        let _ = files.ready(figure.complexion);
    }
    let Some(worn) =
        garments::items::wearer_wardrobe(Some(outfit.class), outfit.drops(), Some(hat))
    else {
        return;
    };
    let Ok(resolved) =
        garments::resolve(library, look.figure, &worn, &look.build_weights(descriptor))
    else {
        return;
    };
    let mut families = std::collections::BTreeSet::new();
    for garment in &resolved.garments {
        pieces.push_back(ViewerPiece::Garment(
            garment.entry.clone(),
            garment.variant.clone(),
        ));
        let _ = garment_ready(&garment.entry, &garment.variant);
        for zone in &garment.zones {
            if families.insert(&zone.family)
                && let Some(family) = library.family(&zone.family)
            {
                pieces.push_back(ViewerPiece::Layers(zone.family.clone()));
                let _ = garment_ready(&family.entry, &family.variant);
            }
        }
    }
    if !resolved.forces_off.iter().any(|part| part == "hair")
        && !matches!(hat, Some(Hat::Hood | Hat::Cap | Hat::Helm))
    {
        super::residents::request_hair(look);
    }
    if let Some(beard) = look.beard_entry() {
        super::residents::request_kit_piece(beard, "default");
    }
}

/// Resolves and merges (or finds in the cache) the look [`dressed`] asks for.
fn dress(
    wearer: Wearer,
    drops: [Option<ItemId>; 4],
    hat: Option<Option<Hat>>,
    look: &PlayerLook,
) -> Option<Arc<Dressed>> {
    let library = library()?;
    let body = body(look.figure);
    let worn = garments::items::wearer_wardrobe(wearer, drops.into_iter().flatten(), hat)?;
    // The garments take the body's build morphs (bust, glutes); the face is the body's own.
    let build = look.build_weights(descriptor(look.figure));
    let resolved = garments::resolve(library, look.figure, &worn, &build).ok()?;
    // The body's face, morphs and eyebrow colour are the look's too: one merged model per
    // garments and look.
    let key = garments::AppearanceKey(resolved.key().0.rotate_left(17) ^ fxhash(&look.key()));
    // Every garment is asked for at once (#1470), so a look still to come is one round of
    // fetches, and nothing is merged before they are all at hand.
    let mut at_hand = true;
    for worn in &resolved.garments {
        at_hand &= garment_ready(&worn.entry, &worn.variant);
    }
    let body = body?;
    if !at_hand {
        return None;
    }
    let mut cache = cache().lock().expect("the garment cache is not poisoned");
    #[cfg(test)]
    let merges = cache.work().merges;
    let dressed = cache
        .get_or_merge(key, || {
            let first = resolved
                .garments
                .first()
                .and_then(|worn| garment(&worn.entry, &worn.variant))
                .ok_or(())?;
            let merged = garments::merge(
                &resolved,
                &first.joints,
                |entry, variant| garment(entry, variant).map(|garment| &garment.scene),
                None,
                Grouping::FamilyLayer,
            )
            .map_err(|error| eprintln!("The garment library could not dress a player: {error}"))?;
            // The families' texture layers, asked for before anything is built on them: a
            // merge that missed one is not kept.
            let families: std::collections::BTreeSet<&str> = merged
                .parts
                .iter()
                .filter_map(|part| part.family.as_deref())
                .collect();
            if crate::bundled::whole(|| {
                for family in families {
                    let _ = layers(library, family);
                }
            })
            .is_none()
            {
                return Err(());
            }
            let mut model = crate::bundled::whole(|| shaped(body, look)).ok_or(())?;
            model.primitives.retain(|primitive| {
                primitive
                    .node
                    .as_ref()
                    .is_none_or(|node| !resolved.hidden.contains(node))
            });
            // The garments' joints in the body's palette: the body's joint by name, the
            // garments' own inverse bind matrix (their positions are not the body's quantized
            // ones), sharing the body's slots with that difference folded into their vertices
            // when it is a scale and offset (#1421).
            let skin: Vec<(usize, super::M4)> = first
                .joints
                .iter()
                .zip(&first.inverses)
                .map(|(name, inverse)| {
                    let node = model
                        .names
                        .iter()
                        .position(|candidate| candidate.as_deref() == Some(name.as_str()))
                        .unwrap_or(0);
                    (node, *inverse)
                })
                .collect();
            let shape = super::BindShape::of(&model.slots, &skin);
            let slots = shape.slots(&mut model.slots, &skin);
            for part in merged.parts {
                let family = part.family.clone().unwrap_or_default();
                let texture = part.layer.and_then(|layer| {
                    layers(library, &family)
                        .get(layer as usize)
                        .cloned()
                        .flatten()
                });
                model.primitives.push(Primitive {
                    node: Some(format!("garments:{family}")),
                    material: Some(family),
                    factor: [1.; 3],
                    double_sided: false,
                    opacity: 1.,
                    emissive: [0.; 3],
                    colors: part
                        .colors
                        .iter()
                        .map(|c| Color3::new(srgb(c[0]), srgb(c[1]), srgb(c[2])))
                        .collect(),
                    influences: part
                        .joints
                        .iter()
                        .zip(&part.weights)
                        .map(|(joints, weights)| {
                            std::array::from_fn(|i| {
                                (
                                    slots[usize::from(joints[i]).min(slots.len() - 1)],
                                    weights[i],
                                )
                            })
                        })
                        .collect(),
                    uvs: part.uvs.into(),
                    tangents: part.tangents.into(),
                    targets: Arc::from([]),
                    texture,
                    positions: part.positions.into_iter().map(|p| shape.point(p)).collect(),
                    normals: part.normals,
                    indices: part.indices,
                    source: 0,
                    levels: part.levels.into(),
                });
            }
            model.changed();
            Ok::<_, ()>(Dressed {
                model: Arc::new(model),
                hair_forced_off: resolved.forces_off("hair"),
            })
        })
        .ok()?;
    #[cfg(test)]
    THREAD_MERGES.set(THREAD_MERGES.get() + (cache.work().merges - merges));
    Some(dressed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::presentation::skinned::Equipment;
    use mmorpg_core::PlayerClass;

    const NO_DROPS: [Option<ItemId>; 4] = [None; 4];

    /// Every slider value of the character creator is a look: only the latest are kept.
    #[test]
    fn looks_nobody_asks_for_any_more_are_forgotten() {
        let mut looks = Looks::default();
        for ask in 0..KEPT_LOOKS {
            assert!(!looks.keep(ask, None));
        }
        assert!(looks.get(&0).is_some());
        assert!(looks.keep(KEPT_LOOKS, None));
        assert!(looks.get(&0).is_some(), "asked for again meanwhile");
        assert!(looks.get(&1).is_none());
        assert_eq!(looks.asked.len(), KEPT_LOOKS);
    }

    /// The default look on the man's body.
    fn man() -> PlayerLook {
        PlayerLook::resolve(mmorpg_core::Sex::Male, None)
    }

    /// A player of the female body base is dressed on the woman's body (#1371), her look baked
    /// in: her own model, the face and build morphs moving its rest shape, her long hair on her
    /// own head socket in the chosen colour; another look is another merge.
    #[test]
    fn a_woman_wears_the_library_on_her_own_body_in_her_look() {
        if library().is_none() || body(Figure::Female).is_none() {
            assert_eq!(
                std::env::var("MMORPG_ALLOW_MISSING_BUNDLES").as_deref(),
                Ok("1"),
                "the humanoid bodies or garment library are not fetched: run scripts/fetch-bundles.sh"
            );
            eprintln!("SKIPPED: the woman's body or the garment library is not fetched");
            return;
        }
        let look = |hair, morphs| {
            PlayerLook::resolve(
                mmorpg_core::Sex::Female,
                Some(&mmorpg_core::AppearanceView {
                    hair,
                    hair_colour: mmorpg_core::HairColour::Blond,
                    face: mmorpg_core::Face::from_codes([2, 1, 0, 1]).unwrap(),
                    morphs,
                    ..mmorpg_core::AppearanceView::DEFAULT
                }),
            )
        };
        let shaped_look = look(mmorpg_core::HairStyle::Long, [255, 128, 0, 200]);
        let plain = PlayerLook::resolve(mmorpg_core::Sex::Female, None);
        let woman = dressed(Some(PlayerClass::Ranger), NO_DROPS, Some(None), shaped_look)
            .expect("the woman is dressed");
        let default = dressed(Some(PlayerClass::Ranger), NO_DROPS, Some(None), plain)
            .expect("her default look is dressed");
        let man = dressed(Some(PlayerClass::Ranger), NO_DROPS, Some(None), man())
            .expect("the man is dressed");
        assert!(!Arc::ptr_eq(&woman.model, &man.model), "her own body");
        assert!(!Arc::ptr_eq(&woman.model, &default.model), "her own look");
        assert!(
            (woman.model.height - man.model.height).abs() > 0.01,
            "the woman's body, not the man's: {} vs {}",
            woman.model.height,
            man.model.height
        );
        let moved = woman
            .model
            .primitives
            .iter()
            .zip(&default.model.primitives)
            .any(|(a, b)| a.positions != b.positions);
        assert!(moved, "the face and build morphs move her rest shape");
        let hair = Equipment::player_hair(&shaped_look).expect("her long hair is embedded");
        assert_eq!(hair.items.len(), 1);
        assert!(Equipment::player_hair(&look(mmorpg_core::HairStyle::Bald, [128; 4])).is_none());
        assert!(
            Equipment::player_hair(&look(mmorpg_core::HairStyle::Buzzed, [128; 4]))
                .is_some_and(|buzzed| std::ptr::eq(buzzed, hair)),
            "a style her body lacks shows her long hair"
        );
    }

    /// Every fitted piece of the catalogue (#1373) is embedded and imported once per look: the
    /// textured kit's styles on either head at the kit's fit socket, the woman's buns, the man's
    /// hair kit styles and beards, and his painted stubble reskinning his head.
    #[test]
    fn fitted_hair_beards_and_stubble_are_drawn_from_the_kits() {
        use mmorpg_core::{FacialHair, HairColour, HairStyle, Sex};
        if crate::presentation::skinned::residents::textured_hair_kit().is_none()
            || library().is_none()
            || body(Figure::Female).is_none()
        {
            assert_eq!(
                std::env::var("MMORPG_ALLOW_MISSING_BUNDLES").as_deref(),
                Ok("1"),
                "the textured hair kit or the bodies are not fetched: run scripts/fetch-bundles.sh"
            );
            eprintln!("SKIPPED: the textured hair kit or the bodies are not fetched");
            return;
        }
        let look = |sex, hair, facial_hair| {
            PlayerLook::resolve(
                sex,
                Some(&mmorpg_core::AppearanceView {
                    hair,
                    hair_colour: HairColour::Black,
                    facial_hair,
                    facial_hair_colour: Some(HairColour::Grey),
                    ..mmorpg_core::AppearanceView::DEFAULT
                }),
            )
        };
        for sex in [Sex::Male, Sex::Female] {
            for row in mmorpg_presentation::units::hair::HAIR {
                let resolved = look(sex, row.style, FacialHair::CleanShaven);
                if row.entry.is_none() || row.fit(resolved.figure).is_none() {
                    continue;
                }
                let hair = Equipment::player_hair(&resolved)
                    .unwrap_or_else(|| panic!("{sex:?} {:?} is embedded", row.style));
                assert!(
                    Equipment::player_hair(&resolved)
                        .is_some_and(|again| std::ptr::eq(again, hair)),
                    "imported once per look"
                );
            }
        }
        // The textured pieces sit by the kit's fit socket: the woman's higher than her body's own.
        let coils = Equipment::player_hair(&look(
            Sex::Female,
            HairStyle::ShortCoils,
            FacialHair::CleanShaven,
        ))
        .expect("her short coils");
        let long =
            Equipment::player_hair(&look(Sex::Female, HairStyle::Long, FacialHair::CleanShaven))
                .expect("her long hair");
        assert_ne!(coils.items[0].2.elements, long.items[0].2.elements);
        let bearded = look(Sex::Male, HairStyle::Receding, FacialHair::FullBeard);
        assert!(
            Equipment::player_beard(&bearded).is_some(),
            "his full beard"
        );
        assert!(
            Equipment::player_beard(&look(Sex::Female, HairStyle::Long, FacialHair::FullBeard))
                .is_none(),
            "her body has no beards"
        );
        let stubbled = look(Sex::Male, HairStyle::Buzzed, FacialHair::Stubble);
        assert!(
            Equipment::player_beard(&stubbled).is_none(),
            "stubble is painted"
        );
        let plain = dressed(Some(PlayerClass::Arcanist), NO_DROPS, Some(None), man())
            .expect("the man is dressed");
        let rough = dressed(Some(PlayerClass::Arcanist), NO_DROPS, Some(None), stubbled)
            .expect("the stubbled man is dressed");
        let head = |model: &Model| {
            model
                .primitives
                .iter()
                .filter(|p| p.material.as_deref() == Some("MI_Superhero_Male"))
                .map(|p| {
                    (
                        p.texture.as_ref().map(|texture| texture.id),
                        p.colors.clone(),
                    )
                })
                .collect::<Vec<_>>()
        };
        let (plain_head, rough_head) = (head(&plain.model), head(&rough.model));
        assert!(!rough_head.is_empty(), "his head material is drawn");
        assert!(
            rough_head.iter().any(|(texture, _)| texture.is_some()),
            "the head is textured per fragment (#1372), the body baked"
        );
        assert!(rough_head.iter().any(|(texture, _)| texture.is_none()));
        assert_ne!(plain_head, rough_head, "stubble paints his head");

        // The face detail (#1372): freckles paint his head, blue eyes his eyes, a deep tone his skin.
        let mut detail = mmorpg_core::FaceDetail {
            iris: mmorpg_core::Iris::Blue,
            ..mmorpg_core::FaceDetail::DEFAULT
        };
        detail.marks[mmorpg_core::Mark::Freckles as usize] = 255;
        let freckled = PlayerLook {
            detail,
            skin_tone: 250,
            ..man()
        };
        let freckled = dressed(Some(PlayerClass::Arcanist), NO_DROPS, Some(None), freckled)
            .expect("the freckled man is dressed");
        let freckled_head = head(&freckled.model);
        assert_ne!(
            plain_head
                .iter()
                .map(|(texture, _)| *texture)
                .collect::<Vec<_>>(),
            freckled_head
                .iter()
                .map(|(texture, _)| *texture)
                .collect::<Vec<_>>(),
            "his marks give his head its own texture"
        );
        let eyes = |model: &Model| {
            model
                .primitives
                .iter()
                .filter(|p| p.material.as_deref() == Some("MI_Eyes"))
                .map(|p| p.colors.clone())
                .collect::<Vec<_>>()
        };
        assert_ne!(
            eyes(&plain.model),
            eyes(&freckled.model),
            "the iris recolours"
        );
    }

    /// Her weapons, throwables and carried loads keep the man's world size (#1370, #1371): her
    /// body is drawn at the one player stature, lifted against his, and her held items take that
    /// lift back about their grips by the shared `held_item_scale`, as the browser's do. Headwear
    /// follows her body.
    #[test]
    fn her_held_items_keep_the_mans_world_size() {
        use mmorpg_presentation::units::{chores::Chore, imported::Loadout, kit::Frame};
        let (Some(man), Some(woman)) = (body(Figure::Male), body(Figure::Female)) else {
            assert_eq!(
                std::env::var("MMORPG_ALLOW_MISSING_BUNDLES").as_deref(),
                Ok("1"),
                "the humanoid bodies are not fetched: run scripts/fetch-bundles.sh"
            );
            eprintln!("SKIPPED: the humanoid bodies are not fetched");
            return;
        };
        let of_male = held_scale(Figure::Female);
        assert!((of_male - 0.93).abs() < 0.01, "her ofMale: {of_male}");
        assert!(
            (woman.height / man.height - of_male).abs() < 0.02,
            "she is drawn lifted by one over ofMale: {} vs {of_male}",
            woman.height / man.height
        );
        let root = Frame {
            p: [0.; 3],
            q: [0., 0., 0., 1.],
        };
        // The world scale of a socket's item on a body: the placement's times the socket's.
        let length = |m: &[f32; 16]| (m[0] * m[0] + m[1] * m[1] + m[2] * m[2]).sqrt();
        let world = |model: &Model, socket: &three_d_animation::Mat4| {
            length(&model.placement(root, 1.8).elements) * length(&socket.elements)
        };
        let same = |a: f32, b: f32, what: &str| {
            assert!((a / b - 1.).abs() < 0.025, "{what}: hers {a} vs his {b}");
        };
        let identity = three_d_animation::Mat4::IDENTITY;
        same(
            woman.height * world(woman, &identity),
            man.height * world(man, &identity),
            "she stands at the one player stature",
        );
        for loadout in [
            Loadout::SwordAndShield,
            Loadout::TwinDaggers,
            Loadout::BowAndQuiver,
        ] {
            let (hers, his) = (
                Equipment::loadout_on(Figure::Female, loadout),
                Equipment::loadout_on(Figure::Male, loadout),
            );
            for ((_, _, her), (_, _, him)) in hers.items.iter().zip(&his.items) {
                same(world(woman, her), world(man, him), loadout.name());
            }
            for (her, him) in hers.stowed.iter().zip(&his.stowed) {
                if let (Some((_, her)), Some((_, him))) = (her, him) {
                    same(world(woman, her), world(man, him), "stowed");
                }
            }
        }
        let daggers = Equipment::loadout_on(Figure::Female, Loadout::TwinDaggers);
        let thrown = daggers.throwables.as_ref().expect("the Rogue throws");
        let his = Equipment::loadout_on(Figure::Male, Loadout::TwinDaggers)
            .throwables
            .as_ref()
            .expect("the Rogue throws");
        same(
            world(woman, &thrown.hand.1),
            world(man, &his.hand.1),
            "thrown",
        );
        let sack = Chore {
            item: "equipment.load.sack",
            socket: "chest.carry",
            idle: None,
            walk: None,
        };
        let (Some(her_load), Some(his_load)) = (
            Equipment::player_chore(Figure::Female, sack),
            Equipment::player_chore(Figure::Male, sack),
        ) else {
            panic!("both bodies carry the sack");
        };
        same(
            world(woman, &her_load.items[0].2),
            world(man, &his_load.items[0].2),
            "carried load",
        );
        // Headwear follows her body: lifted with her head, not taken back.
        let cap = Equipment::headwear_on(Figure::Female, Hat::Cap).expect("the cap");
        let his_cap = Equipment::headwear_on(Figure::Male, Hat::Cap).expect("the cap");
        let ratio = world(woman, &cap.items[0].2) / world(man, &his_cap.items[0].2);
        assert!(
            (ratio * of_male - 1.).abs() < 0.025,
            "her cap follows her head: {ratio}"
        );
    }

    /// The Ranger on the man's body: the garments' families drawn as a few primitives instead
    /// of the covered regions, merged once per look and shared after.
    #[test]
    fn a_ranger_wears_the_library_on_the_body_merged_once_per_look() {
        if library().is_none() {
            // CI fetches the kit; a developer without it may skip, never silently (#1158).
            assert_eq!(
                std::env::var("MMORPG_ALLOW_MISSING_BUNDLES").as_deref(),
                Ok("1"),
                "the humanoid body or garment library is not fetched: run scripts/fetch-bundles.sh"
            );
            eprintln!("SKIPPED: the garment library is not fetched");
            return;
        }
        // Advisory only (no timing gates correctness): a look's first merge, its scenes and
        // textures decoded already, is the cost of an equipment change.
        let _ = dressed(
            Some(PlayerClass::Ranger),
            NO_DROPS,
            Some(Some(Hat::Cap)),
            man(),
        );
        let started = std::time::Instant::now();
        let hooded = dressed(Some(PlayerClass::Ranger), NO_DROPS, None, man())
            .expect("the Ranger is dressed");
        eprintln!(
            "garment re-merge: {:.2} ms",
            started.elapsed().as_secs_f64() * 1e3
        );
        let again = dressed(None, NO_DROPS, Some(Some(Hat::Hood)), man())
            .expect("the unclassed look is dressed");
        assert!(
            Arc::ptr_eq(&hooded.model, &again.model),
            "one look, one merge"
        );
        assert!(hooded.hair_forced_off);
        let bare =
            dressed(Some(PlayerClass::Ranger), NO_DROPS, Some(None), man()).expect("bare-headed");
        assert!(!bare.hair_forced_off);
        // Three looks (capped, hooded, bare-headed), each merged at most once whatever asked first.
        assert!(thread_merges() <= 3);
        let garments: Vec<_> = hooded
            .model
            .primitives
            .iter()
            .filter(|p| {
                p.node
                    .as_deref()
                    .is_some_and(|n| n.starts_with("garments:"))
            })
            .collect();
        // Wool, leather and iron: one draw per family with one texture layer each.
        assert_eq!(garments.len(), 3);
        assert!(garments.iter().all(|p| p.texture.is_some()));
        // The metal family draws as metal, cloth and leather as dielectrics.
        let metallic = |family: &str| {
            garments
                .iter()
                .find(|p| p.material.as_deref() == Some(family))
                .and_then(|p| p.texture.as_ref())
                .map(|t| t.metallic)
        };
        assert_eq!((metallic("cloth"), metallic("metal")), (Some(0.), Some(1.)));
        // The eyebrows follow the starter hair's brown, not the white of the tintable texture.
        let brows: Vec<_> = hooded
            .model
            .primitives
            .iter()
            .filter(|p| p.node.as_deref() == Some("Eyebrows"))
            .flat_map(|p| &p.colors)
            .collect();
        assert!(!brows.is_empty(), "the body draws its eyebrows");
        let shade = brows.iter().map(|c| c.r + c.g + c.b).sum::<f32>() / (3. * brows.len() as f32);
        assert!(shade < 0.5, "the eyebrows are tinted (mean {shade})");
        // Each layer's normal map, drawn in the merge's tangent frame.
        assert!(garments.iter().all(|p| {
            p.texture.as_ref().is_some_and(|t| t.normal.is_some())
                && p.tangents.len() == p.positions.len()
        }));
        let bind = hooded.model.binds()[hooded.model.primitives.len() - 1]
            .as_ref()
            .expect("the last garment part uploads");
        assert!(bind.mesh.attributes().tangents.is_some());
        assert!(
            hooded
                .model
                .primitives
                .iter()
                .all(|p| p.node.as_deref() != Some("body.torso")),
            "the tunic covers the torso"
        );
    }

    /// A dressed figure switches as a whole between its body's authored levels of detail
    /// (asset-tooling #995, #1735) at the screen sizes its descriptor states: fewer triangles
    /// farther off, never lod0 on the low preset, the same joint palette (so sockets, held items
    /// and grips) at every level, and authored coarser levels for its shadows instead of
    /// simplified proxies.
    #[test]
    fn a_dressed_figure_draws_its_authored_levels_of_detail() {
        if library().is_none() || body(Figure::Male).is_none_or(|body| body.lods.is_none()) {
            assert_eq!(
                std::env::var("MMORPG_ALLOW_MISSING_BUNDLES").as_deref(),
                Ok("1"),
                "the body's levels of detail are not fetched: run scripts/fetch-bundles.sh"
            );
            eprintln!("SKIPPED: the body's levels of detail are not fetched");
            return;
        }
        let pose = [mmorpg_presentation::units::imported::Layer::single(
            Kind::Ranger.clips().idle,
            0.,
        )];
        let id: crate::world::DrawKey = "lod-figure".into();
        let placement = three_d_animation::Mat4::IDENTITY;
        let fov: f32 = 60.;
        let farmer = mmorpg_presentation::units::imported::Resident::Farmer;
        for (name, dressed) in [
            (
                "Ranger",
                dressed(Some(PlayerClass::Ranger), NO_DROPS, None, man()),
            ),
            (
                "Warden in plate",
                dressed(Some(PlayerClass::Warden), NO_DROPS, None, man()),
            ),
            (
                "farmer",
                dressed(
                    farmer,
                    NO_DROPS,
                    None,
                    mmorpg_presentation::units::resident_look::resident_look(farmer, Some(1)),
                ),
            ),
        ] {
            let model = dressed.expect("the composition is dressed").model;
            let chain = &model.lods.expect("the body's chain").chain;
            assert_eq!(model.level_binds.len(), chain.levels.len() - 1, "{name}");
            // A distance at which the high preset draws level `level`: mid-band by screen size.
            let tan = (f64::from(fov).to_radians() / 2.).tan();
            let at = |level: usize| {
                let size = match level.checked_sub(1).map(|finer| chain.levels[finer].1) {
                    None => chain.levels[0].1 * 2.,
                    Some(finer) if chain.levels[level].1 > 0. => {
                        (finer * chain.levels[level].1).sqrt()
                    }
                    Some(finer) => finer / 2.,
                };
                (chain.radius / (size * tan)) as f32
            };
            let draw = |distance: f32, bias: f64| {
                let detail =
                    super::super::ItemDetail::seen([0., 1., distance], [0., 1., 0.], fov, bias);
                super::super::with_item_detail(Some(detail), || {
                    model.draws_placed(&id, placement, &pose, None)
                })
            };
            let triangles = |draws: &[crate::world::SceneDraw]| {
                draws.iter().map(|d| d.mesh.indices().len() / 3).sum()
            };
            let counts: Vec<usize> = (0..chain.levels.len())
                .map(|level| triangles(&draw(at(level), 1.)))
                .collect();
            eprintln!("{name}: {counts:?} triangles at levels 0..");
            assert!(counts.windows(2).all(|w| w[1] < w[0]), "{name}: {counts:?}");
            // The low preset never draws lod0 (its tiers leave it out), even close by.
            assert_eq!(triangles(&draw(1., 2.)), counts[1], "{name} on low");
            // Every level poses the same joints, and casts authored levels.
            let (near, far) = (draw(at(0), 1.), draw(at(chain.levels.len() - 1), 1.));
            let palette =
                |draws: &[crate::world::SceneDraw]| draws[0].skin.as_ref().unwrap().palette.clone();
            assert_eq!(palette(&near), palette(&far), "{name}");
            assert!(
                near.iter()
                    .all(|d| d.skin.as_ref().is_some_and(|s| s.authored.is_some())),
                "{name}"
            );
        }
    }

    /// Every class, on both bodies, under every headwear choice and with every armour drop, is
    /// in the library; the man merges each class's outfit into at most three garment draws per
    /// material family's layers.
    #[test]
    fn every_class_and_drop_is_dressed_from_the_library() {
        let Some(library) = library() else {
            assert_eq!(
                std::env::var("MMORPG_ALLOW_MISSING_BUNDLES").as_deref(),
                Ok("1"),
                "the humanoid body or garment library is not fetched: run scripts/fetch-bundles.sh"
            );
            eprintln!("SKIPPED: the garment library is not fetched");
            return;
        };
        let classes =
            std::iter::once(None).chain((0..=u8::MAX).map_while(PlayerClass::from_code).map(Some));
        let drops: Vec<ItemId> = garments::items::DROP_GARMENTS
            .iter()
            .map(|drop| drop.item)
            .collect();
        for class in classes {
            for figure in [Figure::Male, Figure::Female] {
                for hat in [
                    None,
                    Some(None),
                    Some(Some(Hat::Hood)),
                    Some(Some(Hat::Cap)),
                ] {
                    for drop in std::iter::once(None).chain(drops.iter().copied().map(Some)) {
                        let worn = garments::items::wearer_wardrobe(class, drop, hat)
                            .expect("every drop has a library look");
                        if let Err(error) = garments::resolve(
                            library,
                            figure,
                            &worn,
                            &std::collections::BTreeMap::new(),
                        ) {
                            panic!("{class:?} {figure:?} {hat:?} {drop:?}: {error}");
                        }
                    }
                }
            }
            let dressed = dressed(class, NO_DROPS, None, man())
                .unwrap_or_else(|| panic!("the man dresses as {class:?}"));
            let garments = dressed
                .model
                .primitives
                .iter()
                .filter(|p| {
                    p.node
                        .as_deref()
                        .is_some_and(|n| n.starts_with("garments:"))
                })
                .count();
            assert!(garments > 0, "{class:?} wears garments");
        }
        let plate = [None, Some(ItemId::new(16)), None, Some(ItemId::new(18))];
        assert!(dressed(Some(PlayerClass::Ranger), plate, None, man()).is_some());
    }

    /// Every resident and humanoid enemy (#1646) is dressed from the library on its own body in
    /// its own look, a varied one in two of its seeds.
    #[test]
    fn every_resident_is_dressed_from_the_library() {
        use mmorpg_presentation::units::imported::Resident;
        use mmorpg_presentation::units::resident_look::resident_look;
        use strum::VariantArray;
        let Some(library) = library() else {
            assert_eq!(
                std::env::var("MMORPG_ALLOW_MISSING_BUNDLES").as_deref(),
                Ok("1"),
                "the humanoid body or garment library is not fetched: run scripts/fetch-bundles.sh"
            );
            eprintln!("SKIPPED: the garment library is not fetched");
            return;
        };
        for &resident in Resident::VARIANTS {
            for seed in [1, 2] {
                let look = resident_look(resident, Some(seed));
                let worn = garments::items::wearer_wardrobe(resident, [], None)
                    .expect("a resident wears no drops");
                if let Err(error) = garments::resolve(
                    library,
                    look.figure,
                    &worn,
                    &look.build_weights(descriptor(look.figure)),
                ) {
                    panic!("{resident:?}: {error}");
                }
                assert!(
                    dressed(resident, NO_DROPS, None, look).is_some(),
                    "{resident:?} {seed} dresses"
                );
            }
        }
    }
}
