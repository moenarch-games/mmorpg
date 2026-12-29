//! Where the tuning loaders read their files (#1591).
//!
//! Every tuning file is compiled in with `include_str!`, so WASM, network hosts and replays see
//! the same content without file I/O. The loaders read that text through [`Sources`]:
//! [`Sources::COMPILED`] is the compiled-in text, and [`Sources::overriding`] lays a map of
//! edited files over it, keyed by their path under `content/`
//! (`greyhaven/vendors/trader-maren.json`).
//!
//! Core owns the files of the rules it reads itself ([`files`]: the class and creature
//! abilities, the combat tuning, the movement feel, the combat feel and the fight tables) and
//! their [`check`]; a game adds its own files and checks over them (Greyhaven's in
//! `mmorpg-greyhaven`, #1633), and its check is the one the `check-content` example and the
//! browser's dev reload run. Only the non-default `dev-content` feature can [`install`] a set
//! for the running process: the dev build of the browser's local host, before anything reads
//! content. Without it the loaders read the compiled text and nothing else.

use std::collections::BTreeMap;

use serde::Deserialize;

use super::{combat_feel, combat_tuning, feel, fight};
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
    #[must_use]
    pub fn text(self, path: &str, compiled: &'static str) -> &'a str {
        match self.overrides {
            Some(overrides) => overrides.get(path).map_or(compiled, String::as_str),
            None => compiled,
        }
    }

    /// `[(stem, text)]` of the compiled-in files of `content/<dir>/`.
    #[must_use]
    pub fn dir(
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

/// `<dir>/<stem>.json`.
fn dir_path(dir: &str, stem: &str) -> String {
    format!("{dir}/{stem}.json")
}

/// Declares `$path`, a file's path under `content/`, and `$text`, its text compiled in.
#[macro_export]
macro_rules! content_file {
    ($path:ident, $text:ident = $file:literal) => {
        const $path: &str = $file;
        const $text: &str = include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../content/",
            $file
        ));
    };
}

/// `[(file stem, contents)]` of `content/<dir>/<stem>.json`, compiled in.
#[macro_export]
macro_rules! content_files {
    ($dir:literal: $($stem:literal),+ $(,)?) => {
        [$((
            $stem,
            include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../content/",
                $dir,
                "/",
                $stem,
                ".json"
            )),
        )),+]
    };
}

/// The sources the running process's loaders read: the compiled-in files, or with the
/// `dev-content` feature the set [`install`] accepted.
#[cfg(not(feature = "dev-content"))]
#[must_use]
pub const fn active() -> Sources<'static> {
    Sources::COMPILED
}

/// The sources the running process's loaders read: the compiled-in files, or with the
/// `dev-content` feature the set [`install`] accepted.
#[cfg(feature = "dev-content")]
#[must_use]
pub fn active() -> Sources<'static> {
    dev::READ.store(true, std::sync::atomic::Ordering::SeqCst);
    Sources {
        overrides: dev::INSTALLED.get(),
    }
}

/// A free-form design note: a string or a list of lines, which loading ignores.
#[derive(Debug, Default)]
pub struct Note;

impl<'de> Deserialize<'de> for Note {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        serde::de::IgnoredAny::deserialize(deserializer).map(|_| Self)
    }
}

#[cfg(feature = "schemas")]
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
    /// A file at `path` of `kind`, whose text must read as `shape` checks.
    pub fn new(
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

    /// `[File]` of a compiled-in `content/<dir>/` listing.
    #[must_use]
    pub fn dir(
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

    /// Whether this file's text in `sources` reads as its shape; an error names the file.
    ///
    /// # Errors
    ///
    /// The file's path and its shape error.
    pub fn check_shape(&self, sources: Sources) -> Result<(), String> {
        (self.shape)(sources.text(&self.path, self.compiled))
            .map_err(|error| format!("{}: {error}", self.path))
    }
}

/// Whether `text` reads as a `T`; an error names the JSON path, line and column.
///
/// # Errors
///
/// Where and why `text` does not read as a `T`.
pub fn shape<T: serde::de::DeserializeOwned>(text: &str) -> Result<(), String> {
    let mut deserializer = serde_json::Deserializer::from_str(text);
    serde_path_to_error::deserialize::<_, T>(&mut deserializer)
        .map_err(|error| format!("at {}: {}", error.path(), error.inner()))?;
    deserializer.end().map_err(|error| error.to_string())
}

/// Refuses a file's format version other than 1.
///
/// # Errors
///
/// The unknown version.
pub fn version(version: u32) -> Result<(), String> {
    if version == 1 {
        Ok(())
    } else {
        Err(format!("unknown version {version}"))
    }
}

/// Core's own tuning files, in a fixed order: the abilities, the combat tuning, the movement
/// feel, the combat feel and the fight tables.
#[must_use]
pub fn files() -> Vec<File> {
    let mut files = abilities::files();
    files.extend(combat_tuning::files());
    files.extend(feel::files());
    files.extend(combat_feel::files());
    files.extend(fight::files());
    files
}

/// Every error core's loaders find in `sources`, after every file's shape reads. Empty when
/// core's files load.
#[must_use]
pub fn check(sources: Sources) -> Vec<String> {
    let mut errors = Vec::new();
    let mut record = |result: Result<(), String>| {
        if let Err(error) = result {
            errors.push(error);
        }
    };
    // The fight tables name catalog abilities: they are checked once the catalogue loads.
    let abilities = abilities::load(sources).map(drop);
    let catalogue_loads = abilities.is_ok();
    record(abilities);
    record(combat_tuning::load(sources).map(drop));
    record(feel::load(sources).map(drop));
    record(combat_feel::load(sources).map(drop));
    if catalogue_loads {
        record(fight::load(sources).map(drop));
    }
    errors
}

/// The schemas of core's files by kind, in [`files`] order.
#[cfg(feature = "schemas")]
#[must_use]
pub fn schemas() -> Vec<(&'static str, schemars::Schema)> {
    [
        abilities::schemas(),
        combat_tuning::schemas(),
        feel::schemas(),
        combat_feel::schemas(),
        fight::schemas(),
    ]
    .concat()
}

/// An edited set split into what the tuning loaders read and what they do not.
#[derive(Debug, Default)]
pub struct Plan {
    /// The tuning files whose text differs from the compiled-in text, by path.
    pub changed: BTreeMap<String, String>,
    /// Edited paths no tuning loader reads (geometry, layout, art, …): they need a rebuild.
    pub ignored: Vec<String>,
}

/// Splits `edited` (text by path under `content/`) into the changed ones of `files` and the
/// rest.
#[must_use]
pub fn plan(files: &[File], edited: BTreeMap<String, String>) -> Plan {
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
/// process's tuning files. The game checks the set first (Greyhaven's `sources::install`).
/// Refused once any loader has read its sources, and a second time: the dev build installs
/// before anything reads content, and a new edit reloads the page.
///
/// # Errors
///
/// Why the set comes too late.
#[cfg(feature = "dev-content")]
pub fn install(changed: BTreeMap<String, String>) -> Result<(), String> {
    use std::sync::atomic::Ordering;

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
