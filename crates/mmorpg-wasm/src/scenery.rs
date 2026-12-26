//! Presentation scenery for the browser's `SceneryProvider`.
//!
//! The export (format [`SCENERY_FORMAT`]) keeps the presentation schema outside `mmorpg-core`. The
//! browser reads it through the `SceneryExport` handle (#1085): small metadata as JSON
//! ([`SceneryExport::metadata_json`]) and every bulk field (terrain heights and biomes, prop
//! records, structures) as a typed array, so decoding creates nothing per terrain sample. Its
//! scenery fields are the fingerprint's input; the native world reference receives those
//! fields and the derived minimap together as JSON. This maps the hosted content's
//! `mmorpg-scenery` value, the same one
//! the native client draws, onto that format:
//!
//! - **terrain**: [`Scenery::terrain_grid`] every [`TERRAIN_STEP_UNITS`]
//!   over the region round its boundary walls (#810), with one biome ID per sample, and **farTerrain**: the
//!   same relief every [`FAR_TERRAIN_STEP_UNITS`] over 400 m beyond it for a coarse
//!   ring of distant mountains around it. The browser renderer has no vertex
//!   colours, so clients draw one surface per biome in its base colour;
//! - **props**: a kind table (`propKinds`, [`PropKind::name`]) and one
//!   compact record per scenery prop: `[kind, x, feetY, z, yaw,
//!   scalePermille, halfX, halfY, halfZ]` in units. The feet stand on the
//!   relief; `yaw` is the prop's `u16` yaw and the half extents its
//!   ground-level body box before yaw. Clients build a model per kind
//!   around that anchor;
//! - **structures**: for every prop that visualises a core collider, the
//!   prop index and the exact collider box (centre and half extents), so
//!   clients draw buildings where physics has them;
//! - **roads** (centre lines and visual half width), **water** and the
//!   core's named **areas**.
//!
//! Compact records keep the payload lean: about 0.3 MB for the vale's
//! ~4 200 props and both terrain grids.
//!
//! [`relief_at`] answers from the same `Scenery::height_at`, so browser and
//! native units stand on the same ground. None of this is gameplay: the
//! local zone host (`mmorpg-local-host`, re-exported as [`crate::host`]) never links it, and network hosts never
//! link `mmorpg-scenery`.

use std::sync::{
    Arc, Mutex, OnceLock, PoisonError,
    atomic::{AtomicU32, Ordering},
};
use strum::VariantArray;

use mmorpg_core::{
    PLAYER_HALF_EXTENTS_UNITS, StaticCollider, UNITS_PER_METRE, ZoneAreas, ZoneContent, ZoneId,
};
use mmorpg_greyhaven::{content_for_zone, seam_test};
use mmorpg_presentation::minimap::{MapBounds, MinimapLayers};
use mmorpg_scenery::{PropKind, Scenery, SceneryBuild, TerrainGrid, scenery_for_zone};
use serde::Serialize;

/// The zone the page presents (#145): Greyhaven Vale (zone 1, the local zone host's) until an
/// online session follows a redirect notice into another zone. Presentation only: the local
/// zone host never reads it.
static PRESENTED_ZONE: AtomicU32 = AtomicU32::new(1);

/// The zone the page presents.
#[must_use]
pub fn presented_zone() -> ZoneId {
    ZoneId::new(PRESENTED_ZONE.load(Ordering::Relaxed))
}

/// Presents `zone` from now on; every later presentation export describes its content.
pub fn present_zone(zone: ZoneId) {
    PRESENTED_ZONE.store(zone.get(), Ordering::Relaxed);
}

/// One value per presentable content (Greyhaven Vale, the two Seam Test zones, the depths and the
/// combat sandbox), each built once, for the presented zone.
pub(crate) struct PerZone<T>([OnceLock<T>; 5]);

impl<T> PerZone<T> {
    pub(crate) const fn new() -> Self {
        Self([const { OnceLock::new() }; 5])
    }

    pub(crate) fn get(&self, init: impl FnOnce(ZoneId) -> T) -> &T {
        let zone = presented_zone();
        self.slot(zone).get_or_init(|| init(zone))
    }

    /// The presented zone's value if it was built or seeded, without building it.
    pub(crate) fn peek(&self) -> Option<&T> {
        self.slot(presented_zone()).get()
    }

    /// Seeds the presented zone's value; false (nothing changed) once it was built or seeded.
    pub(crate) fn seed(&self, value: T) -> bool {
        self.slot(presented_zone()).set(value).is_ok()
    }

    fn slot(&self, zone: ZoneId) -> &OnceLock<T> {
        &self.0[content_slot(zone)]
    }
}

