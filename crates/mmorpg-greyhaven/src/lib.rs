#![forbid(unsafe_code)]
//! Greyhaven's game content (#1633): the vale and its settlements, Redbrand Depths, the Seam
//! Test zones and the world map that names a zone's content, together with the values of the
//! rules core reads process-wide (items, finds, waystones, incident tuning).
//!
//! Every consumer imports Greyhaven from this crate, and each entry point (zone host, browser
//! local host, WASM adapters, scenario runners, native client) calls [`install`] at start-up.
//! For now the content still lives in `mmorpg-core` and this crate re-exports it; the code moves
//! here in #1633's next step, without changing these paths. It links only the simulation: core
//! never depends on it, and it never links presentation, the client rules or a host.

pub use mmorpg_core::greyhaven_vale::install;
pub use mmorpg_core::{
    BARROWDOWN, FENFORD, GREYHAVEN_OUTPOST, GREYHAVEN_ZONE, SEAM_TEST_EAST, SEAM_TEST_WEST,
    WESTMERE_LODGE, class_starter_items, content_for_zone, fenford_trader_stock, greyhaven_vale,
    greyhaven_vale_definition, incidents, item_origin, item_value, loot_table, redbrand_depths,
    seam_test, smith_stock, starter_vendor_stock,
};
