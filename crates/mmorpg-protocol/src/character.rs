//! Durable character record encoding (#30).
//!
//! `version u8 · schema u16 · id length u8 · id · appearance u8 · level u8 ·
//! experience u32 · copper u32 · inventory · equipment · quest log · unlocked waystones ·
//! depths record (`thorn_defeated` u8, receipt run u64, credited u8, drops u8) ·
//! health u32 · resource u16 · resource ticks u16 · mana delay u16 · global
//! cooldown u16 · cooldown count u8 · (ability u32 · remaining u16)* · zone
//! u32 · position 3 × i32 · facing u16 · appearance · discovered areas · opened caches · sword
//! mastery (level u8, progress u16) · recorded rares · taught techniques · Reset Character's
//! cooldown u16`, big-endian (appearance: see
//! [`encode_appearance`]; quest log: turned-in quest count u16 and IDs, then entries; waystones,
//! discovered areas, opened caches and recorded rares: count u16 and IDs). Every content ID is a `u32` (#882). The decoder is strict:
//! another version or schema, a truncated or over-long payload or an invalid
//! field fails closed. Gameplay validity against content is checked when a
//! zone admits the record.

use mmorpg_core::{
    AbilityId, Age, Appearance, CHARACTER_RECORD_SCHEMA_VERSION, CharacterId, CharacterLocation,
    CharacterRecord, ClassChoice, Cooldown, DEFAULT_SKIN_TONE, DepthsRecord, FACE_CONTROLS,
    FACE_FEATURES, Face, FaceDetail, FacialHair, HairColour, HairStyle, Iris, MARKS,
    MAX_CHARACTER_ID_BYTES, MAX_COOLDOWNS, PHYSIQUE_PARAMS, Physique, QuestLog, WaystoneId,
    WaystoneSet, ZoneId,
};

use crate::ProtocolError;
use crate::inventory::{
    ItemIdWidth, decode_equipment_ids, decode_inventory_ids, encode_equipment, encode_inventory,
};
use crate::quest::{QuestIdWidth, decode_completed_mask, decode_entries, decode_log, encode_log};
use crate::wire::{decode_u8_count, encode_u8_count, read_u8, read_vector, take};

/// Version of the byte layout above, independent of the record schema.
pub const CHARACTER_RECORD_WIRE_VERSION: u8 = 1;

pub fn encode_character_record(record: &CharacterRecord) -> Result<Vec<u8>, ProtocolError> {
    let id = record.character_id.as_str().as_bytes();
    let mut payload = Vec::with_capacity(256);
    payload.push(CHARACTER_RECORD_WIRE_VERSION);
    payload.extend_from_slice(&CHARACTER_RECORD_SCHEMA_VERSION.to_be_bytes());
    payload.push(encode_u8_count(
        id.len(),
        MAX_CHARACTER_ID_BYTES,
        "character ID is too long",
    )?);
    payload.extend_from_slice(id);
    payload.push(
        u8::try_from(record.class.appearance())
            .map_err(|_| ProtocolError::new("class appearance is out of range"))?,
    );
    payload.push(record.level);
    payload.extend_from_slice(&record.experience.to_be_bytes());
    payload.extend_from_slice(&record.copper.to_be_bytes());
    encode_inventory(&mut payload, &record.inventory);
    encode_equipment(&mut payload, &record.equipment);
    encode_log(&mut payload, &record.quests)?;
    crate::wire::encode_waystones(&mut payload, &record.waystones)?;
    encode_depths_record(&mut payload, record.depths);
    payload.extend_from_slice(&record.health.to_be_bytes());
    for value in [
        record.resource,
        record.resource_ticks,
        record.mana_delay,
        record.global_cooldown,
    ] {
        payload.extend_from_slice(&value.to_be_bytes());
    }
    payload.push(encode_u8_count(
        record.cooldowns.len(),
        MAX_COOLDOWNS,
        "character has too many cooldowns",
    )?);
    for cooldown in &record.cooldowns {
        payload.extend_from_slice(&cooldown.ability.get().to_be_bytes());
        payload.extend_from_slice(&cooldown.remaining.to_be_bytes());
    }
    let location = record.location;
    payload.extend_from_slice(&location.zone_id.get().to_be_bytes());
    for component in location.position {
        payload.extend_from_slice(&component.to_be_bytes());
    }
    payload.extend_from_slice(&location.facing.to_be_bytes());
    encode_appearance(&mut payload, &record.appearance);
    crate::wire::encode_discoveries(&mut payload, &record.discoveries)?;
    crate::wire::encode_caches(&mut payload, &record.caches)?;
    crate::wire::encode_mastery(&mut payload, record.mastery);
    crate::wire::encode_rares(&mut payload, &record.rares)?;
    crate::quest::encode_taught(&mut payload, &record.quests.taught)?;
    payload.extend_from_slice(&record.reset_cooldown.to_be_bytes());
    Ok(payload)
}

