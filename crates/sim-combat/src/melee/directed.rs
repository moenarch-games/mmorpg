//! Each directed strike's slash (#1802): the sword's segment each 1/120 s over its active frames
//! around its contact, measured from the clip the strike table names for the cell. Generated:
//! `MMORPG_UPDATE_FIXTURES=1 cargo test -p mmorpg-client blade_sweeps` measures the clips again;
//! do not edit by hand.

use super::strike_table::Cell;
use crate::trace::StrikeTrace;

/// The trace of the directed strike toward `cell`.
#[must_use]
#[rustfmt::skip]
pub const fn directed_trace(cell: Cell) -> StrikeTrace {
    super::strike_trace(super::WeaponFamily::Sword, match cell.side {
        0 => super::StrikeVariant::First,
        1 => super::StrikeVariant::Finisher,
        _ => super::StrikeVariant::Second,
    })
}
