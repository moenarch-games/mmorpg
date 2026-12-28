//! Character entries held in memory, shared by every clone: tests.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

use mmorpg_core::CharacterId;

use crate::{EntryBackend, EntryChange, StoreError};

#[derive(Clone, Default)]
pub struct MemoryEntries(Arc<Mutex<BTreeMap<String, Vec<u8>>>>);

impl EntryBackend for MemoryEntries {
    fn read(&self, id: &CharacterId) -> Result<Option<Vec<u8>>, StoreError> {
        let entries = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(entries.get(id.as_str()).cloned())
    }

    fn update(&mut self, id: &CharacterId, change: &mut EntryChange<'_>) -> Result<(), StoreError> {
        let mut entries = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let next = change(entries.get(id.as_str()).map(Vec::as_slice))?;
        entries.insert(id.as_str().to_owned(), next);
        Ok(())
    }
}
