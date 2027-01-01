//! World dressing (#683, TECH-008/TECH-009): art placed as data, per area, that both clients
//! draw through the placed-kit path. Each terrain zone has its own: Greyhaven's
//! ([`committed`]) and another zone's under `content/<zone>/dressing/` ([`zone_placed`], #2102);
//! [`placed`] gives a scenery its zone's.
//!
//! `content/greyhaven/dressing/*.json` lists placements in the Outpost layout's conventions:
//! a persistent string `id`, the kit `asset` key (for example `crag.kit.outcrop-buttress-1`),
//! the foot `position` in units, the `yaw` (65 536 per turn about +Y, +Z toward +X) and a
//! per-axis `scale` in thousandths. A placement may name the `collider` its art stands over.
//! That collider's mesh is not hand-authored: `content/greyhaven/authoring/collision.py`
//! generates it from the asset's `collisionMesh` and the placement, and the zone reads only the
//! committed output. Gameplay never reads this file.
//!
//! Adding a placed asset is a data change: the kit that owns its key ([`KITS`] or [`placed_kits`]:
//! the crag kit for `crag.kit.*`, the shrine kit for `shrine.kit.*`) draws it with its levels of detail.
//! Outpost modules also carry cosmetic wear and may name an existing `fallbackCollider`
//! shared by their composition; this does not generate or mutate collision.
//! While that kit is not drawn the collider's own surface is the visible stand-in
//! ([`stand_in`]).
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::{LazyLock, OnceLock};

use mmorpg_core::UNITS_PER_METRE;
use mmorpg_greyhaven::terrain_zone::TerrainZone;
use mmorpg_scenery::Scenery;
use serde::{Deserialize, Serialize};

use crate::{
    Cull, Kit,
    geometry::matrix,
    geometry::{Affine, compose, rx, ry, rz, scale, translate},
    lod::Placement,
};

/// Greyhaven's dressing files before the nature placements, in placement order.
const BEFORE_NATURE: [&str; 7] = [
    include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../content/greyhaven/dressing/vale.json"
    )),
    include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../content/greyhaven/dressing/sunken-shrine.json"
    )),
    include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../content/greyhaven/dressing/outpost.json"
    )),
    include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../content/greyhaven/dressing/market.json"
    )),
    include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../content/greyhaven/dressing/southmeadow.json"
    )),
    // The region's footbridges (#828).
    include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../content/greyhaven/dressing/crossings.json"
    )),
    // The region's settlement houses in the Outpost kit (#818).
    include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../content/greyhaven/dressing/settlements.json"
    )),
];

/// The remaining dressing files, after the nature placements in placement order.
const AFTER_NATURE: [&str; 18] = [
    // The remaining procedural barrels, crates, carts, signposts, lamps, waystones and fences
    // as settlement props over their colliders, composed offline by
    // `examples/export-prop-dressing.rs`.
    include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../content/greyhaven/dressing/props.json"
    )),
    // The Wolfrun Den's mouth, bedding and bones (#963).
    include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../content/greyhaven/dressing/wolfrun-den.json"
    )),
    // The Millbrook badger's sett (#998): the den kit's mouth at a badger's size, its bank backed
    // into the hedgerow off Millbrook's field.
    include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../content/greyhaven/dressing/millbrook-sett.json"
    )),
    // The abandoned supply cart on the Wolfrun Trail, its cut sacks, the bait that drew the pack
    // and a red-ragged Redbrand marker pole (#984).
    include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../content/greyhaven/dressing/wolfrun-cart.json"
    )),
    // Quest evidence off the Wolfrun cart's trail, at the Tanner's and at Millbrook (#1019), at
    // the spots the quest files (`content/greyhaven/quests/`) name.
    include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../content/greyhaven/dressing/evidence.json"
    )),
    // The Eastdown meadow's cairn and rock scar (#872).
    include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../content/greyhaven/dressing/eastdown.json"
    )),
    // The basin's ore veins and the smith's bench (#917).
    include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../content/greyhaven/dressing/gatherables.json"
    )),
    // The optional discoveries' hunter's cache, Redbrand lookout and fen supply cache (#913).
    include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../content/greyhaven/dressing/discoveries.json"
    )),
    // The rare enemies' signs (#1388): Ironback's wallow, bones and a hunter's broken bow in its
    // Southwood hollow, the Deserter's cold fires, bedrolls and red rags at his three camps.
    include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../content/greyhaven/dressing/rares.json"
    )),
    // The sandstone steading in the Highland Stones (#683.Q1), composed by
    // `content/greyhaven/authoring/sandstone.py`.
    include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../content/greyhaven/dressing/sandstone.json"
    )),
    // The Bandit Highlands' crags as outcrop groups with a little climbing ivy (#1195),
    // composed by `content/greyhaven/authoring/crags.py`.
    include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../content/greyhaven/dressing/crags.json"
    )),
    // The climbing ivy on two of the Redbrand Hollow's climbable cliffs (#1195), placed on
    // their rock by `content/greyhaven/authoring/hollow_cliffs.py`.
    include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../content/greyhaven/dressing/hollow-cliffs.json"
    )),
    // Occasional climbing ivy down the village basin rim's climbable rock band (#1195), placed
    // on its rock by `content/greyhaven/authoring/basin_rim.py`.
    include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../content/greyhaven/dressing/basin-rim.json"
    )),
    // The overgrown tomb precinct in Wolfrun Woods' southern clearing (#1693): the monuments
    // kit's stone with the shrine kit's arch and flagstones, moss, ivy and undergrowth, and the
    // old-growth kit's hero trees, roots, ferns and floor scatter (#1706), composed
    // by `content/greyhaven/authoring/wolfrun_ruins.py`.
    include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../content/greyhaven/dressing/wolfrun-ruins.json"
    )),
    // Greyhaven Outpost's ground in the art direction (#1737): the meadow kit's grass and flower
    // drifts at the walls' feet, the verges, the yards and the brook's banks, the old-growth
    // kit's ferns in the shade, composed by `content/greyhaven/authoring/outpost_ground.py`.
    include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../content/greyhaven/dressing/outpost-ground.json"
    )),
    // Stillwater Lake's banks in the art direction (#1750): the meadow kit's wet fringe and bank
    // grass and small flower drifts, the old-growth kit's ferns in the bank trees' shade and
    // mossy stones at the water, composed by `content/greyhaven/authoring/stillwater_shore.py`.
    include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../content/greyhaven/dressing/stillwater-shore.json"
    )),
    // The cathedral conifer forests (#1302): the pines kit's old-growth giants, pole-stage and
    // young spruces and snags in irregular stands over the designed conifer and mixed forests,
    // with needle litter, fallen wood, ferns, bracken, moss and mossy stones on their floor,
    // composed by `examples/export-cathedral-forest.rs`.
    include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../content/greyhaven/dressing/cathedral-forest.json"
    )),
    WORKINGS,
];

