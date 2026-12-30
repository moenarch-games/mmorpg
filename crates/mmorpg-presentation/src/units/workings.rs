//! The moving pieces of asset-tooling's `greyhaven-workings` kit: traps, breakables and what they
//! break into, the practice targets' roundel and plate, the merchant's handcart, loads set down,
//! what mages raise, the mill's hoist, the boards of buildings that break and what Rogues throw.
//!
//! The presenter places them each frame ([`KitPiece`]); a client draws the entry under the model.
//! While a client does not draw the kit (its bundle has not loaded or failed), each piece stands
//! as the plain box of its [`ENTRIES`] row, so nothing a player can bump into or be hurt by is
//! ever invisible. The kit's still pieces (tents, the quarry, the stockade) are world dressing
//! ([`crate::world_dressing`]). Presentation only.
use super::kit::{Frame, IQ, Primitive, Resources, child, model};
use crate::{Draw, geometry::V};

/// One of the kit's moving pieces: its row in [`ENTRIES`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Entry(u8);

impl Entry {
    /// The bundle's key.
    #[must_use]
    pub fn key(self) -> &'static str {
        ENTRIES[self.index()].key
    }

    /// Its place in [`ENTRIES`].
    #[must_use]
    pub const fn index(self) -> usize {
        self.0 as usize
    }
}

/// A piece's key and the box that stands for it: centre, half extents (metres in its own frame)
/// and colour.
#[derive(Clone, Copy, Debug)]
pub struct Row {
    pub key: &'static str,
    centre: V,
    half: V,
    colour: u32,
}

const WOOD: u32 = 0x7d6148;
const DARK_WOOD: u32 = 0x4f3c2c;
const IRON: u32 = 0x4b4d52;
const STONE: u32 = 0x86827a;
const RED: u32 = 0x7a2f24;
const EARTH: u32 = 0x5b4634;
const ICE: u32 = 0x9fd0e0;
const CLOTH: u32 = 0xa58d66;

macro_rules! entries {
    ($($name:ident $key:literal $centre:expr, $half:expr, $colour:expr;)*) => {
        /// Every moving piece of the kit.
        pub const ENTRIES: &[Row] = &[$(Row {
            key: concat!("greyhaven-workings.kit.", $key), centre: $centre, half: $half, colour: $colour,
        }),*];
        #[allow(non_camel_case_types, clippy::upper_case_acronyms)]
        #[repr(u8)]
        enum Index { $($name),* }
        $(pub const $name: Entry = Entry(Index::$name as u8);)*
    };
}

