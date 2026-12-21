//! New characters' first records without a scratch zone per claim (#1476).
//!
//! [`CharacterRecord::fresh`] builds a whole zone, physics world included, to place one new
//! character: about 240 MB allocated for a moment. Claims run side by side (#1449), so a group of
//! claims that a slow commit released together built dozens of those zones at once, and the
//! host kept gigabytes it no longer used. A fresh record differs between characters only in its
//! ID, so the host makes one scratch zone per zone, once, captures a template for every class
//! choice in it, and copies the template for each new character.
use mmorpg_core::{CharacterId, CharacterRecord, ClassChoice, ZoneError, ZoneId, ZoneSimulation};
use std::{
    collections::BTreeMap,
    sync::{Mutex, PoisonError},
};

/// Each class choice's fresh record, or why the zone's content refuses it.
type Templates = BTreeMap<ClassChoice, Result<CharacterRecord, ZoneError>>;

/// The templates of each zone this process created a character in. Filled under the lock, so at
/// most one scratch zone exists at a time.
static TEMPLATES: Mutex<BTreeMap<ZoneId, Templates>> = Mutex::new(BTreeMap::new());

/// Exactly [`CharacterRecord::fresh`] for `zone`'s own content
/// ([`mmorpg_greyhaven::content_for_zone`]).
pub(crate) fn fresh_record(
    zone: ZoneId,
    class: ClassChoice,
    character: CharacterId,
) -> Result<CharacterRecord, ZoneError> {
    let mut zones = TEMPLATES.lock().unwrap_or_else(PoisonError::into_inner);
    let templates = match zones.entry(zone) {
        std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
        std::collections::btree_map::Entry::Vacant(entry) => entry.insert(templates(zone)?),
    };
    let template = match templates.get(&class) {
        Some(template) => template.clone()?,
        None => {
            let content = mmorpg_greyhaven::content_for_zone(zone);
            return CharacterRecord::fresh(zone, content, class, character);
        }
    };
    Ok(CharacterRecord {
        character_id: character,
        ..template
    })
}

/// [`CharacterRecord::fresh`] for every class choice from one scratch zone: each is created as
/// the same player at the first spawn slot, captured and removed again.
fn templates(zone: ZoneId) -> Result<Templates, ZoneError> {
    let mut scratch = ZoneSimulation::with_content(zone, mmorpg_greyhaven::content_for_zone(zone))?;
    let placeholder = CharacterId::new("fresh-template")?;
    Ok((1..=14)
        .filter_map(ClassChoice::from_appearance)
        .map(|class| {
            let record = scratch.create_character(1, class).and_then(|()| {
                let record = scratch.capture_character(1, placeholder.clone());
                scratch.remove_player(1);
                record
            });
            (class, record)
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_copied_fresh_record_equals_a_built_one() {
        for zone in [ZoneId::new(1), mmorpg_greyhaven::seam_test::EAST_ZONE] {
            let content = mmorpg_greyhaven::content_for_zone(zone);
            for code in 1..=14 {
                let class = ClassChoice::from_appearance(code).unwrap();
                let id = CharacterId::new(format!("hero-{code}")).unwrap();
                let built = CharacterRecord::fresh(zone, content.clone(), class, id.clone());
                assert_eq!(fresh_record(zone, class, id), built, "{zone:?} {class:?}");
            }
        }
    }
}
