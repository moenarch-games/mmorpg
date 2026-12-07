//! The native client's tracked quests (#1648): the shared [`QuestPins`] of the entered
//! character, kept in `quest-pins.json` in the configuration directory beside the other local
//! preferences. Nothing here reaches the zone.
use mmorpg_client_model::quest_pins::{self, QuestPins, TrackOutcome};
use mmorpg_core::{QuestId, QuestSheet};

/// The entered character's pins, where they are stored and the last refusal.
#[derive(Debug, Default)]
pub struct TrackedQuests {
    pub pins: QuestPins,
    /// The world and character the pins belong to; without one they are not stored.
    scope: Option<String>,
    /// Sheets observed since the scope's own session began may prune pins; an earlier
    /// session's sheet must not.
    session: bool,
    /// The limit's explanation after a refused Track, until the next press.
    pub notice: Option<&'static str>,
}

fn store_path() -> Option<std::path::PathBuf> {
    crate::roster::config_dir().map(|dir| dir.join("quest-pins.json"))
}

fn read_store() -> String {
    store_path()
        .and_then(|path| std::fs::read_to_string(path).ok())
        .unwrap_or_default()
}

impl TrackedQuests {
    /// The pins `character` keeps in `world`.
    pub fn select(&mut self, world: &str, character: &str) {
        let scope = quest_pins::scope(world, character);
        self.pins = QuestPins::load(&read_store(), &scope);
        self.scope = Some(scope);
        self.session = false;
        self.notice = None;
    }

    /// A new connection's sheets begin.
    pub fn begin_session(&mut self) {
        self.session = true;
    }

    /// Tracks or untracks `quest`; a full tracker explains its limit instead.
    pub fn toggle(&mut self, quest: QuestId) {
        match self.pins.toggle(quest) {
            TrackOutcome::Full => self.notice = Some(quest_pins::LIMIT_TEXT),
            TrackOutcome::Tracked | TrackOutcome::Untracked => {
                self.notice = None;
                self.save();
            }
        }
    }

    /// Drops the pins of quests the received sheet no longer holds.
    pub fn observe(&mut self, sheet: &QuestSheet) {
        if self.session && self.pins.retain_active(sheet) {
            self.notice = None;
            self.save();
        }
    }

    fn save(&self) {
        let (Some(scope), Some(path)) = (&self.scope, store_path()) else {
            return;
        };
        let store = self.pins.save(&read_store(), scope);
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        // An unwritable store keeps the pins for this session only.
        let _ = std::fs::write(path, store);
    }
}