entries! {
    PLATE_FRAME "plate-frame" [0., 0., 0.], [0.8, 0.02, 0.8], STONE;
    PRESSURE_PLATE "pressure-plate" [0.; 3], [0.7, 0.025, 0.7], 0x8f7436;
    ROCK_CRADLE "rock-cradle" [0., 0.02, 0.], [0.78, 0.04, 0.78], DARK_WOOD;
    CRADLE_LEAF "cradle-leaf" [0.34, -0.03, 0.], [0.33, 0.02, 0.65], WOOD;
    FALL_ROCK_A "fall-rock-a" [0.; 3], [0.2; 3], STONE;
    FALL_ROCK_B "fall-rock-b" [0.; 3], [0.2; 3], STONE;
    FALL_ROCK_C "fall-rock-c" [0.; 3], [0.2; 3], STONE;
    BLADE_MOUNT "blade-mount" [0., 0.28, 0.], [1.05, 0.12, 0.13], DARK_WOOD;
    SWING_BLADE "swing-blade" [0., -2.8, 0.], [0.7, 0.6, 0.2], 0x8f959c;
    SPIKE_PIT "spike-pit" [0., 0.1, 0.], [1.5, 0.1, 1.], DARK_WOOD;
    CRATE "crate" [0.; 3], [0.35; 3], WOOD;
    CRATE_CRACKED "crate-cracked" [0.; 3], [0.35; 3], WOOD;
    CRATE_LID "crate-lid" [0.; 3], [0.33, 0.03, 0.33], WOOD;
    CRATE_END "crate-end" [0.; 3], [0.03, 0.29, 0.33], WOOD;
    CRATE_SIDE "crate-side" [0.; 3], [0.29, 0.29, 0.03], WOOD;
    HEAVY_CRATE "heavy-crate" [0.; 3], [0.35; 3], DARK_WOOD;
    HEAVY_CRATE_CRACKED "heavy-crate-cracked" [0.; 3], [0.35; 3], DARK_WOOD;
    HEAVY_CRATE_LID "heavy-crate-lid" [0.; 3], [0.33, 0.03, 0.33], DARK_WOOD;
    HEAVY_CRATE_END "heavy-crate-end" [0.; 3], [0.03, 0.29, 0.33], DARK_WOOD;
    HEAVY_CRATE_SIDE "heavy-crate-side" [0.; 3], [0.29, 0.29, 0.03], DARK_WOOD;
    BARREL "barrel" [0.; 3], [0.26, 0.45, 0.26], WOOD;
    BARREL_CRACKED "barrel-cracked" [0.; 3], [0.26, 0.45, 0.26], WOOD;
    BARREL_STAVE "barrel-stave" [0.; 3], [0.14, 0.4, 0.03], WOOD;
    BARREL_LID "barrel-lid" [0.; 3], [0.2, 0.03, 0.2], WOOD;
    POWDER_BARREL "powder-barrel" [0.; 3], [0.26, 0.45, 0.26], RED;
    POWDER_BARREL_CRACKED "powder-barrel-cracked" [0.; 3], [0.26, 0.45, 0.26], RED;
    POWDER_BARREL_STAVE "powder-barrel-stave" [0.; 3], [0.14, 0.4, 0.03], RED;
    POWDER_BARREL_LID "powder-barrel-lid" [0.; 3], [0.2, 0.03, 0.2], RED;
    FENCE "fence" [0.; 3], [1.06, 0.5, 0.05], WOOD;
    FENCE_CRACKED "fence-cracked" [0.; 3], [1.06, 0.5, 0.05], WOOD;
    FENCE_POST "fence-post" [0.; 3], [0.06, 0.5, 0.06], DARK_WOOD;
    FENCE_RAIL "fence-rail" [0.; 3], [0.92, 0.05, 0.03], WOOD;
    BOULDER "boulder" [0.; 3], [0.55; 3], STONE;
    TARGET_ROUNDEL "target-roundel" [0., 0.63, 0.155], [0.1, 0.1, 0.012], 0x9e422e;
    TARGET_ARMOUR "target-armour" [0., 0.63, 0.], [0.14, 0.13, 0.12], 0x7d8b99;
    HANDCART "handcart" [0., 0.75, 0.], [0.55, 0.15, 0.65], WOOD;
    CART_WHEEL "cart-wheel" [0.; 3], [0.035, 0.27, 0.27], DARK_WOOD;
    MILL_HOIST "mill-hoist" [0., 4., 0.], [1., 4., 1.], DARK_WOOD;
    LOAD_CRATE "load-crate" [0., 0.15, 0.], [0.22, 0.15, 0.17], WOOD;
    LOAD_SACK "load-sack" [0., 0.21, 0.], [0.18, 0.21, 0.15], CLOTH;
    LOAD_FIREWOOD "load-firewood" [0., 0.15, 0.], [0.3, 0.15, 0.17], DARK_WOOD;
    LOAD_HAY "load-hay" [0., 0.2, 0.], [0.3, 0.2, 0.2], 0xb59a52;
    LOAD_BASKET "load-basket" [0., 0.12, 0.], [0.2, 0.12, 0.17], CLOTH;
    LOAD_JUG "load-jug" [0., 0.2, 0.], [0.12, 0.2, 0.12], 0x8a4f34;
    ICE_A "ice-a" [0., 1.45, 0.], [0.27, 1.45, 0.27], ICE;
    ICE_B "ice-b" [0., 1.45, 0.], [0.27, 1.45, 0.27], ICE;
    ICE_C "ice-c" [0., 1.45, 0.], [0.27, 1.45, 0.27], ICE;
    ICE_D "ice-d" [0., 1.45, 0.], [0.27, 1.45, 0.27], ICE;
    ICE_A_CRACKED "ice-a-cracked" [0., 1.45, 0.], [0.27, 1.45, 0.27], ICE;
    ICE_B_CRACKED "ice-b-cracked" [0., 1.45, 0.], [0.27, 1.45, 0.27], ICE;
    ICE_C_CRACKED "ice-c-cracked" [0., 1.45, 0.], [0.27, 1.45, 0.27], ICE;
    ICE_D_CRACKED "ice-d-cracked" [0., 1.45, 0.], [0.27, 1.45, 0.27], ICE;
    ICE_SHARD_A "ice-shard-a" [0.; 3], [0.07, 0.25, 0.06], ICE;
    ICE_SHARD_B "ice-shard-b" [0.; 3], [0.12, 0.16, 0.08], ICE;
    ICE_SHARD_C "ice-shard-c" [0.; 3], [0.05, 0.14, 0.05], ICE;
    EARTH_PILLAR "earth-pillar" [0., 1.8, 0.], [0.88, 1.8, 0.88], EARTH;
    EARTH_PILLAR_CRACKED "earth-pillar-cracked" [0., 1.8, 0.], [0.88, 1.8, 0.88], EARTH;
    EARTH_COLLAR "earth-collar" [0., 0.02, 0.], [1.1, 0.03, 1.1], EARTH;
    EARTH_CLOD_A "earth-clod-a" [0.; 3], [0.14; 3], EARTH;
    EARTH_CLOD_B "earth-clod-b" [0.; 3], [0.1; 3], EARTH;
    EARTH_CLOD_C "earth-clod-c" [0.; 3], [0.1; 3], STONE;
    WINDMILL_SAILS "windmill-sails" [0.; 3], [1., 6.2, 0.1], CLOTH;
    BOARD_A "board-a" [0.; 3], [1.; 3], WOOD;
    BOARD_B "board-b" [0.; 3], [1.; 3], WOOD;
    SEAL_STONE "seal-stone" [0.; 3], [1.; 3], STONE;
    BOMB "bomb" [0., 0.13, 0.], [0.1; 3], IRON;
    FLASK "flask" [0., 0.09, 0.], [0.07, 0.09, 0.07], 0x4c9a34;
    SMOKE_BOMB "smoke-bomb" [0., 0.1, 0.], [0.08; 3], 0x55585c;
}

