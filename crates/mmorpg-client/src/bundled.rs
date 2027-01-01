//! The fetched asset-tooling bundles' files as `build.rs` lists them, each bundle's `files()`
//! (#1326). Release builds embed them in the binary; dev and test
//! builds read a bundle's files from `web/public/` on its first use, so their binaries do not
//! carry them; the browser's WebGPU renderer is handed them by its page, which fetches them from
//! the site (#1382, [`essential`], `provide`).
//!
//! Pages fetch a figure, building part, ground layer or kit level only once presentation
//! requests its bundle closure. Missing files leave its slot empty and the page asks again
//! after arrival. Native builds have the same slots with all their files already available.

use std::cell::Cell;

/// A bundle's files as a build embeds or reads them: each one's bundle path and bytes.
pub type Held = &'static [(&'static str, &'static [u8])];

/// Whether a page must hold a bundle's files before a world starts, and for an optional bundle
/// which files each piece of its art reads. `build.rs` writes one per bundle.
pub struct Art {
    /// A page fetches the bundle's files only when the presentation asks.
    pub optional: bool,
    /// Each entry's glTF path with the bundle paths decoding it reads: the glTF, its buffers
    /// and its textures.
    pub closures: &'static [(&'static str, &'static [&'static str])],
    /// The bundle paths code reads without asking per entry, once [`Files::base_ready`]
    /// answered yes: a figure's descriptors and shared animation clips.
    pub base: &'static [&'static str],
    /// The bundle's directory under the site's root (`web/public/`): a bundle path's site path
    /// is `<site>/<path>`, which the load graph names files by (#1810).
    pub site: &'static str,
}

impl Art {
    /// A shared bundle which every entry requires in full.
    pub const ESSENTIAL: Self = Self {
        optional: false,
        closures: &[],
        base: &[],
        site: "",
    };
}

/// A bundle's files, looked up by bundle path.
#[derive(Clone, Copy)]
pub struct Files {
    inner: Inner,
    art: &'static Art,
}

#[derive(Clone, Copy)]
enum Inner {
    /// Embedded in the binary, or read from `web/public/` on the bundle's first use.
    Held(Held),
    /// Handed over by the page: each file's bundle path and site path, sorted by bundle path.
    #[cfg(mmorpg_provided_bundles)]
    Site(&'static [(&'static str, &'static str)]),
}

impl Files {
    /// Files the build holds.
    #[must_use]
    pub const fn held(files: Held, art: &'static Art) -> Self {
        Self {
            inner: Inner::Held(files),
            art,
        }
    }

    /// Files the page hands over, by (bundle path, site path), sorted by bundle path.
    #[cfg(mmorpg_provided_bundles)]
    #[must_use]
    pub const fn site(paths: &'static [(&'static str, &'static str)], art: &'static Art) -> Self {
        Self {
            inner: Inner::Site(paths),
            art,
        }
    }

    /// The bytes of the bundle file `path`; None when the bundle lists no such file.
    ///
    /// # Panics
    ///
    /// The page did not hand the file over: a caller reads optional art only once
    /// [`ready`](Self::ready) or [`base_ready`](Self::base_ready) answered yes for it.
    #[must_use]
    pub fn get(self, path: &str) -> Option<&'static [u8]> {
        match self.inner {
            Inner::Held(files) => {
                let (name, bytes) = files.iter().find(|(name, _)| *name == path)?;
                #[cfg(not(mmorpg_provided_bundles))]
                assert!(
                    !self.art.optional || withheld::at_hand(bytes, false),
                    "the bundle file {path} was read before it was asked for"
                );
                // The load graph (#1810): each file's first read, with its bundle's closures.
                crate::load_graph::file_read(name, bytes.len(), self.art);
                Some(bytes)
            }
            #[cfg(mmorpg_provided_bundles)]
            Inner::Site(paths) => {
                let index = paths.binary_search_by(|(name, _)| (*name).cmp(path)).ok()?;
                Some(site::read(paths[index].1))
            }
        }
    }

    /// The mip levels the page decoded from the image `path` (`provide_texture`), once; None for
    /// one the caller decodes itself.
    #[must_use]
    pub(crate) fn take_decoded(self, path: &str) -> Option<Vec<u8>> {
        match self.inner {
            Inner::Held(_) => {
                #[cfg(not(mmorpg_provided_bundles))]
                let _ = path;
                None
            }
            #[cfg(mmorpg_provided_bundles)]
            Inner::Site(paths) => {
                let index = paths.binary_search_by(|(name, _)| (*name).cmp(path)).ok()?;
                site::with(|state| state.decoded.remove(paths[index].1))
            }
        }
    }