pub fn decode_character_record(payload: &[u8]) -> Result<CharacterRecord, ProtocolError> {
    let offset = &mut 0;
    if read_u8(payload, offset)? != CHARACTER_RECORD_WIRE_VERSION {
        return Err(ProtocolError::new(
            "unsupported character record wire version",
        ));
    }
    let schema = u16::from_be_bytes(take(payload, offset)?);
    let has_reset_cooldown = schema == CHARACTER_RECORD_SCHEMA_VERSION;
    let schema = if has_reset_cooldown {
        PRE_RESET_COOLDOWN_SCHEMA_VERSION
    } else {
        schema
    };
    let has_taught = schema == PRE_RESET_COOLDOWN_SCHEMA_VERSION;
    let schema = if has_taught {
        PRE_APPRENTICESHIP_SCHEMA_VERSION
    } else {
        schema
    };
    let has_outcomes = matches!(
        schema,
        PRE_APPRENTICESHIP_SCHEMA_VERSION
            | PRE_FACE_DETAIL_SCHEMA_VERSION
            | PRE_RARE_SCHEMA_VERSION
            | PRE_FACIAL_HAIR_SCHEMA_VERSION
            | PRE_APPEARANCE_SCHEMA_VERSION
            | PRE_SPEAR_SCHEMA_VERSION
    );
    let has_spear = matches!(
        schema,
        PRE_APPRENTICESHIP_SCHEMA_VERSION
            | PRE_FACE_DETAIL_SCHEMA_VERSION
            | PRE_RARE_SCHEMA_VERSION
            | PRE_FACIAL_HAIR_SCHEMA_VERSION
            | PRE_APPEARANCE_SCHEMA_VERSION
    );
    let has_look = matches!(
        schema,
        PRE_APPRENTICESHIP_SCHEMA_VERSION
            | PRE_FACE_DETAIL_SCHEMA_VERSION
            | PRE_RARE_SCHEMA_VERSION
            | PRE_FACIAL_HAIR_SCHEMA_VERSION
    );
    let has_facial_hair = matches!(
        schema,
        PRE_APPRENTICESHIP_SCHEMA_VERSION
            | PRE_FACE_DETAIL_SCHEMA_VERSION
            | PRE_RARE_SCHEMA_VERSION
    );
    let has_rares = matches!(
        schema,
        PRE_APPRENTICESHIP_SCHEMA_VERSION | PRE_FACE_DETAIL_SCHEMA_VERSION
    );
    let look = if schema == PRE_APPRENTICESHIP_SCHEMA_VERSION {
        LookLayout::Current
    } else if has_facial_hair {
        LookLayout::PreFaceDetail
    } else {
        LookLayout::PreFacialHair
    };
    let (has_physique, quest_set, wide_ids, has_discoveries, has_caches, has_mastery) = match schema
    {
        PRE_APPRENTICESHIP_SCHEMA_VERSION
        | PRE_FACE_DETAIL_SCHEMA_VERSION
        | PRE_RARE_SCHEMA_VERSION
        | PRE_FACIAL_HAIR_SCHEMA_VERSION
        | PRE_APPEARANCE_SCHEMA_VERSION
        | PRE_SPEAR_SCHEMA_VERSION
        | PRE_OUTCOME_SCHEMA_VERSION => (true, true, true, true, true, true),
        PRE_MASTERY_SCHEMA_VERSION => (true, true, true, true, true, false),
        PRE_CACHE_SCHEMA_VERSION => (true, true, true, true, false, false),
        PRE_DISCOVERY_SCHEMA_VERSION => (true, true, true, false, false, false),
        PRE_WIDE_ID_SCHEMA_VERSION => (true, true, false, false, false, false),
        PRE_QUEST_SET_SCHEMA_VERSION => (true, false, false, false, false, false),
        PRE_PHYSIQUE_SCHEMA_VERSION => (false, false, false, false, false, false),
        _ => {
            return Err(ProtocolError::new(
                "unsupported character record schema version",
            ));
        }
    };
    let id_length = decode_u8_count(
        payload,
        offset,
        MAX_CHARACTER_ID_BYTES,
        "character ID is too long",
    )?;
    let end = *offset + id_length;
    let id = payload
        .get(*offset..end)
        .ok_or_else(|| ProtocolError::new("payload is truncated"))?;
    *offset = end;
    let character_id = std::str::from_utf8(id)
        .ok()
        .and_then(|id| CharacterId::new(id).ok())
        .ok_or_else(|| ProtocolError::new("character ID is invalid"))?;
    let class = ClassChoice::from_appearance(u32::from(read_u8(payload, offset)?))
        .ok_or_else(|| ProtocolError::new("character class is invalid"))?;
    let level = read_u8(payload, offset)?;
    let experience = u32::from_be_bytes(take(payload, offset)?);
    let copper = u32::from_be_bytes(take(payload, offset)?);
    let (items, quest_ids) = if wide_ids {
        (ItemIdWidth::Word, QuestIdWidth::Word)
    } else {
        (ItemIdWidth::Half, QuestIdWidth::Byte)
    };
    let inventory = decode_inventory_ids(payload, offset, items)?;
    let equipment = decode_equipment_ids(payload, offset, items)?;
    let mut quests = if quest_set {
        decode_log(payload, offset, quest_ids, has_outcomes)?
    } else {
        let completed = decode_completed_mask(payload, offset)?;
        QuestLog {
            taught: Default::default(),
            entries: decode_entries(payload, offset, quest_ids)?,
            completed,
            outcomes: std::collections::BTreeMap::new(),
        }
    };
    let waystones = if wide_ids {
        crate::wire::decode_waystones(payload, offset)?
    } else {
        decode_waystone_mask(u32::from_be_bytes(take(payload, offset)?))?
    };
    let depths = decode_depths_record(payload, offset)?;
    let health = u32::from_be_bytes(take(payload, offset)?);
    let resource = u16::from_be_bytes(take(payload, offset)?);
    let resource_ticks = u16::from_be_bytes(take(payload, offset)?);
    let mana_delay = u16::from_be_bytes(take(payload, offset)?);
    let global_cooldown = u16::from_be_bytes(take(payload, offset)?);
    let cooldown_count = decode_u8_count(
        payload,
        offset,
        MAX_COOLDOWNS,
        "character has too many cooldowns",
    )?;
    let mut cooldowns = Vec::with_capacity(cooldown_count);
    for _ in 0..cooldown_count {
        let ability = AbilityId::new(if wide_ids {
            u32::from_be_bytes(take(payload, offset)?)
        } else {
            u32::from(read_u8(payload, offset)?)
        });
        cooldowns.push(Cooldown {
            ability,
            remaining: u16::from_be_bytes(take(payload, offset)?),
        });
    }
    let zone_id = ZoneId::new(u32::from_be_bytes(take(payload, offset)?));
    let position = read_vector(payload, offset)?;
    let facing = u16::from_be_bytes(take(payload, offset)?);
    let physique = if has_physique {
        decode_physique(payload, offset)?
    } else {
        Physique::NEUTRAL
    };
    // Records saved before #1371 kept hair and face in the browser alone: the default look.
    let appearance = if has_look {
        decode_look(payload, offset, physique, look)?
    } else {
        Appearance {
            physique,
            ..Appearance::DEFAULT
        }
    };
    let discoveries = if has_discoveries {
        crate::wire::decode_discoveries(payload, offset)?
    } else {
        std::collections::BTreeSet::new()
    };
    let caches = if has_caches {
        crate::wire::decode_caches(payload, offset)?
    } else {
        std::collections::BTreeSet::new()
    };
    let mastery = if has_mastery {
        crate::wire::decode_mastery(payload, offset, has_spear)?
    } else {
        mmorpg_core::WeaponMastery::default()
    };
    let rares = if has_rares {
        crate::wire::decode_rares(payload, offset)?
    } else {
        std::collections::BTreeSet::new()
    };
    quests.taught = if has_taught {
        crate::quest::decode_taught(payload, offset)?
    } else {
        mmorpg_core::apprenticeship::previously_taught(class.class, level)
    };
    // Before #1588 Reset Character had no cooldown: a loaded record is ready to reset.
    let reset_cooldown = if has_reset_cooldown {
        u16::from_be_bytes(take(payload, offset)?)
    } else {
        0
    };
    if *offset != payload.len() {
        return Err(ProtocolError::new(
            "character record contains trailing bytes",
        ));
    }
    Ok(CharacterRecord {
        character_id,
        class,
        level,
        experience,
        copper,
        inventory,
        equipment,
        quests,
        waystones,
        discoveries,
        caches,
        rares,
        mastery,
        depths,
        health,
        resource,
        resource_ticks,
        mana_delay,
        global_cooldown,
        cooldowns,
        reset_cooldown,
        location: CharacterLocation {
            zone_id,
            position,
            facing,
        },
        appearance,
    })
}

