//! The native client's persistent pipeline cache (#1837, render-engine#391): on Vulkan the
//! renderer creates every pipeline through a `wgpu::PipelineCache` whose bytes this client keeps
//! in its cache directory, one file per adapter, driver and wgpu version
//! (`wgpu::util::pipeline_cache_key`), so a second launch compiles its pipelines from the cache.
//! Other backends run without one. A missing, truncated or foreign file starts an empty cache:
//! wgpu checks the header and falls back.

use std::path::{Path, PathBuf};

/// Where an adapter's pipeline cache is kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PipelineCacheFile {
    path: PathBuf,
}

/// The directory the client caches pipelines in: `$MMORPG_PIPELINE_CACHE_DIR`, otherwise the
/// platform cache directory (`$XDG_CACHE_HOME` or `~/.cache` on Linux, `~/Library/Caches` on
/// macOS, `%LOCALAPPDATA%` on Windows) plus `mmorpg/pipelines`.
fn cache_dir() -> Option<PathBuf> {
    let var = |name| {
        std::env::var_os(name)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
    };
    if let Some(dir) = var("MMORPG_PIPELINE_CACHE_DIR") {
        return Some(dir);
    }
    let base = if cfg!(windows) {
        var("LOCALAPPDATA")
    } else if cfg!(target_os = "macos") {
        var("HOME").map(|home| home.join("Library/Caches"))
    } else {
        var("XDG_CACHE_HOME").or_else(|| var("HOME").map(|home| home.join(".cache")))
    };
    base.map(|base| base.join("mmorpg").join("pipelines"))
}

impl PipelineCacheFile {
    /// The cache file of the adapter `info` describes; None off Vulkan (no key), without a cache
    /// directory, or with `MMORPG_PIPELINE_CACHE=off`.
    #[must_use]
    pub fn for_adapter(info: &wgpu::AdapterInfo) -> Option<Self> {
        if std::env::var("MMORPG_PIPELINE_CACHE").is_ok_and(|value| value == "off") {
            return None;
        }
        Some(Self {
            path: cache_dir()?.join(wgpu::util::pipeline_cache_key(info)?),
        })
    }

    /// The file's path.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The bytes stored last time, None when there are none.
    #[must_use]
    pub fn read(&self) -> Option<Vec<u8>> {
        std::fs::read(&self.path).ok()
    }

    /// Stores `cache`'s data: to a temporary file beside it, renamed over the old one, so a
    /// reader never sees half a cache. Nothing is written for a cache without data.
    ///
    /// # Errors
    ///
    /// When the directory or the file cannot be written.
    pub fn write(&self, cache: &wgpu::PipelineCache) -> std::io::Result<()> {
        let Some(data) = cache.get_data() else {
            return Ok(());
        };
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let temporary = self.path.with_extension("tmp");
        std::fs::write(&temporary, data)?;
        std::fs::rename(&temporary, &self.path)
    }
}

/// The pipeline cache of `device` from `file`'s bytes (empty without them); None where the
/// device has no `Features::PIPELINE_CACHE`.
#[allow(unsafe_code)]
pub(crate) fn create(
    device: &wgpu::Device,
    file: &PipelineCacheFile,
) -> Option<wgpu::PipelineCache> {
    let bytes = file.read();
    // SAFETY: the bytes are ones this client stored from `PipelineCache::get_data` into its own
    // cache directory (`PipelineCacheFile::write`); render-engine creates the cache with
    // `fallback: true`, so wgpu replaces a truncated, foreign or outdated file with an empty one.
    unsafe { render_engine::renderer::create_pipeline_cache(device, bytes.as_deref()) }
}