    /// The site paths of the bundle's KTX2 images.
    #[cfg(mmorpg_provided_bundles)]
    pub(crate) fn site_textures(self) -> Vec<&'static str> {
        let Inner::Site(paths) = self.inner else {
            return Vec::new();
        };
        (paths.iter().map(|(_, site)| *site))
            .filter(|site| site.ends_with(".ktx2"))
            .collect()
    }

    /// Whether the bundle lists the file `path`.
    #[must_use]
    pub fn contains(self, path: &str) -> bool {
        match self.inner {
            Inner::Held(files) => files.iter().any(|(name, _)| *name == path),
            #[cfg(mmorpg_provided_bundles)]
            Inner::Site(paths) => paths.iter().any(|(name, _)| *name == path),
        }
    }

    /// Every file of the bundle with its bytes.
    ///
    /// # Panics
    ///
    /// The page did not hand one of them over ([`get`](Self::get)).
    pub fn iter(self) -> impl Iterator<Item = (&'static str, &'static [u8])> {
        let names: Vec<&'static str> = match self.inner {
            Inner::Held(files) => files.iter().map(|(name, _)| *name).collect(),
            #[cfg(mmorpg_provided_bundles)]
            Inner::Site(paths) => paths.iter().map(|(name, _)| *name).collect(),
        };
        names
            .into_iter()
            .map(move |name| (name, self.get(name).expect("a listed file")))
    }

    /// Whether the entry whose glTF is `entry` can be decoded now: every file it reads is at
    /// hand. Always for an essential bundle and for a build that holds its files. Otherwise no
    /// while one is still to come: the page is asked for those (`wanted`) and the enclosing
    /// [`attempt`] is marked as having missed art, so the caller draws nothing of it and caches
    /// nothing.
    #[must_use]
    pub fn ready(self, entry: &str) -> bool {
        if !self.art.optional || holds_all() {
            return true;
        }
        match self
            .art
            .closures
            .iter()
            .find(|(candidate, _)| *candidate == entry)
        {
            Some((_, closure)) => self.at_hand(closure, true),
            None => self.at_hand(&[entry], true),
        }
    }

    /// Whether the one file `path` is at hand, asking and marking as [`ready`](Self::ready) does
    /// but for that file alone, never its entry's closure: a level's glTF read for its metadata
    /// (a tree's crown, #1791) without its buffers and textures.
    #[must_use]
    pub fn file_ready(self, path: &str) -> bool {
        !self.art.optional || holds_all() || self.at_hand(&[path], true)
    }

    /// Whether the bundle's [`Art::base`] is at hand, asking and marking as
    /// [`ready`](Self::ready) does.
    #[must_use]
    pub fn base_ready(self) -> bool {
        !self.art.optional || holds_all() || self.at_hand(self.art.base, true)
    }

    /// Whether this level has already been requested and received, without starting a fetch.
    /// Motion metadata for a far placement only needs its clips once its own mesh arrived.
    pub(crate) fn available(self, entry: &str) -> bool {
        !self.art.optional
            || holds_all()
            || self
                .art
                .closures
                .iter()
                .find(|(path, _)| *path == entry)
                .is_some_and(|(_, paths)| self.at_hand(paths, false))
    }

    fn at_hand(self, paths: &[&str], ask: bool) -> bool {
        let mut all = true;
        match self.inner {
            Inner::Held(files) => {
                #[cfg(not(mmorpg_provided_bundles))]
                for path in paths {
                    if let Some((_, bytes)) = files.iter().find(|(name, _)| name == path) {
                        all &= withheld::at_hand(bytes, ask);
                    }
                }
                #[cfg(mmorpg_provided_bundles)]
                let _ = (files, paths, ask);
            }
            #[cfg(mmorpg_provided_bundles)]
            Inner::Site(listed) => {
                for path in paths {
                    if let Ok(index) = listed.binary_search_by(|(name, _)| (*name).cmp(path)) {
                        all &= if ask {
                            site::ask(listed[index].1)
                        } else {
                            site::with(|state| state.provided.contains_key(listed[index].1))
                        };
                    }
                }
            }
        }
        if !all && ask {
            missed();
        }
        all
    }
}

thread_local! {
    /// Art was asked for and was not at hand since the innermost [`attempt`] began.
    static MISSED: Cell<bool> = const { Cell::new(false) };
}

/// Marks the enclosing [`attempt`] as having missed art: what it built is not the art.
pub fn missed() {
    MISSED.set(true);
}

