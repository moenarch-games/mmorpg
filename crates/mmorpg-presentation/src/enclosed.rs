//! Placed art enclosed underground (#1709): the Sunken Shrine's flooded cave runs under the
//! joined rock cover, the lake bed and the eastern shore ([`mmorpg_greyhaven::greyhaven_vale::shrine`]),
//! so its cells, rooms and their dressing are seen only from inside or through its mouth on the
//! plaza at the bottom of Stillwater. Renderers leave what lies past the cave's first two cells
//! undrawn while the eye is neither in the cave nor at the lake: from anywhere else the ground
//! hides it, yet the camera, its shadows and the water's reflections drew all of it
//! (`docs/reviews/frame-budget/`, 14 tunnel cells of 6,528 triangles each). Presentation only.
use mmorpg_greyhaven::greyhaven_vale::{lake, shrine};

/// Centimetres to metres.
fn metres(cm: i32) -> f64 {
    f64::from(cm) / 100.
}

/// The authored frame's cave beyond its mouth and first cell, to the vault's end wall: the
/// cells there are out of sight through the mouth from above the water.
const HIDDEN_FROM_X: i32 = shrine::authored::CAVE.0[0] + 2 * shrine::CELL;
const HIDDEN_TO_X: i32 = shrine::authored::VAULT_END.1[0];
/// The vault is the widest part of the cave.
const HIDDEN_Z: [i32; 2] = [shrine::authored::VAULT.0[1], shrine::authored::VAULT.1[1]];

/// How far from Stillwater's shore and above its surface the eye still counts as at the lake,
/// where it may look down through the water into the mouth (a swimmer's camera above them).
const LAKE_MARGIN: i32 = 600;

/// The world's `[min, max]` box (metres, x and z) of the enclosed cave.
fn hidden_box() -> [[f64; 2]; 2] {
    let (min, max) = lake::place_bounds(([HIDDEN_FROM_X, HIDDEN_Z[0]], [HIDDEN_TO_X, HIDDEN_Z[1]]));
    [min.map(metres), max.map(metres)]
}

/// Whether a shrine kit placement of `entry` at `position` (metres) lies in the enclosed cave.
#[must_use]
pub fn is_enclosed(entry: &str, position: [f64; 3]) -> bool {
    let [min, max] = hidden_box();
    entry.starts_with("shrine.kit.")
        && (min[0]..=max[0]).contains(&position[0])
        && (min[1]..=max[1]).contains(&position[2])
}

/// Whether an eye at `eye` (metres) may see into the enclosed cave: in it, below the shore, or
/// at the lake, within [`LAKE_MARGIN`] of its shore and of its surface.
#[must_use]
pub fn cave_in_view(eye: [f64; 3]) -> bool {
    let [x, y, z] = eye;
    if ![x, y, z].iter().all(|v| v.is_finite()) {
        return true;
    }
    let [min, max] = hidden_box();
    let cell = metres(shrine::CELL);
    let in_cave = y < metres(lake::SHORE_Y)
        && (min[0] - cell..=max[0] + cell).contains(&x)
        && (min[1] - cell..=max[1] + cell).contains(&z);
    let cm = |v: f64| (v * 100.).round() as i32;
    let at_lake =
        y < metres(lake::SURFACE + LAKE_MARGIN) && lake::near_shore(cm(x), cm(z), LAKE_MARGIN);
    in_cave || at_lake
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cave_past_its_first_cells_is_enclosed() {
        // The dressing's tunnel cells (`content/greyhaven/dressing/sunken-shrine.json`, cm).
        let at = |x: i32| [metres(x), 2., -54.];
        assert!(!is_enclosed("shrine.kit.cave-tunnel", at(-9_400)));
        assert!(is_enclosed("shrine.kit.cave-tunnel", at(-9_800)));
        assert!(is_enclosed("shrine.kit.cave-tunnel", at(-15_400)));
        assert!(is_enclosed("shrine.kit.cave-end", at(-16_600)));
        assert!(!is_enclosed("shrine.kit.cave-mouth", at(-9_000)));
        assert!(!is_enclosed("greyhaven.nature.tree.conifer", at(-12_000)));
        assert!(!is_enclosed("shrine.kit.cave-tunnel", [-120., 2., -30.]));
    }

    #[test]
    fn the_cave_is_in_view_from_inside_and_from_the_lake_only() {
        // In the tunnel, swimming over the plaza, a camera above a swimmer.
        assert!(cave_in_view([-120., 3.5, -54.]));
        assert!(cave_in_view([-86., 6., -54.]));
        assert!(cave_in_view([-80., 14., -50.]));
        // The study's poses (`docs/reviews/frame-budget/`): Stillwater from its hill, the hub, the
        // dense woods and the ruins; and the shore above the cave's eastern end.
        assert!(!cave_in_view([-56., 33., -39.]));
        assert!(!cave_in_view([5., 8.5, 31.]));
        assert!(!cave_in_view([-41., 18., 16.]));
        assert!(!cave_in_view([-84., 13., 51.]));
        assert!(!cave_in_view([-140., 12.7, -54.]));
    }
}
