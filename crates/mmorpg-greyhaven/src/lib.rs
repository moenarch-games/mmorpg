#![forbid(unsafe_code)]
// No platform-libm float functions in authoritative code (clippy.toml, #1109).
#![cfg_attr(not(test), warn(clippy::disallowed_methods))]

//! Greyhaven's game content (#1633): the vale and its settlements, Isendale (zone 2, #2082),
//! Redbrand Depths, the Seam Test zones, the combat sandbox's creatures and the world map that
//! names a zone's content, together with the values of the rules core reads process-wide (items,
//! finds, waystones, incident tuning) and every tuning file's loader and check. The land every
//! terrain zone is built on ([`land`]: its region, design, forests, boulders and boundary wall)
//! is shared by Greyhaven Vale and Isendale, each from its own files under `content/<zone>/`, and
//! so are the adopted offline terrain refinements ([`terrain_refinement`], #2088) and the zones the
//! offline terrain pipeline serves ([`terrain_zone`]). A zone's villages and camps ([`site`]) and
//! its finds ([`discoveries`]) load from such files too (#2118); Isendale's do.
//!
//! Every consumer imports Greyhaven from this crate, and each entry point (zone host, browser
//! local host, WASM adapters, scenario runners, native client) calls [`install`] at start-up;
//! every zone content of the world map installs it too. It links only the simulation: core
//! never depends on it, and it never links presentation, the client rules or a host.

mod discoveries;
pub mod greyhaven_vale;
pub mod incidents;
pub mod isendale;
pub mod land;
pub mod redbrand_depths;
pub mod sandbox;
pub mod seam_test;
pub mod site;
pub mod sources;
pub mod terrain_refinement;
pub mod terrain_zone;

pub use greyhaven_vale::ZONE as GREYHAVEN_ZONE;
pub use greyhaven_vale::economy::{
    fenford_trader_stock, loot_table, smith_stock, starter_vendor_stock,
};
pub use greyhaven_vale::greyhaven_vale_definition;
pub use greyhaven_vale::install;
pub use greyhaven_vale::items::item_origin;
pub use greyhaven_vale::waystones::{BARROWDOWN, FENFORD, GREYHAVEN_OUTPOST, WESTMERE_LODGE};
pub use mmorpg_core::{class_starter_items, item_value};
pub use seam_test::{SEAM_TEST_EAST, SEAM_TEST_WEST, content_for_zone};

/// Every zone's quests: what a zone that offers none carries in its travellers' logs (#145).
#[must_use]
pub fn every_quest() -> Vec<mmorpg_core::Quest> {
    let mut quests = greyhaven_vale::quests::quests();
    quests.extend(isendale::quests());
    quests
}
