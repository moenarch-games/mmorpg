//! The `seeded-content-entry` workload (#855, `.performance/contract.json`): the browser's page
//! seeds the zone content's costly base parts (terrain heights, colliders, solid dressing) and
//! its compiled base and Vale definitions from its world-build worker or from the release-keyed
//! derived cache, then builds what it needs before entry: the hosted content and catalog, the
//! presentation scenery and a joined local zone. None of that may rebuild a seeded part or
//! definition, nor may the selection screen's first frames before the seed arrives (#1919: they
//! built the terrain and so made the page refuse the seed). Each is built at most once per
//! process, so the seeded page runs in a fresh process
//! of this same binary. Counters only; nothing is timed.

use std::path::Path;
use std::process::Command;
use std::{env, fs};

use mmorpg_greyhaven::terrain_zone::TerrainZone;
use mmorpg_wasm::host::{LocalZoneHost, hosted_content_seed, seed_hosted_content};

/// Set (to the seed's file) in the fresh process that plays the seeded page.
pub const CHILD: &str = "MMORPG_SEEDED_CONTENT";

/// What the seeded page built.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SeededEntry {
    /// Whether the page took the seed.
    pub seeded: bool,
    /// Base parts the page built itself although seeded.
    pub base_part_builds: usize,
    /// Compiled definitions (base, Vale) the page built itself although seeded.
    pub definition_builds: usize,
    /// The seeded page's [`entry_projection_hash`]: the world-build worker makes the picker's
    /// entry projection for the page (#1919), so it must equal the one the page would make.
    pub entry_projection: u64,
}

/// The selected character's expected entry projection (`entryProjection`: a new character in a
/// new world), hashed. The page and its world-build worker make the same one, whether the
/// instance built its zone content or was seeded with it (#1919).
#[must_use]
pub fn entry_projection_hash() -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let choice = mmorpg_core::ClassChoice {
        class: mmorpg_core::PlayerClass::from_code(0).expect("the first class"),
        sex: mmorpg_core::Sex::from_code(1).expect("a sex"),
    };
    let projection = LocalZoneHost::entry_preview(
        TerrainZone::default(),
        None,
        None,
        choice,
        mmorpg_core::Appearance::DEFAULT,
    )
    .expect("the entry projection is made");
    let mut hasher = DefaultHasher::new();
    projection.hash(&mut hasher);
    hasher.finish()
}

/// Plays the seeded page in this (fresh) process from the seed at `path`, and prints the result
/// for [`measure`].
pub fn child(path: &Path) {
    let bytes = fs::read(path).expect("the parent wrote the seed");
    let seed: Vec<i32> = bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|&word| i32::from_le_bytes(word))
        .collect();
    // The selection screen before the seed arrives (#1919): the figure's equipment tables and the
    // lit turntable, whose first frame asks whether the zone is Greyhaven.
    let _ = mmorpg_wasm::shared_presentation::equipment_tables();
    let _ = mmorpg_wasm::shared_presentation::scene_light(
        0.5,
        0.,
        true,
        1.,
        12.,
        None,
        None,
        0.,
        0.,
        &[],
    );
    let seeded = seed_hosted_content(&seed);
    let _ = mmorpg_wasm::catalog::hosted_catalog_json();
    let _ = mmorpg_wasm::scenery::hosted_scenery();
    let mut host = LocalZoneHost::new().expect("the hosted zone builds");
    host.join().expect("a player joins");
    host.tick().expect("the zone ticks");
    let projection = entry_projection_hash();
    let builds = mmorpg_greyhaven::greyhaven_vale::base_builds();
    let definitions = mmorpg_greyhaven::greyhaven_vale::definition_builds();
    println!(
        "seeded-content-entry {} {builds} {definitions} {projection}",
        u8::from(seeded)
    );
}

/// Builds the seed in this process, then plays the seeded page in a fresh one: this binary run
/// with `args` and [`CHILD`] set.
#[must_use]
pub fn measure(args: &[&str]) -> SeededEntry {
    let seed = hosted_content_seed();
    let path = env::temp_dir().join(format!("mmorpg-content-seed-{}.bin", std::process::id()));
    let bytes: Vec<u8> = seed.iter().flat_map(|value| value.to_le_bytes()).collect();
    fs::write(&path, bytes).expect("the seed is written");
    let output = Command::new(env::current_exe().expect("this binary"))
        .args(args)
        .env(CHILD, &path)
        .output()
        .expect("the seeded page runs");
    let _ = fs::remove_file(&path);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let line = stdout
        .lines()
        .find_map(|line| line.strip_prefix("seeded-content-entry "))
        .unwrap_or_else(|| {
            panic!(
                "no result from the seeded page: {stdout}{}",
                String::from_utf8_lossy(&output.stderr)
            )
        });
    let mut fields = line
        .split(' ')
        .map(|field| field.parse::<u64>().expect("a number"));
    let mut count = || usize::try_from(fields.next().expect("a count")).expect("a small count");
    let (seeded, base_part_builds, definition_builds) = (count() == 1, count(), count());
    SeededEntry {
        seeded,
        base_part_builds,
        definition_builds,
        entry_projection: fields.next().expect("the entry projection's hash"),
    }
}