/// Runs `build` and says whether all the art it asked for was at hand
/// ([`Files::ready`]). When it was not, what `build` returned is made of nothing: the caller
/// neither keeps nor draws it, and an enclosing attempt has missed art too.
pub fn attempt<T>(build: impl FnOnce() -> T) -> (T, bool) {
    let outer = MISSED.replace(false);
    let value = build();
    let missed = MISSED.get();
    MISSED.set(outer || missed);
    (value, !missed)
}

/// What `build` made, or None when art it asked for was not at hand, as [`whole`] has it, but
/// without marking the enclosing [`attempt`]: art drawn finer meanwhile, an item's coarser level
/// of detail (#1699), never holds its holder back.
pub fn aside<T>(build: impl FnOnce() -> T) -> Option<T> {
    let outer = MISSED.replace(false);
    let value = build();
    let missed = MISSED.replace(outer);
    (!missed).then_some(value)
}

/// What `build` made, or None when art it asked for was not at hand ([`attempt`]): the form a
/// cache fills its slots through, so it never keeps art made of nothing.
pub fn whole<T>(build: impl FnOnce() -> T) -> Option<T> {
    let (value, complete) = attempt(build);
    complete.then_some(value)
}

/// How long a page's frame goes on with one more large piece of unit art.
#[cfg(mmorpg_provided_bundles)]
const PIECE_SLICE: std::time::Duration = std::time::Duration::from_millis(8);

#[cfg(mmorpg_provided_bundles)]
thread_local! {
    /// When this frame began its first large piece of unit art ([`put_off`]).
    static PIECES_BEGAN: Cell<Option<web_time::Instant>> = const { Cell::new(None) };
}

/// A page's next frame: its first large piece of unit art is not put off.
#[cfg(mmorpg_provided_bundles)]
pub fn next_frame() {
    PIECES_BEGAN.set(None);
}

/// Whether the next large piece of unit art waits for a later frame, since this one already
/// spent its slice on others (#1919). The enclosing [`attempt`] has then missed art, and is worth
/// trying again at once ([`arrivals`]). Never in a build that holds its files.
#[must_use]
pub fn put_off() -> bool {
    #[cfg(mmorpg_provided_bundles)]
    {
        let Some(began) = PIECES_BEGAN.get() else {
            PIECES_BEGAN.set(Some(web_time::Instant::now()));
            return false;
        };
        let late = began.elapsed() >= PIECE_SLICE;
        if late {
            missed();
            site::with(|state| state.put_off += 1);
        }
        late
    }
    #[cfg(not(mmorpg_provided_bundles))]
    {
        false
    }
}

/// Whether every bundle file is at hand without asking: a build that holds its files. A page
/// (and a thread acting as one) receives its optional art piece by piece instead, so it decodes
/// none of it ahead.
#[must_use]
pub fn holds_all() -> bool {
    #[cfg(mmorpg_provided_bundles)]
    {
        false
    }
    #[cfg(not(mmorpg_provided_bundles))]
    {
        !withheld::on()
    }
}

/// How many files were handed over so far, and how many asked ones the page gave back to be
/// asked for again, and how many pieces were put off ([`put_off`]): art that missed one is worth
/// trying again only once this moved.
#[must_use]
pub fn arrivals() -> usize {
    #[cfg(mmorpg_provided_bundles)]
    {
        site::with(|state| state.provided.len() + state.given_back + state.put_off)
    }
    #[cfg(not(mmorpg_provided_bundles))]
    {
        withheld::handed()
    }
}

/// How many asked files the page gave back as unavailable so far (`unavailable`); none in a
/// build that holds its files.
#[must_use]
pub fn given_back() -> usize {
    #[cfg(mmorpg_provided_bundles)]
    {
        site::with(|state| state.given_back)
    }
    #[cfg(not(mmorpg_provided_bundles))]
    {
        0
    }
}

/// An encoded image's content as a key: models name their images by view, not by file.
#[must_use]
pub(crate) fn image_key(bytes: &[u8]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    bytes.hash(&mut hasher);
    hasher.finish()
}

/// The mip levels the page's worker filtered from the image [`image_key`] names, once; None for
/// one the caller decodes itself.
pub(crate) fn take_unit_mips(key: u64) -> Option<Vec<u8>> {
    #[cfg(mmorpg_provided_bundles)]
    {
        site::with(|state| state.unit_decoded.remove(&key))
    }
    #[cfg(not(mmorpg_provided_bundles))]
    {
        let _ = key;
        None
    }
}

/// Where a decoder finds a bundle's files: a bundle's [`Files`], or files received another way
/// (a host's shared detail).
pub trait Lookup<'a> {
    /// The bytes of the bundle file `path`, None when there is none.
    fn file(&self, path: &str) -> Option<&'a [u8]>;
}

