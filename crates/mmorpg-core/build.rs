//! Embeds the terrain candidate under review, if a build names one (#1394).
//!
//! `MMORPG_TERRAIN_CANDIDATE=<candidate.bin>` makes this build a candidate build: Greyhaven's
//! ground takes the file's height offsets (`content/greyhaven_vale/candidate.rs`,
//! `docs/TERRAIN_CANDIDATE.md`). Without the variable the embedded files are empty and the
//! content is the accepted one.
//!
//! A candidate folder may also hold the candidate's world changes beside the file (#1598):
//! `world.json` (the brook's level, moved structures, removed dressing), `dressing.json` (added
//! dressing placements) and `collision.json` (their collision, from the one collision
//! generator). Each is embedded when present and empty otherwise.

use std::{
    env, fs,
    path::{Path, PathBuf},
};

const VARIABLE: &str = "MMORPG_TERRAIN_CANDIDATE";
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
    let mut world = String::new();
    for (name, embedded) in WORLD_FILES {
        let text = match &folder {
            None => String::new(),
            Some(folder) => {
                let path = folder.join(name);
                println!("cargo:rerun-if-changed={}", path.display());
                if path.exists() {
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
    // run time.
    let brook_surface = if world.is_empty() {
        None
    } else {
        let value: serde_json::Value =
            serde_json::from_str(&world).expect("the candidate's world.json is valid JSON");
        value.pointer("/brook/surface").map(|surface| {
            surface
                .as_i64()
                .expect("brook.surface is a whole number of units")
        })
    };
    fs::write(
        out_dir.join("terrain-candidate-consts.rs"),
        format!(
            "/// The Greyhaven Brook's surface in a candidate build that sets one (units).\n\
             pub const BROOK_SURFACE: Option<i32> = {};\n",
            brook_surface.map_or_else(|| "None".to_owned(), |surface| format!("Some({surface})"))
        ),
    )
    .expect("the build directory is writable");
}
