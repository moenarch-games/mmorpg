//! The strike table (#1802, Atlas 5.2.i1802): one row per Warden sword strike, the single
//! source both clients pick the strike's clip from and the zone traces it by.
//!
//! A row names the strike's clip (the arcade-cleave clip asset-tooling #1062 authors to this
//! table, then the clip already in the bundle that stands in for it until that release is
//! fetched), the direction its blade cuts, how a body it strikes reacts, how many bodies one
//! swing carves through and how hard the blow lands for the camera. The zone traces the blade
//! measured from that same clip ([`super::strike_trace`], [`directed_trace`], #1249/#1315), the
//! clients draw the slash trail from that trace, and [`tests`] fail when a clip's measured cut
//! disagrees with the direction declared here: an overhead strike can never again play, sweep or
//! draw a horizontal blade.
//!
//! Strikes are the movement-state chain, running and jumping strikes ([`StrikeVariant`], #885)
//! and the nine cells of the Warden's mouse-directed Heroic Strike ([`Cell`], #154): up is
//! high, down low, sideways left or right. The contract, its frame and its timing targets are
//! posted on moenarch-games/mmorpg#1802.

use super::StrikeVariant;
use crate::trace::{CONTACT_FRAME, StrikeTrace};

/// A directed strike's cell: its height and side codes as the wire carries them (`mmorpg-core`'s
/// `StrikeHeight::code`, 0 low to 2 high, and `StrikeSide::code`, 0 left to 2 right).
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct Cell {
    pub height: u8,
    pub side: u8,
}

impl Cell {
    /// Every cell, low to high, left to right.
    pub const ALL: [Self; 9] = {
        let mut cells = [Self { height: 0, side: 0 }; 9];
        let mut index = 0;
        while index < 9 {
            cells[index] = Self {
                height: (index / 3) as u8,
                side: (index % 3) as u8,
            };
            index += 1;
        }
        cells
    };

    /// The cell's `High_L`-style name, as its clips end.
    #[must_use]
    pub const fn name(self) -> &'static str {
        const NAMES: [[&str; 3]; 3] = [
            ["Low_L", "Low_C", "Low_R"],
            ["Mid_L", "Mid_C", "Mid_R"],
            ["High_L", "High_C", "High_R"],
        ];
        NAMES[(self.height % 3) as usize][(self.side % 3) as usize]
    }
}

/// Which strike a row describes.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum StrikeId {
    /// A movement-state strike of the sword (#885).
    Basic(StrikeVariant),
    /// A directed Heroic Strike toward its cell (#154).
    Directed(Cell),
}

impl StrikeId {
    /// Every sword strike: the five movement-state strikes, then the nine directed cells.
    #[must_use]
    pub fn all() -> impl Iterator<Item = Self> {
        StrikeVariant::ALL
            .into_iter()
            .map(Self::Basic)
            .chain(Cell::ALL.into_iter().map(Self::Directed))
    }
}

/// The direction a strike's blade cuts, in the figure's frame (facing +Z, up +Y, its left +X):
/// the way the tip travels over the active frames, 4 ticks before the contact to 2 after.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Cut {
    /// Across the figure's frontal plane, in degrees: 0 flat toward the figure's left (a
    /// forehand), -90 straight down (overhead), ±180 flat toward its right (a backhand).
    Angle(i16),
    /// Straight ahead: the tip travels forward at least [`THRUST_RATIO`] times as far as across.
    Thrust,
}

/// A thrust's forward travel over its frontal travel, at least.
pub const THRUST_RATIO: [i32; 2] = [3, 2];
/// How far a measured cut may turn from the declared one, in degrees.
pub const CUT_TOLERANCE_DEGREES: i32 = 30;

impl Cut {
    /// Whether the cut a clip measured matches this declared one: a thrust either way, an angle
    /// within [`CUT_TOLERANCE_DEGREES`] around the circle.
    #[must_use]
    pub fn matches(self, measured: Self) -> bool {
        match (self, measured) {
            (Self::Thrust, Self::Thrust) => true,
            (Self::Angle(declared), Self::Angle(measured)) => {
                let turn = (i32::from(measured) - i32::from(declared)).rem_euclid(360);
                turn.min(360 - turn) <= CUT_TOLERANCE_DEGREES
            }
            _ => false,
        }
    }

