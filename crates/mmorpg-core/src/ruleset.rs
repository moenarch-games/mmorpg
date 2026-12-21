//! The game rules core reads process-wide (#1633): the item catalog with its values, starter kits
//! and finds, the waystone network and the incident tuning. Core owns their types and the
//! mechanics that read them; a game authors the values and installs them as one [`Ruleset`] for
//! the whole process.
//!
//! A process runs one [`Game`]. Each entry point (zone host, browser local host, WASM adapters,
//! scenario runners, native client) installs its game at start-up with [`install`], before
//! anything reads a rule; Greyhaven's is `mmorpg_greyhaven::install`, which its zone content also
//! calls. The ruleset is built from the game's [`Game::ruleset`] the first time a rule is read,
//! not when the game is installed, so the browser's dev build can still lay edited tuning files
//! over the compiled ones first (#1606, [`crate::content_sources::install`]).
//!
//! Until a game is installed every rule reads as the empty ruleset (no items, finds, waystones
//! or incidents), and that read fixes nothing: the install that follows still applies. The first
//! install fixes the game, and installing a different one afterwards fails. A game without
//! these tables (Battle Royale) installs [`Game::NONE`] or nothing.

use std::sync::OnceLock;

use crate::content::incidents::{self, IncidentTuning};
use crate::{ItemFind, ItemId, ItemTemplate, ItemValue, PlayerClass, WaystoneSite};

/// Every process-wide rule table of one game.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Ruleset {
    items: Vec<ItemTemplate>,
    /// Beside `items`.
    values: Vec<ItemValue>,
    starters: Vec<(PlayerClass, ItemId)>,
    max_equipped_stamina: u16,
    finds: Vec<ItemFind>,
    waystones: Vec<WaystoneSite>,
    incidents: Option<IncidentTuning>,
    incident_fingerprint: Vec<u64>,
}

impl Ruleset {
    /// A ruleset without items, finds, waystones or incidents.
    #[must_use]
    pub const fn empty() -> Self {
        Self {
            items: Vec::new(),
            values: Vec::new(),
            starters: Vec::new(),
            max_equipped_stamina: 0,
            finds: Vec::new(),
            waystones: Vec::new(),
            incidents: None,
            incident_fingerprint: Vec::new(),
        }
    }

    /// The ruleset of a game's validated tables: `items` in ID order with their `values`
    /// beside them, each class's `starters` (the items a new character of the class starts with
    /// equipped), `finds` in item order, and the stones of every zone of the game, which it orders
    /// by ID.
    ///
    /// # Panics
    ///
    /// If two stones share an ID, or `values` is not beside `items`.
    #[must_use]
    pub fn new(
        items: Vec<ItemTemplate>,
        values: Vec<ItemValue>,
        starters: Vec<(PlayerClass, ItemId)>,
        finds: Vec<ItemFind>,
        mut waystones: Vec<WaystoneSite>,
        incidents: Option<IncidentTuning>,
    ) -> Self {
        waystones.sort_by_key(|site| site.id);
        assert!(
            waystones.windows(2).all(|pair| pair[0].id != pair[1].id),
            "waystone IDs are unique across zones"
        );
        assert_eq!(values.len(), items.len(), "every catalog item has a value");
        Self {
            max_equipped_stamina: crate::equipment::stamina_bound(&items),
            items,
            values,
            starters,
            finds,
            waystones,
            incident_fingerprint: incidents.as_ref().map(incidents::words).unwrap_or_default(),
            incidents,
        }
    }

    /// Every catalog item, in ID order.
    #[must_use]
    pub fn items(&self) -> &[ItemTemplate] {
        &self.items
    }

    /// What one unit of item `id` is worth, and its category; `None` for an unknown item.
    #[must_use]
    pub fn value(&self, id: ItemId) -> Option<ItemValue> {
        self.items
            .binary_search_by_key(&id, |template| template.id)
            .ok()
            .map(|index| self.values[index])
    }

    /// Each class's starter items, in class then item order.
    #[must_use]
    pub fn starters(&self) -> &[(PlayerClass, ItemId)] {
        &self.starters
    }

    /// The largest stamina any combination of catalog items reaches.
    #[must_use]
    pub const fn max_equipped_stamina(&self) -> u16 {
        self.max_equipped_stamina
    }

    /// Every variant and named item, in item order.
    #[must_use]
    pub fn finds(&self) -> &[ItemFind] {
        &self.finds
    }

    /// The whole waystone network, in ID order.
    #[must_use]
    pub fn waystones(&self) -> &[WaystoneSite] {
        &self.waystones
    }

    /// The incident tuning, if the game has incidents.
    #[must_use]
    pub const fn incidents(&self) -> Option<&IncidentTuning> {
        self.incidents.as_ref()
    }

    /// Every parsed incident value in a fixed order, for the content revision; empty without
    /// incidents.
    #[must_use]
    pub fn incident_fingerprint(&self) -> &[u64] {
        &self.incident_fingerprint
    }
}

/// A game a process can run: its name and how to build its ruleset.
#[derive(Clone, Copy, Debug)]
pub struct Game {
    /// Names the game; two installs of the same name are one game.
    pub name: &'static str,
    /// Builds the ruleset on the first read of a rule.
    pub ruleset: fn() -> Ruleset,
}

impl Game {
    /// No game's rules: an empty [`Ruleset`].
    pub const NONE: Self = Self {
        name: "none",
        ruleset: Ruleset::empty,
    };
}

static GAME: OnceLock<Game> = OnceLock::new();
static RULESET: OnceLock<Ruleset> = OnceLock::new();

/// Makes `game` this process's game. Installing the same game again is accepted, so every
/// entry point and every zone content may install it.
///
/// # Errors
///
/// If the process already runs another game.
pub fn install(game: Game) -> Result<(), String> {
    let running = GAME.get_or_init(|| game);
    if running.name == game.name {
        Ok(())
    } else {
        Err(format!(
            "this process runs the `{}` ruleset; `{}` cannot replace it",
            running.name, game.name
        ))
    }
}

/// The game this process runs, once one is installed.
#[must_use]
pub fn game() -> Option<&'static Game> {
    GAME.get()
}

/// The running game's ruleset, built on the first read after its install; before any install
/// the empty ruleset, which fixes nothing (see the module docs).
#[must_use]
pub fn active() -> &'static Ruleset {
    static EMPTY: Ruleset = Ruleset::empty();
    match GAME.get() {
        Some(game) => RULESET.get_or_init(|| (game.ruleset)()),
        None => &EMPTY,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_empty_ruleset_has_no_rules() {
        let empty = (Game::NONE.ruleset)();
        assert_eq!(empty, Ruleset::default());
        assert_eq!(empty.max_equipped_stamina(), 0);
        assert!(empty.incident_fingerprint().is_empty());
    }
}
