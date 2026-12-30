//! Loads set down on the ground (#1077): a crate, sack, firewood, hay, basket or water jug a
//! player put down where the projection says, the `greyhaven-workings` kit's
//! ([`super::workings`]). A carried load rides the figure's chest socket instead
//! ([`super::chores::Chores::load`]). Presentation only: the zone owns every load.
use mmorpg_core::{LoadKind, LoadView};

use super::kit::{Frame, qa};
use super::workings::{self, Pieces};

/// `load` standing on `base` (render metres), turned to its facing.
pub(super) fn set_down(pieces: &mut Pieces<'_>, index: usize, load: &LoadView, base: [f32; 3]) {
    let turn = f64::from(load.facing) / 65_536. * std::f64::consts::TAU;
    let entry = match load.kind {
        LoadKind::Crate => workings::LOAD_CRATE,
        LoadKind::Sack => workings::LOAD_SACK,
        LoadKind::Firewood => workings::LOAD_FIREWOOD,
        LoadKind::Hay => workings::LOAD_HAY,
        LoadKind::Basket => workings::LOAD_BASKET,
        LoadKind::WaterJug => workings::LOAD_JUG,
    };
    pieces.put(
        || format!("load-{index}"),
        entry,
        Frame {
            p: base.map(f64::from),
            q: qa(1, turn),
        },
    );
}
