//! Loader-test help over the per-file content directories ([`mmorpg_core::content_files!`]).

/// `files` with `stem`'s replaced, for loader tests.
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
