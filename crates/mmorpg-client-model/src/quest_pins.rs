//! The quests a player pins to the HUD tracker (#1648, Atlas 5.2.i1648): up to
//! [`MAX_TRACKED`] active quests in the order the player chose them, while the quest log keeps
//! the complete list. Pinning is a local presentation preference, scoped to one character in
//! one world: nothing here reaches the zone, and it changes no quest eligibility, progress,
//! reward, marker or interaction priority.
//!
//! The player alone adds a pin: accepting a quest, progress or proximity never track or switch
//! one, and a full tracker refuses a fourth instead of evicting one. A quest leaving the
//! received sheet (hand-in or abandonment) loses its pin without a replacement.
use std::collections::BTreeMap;

use mmorpg_core::{QuestId, QuestSheet};

/// How many quests the HUD tracker shows at most.
pub const MAX_TRACKED: usize = 3;

/// The refusal when a fourth quest would be tracked.
pub const LIMIT_TEXT: &str =
    "You can track up to 3 quests. Untrack one in the quest log to track this one.";

/// The tracker's route back to the quest log while active quests exist but none is tracked.
pub const NONE_TRACKED_TEXT: &str =
    "No quests tracked. Open the quest log and choose Track on up to 3 quests.";

/// The tracker's line without any active quest. The Interact prompt names the key beside a giver.
pub const NO_QUESTS_TEXT: &str =
    "No active quests. Look for ! over quest givers and talk to them.";

/// What a Track/Untrack press did.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TrackOutcome {
    Tracked,
    Untracked,
    /// The tracker already holds [`MAX_TRACKED`] quests; nothing changed.
    Full,
}

/// The tracked quests in the player's chosen order.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct QuestPins {
    quests: Vec<QuestId>,
}

impl QuestPins {
    /// The tracked quests, first tracked first.
    #[must_use]
    pub fn tracked(&self) -> &[QuestId] {
        &self.quests
    }

    #[must_use]
    pub fn is_tracked(&self, quest: QuestId) -> bool {
        self.quests.contains(&quest)
    }

    #[must_use]
    pub fn is_full(&self) -> bool {
        self.quests.len() >= MAX_TRACKED
    }

    /// The journal button's label for `quest`.
    #[must_use]
    pub fn button_label(&self, quest: QuestId) -> &'static str {
        if self.is_tracked(quest) {
            "Untrack"
        } else {
            "Track"
        }
    }

    /// Tracks `quest` at the end of the order, or untracks it; a full tracker refuses.
    pub fn toggle(&mut self, quest: QuestId) -> TrackOutcome {
        if let Some(index) = self.quests.iter().position(|pinned| *pinned == quest) {
            self.quests.remove(index);
            TrackOutcome::Untracked
        } else if self.is_full() {
            TrackOutcome::Full
        } else {
            self.quests.push(quest);
            TrackOutcome::Tracked
        }
    }

    /// Drops the pins of quests the received `sheet` no longer holds (handed in or abandoned),
    /// keeping the others' order and choosing no replacement. Whether any pin went.
    pub fn retain_active(&mut self, sheet: &QuestSheet) -> bool {
        let before = self.quests.len();
        self.quests
            .retain(|quest| sheet.entries.iter().any(|entry| entry.quest == *quest));
        self.quests.len() != before
    }

    /// The pins `store` keeps for `scope`; an unreadable store or scope has none.
    #[must_use]
    pub fn load(store: &str, scope: &str) -> Self {
        let mut pins = Self::default();
        for quest in parse_store(store).remove(scope).unwrap_or_default() {
            let quest = QuestId::new(quest);
            if !pins.is_tracked(quest) && !pins.is_full() {
                pins.quests.push(quest);
            }
        }
        pins
    }

    /// `store` with `scope`'s pins replaced by these (removed when none), as JSON: an object
    /// from scope to quest IDs in order. Other scopes are kept as they were.
    #[must_use]
    pub fn save(&self, store: &str, scope: &str) -> String {
        let mut scopes = parse_store(store);
        if self.quests.is_empty() {
            scopes.remove(scope);
        } else {
            scopes.insert(
                scope.to_owned(),
                self.quests.iter().map(|quest| quest.get()).collect(),
            );
        }
        serde_json::to_string(&scopes).unwrap_or_else(|_| "{}".to_owned())
    }
}