/// Which presentable content `zone` shows: 0 Greyhaven Vale (every zone without its own), then
/// the two Seam Test zones, the depths and the combat sandbox.
fn content_slot(zone: ZoneId) -> usize {
    match zone {
        seam_test::WEST_ZONE => 1,
        seam_test::EAST_ZONE => 2,
        depths if mmorpg_greyhaven::redbrand_depths::is_depths_zone(depths) => 3,
        mmorpg_core::sandbox::ZONE_ID => 4,
        _ => 0,
    }
}

/// Whether `zone` shows Greyhaven Vale's scenery ([`Scenery::greyhaven`]), known without building
/// it: the selection screen's lighting asks on its first frame, long before the scenery is
/// built in steps (#1919).
#[must_use]
pub fn greyhaven_zone(zone: ZoneId) -> bool {
    content_slot(zone) == 0
}

/// Whether the presented zone shows Greyhaven Vale's scenery, without building it.
#[must_use]
pub fn presented_greyhaven() -> bool {
    greyhaven_zone(presented_zone())
}

/// The content of the presented zone, which names and sizes its units.
#[must_use]
pub fn presented_content() -> Arc<ZoneContent> {
    content_for_zone(presented_zone())
}

pub const SCENERY_FORMAT: &str = "mmorpg.scenery";
/// Where this export's props and terrain come from.
pub const SCENERY_SOURCE: &str = "mmorpg-scenery";
/// Far ring sample spacing: 20 m, 231 × 179 samples over [`mmorpg_scenery::FAR_TERRAIN_BOUNDS`].
pub use mmorpg_scenery::grid_cache::FAR_TERRAIN_STEP_UNITS;
/// Terrain sample spacing: 4 m, 951 × 691 samples over [`mmorpg_scenery::TERRAIN_BOUNDS`].
pub use mmorpg_scenery::grid_cache::TERRAIN_STEP_UNITS;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SceneryExport {
    pub format: &'static str,
    pub source: &'static str,
    /// Decimal `u64`, so JavaScript never rounds it.
    pub content_revision: String,
    /// Presentation-only identity; mask edits do not change gameplay content.
    pub presentation_fingerprint: String,
    pub units_per_metre: i32,
    /// The player collision box from core, so clients place feet correctly.
    pub player_half_extents: [i32; 3],
    pub terrain: Terrain,
    pub far_terrain: Terrain,
    pub biomes: Vec<Biome>,
    /// Prop kind names; a record's first field indexes this table.
    pub prop_kinds: Vec<&'static str>,
    pub props: Vec<PropRecord>,
    pub structures: Vec<Structure>,
    pub roads: Vec<RoadExport>,
    pub water: Vec<Water>,
    pub areas: Vec<AreaExport>,
    /// Derived from the placements already covered by the fingerprint.
    #[serde(skip)]
    minimap: MinimapExport,
}

#[derive(Clone, Debug, Serialize)]
struct MinimapExport {
    #[serde(flatten)]
    bounds: MapBounds,
    #[serde(flatten)]
    layers: MinimapLayers,
}

impl MinimapExport {
    fn new(scenery: &Scenery) -> Self {
        // The Vale, the farmland south of it (#424), the highlands north of it (#425)
        // and the wetlands east of it (#426).
        let bounds = MapBounds {
            min: [-212.0, -636.0],
            max: [636.0, 644.0],
        };
        Self {
            bounds,
            layers: MinimapLayers::for_image(scenery, bounds),
        }
    }
}

/// A regular height grid. Sample `(column, row)` lies at
/// `origin_xz + step × (column, row)`; arrays are row-major (Z outer).
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Terrain {
    pub origin_xz: [i32; 2],
    pub step: i32,
    pub columns: u32,
    pub rows: u32,
    /// Presentation height per sample in units.
    pub heights: Vec<i32>,
    /// Biome ID per sample.
    pub biomes: Vec<u8>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Biome {
    pub id: u8,
    pub name: &'static str,
    pub color: String,
}

/// `[kind, x, feetY, z, yaw, scalePermille, halfX, halfY, halfZ]` in units.
pub type PropRecord = [i32; 9];

/// A prop that visualises a core collider, with that collider's exact box.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Structure {
    /// Index into `props`.
    pub prop: u32,
    pub collider_id: u32,
    pub center: [i32; 3],
    pub half_extents: [i32; 3],
}

/// A road surface along a core centre line.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RoadExport {
    pub name: &'static str,
    pub half_width: i32,
    pub points: Vec<[i32; 2]>,
}

/// A flat elliptical water surface.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Water {
    pub center_xz: [i32; 2],
    pub radii_xz: [i32; 2],
    pub surface_y: i32,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AreaExport {
    pub id: u32,
    pub name: String,
    pub min_xz: [i32; 2],
    pub max_xz: [i32; 2],
}