/// One piece to draw this frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KitPiece {
    pub entry: Entry,
    /// Column-major entry-to-world matrix, metres.
    pub model: [f32; 16],
    /// How much of it shows, dithered: 1 whole, towards 0 as it goes.
    pub fade: f32,
}

/// How far a struck practice target leans now, about its foot: a turn away from the blow.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lean {
    pub target: mmorpg_core::CreatureId,
    /// The turn as a quaternion in world axes, and the foot it turns about, metres.
    pub turn: [f64; 4],
    pub foot: V,
}

/// Collects this frame's pieces: the kit's while the client draws it, else their boxes.
pub(crate) struct Pieces<'a> {
    pub resources: &'a mut Resources,
    /// The client draws the kit.
    pub drawn: bool,
    pub draws: &'a mut Vec<Draw>,
    pub pieces: &'a mut Vec<KitPiece>,
}

impl Pieces<'_> {
    /// Places `entry` whole at `frame`; `id` names its box while the kit is not drawn.
    pub fn put(&mut self, id: impl FnOnce() -> String, entry: Entry, frame: Frame) {
        self.scaled(id, entry, frame, [1.; 3], 1.);
    }

    /// Places `entry` at `frame`, its axes stretched by `scale`, `fade` of it showing.
    pub fn scaled(
        &mut self,
        id: impl FnOnce() -> String,
        entry: Entry,
        frame: Frame,
        scale: V,
        fade: f32,
    ) {
        if self.drawn {
            self.pieces.push(KitPiece {
                entry,
                model: model(frame, scale),
                fade,
            });
            return;
        }
        let mut draw = stand_in(self.resources, id(), entry, frame, scale);
        draw.material.opacity = fade.min(1.);
        self.draws.push(draw);
    }

    /// A unit's body: `entry`, and while the kit draws it an unseen box to click it by (its id
    /// ends in `-shell`), since the kit's own meshes are the client's.
    pub fn body(&mut self, id: &str, entry: Entry, frame: Frame, scale: V) {
        self.scaled(|| format!("{id}-body"), entry, frame, scale, 1.);
        if self.drawn {
            let mut shell = stand_in(self.resources, format!("{id}-shell"), entry, frame, scale);
            shell.material.opacity = 0.;
            self.draws.push(shell);
        }
    }
}

/// `entry`'s plain box at `frame`, stretched by `scale`.
fn stand_in(resources: &mut Resources, id: String, entry: Entry, frame: Frame, scale: V) -> Draw {
    let row = &ENTRIES[entry.index()];
    let size = std::array::from_fn(|k| 2. * row.half[k] * scale[k]);
    resources.primitive(
        id,
        Primitive::Box(size),
        row.colour,
        child(frame, std::array::from_fn(|k| row.centre[k] * scale[k]), IQ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_piece_is_the_kits_while_it_is_drawn_and_a_box_until_then() {
        let mut resources = Resources::default();
        let (mut draws, mut pieces) = (Vec::new(), Vec::new());
        let at = Frame {
            p: [1., 2., 3.],
            q: IQ,
        };
        for drawn in [false, true] {
            Pieces {
                resources: &mut resources,
                drawn,
                draws: &mut draws,
                pieces: &mut pieces,
            }
            .body("unit-creature-9", CRATE, at, [1.; 3]);
        }
        assert_eq!(draws.len(), 2);
        assert_eq!(draws[0].id, "unit-creature-9-body");
        assert_eq!(draws[1].id, "unit-creature-9-shell");
        assert!(draws[1].material.opacity <= 0.);
        assert_eq!(pieces.len(), 1);
        assert_eq!(pieces[0].entry.key(), "greyhaven-workings.kit.crate");
        assert_eq!(pieces[0].model[12..15], [1., 2., 3.]);
    }

    #[test]
    fn every_piece_has_its_own_key() {
        let keys: std::collections::BTreeSet<_> = ENTRIES.iter().map(|row| row.key).collect();
        assert_eq!(keys.len(), ENTRIES.len());
    }
}
