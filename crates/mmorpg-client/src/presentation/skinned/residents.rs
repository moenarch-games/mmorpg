//! The named residents (#418, #493) and humanoid enemies (#39) on their Ranger figures, dressed
//! in their shared `humanoid-appearance` presets (`mmorpg_presentation::units::presets`) like
//! the browser: the outfit variant of the preset's skin, its armour less `hiddenArmor`, beards and
//! hair in the preset's tint, headwear, faction colour, skin tone and height, with each guard
//! and rank-and-file enemy in his own seeded variation (asset-tooling #380). The face, age and
//! build morph targets are baked into each look, and the painted head skin of the man's age and
//! stubble replaces the authored one. Each figure (`Figure`) is its own embedded bundle with its
//! own clips, sockets and appearance; options a figure's bundle lacks (the female's beards, head
//! skins and headwear) are simply absent. Presentation only.
use super::{
    ClipLibrary, Equipment, Model, Plates, Posed, SecondaryPose, appearance, bundle_glb,
    decode_glb_image, ranger_bundle, ranger_clips, ranger_female_bundle, ranger_file, secondary_of,
    socket, strings,
};
use crate::world::SceneDraw;
use mmorpg_presentation::units::{
    imported::{Carry, Figure, Kind, Layer, Resident},
    kit::Frame,
    presets, sway,
};
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashMap},
    sync::{Mutex, OnceLock},
};
use strum::VariantArray;

/// One dressed preset: the figure, the plates and beards on their sockets, the headwear and
/// hair, the height factor and the figure's hood nodes, hidden on residents.
pub(in crate::presentation) struct ResidentLook {
    model: Model,
    plates: Plates,
    items: Equipment,
    height: f32,
    hood: &'static [String],
}

impl ResidentLook {
    /// Draws of the look posed in `pose`, standing at `root` and scaled to `height` metres times
    /// its own height factor, the model-to-world placement its carried items use and its pose
    /// for the frame (#1421), which its plates and worn items read.
    pub fn draws(
        &self,
        id: &crate::world::DrawKey,
        root: Frame,
        height: f64,
        pose: &[Layer],
        tint: Option<[f32; 3]>,
        swing: sway::Swing,
    ) -> (&Model, three_d_animation::Mat4, Posed, Vec<SceneDraw>) {
        let height = height * f64::from(self.height);
        let placement = self.model.placement(root, height);
        let posed = self.model.frame_pose(pose, swing);
        let mut draws = self
            .model
            .draws_posed(id, placement, &posed, tint, self.hood);
        draws.extend(
            self.plates
                .draws(id, &self.model, placement, &posed, tint, |_| true),
        );
        draws.extend(self.items.draws_swung(
            &id.part(crate::world::keys::Part::Worn),
            &self.model,
            placement,
            &posed,
            tint,
            swing,
            None,
            Carry::default(),
        ));
        (&self.model, placement, posed, draws)
    }
}

/// The embedded files of `figure`'s bundle.
fn bundle(figure: Figure) -> crate::bundled::Files {
    match figure {
        Figure::Male => ranger_bundle::files(),
        Figure::Female => ranger_female_bundle::files(),
    }
}

/// The embedded file `path` of `figure`'s bundle.
pub(super) fn file(figure: Figure, path: &str) -> &'static [u8] {
    match figure {
        Figure::Male => ranger_file(path),
        Figure::Female => bundle(figure)
            .get(path)
            .unwrap_or_else(|| panic!("{} file {path} is embedded", figure.character())),
    }
}

/// The Redbrand faction kit's entries and resources (#675, asset-tooling #522), embedded by
/// `build.rs` when `scripts/fetch-bundles.sh` fetched it; empty otherwise.
mod redbrand_bundle {
    include!(concat!(env!("OUT_DIR"), "/redbrand_bundle.rs"));
}

/// The Redbrand kit's `redbrand-descriptor`; empty when the kit was not fetched.
mod redbrand_descriptor {
    include!(concat!(env!("OUT_DIR"), "/redbrand_descriptor.rs"));
}

/// The Redbrand kit's descriptor, None when the kit was not fetched before the build.
fn kit() -> Option<&'static Value> {
    static KIT: OnceLock<Option<Value>> = OnceLock::new();
    KIT.get_or_init(|| {
        let text = redbrand_descriptor::DESCRIPTOR;
        (!text.is_empty())
            .then(|| serde_json::from_str(text).expect("the Redbrand kit descriptor is JSON"))
    })
    .as_ref()
}

/// The hair and beard kit's entries and resources (#677, asset-tooling #525), embedded by
/// `build.rs` when `scripts/fetch-bundles.sh` fetched it; empty otherwise.
mod hair_bundle {
    include!(concat!(env!("OUT_DIR"), "/hair_bundle.rs"));
}

