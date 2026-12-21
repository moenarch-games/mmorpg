//! The Greyhaven Outpost's market square (#421): where the clients draw asset-tooling's
//! reusable `settlement-props` (`settlement.props.<item>`, variant `default`), and what the
//! zone collides with there (#577).
//!
//! The release's descriptor composes a 12 × 9 m market square of 21 props from three families
//! (market: stalls, handcart, crates, barrels; street: lantern post, bench, signpost;
//! dressing: fence, planter, firewood) around a clear 3 m walkway along its X axis, in a
//! footprint-base-centre frame. [`SQUARE`] transcribes that composition. The square stands on the
//! grass before house 106, between it and the Millbrook Road, turned a half turn so its fence and
//! stalls back onto the house and its walkway opens toward the spawn plaza. Every prop collides
//! as the kit's own collision, which the one collision generator writes from the descriptor
//! ([`Item::parts`], #683), placed and turned as the prop stands ([`meshes`]), so the walkway
//! stays open and the props are solid.
use super::TERRAIN;
use mmorpg_core::trig::YAW_QUARTER_TURN;
use mmorpg_core::{StaticCollider, StaticMesh};

/// One settlement prop.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum Item {
    Stall,
    Crate,
    Barrel,
    Cart,
    Fence,
    Firewood,
    LanternPost,
    Bench,
    Planter,
    Signpost,
}

impl Item {
    /// Its name in the bundle, `settlement.props.<name>`.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Stall => "stall",
            Self::Crate => "crate",
            Self::Barrel => "barrel",
            Self::Cart => "cart",
            Self::Fence => "fence",
            Self::Firewood => "firewood",
            Self::LanternPost => "lantern-post",
            Self::Bench => "bench",
            Self::Planter => "planter",
            Self::Signpost => "signpost",
        }
    }

    /// Its asset, `settlement.props.<name>`.
    #[must_use]
    pub fn asset(self) -> String {
        format!("settlement.props.{}", self.name())
    }

    /// Its solid parts as the one collision generator writes them from the kit's descriptor
    /// ([`super::settlement_props`], #683), in its order.
    #[must_use]
    pub fn parts(self) -> &'static [super::settlement_props::Part] {
        super::settlement_props::parts(&self.asset())
    }

    /// Its solid parts as `(centre, half extents)` boxes in units in the item's own frame (feet
    /// at y = 0, front toward +Z), for the clients' stand-in.
    #[must_use]
    pub fn proxies(self) -> Vec<([i32; 3], [i32; 3])> {
        self.parts()
            .iter()
            .map(|part| {
                let (min, max) = part.bounds();
                (
                    std::array::from_fn(|axis| (min[axis] + max[axis]) / 2),
                    std::array::from_fn(|axis| (max[axis] - min[axis]) / 2),
                )
            })
            .collect()
    }
}

/// The house whose frontage the square dresses.
pub const HOUSE: u32 = 106;

/// The square's centre relative to [`HOUSE`]'s centre (x, z units): 6 m north of the house's
/// centre puts the square's back fence 1.7 m in front of its north wall.
const OFFSET: [i32; 2] = [50, -900];

/// The square's turn about +Y, in quarter turns: its +Z front faces north (−Z).
const QUARTERS: u8 = 2;

/// One composed prop: item, translation in units (y stacks it) and yaw in degrees, in the
/// square's footprint-base-centre frame.
type Entry = (Item, [i32; 3], i16);

/// The descriptor's `compositions.square`: 12 × 9 m, walkway `|z| ≤ 1.5 m` along X.
#[rustfmt::skip]
pub const SQUARE: [Entry; 21] = [
    (Item::Stall, [-320, 0, -300], 0),
    (Item::Stall, [0, 0, -300], 0),
    (Item::Crate, [-490, 0, -260], 12),
    (Item::Crate, [-490, 70, -260], 30),
    (Item::Crate, [-495, 0, -350], -8),
    (Item::Barrel, [160, 0, -230], 0),
    (Item::Barrel, [165, 0, -300], 0),
    (Item::Cart, [275, 0, -330], 0),
    (Item::Fence, [-500, 0, -430], 0),
    (Item::Fence, [-300, 0, -430], 0),
    (Item::Fence, [-100, 0, -430], 0),
    (Item::Fence, [100, 0, -430], 0),
    (Item::Fence, [300, 0, -430], 0),
    (Item::Fence, [500, 0, -430], 0),
    (Item::Firewood, [490, 0, -375], 0),
    (Item::LanternPost, [-160, 0, 230], 180),
    (Item::Bench, [0, 0, 240], 180),
    (Item::Planter, [170, 0, 250], 180),
    (Item::Barrel, [-360, 0, 260], 0),
    (Item::Signpost, [440, 0, 220], 180),
    (Item::Crate, [-440, 0, 250], 25),
];

