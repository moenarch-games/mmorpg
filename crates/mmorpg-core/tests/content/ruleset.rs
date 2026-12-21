//! Greyhaven's ruleset is the process's game (#1633): installing it again is accepted, another
//! game is refused. Moved from `ruleset.rs`'s unit tests (#1633).
use mmorpg_core::ruleset::{Game, active, game, install};
use mmorpg_greyhaven::greyhaven_vale;

#[test]
fn greyhaven_installs_once_and_refuses_another_game() {
    greyhaven_vale::install();
    assert_eq!(install(greyhaven_vale::GAME), Ok(()));
    assert!(install(Game::NONE).is_err());
    assert_eq!(
        game().map(|game| game.name),
        Some(greyhaven_vale::GAME.name)
    );
    assert!(!active().items().is_empty());
    assert!(active().incidents().is_some());
}