/// Each area's rectangle for the scene (inclusive): in Greyhaven the ground it was designed
/// round, which the Outpost's shelter and the region art follow, not its traced outline
/// (#1063); elsewhere its bounding box.
pub fn area_exports(areas: &ZoneAreas) -> Vec<AreaExport> {
    let greyhaven = areas == mmorpg_greyhaven::greyhaven_vale::areas();
    areas
        .areas()
        .iter()
        .map(|area| {
            let footprint = greyhaven
                .then(|| mmorpg_greyhaven::greyhaven_vale::footprint(area.id()))
                .flatten();
            let (min_xz, max_xz) = footprint.map_or((area.min_xz(), area.max_xz()), |bounds| {
                (bounds.min, bounds.max.map(|value| value - 1))
            });
            AreaExport {
                id: area.id().get(),
                name: area.name().to_owned(),
                min_xz,
                max_xz,
            }
        })
        .collect()
}

/// The areas of the presented content.
pub fn hosted_areas() -> &'static ZoneAreas {
    static AREAS: PerZone<ZoneAreas> = PerZone::new();
    AREAS.get(|zone| content_for_zone(zone).areas().clone())
}

/// The presentation scenery of the presented content, built once per zone.
static SCENERY: PerZone<Scenery> = PerZone::new();

/// The presentation scenery of the presented content, built once per zone (or in steps,
/// [`advance_hosted_scenery`]).
pub fn hosted_scenery() -> &'static Scenery {
    SCENERY.get(scenery_for_zone)
}

/// The build [`advance_hosted_scenery`] steps, and the zone it builds.
static STEPPED: Mutex<Option<(ZoneId, SceneryBuild)>> = Mutex::new(None);

/// One step of the presented zone's [`hosted_scenery`] (`SceneryBuild`, #855): Greyhaven's base
/// scatter, then its hosted content, then its layout, so the page yields between them. True once
/// the scenery is built; the same scenery `scenery_for_zone` builds in one go.
pub fn advance_hosted_scenery() -> bool {
    if SCENERY.peek().is_some() {
        return true;
    }
    let zone = presented_zone();
    let mut stepped = STEPPED.lock().unwrap_or_else(PoisonError::into_inner);
    if stepped
        .as_ref()
        .is_none_or(|(building, _)| *building != zone)
    {
        *stepped = Some((zone, SceneryBuild::default()));
    }
    let Some(scenery) = stepped.as_mut().and_then(|(_, build)| build.advance(zone)) else {
        return false;
    };
    *stepped = None;
    // A scenery built meanwhile is the same one.
    let _ = SCENERY.seed(scenery);
    true
}

pub fn terrain_grid_cache() -> Vec<u8> {
    mmorpg_scenery::grid_cache::encode(hosted_scenery())
}

pub fn seed_terrain_grids(bytes: &[u8]) -> bool {
    mmorpg_scenery::grid_cache::seed(hosted_scenery(), bytes)
}

/// Presentation relief at `(x, z)` in units; clients raise units by it.
#[must_use]
pub fn relief_at(x: i32, z: i32) -> i32 {
    hosted_scenery().height_at(x, z)
}

#[must_use]
pub fn hosted_export() -> SceneryExport {
    // The presented content's definition, which `crate::host` also loads for Greyhaven Vale;
    // the scenery was derived from the same colliders.
    let content = presented_content();
    // Greyhaven's structures that collide as they are drawn (#683) stand at their placements.
    export(
        hosted_scenery(),
        &mmorpg_scenery::placements_for_zone(presented_zone(), content.definition().colliders()),
        hosted_areas(),
    )
}

/// The presented content's export, built once per zone.
#[must_use]
pub fn hosted_scenery_export() -> &'static SceneryExport {
    static EXPORT: PerZone<SceneryExport> = PerZone::new();
    EXPORT.get(|_| hosted_export())
}

/// The complete export as one JSON document for the native world reference.
#[must_use]
pub fn hosted_scenery_json() -> &'static str {
    static JSON: PerZone<String> = PerZone::new();
    JSON.get(|_| reference_scenery_json(hosted_scenery_export()))
}

fn reference_scenery_json(scenery: &SceneryExport) -> String {
    #[derive(Serialize)]
    struct ReferenceExport<'a> {
        #[serde(flatten)]
        scenery: &'a SceneryExport,
        minimap: &'a MinimapExport,
    }

    serde_json::to_string(&ReferenceExport {
        scenery,
        minimap: &scenery.minimap,
    })
    .expect("scenery export is plain serializable data")
}

/// A terrain grid's shape without its samples: the metadata's `terrain` and `farTerrain`.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TerrainShape {
    origin_xz: [i32; 2],
    step: i32,
    columns: u32,
    rows: u32,
}

impl From<&Terrain> for TerrainShape {
    fn from(terrain: &Terrain) -> Self {
        Self {
            origin_xz: terrain.origin_xz,
            step: terrain.step,
            columns: terrain.columns,
            rows: terrain.rows,
        }
    }
}

