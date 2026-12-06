//! Where Greyhaven's tuning loaders read their files (#1591).
//!
//! Every tuning file (items and their finds, creatures, vendors, loot, spawns, incidents, the
//! practice yard, waystones, the region, the quest chains, the settlement archetypes and migrated
//! settlements and the class and creature abilities) is
//! compiled in with `include_str!`, so WASM, network hosts and replays see the same content
//! without file I/O. The loaders read that text through [`Sources`]: [`Sources::COMPILED`] is the
//! compiled-in text, and [`Sources::overriding`] lays a map of edited files over it, keyed by
//! their path under `content/` (`greyhaven/vendors/trader-maren.json`).
//!
//! [`check`] runs the same loaders and validation over such a set without touching the zone's
//! committed content, for the `check-content` example and the browser's dev reload. Only the
//! non-default `dev-content` feature can [`install`] a set for the running process: the dev
//! build of the browser's local host, before anything reads content. Without it the loaders
//! read the compiled text and nothing else.

use std::collections::BTreeMap;

use serde::Deserialize;

use super::greyhaven_vale::{
    economy, finds, items, practice_yard, quests, region, settlement_model, spawns, units,
    waystones,
};
use super::incidents;
use crate::ability::catalog as abilities;

/// The text the tuning loaders read: the compiled-in files, with an optional set of edited ones
/// over them.
#[derive(Clone, Copy, Debug)]
pub struct Sources<'a> {
    overrides: Option<&'a BTreeMap<String, String>>,
}

impl Sources<'static> {
    /// The compiled-in files.
    pub const COMPILED: Self = Self { overrides: None };
}

impl<'a> Sources<'a> {
    /// The compiled-in files, with `overrides` (text by path under `content/`) in place of
    /// theirs.
    #[must_use]
    pub const fn overriding(overrides: &'a BTreeMap<String, String>) -> Self {
        Self {
            overrides: Some(overrides),
        }
    }

    /// The text of `content/<path>`, `compiled` unless overridden.
    pub(crate) fn text(self, path: &str, compiled: &'static str) -> &'a str {
        match self.overrides {
            Some(overrides) => overrides.get(path).map_or(compiled, String::as_str),
            None => compiled,
        }
    }

    /// `[(stem, text)]` of the compiled-in files of `content/greyhaven/<dir>/`.
    pub(crate) fn dir(
        self,
        dir: &str,
        files: &[(&'static str, &'static str)],
    ) -> Vec<(&'static str, &'a str)> {
        files
            .iter()
            .map(|&(stem, compiled)| (stem, self.text(&dir_path(dir, stem), compiled)))
            .collect()
    }
}

/// `greyhaven/<dir>/<stem>.json`.
fn dir_path(dir: &str, stem: &str) -> String {
    format!("greyhaven/{dir}/{stem}.json")
}

/// The sources the running process's loaders read: the compiled-in files, or with the
/// `dev-content` feature the set [`install`] accepted.
#[cfg(not(feature = "dev-content"))]
pub(crate) const fn active() -> Sources<'static> {
    Sources::COMPILED
}

/// The sources the running process's loaders read: the compiled-in files, or with the
/// `dev-content` feature the set [`install`] accepted.
#[cfg(feature = "dev-content")]
pub(crate) fn active() -> Sources<'static> {
    dev::READ.store(true, std::sync::atomic::Ordering::SeqCst);
    Sources {
        overrides: dev::INSTALLED.get(),
    }
}

/// A free-form design note: a string or a list of lines, which loading ignores.
#[derive(Default)]
pub(crate) struct Note;

impl<'de> Deserialize<'de> for Note {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        serde::de::IgnoredAny::deserialize(deserializer).map(|_| Self)
    }
}

#[cfg(test)]
impl schemars::JsonSchema for Note {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "Note".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "description": "A design note, which loading ignores.",
            "anyOf": [
                { "type": "string" },
                { "type": "array", "items": { "type": "string" } }
            ]
        })
    }
}

/// One tuning file the loaders read.
#[derive(Clone, Debug)]
pub struct File {
    /// Its path under `content/`.
    pub path: String,
    /// Its kind, which names its schema (`content/schemas/<kind>.schema.json`).
    pub kind: &'static str,
    /// The compiled-in text.
    pub compiled: &'static str,
    shape: fn(&str) -> Result<(), String>,
}

impl File {
    pub(crate) fn new(
        path: impl Into<String>,
        kind: &'static str,
        compiled: &'static str,
        shape: fn(&str) -> Result<(), String>,
    ) -> Self {
        Self {
            path: path.into(),
            kind,
            compiled,
            shape,
        }
    }