/// The camps, stockades, watchtowers, quarry, jetty, graves, fields and reeds in the
/// `greyhaven-workings` and `greyhaven-marsh-plants` kits, and the last block-built houses, barns
/// and windmills in the kits that draw the others, composed offline by
/// `examples/export-workings-dressing.rs`.
const WORKINGS: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../content/greyhaven/dressing/workings.json"
));

/// Whether collider `id` keeps colliding as its prop's procedural shapes though the workings'
/// dressing stands over it: that art keeps to those shapes, and the collision generator
/// (`content/greyhaven/authoring/collision.py`) still reads them.
#[must_use]
pub fn keeps_drawn_shape(id: u32) -> bool {
    static OVER: LazyLock<BTreeSet<u32>> = LazyLock::new(|| {
        parse(&[WORKINGS])
            .expect("the workings' dressing is valid")
            .into_iter()
            .filter_map(|placed| placed.fallback_collider)
            .collect()
    });
    OVER.contains(&id)
}

fn greyhaven_sources(nature: &str) -> Vec<&str> {
    let mut sources: Vec<&str> = BEFORE_NATURE
        .into_iter()
        .chain([nature])
        .chain(AFTER_NATURE)
        .collect();
    // The terrain refinements' added dressing (#1598): the adopted ones' and a candidate's.
    for source in mmorpg_greyhaven::greyhaven_vale::world_changes::dressing_sources() {
        sources.push(source);
    }
    sources
}

/// The terrain refinements' changes to the committed placements (#1598), the adopted ones' and a
/// candidate's: the ones they take away go, and the ones over a collider they move (their
/// `collider` or `fallbackCollider`) or that they name move with it.
fn refinement_changes(mut placements: Vec<Placed>) -> Vec<Placed> {
    use mmorpg_greyhaven::greyhaven_vale::world_changes;
    let removed: BTreeSet<&str> = world_changes::removed_dressing().collect();
    placements.retain(|placed| !removed.contains(placed.id.as_str()));
    for placed in &mut placements {
        if let Some(by) = [placed.collider, placed.fallback_collider]
            .into_iter()
            .flatten()
            .find_map(world_changes::moved)
            .or_else(|| world_changes::moved_dressing(&placed.id))
        {
            placed.position = [0, 1, 2].map(|axis| placed.position[axis] + by[axis]);
        }
    }
    placements
}

/// Every kit that draws dressing, by its asset keys' prefix, with the static-scene fallback
/// ([`Kit`]) it hides while drawn, if it has one.
pub const KITS: [(&str, Option<Kit>); 11] = [
    ("greyhaven.nature.", Some(Kit::Nature)),
    ("limestone-rocks.kit.", Some(Kit::Limestone)),
    ("crag.kit.", Some(Kit::Crag)),
    // The ivy on climbable crags (#1195), drawn with the climbing kit's ladders and ropes.
    ("climbing.kit.", Some(Kit::Climbing)),
    ("settlement.props.", Some(Kit::SettlementProps)),
    ("outpost.kit.", Some(Kit::Outpost)),
    ("greyhaven.fort.", Some(Kit::Outpost)),
    ("greyhaven-meadow.kit.", None),
    ("river-stones.kit.", None),
    // The basin's ore veins (#917) stand on their own generated colliders.
    ("gatherables.kit.", None),
    // Camps, stockades, watchtowers, the quarry and what breaks or hurts.
    ("greyhaven-workings.kit.", Some(Kit::Workings)),
];

