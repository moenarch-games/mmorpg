//! The durable cosmetic appearance (#1371) through the character store: a nondefault look
//! survives create, commit, reload and a session's edit; records saved before the look load the
//! default look with their physique and progress kept; unknown option codes fail closed.

use mmorpg_characters::{CharacterStore, FileEntries, LeaseHolder};
use mmorpg_core::{
    Age, Appearance, CharacterId, ClassChoice, Face, FaceControl, FaceDetail, FacialHair,
    HairColour, HairStyle, Iris, Physique, PhysiqueParam, PlayerClass, Sex, ZoneCommand, ZoneId,
    ZoneSimulation,
};
use mmorpg_greyhaven::greyhaven_vale;
use mmorpg_protocol::{decode_character_record, encode_character_record};

const ZONE: ZoneId = ZoneId::new(1);
/// The record schema before the durable look.
const PRE_APPEARANCE: u16 = 0x1f36;
/// The record schema before facial hair (#1373).
const PRE_FACIAL_HAIR: u16 = 0x8c0e;
/// The look after the physique: hair, hair colour, the face count, four face codes, the facial
/// hair and its colour, then the face detail.
const LOOK_BYTES: usize = 3 + mmorpg_core::FACE_FEATURES + 2 + DETAIL_BYTES;
/// The skin tone and face detail ending the look (#1372): tone, iris, age, the control count and
/// controls, the mark count and marks.
const DETAIL_BYTES: usize = 3 + 1 + mmorpg_core::FACE_CONTROLS + 1 + mmorpg_core::MARKS;
/// The record schema before the face detail (#1372).
const PRE_FACE_DETAIL: u16 = 0x29d9;

/// Bytes for the recorded rares (#1388): their count and IDs.
fn rares_bytes(record: &mmorpg_core::CharacterRecord) -> usize {
    2 + 4 * record.rares.len()
}

/// Bytes for trainer-taught ability IDs appended to the character record (#1251), then Reset
/// Character's cooldown (#1588).
fn taught_bytes(record: &mmorpg_core::CharacterRecord) -> usize {
    1 + 4 * record.quests.taught.len() + 2
}

fn before_taught_payload(record: &mmorpg_core::CharacterRecord) -> Vec<u8> {
    let mut bytes = encode_character_record(record).unwrap();
    bytes.truncate(bytes.len() - taught_bytes(record));
    bytes
}

/// Discoveries, caches, mastery and rares follow the look in the old record.
fn after_look_bytes(record: &mmorpg_core::CharacterRecord) -> usize {
    4 + 4 * (record.discoveries.len() + record.caches.len()) + 6 + rares_bytes(record)
}

fn zone() -> ZoneSimulation {
    ZoneSimulation::with_content(ZONE, greyhaven_vale::content()).unwrap()
}

fn look() -> Appearance {
    Appearance {
        physique: Physique::NEUTRAL
            .with(PhysiqueParam::BustFullness, 8_000)
            .unwrap()
            .with(PhysiqueParam::JawWidth, 2_000)
            .unwrap(),
        hair: HairStyle::BoxBraids,
        hair_colour: HairColour::Blond,
        face: Face::from_codes([2, 1, 0, 1]).unwrap(),
        // Kept saved on a body that draws none (#1373).
        facial_hair: FacialHair::Moustache,
        facial_hair_colour: Some(HairColour::Grey),
        // A brown skin, blue eyes, a weathered, lip-scarred face with high cheekbones (#1372).
        skin_tone: 190,
        detail: FaceDetail {
            controls: {
                let mut controls = FaceDetail::DEFAULT.controls;
                controls[FaceControl::Cheekbones as usize] = 255;
                controls[FaceControl::EyeTilt as usize] = 40;
                controls
            },
            iris: Iris::Blue,
            age: Age::Weathered,
            marks: [0, 0, 0, 0, 200, 0],
        },
    }
}

fn created(id: &str) -> mmorpg_core::CharacterRecord {
    let mut zone = zone();
    zone.create_character(
        1,
        ClassChoice {
            class: PlayerClass::Ranger,
            sex: Sex::Female,
        },
    )
    .unwrap();
    zone.customize_appearance(1, look()).unwrap();
    zone.capture_character(1, CharacterId::new(id).unwrap())
        .unwrap()
}

