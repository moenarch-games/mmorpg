//! Greyhaven's terrain candidate under review (#1394, `docs/TERRAIN_CANDIDATE.md`): the shared
//! [`crate::terrain_refinement`] file over Greyhaven's grid, embedded only when the build names a
//! candidate file for Greyhaven (`MMORPG_TERRAIN_CANDIDATE`, see `build.rs`). An ordinary build
//! embeds nothing and Greyhaven's ground is the accepted one.
//!
//! A candidate build is for review alone. Its ground, and so its content revision, differ from
//! the accepted content's, and a host refuses a world saved under another revision.
//!
//! A candidate may also change the world on the ground (#1598): the files beside its
//! `candidate.bin` ([`WORLD`], [`DRESSING`], [`COLLISION`]), which
//! [`super::world_changes`] applies after the adopted refinements' own. An ordinary build embeds
//! none of them.

use super::terrain;
use crate::terrain_refinement;
pub use crate::terrain_refinement::{Candidate, MAGIC, MAGIC_FINE};

include!(concat!(env!("OUT_DIR"), "/terrain-candidate-consts.rs"));

/// The candidate's `world.json`: the brook's level and course, moves, re-placed spawns and
/// evidence, removed dressing. Empty in an ordinary build.
pub(super) const WORLD: &str =
    include_str!(concat!(env!("OUT_DIR"), "/terrain-candidate-world.json"));
/// The candidate's added dressing (`dressing.json`). Empty in an ordinary build.
pub(super) const DRESSING: &str =
    include_str!(concat!(env!("OUT_DIR"), "/terrain-candidate-dressing.json"));
/// The added dressing's generated collision (`collision.json`). Empty in an ordinary build.
pub(super) const COLLISION: &str = include_str!(concat!(
    env!("OUT_DIR"),
    "/terrain-candidate-collision.json"
));

/// Greyhaven's zone grid, in samples.
const GRID: [u16; 2] = [terrain::ZONE_COLUMNS, terrain::ZONE_ROWS];

/// Parses a candidate file for Greyhaven's grid; `Ok(None)` for the empty file of an ordinary
/// build.
///
/// # Errors
///
/// As [`terrain_refinement::parse`].
pub fn parse(source: &[u8]) -> Result<Option<Candidate>, String> {
    terrain_refinement::parse(source, GRID)
}

/// Whether this build embeds a candidate for Greyhaven.
#[must_use]
pub fn embedded() -> bool {
    terrain_refinement::candidate_embedded(super::refinement::ZONE_DIRECTORY)
}

#[cfg(test)]
mod tests {
    use super::parse;

    #[test]
    fn an_ordinary_build_embeds_no_candidate() {
        // CI never sets the variable: the accepted content must be what it tests.
        if std::env::var_os("MMORPG_TERRAIN_CANDIDATE").is_none() {
            assert!(!super::embedded());
        }
        assert_eq!(parse(&[]), Ok(None));
    }
}
