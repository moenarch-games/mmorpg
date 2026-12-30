//! Sizes of the parts ending the current character record.

/// The look after the physique (#1371): hair, hair colour, the face count and the face codes,
/// the facial hair and its colour (#1373), then the face detail.
pub const LOOK_BYTES: usize = 3 + mmorpg_core::FACE_FEATURES + 2 + DETAIL_BYTES;
/// The skin tone and face detail ending the look (#1372): tone, iris, age, the control count and
/// controls, the mark count and marks.
pub const DETAIL_BYTES: usize = 3 + 1 + mmorpg_core::FACE_CONTROLS + 1 + mmorpg_core::MARKS;

/// The taught-technique count and its stable IDs (#1251), then Reset Character's cooldown
/// (#1588).
pub fn taught_bytes(record: &mmorpg_core::CharacterRecord) -> usize {
    1 + 4 * record.quests.taught.len() + 2
}