    /// The cut's direction across the striker's frontal plane as a unit-free `[left, up]`
    /// pair in thousandths, for the views and the knockback; a thrust has none.
    #[must_use]
    pub fn across(self) -> Option<[i32; 2]> {
        let Self::Angle(degrees) = self else {
            return None;
        };
        #[allow(clippy::cast_sign_loss)]
        let step = (i32::from(degrees) + 7).div_euclid(15).rem_euclid(24) as usize;
        Some(DIRECTIONS[step])
    }
}

/// Every 15° across the frontal plane from 0 (flat toward the figure's left), counter-clockwise,
/// as `[left, up]` thousandths: a direction needs no finer lattice, and no float maths.
const DIRECTIONS: [[i32; 2]; 24] = [
    [1_000, 0],
    [966, 259],
    [866, 500],
    [707, 707],
    [500, 866],
    [259, 966],
    [0, 1_000],
    [-259, 966],
    [-500, 866],
    [-707, 707],
    [-866, 500],
    [-966, 259],
    [-1_000, 0],
    [-966, -259],
    [-866, -500],
    [-707, -707],
    [-500, -866],
    [-259, -966],
    [0, -1_000],
    [259, -966],
    [500, -866],
    [707, -707],
    [866, -500],
    [966, -259],
];

/// How a body a strike lands on reacts (#1627): the table asks, the zone's reaction rules
/// decide (a thrown body is immune for a second, a large creature is never thrown).
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum ReactionClass {
    /// The ordinary hit: a flinch toward the side the blow came from (pose only).
    Flinch,
    /// A heavy hit: a stagger that cuts the body's action short.
    Stagger,
    /// The body is thrown [`KNOCKBACK_UNITS`] along the cut.
    Knockback,
    /// A finisher throws the body [`LAUNCH_UNITS`] along the cut.
    Launch,
}

impl ReactionClass {
    /// How far the body is thrown, in units; 0 for a flinch or stagger.
    #[must_use]
    pub const fn throw_units(self) -> i32 {
        match self {
            Self::Flinch | Self::Stagger => 0,
            Self::Knockback => KNOCKBACK_UNITS,
            Self::Launch => LAUNCH_UNITS,
        }
    }
}

/// A knockback's throw along the cut: 0.6 m, so a chain of them does not carry a fight into the
/// next pack.
pub const KNOCKBACK_UNITS: i32 = 60;
/// A finisher's launch: 1 m, short of throwing a pack's first foe back into the rest of it.
pub const LAUNCH_UNITS: i32 = 100;

/// One strike's row.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StrikeRow {
    /// Best first: the arcade-cleave clip (asset-tooling #1062), then the stand-in already in
    /// the bundle. Both clients and the measurement play the first one the model has.
    pub clips: [&'static str; 2],
    /// The direction its blade cuts.
    pub cut: Cut,
    /// How a body it lands on reacts.
    pub reaction: ReactionClass,
    /// The most bodies one swing carves through, each once (#1802).
    pub cleave: u8,
    /// How hard it lands for the camera (#1764): 1 light to 3 heavy.
    pub weight: u8,
    /// The clip's contact, in seconds into it, for a stand-in that records no
    /// `strike.contactSeconds`: the directed slashes are cut at 0.5 of their 0.6 s.
    pub stand_in_contact_seconds: Option<f32>,
}