impl Lookup<'static> for Files {
    fn file(&self, path: &str) -> Option<&'static [u8]> {
        self.get(path)
    }
}

impl<'a> Lookup<'a> for &[(&str, &'a [u8])] {
    fn file(&self, path: &str) -> Option<&'a [u8]> {
        self.iter()
            .find(|(name, _)| *name == path)
            .map(|(_, bytes)| *bytes)
    }
}

/// Reads `paths` (bundle path, absolute path) for the rest of the process.
///
/// # Panics
///
/// A file is missing: it was there when the build listed it, so the bundle was removed or
/// refetched since; `scripts/fetch-kits.sh` and a rebuild restore it.
#[cfg(not(any(mmorpg_embedded_bundles, mmorpg_provided_bundles)))]
#[must_use]
pub fn read(paths: &[(&'static str, &str)]) -> Held {
    paths
        .iter()
        .map(|&(name, path)| {
            let bytes = std::fs::read(path).unwrap_or_else(|error| {
                panic!("bundle file {path} is missing ({error}); run scripts/fetch-kits.sh")
            });
            (name, &*Box::leak(bytes.into_boxed_slice()))
        })
        .collect::<Vec<_>>()
        .leak()
}

/// A thread of a build that holds its files acting as a page that was handed none of the
/// optional ones (#1470): what a test proves the presentation's waiting and asking with.
#[cfg(not(mmorpg_provided_bundles))]
mod withheld {
    use std::cell::RefCell;
    use std::collections::BTreeSet;

    #[derive(Default)]
    pub(super) struct Withheld {
        /// The optional files handed over, by the address of their bytes.
        handed: BTreeSet<usize>,
        /// The files asked for and not handed over yet.
        asked: BTreeSet<usize>,
    }

    thread_local! {
        pub(super) static WITHHELD: RefCell<Option<Withheld>> = const { RefCell::new(None) };
    }

    /// Whether the optional file `bytes` is at hand on this thread; `ask` asks for it when not.
    pub(super) fn at_hand(bytes: &[u8], ask: bool) -> bool {
        WITHHELD.with_borrow_mut(|withheld| {
            let Some(withheld) = withheld else {
                return true;
            };
            let address = bytes.as_ptr() as usize;
            if withheld.handed.contains(&address) {
                return true;
            }
            if ask {
                withheld.asked.insert(address);
            }
            false
        })
    }

    pub(super) fn start(on: bool) {
        WITHHELD.set(on.then(Withheld::default));
    }

    /// Whether this thread acts as a page.
    pub(super) fn on() -> bool {
        WITHHELD.with_borrow(Option::is_some)
    }

    /// How many files this thread was handed.
    pub(super) fn handed() -> usize {
        WITHHELD.with_borrow(|withheld| withheld.as_ref().map_or(0, |held| held.handed.len()))
    }

    pub(super) fn hand_over() -> usize {
        WITHHELD.with_borrow_mut(|withheld| {
            let Some(withheld) = withheld else {
                return 0;
            };
            let asked = std::mem::take(&mut withheld.asked);
            let count = asked.len();
            withheld.handed.extend(asked);
            count
        })
    }
}

/// Makes this thread act as a page that holds none of the optional bundles' files (`true`), or
/// as the build it is again (`false`). A test hook: reading a withheld file panics, as on the
/// page.
#[cfg(not(mmorpg_provided_bundles))]
#[doc(hidden)]
pub fn withhold(on: bool) {
    withheld::start(on);
}

/// Hands this thread every withheld file asked for so far, as the page's fetches would;
/// returns how many. A test hook.
#[cfg(not(mmorpg_provided_bundles))]
#[doc(hidden)]
pub fn hand_over_asked() -> usize {
    withheld::hand_over()
}

/// The files a page hands over (#1382), and which of them the presentation asked for (#1470).
#[cfg(mmorpg_provided_bundles)]
mod site {
    use std::collections::{BTreeMap, BTreeSet};
    use std::sync::Mutex;

    include!(concat!(env!("OUT_DIR"), "/bundle_urls.rs"));

    #[derive(Default)]
    pub(super) struct Site {
        /// The files handed over, by site path, for the rest of the page's life.
        pub provided: BTreeMap<&'static str, &'static [u8]>,
        /// Textures the page decoded beside their files, each until its first reader takes it.
        pub decoded: BTreeMap<&'static str, Vec<u8>>,
        /// The same of the images figures and buildings sample, by [`super::image_key`].
        pub unit_decoded: BTreeMap<u64, Vec<u8>>,
        /// Asked for while absent and not yet reported to the page, in the order asked.
        pub wanted: Vec<&'static str>,
        /// Every absent path asked for and reported or about to be: each is reported once.
        pub asked: BTreeSet<&'static str>,
        /// Every path read, for the page's report of what an entry needed.
        pub read: BTreeSet<&'static str>,
        /// How many asked paths the page gave back, to be asked for again.
        pub given_back: usize,
        /// How many pieces of unit art were left to a later frame.
        pub put_off: usize,
    }

    static SITE: Mutex<Option<Site>> = Mutex::new(None);

    pub(super) fn with<T>(run: impl FnOnce(&mut Site) -> T) -> T {
        run(SITE
            .lock()
            .expect("one thread")
            .get_or_insert_with(Site::default))
    }

    /// The listed path equal to `path`, with the program's lifetime.
    pub(super) fn listed(path: &str) -> Option<&'static str> {
        SITE_PATHS
            .binary_search(&path)
            .ok()
            .map(|index| SITE_PATHS[index])
    }

    /// The bytes of `site`.
    pub(super) fn read(site: &'static str) -> &'static [u8] {
        with(|state| {
            state.read.insert(site);
            *state.provided.get(site).unwrap_or_else(|| {
                panic!("the bundle file {site} was read before the page handed it over")
            })
        })
    }

    /// Whether `site` is handed over; when not, the page is asked for it.
    pub(super) fn ask(site: &'static str) -> bool {
        with(|state| {
            if state.provided.contains_key(site) {
                return true;
            }
            if state.asked.insert(site) {
                state.wanted.push(site);
            }
            false
        })
    }
}

/// The essential bundles' files ([`Art`]) as their paths under the site's root, sorted: the page hands each to
/// `provide` before it starts a world. The others it fetches when asked (`wanted`).
#[must_use]
pub fn essential() -> &'static [&'static str] {
    #[cfg(mmorpg_provided_bundles)]
    {
        site::ESSENTIAL
    }
    #[cfg(not(mmorpg_provided_bundles))]
    {
        &[]
    }
}

/// Hands over the bytes of the site path `path` (one the build lists; any other is ignored). A
/// path handed over twice keeps its first bytes: art may already have been decoded from them.
#[cfg(mmorpg_provided_bundles)]
pub fn provide(path: &str, bytes: Vec<u8>) {
    let Some(path) = site::listed(path) else {
        return;
    };
    site::with(|state| {
        state
            .provided
            .entry(path)
            .or_insert_with(|| Box::leak(bytes.into_boxed_slice()));
    });
}

/// [`provide`]s the KTX2 image `bytes` of `path` with the mip levels a worker decoded from it, which
/// `Files::take_decoded` moves to the first reader (#1919).
#[cfg(mmorpg_provided_bundles)]
pub fn provide_texture(path: &str, bytes: Vec<u8>, mips: Vec<u8>) {
    provide(path, bytes);
    if let Some(path) = site::listed(path) {
        site::with(|state| state.decoded.insert(path, mips));
    }
}

/// [`provide`]s the KTX2 image `bytes` of `path`, which an imported model samples, with the mip
/// levels a worker filtered from it ([`take_unit_mips`]).
#[cfg(mmorpg_provided_bundles)]
pub fn provide_unit_texture(path: &str, bytes: Vec<u8>, mips: Vec<u8>) {
    let key = image_key(&bytes);
    provide(path, bytes);
    site::with(|state| state.unit_decoded.insert(key, mips));
}

/// The site paths the presentation asked for since the last call ([`Files::ready`]), in the
/// order asked. The page fetches and [`provide`]s them, or says it could not ([`unavailable`]).
#[cfg(mmorpg_provided_bundles)]
#[must_use]
pub fn wanted() -> Vec<&'static str> {
    site::with(|state| std::mem::take(&mut state.wanted))
}

/// Whether [`wanted`] has paths to report.
#[cfg(mmorpg_provided_bundles)]
#[must_use]
pub fn any_wanted() -> bool {
    site::with(|state| !state.wanted.is_empty())
}

/// The page gave up fetching `path` for now (the request failed, or its zone was left): the
/// presentation asks again the next time art needs it.
#[cfg(mmorpg_provided_bundles)]
pub fn unavailable(path: &str) {
    site::with(|state| {
        if state.asked.remove(path) {
            state.given_back += 1;
        }
    });
}

/// The site paths read so far, sorted: what the page's entries and frames really needed.
#[cfg(mmorpg_provided_bundles)]
#[must_use]
pub fn read_paths() -> Vec<&'static str> {
    site::with(|state| state.read.iter().copied().collect())
}
