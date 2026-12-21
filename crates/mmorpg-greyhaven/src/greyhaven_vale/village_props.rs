//! The villages' everyday clutter (#851): asset-tooling's `settlement.props` haystacks, hay bales,
//! grain sacks, washing lines, vegetable beds, kennels, a wheelbarrow, chopping blocks, a barrel
//! group and a crate stack, by the barns, houses and camps of the settlements (#818), the
//! farmland's hamlets (#424) and Millbrook Farm. Each stands on clear ground, off every road,
//! field, shore and resident's way, and collides as its kit's own collision: its descriptor's
//! solid proxies, which the one collision generator writes ([`super::settlement_props`], #683).
//!
//! The second batch (#891, [`SETTLEMENT_PROPS`]) dresses the places with their trades: market
//! goods on the Outpost's stalls and a lower market by the brook, the smithy's forge, the
//! tannery's hide frames, the inns' clutter and signs, Millbrook's mill on the brook, a post
//! mill on Barrowdown's knoll, the farmyards' troughs, coops and skeps, the fields' scarecrows
//! and the fisher's jetty on Westmere Tarn. Several play a looping node clip (the mill wheels,
//! the windmill's sails, the forge's bellows, the signs, the vanes and the scarecrows), which
//! is presentation only.
//!
//! Positions are each prop's origin in units; a prop turns by whole quarters, so its parts'
//! placements stay axis-aligned boxes in the zone. A prop stands on the terrain's lowest point
//! under it, or on
//! an explicit floor: a table top, a stall's counter, a wall's mounting height, an inn's floor
//! or the water.

use super::settlement_props::{self, Part};
use super::{TERRAIN, ids};
use mmorpg_core::{StaticCollider, StaticMesh};

/// One placed prop: its `settlement.props.<name>`, origin, quarter turns and, when it does not
/// stand on the terrain, the height of its feet in units.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Prop {
    pub name: &'static str,
    pub position: [i32; 2],
    pub quarters: u8,
    pub floor: Option<i32>,
}

const fn prop(name: &'static str, position: [i32; 2], quarters: u8) -> Prop {
    Prop {
        name,
        position,
        quarters,
        floor: None,
    }
}

/// A prop whose feet stand at `floor`: on furniture, a counter, a wall bracket or the water.
const fn on(name: &'static str, position: [i32; 2], quarters: u8, floor: i32) -> Prop {
    Prop {
        name,
        position,
        quarters,
        floor: Some(floor),
    }
}

/// Every placed prop.
#[rustfmt::skip]
pub const PROPS: [Prop; 24] = [
    // Barrowdown: hay west of the barn, a wheelbarrow before it, washing between the two west
    // cottages, a kennel by the dog's round and a vegetable bed beside the east cottage.
    prop("haystack", [50_700, 69_000], 0),
    prop("hay-bale", [50_800, 67_900], 0),
    prop("wheelbarrow", [52_750, 68_050], 0),
    prop("washing-line", [51_600, 65_100], 0),
    prop("kennel", [54_400, 69_400], 0),
    prop("vegetable-bed", [57_800, 63_600], 1),
    // Fenford: sacks by the windmill, washing between the west cottages, a vegetable bed and
    // barrels behind the Ford Inn.
    prop("grain-sacks", [102_500, 24_400], 0),
    prop("washing-line", [100_200, 20_800], 0),
    prop("vegetable-bed", [101_400, 19_200], 1),
    prop("barrel-group", [106_900, 21_000], 0),
    // Westmere Lodge and the hunters' camp: firewood blocks, the lodge's stores, a kennel.
    prop("chopping-block", [-66_200, 6_725], 0),
    prop("crate-stack", [-63_400, 4_500], 1),
    prop("chopping-block", [-47_350, 79_825], 0),
    prop("kennel", [-47_400, 78_400], 0),
    // Millbrook Farm: hay east of the barn.
    prop("haystack", [9_300, 4_400], 0),
    prop("hay-bale", [9_200, 3_300], 0),
    // The hamlets: a haystack by each barn, sacks by the windmills, washing and a garden.
    prop("haystack", [-12_000, 35_600], 0),
    prop("haystack", [14_600, 42_300], 0),
    prop("haystack", [-9_400, 55_800], 0),
    prop("grain-sacks", [-4_350, 57_300], 0),
    prop("grain-sacks", [-7_350, 36_700], 0),
    prop("washing-line", [-11_400, 33_200], 0),
    prop("washing-line", [12_000, 43_700], 0),
    prop("vegetable-bed", [-4_200, 53_775], 1),
];

