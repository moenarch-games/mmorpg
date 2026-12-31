//! A terrain zone's current geography round one named area, sampled from the zone's own content,
//! as JSON on stdout (#1393, #2088): the core half of the offline generation fixture that
//! `content/greyhaven/authoring/geography_fixture.py` completes with the atlas context, the
//! protection policy and a preview (`docs/GENERATION_FIXTURE.md`). Read-only: it writes nothing
//! and changes no content.
//!
//! ```sh
//! cargo run -p mmorpg-scenery --example export-geography-fixture -- [--zone NAME] ["Delving Heights" [margin metres [unrefined | before=NAME | through=NAME]]]
//! ```
//!
//! Every grid layer is a row-major window of the zone's authoritative 4 m terrain grid: the
//! heights the zone simulates (not the drawn relief), the named area and drawn biome at each
//! sample, and the rules ([`RULES`]) that protect or constrain it.
//! `unrefined` samples the ground before the adopted terrain refinements instead (#1395),
//! `before=NAME` and `through=NAME` the ground with the refinements adopted before NAME, which
//! NAME was baked over, and with NAME (#1598). `--zone` names the terrain zone by its directory
//! under `content/` ([`TerrainZone`], default `greyhaven`); the area is one of its
//! `content/<zone>/areas.json`.
use std::collections::{BTreeMap, BTreeSet};

use mmorpg_core::{AreaId, QuestObjective, StaticMesh, Terrain, ZoneAreas};
use mmorpg_greyhaven::greyhaven_vale::{design, paint as height_paint, terrain};
use mmorpg_greyhaven::land::{Land, ids};
use mmorpg_greyhaven::terrain_zone::TerrainZone;
use mmorpg_scenery::paint::{self, SampleWindow, lock};
use mmorpg_scenery::{Biome, scenery_for_zone};
use serde::Serialize;

const DEFAULT_AREA: &str = "Delving Heights";
/// Metres of surroundings round the area: the atlas's zone margin (`atlas.py zone-export`).
const DEFAULT_MARGIN_METRES: i32 = 200;

/// The rules a sample can fall under, in bit order: `(name, what it is)`. The protection policy
/// (`content/greyhaven/authoring/generation-protection.json`) says what each permits per
/// generation layer; a rule it does not name stops the fixture.
const RULES: [(&str, &str); 27] = [
    ("outpost", "the flat Outpost (World Studio's paint lock)"),
    ("brook", "the Vale brook's wet ground (paint lock)"),
    (
        "shrine",
        "the Sunken Shrine's flattened plaza and cave (paint lock)",
    ),
    ("cave", "the Greyfang cave's flattened floor (paint lock)"),
    ("water", "within 4 m of open water (paint lock)"),
    (
        "structure",
        "under or within 4 m of a structure standing on authored heights (paint lock)",
    ),
    (
        "region-body",
        "under or within 4 m of a designed forest trunk or rockfield boulder (paint lock)",
    ),
    (
        "mesh",
        "under or within 4 m of authored collision geometry (cliffs, caves, forts, roofs)",
    ),
    ("heart", "the hand-authored heart's ground"),
    (
        "heart-blend",
        "the band over which the heart blends into the designed landscape",
    ),
    (
        "road",
        "a designed road's level graded corridor (3 m half width)",
    ),
    (
        "road-bank",
        "the 10 m over which a graded road meets the landscape",
    ),
    ("river", "a designed river's channel"),
    (
        "river-bank",
        "within 10 m of a designed river's channel edge",
    ),
    ("lake", "a designed lake"),
    ("lake-shore", "within 10 m of a designed lake"),
    (
        "pad",
        "a level pad under a settlement, yard, field or building",
    ),
    (
        "pad-apron",
        "the 6 m over which a pad returns to the landscape",
    ),
    ("crossing", "a footbridge's placement and 4 m round it"),
    (
        "ford",
        "a road's corridor within 8 m of a river channel, where it fords ungraded",
    ),
    (
        "site",
        "within 4 m of a gameplay site: spawn, NPC, landmark, cache, evidence, gather node or den",
    ),
    (
        "boundary",
        "within 8 m of the zone outline, whose boundary walls follow the ground",
    ),
    ("painted-height", "a height painted in World Studio"),
    ("painted-biome", "a biome painted in World Studio"),
    ("forest", "inside a designed forest's outline"),
    ("rockfield", "inside a designed rockfield's outline"),
    (
        "beyond-walls",
        "outside the zone outline: scenery, context only",
    ),
];

/// A rule's bit in a sample's `rules`.
fn bit(name: &str) -> u32 {
    let index = RULES
        .iter()
        .position(|(rule, _)| *rule == name)
        .expect("a rule of the table");
    1 << index
}

