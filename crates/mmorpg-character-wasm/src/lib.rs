//! Browser bindings for the shared character record and appearance editor.
//!
//! Linked by both browser backends so the WebGPU picker can use the authored creator and
//! durable record before the page loads the zone simulation and wire bindings.

use mmorpg_characters::{CharacterStore, EntryBackend, EntryChange, LeaseHolder, StoreError};
use mmorpg_core::CharacterId;
use mmorpg_greyhaven::terrain_zone::TerrainZone;
use mmorpg_local_host::host::{self, LOCAL_ZONE_ID};
use wasm_bindgen::prelude::{JsError, JsValue, wasm_bindgen};

#[wasm_bindgen]
extern "C" {
    /// The page's character entry storage:
    /// `{ read(key: string): Uint8Array | undefined; write(key: string, entry: Uint8Array): void }`.
    /// Calls are synchronous, so updates within the page never interleave;
    /// the page keeps other pages away from a character it plays.
    pub type CharacterEntries;

    #[wasm_bindgen(method, catch)]
    fn read(this: &CharacterEntries, key: &str) -> Result<Option<Vec<u8>>, JsValue>;

    #[wasm_bindgen(method, catch)]
    fn write(this: &CharacterEntries, key: &str, entry: &[u8]) -> Result<(), JsValue>;
}

#[doc(hidden)]
pub struct PageEntries<'a>(&'a CharacterEntries);

impl EntryBackend for PageEntries<'_> {
    fn read(&self, id: &CharacterId) -> Result<Option<Vec<u8>>, StoreError> {
        self.0.read(id.as_str()).map_err(storage_error)
    }

    fn update(&mut self, id: &CharacterId, change: &mut EntryChange<'_>) -> Result<(), StoreError> {
        let current = EntryBackend::read(self, id)?;
        let next = change(current.as_deref())?;
        self.0.write(id.as_str(), &next).map_err(storage_error)
    }
}

fn storage_error(error: JsValue) -> StoreError {
    StoreError::Backend(
        error
            .as_string()
            .unwrap_or_else(|| "the page's character storage failed".to_owned()),
    )
}

#[doc(hidden)]
pub fn store(entries: &CharacterEntries) -> CharacterStore<PageEntries<'_>> {
    CharacterStore::new(PageEntries(entries))
}

#[doc(hidden)]
pub fn character_id(value: &str) -> Result<CharacterId, JsError> {
    CharacterId::new(value).map_err(|error| JsError::new(&error.to_string()))
}

/// The committed level of a stored character, or `undefined` if it was
/// never stored. Reads only the committed record, like a global profile query.
#[wasm_bindgen(js_name = committedLevel)]
pub fn committed_level(entries: &CharacterEntries, character: &str) -> Result<Option<u8>, JsError> {
    let id = character_id(character)?;
    store(entries)
        .committed(&id)
        .map(|committed| committed.map(|committed| committed.record.level))
        .map_err(|error| JsError::new(&error.to_string()))
}

/// The zones a world can start in (#2117) as JSON rows in offer order, the default first: `name`
/// (as `?start=` gives it), `zone` (its ID), `title`, and the `area` and `areaName` a new
/// character starts in.
#[wasm_bindgen(js_name = startZones)]
#[must_use]
pub fn start_zones() -> String {
    let rows: Vec<_> = TerrainZone::ALL
        .into_iter()
        .map(|zone| {
            let area = zone.start_area();
            serde_json::json!({
                "name": zone.directory(),
                "zone": zone.id().get(),
                "title": zone.title(),
                "area": area.map(|area| area.id().get()),
                "areaName": area.map(mmorpg_core::Area::name),
            })
        })
        .collect();
    serde_json::Value::from(rows).to_string()
}

/// The start zone (its ID) a stored character plays in: the one its committed location lies in,
/// or Greyhaven for one left in a zone no world starts in (the Redbrand Depths, whose entrance
/// is there). `undefined` for a character never stored, which starts where it was made to.
#[wasm_bindgen(js_name = committedZone)]
pub fn committed_zone(entries: &CharacterEntries, character: &str) -> Result<Option<u32>, JsError> {
    let id = character_id(character)?;
    let committed = store(entries)
        .committed(&id)
        .map_err(|error| JsError::new(&error.to_string()))?;
    Ok(committed.map(|committed| {
        TerrainZone::of_id(committed.record.location.zone_id)
            .unwrap_or_default()
            .id()
            .get()
    }))
}