/// The Greyhaven inn's floor, its tables' and its bar counter's tops (`super::inn`).
const INN_FLOOR: i32 = super::inn::ORIGIN[1];
const INN_TABLE: i32 = INN_FLOOR + 76;
const INN_BAR: i32 = INN_FLOOR + 112;
/// The Ford Inn's and the Barrow Rest's floors (`super::cottages`) and their tables' tops.
const FORD_FLOOR: i32 = 977;
const BARROW_FLOOR: i32 = 815;
const TABLE: i32 = 76;
/// A hanging sign's bracket, 2.1 m up its wall.
const SIGN: i32 = 210;

/// The second batch (#891), clear of every road, doorway, path and resident's way
/// (`clear-spot`, `--indoors` inside the inns), each colliding as its descriptor's proxies.
#[rustfmt::skip]
pub const SETTLEMENT_PROPS: [Prop; 66] = [
    // The Outpost's market: goods on the stalls' counters, with cloth, pots and a butcher's
    // rack at the third stall on the dry verge below the keep.
    on("apple-crate", [2_700, 2_960], 2, 100),
    on("bread-basket", [2_850, 2_960], 2, 100),
    on("cheese-board", [2_420, 2_960], 2, 100),
    on("fish-crate", [-1_250, 930], 2, 100),
    prop("cloth-bolts", [-1_480, 1_020], 1),
    prop("pottery", [-1_050, 1_080], 0),
    prop("hanging-meats", [-950, 870], 1),
    // The smithy's open forge behind it, its sign over the yard; the tannery's frames on the
    // brook west of the tanner's house.
    prop("forge", [2_700, -250], 0),
    on("shop-sign-smith", [2_550, 800], 0, SIGN),
    prop("hide-frame", [-3_070, 3_050], 1),
    prop("hide-frame", [-3_110, 2_810], 1),
    // The tailor's and the baker's signs over the square, and the tailor's loom by her door.
    on("shop-sign-tailor", [-900, 3_500], 2, SIGN - 30),
    on("shop-sign-baker", [1_000, 3_500], 2, SIGN - 10),
    prop("loom", [-545, 3_850], 2),
    // Banners by the south gate.
    prop("banner-village", [-285, 5_500], 0),
    prop("pennant-village", [450, 5_400], 0),
    // The Greyhaven inn: its sign over the square; casks, shelves, a dresser, a settle by the
    // hearth, a rug in the doorway, candles on the tables and the bar, a candelabrum in the
    // front corner and a shield on the back wall.
    on("inn-sign", [1_680, 500], 0, INN_FLOOR + SIGN),
    on("cask-rack", [2_110, 250], 3, INN_FLOOR),
    on("jar-shelf", [1_550, -430], 0, INN_FLOOR),
    on("dresser", [1_350, -420], 0, INN_FLOOR),
    on("settle", [1_050, -40], 3, INN_FLOOR),
    on("rug", [1_500, 300], 0, INN_FLOOR),
    on("candles", [1_070, -220], 0, INN_TABLE),
    on("candles", [1_070, 140], 0, INN_TABLE),
    on("candles", [1_340, -120], 0, INN_TABLE),
    on("candles", [1_910, -310], 0, INN_BAR),
    on("candelabra", [2_100, 400], 0, INN_FLOOR),
    on("wall-shield", [1_050, -450], 0, INN_FLOOR + 150),
    // Millbrook's watermill on the village brook, its wheel in the stream, and a water wheel
    // downstream.
    on("watermill", [-1_040, 6_500], 0, -25),
    on("water-wheel", [-880, 6_880], 0, -40),
    // Millbrook Farm: a scarecrow in the field, troughs before the barn, the vane on its ridge,
    // and a coop, skeps and a churn in the farmhouse's yard.
    prop("scarecrow", [7_300, 7_000], 0),
    prop("feed-trough", [7_850, 3_250], 0),
    prop("water-trough", [8_150, 3_250], 0),
    on("weather-vane", [8_000, 4_400], 0, 2_319),
    prop("hen-coop", [6_050, 3_800], 2),
    prop("beehive-skeps", [6_350, 3_800], 2),
    prop("butter-churn", [6_200, 3_950], 0),
    // Barrowdown: a post mill on the knoll, bunting and a market day's awning stall, scale and
    // potter's wheel on the green, a banner at the lane, the barn's vane; the Barrow Rest's sign
    // over its door, and inside casks, a rug and candles.
    prop("windmill", [54_000, 61_500], 0),
    prop("bunting", [54_350, 66_150], 0),
    prop("stall-awning", [55_150, 65_600], 2),
    prop("merchant-scale", [55_330, 65_560], 2),
    prop("potters-wheel", [55_550, 65_600], 2),
    prop("banner-village", [55_000, 63_000], 0),
    on("weather-vane", [52_000, 69_000], 0, 2_034),
    on("inn-sign", [56_200, 67_050], 2, BARROW_FLOOR + SIGN),
    on("cask-rack", [56_530, 67_665], 2, BARROW_FLOOR),
    on("rug", [56_440, 67_460], 2, BARROW_FLOOR),
    on("candles", [56_590, 67_230], 0, BARROW_FLOOR + TABLE),
    // Fenford: a banner by the waystone; the Ford Inn's sign, bar counter and candles.
    prop("banner-village", [104_000, 23_500], 0),
    on("inn-sign", [106_200, 20_350], 0, FORD_FLOOR + SIGN),
    on("bar-counter", [105_870, 19_745], 0, FORD_FLOOR),
    on("candles", [105_810, 20_170], 0, FORD_FLOOR + TABLE),
    // The hamlets: scarecrows in two fields, a plough at a field's edge.
    prop("scarecrow", [-15_700, 32_300], 0),
    prop("scarecrow", [10_300, 49_900], 0),
    prop("plough", [-13_150, 32_300], 0),
    // The hunters' camp: a spit over its own fire and a hide on its frame.
    prop("spit-roast", [-48_200, 79_000], 0),
    prop("hide-frame", [-48_400, 78_900], 1),
    // Westmere Lodge: a windlass over a bare curb in the yard; below it on the tarn's shore,
    // drying nets, a jetty and a rowing boat moored beside it on the water.
    prop("well-windlass", [-65_500, 6_500], 0),
    prop("fishing-nets", [-70_200, 4_100], 1),
    on("jetty", [-70_750, 4_400], 0, -2_000),
    on("rowing-boat", [-70_950, 4_580], 0, -2_025),
    // Fenford's trades (#1655, `content/greyhaven/settlements/fenford.json`): Maren's stall before
    // her post, its counter facing the square, a fish crate beside it; Ilsa's drying nets south of
    // where she mends; Osk's ford post, a lantern post beside him above the ford, and his boat
    // drawn up on the bank below.
    prop("stall", [102_150, 20_600], 1),
    prop("fish-crate", [102_150, 20_380], 0),
    prop("fishing-nets", [104_000, 21_500], 0),
    prop("lantern-post", [107_200, 26_050], 0),
    prop("rowing-boat", [107_350, 27_550], 0),
];