impl StrikeRow {
    const fn new(
        clips: [&'static str; 2],
        cut: Cut,
        reaction: ReactionClass,
        cleave: u8,
        weight: u8,
    ) -> Self {
        Self {
            clips,
            cut,
            reaction,
            cleave,
            weight,
            stand_in_contact_seconds: None,
        }
    }

    const fn directed(
        clips: [&'static str; 2],
        cut: Cut,
        reaction: ReactionClass,
        cleave: u8,
    ) -> Self {
        Self {
            clips,
            cut,
            reaction,
            cleave,
            weight: 2,
            stand_in_contact_seconds: Some(DIRECTED_STAND_IN_CONTACT_SECONDS),
        }
    }
}

/// Where the directed stand-ins (`Sword_Slash_*`, asset-tooling #417) are cut: at half of their
/// 0.6 s. Their recorded `contact.seconds` is the hand's fastest frame, in the wind-up.
pub const DIRECTED_STAND_IN_CONTACT_SECONDS: f32 = 0.3;

/// The most bodies any sword strike carves through.
pub const MAX_CLEAVE: usize = 6;

/// The sword's row for `id`.
#[must_use]
pub const fn sword_strike(id: StrikeId) -> StrikeRow {
    use Cut::{Angle, Thrust};
    use ReactionClass::{Flinch, Knockback, Launch, Stagger};
    match id {
        StrikeId::Basic(variant) => match variant {
            // A diagonal forehand from high right to low left.
            StrikeVariant::First => {
                StrikeRow::new(["Sword_Arc_A", "Sword_Regular_A"], Angle(-55), Flinch, 4, 1)
            }
            // A flat backhand, left to right at the chest.
            StrikeVariant::Second => StrikeRow::new(
                ["Sword_Arc_B", "Sword_Regular_B"],
                Angle(-155),
                Flinch,
                4,
                1,
            ),
            // The whole body's overhead, top to bottom: it launches.
            StrikeVariant::Finisher => StrikeRow::new(
                ["Sword_Arc_Finisher", "Sword_Regular_C"],
                Angle(-90),
                Launch,
                6,
                3,
            ),
            // The lunge's diagonal forehand down: it staggers, so a run of lunges never shoves a foe
            // along ahead of the striker.
            StrikeVariant::Running => StrikeRow::new(
                ["Sword_Arc_Run", "Sword_Run_Strike"],
                Angle(-55),
                Stagger,
                4,
                2,
            ),
            // The slam down on touchdown, over an area.
            StrikeVariant::Jumping => StrikeRow::new(
                ["Sword_Arc_Jump", "Sword_Jump_Strike"],
                Angle(-90),
                Stagger,
                6,
                3,
            ),
        },
        StrikeId::Directed(cell) => match (cell.height, cell.side) {
            (2, 0) => StrikeRow::directed(
                ["Sword_Arc_High_L", "Sword_Slash_High_L"],
                Angle(-55),
                Knockback,
                3,
            ),
            (2, 1) => StrikeRow::directed(
                ["Sword_Arc_High_C", "Sword_Slash_High_C"],
                Angle(-90),
                Stagger,
                3,
            ),
            (2, _) => StrikeRow::directed(
                ["Sword_Arc_High_R", "Sword_Slash_High_R"],
                Angle(-125),
                Knockback,
                3,
            ),
            (1, 0) => StrikeRow::directed(
                ["Sword_Arc_Mid_L", "Sword_Slash_Mid_L"],
                Angle(-40),
                Knockback,
                3,
            ),
            (1, 1) => {
                StrikeRow::directed(["Sword_Arc_Mid_C", "Sword_Slash_Mid_C"], Thrust, Stagger, 2)
            }
            (1, _) => StrikeRow::directed(
                ["Sword_Arc_Mid_R", "Sword_Slash_Mid_R"],
                Angle(-140),
                Knockback,
                3,
            ),
            (_, 0) => StrikeRow::directed(
                ["Sword_Arc_Low_L", "Sword_Slash_Low_L"],
                Angle(-60),
                Flinch,
                3,
            ),
            (_, 1) => StrikeRow::directed(
                ["Sword_Arc_Low_C", "Sword_Slash_Low_C"],
                Angle(-5),
                Stagger,
                3,
            ),
            (_, _) => StrikeRow::directed(
                ["Sword_Arc_Low_R", "Sword_Slash_Low_R"],
                Angle(-120),
                Flinch,
                3,
            ),
        },
    }
}

/// The sword row whose clips name `clip`, the arcade clip or its stand-in, if any: how the
/// clients weigh a blow they show by its clip (#1802).
#[must_use]
pub fn sword_row_by_clip(clip: &str) -> Option<StrikeRow> {
    StrikeId::all()
        .map(sword_strike)
        .find(|row| row.clips.contains(&clip))
}

/// The cut a measured slash makes: the tip's travel from its first frame to its last, the tip
/// being each frame's end farther from the upper body's pivot.
#[must_use]
pub fn measured_cut(trace: &StrikeTrace) -> Option<Cut> {
    let tip = |segment: &[i16; 6]| {
        let [py, pz] = trace.pivot.map(i32::from);
        let [ax, ay, az, bx, by, bz] = segment.map(i32::from);
        let far = |x: i32, y: i32, z: i32| x * x + (y - py) * (y - py) + (z - pz) * (z - pz);
        if far(ax, ay, az) > far(bx, by, bz) {
            [ax, ay, az]
        } else {
            [bx, by, bz]
        }
    };
    let (first, last) = (trace.segments.first()?, trace.segments.last()?);
    let ([x0, y0, z0], [x1, y1, z1]) = (tip(first), tip(last));
    let [dx, dy, dz] = [x1 - x0, y1 - y0, z1 - z0];
    let across = dx * dx + dy * dy;
    let [num, den] = THRUST_RATIO;
    if dz > 0 && dz * dz * den * den >= across * num * num {
        return Some(Cut::Thrust);
    }
    if across == 0 {
        return None;
    }
    // The nearest of the 15° lattice, by integer dot product: no float maths here.
    let (step, _) = DIRECTIONS
        .iter()
        .enumerate()
        .map(|(step, [x, y])| {
            (
                step,
                i64::from(dx) * i64::from(*x) + i64::from(dy) * i64::from(*y),
            )
        })
        .max_by_key(|&(_, dot)| dot)?;
    #[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]
    let degrees = (step as i16 * 15 + 180).rem_euclid(360) - 180;
    Some(Cut::Angle(degrees))
}

/// The tip at a slash's contact frame and its travel over the active frames, in the striker's
/// frame (units): where the trail's impact flash sits and which way the blade carries a body.
#[must_use]
pub fn contact_travel(trace: &StrikeTrace) -> Option<([i32; 3], [i32; 3])> {
    let far = |segment: &[i16; 6]| {
        let [_, _, _, x, y, z] = segment.map(i32::from);
        [x, y, z]
    };
    let contact = far(trace.segments.get(CONTACT_FRAME)?);
    let (first, last) = (far(trace.segments.first()?), far(trace.segments.last()?));
    Some((contact, [0, 1, 2].map(|axis| last[axis] - first[axis])))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::melee::{WeaponFamily, directed_trace, strike_trace};

    /// The measured slash of a sword strike: the movement-state strikes' and the directed
    /// cells' generated traces (`blade_sweeps`), measured from the clip each row names.
    fn trace_of(id: StrikeId) -> StrikeTrace {
        match id {
            StrikeId::Basic(variant) => strike_trace(WeaponFamily::Sword, variant),
            StrikeId::Directed(cell) => directed_trace(cell),
        }
    }

    #[test]
    fn every_strike_cuts_the_way_its_row_declares() {
        // An overhead strike whose clip sweeps flat (#1802) fails here.
        for id in StrikeId::all() {
            let row = sword_strike(id);
            let measured = measured_cut(&trace_of(id)).expect("a slash travels");
            assert!(
                row.cut.matches(measured),
                "{id:?} declares {:?} but its clip ({:?}) measures {measured:?}",
                row.cut,
                row.clips
            );
        }
    }

    #[test]
    fn a_flat_clip_on_an_overhead_strike_fails() {
        // The owner's bug (#1802): an overhead strike that plays a flat cut.
        let flat = measured_cut(&strike_trace(WeaponFamily::Sword, StrikeVariant::Second))
            .expect("a slash travels");
        let overhead = sword_strike(StrikeId::Directed(Cell { height: 2, side: 1 }));
        assert!(!overhead.cut.matches(flat), "{flat:?}");
        let thrust = measured_cut(&directed_trace(Cell { height: 1, side: 1 })).unwrap();
        assert!(!overhead.cut.matches(thrust), "{thrust:?}");
    }

    #[test]
    fn rows_are_well_formed() {
        for id in StrikeId::all() {
            let row = sword_strike(id);
            assert!(row.clips[0] != row.clips[1], "{id:?}");
            assert!(
                (1..=MAX_CLEAVE as u8).contains(&row.cleave),
                "{id:?} cleaves {}",
                row.cleave
            );
            assert!((1..=3).contains(&row.weight), "{id:?}");
        }
        // The finisher launches, the chain's light strikes flinch.
        assert_eq!(
            sword_strike(StrikeId::Basic(StrikeVariant::Finisher)).reaction,
            ReactionClass::Launch
        );
        assert_eq!(
            sword_strike(StrikeId::Basic(StrikeVariant::First)).reaction,
            ReactionClass::Flinch
        );
    }

    #[test]
    fn cuts_compare_around_the_circle() {
        assert!(Cut::Angle(-170).matches(Cut::Angle(175)));
        assert!(!Cut::Angle(-90).matches(Cut::Angle(-10)));
        assert!(!Cut::Angle(-90).matches(Cut::Thrust));
        assert_eq!(Cut::Angle(-90).across(), Some([0, -1_000]));
        assert_eq!(Cut::Angle(0).across(), Some([1_000, 0]));
        assert_eq!(Cut::Angle(-155).across(), Some([-866, -500]));
        assert_eq!(Cut::Thrust.across(), None);
    }

    #[test]
    fn cells_name_their_clips() {
        for cell in Cell::ALL {
            let row = sword_strike(StrikeId::Directed(cell));
            assert!(row.clips[1].ends_with(cell.name()), "{cell:?}");
            assert!(row.clips[0].ends_with(cell.name()), "{cell:?}");
        }
    }
}