/// The record schema before Reset Character's cooldown (#1588): it ends at the taught
/// techniques. Such records load ready to reset; they are written again in the current schema.
const PRE_RESET_COOLDOWN_SCHEMA_VERSION: u16 = 0x3288;

/// The last schema in which level alone granted the Warden kit.
const PRE_APPRENTICESHIP_SCHEMA_VERSION: u16 = 0x7a3c;

/// The record schema before the face detail (#1372): its look ends at the facial hair. Such
/// records still load with the default skin tone and face detail; they are written again in the
/// current schema.
const PRE_FACE_DETAIL_SCHEMA_VERSION: u16 = 0x29d9;

/// The record schema before the rare enemies' journal (#1388). Such records still load with no
/// rare recorded; they are written again in the current schema.
const PRE_RARE_SCHEMA_VERSION: u16 = 0xf97c;

/// The record schema before facial hair (#1373): its look has no facial hair. Such records still
/// load clean-shaven with brows in the hair colour; they are written again in the current schema.
const PRE_FACIAL_HAIR_SCHEMA_VERSION: u16 = 0x8c0e;

/// The record schema before the durable look (#1371): hair and face lived in the browser's own
/// saves. Such records still load with the default look (the browser migrates its save into the
/// record, docs/CHARACTER_CREATION.md); they are written again in the current schema.
const PRE_APPEARANCE_SCHEMA_VERSION: u16 = 0x1f36;