/// The asset a prop named `name` draws: `settlement.props.<name>`.
fn asset(name: &str) -> String {
    format!("settlement.props.{name}")
}

/// The solid parts of `settlement.props.<name>` as the one collision generator writes them from
/// the kit's descriptor ([`super::settlement_props`], #683), in its order. The well windlass
/// (#891) is only its frame and drum: it stands over a bare stone curb, the well's own.
pub fn parts(name: &str) -> impl Iterator<Item = &'static Part> {
    let curb = (name == "well-windlass")
        .then(|| {
            settlement_props::parts(&asset("well"))
                .iter()
                .find(|part| part.name == "curb")
        })
        .flatten();
    settlement_props::parts(&asset(name)).iter().chain(curb)
}

/// The bare stone curb under the well windlass (#891), the well's curb: `(centre, half extents)`
/// in units in its frame, between the frame's posts. Presentation draws it.
///
/// # Panics
///
/// When the generated collision has no well curb.
#[must_use]
pub fn curb() -> ([i32; 3], [i32; 3]) {
    let curb = settlement_props::parts(&asset("well"))
        .iter()
        .find(|part| part.name == "curb")
        .expect("the well has a curb");
    centred(curb.bounds())
}

/// `(min, max)` corners as `(centre, half extents)`.
fn centred((min, max): ([i32; 3], [i32; 3])) -> ([i32; 3], [i32; 3]) {
    (
        std::array::from_fn(|axis| (min[axis] + max[axis]) / 2),
        std::array::from_fn(|axis| (max[axis] - min[axis]) / 2),
    )
}

/// The solid parts of `settlement.props.<name>` as `(centre, half extents)` boxes in units in its
/// own frame (feet at y = 0, front toward +Z), for the clients' stand-in.
#[must_use]
pub fn proxies(name: &str) -> Vec<([i32; 3], [i32; 3])> {
    parts(name).map(|part| centred(part.bounds())).collect()
}