/// The hair kit's `hair-descriptor`; empty when the kit was not fetched.
mod hair_descriptor {
    include!(concat!(env!("OUT_DIR"), "/hair_descriptor.rs"));
}

/// The hair kit's descriptor, None when the kit was not fetched before the build.
fn hair_kit() -> Option<&'static Value> {
    static KIT: OnceLock<Option<Value>> = OnceLock::new();
    KIT.get_or_init(|| {
        let text = hair_descriptor::DESCRIPTOR;
        (!text.is_empty())
            .then(|| serde_json::from_str(text).expect("the hair kit descriptor is JSON"))
    })
    .as_ref()
}

/// The embedded files of a kit.
type KitFiles = crate::bundled::Files;

/// The embedded kit glTF of entry `key` in `variant` for `figure`, with its kit's files, if a
/// kit has it: the Redbrand kit, or the hair kit, whose pieces are fitted to the male head.
fn kit_file(figure: Figure, key: &str, variant: &str) -> Option<(&'static str, KitFiles)> {
    let id = if variant == "default" {
        key.to_owned()
    } else {
        format!("{key}/{variant}")
    };
    let path = |entries: &'static [(&'static str, &'static str)]| {
        entries
            .iter()
            .find(|(entry, _)| *entry == id)
            .map(|(_, path)| *path)
    };
    path(redbrand_bundle::ENTRIES)
        .map(|path| (path, redbrand_bundle::files()))
        .or_else(|| {
            path(hair_bundle::ENTRIES)
                .filter(|_| figure == Figure::Male)
                .map(|path| (path, hair_bundle::files()))
        })
}

#[cfg(target_arch = "wasm32")]
pub(super) fn request_kit_piece(key: &str, variant: &str) {
    if let Some((path, files)) = kit_file(Figure::Male, key, variant) {
        let _ = files.ready(path);
    }
}

#[cfg(target_arch = "wasm32")]
pub(super) fn request_hair(look: &super::PlayerLook) {
    let Some((entry, fit)) = look.hair_piece() else {
        return;
    };
    match fit.kit {
        super::HairKit::HairKit => request_kit_piece(entry, presets::HAIR_VARIANT),
        super::HairKit::Body => {
            if let Some(path) = super::garments::body_hair(look.figure, entry) {
                let _ = super::garments::body_files(look.figure).ready(path);
            }
        }
        super::HairKit::Textured => {
            if let Some(path) = textured_path(entry, fit.variant) {
                let _ = textured_hair_bundle::files().ready(path);
            }
        }
    }
}

/// The hair kit's piece `key` in the tintable variant; None without the kit.
pub(super) fn kit_hair(key: &str) -> Option<Model> {
    kit_file(Figure::Male, key, presets::HAIR_VARIANT)?;
    // None too while its files are not at hand (#1470), the try around it having missed art.
    crate::bundled::whole(|| entry(Figure::Male, key, presets::HAIR_VARIANT).clone())
}

/// The hair kit's beard `key` (#677) in its `default` variant; None without the kit.
pub(super) fn kit_beard(key: &str) -> Option<Model> {
    kit_file(Figure::Male, key, "default")?;
    crate::bundled::whole(|| entry(Figure::Male, key, "default").clone())
}

/// The textured hair kit's entries and resources (#1373, asset-tooling #557), embedded by
/// `build.rs` when `scripts/fetch-bundles.sh` fetched it; empty otherwise.
mod textured_hair_bundle {
    include!(concat!(env!("OUT_DIR"), "/textured_hair_bundle.rs"));
}

/// The textured hair kit's `textured-hair-descriptor`; empty when the kit was not fetched.
mod textured_hair_descriptor {
    include!(concat!(env!("OUT_DIR"), "/textured_hair_descriptor.rs"));
}

/// The textured hair kit's descriptor, None when the kit was not fetched before the build.
pub(super) fn textured_hair_kit() -> Option<&'static Value> {
    static KIT: OnceLock<Option<Value>> = OnceLock::new();
    KIT.get_or_init(|| {
        let text = textured_hair_descriptor::DESCRIPTOR;
        (!text.is_empty())
            .then(|| serde_json::from_str(text).expect("the textured hair kit descriptor is JSON"))
    })
    .as_ref()
}

/// The textured hair kit's piece `key` in the fit `variant` (`male`, `female`), parsed once per
/// call site's cache; None without the kit or the piece.
pub(super) fn textured_hair(key: &str, variant: &str) -> Option<Model> {
    let path = textured_path(key, variant)?;
    if !textured_hair_bundle::files().ready(path) {
        return None;
    }
    Model::parse(&bundle_glb(path, textured_hair_bundle::files()), "").ok()
}