/// The area of a stored character's committed location, or `undefined` if it was never stored
/// or stands outside every area (#240: the page loads that region's art first).
#[wasm_bindgen(js_name = committedArea)]
pub fn committed_area(entries: &CharacterEntries, character: &str) -> Result<Option<u32>, JsError> {
    let id = character_id(character)?;
    let committed = store(entries)
        .committed(&id)
        .map_err(|error| JsError::new(&error.to_string()))?;
    Ok(committed.and_then(|committed| {
        let location = committed.record.location;
        let [x, _, z] = location.position;
        TerrainZone::of_id(location.zone_id)
            .unwrap_or_default()
            .areas()
            .area_at(x, z)
            .map(|area| area.id().get())
    }))
}

/// The items in `equipment` as JSON rows of `slot` and `name`, in slot order.
fn worn_items(equipment: &[Option<mmorpg_core::ItemId>]) -> String {
    let rows: Vec<_> = equipment
        .iter()
        .flatten()
        .filter_map(|&item| {
            let template = mmorpg_core::item_template(item)?;
            Some(serde_json::json!({
                "slot": mmorpg_client_model::items::slot_title(template.slot?),
                "name": template.name,
            }))
        })
        .collect();
    serde_json::Value::from(rows).to_string()
}

/// What a stored character wears ([`worn_items`]), or `undefined` if it was never stored.
#[wasm_bindgen(js_name = committedEquipment)]
pub fn committed_equipment(
    entries: &CharacterEntries,
    character: &str,
) -> Result<Option<String>, JsError> {
    let id = character_id(character)?;
    store(entries)
        .committed(&id)
        .map(|committed| committed.map(|committed| worn_items(committed.record.equipment.slots())))
        .map_err(|error| JsError::new(&error.to_string()))
}

/// What a new character of `class` enters with ([`worn_items`]).
#[wasm_bindgen(js_name = starterEquipment)]
pub fn starter_equipment(class: u8) -> Result<String, JsError> {
    let class = mmorpg_core::PlayerClass::from_code(class)
        .ok_or_else(|| JsError::new(&format!("no class {class}")))?;
    mmorpg_greyhaven::greyhaven_vale::install();
    let kit: Vec<_> = mmorpg_core::class_starter_items(class).map(Some).collect();
    Ok(worn_items(&kit))
}

/// The physique layout (#634, #1370) for the picker, as JSON: the fixed-point scale and neutral
/// value and the eleven values in canonical order (`key`, `cosmetic`). Only the cosmetic morphs
/// are player choices; the retired ones are held neutral. All of it is `mmorpg-core`'s; the page
/// holds only labels.
#[wasm_bindgen(js_name = physiqueModel)]
#[must_use]
pub fn physique_model() -> String {
    use mmorpg_core::PhysiqueParam;
    serde_json::json!({
        "scale": mmorpg_core::PHYSIQUE_SCALE,
        "neutral": mmorpg_core::PHYSIQUE_NEUTRAL,
        "params": PhysiqueParam::ALL.iter().map(|param| serde_json::json!({
            "key": param.key(),
            "cosmetic": param.is_cosmetic(),
        })).collect::<Vec<_>>(),
    })
    .to_string()
}

#[doc(hidden)]
pub fn physique(values: &[u16]) -> Result<mmorpg_core::Physique, JsError> {
    let values: [u16; mmorpg_core::PHYSIQUE_PARAMS] = values
        .try_into()
        .map_err(|_| JsError::new("a physique has exactly eleven values"))?;
    mmorpg_core::Physique::from_fixed(values).map_err(|error| JsError::new(&error.to_string()))
}

/// The committed physique of a stored character, or `undefined` if it was never stored. Retired
/// legacy values read neutral (#1370), as the character enters with them.
#[wasm_bindgen(js_name = committedPhysique)]
pub fn committed_physique(
    entries: &CharacterEntries,
    character: &str,
) -> Result<Option<Vec<u16>>, JsError> {
    let id = character_id(character)?;
    store(entries)
        .committed(&id)
        .map(|committed| {
            committed.map(|committed| {
                committed
                    .record
                    .appearance
                    .physique
                    .cosmetic()
                    .fixed()
                    .to_vec()
            })
        })
        .map_err(|error| JsError::new(&error.to_string()))
}