/// The square's half extents (x, z units) in its own frame.
pub const HALF_EXTENTS: [i32; 2] = [600, 450];

/// One prop placed in the zone.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Placement {
    pub item: Item,
    /// The prop origin in units: its footprint base centre, `y` above the ground (a stacked
    /// crate's lift).
    pub position: [i32; 3],
    /// Rotation about +Y, 65 536 steps per turn, 0 keeping the prop's +Z front on +Z.
    pub yaw: u16,
}

/// The square's bench, as [`placements`] puts it before its house (x, z units; its front faces
/// +Z), and how far along it the two seats are (#619).
pub const BENCH: [i32; 2] = [2_450, 2_460];
pub const BENCH_SEAT_OFFSET: i32 = 40;
/// A sitter's body spot and drawn feet in front of the bench's centre line.
pub const BENCH_STAND_Z: i32 = 60;
pub const BENCH_ROOT_Z: i32 = 26;

/// The square's centre (x, z units) before a house centred at `house`.
#[must_use]
pub const fn centre(house: [i32; 2]) -> [i32; 2] {
    [house[0] + OFFSET[0], house[1] + OFFSET[1]]
}

/// Every prop of the square before a house centred at `house`, in [`SQUARE`] order.
#[must_use]
pub fn placements(house: [i32; 2]) -> Vec<Placement> {
    // A terrain candidate that moves the house leaves its square where it stood (#1598,
    // candidate 4: the brook runs between them).
    let house =
        super::world_changes::moved(HOUSE).map_or(house, |by| [house[0] - by[0], house[1] - by[2]]);
    let [cx, cz] = centre(house);
    let turned = i32::from(QUARTERS) * 90;
    let mut placements: Vec<_> = SQUARE
        .iter()
        .map(|&(item, [x, y, z], degrees)| {
            let [dx, dz] = mmorpg_core::trig::turn_quarters([x, z], QUARTERS);
            let degrees = (i32::from(degrees) + turned).rem_euclid(360);
            Placement {
                item,
                position: [cx + dx, y, cz + dz],
                yaw: u16::try_from(degrees * i32::from(YAW_QUARTER_TURN) / 90 % 65_536)
                    .expect("a yaw below one turn"),
            }
        })
        .collect();
    // The lower market stands on the dry verge between the keep and the spawn plaza.
    placements.push(Placement {
        item: Item::Stall,
        position: [-1250, 0, 960],
        yaw: 32768,
    });
    placements.push(Placement {
        item: Item::Barrel,
        position: [-1060, 0, 980],
        yaw: 0,
    });
    placements
}

/// Every part of the square's props before a house centre `house` (x, z units), in
/// [`placements`] order: the part, where its prop's feet stand and its yaw.
fn parts(house: [i32; 2]) -> Vec<(&'static super::settlement_props::Part, [i32; 3], u16)> {
    placements(house)
        .into_iter()
        .flat_map(|placement| {
            let [x, lift, z] = placement.position;
            let origin = [x, TERRAIN.height_at(x, z) + lift, z];
            placement
                .item
                .parts()
                .iter()
                .map(move |part| (part, origin, placement.yaw))
        })
        .collect()
}

/// The square's placements before `house`, one per part with IDs from `first_id`: each the
/// axis-aligned box round its turned part, on the ground there. It collides as [`meshes`].
#[must_use]
pub fn colliders(house: &StaticCollider, first_id: u32) -> Vec<StaticCollider> {
    parts([house.position[0], house.position[2]])
        .into_iter()
        .zip(first_id..)
        .map(|((part, [x, y, z], yaw), id)| {
            let (min, max) = part.turned_bounds(yaw);
            StaticCollider {
                id,
                position: [
                    x + (min[0] + max[0]) / 2,
                    y + (min[1] + max[1]) / 2,
                    z + (min[2] + max[2]) / 2,
                ],
                half_extents: std::array::from_fn(|axis| {
                    (max[axis] - min[axis]) / 2 + i32::from(axis != 1)
                }),
            }
        })
        .collect()
}

/// The square's props before `house` as they collide (#683): the kit's own collision, placed and
/// turned, with IDs from `first_id` in [`colliders`] order.
#[must_use]
pub fn meshes(house: &StaticCollider, first_id: u32) -> Vec<StaticMesh> {
    parts([house.position[0], house.position[2]])
        .into_iter()
        .zip(first_id..)
        .map(|((part, origin, yaw), id)| part.placed(id, origin, yaw))
        .collect()
}