    /// `[File]` of a compiled-in `content/greyhaven/<dir>/` listing.
    pub(crate) fn dir(
        dir: &str,
        kind: &'static str,
        files: &[(&'static str, &'static str)],
        shape: fn(&str) -> Result<(), String>,
    ) -> Vec<Self> {
        files
            .iter()
            .map(|&(stem, compiled)| Self::new(dir_path(dir, stem), kind, compiled, shape))
            .collect()
    }
}

/// Whether `text` reads as a `T`; an error names the JSON path, line and column.
pub(crate) fn shape<T: serde::de::DeserializeOwned>(text: &str) -> Result<(), String> {
    let mut deserializer = serde_json::Deserializer::from_str(text);
    serde_path_to_error::deserialize::<_, T>(&mut deserializer)
        .map_err(|error| format!("at {}: {}", error.path(), error.inner()))?;
    deserializer.end().map_err(|error| error.to_string())
}

/// Every tuning file, in a fixed order.
#[must_use]
pub fn files() -> Vec<File> {
    let mut files = items::files();
    files.extend(units::files());
    files.extend(economy::files());
    files.extend(spawns::files());
    files.extend(practice_yard::files());
    files.extend(incidents::files());
    files.extend(waystones::files());
    files.extend(finds::files());
    files.extend(region::files());
    files.extend(quests::files());
    files.extend(settlement_model::files());
    files.extend(abilities::files());
    files
}