/// The record schema before spear mastery (#915): its mastery is the sword's alone. Such
/// records still load with an untrained spear; they are written again in the current schema.
const PRE_SPEAR_SCHEMA_VERSION: u16 = 0xe26d;

/// The record schema before quest decisions' outcomes (#1019). Such records still load with none
/// decided; they are written again in the current schema.
const PRE_OUTCOME_SCHEMA_VERSION: u16 = 0x47e2;

/// The record schema before weapon mastery (#915). Such records still load untrained; they are
/// written again in the current schema.
const PRE_MASTERY_SCHEMA_VERSION: u16 = 0x55e2;

/// The record schema before discovered areas (#916). Such records still load with none
/// discovered; they are written again in the current schema.
const PRE_DISCOVERY_SCHEMA_VERSION: u16 = 0xb809;
/// The record schema before opened discovery caches (#913). Such records still load with none
/// opened; they are written again in the current schema.
const PRE_CACHE_SCHEMA_VERSION: u16 = 0x51ee;

/// The record schema before physique (#633). Such records still load, with every slider neutral;
/// they are written again in the current schema.
const PRE_PHYSIQUE_SCHEMA_VERSION: u16 = 0x6671;

/// The record schema before the turned-in quest set (#862), which stored a `u32` mask (bit
/// `id - 1`). Such records still load, migrated to the set; they are written again in the
/// current schema.
const PRE_QUEST_SET_SCHEMA_VERSION: u16 = 0x9d41;