/// The web export's metadata, without its bulk arrays.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Metadata<'a> {
    format: &'static str,
    source: &'static str,
    content_revision: &'a str,
    presentation_fingerprint: &'a str,
    units_per_metre: i32,
    player_half_extents: [i32; 3],
    terrain: TerrainShape,
    far_terrain: TerrainShape,
    biomes: &'a [Biome],
    prop_kinds: &'a [&'static str],
    roads: &'a [RoadExport],
    water: &'a [Water],
    areas: &'a [AreaExport],
    minimap: &'a MinimapExport,
}

/// Fields per [`SceneryExport::structure_records`] record.
pub const STRUCTURE_RECORD_FIELDS: usize = 8;

impl SceneryExport {
    /// The metadata as JSON (#1085), including the minimap geometry. The terrain grids contribute
    /// only their shapes; samples, prop records and structures cross as typed arrays.
    #[must_use]
    pub fn metadata_json(&self) -> String {
        serde_json::to_string(&Metadata {
            format: self.format,
            source: self.source,
            content_revision: &self.content_revision,
            presentation_fingerprint: &self.presentation_fingerprint,
            units_per_metre: self.units_per_metre,
            player_half_extents: self.player_half_extents,
            terrain: (&self.terrain).into(),
            far_terrain: (&self.far_terrain).into(),
            biomes: &self.biomes,
            prop_kinds: &self.prop_kinds,
            roads: &self.roads,
            water: &self.water,
            areas: &self.areas,
            minimap: &self.minimap,
        })
        .expect("scenery metadata is plain serializable data")
    }

    /// The prop records ([`PropRecord`]) one after another.
    #[must_use]
    pub fn prop_records(&self) -> Vec<i32> {
        self.props.as_flattened().to_vec()
    }

    /// Per structure `[prop, colliderId, centreX, centreY, centreZ, halfX, halfY, halfZ]`.
    #[must_use]
    pub fn structure_records(&self) -> Vec<i32> {
        let int = |value: u32| i32::try_from(value).expect("prop indices and collider IDs fit i32");
        self.structures
            .iter()
            .flat_map(|structure| {
                let [cx, cy, cz] = structure.center;
                let [hx, hy, hz] = structure.half_extents;
                [
                    int(structure.prop),
                    int(structure.collider_id),
                    cx,
                    cy,
                    cz,
                    hx,
                    hy,
                    hz,
                ]
            })
            .collect()
    }
}

pub(crate) fn export(
    scenery: &Scenery,
    colliders: &[StaticCollider],
    areas: &ZoneAreas,
) -> SceneryExport {
    let structures = scenery
        .props
        .iter()
        .enumerate()
        .filter_map(|(index, prop)| {
            let id = prop.collider?;
            let collider = colliders.iter().find(|collider| collider.id == id)?;
            Some(Structure {
                prop: u32::try_from(index).expect("prop count fits u32"),
                collider_id: id,
                center: collider.position,
                half_extents: collider.half_extents,
            })
        })
        .collect();
    let mut export = SceneryExport {
        format: SCENERY_FORMAT,
        source: SCENERY_SOURCE,
        content_revision: scenery.content_revision.to_string(),
        presentation_fingerprint: String::new(),
        units_per_metre: UNITS_PER_METRE,
        player_half_extents: PLAYER_HALF_EXTENTS_UNITS,
        terrain: terrain(&scenery.terrain_grid(TERRAIN_STEP_UNITS)),
        far_terrain: terrain(&scenery.far_terrain_grid(FAR_TERRAIN_STEP_UNITS)),
        biomes: mmorpg_scenery::Biome::VARIANTS
            .iter()
            .map(|biome| Biome {
                id: biome.id(),
                name: biome.name(),
                color: hex(biome.base_color()),
            })
            .collect(),
        prop_kinds: PropKind::all().iter().map(|kind| kind.name()).collect(),
        props: scenery
            .props
            .iter()
            .map(|prop| record(scenery, prop))
            .collect(),
        structures,
        roads: scenery
            .roads
            .iter()
            .map(|road| RoadExport {
                name: road.name,
                half_width: road.half_width,
                points: road.points.clone(),
            })
            .collect(),
        water: scenery
            .water
            .iter()
            .map(|water| Water {
                center_xz: water.centre,
                radii_xz: water.radii,
                surface_y: water.surface,
            })
            .collect(),
        areas: area_exports(areas),
        minimap: MinimapExport::new(scenery),
    };
    refresh_presentation_fingerprint(&mut export);
    export
}