/// The gatherables kit's placed entries (asset-tooling#763): an ore vein and its spent look,
/// drawn through [`kit_placements`] and swapped by [`vein_slots`].
pub const GATHERABLE_ENTRIES: [&str; 2] = [
    "gatherables.kit.ore-vein",
    "gatherables.kit.ore-vein-depleted",
];

/// The ordinary placed kits (#683): every kit with no specialization of its own, whose entries
/// stand at their authored placements ([`kit_placements`]) or take their share of the zone's
/// mixed inventory ([`MixedPlacements`]), optionally hiding a static-scene stand-in once drawn. `placed-kits.json` registers them once; the native client's build, the WASM host
/// and the browser all read this one inventory, so adding such a kit is a data change plus
/// fetching its bundle, or committing it when only this game uses it (`kits/README.md`).
const PLACED_KITS: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/placed-kits.json"));

/// One ordinary placed kit from `placed-kits.json`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlacedKit {
    /// The kit's name, as the clients ask for it (`"den"`).
    pub name: &'static str,
    /// The bundle's directory under `web/public` (`kits/wolf-den.kit`); its last component,
    /// followed by `.`, prefixes the kit's asset keys.
    pub bundle: &'static str,
    /// The bundle's descriptor attachment, which declares the levels of detail.
    pub descriptor: &'static str,
    /// What the kit draws, for readers of the inventory.
    pub about: &'static str,
    /// Where the kit's placements come from.
    #[serde(default)]
    pub placement: KitPlacement,
    /// The static-scene fallback the kit hides once drawn (#1011), if it has one; the same
    /// [`Kit`] its entries' prefix names in [`KITS`].
    #[serde(default, rename = "standIn")]
    pub stand_in: Option<Kit>,
    /// Whether only a terrain candidate under review places it (#1598): an ordinary build
    /// has no placements of it.
    #[serde(default)]
    pub candidate: bool,
    /// The kit's placed entries.
    pub entries: Vec<&'static str>,
}

/// Where an ordinary placed kit's placements come from.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum KitPlacement {
    /// Its entries' authored dressing placements ([`kit_placements`]).
    #[default]
    Authored,
    /// Its entries' share of the zone's mixed inventory ([`MixedPlacements::of`]), which is
    /// derived once for every kit that draws from it (#1010).
    Mixed,
}

impl PlacedKit {
    /// The bundle's directory name (`wolf-den.kit`), its asset keys' prefix before the `.`.
    #[must_use]
    pub fn label(&self) -> &'static str {
        self.bundle.rsplit('/').next().unwrap_or(self.bundle)
    }

    /// Whether `asset` is one of this kit's keys.
    #[must_use]
    pub fn owns(&self, asset: &str) -> bool {
        asset
            .strip_prefix(self.label())
            .is_some_and(|rest| rest.starts_with('.'))
    }

    /// The kit's placements on `s`, whose mixed inventory is `mixed` ([`MixedPlacements::new`]).
    #[must_use]
    pub fn placements(&'static self, s: &Scenery, mixed: &MixedPlacements) -> Vec<Placement> {
        match self.placement {
            KitPlacement::Authored => kit_placements(s, &self.entries),
            KitPlacement::Mixed => mixed.of(&self.entries),
        }
    }
}

/// Every ordinary placed kit, in inventory order.
#[must_use]
pub fn placed_kits() -> &'static [PlacedKit] {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields, bound(deserialize = "'de: 'static"))]
    struct Inventory {
        kits: Vec<PlacedKit>,
    }
    static INVENTORY: LazyLock<Vec<PlacedKit>> = LazyLock::new(|| {
        serde_json::from_str::<Inventory>(PLACED_KITS)
            .expect("the placed-kit inventory is valid")
            .kits
    });
    &INVENTORY
}

/// The ordinary placed kit called `name`.
#[must_use]
pub fn placed_kit(name: &str) -> Option<&'static PlacedKit> {
    placed_kits().iter().find(|kit| kit.name == name)
}

/// The dressing format's version.
pub const VERSION: u32 = 1;

/// One area's dressing.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Dressing {
    pub version: u32,
    pub area: String,
    pub placements: Vec<Placed>,
}

