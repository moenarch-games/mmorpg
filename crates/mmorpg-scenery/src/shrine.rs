//! The Sunken Shrine's kit (#431): asset-tooling's `shrine-kit` modules (`shrine.kit.<part>`,
//! variant `default`).
//!
//! Where each module stands is world dressing (#683):
//! `content/greyhaven/dressing/sunken-shrine.json` places the arch and broken walls on the plaza,
//! the pillars, the fallen blocks, the altar, the cave's mouth, tunnels and air-pocket room, and
//! the sealed vault's passage, room and closed end on the grid
//! [`mmorpg_greyhaven::greyhaven_vale::shrine`] lays out; weed, silt drifts and shells only render.
//! Both clients draw them as an ordinary placed kit (`mmorpg-presentation`'s `placed-kits.json`),
//! and each collides as the kit's proxies, generated from the art
//! (`content/greyhaven/authoring/collision.py`).

/// The shrine kit's rolling release the clients draw.
pub const RELEASE: &str = "shrine-kit";
