//! Seeded content sentinel (#855): a page whose zone content was seeded from the world-build
//! worker or the derived cache rebuilds none of its costly base parts on the way to entry
//! (`.performance/contract.json`'s `seeded-content-entry`), and its picker's entry projection, which the
//! worker makes for it (#1919), is the one it would make itself.
#[path = "support/seeded_content.rs"]
mod seeded_content;

use std::path::PathBuf;

use seeded_content::{CHILD, SeededEntry, child, entry_projection_hash, measure};

#[test]
fn a_seeded_page_builds_no_base_part() {
    if let Some(path) = std::env::var_os(CHILD) {
        child(&PathBuf::from(path));
        return;
    }
    let run = measure(&[
        "--exact",
        "a_seeded_page_builds_no_base_part",
        "--nocapture",
    ]);
    // This process built the content, as the world-build worker does without a cached seed, and
    // makes the picker's entry projection for the seeded page (#1919): byte for byte the page's.
    let built = entry_projection_hash();
    assert_eq!(
        run,
        SeededEntry {
            seeded: true,
            base_part_builds: 0,
            definition_builds: 0,
            entry_projection: built,
        }
    );
    // Unseeded, the same process built all three parts and both definitions to make the seed.
    assert_eq!(mmorpg_greyhaven::greyhaven_vale::base_builds(), 3);
    assert_eq!(mmorpg_greyhaven::greyhaven_vale::definition_builds(), 2);
}
