//! Embeds the terrain candidate under review, if a build names one (#1394).
//!
//! `MMORPG_TERRAIN_CANDIDATE=<candidate.bin>` makes this build a candidate build: the zone its
//! `candidate.json` names (Greyhaven by default, #2088) takes the file's height offsets
//! (`src/terrain_refinement.rs`, `docs/TERRAIN_CANDIDATE.md`). Without the variable the
//! embedded files are empty and the content is the accepted one.
//!
//! A candidate folder may also hold the candidate's world changes beside the file (#1598):
//! `world.json` (the brook's level, moved structures, removed dressing), `dressing.json` (added
//! dressing placements) and `collision.json` (their collision, from the one collision
//! generator). Each is embedded when present and empty otherwise.
//!
//! The brook's level is generated as a constant: the candidate's, and the one an adopted
//! refinement's `world.json` sets (`content/greyhaven/terrain-refinements/<name>/`).

use std::{
    env, fs,
    path::{Path, PathBuf},
};

const VARIABLE: &str = "MMORPG_TERRAIN_CANDIDATE";
const GREYHAVEN: &str = "greyhaven";
/// The candidate's world files beside `candidate.bin`, and the names they are embedded as.
const WORLD_FILES: [(&str, &str); 3] = [
    ("world.json", "terrain-candidate-world.json"),
    ("dressing.json", "terrain-candidate-dressing.json"),
    ("collision.json", "terrain-candidate-collision.json"),
];

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed={VARIABLE}");
    let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("cargo sets OUT_DIR"));
    let candidate = env::var_os(VARIABLE)
        .filter(|path| !path.is_empty())
        .map(PathBuf::from);
    let bytes = match &candidate {
        None => Vec::new(),
        Some(path) => {
            println!("cargo:rerun-if-changed={}", path.display());
            println!(
                "cargo:warning=candidate build: Greyhaven's terrain takes {}",
                path.display()
            );
            fs::read(path).unwrap_or_else(|error| panic!("{VARIABLE}={}: {error}", path.display()))
        }
    };
    fs::write(out_dir.join("terrain-candidate.bin"), bytes)
        .expect("the build directory is writable");
    let folder = candidate
        .as_deref()
        .and_then(Path::parent)
        .map(Path::to_path_buf);
    // The zone the candidate is for (#2088): the `zone` its `candidate.json` names, Greyhaven
    // when it names none (the candidates baked before zones had a parameter).
    let zone = folder.as_ref().map_or_else(
        || GREYHAVEN.to_owned(),
        |folder| {
            let path = folder.join("candidate.json");
            println!("cargo:rerun-if-changed={}", path.display());
            fs::read_to_string(&path)
                .ok()
                .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
                .and_then(|identity| identity.get("zone")?.as_str().map(str::to_owned))
                .unwrap_or_else(|| GREYHAVEN.to_owned())
        },
    );
    if candidate.is_some() {
        println!("cargo:warning=candidate build: the candidate is for zone {zone}");
    }
    fs::write(
        out_dir.join("terrain-candidate-zone.rs"),
        format!(
            "/// The zone (its directory under `content/`) a candidate build's candidate is for.\n\
             const CANDIDATE_ZONE: &str = {zone:?};\n"
        ),
    )
    .expect("the build directory is writable");
    let mut world = String::new();
    for (name, embedded) in WORLD_FILES {
        let text = match &folder {
            None => String::new(),
            Some(folder) => {
                let path = folder.join(name);
                println!("cargo:rerun-if-changed={}", path.display());
                if path.exists() {
                    // Only Greyhaven's world changes on its ground (#1598).
                    assert!(
                        zone == GREYHAVEN,
                        "{}: a candidate for {zone} has no world files",
                        path.display()
                    );
                    println!(
                        "cargo:warning=candidate build: Greyhaven's world takes {}",
                        path.display()
                    );
                    fs::read_to_string(&path)
                        .unwrap_or_else(|error| panic!("{}: {error}", path.display()))
                } else {
                    String::new()
                }
            }
        };
        if name == "world.json" {
            world.clone_from(&text);
        }
        fs::write(out_dir.join(embedded), text).expect("the build directory is writable");
    }
    // The brook's level is a constant every reader shares, so it is generated, not parsed at
    // run time: the candidate's, if it sets one, else the last adopted refinement's (#1598).
    let surface_of = |world: &str, origin: &str| -> Option<i64> {
        if world.trim().is_empty() {
            return None;
        }
        let value: serde_json::Value = serde_json::from_str(world)
            .unwrap_or_else(|error| panic!("{origin} is not valid JSON: {error}"));
        value.pointer("/brook/surface").map(|surface| {
            surface
                .as_i64()
                .expect("brook.surface is a whole number of units")
        })
    };
    let brook_surface = surface_of(&world, "the candidate's world.json");
    let refinements = Path::new(&env::var_os("CARGO_MANIFEST_DIR").expect("cargo sets it"))
        .join("../../content/greyhaven/terrain-refinements");
    println!("cargo:rerun-if-changed={}", refinements.display());
    let mut adopted: Vec<PathBuf> = fs::read_dir(&refinements)
        .map(|entries| {
            entries
                .filter_map(Result::ok)
                .map(|entry| entry.path().join("world.json"))
                .filter(|path| path.exists())
                .collect()
        })
        .unwrap_or_default();
    adopted.sort();
    let mut adopted_surface = None;
    for path in &adopted {
        println!("cargo:rerun-if-changed={}", path.display());
        let text =
            fs::read_to_string(path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
        adopted_surface = surface_of(&text, &path.display().to_string()).or(adopted_surface);
    }
    let constant = |surface: Option<i64>| {
        surface.map_or_else(|| "None".to_owned(), |surface| format!("Some({surface})"))
    };
    fs::write(
        out_dir.join("terrain-candidate-consts.rs"),
        format!(
            "/// The Greyhaven Brook's surface in a candidate build that sets one (units).\n\
             pub const BROOK_SURFACE: Option<i32> = {};\n\
             /// The Greyhaven Brook's surface as the adopted refinements set it (units), in\n\
             /// their folders' order under `content/greyhaven/terrain-refinements/`.\n\
             pub const ADOPTED_BROOK_SURFACE: Option<i32> = {};\n",
            constant(brook_surface),
            constant(adopted_surface),
        ),
    )
    .expect("the build directory is writable");
}
