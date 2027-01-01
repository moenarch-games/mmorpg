//! The game's tuning files and their check (#1591, #1633): Greyhaven's and Isendale's (#2118).
//!
//! Every tuning file the game reads (items and their finds, creatures, vendors, loot, spawns,
//! incidents, the practice yards, waystones, each terrain zone's region, the quest chains, the
//! settlement archetypes and migrated settlements, the sites and discoveries of zones without
//! them, and core's own: the class and creature abilities, the combat tuning, the movement feel
//! and the combat feel) is compiled in, and every loader reads it through core's [`Sources`]
//! ([`mmorpg_core::content_sources`]).
//!
//! [`check`] runs every loader and validation over an edited set without touching the zone's
//! committed content, for the `check-content` example and the browser's dev reload. Only the
//! non-default `dev-content` feature can [`install`] a set for the running process.

use std::collections::BTreeMap;

pub use mmorpg_core::content_sources::{File, Plan, Sources};

use crate::greyhaven_vale::{
    design, economy, finds, items, outlines, practice_yard, quests, region, settlement_model,
    spawns, units, waystones,
};
use crate::{incidents, isendale};
use mmorpg_core::content_sources as core;

/// Every tuning file, in a fixed order: Greyhaven's, then core's.
#[must_use]
pub fn files() -> Vec<File> {
    // Isendale's (#2118) stand beside Greyhaven's of their kind.
    let mut files = items::files();
    files.extend(units::files());
    files.extend(isendale::creature_files());
    files.extend(economy::vendor_files());
    files.extend(isendale::vendor_files());
    files.extend(economy::loot_files());
    files.extend(isendale::loot_files());
    files.extend(spawns::files());
    files.extend(isendale::spawn_files());
    files.extend(practice_yard::files());
    files.push(isendale::yard_file());
    files.extend(incidents::files());
    files.extend(waystones::files());
    files.push(isendale::waystones_file());
    files.extend(finds::files());
    files.extend(region::files());
    // Each terrain zone's region, design, macro terrain and areas, kind by kind (#2082).
    files.push(isendale::region_file());
    files.extend([design::greyhaven_design_file(), isendale::design_file()]);
    files.extend([design::greyhaven_terrain_file(), isendale::terrain_file()]);
    files.extend(outlines::files());
    files.push(isendale::areas_file());
    files.extend(quests::files());
    files.extend(isendale::quest_files());
    files.extend(settlement_model::files());
    files.extend(isendale::site_files());
    files.push(isendale::discoveries_file());
    files.extend(core::files());
    files
}

/// Every error the tuning loaders find in `sources`: first each file's shape (unknown or
/// missing fields, wrong types), then, if every file reads, each loader's own validation and
/// what spans files (names resolve, every creature has loot, …). Empty when the set loads.
#[must_use]
pub fn check(sources: Sources) -> Vec<String> {
    let mut errors: Vec<String> = files()
        .iter()
        .filter_map(|file| file.check_shape(sources).err())
        .collect();
    if !errors.is_empty() {
        return errors;
    }
    let mut record = |result: Result<(), String>| {
        if let Err(error) = result {
            errors.push(error);
        }
    };
    let catalog = items::load(sources);
    match (
        units::load(sources).map(|(templates, _)| templates),
        &catalog,
    ) {
        (Ok(templates), catalog) => {
            record(practice_yard::load(sources, &templates).map(drop));
            // Vendors and quests name NPCs the area files place, and items of the catalog.
            match (spawns::load(sources, &templates), catalog) {
                (Ok(placed), Ok(catalog)) => {
                    let npcs = units::npcs_with(&placed.npcs);
                    // Vendors take a settlement trader's terms from its settlement (#1655).
                    match settlement_model::load(sources, &npcs) {
                        Ok(settlements) => record(
                            economy::load(sources, &templates, &npcs, catalog, &settlements)
                                .map(drop),
                        ),
                        Err(error) => record(Err(error)),
                    }
                    record(quests::load(sources, &templates, &npcs, catalog).map(drop));
                }
                (placed, _) => record(placed.map(drop)),
            }
        }
        (Err(error), _) => record(Err(error)),
    }
    match &catalog {
        Ok(catalog) => record(finds::load(sources, catalog).map(drop)),
        Err(error) => record(Err(error.clone())),
    }
    record(incidents::load(sources).map(drop));
    record(waystones::load(sources).map(drop));
    match region::load(sources) {
        Ok(region) => record(design::load_greyhaven(sources, &region).map(drop)),
        Err(error) => record(Err(error)),
    }
    record(outlines::load_from_greyhaven(sources).map(drop));
    errors.extend(isendale::check(sources));
    errors.extend(core::check(sources));
    errors
}

/// Splits `edited` (text by path under `content/`) into the changed tuning files and the rest.
#[must_use]
pub fn plan(edited: BTreeMap<String, String>) -> Plan {
    core::plan(&files(), edited)
}