/// The record schema before 32-bit content IDs and the unlocked waystone set (#882): item IDs
/// were `u16`, quest and ability IDs one byte, and the unlocked waystones a `u32` mask (bit
/// `id - 1`). Such records still load, migrated; they are written again in the current schema.
const PRE_WIDE_ID_SCHEMA_VERSION: u16 = 0x20ba;

/// The unlocked waystones of a record before #882: bit `id - 1` per stone of the network.
fn decode_waystone_mask(mask: u32) -> Result<WaystoneSet, ProtocolError> {
    WaystoneSet::from_ids(
        (1..=32_u32)
            .filter(|id| mask & (1 << (id - 1)) != 0)
            .filter_map(WaystoneId::new),
    )
    .ok_or_else(|| ProtocolError::new("unlocked waystones name an unknown stone"))
}

/// Physique (#633): `count u8 · count × value u16`, each value at most
/// [`mmorpg_core::PHYSIQUE_SCALE`], in canonical parameter order. A shorter list (such as a
/// five-slider record) leaves the missing sliders neutral; more than eleven values fail closed.
pub(crate) fn encode_physique(payload: &mut Vec<u8>, physique: &Physique) {
    let values = physique.fixed();
    // Eleven values: always fits.
    #[allow(clippy::cast_possible_truncation)]
    payload.push(values.len() as u8);
    for value in values {
        payload.extend_from_slice(&value.to_be_bytes());
    }
}

pub(crate) fn decode_physique(
    payload: &[u8],
    offset: &mut usize,
) -> Result<Physique, ProtocolError> {
    let count = decode_u8_count(
        payload,
        offset,
        PHYSIQUE_PARAMS,
        "physique has too many values",
    )?;
    let mut values = Physique::NEUTRAL.fixed();
    for value in values.iter_mut().take(count) {
        *value = u16::from_be_bytes(take(payload, offset)?);
    }
    Physique::from_fixed(values).map_err(|_| ProtocolError::new("physique value is out of range"))
}

/// The cosmetic appearance (#1371): the physique ([`encode_physique`]), then the look: `hair u8 ·
/// hair colour u8 · face count u8 · face count × option u8 · facial hair u8 · facial hair colour u8`
/// (#1373; 0 follows the hair, else a hair colour code plus one) · skin tone u8 · iris u8 · age u8
/// · control count u8 · control count × value u8 · mark count u8 · mark count × strength u8`
/// (#1372), each a stable code or byte of [`mmorpg_core::Appearance`]. A shorter face, control or
/// mark list leaves the missing ones at their defaults; an unknown code or a longer list than the
/// catalogue has fail closed.
pub(crate) fn encode_appearance(payload: &mut Vec<u8>, appearance: &Appearance) {
    encode_physique(payload, &appearance.physique);
    payload.push(appearance.hair.code());
    payload.push(appearance.hair_colour.code());
    let face = appearance.face.codes();
    // Four features: always fits.
    #[allow(clippy::cast_possible_truncation)]
    payload.push(face.len() as u8);
    payload.extend_from_slice(&face);
    payload.push(appearance.facial_hair.code());
    payload.push(HairColour::optional_code(appearance.facial_hair_colour));
    let detail = &appearance.detail;
    payload.push(appearance.skin_tone);
    payload.push(detail.iris.code());
    payload.push(detail.age.code());
    // Twenty-five controls and six marks: always fit.
    #[allow(clippy::cast_possible_truncation)]
    payload.push(FACE_CONTROLS as u8);
    payload.extend_from_slice(&detail.controls);
    #[allow(clippy::cast_possible_truncation)]
    payload.push(MARKS as u8);
    payload.extend_from_slice(&detail.marks);
}

