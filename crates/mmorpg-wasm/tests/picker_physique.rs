//! The picker's physique path (#634, #1370): a never-stored character is created with the
//! confirmed cosmetic morphs at its first entry, and a stored one is edited outside any zone under
//! its lease. Retired build and height values are held neutral.

use std::collections::BTreeMap;

use mmorpg_characters::{CharacterStore, EntryBackend, EntryChange, LeaseHolder, StoreError};
use mmorpg_core::{
    Appearance, CharacterId, ClassChoice, PHYSIQUE_PARAMS, PHYSIQUE_SCALE, Physique, PhysiqueParam,
    PlayerClass, Sex,
};
use mmorpg_wasm::host::{LOCAL_ZONE_ID, LocalZoneHost, customize_stored_physique};

#[derive(Default)]
struct Memory(BTreeMap<String, Vec<u8>>);

impl EntryBackend for Memory {
    fn read(&self, id: &CharacterId) -> Result<Option<Vec<u8>>, StoreError> {
        Ok(self.0.get(id.as_str()).cloned())
    }

    fn update(&mut self, id: &CharacterId, change: &mut EntryChange<'_>) -> Result<(), StoreError> {
        let next = change(self.0.get(id.as_str()).map(Vec::as_slice))?;
        self.0.insert(id.as_str().to_owned(), next);
        Ok(())
    }
}

fn holder(zone_epoch: u64) -> LeaseHolder {
    LeaseHolder {
        zone_id: LOCAL_ZONE_ID,
        zone_epoch,
    }
}

fn committed(store: &CharacterStore<Memory>, id: &CharacterId) -> Physique {
    store
        .committed(id)
        .unwrap()
        .unwrap()
        .record
        .appearance
        .physique
}

#[test]
fn picker_physique_creates_edits_and_reloads() {
    let mut store = CharacterStore::new(Memory::default());
    let id = CharacterId::new("local-1").unwrap();
    // A page could still send a full legacy vector: only the morphs are kept.
    let sent = Physique::from_fixed([0; PHYSIQUE_PARAMS]).unwrap();
    let kept = sent.cosmetic();
    assert_eq!(
        kept.get(PhysiqueParam::Height),
        mmorpg_core::PHYSIQUE_NEUTRAL
    );
    assert_eq!(kept.get(PhysiqueParam::BustFullness), 0);

    // Never stored: the picker's save changes nothing; the first entry creates it with the morphs.
    assert!(!customize_stored_physique(&mut store, &id, sent, holder(1)).unwrap());
    assert!(store.committed(&id).unwrap().is_none());
    let mut host = LocalZoneHost::new().unwrap();
    let class = ClassChoice {
        class: PlayerClass::Warden,
        sex: Sex::Female,
    };
    let player = host
        .enter_with_appearance(
            &mut store,
            id.clone(),
            class,
            Appearance::DEFAULT.with_physique(sent),
            holder(2),
        )
        .unwrap();
    assert_eq!(committed(&store, &id), kept);
    host.exit(&mut store, player).unwrap();

    // Stored: edited at the picker, then entered again with its own values.
    let jaw = Physique::NEUTRAL
        .with(PhysiqueParam::JawWidth, PHYSIQUE_SCALE)
        .unwrap();
    assert!(customize_stored_physique(&mut store, &id, jaw, holder(3)).unwrap());
    assert_eq!(committed(&store, &id), jaw);
    let player = host
        .enter_with_appearance(
            &mut store,
            id.clone(),
            class,
            Appearance::DEFAULT,
            holder(4),
        )
        .unwrap();
    host.exit(&mut store, player).unwrap();
    assert_eq!(committed(&store, &id), jaw);
}