fn textured_path(key: &str, variant: &str) -> Option<&'static str> {
    let id = format!("{key}/{variant}");
    textured_hair_bundle::ENTRIES
        .iter()
        .find(|(entry, _)| *entry == id)
        .map(|(_, path)| *path)
}

/// The textured hair kit's styles as `humanoid-appearance` hair rows of both fits, for the chains
/// their braids declare; empty without the kit.
pub(super) fn textured_hair_looks() -> &'static [Value] {
    static LOOKS: OnceLock<Vec<Value>> = OnceLock::new();
    LOOKS.get_or_init(|| {
        textured_hair_kit().map_or_else(Vec::new, |kit| {
            Figure::VARIANTS
                .iter()
                .map(|&figure| {
                    presets::with_textured_hair_kit(
                        &serde_json::json!({}),
                        kit,
                        presets::textured_variant(figure),
                    )
                })
                .collect()
        })
    })
}

/// Whether `key` is a whole figure of `figure`'s rig: the figure itself, or a faction kit's
/// outfit entry, which plays the figure's clips by joint name.
fn is_figure(figure: Figure, key: &str) -> bool {
    key == figure.character()
        || kit().is_some_and(|kit| {
            list(&kit["outfits"])
                .iter()
                .flat_map(|outfit| list(&outfit["skins"]))
                .any(|skin| skin["entry"] == key)
        })
}

/// `figure`'s appearance with the game's presets (`presets::figure_appearance`): the male's
/// with the Redbrand kit's outfit, the hair kit's pieces and the enemy presets beside the bundle's
/// own, the female's as published.
pub(super) fn look(figure: Figure) -> &'static Value {
    static MALE: OnceLock<Value> = OnceLock::new();
    static FEMALE: OnceLock<Value> = OnceLock::new();
    match figure {
        Figure::Male => MALE.get_or_init(|| {
            presets::figure_appearance(figure, appearance(), kit(), hair_kit(), None)
        }),
        Figure::Female => FEMALE.get_or_init(|| {
            let bundle: Value =
                serde_json::from_slice(file(figure, ranger_female_bundle::APPEARANCE))
                    .expect("the appearance descriptor is JSON");
            presets::figure_appearance(figure, &bundle, None, None, None)
        }),
    }
}

fn sockets(figure: Figure) -> &'static Value {
    static MALE: OnceLock<Value> = OnceLock::new();
    static FEMALE: OnceLock<Value> = OnceLock::new();
    let (cell, path) = match figure {
        Figure::Male => (&MALE, ranger_bundle::SOCKETS),
        Figure::Female => (&FEMALE, ranger_female_bundle::SOCKETS),
    };
    cell.get_or_init(|| {
        serde_json::from_slice(file(figure, path)).expect("the sockets descriptor is JSON")
    })
}

/// The glTF nodes of `figure`'s toggleable hood (`humanoid-appearance` part `outfit.hood`).
fn hood(figure: Figure) -> &'static [String] {
    static MALE: OnceLock<Vec<String>> = OnceLock::new();
    static FEMALE: OnceLock<Vec<String>> = OnceLock::new();
    let cell = match figure {
        Figure::Male => &MALE,
        Figure::Female => &FEMALE,
    };
    cell.get_or_init(|| {
        find(&look(figure)["parts"], "id", &"outfit.hood".into())
            .map(|part| strings(&part["nodes"]))
            .unwrap_or_default()
    })
}

/// The clip library shared by `figure`'s outfit variants, its base family decoded once (#898).
pub(super) fn clips(figure: Figure) -> &'static ClipLibrary {
    static FEMALE: OnceLock<ClipLibrary> = OnceLock::new();
    match figure {
        Figure::Male => ranger_clips(),
        Figure::Female => FEMALE.get_or_init(|| {
            ClipLibrary::new(
                ranger_female_bundle::CLIP_FAMILIES,
                ranger_female_bundle::CLIPS,
                |path| file(figure, path),
            )
        }),
    }
}

/// `figure`'s cloth chain poses by clip (#500).
pub(super) fn secondary(figure: Figure) -> &'static BTreeMap<String, SecondaryPose> {
    static FEMALE: OnceLock<BTreeMap<String, SecondaryPose>> = OnceLock::new();
    match figure {
        Figure::Male => super::ranger_secondary(),
        Figure::Female => {
            FEMALE.get_or_init(|| secondary_of(file(figure, ranger_female_bundle::MOTIONS)))
        }
    }
}

fn list(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

/// `[r, g, b, …]` as a linear colour.
fn rgb(value: &Value) -> Option<[f32; 3]> {
    let c = value.as_array().filter(|c| c.len() >= 3)?;
    Some(std::array::from_fn(|i| c[i].as_f64().unwrap_or(1.) as f32))
}

fn find<'a>(items: &'a Value, key: &str, id: &Value) -> Option<&'a Value> {
    list(items).iter().find(|item| item[key] == *id)
}