/// An appearance alone in its record layout ([`encode_appearance`]): the form the browser
/// page hands its edited look to `mmorpg-wasm` in.
#[must_use]
pub fn encode_appearance_bytes(appearance: &Appearance) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(
        1 + 2 * PHYSIQUE_PARAMS + 3 + FACE_FEATURES + 2 + 3 + 2 + FACE_CONTROLS + MARKS,
    );
    encode_appearance(&mut bytes, appearance);
    bytes
}

/// What an appearance's look holds, by the layout that wrote it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum LookLayout {
    Current,
    /// Before the face detail (#1372): the look ends at the facial hair.
    PreFaceDetail,
    /// Before facial hair (#1373): the look ends at the face.
    PreFacialHair,
}

/// The appearance [`encode_appearance_bytes`] wrote; anything else, an unknown option code or
/// trailing bytes, fails closed.
pub fn decode_appearance_bytes(bytes: &[u8]) -> Result<Appearance, ProtocolError> {
    let offset = &mut 0;
    let appearance = decode_appearance(bytes, offset)?;
    crate::wire::ensure_fully_consumed(bytes, *offset)?;
    Ok(appearance)
}

pub(crate) fn decode_appearance(
    payload: &[u8],
    offset: &mut usize,
) -> Result<Appearance, ProtocolError> {
    decode_appearance_in(payload, offset, LookLayout::Current)
}

/// An appearance an earlier canonical layout wrote (ADR 0015): before the face detail (#1372) it
/// reads the default skin tone and face detail, before facial hair (#1373) also clean-shaven with
/// brows in the hair colour.
pub(crate) fn decode_appearance_in(
    payload: &[u8],
    offset: &mut usize,
    layout: LookLayout,
) -> Result<Appearance, ProtocolError> {
    let physique = decode_physique(payload, offset)?;
    decode_look(payload, offset, physique, layout)
}

/// The look after a decoded `physique`: see [`encode_appearance`]. A look of an earlier `layout`
/// keeps the defaults of what it lacks: clean-shaven with brows in the hair colour before facial
/// hair, the default skin tone and face detail before the face detail.
fn decode_look(
    payload: &[u8],
    offset: &mut usize,
    physique: Physique,
    layout: LookLayout,
) -> Result<Appearance, ProtocolError> {
    let facial_hair = layout != LookLayout::PreFacialHair;
    let unknown = || ProtocolError::new("appearance option is unknown");
    let hair = HairStyle::from_code(read_u8(payload, offset)?).ok_or_else(unknown)?;
    let hair_colour = HairColour::from_code(read_u8(payload, offset)?).ok_or_else(unknown)?;
    let count = decode_u8_count(
        payload,
        offset,
        FACE_FEATURES,
        "appearance has too many face features",
    )?;
    let mut codes = Face::DEFAULT.codes();
    for code in codes.iter_mut().take(count) {
        *code = read_u8(payload, offset)?;
    }
    let face = Face::from_codes(codes).map_err(|_| unknown())?;
    let (facial_hair, facial_hair_colour) = if facial_hair {
        (
            FacialHair::from_code(read_u8(payload, offset)?).ok_or_else(unknown)?,
            HairColour::from_optional_code(read_u8(payload, offset)?).ok_or_else(unknown)?,
        )
    } else {
        (FacialHair::CleanShaven, None)
    };
    let (skin_tone, detail) = if layout == LookLayout::Current {
        decode_complexion(payload, offset)?
    } else {
        (DEFAULT_SKIN_TONE, FaceDetail::DEFAULT)
    };
    Ok(Appearance {
        physique,
        hair,
        hair_colour,
        face,
        facial_hair,
        facial_hair_colour,
        skin_tone,
        detail,
    })
}