/// Installs `changed` (text by path under `content/`, as [`plan`] splits it) as the running
/// process's tuning files, after [`check`] accepts it ([`core::install`]).
///
/// # Errors
///
/// Every error [`check`] finds, or why the set comes too late.
#[cfg(feature = "dev-content")]
pub fn install(changed: BTreeMap<String, String>) -> Result<(), String> {
    let errors = check(Sources::overriding(&changed));
    if !errors.is_empty() {
        return Err(errors.join("\n"));
    }
    core::install(changed)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `value` with every object's keys in order, whichever order `serde_json` keeps.
    fn sorted(value: serde_json::Value) -> serde_json::Value {
        match value {
            serde_json::Value::Object(map) => {
                let mut entries: Vec<_> = map.into_iter().collect();
                entries.sort_by(|(a, _), (b, _)| a.cmp(b));
                serde_json::Value::Object(
                    entries
                        .into_iter()
                        .map(|(key, value)| (key, sorted(value)))
                        .collect(),
                )
            }
            serde_json::Value::Array(items) => {
                serde_json::Value::Array(items.into_iter().map(sorted).collect())
            }
            other => other,
        }
    }

    /// Compares `text` with the committed `path`, or writes it under `MMORPG_UPDATE_FIXTURES`.
    fn committed(path: &std::path::Path, text: &str) {
        if std::env::var_os("MMORPG_UPDATE_FIXTURES").is_some() {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        } else {
            let committed = std::fs::read_to_string(path).unwrap_or_default();
            assert!(
                committed == text,
                "{} is stale: regenerate it with MMORPG_UPDATE_FIXTURES=1 cargo test -p mmorpg-greyhaven --lib sources",
                path.display()
            );
        }
    }

    /// A directory of tuning files holds nothing else: a file there that no loader lists would be ignored.
    #[test]
    fn every_file_beside_a_listed_one_is_listed() {
        let content = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content");
        let listed: std::collections::BTreeSet<_> = files()
            .iter()
            .map(|file| content.join(&file.path))
            .collect();
        let directories: std::collections::BTreeSet<_> =
            listed.iter().filter_map(|path| path.parent()).collect();
        for directory in directories {
            // A terrain zone's own directory also holds presentation files (its horizon, #2102).
            if crate::terrain_zone::TerrainZone::ALL
                .iter()
                .any(|zone| directory == content.join(zone.directory()))
            {
                continue;
            }
            for entry in std::fs::read_dir(directory).unwrap() {
                let path = entry.unwrap().path();
                let json = path
                    .extension()
                    .is_some_and(|extension| extension == "json");
                assert!(
                    !json || listed.contains(&path),
                    "no loader lists {}",
                    path.display()
                );
            }
        }
    }

    /// The content schemas (`content/schemas/<kind>.schema.json`) come from the loaders' source
    /// types, and `.vscode/settings.json` points every tuning file at its kind's schema.
    #[test]
    fn the_committed_schemas_and_their_editor_mapping_are_current() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let schemas = [
            items::schemas(),
            units::schemas(),
            economy::schemas(),
            spawns::schemas(),
            practice_yard::schemas(),
            incidents::schemas(),
            waystones::schemas(),
            finds::schemas(),
            region::schemas(),
            design::schemas(),
            outlines::schemas(),
            quests::schemas(),
            settlement_model::schemas(),
            crate::site::schemas(),
            crate::discoveries::schemas(),
            core::schemas(),
        ]
        .concat();
        let files = files();
        let mut kinds: Vec<&str> = files.iter().map(|file| file.kind).collect();
        kinds.dedup();
        assert_eq!(
            kinds,
            schemas.iter().map(|(kind, _)| *kind).collect::<Vec<_>>(),
            "every kind has one schema, in file order"
        );

        let directory = root.join("content/schemas");
        for (kind, schema) in &schemas {
            let mut value = schema.clone().to_value();
            value["title"] = format!("Greyhaven {kind} file").into();
            let text = serde_json::to_string_pretty(&sorted(value)).unwrap() + "\n";
            committed(&directory.join(format!("{kind}.schema.json")), &text);
        }
        let mut stale: Vec<String> = std::fs::read_dir(&directory)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|name| {
                !kinds
                    .iter()
                    .any(|kind| *name == format!("{kind}.schema.json"))
            })
            .collect();
        stale.sort();
        assert!(stale.is_empty(), "no loader reads {stale:?}");

        let mapping: Vec<serde_json::Value> = kinds
            .iter()
            .map(|kind| {
                let matches: Vec<String> = files
                    .iter()
                    .filter(|file| file.kind == *kind)
                    .map(|file| format!("content/{}", file.path))
                    .collect();
                serde_json::json!({
                    "fileMatch": matches,
                    "url": format!("./content/schemas/{kind}.schema.json"),
                })
            })
            .collect();
        let settings = serde_json::json!({ "json.schemas": mapping });
        let text = serde_json::to_string_pretty(&sorted(settings)).unwrap() + "\n";
        committed(&root.join(".vscode/settings.json"), &text);
    }
}
