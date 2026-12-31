//! Greyhaven's stones of the waystone network (#145, #818) as content:
//! `content/greyhaven/waystones.json`. The network's rules stay generic in [`mmorpg_core::waystone`];
//! the network's catalog joins these stones with the other zones' ([`mmorpg_core::waystones`]), and
//! Greyhaven binds them all ([`mmorpg_core::ZoneContent::with_waystones`]).

use std::sync::LazyLock;

use serde::Deserialize;

use mmorpg_core::content_sources::{self as sources, File, Sources, shape};

use super::spawns::Facing;
use mmorpg_core::{WaystoneId, WaystoneSite, ZoneId};

/// The Greyhaven Outpost stone, beside the hub's well.
pub const GREYHAVEN_OUTPOST: WaystoneId = handle(1);
/// Barrowdown's stone, by the hamlet's well on the King's Road Downs (#818).
pub const BARROWDOWN: WaystoneId = handle(4);
/// Fenford's stone, by the Fenwater's ford (#818).
pub const FENFORD: WaystoneId = handle(5);
/// The Westmere Lodge's stone, on Westmere Tarn's eastern shore (#818).
pub const WESTMERE_LODGE: WaystoneId = handle(6);

const fn handle(value: u32) -> WaystoneId {
    match WaystoneId::new(value) {
        Some(id) => id,
        None => panic!("waystone IDs are nonzero"),
    }
}

mmorpg_core::content_file!(PATH, SOURCE = "greyhaven/waystones.json");

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct Source {
    version: u32,
    #[serde(default, rename = "note")]
    _note: mmorpg_core::content_sources::Note,
    stones: Vec<Stone>,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct Stone {
    id: u32,
    name: String,
    #[serde(default, rename = "note")]
    _note: mmorpg_core::content_sources::Note,
    stone: [i32; 2],
    arrival: [i32; 2],
    facing: Facing,
}

fn parse(source: &str, zone: ZoneId) -> Result<Vec<WaystoneSite>, String> {
    let source: Source = serde_json::from_str(source).map_err(|error| error.to_string())?;
    sources::version(source.version)?;
    let mut sites = Vec::with_capacity(source.stones.len());
    for stone in source.stones {
        let id = WaystoneId::new(stone.id).ok_or("stone ID 0 names no stone")?;
        if sites.iter().any(|site: &WaystoneSite| site.id == id) {
            return Err(format!("stone {} appears twice", stone.id));
        }
        sites.push(WaystoneSite {
            id,
            name: stone.name,
            zone,
            stone: stone.stone,
            arrival: stone.arrival,
            facing: stone.facing.yaw()?,
        });
    }
    sites.sort_by_key(|site| site.id);
    Ok(sites)
}

/// Greyhaven's stones, with every handle its code refers to.
fn parse_greyhaven(source: &str) -> Result<Vec<WaystoneSite>, String> {
    let sites = parse(source, super::ZONE)?;
    for handle in [GREYHAVEN_OUTPOST, BARROWDOWN, FENFORD, WESTMERE_LODGE] {
        if !sites.iter().any(|site| site.id == handle) {
            return Err(format!("stone handle {} is in no row", handle.get()));
        }
    }
    Ok(sites)
}

/// The file the loader reads (#1591).
pub(crate) fn files() -> Vec<File> {
    vec![file(PATH, SOURCE)]
}

/// A zone's stones' file at `path`.
pub(crate) fn file(path: &str, compiled: &'static str) -> File {
    File::new(path, "waystones", compiled, shape::<Source>)
}

/// The waystones of `sources`.
pub(crate) fn load(sources: Sources) -> Result<Vec<WaystoneSite>, String> {
    parse_greyhaven(sources.text(PATH, SOURCE)).map_err(|error| format!("waystones.json: {error}"))
}

/// The stones at `path` standing in `zone`.
pub(crate) fn load_from(
    sources: Sources,
    path: &str,
    compiled: &'static str,
    zone: ZoneId,
) -> Result<Vec<WaystoneSite>, String> {
    parse(sources.text(path, compiled), zone).map_err(|error| format!("{path}: {error}"))
}

#[cfg(test)]
pub(crate) fn schemas() -> Vec<(&'static str, schemars::Schema)> {
    vec![("waystones", schemars::schema_for!(Source))]
}

static SITES: LazyLock<Vec<WaystoneSite>> =
    LazyLock::new(|| load(sources::active()).expect("committed Greyhaven waystones are valid"));

/// Greyhaven's stones, by ID.
pub(crate) fn sites() -> &'static [WaystoneSite] {
    &SITES
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_stones_load_and_every_handle_resolves() {
        assert_eq!(sites().len(), 4);
        let without_fenford = SOURCE.replacen("\"id\": 5,", "\"id\": 7,", 1);
        let error = parse_greyhaven(&without_fenford).err().unwrap();
        assert!(error.contains("handle 5"), "{error}");
    }
}