/// The morph weights of an appearance option (`face`, `ages` or `builds`); none for None.
fn morphs(option: Option<&Value>) -> BTreeMap<String, f32> {
    option
        .and_then(|option| option["morphs"].as_object())
        .into_iter()
        .flatten()
        .filter_map(|(target, weight)| Some((target.clone(), weight.as_f64()? as f32)))
        .collect()
}

/// The face morph weights of `preset` on `figure`'s outfit `variant`: each `face` feature's
/// chosen option, or its default; none when the bundle's face keys do not cover the variant.
pub(in crate::presentation) fn face_morphs(
    figure: Figure,
    preset: &Value,
    variant: &str,
) -> BTreeMap<String, f32> {
    let face = &look(figure)["face"];
    if !list(&face["variants"]).iter().any(|v| v == variant) {
        return BTreeMap::new();
    }
    let mut weights = BTreeMap::new();
    for feature in list(&face["features"]) {
        let options = &feature["options"];
        let chosen = feature["id"]
            .as_str()
            .and_then(|id| find(options, "id", &preset["face"][id]));
        weights.extend(morphs(
            chosen.or_else(|| find(options, "id", &feature["default"])),
        ));
    }
    weights
}

/// The painted head skin (asset-tooling #380) `preset` wears on `figure`: the head material and
/// the base-colour image of the `headSkins` texture for its skin, its age's skin and, when it
/// shows stubble, the stubble shade of its hair tint. None for the authored skin, and on a
/// figure without head skins.
fn head_skin(figure: Figure, preset: &Value) -> Option<(&'static str, &'static gltf::image::Data)> {
    let look = look(figure);
    let skins = &look["headSkins"];
    let age = find(&look["ages"]["options"], "id", &preset["age"])
        .and_then(|age| age["skin"].as_str())
        .unwrap_or("base");
    let shade = if preset["stubble"] == true {
        preset["tint"]
            .as_str()
            .and_then(|tint| skins["stubbleShades"][tint].as_str())
    } else {
        None
    };
    let painted = list(&skins["textures"]).iter().find(|texture| {
        texture["skin"] == preset["skin"]
            && texture["age"] == age
            && texture["stubble"].as_str() == shade
    })?;
    let image = head_skin_image(
        figure,
        skins["entry"].as_str()?,
        painted["material"].as_str()?,
    )?;
    Some((skins["material"].as_str()?, image))
}

/// The base-colour image of material `name` in `figure`'s head-skin entry `key`,
/// decoded once per process; None when the entry is not embedded or has no such textured
/// material. Only the male bundle publishes head skins.
fn head_skin_image(figure: Figure, key: &str, name: &str) -> Option<&'static gltf::image::Data> {
    type Images = HashMap<String, Option<&'static gltf::image::Data>>;
    static ENTRY: OnceLock<Option<(gltf::Document, Vec<gltf::buffer::Data>)>> = OnceLock::new();
    static IMAGES: OnceLock<Mutex<Images>> = OnceLock::new();
    if figure != Figure::Male {
        return None;
    }
    let path = entry_path(figure, key, "default")?;
    if !bundle(figure).ready(path) {
        return None;
    }
    let (document, buffers) = ENTRY
        .get_or_init(|| {
            let gltf = gltf::Gltf::from_slice(&bundle_glb(path, bundle(figure))).ok()?;
            let buffers = gltf::import_buffers(&gltf.document, None, gltf.blob).ok()?;
            Some((gltf.document, buffers))
        })
        .as_ref()?;
    *IMAGES
        .get_or_init(Mutex::default)
        .lock()
        .expect("the head skin cache is not poisoned")
        .entry(name.to_owned())
        .or_insert_with(|| {
            let material = document.materials().find(|m| m.name() == Some(name))?;
            let texture = material.pbr_metallic_roughness().base_color_texture()?;
            let image = decode_glb_image(texture.texture().source(), buffers).ok()?;
            Some(Box::leak(Box::new(image)))
        })
}

/// The embedded glTF path of entry `key` in `variant` of `figure`'s download or the equipment's.
fn entry_path(figure: Figure, key: &str, variant: &str) -> Option<&'static str> {
    let entries = match figure {
        Figure::Male => ranger_bundle::ENTRIES,
        Figure::Female => ranger_female_bundle::ENTRIES,
    };
    let id = format!("{key}/{variant}");
    entries
        .iter()
        .find(|(entry, _)| *entry == id)
        .map(|(_, path)| *path)
}

fn embedded(figure: Figure, key: &str, variant: &str) -> bool {
    kit_file(figure, key, variant).is_some() || entry_path(figure, key, variant).is_some()
}

