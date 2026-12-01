//! The adventurer's journal both clients show (#1388, Atlas 5.3.i1388): the content's rare
//! enemies, each with its entry once the viewer recorded it (the waystone sheet carries the
//! recorded set) and the rumour of where it keeps until then, so the journal itself is one of the
//! world's clues. Everything derives from immutable content and that set; the zone decides what
//! is recorded.
use std::collections::BTreeSet;

use mmorpg_core::ZoneContent;

/// One rare enemy in the journal.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct JournalEntry {
    pub rare: u32,
    pub name: String,
    /// Its entry once recorded, else its rumour.
    pub text: String,
    pub recorded: bool,
}

/// The viewer's journal of rare enemies.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Journal {
    /// "Mara's journal", or "Adventurer's journal" without a name.
    pub title: String,
    /// Every rare in content order: the recorded ones first, then the rumoured.
    pub entries: Vec<JournalEntry>,
    pub recorded: usize,
    pub total: usize,
}

/// The journal of the viewer `adventurer` (its character name, if known) with `recorded` from the
/// waystone sheet.
#[must_use]
pub fn journal(
    content: &ZoneContent,
    recorded: &BTreeSet<u32>,
    adventurer: Option<&str>,
) -> Journal {
    let mut entries: Vec<JournalEntry> = content
        .rares()
        .iter()
        .map(|rare| {
            let known = recorded.contains(&rare.id);
            JournalEntry {
                rare: rare.id,
                name: rare.name.clone(),
                text: if known { &rare.entry } else { &rare.rumour }.clone(),
                recorded: known,
            }
        })
        .collect();
    entries.sort_by_key(|entry| !entry.recorded);
    Journal {
        title: adventurer.map_or_else(
            || "Adventurer's journal".to_owned(),
            |name| format!("{name}'s journal"),
        ),
        recorded: entries.iter().filter(|entry| entry.recorded).count(),
        total: entries.len(),
        entries,
    }
}

/// The lines a client shows as rares join the journal between two waystone sheets.
#[must_use]
pub fn newly_recorded(
    content: &ZoneContent,
    before: &BTreeSet<u32>,
    after: &BTreeSet<u32>,
) -> Vec<String> {
    content
        .rares()
        .iter()
        .filter(|rare| after.contains(&rare.id) && !before.contains(&rare.id))
        .map(|rare| format!("Journal: {} recorded", rare.name))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use mmorpg_core::greyhaven_vale::{self, rares};

    #[test]
    fn the_journal_tells_a_recorded_rares_entry_and_the_others_rumours() {
        let content = greyhaven_vale::content();
        let empty = journal(&content, &BTreeSet::new(), None);
        assert_eq!((empty.recorded, empty.total), (0, 2));
        assert_eq!(empty.title, "Adventurer's journal");
        assert!(empty.entries.iter().all(|entry| !entry.recorded));

        let recorded = BTreeSet::from([rares::DESERTER_RARE]);
        let journal = journal(&content, &recorded, Some("Mara"));
        assert_eq!(journal.title, "Mara's journal");
        assert_eq!((journal.recorded, journal.total), (1, 2));
        let first = &journal.entries[0];
        assert_eq!(
            (first.rare, first.name.as_str(), first.recorded),
            (rares::DESERTER_RARE, "Redbrand Deserter", true)
        );
        let deserter = content.rare_of(rares::DESERTER_SPAWN).unwrap();
        assert_eq!(first.text, deserter.entry);
        let ironback = content.rare_of(rares::IRONBACK_SPAWN).unwrap();
        assert_eq!(journal.entries[1].text, ironback.rumour);

        assert_eq!(
            newly_recorded(&content, &BTreeSet::new(), &recorded),
            ["Journal: Redbrand Deserter recorded"]
        );
        assert!(newly_recorded(&content, &recorded, &recorded).is_empty());
    }
}
