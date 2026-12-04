//! Which server-owned character a local selection slot plays (ADR 0017).
use mmorpg_core::{CharacterId, ClassChoice};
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

/// An account roster row's words (#1231): `warden-1 · Female warden · level 3`; a character not yet
/// committed shows level 1.
#[must_use]
pub fn entry_label(id: &CharacterId, class: ClassChoice, level: Option<u8>) -> String {
    format!(
        "{} · {:?} {} · level {}",
        id.as_str(),
        class.sex,
        class.class.name(),
        level.unwrap_or(1)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use mmorpg_core::{PlayerClass, Sex};

    #[test]
    fn roster_rows_name_id_body_class_and_level() {
        let id = CharacterId::new("warden-1").unwrap();
        let class = ClassChoice {
            class: PlayerClass::Warden,
            sex: Sex::Female,
        };
        assert_eq!(
            entry_label(&id, class, Some(3)),
            "warden-1 · Female warden · level 3"
        );
        assert_eq!(
            entry_label(&id, class, None),
            "warden-1 · Female warden · level 1"
        );
    }
}