/// Saves the picker's physique `values` to a stored character outside any zone, under its lease
/// at `zoneEpoch` (above any earlier page's); the page must hold the character for this tab.
/// Returns `false`, changing nothing, for a character never stored: its first entry creates it
/// with the values (`LocalZone.enter`'s `physique`).
#[wasm_bindgen(js_name = customizePhysique)]
pub fn customize_physique(
    entries: &CharacterEntries,
    character: &str,
    values: &[u16],
    #[wasm_bindgen(js_name = zoneEpoch)] zone_epoch: u64,
) -> Result<bool, JsError> {
    let id = character_id(character)?;
    let physique = physique(values)?;
    let holder = LeaseHolder {
        zone_id: LOCAL_ZONE_ID,
        zone_epoch,
    };
    host::customize_stored_physique(&mut store(entries), &id, physique, holder).map_err(js_error)
}

#[doc(hidden)]
pub fn appearance(bytes: &[u8]) -> Result<mmorpg_core::Appearance, JsError> {
    mmorpg_protocol::decode_appearance_bytes(bytes)
        .map_err(|error| JsError::new(&error.to_string()))
}

/// A character's look (#1371) from the page's appearance save: hairstyle and hair colour ids
/// (`parted`, `brown`), the face as a JSON object of feature id to option id, and the eleven
/// fixed-point physique values, then the facial hair id (`full-beard`) and its own colour id
/// (`grey`, or `hair` to follow the hair; #1373) and the face detail JSON (#1372, [`face_detail`];
/// absent: the default skin and face). Returned as the durable appearance bytes every
/// other call takes. An id the catalogue does not know, or a missing one (an older or foreign
/// save), reads as that part's default, so a save always migrates; the physique must be valid.
///
/// # Errors
///
/// For a malformed physique or face object.
#[wasm_bindgen(js_name = appearanceFromSave)]
pub fn appearance_from_save(
    hair: &str,
    #[wasm_bindgen(js_name = hairColor)] hair_colour: &str,
    face: &str,
    physique: &[u16],
    #[wasm_bindgen(js_name = facialHair)] facial_hair: Option<String>,
    #[wasm_bindgen(js_name = facialHairColor)] facial_hair_colour: Option<String>,
    detail: Option<String>,
) -> Result<Vec<u8>, JsError> {
    use mmorpg_core::{Appearance, Face, FaceFeature, FacialHair, HairColour, HairStyle};
    let chosen: std::collections::BTreeMap<String, String> =
        serde_json::from_str(face).map_err(|error| JsError::new(&error.to_string()))?;
    let mut codes = Face::DEFAULT.codes();
    for (feature, code) in FaceFeature::ALL.into_iter().zip(&mut codes) {
        if let Some(option) = chosen.get(feature.key()) {
            *code = feature.option_code(option).unwrap_or(0);
        }
    }
    let look = Appearance {
        physique: self::physique(physique)?,
        hair: HairStyle::from_key(hair).unwrap_or_default(),
        hair_colour: HairColour::from_key(hair_colour).unwrap_or_default(),
        face: Face::from_codes(codes).map_err(|error| JsError::new(&error.to_string()))?,
        facial_hair: facial_hair
            .as_deref()
            .and_then(FacialHair::from_key)
            .unwrap_or_default(),
        facial_hair_colour: facial_hair_colour.as_deref().and_then(HairColour::from_key),
        ..Appearance::DEFAULT
    };
    let look = match detail.as_deref() {
        Some(detail) => face_detail(look, detail)?,
        None => look,
    };
    Ok(mmorpg_protocol::encode_appearance_bytes(&look.cosmetic()))
}