/// Every error the tuning loaders find in `sources`: first each file's shape (unknown or
/// missing fields, wrong types), then, if every file reads, each loader's own validation and
/// what spans files (names resolve, every creature has loot, …). Empty when the set loads.
#[must_use]
pub fn check(sources: Sources) -> Vec<String> {
    let mut errors: Vec<String> = files()
        .into_iter()
        .filter_map(|file| {
            (file.shape)(sources.text(&file.path, file.compiled))
                .err()
                .map(|error| format!("{}: {error}", file.path))
        })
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
    match (units::load(sources), &catalog) {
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
    record(region::load(sources).map(drop));
    record(abilities::load(sources).map(drop));
    errors
}

/// An edited set split into what the tuning loaders read and what they do not.
#[derive(Debug, Default)]
pub struct Plan {
    /// The tuning files whose text differs from the compiled-in text, by path.
    pub changed: BTreeMap<String, String>,
    /// Edited paths no tuning loader reads (geometry, layout, art, …): they need a rebuild.
    pub ignored: Vec<String>,
}

/// Splits `edited` (text by path under `content/`) into the changed tuning files and the rest.
#[must_use]
pub fn plan(edited: BTreeMap<String, String>) -> Plan {
    let files = files();
    let mut plan = Plan::default();
    for (path, text) in edited {
        match files.iter().find(|file| file.path == path) {
            Some(file) if file.compiled == text => {}
            Some(_) => {
                plan.changed.insert(path, text);
            }
            None => plan.ignored.push(path),
        }
    }
    plan
}

/// Installs `changed` (text by path under `content/`, as [`plan`] splits it) as the running
/// process's tuning files, after [`check`] accepts it. Refused once any loader has read its
/// sources, and a second time: the dev build installs before anything reads content, and a
/// new edit reloads the page.
///
/// # Errors
///
/// Every error [`check`] finds, or why the set comes too late.
#[cfg(feature = "dev-content")]
pub fn install(changed: BTreeMap<String, String>) -> Result<(), String> {
    use std::sync::atomic::Ordering;

    let errors = check(Sources::overriding(&changed));
    if !errors.is_empty() {
        return Err(errors.join("\n"));
    }
    if dev::READ.load(Ordering::SeqCst) {
        return Err("content was already read; reload to apply the edits".to_owned());
    }
    dev::INSTALLED
        .set(changed)
        .map_err(|_| "edited content is already installed".to_owned())
}

#[cfg(feature = "dev-content")]
mod dev {
    use std::collections::BTreeMap;
    use std::sync::OnceLock;
    use std::sync::atomic::AtomicBool;

    /// The installed set.
    pub(super) static INSTALLED: OnceLock<BTreeMap<String, String>> = OnceLock::new();
    /// Whether a loader has read its sources.
    pub(super) static READ: AtomicBool = AtomicBool::new(false);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_compiled_files_check_clean() {
        assert_eq!(check(Sources::COMPILED), Vec::<String>::new());
    }

    #[test]
    fn a_check_names_every_misshapen_file_with_its_path() {
        let mut edited = BTreeMap::new();
        let maren = files()
            .into_iter()
            .find(|file| file.path == "greyhaven/vendors/trader-maren.json")
            .unwrap();
        edited.insert(
            maren.path.clone(),
            maren.compiled.replacen("\"npc\"", "\"npcc\"", 1),
        );
        edited.insert(
            "greyhaven/waystones.json".to_owned(),
            "{\"version\": \"one\"}".to_owned(),
        );
        let errors = check(Sources::overriding(&edited));
        assert_eq!(errors.len(), 2, "{errors:#?}");
        assert!(errors[0].starts_with("greyhaven/vendors/trader-maren.json: at npcc"));
        assert!(errors[1].starts_with("greyhaven/waystones.json: at version"));
    }

    #[test]
    fn a_check_runs_the_loaders_validation_over_the_edited_set() {
        let mut edited = BTreeMap::new();
        let wolf = files()
            .into_iter()
            .find(|file| file.path == "greyhaven/loot/wolf.json")
            .unwrap();
        // A table for a creature the creature files do not hold.
        edited.insert(
            wolf.path.clone(),
            wolf.compiled
                .replacen("\"creature\": \"", "\"creature\": \"Not ", 1),
        );
        let errors = check(Sources::overriding(&edited));
        assert_eq!(errors.len(), 1, "{errors:#?}");
        assert!(errors[0].contains("unknown creature"), "{errors:#?}");
    }

    #[test]
    fn an_ability_edit_is_planned_and_checked() {
        let warden = files()
            .into_iter()
            .find(|file| file.path == "abilities/warden.json")
            .unwrap();
        let mut edited = BTreeMap::new();
        edited.insert(
            warden.path.clone(),
            warden
                .compiled
                .replacen("\"cooldown_ms\": 12000", "\"cooldown_ms\": 9000", 1),
        );
        let plan = plan(edited);
        assert_eq!(
            plan.changed.keys().collect::<Vec<_>>(),
            ["abilities/warden.json"]
        );
        assert_eq!(
            check(Sources::overriding(&plan.changed)),
            Vec::<String>::new()
        );
        let catalog = abilities::load(Sources::overriding(&plan.changed)).unwrap();
        let bash = catalog.by_key("shield-bash").unwrap();
        assert_eq!(bash.cooldown, 540);

        // A cast and a channel at once: the loader's own validation, named by path.
        let mut edited = BTreeMap::new();
        edited.insert(
            warden.path.clone(),
            warden.compiled.replacen(
                "\"cooldown_ms\": 12000",
                "\"cast_ms\": 50, \"channel_ms\": 50",
                1,
            ),
        );
        let errors = check(Sources::overriding(&edited));
        assert_eq!(errors.len(), 1, "{errors:#?}");
        assert!(
            errors[0].starts_with("abilities/warden.json: "),
            "{errors:#?}"
        );
    }

    #[test]
    fn a_quest_edit_is_planned_and_checked_by_name() {
        let chain = files()
            .into_iter()
            .find(|file| file.path == "greyhaven/quests/hildas-cart.json")
            .unwrap();
        let mut edited = BTreeMap::new();
        edited.insert(
            chain.path.clone(),
            chain.compiled.replacen(
                "\"rewards\": {\"experience\": 200, \"copper\": 10}",
                "\"rewards\": {\"experience\": 220, \"copper\": 10}",
                1,
            ),
        );
        let plan = plan(edited);
        assert_eq!(
            plan.changed.keys().collect::<Vec<_>>(),
            ["greyhaven/quests/hildas-cart.json"]
        );
        assert_eq!(
            check(Sources::overriding(&plan.changed)),
            Vec::<String>::new()
        );

        // A giver no NPC is named: the loader's own validation, named by path and quest.
        let mut edited = BTreeMap::new();
        edited.insert(
            chain.path.clone(),
            chain.compiled.replacen(
                "\"giver\": \"Tanner Hilda Brook\"",
                "\"giver\": \"Tanner Hilda Broke\"",
                1,
            ),
        );
        let errors = check(Sources::overriding(&edited));
        assert_eq!(errors.len(), 1, "{errors:#?}");
        assert!(
            errors[0].starts_with("quests/hildas-cart.json: \"Cut Sacks, Red Rags\": "),
            "{errors:#?}"
        );
    }

    #[test]
    fn a_plan_keeps_changed_tuning_files_and_names_the_rest() {
        let mut edited = BTreeMap::new();
        let region = files()
            .into_iter()
            .find(|file| file.path == "greyhaven/region.json")
            .unwrap();
        edited.insert(region.path.clone(), region.compiled.to_owned());
        edited.insert("greyhaven/design.json".to_owned(), "{}".to_owned());
        edited.insert(
            "greyhaven/waystones.json".to_owned(),
            "{\"version\": 2}".to_owned(),
        );
        let plan = plan(edited);
        assert_eq!(
            plan.changed.keys().collect::<Vec<_>>(),
            ["greyhaven/waystones.json"]
        );
        assert_eq!(plan.ignored, ["greyhaven/design.json"]);
    }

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
                "{} is stale: regenerate it with MMORPG_UPDATE_FIXTURES=1 cargo test -p mmorpg-core --lib content::sources",
                path.display()
            );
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
            quests::schemas(),
            settlement_model::schemas(),
            abilities::schemas(),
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