impl Prop {
    /// Its feet's height: its floor, or the terrain's lowest under its proxies' corners, so on a
    /// slope it sinks a little rather than floats.
    #[must_use]
    pub fn ground(&self) -> i32 {
        if let Some(floor) = self.floor {
            return floor;
        }
        parts(self.name)
            .flat_map(|part| {
                let (min, max) = part.bounds();
                [
                    [min[0], min[2]],
                    [min[0], max[2]],
                    [max[0], min[2]],
                    [max[0], max[2]],
                ]
                .map(|corner| {
                    let [dx, dz] = self.turn(corner);
                    TERRAIN.height_at(self.position[0] + dx, self.position[1] + dz)
                })
            })
            .min()
            .unwrap_or_else(|| TERRAIN.height_at(self.position[0], self.position[1]))
    }

    /// A frame offset turned into the zone.
    #[must_use]
    pub const fn turn(&self, offset: [i32; 2]) -> [i32; 2] {
        mmorpg_core::trig::turn_quarters(offset, self.quarters)
    }

    /// Its yaw, 65 536 per turn.
    const fn yaw(&self) -> u16 {
        (self.quarters as u16 % 4) * mmorpg_core::trig::YAW_QUARTER_TURN
    }

    /// Where its origin (its feet) stands in the zone.
    fn origin(&self) -> [i32; 3] {
        [self.position[0], self.ground(), self.position[1]]
    }

    /// Its parts' placements: each part's box in the zone, with IDs from `first`.
    fn colliders(&self, first: u32) -> impl Iterator<Item = StaticCollider> + '_ {
        let [x, y, z] = self.origin();
        (first..).zip(parts(self.name)).map(move |(id, part)| {
            let (min, max) = part.turned_bounds(self.yaw());
            StaticCollider {
                id,
                position: [
                    x + (min[0] + max[0]) / 2,
                    y + (min[1] + max[1]) / 2,
                    z + (min[2] + max[2]) / 2,
                ],
                half_extents: std::array::from_fn(|axis| (max[axis] - min[axis]) / 2),
            }
        })
    }

    /// Its parts as they collide, with IDs from `first`.
    fn meshes(&self, first: u32) -> impl Iterator<Item = StaticMesh> + '_ {
        let origin = self.origin();
        (first..)
            .zip(parts(self.name))
            .map(move |(id, part)| part.placed(id, origin, self.yaw()))
    }
}

/// Collider IDs each prop reserves in [`ids::VILLAGE_PROPS`] and [`ids::SETTLEMENT_PROPS`].
const PARTS: u32 = 4;

/// Every prop with its first collider ID: [`PROPS`] in [`ids::VILLAGE_PROPS`], then
/// [`SETTLEMENT_PROPS`] in [`ids::SETTLEMENT_PROPS`], [`PARTS`] IDs apart.
fn numbered() -> impl Iterator<Item = (&'static Prop, u32)> {
    let step = PARTS as usize;
    PROPS
        .iter()
        .zip((*ids::VILLAGE_PROPS.start()..).step_by(step))
        .chain(
            SETTLEMENT_PROPS
                .iter()
                .zip((*ids::SETTLEMENT_PROPS.start()..).step_by(step)),
        )
}

/// Every prop's parts' placements: where they stand, which scenery levels and keeps clear. They
/// collide as [`meshes`].
pub(super) fn colliders() -> Vec<StaticCollider> {
    numbered()
        .flat_map(|(prop, first)| prop.colliders(first))
        .collect()
}

/// Every prop's parts as they collide (#683): the kit's own collision, placed.
#[must_use]
pub fn meshes() -> Vec<StaticMesh> {
    numbered()
        .flat_map(|(prop, first)| prop.meshes(first))
        .collect()
}

/// Whether collider `id` is one of the village props'.
#[must_use]
pub fn is_village_prop(id: u32) -> bool {
    ids::VILLAGE_PROPS.contains(&id) || ids::SETTLEMENT_PROPS.contains(&id)
}

/// Whether collider `id` is a village prop standing on the terrain, whose ground the scenery
/// levels; one on a floor (furniture, a wall, the water) leaves the ground as it is.
#[must_use]
pub fn on_terrain(id: u32) -> bool {
    numbered().any(|(prop, first)| {
        prop.floor.is_none() && (first..first + PARTS).contains(&id) && is_village_prop(id)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_prop_has_its_proxies() {
        for prop in PROPS.iter().chain(&SETTLEMENT_PROPS) {
            // A rug is walked over: it has no solid part.
            let least = usize::from(prop.name != "rug");
            assert!(
                (least..=PARTS as usize).contains(&proxies(prop.name).len()),
                "{} has no proxies or too many",
                prop.name
            );
        }
        assert!(numbered().all(|(_, first)| is_village_prop(first + PARTS - 1)));
    }
}
