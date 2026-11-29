//! The appearance cache (#1338 e): merged meshes by [`AppearanceKey`], so identical outfits
//! share one merge and one upload, and a character re-merges only when what it wears or its
//! shape changes. Each client keeps what it uploads from a merge (`T`) here.

use super::resolve::AppearanceKey;
use std::collections::HashMap;
use std::sync::Arc;

/// Counters for `.performance/contract.json`'s `garment-merge` operation.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct CacheWork {
    /// Lookups answered from the cache.
    pub hits: usize,
    /// Merges run: one per new appearance.
    pub merges: usize,
    /// Entries dropped once nothing drew them.
    pub evictions: usize,
}

/// Merged appearances by key. Entries are shared (`Arc`); [`Self::sweep`] drops those no
/// character holds any more.
pub struct AppearanceCache<T> {
    entries: HashMap<AppearanceKey, Arc<T>>,
    work: CacheWork,
}

impl<T> Default for AppearanceCache<T> {
    fn default() -> Self {
        Self {
            entries: HashMap::new(),
            work: CacheWork::default(),
        }
    }
}

impl<T> AppearanceCache<T> {
    /// The entry for `key`, merging it with `merge` the first time.
    ///
    /// # Errors
    /// `merge`'s error; nothing is cached then.
    pub fn get_or_merge<E>(
        &mut self,
        key: AppearanceKey,
        merge: impl FnOnce() -> Result<T, E>,
    ) -> Result<Arc<T>, E> {
        if let Some(entry) = self.entries.get(&key) {
            self.work.hits += 1;
            return Ok(Arc::clone(entry));
        }
        let entry = Arc::new(merge()?);
        self.work.merges += 1;
        self.entries.insert(key, Arc::clone(&entry));
        Ok(entry)
    }

    /// The cached entry for `key`, if any, without counting a lookup.
    #[must_use]
    pub fn peek(&self, key: AppearanceKey) -> Option<&Arc<T>> {
        self.entries.get(&key)
    }

    /// Drops every entry only the cache still holds.
    pub fn sweep(&mut self) {
        let before = self.entries.len();
        self.entries.retain(|_, entry| Arc::strong_count(entry) > 1);
        self.work.evictions += before - self.entries.len();
    }

    /// How many appearances are cached.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether nothing is cached.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The work done so far.
    #[must_use]
    pub const fn work(&self) -> CacheWork {
        self.work
    }
}
