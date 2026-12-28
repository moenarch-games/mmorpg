//! Greyhaven's per-file content directories (#1558, #1564): one JSON file per vendor, creature
//! family, loot family or named area, compiled in so WASM and replays see the same content
//! without file I/O. Each loader lists its directory's files with [`content_files!`]; a test
//! of `sources` checks that no file of theirs is left out.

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

/// `files` with `stem`'s replaced, for loader tests.
#[cfg(test)]
pub(super) fn with(
    files: &[(&'static str, &'static str)],
    stem: &str,
    source: &'static str,
) -> Vec<(&'static str, &'static str)> {
    files
        .iter()
        .map(|&(name, text)| (name, if name == stem { source } else { text }))
        .collect()
}