/// An entry of `figure`'s bundle imported once per process: the figure in an outfit variant with
/// its shared clips, or an item.
///
/// While the entry's files are not at hand (#1470) this is a model of nothing and the look
/// being tried has missed art (`crate::bundled::attempt`): its caller keeps and draws none of it.
fn entry(figure: Figure, key: &str, variant: &str) -> &'static Model {
    static MODELS: OnceLock<Mutex<HashMap<(Figure, String), &'static Model>>> = OnceLock::new();
    static NOTHING: OnceLock<Model> = OnceLock::new();
    let mut models = MODELS
        .get_or_init(Mutex::default)
        .lock()
        .expect("the model cache is not poisoned");
    let id = (figure, format!("{key}/{variant}"));
    if let Some(model) = models.get(&id) {
        return model;
    }
    let (path, files) = kit_file(figure, key, variant).unwrap_or_else(|| {
        let path = entry_path(figure, key, variant)
            .unwrap_or_else(|| panic!("{} embeds {key}/{variant}", figure.character()));
        (path, bundle(figure))
    });
    if !files.ready(path) {
        return NOTHING.get_or_init(Model::empty);
    }
    models.entry(id).or_insert_with(|| {
        // A kit entry (#675, #677) is a gltf-resources-v1 entry and the figure's own a published
        // download (#866), each packed into one GLB with its views decoded and textures transcoded.
        let bytes = bundle_glb(path, files);
        let bytes = bytes.as_slice();
        let model = if is_figure(figure, key) {
            Model::parse_with_clips(bytes, Kind::Ranger.clips().idle, Some(clips(figure)), false)
                .map(|model| model.with_secondary(secondary(figure)))
        } else {
            Model::parse(bytes, "")
        };
        Box::leak(Box::new(model.expect("a Ranger entry is valid glTF")))
    })
}

/// The outfit `preset` wears and its skin's figure entry and variant, in `figure`'s look.
fn variant(figure: Figure, preset: &Value) -> Option<(&'static Value, &'static str, &'static str)> {
    let outfit = find(&look(figure)["outfits"], "id", &preset["outfit"])?;
    let (key, variant) = skin_entry(figure, find(&outfit["skins"], "id", &preset["skin"])?)?;
    Some((outfit, key, variant))
}

/// An outfit skin's figure entry and variant: a faction kit's outfit names its kit `entry`
/// (#675), the figure's own outfits are variants of the figure.
fn skin_entry(figure: Figure, skin: &'static Value) -> Option<(&'static str, &'static str)> {
    let key = skin["entry"].as_str().unwrap_or(figure.character());
    Some((key, skin["variant"].as_str()?))
}

/// Every entry `resident`'s looks draw: for a varied preset, both skins and every
/// tintable hairstyle.
fn files(resident: Resident) -> Option<Vec<(String, String)>> {
    let figure = resident.figure();
    let look = look(figure);
    let preset = find(&look["presets"], "id", &resident.preset().into())?;
    let (outfit, key, own) = variant(figure, preset)?;
    let mut files = Vec::new();
    let variants: Vec<(&str, &str)> = if resident.varied() {
        list(&outfit["skins"])
            .iter()
            .filter_map(|skin| skin_entry(figure, skin))
            .collect()
    } else {
        vec![(key, own)]
    };
    for (key, variant) in variants {
        files.push((key.to_owned(), variant.to_owned()));
    }
    if let Some(armor) = outfit["armor"]["entry"].as_str() {
        files.push((armor.to_owned(), "default".to_owned()));
    }
    if let Some(beards) = look["facialHair"]["entry"].as_str() {
        files.push((beards.to_owned(), "default".to_owned()));
    }
    // The hair kit's beards are one entry each (#677).
    for option in list(&look["facialHair"]["options"]) {
        if let Some(beard) = option["entry"].as_str() {
            files.push((beard.to_owned(), "default".to_owned()));
        }
    }
    if let Some(headwear) = preset["headwear"].as_str() {
        files.push((headwear.to_owned(), "default".to_owned()));
    }
    let hair = if resident.varied() && preset["headwear"].is_null() {
        presets::tintable_hair(look)
    } else {
        preset["hair"]
            .as_str()
            .map(str::to_owned)
            .into_iter()
            .collect()
    };
    files.extend(
        hair.into_iter()
            .map(|style| (style, presets::HAIR_VARIANT.to_owned())),
    );
    Some(files)
}

/// Whether every resident's and humanoid enemy's preset can be drawn from the embedded
/// downloads. Residents stay hidden while their art is unavailable.
pub(in crate::presentation) fn residents_drawable() -> bool {
    let missing: Vec<String> = Resident::VARIANTS
        .iter()
        .flat_map(|&resident| {
            files(resident).map_or_else(
                || vec![format!("the preset {}", resident.preset())],
                |files| {
                    files
                        .into_iter()
                        .filter(|(key, variant)| !embedded(resident.figure(), key, variant))
                        .map(|(key, variant)| format!("{key}/{variant}"))
                        .collect()
                },
            )
        })
        .collect();
    if !missing.is_empty() {
        eprintln!(
            "resident models unavailable: missing {} (run scripts/fetch-bundles.sh)",
            missing.join(", ")
        );
    }
    missing.is_empty()
}