/// The scope a character's pins are kept under: one world (local play, a host, a server) and
/// the character's stable ID there, so switching either never mixes selections.
#[must_use]
pub fn scope(world: &str, character: &str) -> String {
    format!("{world}/{character}")
}

fn parse_store(store: &str) -> BTreeMap<String, Vec<u32>> {
    serde_json::from_str(store).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use mmorpg_core::QuestEntry;

    use super::*;

    fn sheet(quests: &[u32]) -> QuestSheet {
        QuestSheet {
            entries: quests
                .iter()
                .map(|quest| QuestEntry {
                    quest: QuestId::new(*quest),
                    progress: Default::default(),
                })
                .collect(),
            ..QuestSheet::default()
        }
    }

    fn ids(pins: &QuestPins) -> Vec<u32> {
        pins.tracked().iter().map(|quest| quest.get()).collect()
    }

    #[test]
    fn three_pins_keep_their_order_and_a_fourth_is_refused() {
        let mut pins = QuestPins::default();
        assert_eq!(pins.toggle(QuestId::new(7)), TrackOutcome::Tracked);
        assert_eq!(pins.toggle(QuestId::new(2)), TrackOutcome::Tracked);
        assert_eq!(pins.toggle(QuestId::new(5)), TrackOutcome::Tracked);
        assert_eq!(pins.toggle(QuestId::new(1)), TrackOutcome::Full);
        assert_eq!(ids(&pins), [7, 2, 5]);
        assert_eq!(pins.button_label(QuestId::new(1)), "Track");
        assert_eq!(pins.button_label(QuestId::new(2)), "Untrack");
        assert_eq!(pins.toggle(QuestId::new(2)), TrackOutcome::Untracked);
        assert_eq!(pins.toggle(QuestId::new(1)), TrackOutcome::Tracked);
        assert_eq!(ids(&pins), [7, 5, 1]);
    }

    #[test]
    fn hand_in_or_abandonment_drops_only_that_pin() {
        let mut pins = QuestPins::default();
        for quest in [3, 1, 4] {
            pins.toggle(QuestId::new(quest));
        }
        assert!(!pins.retain_active(&sheet(&[1, 3, 4, 9])));
        assert!(pins.retain_active(&sheet(&[3, 4, 9])));
        assert_eq!(ids(&pins), [3, 4]);
    }

    #[test]
    fn the_store_keeps_each_scope_apart() {
        let mut first = QuestPins::default();
        first.toggle(QuestId::new(4));
        first.toggle(QuestId::new(2));
        let mut second = QuestPins::default();
        second.toggle(QuestId::new(9));
        let a = scope("local", "local-a");
        let b = scope("host", "local-a");
        let store = second.save(&first.save("", &a), &b);
        assert_eq!(QuestPins::load(&store, &a), first);
        assert_eq!(QuestPins::load(&store, &b), second);
        assert_eq!(QuestPins::load(&store, "local/other"), QuestPins::default());
        let cleared = QuestPins::default().save(&store, &a);
        assert_eq!(QuestPins::load(&cleared, &a), QuestPins::default());
        assert_eq!(QuestPins::load(&cleared, &b), second);
        // Damaged or overlong stores load as at most three distinct pins, or none.
        assert_eq!(QuestPins::load("not json", &a), QuestPins::default());
        let long = QuestPins::load(r#"{"s":[1,1,2,3,4]}"#, "s");
        assert_eq!(ids(&long), [1, 2, 3]);
    }
}