/// One placed asset.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Placed {
    /// Persistent, unique across every area.
    pub id: String,
    /// The kit entry drawn.
    pub asset: String,
    /// The asset's origin (its foot) in units.
    pub position: [i32; 3],
    /// 65 536 per turn about +Y.
    pub yaw: u16,
    /// Per-axis scale in thousandths, before the turn.
    pub scale: [u16; 3],
    /// The collider generated from this placement's art, if it collides.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub collider: Option<u32>,
    /// Whether that collider climbs (#1195): `collision.py` carries it into the
    /// generated collision, which the zone's climbing reads. Without one it does not climb.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grip: Option<Grip>,
    /// Existing gameplay body hidden by this art, without generating or changing collision.
    /// Multiple composed modules may share one body. Presentation only.
    #[serde(
        default,
        rename = "fallbackCollider",
        skip_serializing_if = "Option::is_none"
    )]
    pub fallback_collider: Option<u32>,
    /// Cosmetic wear in 255ths, independent from the collider identity.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub wear: u8,
    /// Recipe scatter rooted on the existing floor, drawn only within 60 m.
    #[serde(
        default,
        rename = "groundDetail",
        skip_serializing_if = "std::ops::Not::not"
    )]
    pub ground_detail: bool,
    /// The distance class beyond which the placement is hidden; [`Cull::Far`] when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cull: Option<Cull>,
    /// A small lean after the turn, about the asset's own X then Z axis, 65 536 per turn (#1675):
    /// a loose rock settled at an angle. Level when absent. Presentation only.
    #[serde(default, skip_serializing_if = "is_level")]
    pub tilt: [i16; 2],
    /// Colour variation in percent of the art's own, one of [`crate::lod::TINTS`] (#1675); 0 when
    /// absent. Presentation only.
    #[serde(default, skip_serializing_if = "is_untinted")]
    pub tint: i8,
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if"
)]
fn is_level(tilt: &[i16; 2]) -> bool {
    *tilt == [0, 0]
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if"
)]
fn is_untinted(tint: &i8) -> bool {
    *tint == 0
}

/// A placement's climbable or sheer setting (#1195).
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Grip {
    /// Rough rock: its collider climbs.
    Rock,
    /// Sheer rock: its collider does not climb.
    Sheer,
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if"
)]
fn is_zero(wear: &u8) -> bool {
    *wear == 0
}

impl Placed {
    /// The asset-to-world transform, metres.
    #[must_use]
    pub fn frame(&self) -> Affine {
        let [x, y, z] = self
            .position
            .map(|units| f64::from(units) / f64::from(UNITS_PER_METRE));
        let [sx, sy, sz] = self.scale.map(|permille| f64::from(permille) / 1_000.);
        let turn = |steps: f64| steps / 65_536. * std::f64::consts::TAU;
        let [pitch, roll] = self.tilt.map(|steps| turn(f64::from(steps)));
        compose(&[
            translate(x, y, z),
            ry(turn(f64::from(self.yaw))),
            rx(pitch),
            rz(roll),
            scale(sx, sy, sz),
        ])
    }

    /// The kit that draws the asset, by its key's prefix.
    #[must_use]
    pub fn kit(&self) -> Option<Kit> {
        kit(&self.asset)
    }

    /// The placement drawn in `frame`, the drawn scale being the largest axis'.
    fn placement(&'static self, frame: Affine, cull: Cull) -> Placement {
        Placement {
            entry: self.asset.as_str(),
            model: matrix(frame),
            scale: self
                .scale
                .into_iter()
                .map(|permille| f64::from(permille) / 1_000.)
                .fold(0., f64::max),
            cull,
            tint: self.tint,
        }
    }
}

/// The fallback [`Kit`] of the kit that draws `asset`, by its key's prefix.
#[must_use]
pub fn kit(asset: &str) -> Option<Kit> {
    KITS.iter()
        .find(|(prefix, _)| asset.starts_with(prefix))
        .and_then(|(_, kit)| *kit)
}

/// Whether a kit in [`KITS`] or an ordinary placed kit ([`placed_kits`]) draws `asset`.
#[must_use]
pub fn drawn(asset: &str) -> bool {
    KITS.iter().any(|(prefix, _)| asset.starts_with(prefix))
        || placed_kits().iter().any(|kit| kit.owns(asset))
}

/// Parses and validates dressing files: the known version, unique IDs and colliders, a known
/// kit for every asset and non-zero scales.
///
/// # Errors
///
/// For malformed or invalid dressing.
pub fn parse(sources: &[&str]) -> Result<Vec<Placed>, String> {
    let mut placements = Vec::new();
    for source in sources {
        let dressing: Dressing =
            serde_json::from_str(source).map_err(|error| format!("dressing: {error}"))?;
        if dressing.version != VERSION {
            return Err(format!(
                "{}: unknown dressing version {}",
                dressing.area, dressing.version
            ));
        }
        placements.extend(dressing.placements);
    }
    // Hashed, not ordered: thousands of long names with long common beginnings (#1919).
    let mut ids = HashSet::with_capacity(placements.len());
    // The placements sharing a collider collide as one mesh (a fence's modules, #683): they
    // climb one way.
    let mut grips = BTreeMap::new();
    for placed in &placements {
        if !ids.insert(placed.id.as_str()) {
            return Err(format!("dressing {} is placed twice", placed.id));
        }
        if let Some(id) = placed.collider
            && *grips.entry(id).or_insert(placed.grip) != placed.grip
        {
            return Err(format!("{}: its collider climbs two ways", placed.id));
        }
        if placed.grip.is_some() && placed.collider.is_none() {
            return Err(format!("{}: a grip without a collider", placed.id));
        }
        if !drawn(&placed.asset) {
            return Err(format!("{}: no kit draws {}", placed.id, placed.asset));
        }
        if placed.scale.contains(&0) {
            return Err(format!("{}: zero scale", placed.id));
        }
    }
    Ok(placements)
}

