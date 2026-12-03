//! Which server-owned character a local selection slot plays (ADR 0017).
use mmorpg_core::CharacterId;
use std::collections::{BTreeMap, BTreeSet};

/// Local selection history shared by both clients. The host owns the roster.
pub type Slots = BTreeMap<String, Vec<String>>;

/// Resume the slot's own character or adopt the first matching character from another
/// device that no other local slot plays. The caller filters the roster by class and sex.
pub fn choose<'a>(
    slots: &Slots,
    local_id: &str,
    mut matching: impl Iterator<Item = &'a CharacterId> + Clone,
) -> Option<CharacterId> {
    if let Some(known) = slots.get(local_id) {
        for previous in known.iter().rev() {
            if let Some(id) = matching.clone().find(|id| id.as_str() == previous) {
                return Some(id.clone());
            }
        }
    }
    let used: BTreeSet<&str> = slots.values().flatten().map(String::as_str).collect();
    matching.find(|id| !used.contains(id.as_str())).cloned()
}
