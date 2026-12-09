//! The native client's load graph (#1810, ADR 0024): the shared plan and tracker
//! (`mmorpg_presentation::load_graph`) fed by the native loaders, from any thread. Reporting
//! records only: nothing loads earlier or later for it. On `wasm32` (the browser's WebGPU world)
//! every call does nothing; the page reports its own loads.

#[cfg(not(target_arch = "wasm32"))]
pub use native::*;

/// Recording on `wasm32` is the page's: these do nothing.
#[cfg(target_arch = "wasm32")]
mod page {
    use mmorpg_presentation::load_graph::NodeState;

    pub fn report(_id: &str, _state: NodeState, _bytes: u64) {}
    pub fn span<T>(_id: &str, work: impl FnOnce() -> T) -> T {
        work()
    }
    pub fn file_read(
        _path: &'static str,
        _bytes: usize,
        _closures: &'static [(&'static str, &'static [&'static str])],
    ) {
    }
}
#[cfg(target_arch = "wasm32")]
pub use page::*;

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::collections::BTreeSet;
    use std::sync::{Mutex, OnceLock};
    use std::time::Instant;

    use mmorpg_presentation::load_graph::{
        Client, Closures, LoadTracker, NodeState, Phase, Summary, ZoneArt,
    };

    struct Graph {
        art: Option<ZoneArt>,
        spawn: Option<u32>,
        closures: Closures,
        /// The closures registered, by the address of their table.
        registered: BTreeSet<usize>,
        /// The bundle files read once already.
        read: BTreeSet<&'static str>,
        tracker: LoadTracker,
    }

    impl Graph {
        fn replan(&mut self) {
            let empty = ZoneArt::default();
            let plan = self.art.as_ref().unwrap_or(&empty).plan(
                Client::Native,
                &[],
                self.spawn,
                self.closures.clone(),
            );
            self.tracker.replan(plan);
        }
    }

    static GRAPH: Mutex<Option<Graph>> = Mutex::new(None);

    /// When the process started, the graph's zero.
    fn start() -> Instant {
        static START: OnceLock<Instant> = OnceLock::new();
        *START.get_or_init(Instant::now)
    }

    fn now_ms() -> f64 {
        start().elapsed().as_secs_f64() * 1_000.
    }

    fn with<T>(run: impl FnOnce(&mut Graph) -> T) -> T {
        let mut graph = GRAPH.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let graph = graph.get_or_insert_with(|| {
            let _ = start();
            let mut graph = Graph {
                art: None,
                spawn: None,
                closures: Closures::new(),
                registered: BTreeSet::new(),
                read: BTreeSet::new(),
                tracker: LoadTracker::new(Client::Native.name(), Default::default()),
            };
            graph.replan();
            graph
        });
        run(graph)
    }

    /// Node `id` reached `state` now, with `bytes` more read for it.
    pub fn report(id: &str, state: NodeState, bytes: u64) {
        let at = now_ms();
        with(|graph| graph.tracker.report(id, state, at, bytes));
    }

    /// Runs `work` as node `id`: fetching before, warmed after.
    pub fn span<T>(id: &str, work: impl FnOnce() -> T) -> T {
        report(id, NodeState::Fetching, 0);
        let value = work();
        report(id, NodeState::Warmed, 0);
        value
    }

    /// The bundle file `path` was read, `bytes` long; the first read of each is recorded. Its
    /// bundle's per-entry `closures` (`bundled::Art::closures`: each entry's glTF with the
    /// bundle files decoding it reads) join the plan the first time one of its files is read.
    pub fn file_read(
        path: &'static str,
        bytes: usize,
        closures: &'static [(&'static str, &'static [&'static str])],
    ) {
        let at = now_ms();
        with(|graph| {
            if !graph.read.insert(path) {
                return;
            }
            if !closures.is_empty() && graph.registered.insert(closures.as_ptr() as usize) {
                for (entry, files) in closures {
                    let stem = entry.rsplit('/').next().unwrap_or(entry);
                    let stem = stem.strip_suffix(".gltf").unwrap_or(stem);
                    graph.closures.insert(
                        stem.to_owned(),
                        files.iter().map(|file| (*file).to_owned()).collect(),
                    );
                }
                graph.replan();
            }
            graph.tracker.report(
                &format!("file:{path}"),
                NodeState::Decoded,
                at,
                u64::try_from(bytes).unwrap_or(u64::MAX),
            );
        });
    }

    /// Plans the zone's areas over its built `scenery`, with the viewer spawning in `spawn`.
    pub fn attach_zone(scenery: &mmorpg_scenery::Scenery, spawn: Option<u32>) {
        let art = ZoneArt::greyhaven(scenery);
        with(|graph| {
            graph.art = Some(art);
            graph.spawn = spawn;
            graph.replan();
        });
    }

    /// Enters `phase` now.
    pub fn phase(phase: Phase) {
        let at = now_ms();
        with(|graph| {
            if graph.tracker.phase() != phase {
                graph.tracker.set_phase(phase, at);
            }
        });
    }

    /// The first world frame was drawn now.
    pub fn first_world_frame() {
        let at = now_ms();
        with(|graph| graph.tracker.first_world_frame(at));
    }

    /// The overlay's summary.
    #[must_use]
    pub fn summary() -> Summary {
        with(|graph| graph.tracker.summary())
    }

    /// Writes the JSON export to `path` (`MMORPG_LOAD_REPORT`, Shift+F2).
    ///
    /// # Errors
    ///
    /// When the file cannot be written.
    pub fn export(path: &std::path::Path) -> std::io::Result<()> {
        let report = with(|graph| graph.tracker.report_json());
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, serde_json::to_vec_pretty(&report)?)
    }

    /// Where Shift+F2 writes the export: `MMORPG_LOAD_REPORT`, else `load-graph.json` in the
    /// working directory.
    #[must_use]
    pub fn export_path() -> std::path::PathBuf {
        std::env::var_os("MMORPG_LOAD_REPORT")
            .map_or_else(|| "load-graph.json".into(), std::path::PathBuf::from)
    }
}