#[cfg(not(all(target_arch = "wasm32", feature = "fetched-nature-dressing")))]
static GREYHAVEN_PLACED: LazyLock<Vec<Placed>> = LazyLock::new(|| {
    parse(&greyhaven_sources(include_str!(
        "../../../content/greyhaven/dressing/nature.json"
    )))
    .map(refinement_changes)
    .expect("committed Greyhaven dressing is valid")
});

#[cfg(all(target_arch = "wasm32", feature = "fetched-nature-dressing"))]
static GREYHAVEN_PLACED: OnceLock<Vec<Placed>> = OnceLock::new();

/// Installs the authored nature placements before the browser derives its static world.
///
/// # Errors
///
/// The source is not valid UTF-8 dressing or placements have already been installed.
#[cfg(all(target_arch = "wasm32", feature = "fetched-nature-dressing"))]
pub fn seed_nature(bytes: &[u8]) -> Result<(), String> {
    let nature = std::str::from_utf8(bytes).map_err(|error| error.to_string())?;
    let placements = refinement_changes(parse(&greyhaven_sources(nature))?);
    GREYHAVEN_PLACED
        .set(placements)
        .map_err(|_| "Greyhaven dressing has already been installed".to_owned())
}

/// Every committed placement, whichever scenery shows it.
#[must_use]
pub fn committed() -> &'static [Placed] {
    #[cfg(not(all(target_arch = "wasm32", feature = "fetched-nature-dressing")))]
    {
        &GREYHAVEN_PLACED
    }
    #[cfg(all(target_arch = "wasm32", feature = "fetched-nature-dressing"))]
    {
        GREYHAVEN_PLACED
            .get()
            .expect("the browser installs Greyhaven dressing before building scenery")
    }
}

/// The placements of every dressed zone whose asset key starts with `prefix`: Greyhaven's in
/// file order, then the others' ([`zone_placed`]; in a browser those it has installed).
pub fn with_prefix(prefix: &str) -> impl Iterator<Item = &'static Placed> {
    committed()
        .iter()
        .chain(ZONE_DRESSING.iter().flat_map(|slot| zone_placed(slot.zone)))
        .filter(move |placed| placed.asset.starts_with(prefix))
}

/// Every placement on `s`: Greyhaven Vale's, another terrain zone's own
/// ([`zone_placed`]), none in a flat zone.
#[must_use]
pub fn placed(s: &Scenery) -> &'static [Placed] {
    if s.greyhaven() {
        committed()
    } else {
        s.terrain_zone().map_or(&[], zone_placed)
    }
}

/// A terrain zone other than Greyhaven with its own dressing (#2102): its files under
/// `content/<zone>/dressing/`, in placement order. Greyhaven's are [`committed`]; adding a
/// zone's dressing is an entry here and its files.
struct ZoneDressing {
    zone: TerrainZone,
    placed: OnceLock<Vec<Placed>>,
    /// The kits over its built sites' collision (#2118), once the placements are there.
    stand_ins: OnceLock<StandIns>,
}

static ZONE_DRESSING: [ZoneDressing; 1] = [ZoneDressing {
    zone: TerrainZone::Isendale,
    placed: OnceLock::new(),
    stand_ins: OnceLock::new(),
}];

/// A dressed zone's files, embedded where the client does not fetch them.
#[cfg(not(all(target_arch = "wasm32", feature = "fetched-nature-dressing")))]
fn embedded_zone_sources(zone: TerrainZone) -> &'static [&'static str] {
    // Isendale's nature placements (boulders, the surroundings' trees), then its taiga, floor
    // and waterside cover (#2102), then its built sites (#2118).
    const ISENDALE: [&str; 3] = [
        include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../content/isendale/dressing/nature.json"
        )),
        include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../content/isendale/dressing/cathedral-forest.json"
        )),
        include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../content/isendale/dressing/sites.json"
        )),
    ];
    match zone {
        TerrainZone::Isendale => &ISENDALE,
        TerrainZone::Greyhaven => &[],
    }
}

/// The file names of `zone`'s dressing under `content/<zone>/dressing/` that a client fetches
/// ([`seed_zone`]), in placement order. Greyhaven's others are embedded in every client.
#[must_use]
pub fn zone_files(zone: TerrainZone) -> &'static [&'static str] {
    match zone {
        TerrainZone::Isendale => &["nature.json", "cathedral-forest.json", "sites.json"],
        TerrainZone::Greyhaven => &["nature.json"],
    }
}

/// The placements of terrain zone `zone`'s own dressing (#2102), parsed once. Empty for a zone
/// without its own dressing and in a browser until `seed_zone` installs the fetched files.
#[must_use]
pub fn zone_placed(zone: TerrainZone) -> &'static [Placed] {
    let Some(slot) = ZONE_DRESSING.iter().find(|slot| slot.zone == zone) else {
        return &[];
    };
    #[cfg(not(all(target_arch = "wasm32", feature = "fetched-nature-dressing")))]
    {
        slot.placed.get_or_init(|| {
            parse(embedded_zone_sources(zone)).expect("committed zone dressing is valid")
        })
    }
    #[cfg(all(target_arch = "wasm32", feature = "fetched-nature-dressing"))]
    {
        slot.placed.get().map_or(&[], Vec::as_slice)
    }
}