/// The look `resident` wears: its preset, or with a `variety` seed its own variation of it,
/// built once per process on first use; None while a file of it is not at hand (#1470).
pub(in crate::presentation) fn resident_look(
    resident: Resident,
    variety: Option<u32>,
) -> Option<&'static ResidentLook> {
    /// Built looks by preset id and variety seed.
    type Looks = HashMap<(&'static str, Option<u32>), &'static ResidentLook>;
    static LOOKS: OnceLock<Mutex<Looks>> = OnceLock::new();
    let id = resident.preset();
    let key = (id, variety.filter(|_| resident.varied()));
    if let Some(look) = LOOKS
        .get_or_init(Mutex::default)
        .lock()
        .expect("the look cache is not poisoned")
        .get(&key)
    {
        return Some(look);
    }
    let figure = resident.figure();
    let preset = match key.1 {
        Some(seed) => presets::vary_preset(look(figure), id, seed),
        None => find(&look(figure)["presets"], "id", &id.into()).cloned(),
    }
    .unwrap_or_else(|| panic!("the appearance declares the preset {id}"));
    // A look dressed in a model of nothing is not one: it is dropped and tried again.
    let built: &'static ResidentLook =
        Box::leak(Box::new(crate::bundled::whole(|| dress(figure, &preset))?));
    // The first look built wins: a thread that dressed the same look meanwhile draws that one,
    // so every presentation in the process shares one model per look (and its upload keys).
    let mut looks = LOOKS
        .get_or_init(Mutex::default)
        .lock()
        .expect("the look cache is not poisoned");
    looks.entry(key).or_insert(built);
    Some(looks[&key])
}

/// Dresses `figure` in `preset`, as the browser's `residentLooks` and resident `instantiate`.
fn dress(figure: Figure, preset: &Value) -> ResidentLook {
    let look = look(figure);
    let (outfit, key, variant) =
        variant(figure, preset).expect("the preset names its skin's outfit variant");
    let mut model = entry(figure, key, variant).clone();
    // The painted head skin first: the skin tone below multiplies it as it does the plain one.
    if let Some((material, image)) = head_skin(figure, preset) {
        model.reskin(material, image);
    }
    model.morph(
        Some(&strings(&look["face"]["nodes"])),
        &face_morphs(figure, preset, variant),
    );
    let tint =
        find(&look["tints"], "id", &preset["tint"]).and_then(|tint| rgb(&tint["baseColorFactor"]));
    let eyebrows = &look["eyebrows"];
    if let (Some(tint), true) = (tint, eyebrows["followsHairTint"] == true) {
        model.recolor(
            Some(&strings(&eyebrows["nodes"])),
            &strings(&eyebrows["tintMaterials"]),
            tint,
        );
    }
    if let Some(faction) = rgb(&preset["faction"]) {
        model.recolor(None, &strings(&outfit["faction"]["materials"]), faction);
    }
    let tones = &look["skinTones"];
    if tones["skin"] == preset["skin"]
        && let Some(tone) = find(&tones["tones"], "id", &preset["tone"])
            .and_then(|tone| rgb(&tone["baseColorFactor"]))
    {
        model.recolor(None, &strings(&tones["materials"]), tone);
    }
    let held = |socket_id: &str, model: Model| {
        let (joint, matrix) = socket(sockets(figure), socket_id);
        (socket_id.to_owned(), model, joint, matrix)
    };
    let mut plates = Vec::new();
    let hidden = strings(&preset["hiddenArmor"]);
    if let Some(armor) = outfit["armor"]["entry"].as_str() {
        for piece in list(&outfit["armor"]["pieces"]) {
            let (Some(node), Some(at)) = (piece["node"].as_str(), piece["socket"].as_str()) else {
                continue;
            };
            if !hidden.iter().any(|hidden| hidden == node) {
                plates.push(held(at, entry(figure, armor, "default").piece(node)));
            }
        }
    }
    let facial = &look["facialHair"];
    let beard_tint = find(&facial["tints"], "id", &preset["tint"])
        .and_then(|tint| rgb(&tint["baseColorFactor"]));
    for id in strings(&preset["facialHair"]) {
        let option = find(&facial["options"], "id", &id.as_str().into())
            .unwrap_or_else(|| panic!("the appearance declares the beard {id}"));
        // A hair kit beard is its own entry; the bundle's share one entry's nodes.
        let mut beard = match option["entry"].as_str() {
            Some(piece) => entry(figure, piece, "default").clone(),
            None => entry(
                figure,
                facial["entry"].as_str().expect("a beards entry"),
                "default",
            )
            .piece(option["node"].as_str().expect("a beard node")),
        };
        if let Some(tint) = beard_tint {
            beard.recolor(None, &strings(&option["tintMaterials"]), tint);
        }
        plates.push(held(
            option["socket"].as_str().expect("a beard socket"),
            beard,
        ));
    }
    let mut items = Vec::new();
    if let Some(headwear) = preset["headwear"].as_str() {
        let at = find(&look["headwear"], "entry", &headwear.into())
            .and_then(|item| item["socket"].as_str())
            .unwrap_or("head.armor");
        let (joint, matrix) = socket(sockets(figure), at);
        items.push((entry(figure, headwear, "default").clone(), joint, matrix));
    }
    if let Some(style) = preset["hair"].as_str() {
        let mut hair = entry(figure, style, presets::HAIR_VARIANT).clone();
        if figure == Figure::Male && style == "hair.long" {
            // The male long locks are authored lower than the buzzed scalp in the same asset.
            hair.lift("Hair_Long", 0.1);
        }
        if let Some(tint) = tint {
            let materials = find(&look["hair"], "entry", &style.into())
                .map(|style| strings(&style["tintMaterials"]))
                .unwrap_or_default();
            hair.recolor(None, &materials, tint);
        }
        let (joint, matrix) = socket(sockets(figure), "head.hair");
        items.push((hair, joint, matrix));
    }
    // The age and build keys after the face, on everything worn: build targets are on the body,
    // armour, hair and beards, age targets on the head, brows and beards.
    let mut body = morphs(find(&look["ages"]["options"], "id", &preset["age"]));
    body.extend(morphs(find(
        &look["builds"]["options"],
        "id",
        &preset["build"],
    )));
    if !body.is_empty() {
        model.morph(None, &body);
        for (_, plate, _, _) in &mut plates {
            plate.morph(None, &body);
        }
        for (item, _, _) in &mut items {
            item.morph(None, &body);
        }
    }
    ResidentLook {
        model,
        plates: Plates { items: plates },
        items: Equipment {
            stowed: vec![None; items.len()],
            hanging: vec![false; items.len()],
            sheaths: vec![None; items.len()],
            throwables: None,
            crossbow: None,
            offhand: None,
            surface: Vec::new(),
            book: None,
            seats: Mutex::default(),
            chains: Vec::new(),
            items,
            bow: None,
        },
        height: preset["height"].as_f64().map_or(1., |height| height as f32),
        hood: hood(figure),
    }
}

