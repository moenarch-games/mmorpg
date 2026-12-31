//! Checks Greyhaven's tuning files on disk with the zone's own loaders, without building a
//! client (#1591):
//!
//! ```sh
//! cargo run -p mmorpg-greyhaven --example check-content [-- --dir content]
//! ```
//!
//! Reads every tuning file (`mmorpg_greyhaven::sources::files`) from the directory, default
//! the repository's `content/`, and reports every error: a missing file, a file in a tuning
//! directory no loader lists, each file's shape (with its JSON path, line and column), then each
//! loader's own validation and what spans files. Exits non-zero on any error.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use mmorpg_greyhaven::sources::{self as content_sources, Sources};

const USAGE: &str = "usage: check-content [--dir CONTENT_DIR]";

fn main() -> ExitCode {
    let mut dir = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../content"));
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match (arg.as_str(), args.next()) {
            ("--dir", Some(path)) => dir = PathBuf::from(path),
            _ => {
                eprintln!("{USAGE}");
                return ExitCode::from(2);
            }
        }
    }

    let files = content_sources::files();
    let mut errors = Vec::new();
    let mut edited = BTreeMap::new();
    for file in &files {
        match std::fs::read_to_string(dir.join(&file.path)) {
            Ok(text) => {
                edited.insert(file.path.clone(), text);
            }
            Err(error) => errors.push(format!("{}: {error}", file.path)),
        }
    }

    // A directory of tuning files holds nothing else, so a file no loader lists is a mistake:
    // the lists are code, and a new file needs its stem added and a rebuild.
    let listed: BTreeSet<&str> = files.iter().map(|file| file.path.as_str()).collect();
    let directories: BTreeSet<&Path> = files
        .iter()
        .filter_map(|file| Path::new(&file.path).parent())
        // A terrain zone's own directory also holds presentation files no loader reads (its
        // horizon, #2102).
        .filter(|parent| {
            !mmorpg_greyhaven::terrain_zone::TerrainZone::ALL
                .iter()
                .any(|zone| *parent == Path::new(zone.directory()))
        })
        .collect();
    for directory in directories {
        let Ok(entries) = std::fs::read_dir(dir.join(directory)) else {
            continue;
        };
        let mut unlisted: Vec<String> = entries
            .filter_map(|entry| entry.ok().map(|entry| entry.file_name()))
            .map(|name| format!("{}/{}", directory.display(), name.to_string_lossy()))
            .filter(|path| path.ends_with(".json") && !listed.contains(path.as_str()))
            .collect();
        unlisted.sort();
        errors.extend(unlisted.into_iter().map(|path| {
            format!("{path}: no loader lists this file; add its stem to the loader's list")
        }));
    }

    errors.extend(content_sources::check(Sources::overriding(&edited)));
    if errors.is_empty() {
        println!("{} tuning files in {} load", files.len(), dir.display());
        ExitCode::SUCCESS
    } else {
        for error in &errors {
            eprintln!("error: {error}");
        }
        eprintln!("{} error(s) in {}", errors.len(), dir.display());
        ExitCode::FAILURE
    }
}