/// Installs a browser's fetched dressing of zone `directory` (`zone_files`' bytes, in order)
/// before it derives that zone's static world.
///
/// # Errors
///
/// An unknown zone, files that are not valid UTF-8 dressing, or dressing already installed.
#[cfg(all(target_arch = "wasm32", feature = "fetched-nature-dressing"))]
pub fn seed_zone(directory: &str, files: &[&[u8]]) -> Result<(), String> {
    let zone = TerrainZone::named(directory).ok_or_else(|| format!("no zone {directory}"))?;
    let slot = ZONE_DRESSING.iter().find(|slot| slot.zone == zone);
    let Some(slot) = slot else {
        // Greyhaven's nature completes its embedded dressing.
        return seed_nature(&files.concat());
    };
    let sources = files
        .iter()
        .map(|bytes| std::str::from_utf8(bytes).map_err(|error| error.to_string()))
        .collect::<Result<Vec<_>, _>>()?;
    slot.placed
        .set(parse(&sources)?)
        .map_err(|_| format!("{directory}'s dressing has already been installed"))
}

/// The placements `kit` draws on `s`, in file order.
#[must_use]
pub fn placements(s: &Scenery, kit: Kit) -> Vec<Placement> {
    placements_of(s, &[kit])
}

/// The placements any of `kits` draws on `s`, in file order.
#[must_use]
pub fn placements_of(s: &Scenery, kits: &[Kit]) -> Vec<Placement> {
    placed(s)
        .iter()
        .filter(|placed| placed.kit().is_some_and(|kit| kits.contains(&kit)))
        .map(|p| p.placement(p.frame(), p.cull.unwrap_or(Cull::Far)))
        .collect()
}

/// Cosmetic ground dressing belonging to the supplied bundle entries. No gameplay body is created.
#[must_use]
pub fn ground_details(s: &Scenery, entries: &'static [&'static str]) -> Vec<Placement> {
    let grid = s.terrain_grid(crate::TERRAIN_STEP_UNITS);
    let roads = mmorpg_scenery::RoadBounds::new(&s.roads);
    placed(s)
        .iter()
        .filter(|p| p.ground_detail && entries.contains(&p.asset.as_str()))
        .filter(|p| {
            let at = [p.position[0], p.position[2]];
            !roads.within(at, 250)
                && s.water_distance(at) > 250
                && s.farmland().iter().all(|field| field.distance(at) > 200)
        })
        .map(|p| {
            let mut frame = p.frame();
            frame.t[1] += crate::terrain::surface(&grid, frame.t[0], frame.t[2]);
            p.placement(frame, Cull::Scatter)
        })
        .collect()
}

/// The placements of the supplied bundle `entries` on `s` that stand at their authored height,
/// not as ground detail: every ordinary placed kit's ([`PlacedKit::placements`]) and the ore veins'.
#[must_use]
pub fn kit_placements(s: &Scenery, entries: &'static [&'static str]) -> Vec<Placement> {
    placed(s)
        .iter()
        .filter(|p| !p.ground_detail && entries.contains(&p.asset.as_str()))
        .map(|p| p.placement(p.frame(), p.cull.unwrap_or(Cull::Far)))
        .collect()
}

/// The meadow kit's ground details the field does not grow: its flowers (#1760).
fn meadow_cards(s: &Scenery) -> Vec<Placement> {
    let mut cards = ground_details(s, &crate::terrain_patch::MEADOW_ENTRIES);
    cards.retain(|card| !crate::grass::GRASS_CARDS.contains(&card.entry));
    cards
}

/// A zone's mixed placement inventory (#1010): the nature bundle's trees, bushes and limestone
/// rocks, the stones along the watercourses, then the meadow's and the river's ground details,
/// derived once. The nature, limestone, river and meadow kits each draw the placements of
/// their own entries from it ([`Self::of`]); the native client draws the parts in its own
/// library order.
#[derive(Clone, Debug, PartialEq)]
pub struct MixedPlacements {
    /// [`crate::nature::placements`].
    pub nature: Vec<Placement>,
    /// [`crate::river::placements`].
    pub river: Vec<Placement>,
    /// [`ground_details`] of the meadow's entries but its grass cards, which the grass field
    /// grows instead (#1760, [`crate::grass::GRASS_CARDS`]), then the river's.
    pub ground_details: Vec<Placement>,
}

impl MixedPlacements {
    /// Derives `s`'s mixed inventory.
    #[must_use]
    pub fn new(s: &Scenery) -> Self {
        let mut ground = meadow_cards(s);
        ground.extend(ground_details(s, &crate::river::ENTRIES));
        Self {
            nature: crate::nature::placements(s),
            river: crate::river::placements(s),
            ground_details: ground,
        }
    }

    /// Every placement, in inventory order.
    pub fn iter(&self) -> impl Iterator<Item = &Placement> {
        self.nature
            .iter()
            .chain(&self.river)
            .chain(&self.ground_details)
    }