/// The skin tone and face detail after the facial hair (#1372): see [`encode_appearance`].
fn decode_complexion(
    payload: &[u8],
    offset: &mut usize,
) -> Result<(u8, FaceDetail), ProtocolError> {
    let unknown = || ProtocolError::new("appearance option is unknown");
    let skin_tone = read_u8(payload, offset)?;
    let iris = Iris::from_code(read_u8(payload, offset)?).ok_or_else(unknown)?;
    let age = Age::from_code(read_u8(payload, offset)?).ok_or_else(unknown)?;
    let mut detail = FaceDetail {
        iris,
        age,
        ..FaceDetail::DEFAULT
    };
    let controls = decode_u8_count(
        payload,
        offset,
        FACE_CONTROLS,
        "appearance has too many face controls",
    )?;
    for value in detail.controls.iter_mut().take(controls) {
        *value = read_u8(payload, offset)?;
    }
    let marks = decode_u8_count(payload, offset, MARKS, "appearance has too many marks")?;
    for value in detail.marks.iter_mut().take(marks) {
        *value = read_u8(payload, offset)?;
    }
    Ok((skin_tone, detail))
}

/// `thorn_defeated` u8 · receipt run u64 · credited u8 · drops u8.
pub(crate) fn encode_depths_record(payload: &mut Vec<u8>, record: DepthsRecord) {
    payload.push(u8::from(record.thorn_defeated));
    payload.extend_from_slice(&record.receipt_run.to_be_bytes());
    payload.push(u8::from(record.credited));
    payload.push(record.drops);
}

pub(crate) fn decode_depths_record(
    payload: &[u8],
    offset: &mut usize,
) -> Result<DepthsRecord, ProtocolError> {
    Ok(DepthsRecord {
        thorn_defeated: read_u8(payload, offset)? != 0,
        receipt_run: u64::from_be_bytes(take(payload, offset)?),
        credited: read_u8(payload, offset)? != 0,
        drops: read_u8(payload, offset)?,
    })
}

/// A present flag, then `u8` length and bytes: a canonical player's durable character.
pub(crate) fn encode_optional_character(
    payload: &mut Vec<u8>,
    character: Option<&CharacterId>,
) -> Result<(), ProtocolError> {
    payload.push(u8::from(character.is_some()));
    if let Some(character) = character {
        let bytes = character.as_str().as_bytes();
        payload.push(encode_u8_count(
            bytes.len(),
            MAX_CHARACTER_ID_BYTES,
            "character ID is too long",
        )?);
        payload.extend_from_slice(bytes);
    }
    Ok(())
}

pub(crate) fn decode_optional_character(
    payload: &[u8],
    offset: &mut usize,
) -> Result<Option<CharacterId>, ProtocolError> {
    if read_u8(payload, offset)? == 0 {
        return Ok(None);
    }
    let length = decode_u8_count(
        payload,
        offset,
        MAX_CHARACTER_ID_BYTES,
        "character ID is too long",
    )?;
    let end = *offset + length;
    let id = payload
        .get(*offset..end)
        .ok_or_else(|| ProtocolError::new("payload is truncated"))?;
    *offset = end;
    std::str::from_utf8(id)
        .ok()
        .and_then(|id| CharacterId::new(id).ok())
        .map(Some)
        .ok_or_else(|| ProtocolError::new("character ID is invalid"))
}
