//! The game rules core reads process-wide (#1633): the item catalog and its finds, the waystone
//! network and the incident tuning. Core owns their types and the mechanics that read them; a
//! game authors the values and installs them as one [`Ruleset`] for the whole process.
//!
//! A process runs one [`Game`]. Each entry point (zone host, browser local host, WASM adapters,
//! scenario runners, native client) installs its game at start-up with [`install`], before
//! anything reads a rule; Greyhaven's is
//! [`greyhaven_vale::install`](crate::greyhaven_vale::install), which its zone content also
//! calls. The ruleset is built from the game's [`Game::ruleset`] the first time a rule is read,
//! not when the game is installed, so the browser's dev build can still lay edited tuning files
//! over the compiled ones first (#1606, [`crate::content_sources::install`]).
//!
//! The first read fixes the game: a process that reads a rule before installing one runs the
//! default game, and installing a different game afterwards fails. The default is Greyhaven for
//! now, while its loaders still live in this crate; once they move out (#1633's later steps),
//! the default becomes [`Game::NONE`], whose ruleset is empty, and a game such as Battle Royale
//! installs its own.

use std::sync::OnceLock;

use crate::content::incidents::{self, IncidentTuning};
use crate::{ItemFind, ItemTemplate, WaystoneSite};

/// Every process-wide rule table of one game.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Ruleset {
    items: Vec<ItemTemplate>,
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
            max_equipped_stamina: 0,
            finds: Vec::new(),
            waystones: Vec::new(),
            incidents: None,
            incident_fingerprint: Vec::new(),
        }
    }

    /// The ruleset of a game's validated tables: `items` in ID order, `finds` in item order, and
    /// the stones of every zone of the game, which it orders by ID.
    ///
    /// # Panics
    ///
    /// If two stones share an ID.
    #[must_use]
    pub fn new(
        items: Vec<ItemTemplate>,
        finds: Vec<ItemFind>,
        mut waystones: Vec<WaystoneSite>,
        incidents: Option<IncidentTuning>,
    ) -> Self {
        waystones.sort_by_key(|site| site.id);
        assert!(
            waystones.windows(2).all(|pair| pair[0].id != pair[1].id),
            "waystone IDs are unique across zones"
        );
        Self {
            max_equipped_stamina: crate::equipment::stamina_bound(&items),
            items,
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

/// The game a process runs when it reads a rule before installing one (see the module docs).
const DEFAULT: Game = crate::greyhaven_vale::GAME;

static GAME: OnceLock<Game> = OnceLock::new();
static RULESET: OnceLock<Ruleset> = OnceLock::new();

/// Makes `game` this process's game. Installing the same game again is accepted, so every
/// entry point and every zone content may install it.
///
/// # Errors
///
/// If the process already runs another game, installed or fixed by a read before any install.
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

/// The game this process runs.
#[must_use]
pub fn game() -> &'static Game {
    GAME.get_or_init(|| DEFAULT)
}

/// The running game's ruleset, built on the first call.
#[must_use]
pub fn active() -> &'static Ruleset {
    RULESET.get_or_init(|| (game().ruleset)())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn greyhaven_installs_once_and_refuses_another_game() {
        crate::greyhaven_vale::install();
        assert_eq!(install(crate::greyhaven_vale::GAME), Ok(()));
        assert!(install(Game::NONE).is_err());
        assert_eq!(game().name, crate::greyhaven_vale::GAME.name);
        assert!(!active().items().is_empty());
        assert!(active().incidents().is_some());
    }

    #[test]
    fn the_empty_ruleset_has_no_rules() {
        let empty = (Game::NONE.ruleset)();
        assert_eq!(empty, Ruleset::default());
        assert_eq!(empty.max_equipped_stamina(), 0);
        assert!(empty.incident_fingerprint().is_empty());
    }
}