    /// The placements of `entries`, in inventory order.
    #[must_use]
    pub fn of(&self, entries: &[&str]) -> Vec<Placement> {
        self.iter()
            .filter(|placement| entries.contains(&placement.entry))
            .copied()
            .collect()
    }
}
/// For each of the zone's ore veins (#917) in wire order, the indices of its full and its spent
/// look in [`kit_placements`] of [`GATHERABLE_ENTRIES`] on `s`: the placements standing at the
/// vein's centre. A client hides one of the two by the projection's spent veins. A zone built of
/// sites (#2118) lists its veins in wire order in its dressing, as its site file does.
#[must_use]
pub fn vein_slots(s: &Scenery) -> Vec<[usize; 2]> {
    let drawn: Vec<&Placed> = placed(s)
        .iter()
        .filter(|p| !p.ground_detail && GATHERABLE_ENTRIES.contains(&p.asset.as_str()))
        .collect();
    let slot = |at: [i32; 2], entry: &str| {
        drawn
            .iter()
            .position(|p| p.asset == entry && [p.position[0], p.position[2]] == at)
            .expect("every ore vein has its full and spent placements")
    };
    let veins = if s.greyhaven() {
        mmorpg_greyhaven::greyhaven_vale::ore::VEINS.to_vec()
    } else {
        drawn
            .iter()
            .filter(|placed| placed.asset == GATHERABLE_ENTRIES[0])
            .map(|placed| [placed.position[0], placed.position[2]])
            .collect()
    };
    veins
        .into_iter()
        .map(|at| {
            [
                slot(at, GATHERABLE_ENTRIES[0]),
                slot(at, GATHERABLE_ENTRIES[1]),
            ]
        })
        .collect()
}

/// Whether collider `id` on `s` is generated from a placement whose kit has no stand-in
/// ([`KITS`] or [`placed_kits`]): its art is always what shows, so the collider's own surface is never drawn.
#[must_use]
pub fn own_collider(s: &Scenery, id: u32) -> bool {
    static OWN: LazyLock<BTreeSet<u32>> = LazyLock::new(|| {
        committed()
            .iter()
            .filter(|placed| placed.kit().is_none())
            .filter_map(|placed| placed.collider)
            .collect()
    });
    // Indexed from the committed placements like [`stand_in`], not a hand-kept ID list.
    s.greyhaven() && OWN.get(&id).is_some()
}

/// The distinct assets `kit` draws on `s`, sorted.
#[must_use]
pub fn assets(s: &Scenery, kit: Kit) -> Vec<&'static str> {
    placed(s)
        .iter()
        .filter(|placed| placed.kit() == Some(kit))
        .map(|placed| placed.asset.as_str())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

/// The kit that stands over each collider.
type StandIns = BTreeMap<u32, Option<Kit>>;

/// What `placed` stands over, the first placement on a collider counting. Indexed once: tens of
/// thousands of placements, looked up for every collider.
fn stand_ins(placed: &[Placed]) -> StandIns {
    let mut kits = BTreeMap::new();
    for placed in placed {
        for collider in [placed.collider, placed.fallback_collider]
            .into_iter()
            .flatten()
        {
            kits.entry(collider).or_insert_with(|| placed.kit());
        }
    }
    kits
}

