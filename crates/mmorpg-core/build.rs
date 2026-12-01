//! Embeds the terrain candidate under review, if a build names one (#1394).
//!
//! `MMORPG_TERRAIN_CANDIDATE=<candidate.bin>` makes this build a candidate build: Greyhaven's
//! ground takes the file's height offsets (`content/greyhaven_vale/candidate.rs`,
//! `docs/TERRAIN_CANDIDATE.md`). Without the variable the embedded file is empty and the content
//! is the accepted one.

use std::{env, fs, path::PathBuf};

const VARIABLE: &str = "MMORPG_TERRAIN_CANDIDATE";

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed={VARIABLE}");
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("cargo sets OUT_DIR"))
        .join("terrain-candidate.bin");
    let bytes = match env::var_os(VARIABLE).filter(|path| !path.is_empty()) {
        None => Vec::new(),
        Some(path) => {
            println!("cargo:rerun-if-changed={}", PathBuf::from(&path).display());
            println!(
                "cargo:warning=candidate build: Greyhaven's terrain takes {}",
                PathBuf::from(&path).display()
            );
            fs::read(&path).unwrap_or_else(|error| {
                panic!("{VARIABLE}={}: {error}", PathBuf::from(&path).display())
            })
        }
    };
    fs::write(&out, bytes).expect("the build directory is writable");
}