/// `look` with the page's face detail save (#1372): a JSON object of `skinTone` (`[0, 1]`),
/// `iris` and `age` keys, `controls` (control key to `[0, 1]`) and `marks` (mark key to
/// strength in `[0, 1]`). A missing or unknown key reads as its default, so a save always
/// migrates.
fn face_detail(
    mut look: mmorpg_core::Appearance,
    detail: &str,
) -> Result<mmorpg_core::Appearance, JsError> {
    use mmorpg_core::{Age, FaceControl, Iris, Mark};
    let saved: serde_json::Value =
        serde_json::from_str(detail).map_err(|error| JsError::new(&error.to_string()))?;
    #[allow(clippy::cast_possible_truncation)]
    let unit = |value: &serde_json::Value| {
        value
            .as_f64()
            .filter(|value| value.is_finite())
            .map(|value| value.clamp(0., 1.) as f32)
    };
    if let Some(tone) = unit(&saved["skinTone"]) {
        // In 0..=255 by the clamp.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let tone = (tone * 255.).round() as u8;
        look.skin_tone = tone;
    }
    let detail = &mut look.detail;
    if let Some(iris) = saved["iris"].as_str().and_then(Iris::from_key) {
        detail.iris = iris;
    }
    if let Some(age) = saved["age"].as_str().and_then(Age::from_key) {
        detail.age = age;
    }
    for control in FaceControl::ALL {
        if let Some(value) = unit(&saved["controls"][control.key()]) {
            detail.controls[control as usize] = mmorpg_core::value_byte(value);
        }
    }
    for mark in Mark::ALL {
        if let Some(value) = unit(&saved["marks"][mark.key()]) {
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let strength = (value * 255.).round() as u8;
            detail.marks[mark as usize] = strength;
        }
    }
    Ok(look)
}

/// The face editor's capability metadata of a body (#1372) from its `humanoid-appearance`
/// descriptor JSON: the shared `mmorpg_presentation::units::face::editor_options`.
///
/// # Errors
///
/// For descriptor text that is not JSON.
#[wasm_bindgen(js_name = faceEditorOptions)]
pub fn face_editor_options(descriptor: &str) -> Result<String, JsError> {
    let descriptor: serde_json::Value =
        serde_json::from_str(descriptor).map_err(|error| JsError::new(&error.to_string()))?;
    Ok(mmorpg_presentation::units::face::editor_options(&descriptor).to_string())
}

/// What a player body draws for a face detail (#1372), from its `humanoid-appearance`
/// `descriptor` JSON and the `detail` JSON the page saves ([`face_detail`]), resolved by the shared
/// `mmorpg_presentation::units::face` as the native client does: `morphs` (control and age
/// target weights), `ageSkin` (the painted head skin age), `overlays` (`[{material, weight}]` of
/// the complexion entry), `overlayMaterial` and `neutral`, `tone` (`{factor, materials}`, or null)
/// and `iris` (`{material, option}`, or null for the eye's own).
///
/// # Errors
///
/// For text that is not JSON.
#[wasm_bindgen(js_name = faceLook)]
pub fn face_look(descriptor: &str, detail: &str) -> Result<String, JsError> {
    use mmorpg_presentation::units::face;
    let descriptor: serde_json::Value =
        serde_json::from_str(descriptor).map_err(|error| JsError::new(&error.to_string()))?;
    let look = face_detail(mmorpg_core::Appearance::DEFAULT, detail)?;
    let detail = &look.detail;
    let overlays: Vec<serde_json::Value> = face::overlays(&descriptor, detail)
        .into_iter()
        .map(|(material, weight)| serde_json::json!({"material": material, "weight": weight}))
        .collect();
    let target = face::overlay_target(&descriptor);
    let tone = face::skin_tone(&descriptor, f32::from(look.skin_tone) / 255.)
        .map(|(factor, materials)| serde_json::json!({"factor": factor, "materials": materials}));
    let iris = face::iris(&descriptor, detail.iris)
        .map(|(material, option)| serde_json::json!({"material": material, "option": option}));
    Ok(serde_json::json!({
        "morphs": face::morph_weights(&descriptor, detail),
        "ageSkin": face::age_skin(&descriptor, detail.age),
        "overlays": overlays,
        "overlayMaterial": target.map(|(material, _)| material),
        "neutral": target.map(|(_, neutral)| neutral),
        "tone": tone,
        "iris": iris,
    })
    .to_string())
}

/// The creator's shared layout (#1374, `mmorpg_client_model::creator::layout`): its six groups in
/// order with their headings, hints and preview framing, and the group of each part, face
/// feature and descriptor control group, so the page groups its Appearance section as the
/// native editor does.
#[wasm_bindgen(js_name = creatorModel)]
#[must_use]
pub fn creator_model() -> String {
    mmorpg_client_model::creator::layout().to_string()
}