#[test]
fn a_look_survives_commit_reload_and_a_session_edit() {
    let directory =
        std::env::temp_dir().join(format!("mmorpg-characters-look-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    let record = created("look-1");
    assert_eq!(record.appearance, look());
    let holder = |zone_epoch| LeaseHolder {
        zone_id: ZONE,
        zone_epoch,
    };
    let mut store = CharacterStore::new(FileEntries::open(&directory).unwrap());
    let lease = store
        .acquire(&record.character_id, holder(1))
        .unwrap()
        .lease;
    store.release(&lease, Some(&record)).unwrap();

    let mut store = CharacterStore::new(FileEntries::open(&directory).unwrap());
    let acquired = store.acquire(&record.character_id, holder(2)).unwrap();
    let loaded = acquired.record.unwrap();
    assert_eq!(loaded, record);
    let mut zone = zone();
    zone.admit_character(9, &loaded).unwrap();
    assert_eq!(zone.player_appearance(9), Some(look()));

    // The session's own edit: bald with black hair, retired sliders held neutral (#1370).
    let edit = Appearance {
        physique: Physique::from_fixed([9_000; mmorpg_core::PHYSIQUE_PARAMS]).unwrap(),
        hair: HairStyle::Bald,
        hair_colour: HairColour::Black,
        face: Face::DEFAULT,
        facial_hair: FacialHair::FullBeard,
        facial_hair_colour: None,
        skin_tone: 0,
        detail: FaceDetail::DEFAULT,
    };
    zone.apply_command(9, 1, ZoneCommand::CustomizeAppearance(edit))
        .unwrap();
    let edited = zone
        .capture_character(9, record.character_id.clone())
        .unwrap();
    assert_eq!(edited.appearance, edit.cosmetic());
    assert_eq!(
        (edited.level, edited.experience, edited.health),
        (loaded.level, loaded.experience, loaded.health),
        "an edit changes nothing else"
    );
    store.release(&acquired.lease, Some(&edited)).unwrap();
    let reloaded = CharacterStore::new(FileEntries::open(&directory).unwrap())
        .committed(&record.character_id)
        .unwrap()
        .unwrap()
        .record;
    assert_eq!(reloaded.appearance, edit.cosmetic());
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn a_record_from_before_the_look_loads_the_default_look_and_keeps_everything_else() {
    let record = created("before-look");
    let bytes = before_taught_payload(&record);
    // The look sits after the physique, before the discoveries, caches, mastery and recorded rares
    // (#1388), which a record of that schema does not have.
    let after = after_look_bytes(&record);
    let look_at = bytes.len() - after - LOOK_BYTES;
    let mut old = bytes[..look_at].to_vec();
    old.extend_from_slice(&bytes[look_at + LOOK_BYTES..bytes.len() - rares_bytes(&record)]);
    old[1..3].copy_from_slice(&PRE_APPEARANCE.to_be_bytes());
    let loaded = decode_character_record(&old).unwrap();
    assert_eq!(
        loaded.appearance,
        Appearance {
            physique: record.appearance.physique,
            ..Appearance::DEFAULT
        },
        "hair and face start at their defaults; the physique is kept"
    );
    assert_eq!(
        mmorpg_core::CharacterRecord {
            appearance: record.appearance,
            ..loaded.clone()
        },
        record,
        "progress and every other fact are kept"
    );
    // Written again in the current schema, with whatever look the browser migrates into it.
    let mut migrated = loaded;
    migrated.customize_appearance(look());
    let bytes = encode_character_record(&migrated).unwrap();
    assert_eq!(decode_character_record(&bytes).unwrap(), migrated);
}

#[test]
fn a_record_from_before_facial_hair_keeps_its_look_clean_shaven() {
    let record = created("before-facial-hair");
    let bytes = before_taught_payload(&record);
    // The facial hair, its colour and the face detail end the look, before the discoveries,
    // caches, mastery and recorded rares (#1388), which a record of that schema does not have.
    let after = after_look_bytes(&record);
    let facial_at = bytes.len() - after - 2 - DETAIL_BYTES;
    let mut old = bytes[..facial_at].to_vec();
    old.extend_from_slice(&bytes[facial_at + 2 + DETAIL_BYTES..bytes.len() - rares_bytes(&record)]);
    old[1..3].copy_from_slice(&PRE_FACIAL_HAIR.to_be_bytes());
    let loaded = decode_character_record(&old).unwrap();
    assert_eq!(
        loaded.appearance,
        Appearance {
            facial_hair: FacialHair::CleanShaven,
            facial_hair_colour: None,
            skin_tone: mmorpg_core::DEFAULT_SKIN_TONE,
            detail: FaceDetail::DEFAULT,
            ..record.appearance
        },
        "hairstyle, colour, face and physique keep their meaning"
    );
    assert_eq!(
        mmorpg_core::CharacterRecord {
            appearance: record.appearance,
            ..loaded
        },
        record
    );
}

#[test]
fn a_record_from_before_the_face_detail_keeps_its_look_with_the_default_face() {
    let record = created("before-face-detail");
    let bytes = before_taught_payload(&record);
    // The face detail ends the look, before the discoveries, caches, mastery and recorded rares.
    let after = after_look_bytes(&record);
    let detail_at = bytes.len() - after - DETAIL_BYTES;
    let mut old = bytes[..detail_at].to_vec();
    old.extend_from_slice(&bytes[detail_at + DETAIL_BYTES..]);
    old[1..3].copy_from_slice(&PRE_FACE_DETAIL.to_be_bytes());
    let loaded = decode_character_record(&old).unwrap();
    assert_eq!(
        loaded.appearance,
        Appearance {
            skin_tone: mmorpg_core::DEFAULT_SKIN_TONE,
            detail: FaceDetail::DEFAULT,
            ..record.appearance
        },
        "hair, facial hair, face options and physique keep their meaning"
    );
    assert_eq!(
        mmorpg_core::CharacterRecord {
            appearance: record.appearance,
            ..loaded.clone()
        },
        record,
        "progress and the recorded rares are kept"
    );
    // Written again in the current schema.
    let bytes = encode_character_record(&loaded).unwrap();
    assert_eq!(decode_character_record(&bytes).unwrap(), loaded);
}

#[test]
fn unknown_look_codes_fail_closed() {
    let record = created("unknown-look");
    let bytes = encode_character_record(&record).unwrap();
    let after = after_look_bytes(&record) + taught_bytes(&record);
    let look_at = bytes.len() - after - LOOK_BYTES;
    // Hair, hair colour, a face code, the facial hair and its colour, the iris and the age
    // beyond the catalogue; more face features, controls or marks than it has.
    for (offset, value) in [
        (0, 16),
        (1, 4),
        (3, 3),
        (2, 5),
        (7, 8),
        (8, 5),
        (10, 7),
        (11, 5),
        (12, 26),
        (38, 7),
    ] {
        let mut bad = bytes.clone();
        bad[look_at + offset] = value;
        assert!(
            decode_character_record(&bad).is_err(),
            "byte {offset} = {value} is refused"
        );
    }
    assert_eq!(decode_character_record(&bytes).unwrap(), record);
}

/// A record from before the rare enemies' journal (#1388) loads with no rare recorded and every
/// other fact kept; written again it carries the journal.
#[test]
fn a_record_from_before_the_journal_loads_with_no_rare_recorded() {
    /// The record schema before the journal: #1373's, with facial hair.
    const PRE_RARE: u16 = 0xf97c;
    let mut record = created("before-journal");
    // That schema's look ends at the facial hair (#1372).
    record.appearance.skin_tone = mmorpg_core::DEFAULT_SKIN_TONE;
    record.appearance.detail = FaceDetail::DEFAULT;
    let bytes = before_taught_payload(&record);
    let after = after_look_bytes(&record);
    let detail_at = bytes.len() - after - DETAIL_BYTES;
    let mut old = bytes[..detail_at].to_vec();
    old.extend_from_slice(&bytes[detail_at + DETAIL_BYTES..bytes.len() - rares_bytes(&record)]);
    old[1..3].copy_from_slice(&PRE_RARE.to_be_bytes());
    let loaded = decode_character_record(&old).unwrap();
    assert!(loaded.rares.is_empty());
    assert_eq!(loaded, record);
    let mut hunted = loaded;
    hunted.rares.insert(1);
    let bytes = encode_character_record(&hunted).unwrap();
    assert_eq!(decode_character_record(&bytes).unwrap(), hunted);
}