/// Hash every exported field at the client's actual sample resolutions.
/// The fingerprint's own field is empty during hashing, avoiding recursion, and
/// so is the content revision: it is gameplay identity, carried and checked on
/// its own, and content edits that leave the presentation unchanged must not
/// move the fingerprint (#487).
fn refresh_presentation_fingerprint(export: &mut SceneryExport) {
    export.presentation_fingerprint.clear();
    let revision = std::mem::take(&mut export.content_revision);
    // FNV-1a over the serde form's bytes as they are written, without holding the document.
    let mut hash = Fnv1a(0xcbf2_9ce4_8422_2325);
    serde_json::to_writer(&mut hash, export).expect("scenery export is plain serializable data");
    export.content_revision = revision;
    export.presentation_fingerprint = format!("{:016x}", hash.0);
}

/// A 64-bit FNV-1a hash fed by [`std::io::Write`].
struct Fnv1a(u64);

impl std::io::Write for Fnv1a {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        for byte in bytes {
            self.0 = (self.0 ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3);
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn terrain(grid: &TerrainGrid) -> Terrain {
    let count = |samples: usize| u32::try_from(samples).expect("terrain sample count fits u32");
    Terrain {
        origin_xz: grid.origin,
        step: grid.step,
        columns: count(grid.columns),
        rows: count(grid.rows),
        heights: grid.heights.clone(),
        biomes: grid.biomes.iter().map(|biome| biome.id()).collect(),
    }
}

/// The index of a kind in the exported kind table.
fn kind_index(kind: PropKind) -> i32 {
    let index = PropKind::all()
        .iter()
        .position(|candidate| *candidate == kind)
        .expect("PropKind::all() lists every kind");
    i32::try_from(index).expect("kind table fits i32")
}

/// The compact record of a prop, its feet standing on the relief.
fn record(scenery: &Scenery, prop: &mmorpg_scenery::Prop) -> PropRecord {
    let [x, feet, z] = prop.position;
    let [half_x, half_y, half_z] = prop.half_extents;
    [
        kind_index(prop.kind),
        x,
        feet + scenery.height_at(x, z),
        z,
        i32::from(prop.yaw),
        i32::from(prop.scale_permille),
        half_x,
        half_y,
        half_z,
    ]
}

/// A colour as CSS `#rrggbb`.
pub(crate) fn hex([red, green, blue]: [u8; 3]) -> String {
    format!("#{red:02x}{green:02x}{blue:02x}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use mmorpg_core::MAX_PLAYERS_PER_ZONE;
    use mmorpg_greyhaven::{greyhaven_vale, greyhaven_vale::SPAWN_GRID};
    use mmorpg_scenery::{FAR_TERRAIN_BOUNDS, TERRAIN_BOUNDS, visual_kind};
    use serde_json::Value;

    use crate::host::hosted_content;

    #[test]
    fn the_terrain_grid_cache_round_trips_and_rejects_damage() {
        mmorpg_greyhaven::install();
        let scenery = hosted_scenery();
        let bytes = terrain_grid_cache();
        assert!(seed_terrain_grids(&bytes));
        assert_eq!(
            terrain_grid_cache(),
            bytes,
            "seeded grids equal the derived ones"
        );
        // A damaged or foreign entry seeds nothing, and derivation still answers.
        assert!(!seed_terrain_grids(&bytes[..bytes.len() - 1]));
        let mut other_revision = bytes.clone();
        other_revision[4] ^= 1;
        assert!(!seed_terrain_grids(&other_revision));
        let mut bad_biome = bytes.clone();
        let grid = scenery.terrain_grid(TERRAIN_STEP_UNITS);
        bad_biome[4 + 8 + 20 + grid.heights.len() * 4] = u8::MAX;
        assert!(!seed_terrain_grids(&bad_biome));
        assert_eq!(terrain_grid_cache(), bytes);
    }

    #[test]
    fn greyhaven_is_known_from_the_zone_as_its_scenery_says() {
        mmorpg_greyhaven::install();
        // #1919: the selection screen's lighting asks without building the scenery.
        for zone in [
            ZoneId::new(1),
            seam_test::WEST_ZONE,
            seam_test::EAST_ZONE,
            mmorpg_core::sandbox::ZONE_ID,
        ] {
            assert_eq!(
                greyhaven_zone(zone),
                mmorpg_scenery::scenery_for_zone(zone).greyhaven(),
                "{zone:?}"
            );
        }
    }

    #[test]
    fn scenery_comes_from_the_hosted_content_revision() {
        let revision = crate::host::hosted_content().revision();
        assert_eq!(hosted_scenery().content_revision, revision);
        assert_eq!(hosted_export().content_revision, revision.to_string());
    }

    #[test]
    fn every_structure_collider_is_one_structure_with_its_exact_box() {
        let content = hosted_content();
        let definition = content.definition();
        // The structures that collide as they are drawn (#683) stand at their placements.
        let placements = greyhaven_vale::placements(definition.colliders());
        let export = hosted_export();
        let mut visualised: Vec<u32> = export
            .structures
            .iter()
            .map(|structure| structure.collider_id)
            .collect();
        visualised.sort_unstable();
        // The ramps (#59) collide as their drawn wedges (#683): their placements are drawn as
        // ramps.
        let ramps: Vec<u32> = greyhaven_vale::ramps()
            .iter()
            .map(|ramp| ramp.body)
            .collect();
        let kind_of = |collider: &StaticCollider| {
            visual_kind(collider).or(ramps.contains(&collider.id).then_some(PropKind::Ramp))
        };
        let structures: Vec<u32> = placements
            .iter()
            .filter(|collider| kind_of(collider).is_some())
            .map(|collider| collider.id)
            .collect();
        assert_eq!(visualised, structures, "one structure per visual collider");
        assert!(
            visualised
                .iter()
                .all(|id| *id != greyhaven_vale::ids::GROUND
                    && !greyhaven_vale::ids::BOUNDARY_WALLS.contains(id)),
            "the ground is terrain and the boundary walls are invisible"
        );
        for structure in &export.structures {
            let id = structure.collider_id;
            let collider = placements
                .iter()
                .find(|collider| collider.id == id)
                .unwrap();
            assert_eq!(structure.center, collider.position, "collider {id}");
            assert_eq!(
                structure.half_extents, collider.half_extents,
                "collider {id}"
            );
            let prop = export.props[usize::try_from(structure.prop).unwrap()];
            let kind = PropKind::all()[usize::try_from(prop[0]).unwrap()];
            assert_eq!(Some(kind), kind_of(collider), "collider {id}");
            // Solid dressing (#577) stands on the drawn relief, turned inside its box, and a
            // ramp's box is given before the yaw it rises along.
            if mmorpg_scenery::is_dressing(id) || kind == PropKind::Ramp {
                continue;
            }
            // The prop's feet are the bottom centre of its collider on flat relief.
            assert_eq!(
                [prop[1], prop[2], prop[3]],
                [
                    collider.position[0],
                    collider.position[1] - collider.half_extents[1],
                    collider.position[2]
                ],
                "collider {id}"
            );
            assert_eq!(prop[4], 0, "collider {id} is not turned");
            assert_eq!([prop[6], prop[7], prop[8]], collider.half_extents);
        }
    }

    #[test]
    fn every_scenery_prop_is_one_record_standing_on_the_relief() {
        mmorpg_greyhaven::install();
        let scenery = hosted_scenery();
        let export = hosted_export();
        assert_eq!(export.props.len(), scenery.props.len());
        assert_eq!(export.prop_kinds.len(), PropKind::all().len());
        for (record, prop) in export.props.iter().zip(&scenery.props) {
            let [x, feet, z] = prop.position;
            let kind = usize::try_from(record[0]).unwrap();
            assert_eq!(export.prop_kinds[kind], prop.kind.name());
            assert_eq!(
                record[1..],
                [
                    x,
                    feet + relief_at(x, z),
                    z,
                    i32::from(prop.yaw),
                    i32::from(prop.scale_permille),
                    prop.half_extents[0],
                    prop.half_extents[1],
                    prop.half_extents[2],
                ]
            );
        }
    }

    fn assert_samples_relief(terrain: &Terrain, step: i32, bounds: mmorpg_core::XzBounds) {
        let side =
            |axis: usize| u32::try_from((bounds.max[axis] - bounds.min[axis]) / step + 1).unwrap();
        assert_eq!((terrain.columns, terrain.rows), (side(0), side(1)));
        assert_eq!(terrain.step, step);
        assert_eq!(terrain.origin_xz, bounds.min);
        let samples = usize::try_from(side(0) * side(1)).unwrap();
        assert_eq!(terrain.heights.len(), samples);
        assert_eq!(terrain.biomes.len(), samples);
        let columns = usize::try_from(terrain.columns).unwrap();
        let offset = |samples: usize| step * i32::try_from(samples).unwrap();
        for (index, height) in terrain.heights.iter().enumerate() {
            let x = terrain.origin_xz[0] + offset(index % columns);
            let z = terrain.origin_xz[1] + offset(index / columns);
            // The drawn surface: the physical ground (#159) plus the presentation relief.
            assert_eq!(*height, hosted_scenery().surface_at(x, z), "sample {index}");
        }
    }

    #[test]
    fn terrain_samples_the_shared_relief_and_biomes() {
        let export = hosted_export();
        let terrain = &export.terrain;
        assert_samples_relief(terrain, TERRAIN_STEP_UNITS, TERRAIN_BOUNDS);
        assert_eq!((terrain.columns, terrain.rows), (951, 691));
        let biome_ids: Vec<u8> = export.biomes.iter().map(|biome| biome.id).collect();
        assert!(terrain.biomes.iter().all(|id| biome_ids.contains(id)));
        assert!(
            terrain.heights.iter().any(|height| *height > 2_000),
            "mountains beyond the walls"
        );
        let columns = usize::try_from(terrain.columns).unwrap();
        let sample = |x: i32, z: i32| {
            let column = usize::try_from((x - terrain.origin_xz[0]) / TERRAIN_STEP_UNITS).unwrap();
            let row = usize::try_from((z - terrain.origin_xz[1]) / TERRAIN_STEP_UNITS).unwrap();
            terrain.biomes[row * columns + column]
        };
        assert_eq!(
            sample(-400, 1_600),
            mmorpg_scenery::Biome::Plaza.id(),
            "the hub plaza"
        );
    }

    #[test]
    fn the_far_ring_samples_the_same_relief_more_coarsely() {
        let export = hosted_export();
        let far = &export.far_terrain;
        assert_samples_relief(far, FAR_TERRAIN_STEP_UNITS, FAR_TERRAIN_BOUNDS);
        assert_eq!((far.columns, far.rows), (231, 179));
        let biome_ids: Vec<u8> = export.biomes.iter().map(|biome| biome.id).collect();
        assert!(far.biomes.iter().all(|id| biome_ids.contains(id)));
        let highest_near = export.terrain.heights.iter().max().unwrap();
        assert!(far.heights.iter().max().unwrap() > highest_near);
    }

    #[test]
    fn presentation_identity_covers_intervening_terrain_samples_and_all_geometry_inputs() {
        let original = hosted_export();
        let mutations: [fn(&mut SceneryExport); 10] = [
            // These 4 m / 20 m samples are absent from the old 10 m / 60 m hash.
            |value| value.terrain.heights[1] += 1,
            |value| value.far_terrain.heights[1] += 1,
            |value| value.terrain.biomes[1] = (value.terrain.biomes[1] + 1) % 13,
            |value| value.far_terrain.biomes[1] = (value.far_terrain.biomes[1] + 1) % 13,
            |value| value.terrain.step += 1,
            |value| value.props[0][1] += 1,
            |value| value.biomes[0].color = "#123456".to_owned(),
            |value| value.structures[0].center[0] += 1,
            |value| value.roads[0].half_width += 1,
            |value| value.water[0].surface_y += 1,
        ];
        for mutate in mutations {
            let mut changed = original.clone();
            mutate(&mut changed);
            refresh_presentation_fingerprint(&mut changed);
            assert_ne!(
                changed.presentation_fingerprint,
                original.presentation_fingerprint
            );
            assert_eq!(changed.content_revision, original.content_revision);
        }
        let mut repeated = original.clone();
        refresh_presentation_fingerprint(&mut repeated);
        assert_eq!(
            repeated.presentation_fingerprint,
            original.presentation_fingerprint
        );
        // A content edit alone keeps the fingerprint and the exported revision.
        let mut revised = original.clone();
        revised.content_revision = "1".to_owned();
        refresh_presentation_fingerprint(&mut revised);
        assert_eq!(
            revised.presentation_fingerprint,
            original.presentation_fingerprint
        );
        assert_eq!(revised.content_revision, "1");
    }

    /// The handle's metadata and typed arrays (#1085) carry exactly the serde form's values.
    #[test]
    fn metadata_and_records_reassemble_the_whole_export() {
        let export = hosted_scenery_export();
        let mut value: Value = serde_json::from_str(&export.metadata_json()).unwrap();
        for (key, terrain) in [
            ("terrain", &export.terrain),
            ("farTerrain", &export.far_terrain),
        ] {
            value[key]["heights"] = serde_json::json!(terrain.heights);
            value[key]["biomes"] = serde_json::json!(terrain.biomes);
        }
        let props = export.prop_records();
        value["props"] = serde_json::json!(props.as_chunks::<9>().0);
        let structures = export.structure_records();
        let structures: Vec<Value> = structures
            .as_chunks::<STRUCTURE_RECORD_FIELDS>()
            .0
            .iter()
            .map(|[prop, collider, cx, cy, cz, hx, hy, hz]| {
                serde_json::json!({
                    "prop": prop, "colliderId": collider, "center": [cx, cy, cz], "halfExtents": [hx, hy, hz],
                })
            })
            .collect();
        value["structures"] = Value::Array(structures);
        let whole: Value = serde_json::from_str(hosted_scenery_json()).unwrap();
        assert_eq!(value, whole);
    }

    #[test]
    fn every_spawn_slot_stands_on_flat_relief() {
        mmorpg_greyhaven::install();
        for slot in 0..MAX_PLAYERS_PER_ZONE {
            let [x, _, z] = SPAWN_GRID.feet(u16::try_from(slot).unwrap()).unwrap();
            assert_eq!(relief_at(x, z), 0, "spawn slot {slot}");
        }
    }

    #[test]
    fn export_is_deterministic_lean_json_with_core_areas_and_roads() {
        let json = hosted_scenery_json();
        let fresh = hosted_export();
        assert!(
            json == reference_scenery_json(&fresh),
            "the full reference differs between exports"
        );
        // Denser western/northern woods and the authored hideout export 1,548,250 bytes; the
        // whole region's terrain grid (#810, about 7× the samples) brings it to 6,091,179, and the
        // redesigned region's forests, rock fields and undergrowth (#816) to 7,907,239.
        assert!(json.len() < 8_200_000, "{} bytes", json.len());
        let value: Value = serde_json::from_str(json).unwrap();
        assert_eq!(value["format"], SCENERY_FORMAT);
        assert_eq!(value["source"], SCENERY_SOURCE);
        assert_eq!(
            value["contentRevision"],
            crate::host::hosted_content().revision().to_string()
        );
        // The golden fingerprint, shared with `web/tests/local-zone-wasm.test.ts`.
        let fingerprint = value["presentationFingerprint"].as_str().unwrap();
        let recorded = mmorpg_core::golden::golden(
            mmorpg_core::golden::workspace_root()
                .join("fixtures/scenery/presentation-fingerprint.txt"),
            &format!("{fingerprint}\n"),
        );
        assert_eq!(
            fingerprint,
            recorded.trim(),
            "scenery export changed; rerun with MMORPG_UPDATE_FIXTURES=1 to record it"
        );
        assert_eq!(value["unitsPerMetre"], 100);
        assert_eq!(value["playerHalfExtents"], serde_json::json!([30, 90, 30]));
        let streams = value["minimap"]["streams"].as_array().unwrap();
        assert_eq!(
            streams.len(),
            5,
            "the connected Outpost watercourse and cascade, with Greyhaven ground 4's mill race (#1598)"
        );
        assert!(streams.iter().all(|stream| {
            stream["points"]
                .as_array()
                .is_some_and(|points| !points.is_empty())
                && stream["indices"]
                    .as_array()
                    .is_some_and(|indices| !indices.is_empty())
        }));
        let names: Vec<_> = value["areas"]
            .as_array()
            .unwrap()
            .iter()
            .map(|area| area["name"].as_str().unwrap())
            .collect();
        assert_eq!(
            names,
            [
                "Greyhaven Outpost",
                "Wolfrun Woods",
                "Millbrook Farm",
                "Stillwater Lake",
                "Redbrand Hollow",
                "Greyfang Ridge",
                "Southmeadow Downs",
                "Hollowpine Reach",
                "Eastwater Fen",
                "Sunken Shrine",
                "Farmland and Hamlets",
                "Bandit Highlands",
                "Marsh-Lake Wetlands",
                // The settlements (#818) and the region's new sub-regions (#816).
                "Barrowdown",
                "Fenford",
                "Westmere Lodge",
                "Hunters' Camp",
                "Delving Workings",
                "Greyfang Watch",
                "Crown Stones",
                "Westmere Woods",
                "Southwood",
                "Crown Foothills",
                "Greyfang Approach",
                "Delving Heights",
                "Fenwater Crossing",
                "King's Road Downs"
            ]
        );
        assert_eq!(
            value["areas"][0]["maxXz"],
            serde_json::json!([3_499, 5_299]),
            "inclusive core bounds"
        );
        assert_eq!(value["propKinds"][0], "keep");
        assert_eq!(value["propKinds"][13], "tree-pine");
        assert_eq!(value["biomes"][6]["name"], "plaza");
        assert_eq!(value["biomes"][6]["color"], "#8e7e61");
        // Stillwater Lake, then the wetlands' lake and pools (#426).
        assert_eq!(
            value["water"][0],
            serde_json::json!(
                { "centerXz": [-8_700, -5_400], "radiiXz": [2_200, 2_000], "surfaceY": 1_115 }
            )
        );
        assert_eq!(
            value["water"][1],
            serde_json::json!(
                { "centerXz": [46_000, -2_000], "radiiXz": [10_000, 8_000], "surfaceY": 415 }
            )
        );
        // … then the region's designed lakes (#816).
        assert_eq!(value["water"].as_array().map(Vec::len), Some(7));
        assert_eq!(value["roads"][0]["name"], "Hollow Road");
        assert_eq!(value["roads"][0]["halfWidth"], 150);
        // The Hollow Road with its switchback's turns rounded (#816).
        assert_eq!(
            value["roads"][0]["points"],
            serde_json::json!(greyhaven_vale::roads()[0].points)
        );
        assert_eq!(
            value["roads"][0]["points"][0],
            serde_json::json!([0, 1_200])
        );
        assert!(value["roads"][0]["points"].as_array().map_or(0, Vec::len) > 8);
        assert_eq!(value["structures"][0]["colliderId"], 100);
    }
}