/// A random look for the player body `body` (`humanoid.body.female`) from its
/// `humanoid-appearance` `descriptor` JSON and `seed` (#1374, the shared
/// `units::creator::random_look`: only what the body offers), in the page's save shape: `hair`,
/// `hairColor`, `face` (feature id to option id), `facialHair`, `facialHairColor` (`hair` follows
/// the hair), `detail` (`detail_save`'s) and `physique` (the eleven fixed-point values).
///
/// # Errors
///
/// For a key that names no player body or descriptor text that is not JSON.
#[wasm_bindgen(js_name = randomAppearance)]
pub fn random_appearance(body: &str, descriptor: &str, seed: u32) -> Result<String, JsError> {
    use mmorpg_core::FaceFeature;
    let figure = mmorpg_presentation::units::imported::Figure::of_body(body)
        .ok_or_else(|| JsError::new(&format!("no player body {body}")))?;
    let descriptor: serde_json::Value =
        serde_json::from_str(descriptor).map_err(|error| JsError::new(&error.to_string()))?;
    let look =
        mmorpg_presentation::units::creator::random_look(figure, &descriptor, u64::from(seed));
    let face: serde_json::Map<String, serde_json::Value> = FaceFeature::ALL
        .into_iter()
        .map(|feature| (feature.key().to_owned(), look.face.option(feature).into()))
        .collect();
    Ok(serde_json::json!({
        "hair": look.hair.key(),
        "hairColor": look.hair_colour.key(),
        "face": face,
        "facialHair": look.facial_hair.key(),
        "facialHairColor": look.facial_hair_colour.map_or("hair", mmorpg_core::HairColour::key),
        "detail": detail_save(&look),
        "physique": look.physique.fixed(),
    })
    .to_string())
}

/// The page's face detail save of `look` (#1372): what [`face_detail`] reads back.
fn detail_save(look: &mmorpg_core::Appearance) -> serde_json::Value {
    use mmorpg_core::{FaceControl, Mark};
    let detail = &look.detail;
    let controls: serde_json::Map<String, serde_json::Value> = FaceControl::ALL
        .into_iter()
        .filter(|control| detail.control(*control) != mmorpg_core::FaceDetail::NEUTRAL)
        .map(|control| {
            (
                control.key().to_owned(),
                detail.control_value(control).into(),
            )
        })
        .collect();
    let marks: serde_json::Map<String, serde_json::Value> = Mark::ALL
        .into_iter()
        .filter(|mark| detail.marks[*mark as usize] != 0)
        .map(|mark| (mark.key().to_owned(), detail.mark(mark).into()))
        .collect();
    serde_json::json!({
        "skinTone": f32::from(look.skin_tone) / 255.,
        "iris": detail.iris.key(),
        "age": detail.age.key(),
        "controls": controls,
        "marks": marks,
    })
}

/// Saves the editor's look `look` (appearance bytes) to a stored character outside any zone,
/// under its lease at `zoneEpoch`, like [`customize_physique`] (#1371). Returns `false`, changing
/// nothing, for a character never stored: its first entry creates it with the look.
#[wasm_bindgen(js_name = customizeAppearance)]
pub fn customize_appearance(
    entries: &CharacterEntries,
    character: &str,
    look: &[u8],
    #[wasm_bindgen(js_name = zoneEpoch)] zone_epoch: u64,
) -> Result<bool, JsError> {
    let id = character_id(character)?;
    let look = appearance(look)?;
    let holder = LeaseHolder {
        zone_id: LOCAL_ZONE_ID,
        zone_epoch,
    };
    host::customize_stored_appearance(&mut store(entries), &id, look, holder).map_err(js_error)
}

/// The one-time migration of the page's old appearance save (#1371) into a stored character
/// saved before the durable look: its hair, hair colour and face replace the record's defaults
/// and the record keeps its own physique. A record holding a chosen look is left as it is.
/// Returns whether the record changed.
#[wasm_bindgen(js_name = migrateSavedLook)]
pub fn migrate_saved_look(
    entries: &CharacterEntries,
    character: &str,
    look: &[u8],
    #[wasm_bindgen(js_name = zoneEpoch)] zone_epoch: u64,
) -> Result<bool, JsError> {
    let id = character_id(character)?;
    let look = appearance(look)?;
    let holder = LeaseHolder {
        zone_id: LOCAL_ZONE_ID,
        zone_epoch,
    };
    host::migrate_stored_look(&mut store(entries), &id, look, holder).map_err(js_error)
}

fn js_error(error: host::LocalZoneError) -> JsError {
    JsError::new(&error.to_string())
}
