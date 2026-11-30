//! The fetched asset-tooling bundles' files as `build.rs` lists them, each bundle's `files()`
//! (#1326). Release builds and wasm32 embed them in the binary; dev and test builds read a
//! bundle's files from `web/public/` on its first use, so their binaries do not carry them.

/// A bundle's files: each one's bundle path and bytes.
pub type Files = &'static [(&'static str, &'static [u8])];

/// Reads `paths` (bundle path, absolute path) for the rest of the process.
///
/// # Panics
///
/// A file is missing: it was there when the build listed it, so the bundle was removed or
/// refetched since; `scripts/fetch-bundles.sh` and a rebuild restore it.
#[cfg(not(mmorpg_embedded_bundles))]
#[must_use]
pub fn read(paths: &[(&'static str, &str)]) -> Files {
    paths
        .iter()
        .map(|&(name, path)| {
            let bytes = std::fs::read(path).unwrap_or_else(|error| {
                panic!("bundle file {path} is missing ({error}); run scripts/fetch-bundles.sh")
            });
            (name, &*Box::leak(bytes.into_boxed_slice()))
        })
        .collect::<Vec<_>>()
        .leak()
}
