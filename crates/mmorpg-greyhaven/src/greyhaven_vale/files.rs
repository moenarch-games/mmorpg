//! Greyhaven's per-file content directories (#1558, #1564): one JSON file per vendor, creature
//! family, loot family or named area, compiled in so WASM and replays see the same content
//! without file I/O. Each loader lists its directory's files with [`content_files!`]; a test
//! checks every list matches its directory.

/// `[(file stem, contents)]` of `content/greyhaven/<dir>/<stem>.json`, compiled in.
macro_rules! content_files {
    ($dir:literal: $($stem:literal),+ $(,)?) => {
        [$((
            $stem,
            include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../content/greyhaven/",
                $dir,
                "/",
                $stem,
                ".json"
            )),
        )),+]
    };
}
pub(super) use content_files;

/// The sorted stems of `files`.
#[cfg(test)]
pub(super) fn stems(files: &[(&str, &str)]) -> Vec<String> {
    let mut stems: Vec<String> = files.iter().map(|(stem, _)| (*stem).into()).collect();
    stems.sort();
    stems
}

/// The sorted stems of the JSON files in `content/greyhaven/<dir>`.
#[cfg(test)]
pub(super) fn listed(dir: &str) -> Vec<String> {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../content/greyhaven/");
    let mut stems: Vec<String> = std::fs::read_dir(format!("{path}{dir}"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
        .map(|path| path.file_stem().unwrap().to_string_lossy().into_owned())
        .collect();
    stems.sort();
    stems
}