/// [`resident_look`] in a build that holds its files, as a test's does.
#[cfg(test)]
fn held_look(resident: Resident, variety: Option<u32>) -> &'static ResidentLook {
    resident_look(resident, variety).expect("the build holds its files")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loose_gear_follows_reversals_and_resets_without_turning_its_parent() {
        let hair = textured_hair("hair.box-braids", "male").unwrap();
        let beard = kit_beard("beard.long").unwrap();
        let scarf = entry(Figure::Male, "redbrand.kit.outfit", "default");
        let models = [
            (&hair, "braids_back_01"),
            (&beard, "beard_01"),
            (scarf, "scarf_01"),
        ];
        let frame = [0., 0., 0., 1.];
        let motion = |x| sway::Motion {
            feet: [x, 0., 0.],
            yaw: 0.,
            distance: 3.,
            dt: 1. / 60.,
            reduced: false,
            actions: 0,
        };
        let reverse = |spring: &mut sway::Sway, sign: f64| {
            for i in 0..10 {
                spring.advance(motion(sign * f64::from(i) * 0.05));
            }
            spring.advance(motion(sign * 0.4))
        };
        let mut spring = sway::Sway::default();
        let right = reverse(&mut spring, 1.);
        let left = reverse(&mut sway::Sway::default(), -1.);
        assert!(right.roll * left.roll < 0.);
        for (model, root) in models {
            let node = model
                .node(root)
                .unwrap_or_else(|| panic!("missing bone {root}"));
            let parent = model.parents[node].unwrap();
            let rest = model.globals(&[]);
            let a = model.globals_swung(&[], right, frame);
            let b = model.globals_swung(&[], left, frame);
            assert_eq!(a[parent], rest[parent]);
            assert_ne!(a[node], b[node], "{root} should trail opposite turns");
            assert!(
                model
                    .chains()
                    .iter()
                    .any(|chain| chain.nodes.first() == Some(&node))
            );
        }
        let quiver =
            Equipment::loadout(mmorpg_presentation::units::imported::Loadout::BowAndQuiver);
        assert!(quiver.hanging.contains(&true));
        let axe = Equipment::loadout(mmorpg_presentation::units::imported::Loadout::GreatAxe);
        assert_eq!(axe.hanging, [false]);
        let mut worn = "braids";
        sway::wear(&mut worn, &mut spring, "beard");
        assert!(spring.advance(motion(0.)).is_rest());
        for hidden in [false, true] {
            reverse(&mut spring, 1.);
            assert!(
                spring
                    .advance(sway::Motion {
                        reduced: !hidden,
                        distance: if hidden { 500. } else { 3. },
                        ..motion(0.35)
                    })
                    .is_rest()
            );
            assert!(spring.advance(motion(0.4)).is_rest());
        }
    }

    #[test]
    fn residents_and_enemies_dress_in_their_presets() {
        assert!(residents_drawable());
        let brute = held_look(Resident::RedbrandBrute, Some(3));
        // Plate less the bascinet, under the Ironcrest helm, and maybe a beard.
        assert!(brute.plates.items.len() >= 7);
        assert_eq!(brute.items.items.len(), 1);
        assert!(std::ptr::eq(
            brute,
            held_look(Resident::RedbrandBrute, Some(3))
        ));
        // With the Redbrand kit fetched (#675), the bandits wear its belt and bracers.
        if kit().is_some() {
            let bandit = held_look(Resident::RedbrandBandit, Some(4));
            let sockets: Vec<&str> = bandit
                .plates
                .items
                .iter()
                .map(|item| item.0.as_str())
                .collect();
            for socket in ["pelvis.armor", "lowerarm_l.armor", "lowerarm_r.armor"] {
                assert!(sockets.contains(&socket), "the bandit's {socket} plate");
            }
        }
        let garrick = held_look(Resident::Garrick, Some(9));
        assert!(std::ptr::eq(garrick, held_look(Resident::Garrick, None)));
        // Garrick's long hair, and two beards among his plates.
        assert_eq!(garrick.items.items.len(), 1);
        // His broad face and narrow eyes are baked into the head.
        let preset = find(
            &look(Figure::Male)["presets"],
            "id",
            &"enemy.redbrand.garrick".into(),
        )
        .cloned()
        .expect("Garrick's preset");
        let (_, _, variant) = variant(Figure::Male, &preset).expect("his outfit variant");
        let authored = entry(Figure::Male, "humanoid.ranger.male", variant);
        assert!(
            garrick
                .model
                .primitives
                .iter()
                .zip(&authored.primitives)
                .any(|(own, base)| own.positions != base.positions)
        );
        let mut aged_preset = preset;
        aged_preset["age"] = "age.old".into();
        assert!(
            head_skin(Figure::Male, &aged_preset)
                .is_some_and(|(_, image)| !image.pixels.is_empty()),
            "the resident's painted age skin decodes from the fetched kit"
        );
    }

    #[test]
    fn hilda_wears_the_tanner_look_on_the_female_figure() {
        let hilda = held_look(Resident::Tanner, Some(2));
        // Only the tanner's belt on the pelvis: no beards on the female figure.
        assert_eq!(hilda.plates.items.len(), 1);
        assert_eq!(hilda.plates.items[0].0, "pelvis.armor");
        // Her buns, and no headwear.
        assert_eq!(hilda.items.items.len(), 1);
        // The preset's broad face and nose are baked into her head.
        let preset = find(
            &look(Figure::Female)["presets"],
            "id",
            &"resident.tanner".into(),
        )
        .cloned()
        .expect("the tanner preset");
        let (_, _, variant) = variant(Figure::Female, &preset).expect("her outfit variant");
        assert_eq!(variant, "outfit.tanner.skin.light");
        let authored = entry(Figure::Female, "humanoid.ranger.female", variant);
        assert!(
            hilda
                .model
                .primitives
                .iter()
                .zip(&authored.primitives)
                .any(|(own, base)| own.positions != base.positions)
        );
    }
}

#[cfg(test)]
mod fit_tests {
    use super::*;

    /// Hilda's belt sits on her skirt and apron through rest, idle and walk (#1053).
    #[test]
    fn hildas_belt_sits_on_her_waist() {
        let hilda = held_look(Resident::Tanner, Some(2));
        let clips = Kind::Ranger.clips();
        for pose in [
            vec![],
            vec![Layer::single(clips.idle, 0.)],
            vec![Layer::single(clips.walk, 0.4)],
        ] {
            for (socket, closest, median) in
                super::super::fit::plate_gaps(&hilda.model, &hilda.plates, &pose, &[])
            {
                assert!(
                    closest < 0.03,
                    "{socket} clears her by {closest} m in {pose:?}"
                );
                assert!(
                    median < 0.06,
                    "{socket} stands {median} m off her in {pose:?}"
                );
            }
        }
    }
}