const ROAD_FLAT_UNITS: i64 = 300;
const ROAD_BANK_UNITS: i64 = 1_300;
const BANK_UNITS: i64 = 1_000;
const PAD_APRON_UNITS: i32 = 600;
const FORD_UNITS: i64 = 800;
const SITE_UNITS: i64 = 400;
const BOUNDARY_UNITS: i64 = 800;
const MESH_MARGIN_UNITS: i32 = 400;
/// Polyline profiles are sampled this often, a terrain step.
const PROFILE_UNITS: i64 = terrain::STEP as i64;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Fixture {
    format: &'static str,
    version: u32,
    content_revision: String,
    frame: Frame,
    subject: Subject,
    window: Window,
    rules: Vec<Rule>,
    biomes: Vec<Named>,
    areas: Vec<AreaContext>,
    layers: Layers,
    edges: Vec<Edge>,
    hydrology: Hydrology,
    roads: Vec<Profile>,
    sites: Vec<Site>,
    seeds: BTreeMap<&'static str, String>,
    checks: Checks,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Frame {
    units: &'static str,
    x: &'static str,
    z: &'static str,
    y: &'static str,
    zone_grid: Grid,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Grid {
    origin: [i32; 2],
    step: i32,
    columns: i32,
    rows: i32,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Subject {
    area: u32,
    name: String,
    rings: Vec<Vec<[i32; 2]>>,
    bounds: [[i32; 2]; 2],
    margin: i32,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Window {
    origin: [i32; 2],
    step: i32,
    columns: i32,
    rows: i32,
    /// The window's first sample in the zone grid, `[column, row]`.
    zone_cell: [i32; 2],
    /// Whether the zone grid cut the requested margin short on a side: west, north, east, south.
    clipped: [bool; 4],
}

#[derive(Serialize)]
struct Rule {
    bit: u32,
    name: &'static str,
    meaning: &'static str,
    samples: usize,
}

#[derive(Serialize)]
struct Named {
    id: u32,
    name: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AreaContext {
    id: u32,
    name: String,
    samples: usize,
    /// Whether it shares an edge with the subject.
    neighbour: bool,
    rings: Vec<Vec<[i32; 2]>>,
}

#[derive(Serialize)]
struct Layers {
    /// Ground height in units above Greyhaven's reference elevation: the zone's terrain.
    height: Vec<i32>,
    /// The named area at the sample, 0 outside every area.
    area: Vec<u32>,
    /// The drawn biome's id ([`Fixture::biomes`]).
    biome: Vec<u8>,
    /// The sample's rules, a set of [`RULES`] bits.
    rules: Vec<u32>,
    /// The ground's fine patches near water inside the window (#1625), in zone-grid cells;
    /// absent when there are none, so a fixture without them keeps its bytes.
    #[serde(rename = "finePatches", skip_serializing_if = "Vec::is_empty")]
    fine_patches: Vec<FinePatch>,
}

/// A fine patch of the zone's terrain ([`mmorpg_core::TerrainPatch`]).
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct FinePatch {
    zone_cell: [u16; 2],
    cells: [u16; 2],
    subdivision: u8,
    /// Units over the coarse bilinear surface per fine sample, row-major.
    offsets: Vec<i32>,
}

#[derive(Serialize)]
struct Edge {
    /// The area across the edge, 0 beyond the zone outline.
    neighbour: u32,
    /// Whether the edge lies on the subject's outer ring (or on a hole).
    outer: bool,
    /// `[x, z, ground]` along the shared edge; its ends are the anchors where neighbours meet.
    points: Vec<[i32; 3]>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Hydrology {
    river_depth: i32,
    rivers: Vec<River>,
    lakes: Vec<Lake>,
    fords: Vec<Ford>,
    bridges: Vec<Bridge>,
    /// Every water volume of the zone in reach, as the rules swim, float and drift in it: the
    /// lakes and pools, the brook and the designed rivers' reaches (#1598).
    waters: Vec<Water>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Water {
    name: String,
    surface: i32,
    /// The ellipse of a lake or pool; a channel's footprint is its centre line and half width.
    centre: [i32; 2],
    radii: [i32; 2],
    #[serde(skip_serializing_if = "Option::is_none")]
    channel: Option<Channel>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Channel {
    /// The centre line, downstream.
    points: Vec<[i32; 2]>,
    half_width: i32,
    /// Units per second along the centre line.
    current: i32,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct River {
    name: String,
    half_width: i32,
    /// The centre line, downstream.
    points: Vec<[i32; 2]>,
    /// `[along, x, z, ground, surface]` every terrain step, downstream.
    profile: Vec<[i64; 5]>,
}

#[derive(Serialize)]
struct Lake {
    name: String,
    centre: [i32; 2],
    radii: [i32; 2],
    surface: i32,
}

#[derive(Serialize)]
struct Ford {
    road: String,
    river: String,
    at: [i32; 3],
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Bridge {
    centre: [i32; 2],
    foot: i32,
    along_x: bool,
}

#[derive(Serialize)]
struct Profile {
    name: String,
    points: Vec<[i32; 2]>,
    /// `[along, x, z, ground]` every terrain step.
    profile: Vec<[i64; 4]>,
}

#[derive(Serialize, Clone)]
struct Site {
    kind: &'static str,
    id: String,
    name: String,
    /// `[x, z, ground]`.
    at: [i32; 3],
    /// The XZ box it stands on, for structures and collision geometry.
    #[serde(skip_serializing_if = "Option::is_none")]
    footprint: Option<[[i32; 2]; 2]>,
    /// The lowest and highest point of a structure or collision geometry (units): how far the
    /// ground under it may fall before it floats (#1598).
    #[serde(skip_serializing_if = "Option::is_none")]
    heights: Option<[i32; 2]>,
    /// The quests that send players here.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    quests: Vec<u32>,
}

#[derive(Serialize, Default)]
#[serde(rename_all = "camelCase")]
struct Checks {
    /// Samples under a structure's or collision geometry's footprint without an exact lock.
    uncovered_footprint_samples: usize,
    /// Sites in the window whose nearest sample carries no `site` rule.
    uncovered_sites: usize,
    /// Samples inside a river channel or lake without its water rule.
    uncovered_water_samples: usize,
    /// Painted heights on samples another rule locks (painting must skip those).
    painted_on_locked: usize,
    samples: usize,
    subject_samples: usize,
    beyond_walls_samples: usize,
}

fn main() {
    let mut args = std::env::args().skip(1).peekable();
    let zone = if args.next_if_eq("--zone").is_some() {
        let name = args.next().unwrap_or_default();
        TerrainZone::named(&name).unwrap_or_else(|| {
            eprintln!("export-geography-fixture: no terrain zone {name:?}");
            std::process::exit(1);
        })
    } else {
        TerrainZone::Greyhaven
    };
    let area = args.next().unwrap_or_else(|| DEFAULT_AREA.to_owned());
    let margin = args.next().map_or(DEFAULT_MARGIN_METRES, |metres| {
        metres.parse().expect("the margin is whole metres")
    });
    let base = args.next();
    match export(zone, &area, margin * 100, base.as_deref()) {
        Ok(fixture) => println!(
            "{}",
            serde_json::to_string(&fixture).expect("the fixture serializes")
        ),
        Err(error) => {
            eprintln!("export-geography-fixture: {error}");
            std::process::exit(1);
        }
    }
}

fn export(
    zone: TerrainZone,
    name: &str,
    margin: i32,
    base: Option<&str>,
) -> Result<Fixture, String> {
    let content = zone.content();
    let definition = content.definition();
    let land = zone.land();
    // `unrefined`: the ground before the adopted refinements, which a refinement is baked
    // from and checked against (#1395); `before=NAME` and `through=NAME`: the ground a
    // refinement stacked on earlier ones was baked over, and with it (#1598). Rules, areas and
    // sites stay the current content's.
    let at = |name: &str, through| {
        zone.terrain_at_refinement(name, through)
            .ok_or_else(|| format!("no adopted refinement {name:?}"))
    };
    let ground = match base {
        Some("unrefined") => zone.unrefined_terrain(),
        Some(word) if word.starts_with("before=") => at(&word["before=".len()..], false)?,
        Some(word) if word.starts_with("through=") => at(&word["through=".len()..], true)?,
        Some(word) => return Err(format!("unknown ground {word:?}")),
        None => definition
            .terrain()
            .ok_or("the zone has no terrain")?
            .clone(),
    };
    let areas = content.areas();
    let subject = areas
        .areas()
        .iter()
        .find(|area| area.name() == name || area.id().get().to_string() == name)
        .ok_or_else(|| format!("no area {name:?}"))?;
    let (window, clipped, zone_cell) =
        window_round(&ground, subject.min_xz(), subject.max_xz(), margin);
    let scenery = scenery_for_zone(zone.id());
    let design = land.design;

    let mut rules = vec![0_u32; usize::try_from(window.columns * window.rows).unwrap_or(0)];
    let locks = paint::zone_lock_reasons(zone, &scenery, window);
    for (rules, reasons) in rules.iter_mut().zip(&locks) {
        for (lock, name) in [
            (lock::OUTPOST, "outpost"),
            (lock::BROOK, "brook"),
            (lock::SHRINE, "shrine"),
            (lock::CAVE, "cave"),
            (lock::WATER, "water"),
            (lock::STRUCTURE, "structure"),
            (lock::REGION_BODY, "region-body"),
        ] {
            if reasons & lock != 0 {
                *rules |= bit(name);
            }
        }
    }

    let sites = sites(zone, &content, &ground, &window);
    let meshes: Vec<[[i32; 2]; 2]> = sites
        .iter()
        .filter(|site| site.kind == "mesh")
        .filter_map(|site| site.footprint)
        .collect();
    let region = land.region;
    let outline: Vec<[i32; 2]> = region
        .outline
        .iter()
        .chain(region.outline.first())
        .copied()
        .collect();
    let outline = outline.as_slice();
    let mut heights = Vec::with_capacity(rules.len());
    let mut area_layer = Vec::with_capacity(rules.len());
    let mut biomes = Vec::with_capacity(rules.len());
    for row in 0..window.rows {
        for column in 0..window.columns {
            let index = usize::try_from(row * window.columns + column).unwrap_or(0);
            let [x, z] = window.position(column, row);
            let zone_index =
                (row + zone_cell[1]) * i32::from(ground.columns) + column + zone_cell[0];
            heights.push(ground.heights[usize::try_from(zone_index).unwrap_or(0)]);
            area_layer.push(areas.area_at(x, z).map_or(0, |area| area.id().get()));
            biomes.push(scenery.biome_of(x, z).id());
            rules[index] |= sample_rules(zone, land, x, z, &meshes, &sites, outline);
        }
    }
    // World Studio paints Greyhaven alone (#1393): painted cells index its authored grid, which
    // the window shares spacing and alignment with.
    if zone == TerrainZone::Greyhaven {
        let cell_index = |column: i32, row: i32| {
            let [x, z] = SampleWindow::authored().position(column, row);
            let column = (x - window.origin[0]).div_euclid(window.step);
            let row = (z - window.origin[1]).div_euclid(window.step);
            ((0..window.columns).contains(&column) && (0..window.rows).contains(&row))
                .then(|| usize::try_from(row * window.columns + column).unwrap_or(0))
        };
        for (column, row, _) in height_paint::height_cells() {
            if let Some(index) = cell_index(column, row) {
                rules[index] |= bit("painted-height");
            }
        }
        for (column, row, _) in paint::biome_cells() {
            if let Some(index) = cell_index(column, row) {
                rules[index] |= bit("painted-biome");
            }
        }
    }

    let checks = checks(land, &window, &rules, &area_layer, subject.id(), &sites);
    let mut area_samples: BTreeMap<u32, usize> = BTreeMap::new();
    for &id in &area_layer {
        *area_samples.entry(id).or_default() += 1;
    }
    let edges = edges(areas, subject.rings(), subject.id(), &ground);
    let neighbours: BTreeSet<u32> = edges.iter().map(|edge| edge.neighbour).collect();
    let area_context = areas
        .areas()
        .iter()
        .filter_map(|area| {
            let id = area.id().get();
            let samples = area_samples.get(&id).copied().unwrap_or(0);
            (samples > 0).then(|| AreaContext {
                id,
                name: area.name().to_owned(),
                samples,
                neighbour: neighbours.contains(&id),
                rings: area.rings().to_vec(),
            })
        })
        .collect();
    let in_reach = |points: &[[i32; 2]]| {
        points.iter().any(|&[x, z]| {
            x >= window.origin[0] - margin
                && x <= window.origin[0] + window.columns * window.step + margin
                && z >= window.origin[1] - margin
                && z <= window.origin[1] + window.rows * window.step + margin
        })
    };
    let rule_table = RULES
        .iter()
        .enumerate()
        .map(|(index, &(name, meaning))| Rule {
            bit: u32::try_from(index).unwrap_or(0),
            name,
            meaning,
            samples: rules
                .iter()
                .filter(|rules| *rules & (1 << index) != 0)
                .count(),
        })
        .collect();
    Ok(Fixture {
        format: "mmorpg.greyhaven.geography-core",
        version: 1,
        content_revision: format!("{:016x}", content.revision()),
        frame: Frame {
            units: "cm (simulation units)",
            x: "east",
            z: "south; -z is north",
            y: match zone {
                TerrainZone::Greyhaven => {
                    "up, relative to Greyhaven's reference elevation (content/world/anchors.json)"
                }
                TerrainZone::Isendale => {
                    "up, relative to Isendale's reference elevation (content/world/anchors.json)"
                }
            },
            zone_grid: Grid {
                origin: ground.origin,
                step: ground.step,
                columns: i32::from(ground.columns),
                rows: i32::from(ground.rows),
            },
        },
        subject: Subject {
            area: subject.id().get(),
            name: subject.name().to_owned(),
            rings: subject.rings().to_vec(),
            bounds: [subject.min_xz(), subject.max_xz()],
            margin,
        },
        window: Window {
            origin: window.origin,
            step: window.step,
            columns: window.columns,
            rows: window.rows,
            zone_cell,
            clipped,
        },
        rules: rule_table,
        biomes: <Biome as strum::VariantArray>::VARIANTS
            .iter()
            .map(|biome| Named {
                id: u32::from(biome.id()),
                name: format!("{biome:?}"),
            })
            .collect(),
        areas: area_context,
        layers: Layers {
            height: heights,
            area: area_layer,
            biome: biomes,
            rules,
            fine_patches: ground
                .patches
                .iter()
                .filter(|patch| {
                    (0..2).all(|axis| {
                        let first = i32::from(patch.cell[axis]) - zone_cell[axis];
                        let size = [window.columns, window.rows][axis];
                        first >= 0 && first + i32::from(patch.cells[axis]) < size
                    })
                })
                .map(|patch| FinePatch {
                    zone_cell: patch.cell,
                    cells: patch.cells,
                    subdivision: patch.subdivision,
                    offsets: patch.offsets.clone(),
                })
                .collect(),
        },
        edges,
        hydrology: hydrology(zone, design, &ground, &in_reach, content.waters()),
        roads: design
            .roads
            .iter()
            .filter(|road| in_reach(&road.points))
            .map(|road| Profile {
                name: road.name.clone(),
                points: road.points.clone(),
                profile: profile(&road.points, &ground),
            })
            .collect(),
        sites,
        seeds: zone
            .hills_seed()
            .map(|seed| ("zoneHills", format!("{seed:#018x}")))
            .into_iter()
            .chain([
                (
                    "forests",
                    design
                        .forests
                        .iter()
                        .map(|forest| format!("{}={:#018x}", forest.name, forest.seed))
                        .collect::<Vec<_>>()
                        .join(";"),
                ),
                (
                    "rockfields",
                    design
                        .rockfields
                        .iter()
                        .map(|field| format!("{}={:#018x}", field.name, field.seed))
                        .collect::<Vec<_>>()
                        .join(";"),
                ),
            ])
            .collect(),
        checks,
    })
}

/// The window of the zone grid round `[min, max]` and `margin` units more, clipped to the grid:
/// the window, which sides the grid clipped (west, north, east, south) and its first cell.
fn window_round(
    ground: &Terrain,
    min: [i32; 2],
    max: [i32; 2],
    margin: i32,
) -> (SampleWindow, [bool; 4], [i32; 2]) {
    let span = |axis: usize, count: u16| {
        let first = (min[axis] - margin - ground.origin[axis]).div_euclid(ground.step);
        let last =
            (max[axis] + margin - ground.origin[axis] + ground.step - 1).div_euclid(ground.step);
        let count = i32::from(count);
        (
            first.max(0),
            last.min(count - 1),
            first < 0,
            last > count - 1,
        )
    };
    let (c0, c1, west, east) = span(0, ground.columns);
    let (r0, r1, north, south) = span(1, ground.rows);
    (
        SampleWindow {
            origin: [
                ground.origin[0] + c0 * ground.step,
                ground.origin[1] + r0 * ground.step,
            ],
            step: ground.step,
            columns: c1 - c0 + 1,
            rows: r1 - r0 + 1,
        },
        [west, north, east, south],
        [c0, r0],
    )
}

fn mesh_bounds(mesh: &StaticMesh) -> [[i32; 2]; 2] {
    let mut bounds = [[i32::MAX; 2], [i32::MIN; 2]];
    for vertex in &mesh.vertices {
        for (axis, value) in [(0, vertex[0]), (1, vertex[2])] {
            let value = value + mesh.position[axis * 2];
            bounds[0][axis] = bounds[0][axis].min(value);
            bounds[1][axis] = bounds[1][axis].max(value);
        }
    }
    bounds
}

/// The lowest and highest vertex of a mesh, placed.
fn mesh_heights(mesh: &StaticMesh) -> [i32; 2] {
    mesh.vertices
        .iter()
        .fold([i32::MAX, i32::MIN], |[low, high], vertex| {
            let y = vertex[1] + mesh.position[1];
            [low.min(y), high.max(y)]
        })
}

fn within(bounds: &[[i32; 2]; 2], x: i32, z: i32, margin: i32) -> bool {
    x >= bounds[0][0] - margin
        && x <= bounds[1][0] + margin
        && z >= bounds[0][1] - margin
        && z <= bounds[1][1] + margin
}

/// The distance from `(x, z)` to a polyline ([`design::polyline_distance`]) where it is at most
/// `reach`; `i64::MAX` where every segment's box lies farther.
fn distance_within(points: &[[i32; 2]], x: i32, z: i32, reach: i64) -> i64 {
    points
        .windows(2)
        .filter(|pair| {
            let (a, b) = (pair[0], pair[1]);
            let out = |value: i32, low: i32, high: i32| {
                (i64::from(low) - i64::from(value)).max(i64::from(value) - i64::from(high))
            };
            out(x, a[0].min(b[0]), a[0].max(b[0])) <= reach
                && out(z, a[1].min(b[1]), a[1].max(b[1])) <= reach
        })
        .map(|pair| design::polyline_distance(pair, x, z).0)
        .min()
        .unwrap_or(i64::MAX)
}

/// The design and gameplay rules at one sample (the paint locks and painted cells aside).
fn sample_rules(
    zone: TerrainZone,
    land: &Land,
    x: i32,
    z: i32,
    meshes: &[[[i32; 2]; 2]],
    sites: &[Site],
    outline: &[[i32; 2]],
) -> u32 {
    let design = land.design;
    let mut rules = 0;
    let mut set = |applies: bool, name: &str| {
        if applies {
            rules |= bit(name);
        }
    };
    let heart = land.beyond_core(x, z);
    set(heart <= 0, "heart");
    set(heart > 0 && heart < zone.core_blend_units(), "heart-blend");
    let road = design
        .roads
        .iter()
        .map(|road| distance_within(&road.points, x, z, ROAD_BANK_UNITS))
        .min()
        .unwrap_or(i64::MAX);
    set(road <= ROAD_FLAT_UNITS, "road");
    set(
        road > ROAD_FLAT_UNITS && road <= ROAD_BANK_UNITS,
        "road-bank",
    );
    let river = land.river_distance(x, z);
    set(river <= 0, "river");
    set(river > 0 && river <= BANK_UNITS, "river-bank");
    set(road <= ROAD_BANK_UNITS && river <= FORD_UNITS, "ford");
    let lake = design.in_lake(x, z, 0);
    set(lake, "lake");
    set(
        !lake && design.in_lake(x, z, i32::try_from(BANK_UNITS).unwrap_or(0)),
        "lake-shore",
    );
    let pad = zone.on_pad(x, z, 0);
    set(pad, "pad");
    set(!pad && zone.on_pad(x, z, PAD_APRON_UNITS), "pad-apron");
    set(
        zone.bridges().iter().any(|bridge| {
            let [half_x, half_z] = if bridge.along_x {
                [450, 115]
            } else {
                [115, 450]
            };
            let bounds = [
                [bridge.centre[0] - half_x, bridge.centre[1] - half_z],
                [bridge.centre[0] + half_x, bridge.centre[1] + half_z],
            ];
            within(&bounds, x, z, MESH_MARGIN_UNITS)
        }),
        "crossing",
    );
    set(
        meshes
            .iter()
            .any(|bounds| within(bounds, x, z, MESH_MARGIN_UNITS)),
        "mesh",
    );
    set(
        sites.iter().any(|site| {
            site.footprint.is_none()
                && (i64::from(site.at[0] - x).pow(2) + i64::from(site.at[1] - z).pow(2))
                    <= SITE_UNITS * SITE_UNITS
        }),
        "site",
    );
    let inside = land.inside_walls(x, z);
    set(!inside, "beyond-walls");
    set(
        distance_within(outline, x, z, BOUNDARY_UNITS) <= BOUNDARY_UNITS,
        "boundary",
    );
    set(
        design.forests.iter().any(|forest| forest.contains(x, z)),
        "forest",
    );
    set(
        design
            .rockfields
            .iter()
            .any(|field| design::polygon_contains(&field.polygon, x, z)),
        "rockfield",
    );
    rules
}

/// The gameplay sites in the window: spawns, NPCs, landmarks, caches, evidence, gather nodes,
/// dens, and the structures and collision geometry with their footprints, each with the quests
/// that send players there.
fn sites(
    zone: TerrainZone,
    content: &mmorpg_core::ZoneContent,
    ground: &Terrain,
    window: &SampleWindow,
) -> Vec<Site> {
    let mut quest_npcs: BTreeMap<u32, BTreeSet<u32>> = BTreeMap::new();
    let mut quest_templates: BTreeMap<u32, BTreeSet<u32>> = BTreeMap::new();
    let mut quest_spots: BTreeMap<u32, BTreeSet<u32>> = BTreeMap::new();
    for quest in content.quests() {
        let id = quest.id.get();
        for npc in [quest.giver, quest.ender] {
            quest_npcs.entry(npc.get()).or_default().insert(id);
        }
        for objective in &quest.objectives {
            match objective {
                QuestObjective::Kill { template, .. }
                | QuestObjective::Crush { template, .. }
                | QuestObjective::DefeatWithLoan { template, .. }
                | QuestObjective::Collect {
                    source: template, ..
                } => {
                    quest_templates
                        .entry(template.get())
                        .or_default()
                        .insert(id);
                }
                QuestObjective::Talk { npc }
                | QuestObjective::Interview { npc }
                | QuestObjective::UseItem { npc, .. }
                | QuestObjective::Escort { npc, .. }
                | QuestObjective::Defend { npc }
                | QuestObjective::DeliverLoad { npc, .. } => {
                    quest_npcs.entry(npc.get()).or_default().insert(id);
                }
                QuestObjective::Inspect { spot } | QuestObjective::Transcribe { spot, .. } => {
                    quest_spots.entry(spot.get()).or_default().insert(id);
                }
                _ => {}
            }
        }
    }
    let quests = |table: &BTreeMap<u32, BTreeSet<u32>>, key: u32| {
        table
            .get(&key)
            .map(|ids| ids.iter().copied().collect())
            .unwrap_or_default()
    };
    let inside = |[x, z]: [i32; 2]| {
        x >= window.origin[0]
            && x < window.origin[0] + window.columns * window.step
            && z >= window.origin[1]
            && z < window.origin[1] + window.rows * window.step
    };
    let point = |kind, id: String, name: String, at: [i32; 2], quests: Vec<u32>| Site {
        kind,
        id,
        name,
        at: [at[0], at[1], ground.height_at(at[0], at[1])],
        footprint: None,
        heights: None,
        quests,
    };
    let mut sites = Vec::new();
    for spawn in content.creature_spawns() {
        sites.push(point(
            "creature-spawn",
            spawn.id.get().to_string(),
            format!("template {}", spawn.template.get()),
            spawn.position,
            quests(&quest_templates, spawn.template.get()),
        ));
    }
    for npc in content.npcs() {
        sites.push(point(
            "npc",
            npc.id.get().to_string(),
            npc.name.clone(),
            npc.position,
            quests(&quest_npcs, npc.id.get()),
        ));
    }
    for landmark in content.landmarks() {
        sites.push(point(
            "landmark",
            landmark.name.clone(),
            format!("{:?}", landmark.kind),
            landmark.at,
            Vec::new(),
        ));
    }
    for cache in content.caches() {
        sites.push(point(
            "cache",
            cache.id.to_string(),
            cache.name.clone(),
            [cache.at[0], cache.at[2]],
            Vec::new(),
        ));
    }
    for spot in content.evidence() {
        sites.push(point(
            "evidence",
            spot.id.get().to_string(),
            spot.name.clone(),
            [spot.at[0], spot.at[2]],
            quests(&quest_spots, spot.id.get()),
        ));
    }
    for node in content.gather_nodes() {
        sites.push(point(
            "gather-node",
            format!("{},{}", node.at[0], node.at[1]),
            format!("item {}", node.item.get()),
            node.at,
            Vec::new(),
        ));
    }
    for den in content.dens() {
        sites.push(point(
            "den",
            den.name.clone(),
            den.name.clone(),
            den.den,
            Vec::new(),
        ));
    }
    let definition = content.definition();
    for collider in &paint::placements(zone, definition.colliders()) {
        if !paint::locks_ground(collider) || zone.land().region_body(collider).is_some() {
            continue;
        }
        let [x, y, z] = collider.position;
        let [hx, hy, hz] = collider.half_extents;
        sites.push(Site {
            kind: "structure",
            id: collider.id.to_string(),
            name: String::new(),
            at: [x, z, ground.height_at(x, z)],
            footprint: Some([[x - hx, z - hz], [x + hx, z + hz]]),
            heights: Some([y - hy, y + hy]),
            quests: Vec::new(),
        });
    }
    for mesh in definition.static_meshes() {
        if ids::BOUNDARY_WALLS.contains(&mesh.id) {
            continue;
        }
        let bounds = mesh_bounds(mesh);
        let [x, z] = [
            (bounds[0][0] + bounds[1][0]) / 2,
            (bounds[0][1] + bounds[1][1]) / 2,
        ];
        sites.push(Site {
            kind: "mesh",
            id: mesh.id.to_string(),
            name: String::new(),
            at: [x, z, ground.height_at(x, z)],
            footprint: Some(bounds),
            heights: Some(mesh_heights(mesh)),
            quests: Vec::new(),
        });
    }
    sites.retain(|site| match site.footprint {
        Some([min, max]) => {
            min[0] < window.origin[0] + window.columns * window.step + MESH_MARGIN_UNITS
                && max[0] >= window.origin[0] - MESH_MARGIN_UNITS
                && min[1] < window.origin[1] + window.rows * window.step + MESH_MARGIN_UNITS
                && max[1] >= window.origin[1] - MESH_MARGIN_UNITS
        }
        None => inside([site.at[0], site.at[1]]),
    });
    sites.sort_by(|a, b| (a.kind, &a.id, a.at).cmp(&(b.kind, &b.id, b.at)));
    sites
}

/// `[along, x, z, ground]` every terrain step along a polyline, and at its end.
fn profile(points: &[[i32; 2]], ground: &Terrain) -> Vec<[i64; 4]> {
    let mut samples = Vec::new();
    let mut run = 0_i64;
    for pair in points.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let span = i64::from(b[0] - a[0]).pow(2) + i64::from(b[1] - a[1]).pow(2);
        let span = i64::try_from(span.unsigned_abs().isqrt()).unwrap_or(0);
        let mut t = 0;
        while t < span {
            let at = |from: i32, to: i32| {
                from + i32::try_from(i64::from(to - from) * t / span).unwrap_or(0)
            };
            let [x, z] = [at(a[0], b[0]), at(a[1], b[1])];
            samples.push([
                run + t,
                i64::from(x),
                i64::from(z),
                i64::from(ground.height_at(x, z)),
            ]);
            t += PROFILE_UNITS;
        }
        run += span;
    }
    if let Some(&[x, z]) = points.last() {
        samples.push([
            run,
            i64::from(x),
            i64::from(z),
            i64::from(ground.height_at(x, z)),
        ]);
    }
    samples
}

fn hydrology(
    zone: TerrainZone,
    design: &design::Design,
    ground: &Terrain,
    in_reach: &dyn Fn(&[[i32; 2]]) -> bool,
    waters: &[mmorpg_core::WaterVolume],
) -> Hydrology {
    let rivers: Vec<&design::River> = design
        .rivers
        .iter()
        .filter(|river| in_reach(&river.points))
        .collect();
    let mut fords = Vec::new();
    for road in &design.roads {
        for river in &rivers {
            for road_pair in road.points.windows(2) {
                for river_pair in river.points.windows(2) {
                    let Some([x, z]) = crossing(road_pair, river_pair) else {
                        continue;
                    };
                    let bridged = zone.bridges().iter().any(|bridge| {
                        (bridge.centre[0] - x).abs() <= 1_000
                            && (bridge.centre[1] - z).abs() <= 1_000
                    });
                    if !bridged && in_reach(&[[x, z]]) {
                        fords.push(Ford {
                            road: road.name.clone(),
                            river: river.name.clone(),
                            at: [x, z, ground.height_at(x, z)],
                        });
                    }
                }
            }
        }
    }
    Hydrology {
        river_depth: design::RIVER_DEPTH_UNITS,
        rivers: rivers
            .iter()
            .map(|river| River {
                name: river.name.clone(),
                half_width: river.half_width,
                points: river.points.clone(),
                profile: profile(&river.points, ground)
                    .into_iter()
                    .map(|[along, x, z, ground]| {
                        [along, x, z, ground, i64::from(river.surface_at(along))]
                    })
                    .collect(),
            })
            .collect(),
        lakes: design
            .lakes
            .iter()
            .filter(|lake| in_reach(&[lake.centre]))
            .map(|lake| Lake {
                name: lake.name.clone(),
                centre: lake.centre,
                radii: lake.radii,
                surface: lake.surface,
            })
            .collect(),
        fords,
        bridges: zone
            .bridges()
            .iter()
            .filter(|bridge| in_reach(&[bridge.centre]))
            .map(|bridge| Bridge {
                centre: bridge.centre,
                foot: bridge.foot,
                along_x: bridge.along_x,
            })
            .collect(),
        waters: waters
            .iter()
            .filter(|water| {
                water.channel.as_ref().map_or_else(
                    || in_reach(&[water.centre]),
                    |channel| in_reach(&channel.points),
                )
            })
            .map(|water| Water {
                name: water.name.clone(),
                surface: water.surface,
                centre: water.centre,
                radii: water.radii,
                channel: water.channel.as_ref().map(|channel| Channel {
                    points: channel.points.clone(),
                    half_width: channel.half_width,
                    current: channel.current,
                }),
            })
            .collect(),
    }
}

/// Where two segments cross, if they do.
fn crossing(a: &[[i32; 2]], b: &[[i32; 2]]) -> Option<[i32; 2]> {
    let (p, r) = (a[0], [a[1][0] - a[0][0], a[1][1] - a[0][1]]);
    let (q, s) = (b[0], [b[1][0] - b[0][0], b[1][1] - b[0][1]]);
    let cross = |u: [i32; 2], v: [i32; 2]| {
        i64::from(u[0]) * i64::from(v[1]) - i64::from(u[1]) * i64::from(v[0])
    };
    let denominator = cross(r, s);
    if denominator == 0 {
        return None;
    }
    let qp = [q[0] - p[0], q[1] - p[1]];
    let (t, u) = (cross(qp, s), cross(qp, r));
    let inside = |value: i64| {
        if denominator > 0 {
            (0..=denominator).contains(&value)
        } else {
            (denominator..=0).contains(&value)
        }
    };
    (inside(t) && inside(u)).then(|| {
        let at = |from: i32, delta: i32| {
            from + i32::try_from(i64::from(delta) * t / denominator).unwrap_or(0)
        };
        [at(p[0], r[0]), at(p[1], r[1])]
    })
}

/// The subject's edges, one per run of a single neighbour: the area across each ring segment,
/// found a metre outside its midpoint.
fn edges(
    areas: &ZoneAreas,
    rings: &[Vec<[i32; 2]>],
    subject: AreaId,
    ground: &Terrain,
) -> Vec<Edge> {
    let mut edges = Vec::new();
    for (ring_index, ring) in rings.iter().enumerate() {
        let count = ring.len();
        let across: Vec<u32> = (0..count)
            .map(|index| {
                let (a, b) = (ring[index], ring[(index + 1) % count]);
                let middle = [(a[0] + b[0]) / 2, (a[1] + b[1]) / 2];
                let (dx, dz) = (f64::from(b[0] - a[0]), f64::from(b[1] - a[1]));
                let length = dx.hypot(dz).max(1.0);
                #[allow(clippy::cast_possible_truncation)]
                let normal = [(-dz / length * 100.0) as i32, (dx / length * 100.0) as i32];
                [1, -1]
                    .into_iter()
                    .map(|side| {
                        areas
                            .area_at(middle[0] + side * normal[0], middle[1] + side * normal[1])
                            .map_or(0, |area| area.id().get())
                    })
                    .find(|id| *id != subject.get())
                    .unwrap_or(0)
            })
            .collect();
        // Start at a change of neighbour, so no run is split across the ring's start.
        let start = (0..count)
            .find(|&index| across[index] != across[(index + count - 1) % count])
            .unwrap_or(0);
        let mut current: Option<Edge> = None;
        for step in 0..count {
            let index = (start + step) % count;
            let [a, b] = [ring[index], ring[(index + 1) % count]];
            let point = |[x, z]: [i32; 2]| [x, z, ground.height_at(x, z)];
            match &mut current {
                Some(edge) if edge.neighbour == across[index] => edge.points.push(point(b)),
                _ => {
                    edges.extend(current.take());
                    current = Some(Edge {
                        neighbour: across[index],
                        outer: ring_index == 0,
                        points: vec![point(a), point(b)],
                    });
                }
            }
        }
        edges.extend(current);
    }
    edges
}

fn checks(
    land: &Land,
    window: &SampleWindow,
    rules: &[u32],
    areas: &[u32],
    subject: AreaId,
    sites: &[Site],
) -> Checks {
    let exact = bit("structure")
        | bit("mesh")
        | bit("crossing")
        | bit("outpost")
        | bit("shrine")
        | bit("cave");
    let mut checks = Checks {
        samples: rules.len(),
        subject_samples: areas.iter().filter(|id| **id == subject.get()).count(),
        beyond_walls_samples: rules
            .iter()
            .filter(|rules| *rules & bit("beyond-walls") != 0)
            .count(),
        ..Checks::default()
    };
    let locks = bit("outpost")
        | bit("brook")
        | bit("shrine")
        | bit("cave")
        | bit("water")
        | bit("structure");
    for row in 0..window.rows {
        for column in 0..window.columns {
            let index = usize::try_from(row * window.columns + column).unwrap_or(0);
            let [x, z] = window.position(column, row);
            let rules = rules[index];
            let footprint = sites
                .iter()
                .filter_map(|site| site.footprint)
                .any(|bounds| within(&bounds, x, z, 0));
            if footprint && rules & exact == 0 {
                checks.uncovered_footprint_samples += 1;
            }
            let wet = land.river_distance(x, z) <= 0 || land.design.in_lake(x, z, 0);
            if wet && rules & (bit("river") | bit("lake")) == 0 {
                checks.uncovered_water_samples += 1;
            }
            if rules & bit("painted-height") != 0 && rules & locks != 0 {
                checks.painted_on_locked += 1;
            }
        }
    }
    for site in sites.iter().filter(|site| site.footprint.is_none()) {
        let column = (site.at[0] - window.origin[0] + window.step / 2).div_euclid(window.step);
        let row = (site.at[1] - window.origin[1] + window.step / 2).div_euclid(window.step);
        let covered = (0..window.columns).contains(&column)
            && (0..window.rows).contains(&row)
            && rules[usize::try_from(row * window.columns + column).unwrap_or(0)] & bit("site")
                != 0;
        if !covered {
            checks.uncovered_sites += 1;
        }
    }
    checks
}

#[cfg(test)]
mod tests {
    use mmorpg_greyhaven::greyhaven_vale;

    use super::{DEFAULT_AREA, DEFAULT_MARGIN_METRES, TerrainZone, bit, export};

    /// The Delving Heights fixture is the zone's own geography: the same bytes twice, every
    /// height the zone's terrain sample at the same address, every area the core's lookup, and
    /// every structure, water and site in it protected.
    #[test]
    fn delving_heights_fixture_samples_the_zone() {
        let fixture = export(
            TerrainZone::Greyhaven,
            DEFAULT_AREA,
            DEFAULT_MARGIN_METRES * 100,
            None,
        )
        .expect("exports");
        let again = export(
            TerrainZone::Greyhaven,
            DEFAULT_AREA,
            DEFAULT_MARGIN_METRES * 100,
            None,
        )
        .expect("exports");
        assert_eq!(
            serde_json::to_string(&fixture).unwrap(),
            serde_json::to_string(&again).unwrap()
        );
        assert_eq!(
            (fixture.subject.area, fixture.subject.name.as_str()),
            (25, "Delving Heights")
        );

        let terrain = greyhaven_vale::terrain();
        let content = greyhaven_vale::content();
        let window = &fixture.window;
        assert_eq!(window.step, terrain.step);
        for row in (0..window.rows).step_by(7) {
            for column in (0..window.columns).step_by(5) {
                let index = usize::try_from(row * window.columns + column).unwrap();
                let (x, z) = (
                    window.origin[0] + column * window.step,
                    window.origin[1] + row * window.step,
                );
                let zone = (row + window.zone_cell[1]) * i32::from(terrain.columns)
                    + column
                    + window.zone_cell[0];
                assert_eq!(
                    fixture.layers.height[index],
                    terrain.heights[usize::try_from(zone).unwrap()]
                );
                // On a cell a fine patch refines (Delving Heights candidate 2, #1394), the ground
                // there is the fine surface, which need not pass through the 4 m sample.
                let (c, r) = (
                    i64::from(column + window.zone_cell[0]),
                    i64::from(row + window.zone_cell[1]),
                );
                let refined = [(c, r), (c - 1, r), (c, r - 1), (c - 1, r - 1)]
                    .into_iter()
                    .any(|(c, r)| terrain.patch_of(c, r).is_some());
                if !refined {
                    assert_eq!(
                        fixture.layers.height[index],
                        content.definition().ground_at(x, z),
                        "({x}, {z})"
                    );
                }
                assert_eq!(
                    fixture.layers.area[index],
                    greyhaven_vale::area_at(x, z).map_or(0, |area| area.id().get())
                );
            }
        }

        // The whole area lies in the window, with context round it.
        assert!(fixture.checks.subject_samples > 50_000);
        assert!(fixture.checks.beyond_walls_samples > 0);
        assert!(fixture.areas.iter().filter(|area| area.neighbour).count() >= 4);
        assert!(fixture.edges.iter().any(|edge| edge.neighbour == 0));

        // Protection covers what it must.
        assert_eq!(fixture.checks.uncovered_footprint_samples, 0);
        assert_eq!(fixture.checks.uncovered_water_samples, 0);
        assert_eq!(fixture.checks.uncovered_sites, 0);
        assert_eq!(fixture.checks.painted_on_locked, 0);
        // The Delving Workings and the footbridge are in it, protected exactly.
        assert!(fixture.sites.iter().any(|site| site.kind == "landmark"));
        assert!(
            fixture
                .layers
                .rules
                .iter()
                .any(|rules| rules & bit("crossing") != 0)
        );
        assert!(
            fixture
                .layers
                .rules
                .iter()
                .any(|rules| rules & bit("structure") != 0)
        );
        assert!(!fixture.hydrology.rivers.is_empty() && !fixture.roads.is_empty());
    }

    /// Isendale's fixture (#2088) is its own zone's geography: its terrain, its areas, Tarn Beck
    /// and the Tarnwick Track, and the spawn pad at Tarnwick protected as a pad.
    #[test]
    fn isendale_fixture_samples_its_own_zone() {
        let zone = TerrainZone::Isendale;
        let fixture = export(zone, "Tarnwick", DEFAULT_MARGIN_METRES * 100, None).expect("exports");
        let terrain = mmorpg_greyhaven::isendale::terrain_grid();
        let window = &fixture.window;
        for (index, height) in fixture.layers.height.iter().enumerate().step_by(11) {
            let column = i32::try_from(index).unwrap() % window.columns + window.zone_cell[0];
            let row = i32::try_from(index).unwrap() / window.columns + window.zone_cell[1];
            let zone_index = row * i32::from(terrain.columns) + column;
            assert_eq!(
                *height,
                terrain.heights[usize::try_from(zone_index).unwrap()]
            );
        }
        assert!(fixture.areas.iter().any(|area| area.name == "Tarnwick"));
        assert!(
            fixture
                .hydrology
                .rivers
                .iter()
                .any(|river| river.name == "Tarn Beck")
        );
        assert!(
            fixture
                .roads
                .iter()
                .any(|road| road.name == "Tarnwick Track")
        );
        let [x, z] = mmorpg_greyhaven::isendale::TARNWICK;
        let column = (x - window.origin[0]) / window.step;
        let row = (z - window.origin[1]) / window.step;
        let rules = fixture.layers.rules[usize::try_from(row * window.columns + column).unwrap()];
        assert_ne!(rules & bit("pad"), 0, "the spawn pad is a pad");
        assert_eq!(fixture.checks.uncovered_water_samples, 0);
    }
}
