//! The fetched asset-tooling bundles' files as `build.rs` lists them, each bundle's `files()`
//! (#1326). Release builds and the wasm32 frame-time spike embed them in the binary; dev and test
//! builds read a bundle's files from `web/public/` on its first use, so their binaries do not
//! carry them; the browser's WebGPU renderer is handed them by its page, which fetches them from
//! the site (#1382, [`site_paths`], [`provide`]).

/// A bundle's files: each one's bundle path and bytes.
pub type Files = &'static [(&'static str, &'static [u8])];

/// Reads `paths` (bundle path, absolute path) for the rest of the process.
///
/// # Panics
///
/// A file is missing: it was there when the build listed it, so the bundle was removed or
/// refetched since; `scripts/fetch-bundles.sh` and a rebuild restore it.
#[cfg(not(any(mmorpg_embedded_bundles, mmorpg_provided_bundles)))]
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

#[cfg(mmorpg_provided_bundles)]
mod site {
    include!(concat!(env!("OUT_DIR"), "/bundle_urls.rs"));
}

/// Every bundle file the presentation can ask for, as its path under the site's root (the
/// repository's `web/public/`), in order and once each. The page fetches each and hands it to
/// [`provide`] before the first frame; empty when the build carries or reads the files itself.
#[must_use]
pub fn site_paths() -> &'static [&'static str] {
    #[cfg(mmorpg_provided_bundles)]
    {
        site::SITE_PATHS
    }
    #[cfg(not(mmorpg_provided_bundles))]
    {
        &[]
    }
}

/// The files the page handed over, by site path, for the rest of the page's life.
#[cfg(mmorpg_provided_bundles)]
static PROVIDED: std::sync::Mutex<std::collections::BTreeMap<String, &'static [u8]>> =
    std::sync::Mutex::new(std::collections::BTreeMap::new());

/// Hands over the bytes of the site path `path` (one of [`site_paths`]). A path handed over
/// twice keeps its first bytes: a bundle may already have been read from them.
#[cfg(mmorpg_provided_bundles)]
pub fn provide(path: &str, bytes: Vec<u8>) {
    PROVIDED
        .lock()
        .expect("one thread")
        .entry(path.to_owned())
        .or_insert_with(|| Box::leak(bytes.into_boxed_slice()));
}

/// The site paths not handed over yet: empty once the presentation may start.
#[cfg(mmorpg_provided_bundles)]
#[must_use]
pub fn missing() -> Vec<&'static str> {
    let provided = PROVIDED.lock().expect("one thread");
    site_paths()
        .iter()
        .copied()
        .filter(|path| !provided.contains_key(*path))
        .collect()
}

/// The handed-over bytes of `paths` (bundle path, site path).
///
/// # Panics
///
/// A file was not handed over: the page starts the presentation only once [`missing`] is empty.
#[cfg(mmorpg_provided_bundles)]
#[must_use]
pub fn provided(paths: &[(&'static str, &str)]) -> Files {
    let provided = PROVIDED.lock().expect("one thread");
    paths
        .iter()
        .map(|&(name, path)| {
            let bytes = provided
                .get(path)
                .unwrap_or_else(|| panic!("the page did not hand over the bundle file {path}"));
            (name, *bytes)
        })
        .collect::<Vec<_>>()
        .leak()
}