/// The kit whose art stands over collider `id` on `s`: the collider's own surface is then
/// only its stand-in while that kit is not drawn.
#[must_use]
pub fn stand_in(s: &Scenery, id: u32) -> Option<Kit> {
    static GREYHAVEN: LazyLock<StandIns> = LazyLock::new(|| stand_ins(committed()));
    let over = if s.greyhaven() {
        &*GREYHAVEN
    } else {
        let zone = s.terrain_zone()?;
        let slot = ZONE_DRESSING.iter().find(|slot| slot.zone == zone)?;
        let placed = zone_placed(zone);
        // A browser asks before it has the zone's files.
        if placed.is_empty() {
            return None;
        }
        // Another zone's stand-ins are its few built sites' (#2118).
        slot.stand_ins.get_or_init(|| {
            let mut over = stand_ins(placed);
            over.retain(|&collider, _| mmorpg_greyhaven::site::owns(collider));
            over
        })
    };
    over.get(&id).copied().flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn greyhaven_dressing_stands_over_its_generated_collision() {
        mmorpg_greyhaven::install();
        let s = mmorpg_scenery::greyhaven_vale_scenery();
        let definition = mmorpg_greyhaven::greyhaven_vale::greyhaven_vale_definition();
        let placed = placed(&s);
        assert!(!placed.is_empty());
        let mut seen = BTreeSet::new();
        for p in placed {
            let Some(id) = p.collider else { continue };
            // Placements sharing a collider (a fence's modules) are one mesh at the first one.
            if !seen.insert(id) {
                continue;
            }
            // Placed over a structure's box (#683), its collision is no drawn surface.
            let drawn_over = mmorpg_greyhaven::greyhaven_vale::drawn_over(id);
            let mesh = s
                .collision_surfaces
                .iter()
                .chain(definition.static_meshes())
                .find(|mesh| mesh.id == id)
                .unwrap_or_else(|| panic!("{} has no collider {id}", p.id));
            assert_eq!(
                drawn_over,
                !s.collision_surfaces.iter().any(|mesh| mesh.id == id),
                "{}",
                p.id
            );
            // The generated mesh sits at the placement.
            assert_eq!(mesh.position, p.position, "{}", p.id);
        }
    }

    #[test]
    fn ordinary_placed_kits_own_their_entries_and_are_placed() {
        mmorpg_greyhaven::install();
        use crate::{nature, river, terrain_patch::MEADOW_ENTRIES};
        let s = mmorpg_scenery::greyhaven_vale_scenery();
        let mixed = MixedPlacements::new(&s);
        let kits = placed_kits();
        // The Sunken Shrine (#431): every one of the kit's 14 modules, 40 placed with the
        // sealed vault's (#1019, #683): Greyhaven ground 4 (#1598) takes away the east row of
        // floor slabs and its shells (three slabs and a shell) with the plaza's east edge. The
        // Wolfrun ruins (#1693) add its arch and a pillar's stump.
        let shrine = placed_kit("shrine").unwrap();
        assert_eq!(shrine.entries.len(), 14);
        assert_eq!(shrine.placements(&s, &mixed).len(), 40 + 2);
        for kit in kits {
            assert!(
                kit.entries.iter().all(|entry| kit.owns(entry)),
                "{}",
                kit.name
            );
            assert!(
                kit.entries
                    .iter()
                    .all(|entry| drawn(entry) && self::kit(entry) == kit.stand_in),
                "{}",
                kit.name
            );
            // A kit only a terrain candidate places (#1598) has placements in a candidate build.
            let candidate_build = mmorpg_greyhaven::greyhaven_vale::candidate::embedded();
            assert!(
                (kit.candidate && !candidate_build) || !kit.placements(&s, &mixed).is_empty(),
                "{} is placed",
                kit.name
            );
        }
        // The mixed kits draw exactly the entries their derivation places, and with the nature
        // kit they draw the whole mixed inventory.
        let entries = |name| &placed_kit(name).unwrap().entries[..];
        assert_eq!(entries("river"), river::ENTRIES);
        assert_eq!(entries("meadow"), MEADOW_ENTRIES);
        let drawn: usize = kits
            .iter()
            .filter(|kit| kit.placement == KitPlacement::Mixed)
            .map(|kit| kit.placements(&s, &mixed).len())
            .sum();
        assert_eq!(
            drawn + mixed.of(&nature::ENTRIES).len(),
            mixed.iter().count()
        );
    }

    /// Isendale draws its own dressing (#2102): its taiga's full-size trees stand over its land's
    /// trunk colliders, nothing it adds collides, and its scenery reads it.
    #[test]
    fn isendale_draws_its_own_dressing_over_its_trunks() {
        mmorpg_greyhaven::install();
        let zone = TerrainZone::Isendale;
        let s = mmorpg_scenery::scenery_for_zone(zone.id());
        let placed = placed(&s);
        assert!(std::ptr::eq(placed, zone_placed(zone)));
        assert!(placed.len() > 10_000, "{} placements", placed.len());
        let mut undrawn: BTreeSet<u32> = zone
            .content()
            .definition()
            .colliders()
            .iter()
            .map(|collider| collider.id)
            .filter(|id| mmorpg_greyhaven::land::ids::REGION_TREES.contains(id))
            .collect();
        for p in placed {
            assert!(p.collider.is_none(), "{} adds a collider", p.id);
            if let Some(id) = p.fallback_collider {
                // The built sites' kits stand over their own collision (#2118).
                if mmorpg_greyhaven::site::owns(id) {
                    assert!(p.kit().is_some(), "{} has no kit", p.id);
                    continue;
                }
                assert!(
                    undrawn.remove(&id),
                    "{} references missing or already drawn trunk {id}",
                    p.id
                );
            }
        }
        assert!(undrawn.is_empty(), "undrawn trunks: {undrawn:?}");
        assert!(!placed.iter().any(|p| p.asset == crate::nature::BROADLEAF));
    }

    #[test]
    fn invalid_dressing_is_refused() {
        let one = |body: &str| format!(r#"{{"version": 1, "area": "a", "placements": [{body}]}}"#);
        let rock = r#"{"id": "a", "asset": "crag.kit.outcrop-spire", "position": [0, 0, 0], "yaw": 0, "scale": [1000, 1000, 1000]}"#;
        assert!(parse(&[&one(rock)]).is_ok());
        assert!(parse(&[&one(&format!("{rock}, {rock}"))]).is_err());
        assert!(
            parse(&[&one(
                &rock.replace("crag.kit.outcrop-spire", "shrine.kit.altar")
            )])
            .is_ok()
        );
        assert!(parse(&[&one(&rock.replace("crag.kit.", "nowhere."))]).is_err());
        assert!(parse(&[&one(&rock.replace("[1000, 1000, 1000]", "[0, 1000, 1000]"))]).is_err());
        assert!(parse(&[&one(rock).replace("\"version\": 1", "\"version\": 2")]).is_err());
    }
}
