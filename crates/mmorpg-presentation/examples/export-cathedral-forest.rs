//! Offline composition → Greyhaven's cathedral conifer forests as committed world dressing
//! (#1302, art direction #1298).
//!
//! ```sh
//! cargo run --quiet --locked -p mmorpg-presentation --example export-cathedral-forest \
//!     > content/greyhaven/dressing/cathedral-forest.json
//! python3 content/greyhaven/authoring/collision.py
//! ```
//!
//! The second generates the solid pieces' colliders from the art; review both diffs.
//!
//! The region's designed conifer and mixed forests (`design.json`'s forests of `pine` or `mixed`
//! species with at least [`MIN_COVER`] percent cover) keep every trunk they have: the nature
//! kit's conifers and broadleaves stay the understorey. Over them, in irregular stands a value
//! noise of [`STAND_METRES`] picks, `greyhaven-pines`' old-growth spruces, silver firs and Scots
//! pines tower 30–40 m, with pole-stage spruces as the middle layer and a few grey snags; the
//! noise's low ground between the stands stays open as clearings and sightlines, and young
//! spruces gather on the stands' edges. Under the giants lies needle litter, round some of their
//! feet the old-growth kit's roots, and on the floor `greyhaven-deadwood`'s fallen pine logs,
//! stumps and an upturned root plate with its log. Ferns grow in the damp (near water, in
//! hollows) and round trunks, bracken on the stands' edges, moss beside the deadwood and a few
//! small mushrooms on it, mossy stones on the rugged slopes. No magical flora: that belongs to
//! authored discoveries only.
//!
//! Trees, logs, stumps and root plates are solid: each has its own collider from
//! [`FIRST_COLLIDER`], which `collision.py` generates from its kit's `collisionMesh`. Everything
//! on the floor is walk-through. Nothing stands on a road, a path, water, a settlement's pad,
//! within reach of a creature's post or an NPC, a rare's round or another body, so encounters,
//! spawns and routes keep their ground, and logs lie only on gentle ground where the drawn
//! surface meets the physical one.
//!
//! Units are centimetres in the zone frame. Everything is a pure function of the committed
//! content, so a rerun on unchanged content writes the same file.
//!
//! ## Any terrain zone (#2102)
//!
//! ```sh
//! cargo run --quiet --locked -p mmorpg-presentation --example export-cathedral-forest -- \
//!     --zone isendale > content/isendale/dressing/cathedral-forest.json
//! cargo run --quiet --locked -p mmorpg-presentation --example export-nature-dressing -- \
//!     --zone isendale > content/isendale/dressing/nature.json
//! ```
//!
//! `--zone` names the zone's directory under `content/` (Greyhaven by default). Its designed
//! forests decide the treatment: a `pine` or `mixed` forest gets the cathedral stands above, a
//! `taiga` forest ([`taiga`]) the closed boreal forest, and a zone other than Greyhaven its
//! waterside ([`waterside`]). The taiga adds no collider: every full-size tree stands on one of
//! the land's own trunks (`mmorpg_greyhaven::land::Land::forest_trunks`), drawn over it as
//! `fallbackCollider`, so the design's spacing and cover decide how close the trees stand and
//! nothing a player sees at full size can be walked through. What is added between them is
//! small growth (young spruces under 5 m, saplings) and the floor, both walk-through.
//! The nature export, run after it, leaves those trunks to this file.
use std::collections::BTreeMap;

use mmorpg_core::rng::splitmix64;
use mmorpg_core::{StaticCollider, ZoneContent};
use mmorpg_greyhaven::greyhaven_vale::{self, design, ids, landscape, rares};
use mmorpg_greyhaven::land::{self, Land};
use mmorpg_greyhaven::terrain_zone::TerrainZone;
use mmorpg_presentation::{Cull, lod::TINTS, world_dressing::Placed};
use mmorpg_scenery::Scenery;

/// The first collider ID of the cathedral forests' solid pieces; theirs run up to
/// [`LAST_COLLIDER`].
const FIRST_COLLIDER: u32 = 100_000;
const LAST_COLLIDER: u32 = 104_999;
/// A forest gets the treatment from this cover (percent) up.
const MIN_COVER: u8 = 40;
/// Size of the stands and the clearings between them (metres): the stand noise's lattice.
const STAND_METRES: f64 = 70.;
/// Stand noise above this is a stand; below [`EDGE`] a clearing; between them its edge.
const STAND: f64 = 0.5;
const EDGE: f64 = 0.38;
/// The giants' grid (metres) and the chance a stand cell holds one, in a pine forest; a mixed
/// forest has half as many.
const GIANT_CELL: f64 = 17.;
const GIANT_CHANCE: f64 = 0.6;
/// The pole-stage spruces' grid and chance, the young spruces' on the edges, the snags'.
const POLE_CELL: f64 = 15.;
const POLE_CHANCE: f64 = 0.3;
const YOUNG_CELL: f64 = 14.;
const YOUNG_CHANCE: f64 = 0.3;
const SNAG_CELL: f64 = 40.;
const SNAG_CHANCE: f64 = 0.35;
/// Fallen wood's grid and chance inside a stand or on its edge.
const DEADWOOD_CELL: f64 = 22.;
const DEADWOOD_CHANCE: f64 = 0.45;
/// Bracken's grid and chance on a stand's edge, mossy stones' on rugged slopes.
const BRACKEN_CELL: f64 = 13.;
const BRACKEN_CHANCE: f64 = 0.35;
const STONES_CELL: f64 = 16.;
const STONES_CHANCE: f64 = 0.3;
/// Needle litter's grid and chance over a stand's floor (a mixed forest's half), ferns' over
/// its damp ground.
const LITTER_CELL: f64 = 9.;
const LITTER_CHANCE: f64 = 0.4;
const FERN_CELL: f64 = 8.;
const FERN_CHANCE: f64 = 0.45;
/// Ground at least this steep (rise over run) is rugged: mossy stones, no logs.
const RUGGED: f64 = 0.3;
/// The steepest ground a giant or a pole stands on, and a log lies on.
const STEEPEST_TREE: f64 = 0.75;
const STEEPEST_LOG: f64 = 0.25;
/// Fallen wood lies on the drawn surface, and only where that is nowhere more than this
/// (units) below the physical ground, so its collision never sinks below where characters walk.
const LOG_RELIEF: i32 = 10;
/// Damp ground for ferns: within this of water (metres) …
const DAMP_WATER: f64 = 35.;
/// … or this much (metres) below the mean of the ground 8 m round.
const HOLLOW: f64 = 0.35;

/// Clearances (metres): a new trunk from an existing trunk's centre, from any other body's
/// box, from a road's or path's edge, from water, a settlement pad, a creature's wander circle
/// and an NPC; and between the new trees by layer.
const FROM_TRUNK: f64 = 3.5;
const FROM_BODY: f64 = 3.;
const FROM_ROAD: f64 = 4.;
const FROM_WATER: f64 = 6.;
const FROM_PAD: f64 = 6.;
const FROM_WANDER: f64 = 6.;
const FROM_NPC: f64 = 8.;
const GIANT_SPACING: f64 = 10.;
const POLE_SPACING: f64 = 6.;
/// Floor cover keeps this far off a road's or path's edge, so the trodden way stays clear.
const COVER_FROM_ROAD: f64 = 1.;

const UNITS: f64 = 100.;

/// The giants: (asset stem, share of the giants), each with three individuals.
const GIANTS: [(&str, f64); 3] = [
    ("spruce-giant", 0.45),
    ("silver-fir-giant", 0.25),
    ("scots-pine-giant", 0.3),
];

fn pines(stem: &str, individual: u64) -> String {
    match individual {
        0 => format!("greyhaven-pines.kit.{stem}"),
        n => format!("greyhaven-pines.kit.{stem}-{}", n + 1),
    }
}

/// One hashed stream per purpose and place.
#[derive(Clone, Copy)]
struct Dice(u64);

impl Dice {
    fn at(seed: u64, salt: u64, column: i64, row: i64) -> Self {
        Self(splitmix64(
            seed ^ salt ^ splitmix64((column as u64) << 32 ^ (row as u64 & 0xffff_ffff)),
        ))
    }
    fn next(&mut self) -> u64 {
        self.0 = splitmix64(self.0);
        self.0
    }
    /// In `[0, 1)`.
    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
    fn range(&mut self, low: f64, high: f64) -> f64 {
        low + (high - low) * self.unit()
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    fn yaw(&mut self) -> u16 {
        (self.next() >> 48) as u16
    }
    fn tint(&mut self) -> i8 {
        TINTS[self.below(TINTS.len() as u64) as usize]
    }
}

/// Smooth value noise in `[0, 1)` on a lattice of `cell` metres.
fn noise(seed: u64, x: f64, z: f64, cell: f64) -> f64 {
    let (gx, gz) = (x / cell, z / cell);
    let (ix, iz) = (gx.floor(), gz.floor());
    let (fx, fz) = (gx - ix, gz - iz);
    let corner = |dx: i64, dz: i64| {
        let mut dice = Dice::at(seed, 0x5354_414e_4453, ix as i64 + dx, iz as i64 + dz);
        dice.unit()
    };
    let smooth = |t: f64| t * t * (3. - 2. * t);
    let (sx, sz) = (smooth(fx), smooth(fz));
    let top = corner(0, 0) + (corner(1, 0) - corner(0, 0)) * sx;
    let bottom = corner(0, 1) + (corner(1, 1) - corner(0, 1)) * sx;
    top + (bottom - top) * sz
}

/// Boxes and circles placements keep clear of, bucketed on a 20 m grid.
struct Obstacles {
    /// `(min x, min z, max x, max z, clearance)` in metres.
    boxes: BTreeMap<(i64, i64), Vec<[f64; 5]>>,
}

const BUCKET: f64 = 20.;

impl Obstacles {
    fn add(&mut self, min: [f64; 2], max: [f64; 2], clearance: f64) {
        let reach = clearance + 12.;
        for bx in
            ((min[0] - reach) / BUCKET).floor() as i64..=((max[0] + reach) / BUCKET).floor() as i64
        {
            for bz in ((min[1] - reach) / BUCKET).floor() as i64
                ..=((max[1] + reach) / BUCKET).floor() as i64
            {
                self.boxes
                    .entry((bx, bz))
                    .or_default()
                    .push([min[0], min[1], max[0], max[1], clearance]);
            }
        }
    }

    /// Whether a circle of `radius` metres at `(x, z)` keeps every obstacle's clearance.
    fn clear(&self, x: f64, z: f64, radius: f64) -> bool {
        self.clear_by(x, z, radius, None)
    }

    /// The same with every obstacle's clearance `clearance` metres instead of its own.
    fn clear_by(&self, x: f64, z: f64, radius: f64, clearance: Option<f64>) -> bool {
        let key = ((x / BUCKET).floor() as i64, (z / BUCKET).floor() as i64);
        self.boxes.get(&key).is_none_or(|boxes| {
            boxes.iter().all(|&[x0, z0, x1, z1, own]| {
                let dx = (x0 - x).max(x - x1).max(0.);
                let dz = (z0 - z).max(z - z1).max(0.);
                dx * dx + dz * dz >= (clearance.unwrap_or(own) + radius).powi(2)
            })
        })
    }
}

/// What the composition reads of the zone and its scenery.
struct Site {
    zone: TerrainZone,
    land: &'static Land,
    scenery: Scenery,
    /// Trunks: existing ones and those placed so far.
    trunks: Obstacles,
    bodies: Obstacles,
    /// Creatures' wander circles, NPCs and the rares' rounds: `(x, z, radius)` metres.
    posts: Vec<[f64; 3]>,
    /// Paths and roam rounds as polylines (metres).
    lines: Vec<Vec<[f64; 2]>>,
    /// The land's own trunks, in collider order: what a taiga dresses.
    land_trunks: Vec<StaticCollider>,
}

fn metres(units: i32) -> f64 {
    f64::from(units) / UNITS
}

fn units(metres: f64) -> i32 {
    (metres * UNITS).round() as i32
}

fn segment_distance(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let (dx, dz) = (b[0] - a[0], b[1] - a[1]);
    let length = dx * dx + dz * dz;
    let t = if length > 0. {
        (((p[0] - a[0]) * dx + (p[1] - a[1]) * dz) / length).clamp(0., 1.)
    } else {
        0.
    };
    ((a[0] + t * dx - p[0]).powi(2) + (a[1] + t * dz - p[1]).powi(2)).sqrt()
}

impl Site {
    fn new(zone: TerrainZone) -> Self {
        let greyhaven = zone == TerrainZone::Greyhaven;
        let (scenery, content): (Scenery, std::sync::Arc<ZoneContent>) = if greyhaven {
            (
                mmorpg_scenery::greyhaven_vale_scenery(),
                greyhaven_vale::content(),
            )
        } else {
            (mmorpg_scenery::scenery_for_zone(zone.id()), zone.content())
        };
        let definition = if greyhaven {
            greyhaven_vale::greyhaven_vale_definition()
        } else {
            content.definition().clone()
        };
        let mut trunks = Obstacles {
            boxes: BTreeMap::new(),
        };
        let mut bodies = Obstacles {
            boxes: BTreeMap::new(),
        };
        let is_trunk = |id: u32| {
            land::ids::REGION_TREES.contains(&id) || greyhaven && ids::TREES.contains(&id)
        };
        let is_wall = |id: u32| {
            if greyhaven {
                greyhaven_vale::is_boundary_wall_id(id)
            } else {
                land::ids::BOUNDARY_WALLS.contains(&id)
            }
        };
        // This composition's own colliders (their meshes and footprints), once generated, are no
        // obstacle to itself.
        let own = |id: u32| (FIRST_COLLIDER..=LAST_COLLIDER).contains(&id);
        let mut land_trunks = Vec::new();
        for collider in definition.colliders() {
            if collider.id == ids::GROUND || is_wall(collider.id) || own(collider.id) {
                continue;
            }
            let [x, _, z] = collider.position.map(metres);
            let [hx, _, hz] = collider.half_extents.map(metres);
            if is_trunk(collider.id) {
                trunks.add([x, z], [x, z], FROM_TRUNK);
                if land::ids::REGION_TREES.contains(&collider.id) {
                    land_trunks.push(collider.clone());
                }
            } else {
                bodies.add([x - hx, z - hz], [x + hx, z + hz], FROM_BODY);
            }
        }
        for mesh in definition.static_meshes() {
            if own(mesh.id) || is_wall(mesh.id) {
                continue;
            }
            let Ok(bounds) = mesh.bounds() else { continue };
            let [x, _, z] = bounds.position.map(metres);
            let [hx, _, hz] = bounds.half_extents.map(metres);
            bodies.add([x - hx, z - hz], [x + hx, z + hz], FROM_BODY);
        }
        let mut posts: Vec<[f64; 3]> = content
            .creature_spawns()
            .iter()
            .map(|spawn| {
                [
                    metres(spawn.position[0]),
                    metres(spawn.position[1]),
                    metres(spawn.wander_radius) + FROM_WANDER,
                ]
            })
            .collect();
        posts.extend(
            content
                .npcs()
                .iter()
                .map(|npc| [metres(npc.position[0]), metres(npc.position[1]), FROM_NPC]),
        );
        // The built sites' clearings (#2118).
        posts.extend(
            zone.sites()
                .iter()
                .flat_map(|site| &site.clearings)
                .map(|&([x, z], radius)| [metres(x), metres(z), metres(radius)]),
        );
        let to_metres = |points: &[[i32; 2]]| -> Vec<[f64; 2]> {
            points
                .iter()
                .map(|p| [metres(p[0]), metres(p[1])])
                .collect()
        };
        // Greyhaven's hand-authored paths and its rare's round; another zone's ways are its roads.
        let mut lines: Vec<Vec<[f64; 2]>> = Vec::new();
        if greyhaven {
            lines.extend(
                landscape::data()
                    .paths
                    .iter()
                    .map(|path| to_metres(&path.points)),
            );
            let round: Vec<[i32; 2]> = rares::deserter_route()
                .stops
                .iter()
                .map(|stop| stop.at)
                .collect();
            lines.push(to_metres(&round));
        }
        Self {
            zone,
            land: zone.land(),
            scenery,
            trunks,
            bodies,
            posts,
            lines,
            land_trunks,
        }
    }

    fn ground(&self, x: f64, z: f64) -> f64 {
        metres(self.scenery.ground_at(units(x), units(z)))
    }

    fn surface(&self, x: f64, z: f64) -> f64 {
        metres(self.scenery.surface_at(units(x), units(z)))
    }

    /// Rise over run of the physical ground at `(x, z)`, over 1 m either way.
    fn slope(&self, x: f64, z: f64) -> f64 {
        let dx = (self.ground(x + 1., z) - self.ground(x - 1., z)) / 2.;
        let dz = (self.ground(x, z + 1.) - self.ground(x, z - 1.)) / 2.;
        dx.hypot(dz)
    }

    /// The downhill direction's angle about +Y (radians, 0 along +X), if the ground falls.
    fn fall(&self, x: f64, z: f64) -> f64 {
        let dx = self.ground(x + 1., z) - self.ground(x - 1., z);
        let dz = self.ground(x, z + 1.) - self.ground(x, z - 1.);
        (-dz).atan2(-dx)
    }

    /// How far (metres) the ground at `(x, z)` lies below the mean of the ground 8 m round.
    fn hollow(&self, x: f64, z: f64) -> f64 {
        let ring: f64 = (0..8)
            .map(|i| {
                let a = f64::from(i) * std::f64::consts::TAU / 8.;
                self.ground(x + 8. * a.cos(), z + 8. * a.sin())
            })
            .sum::<f64>()
            / 8.;
        ring - self.ground(x, z)
    }

    fn water(&self, x: f64, z: f64) -> f64 {
        let point = [units(x), units(z)];
        let reach = i64::from(units(DAMP_WATER + 1.));
        let river = self.land.river_distance(point[0], point[1]);
        metres(
            i32::try_from(
                self.scenery
                    .water_distance_within(point, reach)
                    .min(river)
                    .min(reach),
            )
            .unwrap_or(i32::MAX),
        )
    }

    fn road(&self, x: f64, z: f64) -> f64 {
        let road = self.scenery.road_distance([units(x), units(z)]) as f64 / UNITS;
        self.lines
            .iter()
            .flat_map(|line| line.windows(2))
            .map(|pair| segment_distance([x, z], pair[0], pair[1]) - 1.5)
            .fold(road, f64::min)
    }

    /// Whether the forest floor at `(x, z)`, `radius` metres round, is free ground: inside the
    /// walls, off roads, paths, water and pads, out of every creature's wander circle and away
    /// from the NPCs and every body.
    fn free(&self, x: f64, z: f64, radius: f64, from_road: f64) -> bool {
        let [ux, uz] = [units(x), units(z)];
        let reach = units(radius + 1.);
        [(0, 0), (-reach, 0), (reach, 0), (0, -reach), (0, reach)]
            .iter()
            .all(|(dx, dz)| self.land.inside_walls(ux + dx, uz + dz))
            && !self.zone.on_pad(ux, uz, units(FROM_PAD + radius))
            && !self.land.design.in_lake(ux, uz, units(FROM_WATER + radius))
            && self.water(x, z) >= FROM_WATER + radius
            && self.road(x, z) >= from_road + radius
            && self
                .posts
                .iter()
                .all(|&[px, pz, r]| (px - x).hypot(pz - z) >= r + radius)
            && self.bodies.clear(x, z, radius)
    }

    /// The height a trunk of `radius` metres stands at: the lowest of the physical ground and
    /// the drawn surface round its foot, a little sunk, so its foot never floats on either.
    fn trunk_foot(&self, x: f64, z: f64, radius: f64) -> f64 {
        [
            (0., 0.),
            (radius, 0.),
            (-radius, 0.),
            (0., radius),
            (0., -radius),
        ]
        .iter()
        .map(|(dx, dz)| {
            self.ground(x + dx, z + dz)
                .min(self.surface(x + dx, z + dz))
        })
        .fold(f64::INFINITY, f64::min)
            - 0.05
    }
}

/// Whether `(x, z)` lies in `forest` as it grows: its wobbled outline, outside its glades.
fn grows(site: &Site, forest: &design::Forest, x: f64, z: f64) -> bool {
    site.land
        .forest_at(units(x), units(z))
        .is_some_and(|grows| grows.seed == forest.seed)
}

/// The composition's output, in order: trees first, then the floor.
struct Out {
    placed: Vec<Placed>,
    next_collider: u32,
    counts: BTreeMap<&'static str, usize>,
}

impl Out {
    fn put(
        &mut self,
        id: String,
        kind: &'static str,
        asset: String,
        at: [f64; 3],
        yaw: u16,
        scale: [f64; 3],
        solid: bool,
        cull: Option<Cull>,
        tint: i8,
    ) {
        let collider = solid.then(|| {
            let id = self.next_collider;
            assert!(
                id <= LAST_COLLIDER,
                "the cathedral forests ran out of colliders"
            );
            self.next_collider += 1;
            id
        });
        *self.counts.entry(kind).or_default() += 1;
        self.placed.push(Placed {
            id,
            asset,
            position: [units(at[0]), units(at[1]), units(at[2])],
            yaw,
            scale: scale.map(|s| (s * 1_000.).round() as u16),
            collider,
            grip: None,
            fallback_collider: None,
            wear: 0,
            ground_detail: false,
            cull,
            tilt: [0, 0],
            tint,
        });
    }
}

fn slug(name: &str) -> String {
    name.to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect()
}

/// A jittered grid over `forest`'s bounds: each cell's dice and its candidate point.
fn cells(forest: &design::Forest, cell: f64, salt: u64) -> Vec<(Dice, [f64; 2])> {
    let [min, max] = forest.bounds();
    let [x0, z0] = [metres(min[0]), metres(min[1])];
    let [x1, z1] = [metres(max[0]), metres(max[1])];
    let columns = ((x1 - x0) / cell).ceil() as i64;
    let rows = ((z1 - z0) / cell).ceil() as i64;
    let mut out = Vec::new();
    for row in 0..=rows {
        for column in 0..=columns {
            let mut dice = Dice::at(forest.seed, salt, column, row);
            let x = x0 + (column as f64 + dice.range(0.1, 0.9)) * cell;
            let z = z0 + (row as f64 + dice.range(0.1, 0.9)) * cell;
            out.push((dice, [x, z]));
        }
    }
    out
}

/// A new tree's trunk and how its own layer spaces itself.
struct Layer {
    name: &'static str,
    salt: u64,
    cell: f64,
    chance: f64,
    /// Which stand noise it grows in.
    band: fn(f64) -> bool,
    /// Its trunk's radius (metres, unscaled) and its own layer's spacing.
    radius: f64,
    spacing: f64,
    scale: [f64; 2],
    cull: Option<Cull>,
}

#[expect(clippy::too_many_lines, reason = "one forest's layers in order")]
fn forest(site: &mut Site, forest: &design::Forest, out: &mut Out) {
    let name = slug(&forest.name);
    let density = if forest.species == design::Species::Pine {
        1.
    } else {
        0.5
    };
    let stand = |x: f64, z: f64| noise(forest.seed, x, z, STAND_METRES);
    let layers = [
        Layer {
            name: "giant",
            salt: 0x4749_414e_5453,
            cell: GIANT_CELL,
            chance: GIANT_CHANCE * density,
            band: |s| s >= STAND,
            radius: 0.75,
            spacing: GIANT_SPACING,
            scale: [0.85, 1.12],
            cull: None,
        },
        Layer {
            name: "pole",
            salt: 0x504f_4c45,
            cell: POLE_CELL,
            chance: POLE_CHANCE * density,
            band: |s| s >= EDGE + 0.05,
            radius: 0.35,
            spacing: POLE_SPACING,
            scale: [0.85, 1.1],
            cull: None,
        },
        Layer {
            name: "snag",
            salt: 0x534e_4147,
            cell: SNAG_CELL,
            chance: SNAG_CHANCE * density,
            band: |s| s >= EDGE,
            radius: 0.45,
            spacing: POLE_SPACING,
            scale: [0.9, 1.1],
            cull: None,
        },
        Layer {
            name: "young",
            salt: 0x0059_4f55_4e47,
            cell: YOUNG_CELL,
            chance: YOUNG_CHANCE,
            band: |s| (EDGE - 0.06..STAND).contains(&s),
            radius: 0.25,
            spacing: 4.,
            scale: [0.8, 1.2],
            cull: Some(Cull::Mid),
        },
    ];
    // Each new tree's (x, z, layer, scale) for the floor that follows.
    let mut trees: Vec<([f64; 2], &'static str, f64)> = Vec::new();
    let mut spaced: Vec<([f64; 2], f64)> = Vec::new();
    for layer in &layers {
        let mut n = 0;
        for (mut dice, [x, z]) in cells(forest, layer.cell, layer.salt) {
            if dice.unit() >= layer.chance
                || !(layer.band)(stand(x, z))
                || !grows(site, forest, x, z)
            {
                continue;
            }
            let scale = dice.range(layer.scale[0], layer.scale[1]);
            let radius = layer.radius * scale;
            if site.slope(x, z) > STEEPEST_TREE
                || !site.trunks.clear(x, z, radius)
                || spaced
                    .iter()
                    .any(|&([tx, tz], r)| (tx - x).hypot(tz - z) < r.max(layer.spacing))
                || !site.free(x, z, radius, FROM_ROAD)
            {
                continue;
            }
            let asset = match layer.name {
                "giant" => {
                    let pick = dice.unit();
                    let mut sum = 0.;
                    let stem = GIANTS
                        .iter()
                        .find(|(_, share)| {
                            sum += share;
                            pick < sum
                        })
                        .map_or(GIANTS[0].0, |(stem, _)| stem);
                    pines(stem, dice.below(3))
                }
                "pole" => pines("spruce-pole", dice.below(3)),
                "snag" => pines("pine-dead", dice.below(3)),
                _ => pines("spruce-young", dice.below(3)),
            };
            let foot = site.trunk_foot(x, z, radius);
            let yaw = dice.yaw();
            let tint = dice.tint();
            out.put(
                format!("cathedral-{name}-{}-{n}", layer.name),
                layer.name,
                asset,
                [x, foot, z],
                yaw,
                [scale; 3],
                true,
                layer.cull,
                tint,
            );
            n += 1;
            site.trunks
                .add([x, z], [x, z], FROM_TRUNK.min(layer.spacing));
            spaced.push(([x, z], layer.spacing));
            trees.push(([x, z], layer.name, scale));
        }
    }

    let site: &Site = site;
    // The floor round the new trunks: needle litter under every giant and pole, the old-growth
    // kit's roots round some giants' feet, ferns round some trunks and more in the damp.
    let mut cover = 0;
    let mut floor = |out: &mut Out,
                     dice: &mut Dice,
                     kind: &'static str,
                     asset: String,
                     [x, z]: [f64; 2],
                     scale: f64| {
        if !site.free(x, z, 0.5, COVER_FROM_ROAD) || !grows(site, forest, x, z) {
            return;
        }
        let y = site.surface(x, z) - 0.02;
        let yaw = dice.yaw();
        let tint = dice.tint();
        out.put(
            format!("cathedral-{name}-{kind}-{cover}"),
            kind,
            asset,
            [x, y, z],
            yaw,
            [scale; 3],
            false,
            Some(Cull::Detail),
            tint,
        );
        cover += 1;
    };
    for (index, &([x, z], layer, scale)) in trees.iter().enumerate() {
        let mut dice = Dice::at(forest.seed, 0x0046_4c4f_4f52, index as i64, 0);
        let (litter, near) = match layer {
            "giant" => (3, 2.5 * scale),
            "pole" => (1, 1.8),
            _ => (0, 1.5),
        };
        for _ in 0..litter {
            let a = dice.range(0., std::f64::consts::TAU);
            let r = dice.range(near, near + 4.);
            let s = dice.range(0.9, 1.3);
            floor(
                out,
                &mut dice,
                "litter",
                "greyhaven-pines.kit.needle-litter".to_owned(),
                [x + r * a.cos(), z + r * a.sin()],
                s,
            );
        }
        if layer == "giant" && dice.unit() < 0.2 {
            let a = dice.range(0., std::f64::consts::TAU);
            let asset = if dice.unit() < 0.5 {
                "greyhaven-old-growth.kit.roots-sprawl"
            } else {
                "greyhaven-old-growth.kit.roots-trunk-ring"
            };
            let s = dice.range(0.9, 1.2);
            floor(
                out,
                &mut dice,
                "roots",
                asset.to_owned(),
                [x + 0.9 * a.cos(), z + 0.9 * a.sin()],
                s,
            );
        }
        let damp = site.water(x, z) < DAMP_WATER || site.hollow(x, z) > HOLLOW;
        if dice.unit() < if damp { 0.85 } else { 0.25 } {
            let ferns = if damp { 3 } else { 1 };
            for _ in 0..ferns {
                let a = dice.range(0., std::f64::consts::TAU);
                let r = dice.range(near, near + 3.5);
                let asset = match dice.below(4) {
                    0 => "greyhaven-forest-floor.kit.fern-large",
                    1 => "greyhaven-old-growth.kit.fern-polypody",
                    _ => "greyhaven-forest-floor.kit.fern",
                };
                let s = dice.range(0.85, 1.2);
                floor(
                    out,
                    &mut dice,
                    "fern",
                    asset.to_owned(),
                    [x + r * a.cos(), z + r * a.sin()],
                    s,
                );
            }
        }
    }

    // Fallen wood: a pine log along the slope's contour, a stump, or an upturned root plate with
    // its log beyond it; moss and the odd mushroom cluster beside it, branches round it.
    let mut wood = 0;
    // The fallen wood placed so far: each piece's centre, kept 4 m from the next.
    let mut fallen: Vec<[f64; 2]> = Vec::new();
    for (mut dice, [x, z]) in cells(forest, DEADWOOD_CELL, 0x4445_4144) {
        if dice.unit() >= DEADWOOD_CHANCE * (0.5 + 0.5 * density)
            || stand(x, z) < EDGE
            || !grows(site, forest, x, z)
        {
            continue;
        }
        let pick = dice.unit();
        let scale = dice.range(0.85, 1.15);
        // Along the contour: the log's length (+X) across the fall.
        let along = site.fall(x, z) + std::f64::consts::FRAC_PI_2 + dice.range(-0.25, 0.25);
        let (cos, sin) = (along.cos(), along.sin());
        let length = 3.1 * scale;
        let span = |reach: f64| {
            [-reach, -reach / 2., 0., reach / 2., reach].map(|t| [x + t * cos, z + t * sin])
        };
        // The lowest drawn surface under the points, if it is even and nowhere drawn below the
        // physical ground: a log sitting on the drawn surface then collides at or above the
        // ground a character walks, never sunk into it.
        let flat = |points: &[[f64; 2]]| {
            let surface: Vec<f64> = points.iter().map(|p| site.surface(p[0], p[1])).collect();
            let low = surface.iter().copied().fold(f64::INFINITY, f64::min);
            let high = surface.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            let relief = points
                .iter()
                .all(|p| site.scenery.height_at(units(p[0]), units(p[1])) >= -LOG_RELIEF);
            (high - low < 0.25 && relief).then_some(low)
        };
        let off_trunks =
            |p: &[f64; 2], radius: f64| site.trunks.clear_by(p[0], p[1], radius, Some(0.8));
        // A yaw turning the piece's +X to `along` (65 536 per turn about +Y, +X toward -Z).
        let yaw_of = |angle: f64| {
            let turns = (-angle).rem_euclid(std::f64::consts::TAU) / std::f64::consts::TAU;
            ((turns * 65_536.).round() as u32 % 65_536) as u16
        };
        let mut solids: Vec<(&'static str, String, [f64; 2], f64, u16)> = Vec::new();
        if pick < 0.55 {
            let points = span(length);
            if site.slope(x, z) > STEEPEST_LOG
                || points
                    .iter()
                    .any(|p| !site.free(p[0], p[1], 0.6, FROM_ROAD) || !off_trunks(p, 0.6))
            {
                continue;
            }
            let Some(low) = flat(&points) else { continue };
            solids.push((
                "log",
                "greyhaven-deadwood.kit.log-pine".to_owned(),
                [x, z],
                low - 0.03,
                yaw_of(along),
            ));
        } else if pick < 0.85 {
            if !site.free(x, z, 0.6, FROM_ROAD) || !off_trunks(&[x, z], 0.6) {
                continue;
            }
            let Some(low) = flat(&span(0.6)) else {
                continue;
            };
            solids.push((
                "stump",
                "greyhaven-deadwood.kit.stump-pine".to_owned(),
                [x, z],
                low,
                dice.yaw(),
            ));
        } else {
            // The plate stands across +X, its torn trunk leaving towards +X: the log lies on
            // beyond it.
            let log = [x + (0.9 + length) * cos, z + (0.9 + length) * sin];
            let mut points: Vec<[f64; 2]> = span(1.6).to_vec();
            points.extend([-length, 0., length].map(|t| [log[0] + t * cos, log[1] + t * sin]));
            if site.slope(x, z) > STEEPEST_LOG
                || points
                    .iter()
                    .any(|p| !site.free(p[0], p[1], 0.8, FROM_ROAD) || !off_trunks(p, 0.8))
            {
                continue;
            }
            let Some(low) = flat(&points) else { continue };
            solids.push((
                "root-plate",
                "greyhaven-deadwood.kit.root-plate".to_owned(),
                [x, z],
                low,
                yaw_of(along),
            ));
            solids.push((
                "log",
                "greyhaven-deadwood.kit.log-pine".to_owned(),
                log,
                low - 0.03,
                yaw_of(along),
            ));
        }
        if solids.iter().any(|(_, _, [px, pz], _, _)| {
            fallen.iter().any(|[fx, fz]| (fx - px).hypot(fz - pz) < 4.)
        }) {
            continue;
        }
        for (kind, asset, [px, pz], y, yaw) in solids {
            out.put(
                format!("cathedral-{name}-{kind}-{wood}"),
                kind,
                asset,
                [px, y, pz],
                yaw,
                [scale; 3],
                true,
                Some(Cull::Mid),
                0,
            );
            wood += 1;
            fallen.push([px, pz]);
        }
        // Moss beside it, now and then a mushroom cluster on its rotting wood's foot, branches.
        if dice.unit() < 0.45 {
            let a = dice.range(0., std::f64::consts::TAU);
            let s = dice.range(0.9, 1.3);
            floor(
                out,
                &mut dice,
                "moss",
                "moss.kit.ground-mat".to_owned(),
                [x + 1.4 * a.cos(), z + 1.4 * a.sin()],
                s,
            );
        }
        if dice.unit() < 0.25 {
            let s = dice.range(0.9, 1.2);
            floor(
                out,
                &mut dice,
                "mushrooms",
                "greyhaven-forest-floor.kit.mushrooms".to_owned(),
                [x + 0.7 * sin, z - 0.7 * cos],
                s,
            );
        }
        if dice.unit() < 0.35 {
            let a = dice.range(0., std::f64::consts::TAU);
            let s = dice.range(0.85, 1.15);
            floor(
                out,
                &mut dice,
                "branches",
                "greyhaven-deadwood.kit.branches-scatter".to_owned(),
                [x + 2.5 * a.cos(), z + 2.5 * a.sin()],
                s,
            );
        }
    }

    // Needle litter over the stands' floor and ferns over their damp ground, both patchy.
    for (mut dice, [x, z]) in cells(forest, LITTER_CELL, 0x4c49_5454) {
        if dice.unit() >= LITTER_CHANCE * density || stand(x, z) < STAND {
            continue;
        }
        let scale = dice.range(1.0, 1.5);
        floor(
            out,
            &mut dice,
            "litter",
            "greyhaven-pines.kit.needle-litter".to_owned(),
            [x, z],
            scale,
        );
    }
    for (mut dice, [x, z]) in cells(forest, FERN_CELL, 0x4645_524e) {
        if dice.unit() >= FERN_CHANCE
            || stand(x, z) < EDGE
            || (site.water(x, z) >= DAMP_WATER && site.hollow(x, z) <= HOLLOW)
        {
            continue;
        }
        let asset = if dice.unit() < 0.35 {
            "greyhaven-forest-floor.kit.fern-large"
        } else {
            "greyhaven-forest-floor.kit.fern"
        };
        let scale = dice.range(0.85, 1.2);
        floor(out, &mut dice, "fern", asset.to_owned(), [x, z], scale);
    }

    // Bracken on the stands' edges and in the clearings' margins; mossy stones on rugged slopes.
    for (mut dice, [x, z]) in cells(forest, BRACKEN_CELL, 0x4252_4143) {
        let s = stand(x, z);
        if dice.unit() >= BRACKEN_CHANCE || !(EDGE - 0.08..STAND - 0.04).contains(&s) {
            continue;
        }
        let scale = dice.range(0.85, 1.2);
        floor(
            out,
            &mut dice,
            "bracken",
            "greyhaven-forest-floor.kit.bracken".to_owned(),
            [x, z],
            scale,
        );
    }
    for (mut dice, [x, z]) in cells(forest, STONES_CELL, 0x5354_4f4e) {
        if dice.unit() >= STONES_CHANCE || site.slope(x, z) < RUGGED {
            continue;
        }
        let scale = dice.range(0.8, 1.3);
        floor(
            out,
            &mut dice,
            "stones",
            "greyhaven-old-growth.kit.stones-mossy".to_owned(),
            [x, z],
            scale,
        );
    }
}

/// The taiga's stand noise's lattice (metres): old stands where it is high.
const TAIGA_STAND_METRES: f64 = 60.;
/// Stand noise from which a stand is old growth, and below which its edge begins.
const OLD_STAND: f64 = 0.56;
const OPEN_STAND: f64 = 0.4;
/// Within this many metres below a forest's highest trunk the taiga thins toward its tree line:
/// Scots and windswept pines, little young growth, more stones.
const HIGH_BAND: f64 = 25.;
/// The share of trunks that are snags.
const SNAG_SHARE: f64 = 0.05;
/// Young growth's grid (metres) and its chance inside, on a stand's edge and at the forest's
/// edge; saplings are a share of it.
const YOUNG_TAIGA_CELL: f64 = 7.;
const YOUNG_INSIDE: f64 = 0.22;
const YOUNG_OPEN: f64 = 0.45;
const YOUNG_EDGE: f64 = 0.65;
const SAPLING_SHARE: f64 = 0.35;
/// Small growth keeps this far from a trunk's centre (metres).
const YOUNG_FROM_TRUNK: f64 = 1.6;
/// Floor cover's grids (metres) and chances.
const TAIGA_LITTER_CELL: f64 = 10.;
const TAIGA_LITTER_CHANCE: f64 = 0.5;
const TAIGA_MOSS_CELL: f64 = 11.;
const TAIGA_MOSS_CHANCE: f64 = 0.35;
const TAIGA_FERN_CELL: f64 = 8.;
const TAIGA_FERN_DAMP: f64 = 0.55;
const TAIGA_FERN_DRY: f64 = 0.06;
const TAIGA_STONES_CELL: f64 = 9.;
const TAIGA_BRANCHES_CELL: f64 = 16.;
const TAIGA_BRANCHES_CHANCE: f64 = 0.3;

/// A conifer the taiga draws over a trunk: its stem in `greyhaven-pines`, its bark's radius at
/// the foot at scale 1 (the descriptor's `trunk.foot`, or its collision tube's where it declares
/// none) and the scales it may take. A tree is scaled so its foot fills its trunk's collider.
#[derive(Clone, Copy)]
struct Stem {
    kind: &'static str,
    stem: &'static str,
    foot: f64,
    scale: [f64; 2],
}

const SPRUCE_GIANT: Stem = Stem {
    kind: "giant",
    stem: "spruce-giant",
    foot: 0.6,
    scale: [0.62, 0.95],
};
const SILVER_FIR_GIANT: Stem = Stem {
    kind: "giant",
    stem: "silver-fir-giant",
    foot: 0.64,
    scale: [0.62, 0.95],
};
const SCOTS_PINE_GIANT: Stem = Stem {
    kind: "giant",
    stem: "scots-pine-giant",
    foot: 0.54,
    scale: [0.65, 1.],
};
const SPRUCE_POLE: Stem = Stem {
    kind: "pole",
    stem: "spruce-pole",
    foot: 0.27,
    scale: [0.9, 1.25],
};
const SPRUCE: Stem = Stem {
    kind: "spruce",
    stem: "spruce",
    foot: 0.4,
    scale: [0.85, 1.25],
};
const SCOTS_PINE: Stem = Stem {
    kind: "pine",
    stem: "scots-pine",
    foot: 0.36,
    scale: [0.85, 1.2],
};
const WINDSWEPT: Stem = Stem {
    kind: "windswept",
    stem: "scots-pine-windswept",
    foot: 0.33,
    scale: [0.85, 1.25],
};
const SNAG: Stem = Stem {
    kind: "snag",
    stem: "pine-dead",
    foot: 0.37,
    scale: [0.85, 1.2],
};

impl Out {
    /// A walk-through placement drawn over the existing collider `over`.
    fn dress(
        &mut self,
        id: String,
        kind: &'static str,
        asset: String,
        at: [f64; 3],
        yaw: u16,
        scale: f64,
        over: u32,
        cull: Cull,
        tint: i8,
    ) {
        self.put(
            id,
            kind,
            asset,
            at,
            yaw,
            [scale; 3],
            false,
            Some(cull),
            tint,
        );
        if let Some(placed) = self.placed.last_mut() {
            placed.fallback_collider = Some(over);
        }
    }
}

/// A yaw (65 536 per turn about +Y) turning a piece's +X to `angle` (radians from +X toward -Z).
fn yaw_toward(angle: f64) -> u16 {
    let turns = (-angle).rem_euclid(std::f64::consts::TAU) / std::f64::consts::TAU;
    ((turns * 65_536.).round() as u32 % 65_536) as u16
}

/// A closed boreal forest (#2102) over `forest`'s own trunks. Each trunk the land grew in it is
/// drawn as a conifer of its stand: in old stands (stand noise from [`OLD_STAND`]) mostly
/// `greyhaven-pines`' giant spruces, silver firs and Scots pines over pole-stage spruces;
/// elsewhere spruces, pole spruces and Scots pines; within [`HIGH_BAND`] of the forest's highest
/// trunk Scots and windswept pines leaning away from the west wind; a share of snags anywhere.
/// Between them young spruces and saplings, thickest on the stands' and the forest's edges and
/// thinning toward the tree line; on the floor needle litter, moss, ferns in the damp, mossy
/// stones on rugged and high ground, fallen branches and roots round the giants. Only the trees
/// on the trunks are full-size; nothing added collides.
#[expect(clippy::too_many_lines, reason = "one forest's layers in order")]
fn taiga(site: &Site, forest: &design::Forest, out: &mut Out) {
    let name = slug(&forest.name);
    let stand = |x: f64, z: f64| noise(forest.seed ^ 0x5441_4947, x, z, TAIGA_STAND_METRES);
    let trunks: Vec<&StaticCollider> = site
        .land_trunks
        .iter()
        .filter(|collider| {
            site.land
                .forest_at(collider.position[0], collider.position[2])
                .is_some_and(|grows| grows.seed == forest.seed)
        })
        .collect();
    let at =
        |collider: &StaticCollider| [metres(collider.position[0]), metres(collider.position[2])];
    let highest = trunks
        .iter()
        .map(|collider| {
            let [x, z] = at(collider);
            site.ground(x, z)
        })
        .fold(f64::NEG_INFINITY, f64::max);
    let upper = |x: f64, z: f64| highest - site.ground(x, z) < HIGH_BAND;
    // The trees over the trunks.
    let mut giants: Vec<([f64; 2], f64)> = Vec::new();
    for collider in &trunks {
        let [x, z] = at(collider);
        let half = metres(collider.half_extents[0].min(collider.half_extents[2]));
        let mut dice = Dice::at(forest.seed, 0x0054_5255_4e4b, i64::from(collider.id), 0);
        let pick = dice.unit();
        let stem = if pick < SNAG_SHARE {
            SNAG
        } else if upper(x, z) {
            if dice.unit() < 0.6 {
                WINDSWEPT
            } else {
                SCOTS_PINE
            }
        } else if stand(x, z) >= OLD_STAND {
            match dice.unit() {
                p if p < 0.27 => SPRUCE_GIANT,
                p if p < 0.42 => SILVER_FIR_GIANT,
                p if p < 0.6 => SCOTS_PINE_GIANT,
                p if p < 0.85 => SPRUCE_POLE,
                _ => SPRUCE,
            }
        } else {
            match dice.unit() {
                p if p < 0.5 => SPRUCE,
                p if p < 0.8 => SPRUCE_POLE,
                _ => SCOTS_PINE,
            }
        };
        let scale =
            (half * 1.15 / stem.foot * dice.range(0.92, 1.08)).clamp(stem.scale[0], stem.scale[1]);
        let asset = pines(stem.stem, dice.below(3));
        // The windswept pine leans towards its +X: away from the prevailing west wind.
        let yaw = if stem.kind == "windswept" {
            yaw_toward(dice.range(-0.35, 0.35))
        } else {
            dice.yaw()
        };
        let foot = site.trunk_foot(x, z, stem.foot * scale);
        let tint = dice.tint();
        out.dress(
            format!("taiga-{name}-tree-{}", collider.id),
            stem.kind,
            asset,
            [x, foot, z],
            yaw,
            scale,
            collider.id,
            Cull::Always,
            tint,
        );
        if stem.kind == "giant" {
            giants.push(([x, z], scale));
        }
    }

    // Small growth: walk-through, never on a way, a pad or water, kept off the trunks.
    let edge = |x: f64, z: f64| {
        [(8., 0.), (-8., 0.), (0., 8.), (0., -8.)]
            .iter()
            .any(|(dx, dz)| !grows(site, forest, x + dx, z + dz))
    };
    let mut young = 0;
    for (mut dice, [x, z]) in cells(forest, YOUNG_TAIGA_CELL, 0x0059_4f55_4e47) {
        let chance = if !grows(site, forest, x, z) {
            continue;
        } else if edge(x, z) {
            YOUNG_EDGE
        } else if stand(x, z) < OPEN_STAND {
            YOUNG_OPEN
        } else {
            YOUNG_INSIDE
        };
        let chance = if upper(x, z) { chance * 0.3 } else { chance };
        if dice.unit() >= chance
            || !site.trunks.clear_by(x, z, 0.2, Some(YOUNG_FROM_TRUNK))
            || !site.free(x, z, 0.8, FROM_ROAD)
            || site.slope(x, z) > STEEPEST_TREE
        {
            continue;
        }
        let (kind, asset, scale, cull) = if dice.unit() < SAPLING_SHARE {
            (
                "sapling",
                pines("pine-sapling", dice.below(3)),
                dice.range(0.8, 1.25),
                Cull::Near,
            )
        } else {
            (
                "young",
                pines("spruce-young", dice.below(3)),
                dice.range(0.5, 0.9),
                Cull::Mid,
            )
        };
        let foot = site.trunk_foot(x, z, 0.15);
        let yaw = dice.yaw();
        let tint = dice.tint();
        out.put(
            format!("taiga-{name}-{kind}-{young}"),
            kind,
            asset,
            [x, foot, z],
            yaw,
            [scale; 3],
            false,
            Some(cull),
            tint,
        );
        young += 1;
    }

    // The floor.
    let mut cover = 0;
    let mut floor = |out: &mut Out,
                     dice: &mut Dice,
                     kind: &'static str,
                     asset: String,
                     [x, z]: [f64; 2],
                     scale: f64| {
        if !site.free(x, z, 0.5, COVER_FROM_ROAD) || !grows(site, forest, x, z) {
            return;
        }
        let y = site.surface(x, z) - 0.02;
        let yaw = dice.yaw();
        let tint = dice.tint();
        out.put(
            format!("taiga-{name}-{kind}-{cover}"),
            kind,
            asset,
            [x, y, z],
            yaw,
            [scale; 3],
            false,
            Some(Cull::Detail),
            tint,
        );
        cover += 1;
    };
    for (index, &([x, z], scale)) in giants.iter().enumerate() {
        let mut dice = Dice::at(forest.seed, 0x0052_4f4f_5453, index as i64, 0);
        if dice.unit() < 0.3 {
            let asset = if dice.unit() < 0.5 {
                "greyhaven-old-growth.kit.roots-sprawl"
            } else {
                "greyhaven-old-growth.kit.roots-trunk-ring"
            };
            let a = dice.range(0., std::f64::consts::TAU);
            let s = scale * dice.range(1.0, 1.25);
            floor(
                out,
                &mut dice,
                "roots",
                asset.to_owned(),
                [x + 0.6 * a.cos(), z + 0.6 * a.sin()],
                s,
            );
        }
    }
    for (mut dice, [x, z]) in cells(forest, TAIGA_LITTER_CELL, 0x004c_4954_5452) {
        if dice.unit() >= TAIGA_LITTER_CHANCE || upper(x, z) && dice.unit() < 0.5 {
            continue;
        }
        let scale = dice.range(1.0, 1.6);
        floor(
            out,
            &mut dice,
            "litter",
            "greyhaven-pines.kit.needle-litter".to_owned(),
            [x, z],
            scale,
        );
    }
    for (mut dice, [x, z]) in cells(forest, TAIGA_MOSS_CELL, 0x4d4f_5353) {
        if dice.unit() >= TAIGA_MOSS_CHANCE {
            continue;
        }
        let asset = if dice.unit() < 0.6 {
            "moss.kit.ground-mat"
        } else {
            "moss.kit.scatter"
        };
        let scale = dice.range(0.9, 1.5);
        floor(out, &mut dice, "moss", asset.to_owned(), [x, z], scale);
    }
    for (mut dice, [x, z]) in cells(forest, TAIGA_FERN_CELL, 0x0046_4552_4e53) {
        let damp = site.water(x, z) < DAMP_WATER || site.hollow(x, z) > HOLLOW;
        let chance = if damp {
            TAIGA_FERN_DAMP
        } else {
            TAIGA_FERN_DRY
        };
        if dice.unit() >= chance || upper(x, z) {
            continue;
        }
        let asset = match dice.below(5) {
            0 => "greyhaven-forest-floor.kit.fern-large",
            1 => "greyhaven-old-growth.kit.fern-polypody",
            2 if edge(x, z) || stand(x, z) < OPEN_STAND => "greyhaven-forest-floor.kit.bracken",
            _ => "greyhaven-forest-floor.kit.fern",
        };
        let scale = dice.range(0.85, 1.2);
        floor(out, &mut dice, "fern", asset.to_owned(), [x, z], scale);
    }
    for (mut dice, [x, z]) in cells(forest, TAIGA_STONES_CELL, 0x0053_544f_4e45) {
        let chance = if upper(x, z) {
            0.45
        } else if site.slope(x, z) >= RUGGED {
            0.35
        } else {
            0.04
        };
        if dice.unit() >= chance {
            continue;
        }
        let scale = dice.range(0.8, 1.4);
        floor(
            out,
            &mut dice,
            "stones",
            "greyhaven-old-growth.kit.stones-mossy".to_owned(),
            [x, z],
            scale,
        );
    }
    for (mut dice, [x, z]) in cells(forest, TAIGA_BRANCHES_CELL, 0x0042_5241_4e43) {
        if dice.unit() >= TAIGA_BRANCHES_CHANCE {
            continue;
        }
        let pick = dice.below(6);
        let asset = match pick {
            0..=2 => "greyhaven-deadwood.kit.branches-scatter",
            3 | 4 => "greyhaven-old-growth.kit.branches-mossy",
            _ => "greyhaven-forest-floor.kit.mushrooms",
        };
        let scale = dice.range(0.85, 1.2);
        floor(out, &mut dice, "deadwood", asset.to_owned(), [x, z], scale);
    }
}

/// The marsh plants a shore or a bank grows, by share.
const WATERSIDE_PLANTS: [(&str, f64); 4] = [
    ("greyhaven-marsh-plants.kit.reeds-edge", 0.35),
    ("greyhaven-marsh-plants.kit.rushes", 0.3),
    ("greyhaven-marsh-plants.kit.sedge-tussock", 0.25),
    ("greyhaven-marsh-plants.kit.cattails", 0.1),
];

/// The river-stones kit's pieces for a bank and for a channel's edge.
const BANK_STONES: [&str; 4] = [
    "river-stones.kit.bank-1",
    "river-stones.kit.bank-2",
    "river-stones.kit.bar-1",
    "river-stones.kit.bar-2",
];
const CHANNEL_STONES: [&str; 5] = [
    "river-stones.kit.boulder-1",
    "river-stones.kit.boulder-2",
    "river-stones.kit.boulder-3",
    "river-stones.kit.step-1",
    "river-stones.kit.step-2",
];

/// A zone's waterside (#2102): reeds, rushes, sedge and cattails round its designed lakes, where
/// the ground meets the surface and a little into the water, with mossy stones between them; along
/// its designed rivers rushes and sedge on the banks and the river-stones kit's bank stones and
/// boulders at the channel's edge. Walk-through: the river stones are ground detail, which the
/// clients set on the drawn ground.
fn waterside(site: &Site, out: &mut Out) {
    let design = site.land.design;
    let pick_plant = |dice: &mut Dice| {
        let pick = dice.unit();
        let mut sum = 0.;
        WATERSIDE_PLANTS
            .iter()
            .find(|(_, share)| {
                sum += share;
                pick < sum
            })
            .map_or(WATERSIDE_PLANTS[0].0, |(asset, _)| asset)
    };
    let ways_clear = |x: f64, z: f64| {
        site.road(x, z) >= COVER_FROM_ROAD + 0.5
            && !site.zone.on_pad(units(x), units(z), units(1.))
            && site
                .posts
                .iter()
                .all(|&[px, pz, r]| (px - x).hypot(pz - z) >= r)
            && site.bodies.clear(x, z, 0.3)
    };
    let mut n = 0;
    for lake in &design.lakes {
        let [cx, cz] = lake.centre.map(metres);
        let [rx, rz] = lake.radii.map(metres);
        let level = metres(lake.surface);
        let perimeter =
            std::f64::consts::PI * (3. * (rx + rz) - ((3. * rx + rz) * (rx + 3. * rz)).sqrt());
        let steps = (perimeter / 1.6).ceil() as i64;
        let salt = splitmix64(u64::from(lake.name.len() as u32) ^ 0x0053_484f_5245);
        // How much of a named stretch of shore (a reed bay, a boulder shore) the shore at angle
        // `a` is (#2102).
        let stretch = |kind: &str, a: f64| {
            lake.stretches
                .iter()
                .filter(|stretch| stretch.kind == kind)
                .map(|stretch| stretch.weight(a.to_degrees()))
                .fold(0., f64::max)
        };
        for step in 0..steps {
            let mut dice = Dice::at(salt, 0x4c41_4b45, step, 0);
            let a = step as f64 / steps as f64 * std::f64::consts::TAU + dice.range(-0.004, 0.004);
            let (cos, sin) = (a.cos(), a.sin());
            // The waterline: the first point out along the ray where the ground stands at the
            // surface, wherever the irregular shore (#2102) put it inside the ellipse.
            let Some(f) = (0..140)
                .map(|i| 0.2 + f64::from(i) * 0.006)
                .find(|f| site.ground(cx + f * rx * cos, cz + f * rz * sin) >= level - 0.15)
            else {
                continue;
            };
            let (reeds, boulders) = (stretch("reeds", a), stretch("boulders", a));
            if dice.unit() >= 0.7 + 0.3 * reeds - 0.25 * boulders {
                continue;
            }
            // Partly in the water, partly on the bank; the reed bay's beds reach out into its
            // shallows.
            let out_by = dice.range(-1.2 - 4. * reeds, 1.6);
            let r = |radius: f64| radius * f + out_by;
            let [x, z] = [cx + r(rx) * cos, cz + r(rz) * sin];
            if !ways_clear(x, z) {
                continue;
            }
            let pick = dice.unit();
            let boulder = pick < 0.75 * boulders;
            let stone = !boulder && pick < 0.12 + 0.75 * boulders && out_by > 0.;
            if boulder {
                // The boulder shore: the river-stones kit's boulders on the drawn ground, in and
                // out of the water.
                let asset = CHANNEL_STONES[dice.below(3) as usize];
                let scale = dice.range(1.1, 2.1);
                out.put(
                    format!("waterside-{}-{n}", slug(&lake.name)),
                    "shore-boulders",
                    asset.to_owned(),
                    [x, -0.05, z],
                    dice.yaw(),
                    [scale; 3],
                    false,
                    Some(Cull::Scatter),
                    dice.tint(),
                );
                if let Some(placed) = out.placed.last_mut() {
                    placed.ground_detail = true;
                    placed.cull = None;
                }
                n += 1;
                continue;
            }
            let (kind, asset, scale) = if stone {
                (
                    "shore-stones",
                    "greyhaven-old-growth.kit.stones-mossy",
                    dice.range(0.7, 1.2),
                )
            } else {
                ("shore-plants", pick_plant(&mut dice), dice.range(0.8, 1.3))
            };
            let y = site.surface(x, z).min(level) - 0.03;
            let yaw = dice.yaw();
            let tint = dice.tint();
            out.put(
                format!("waterside-{}-{n}", slug(&lake.name)),
                kind,
                asset.to_owned(),
                [x, y, z],
                yaw,
                [scale; 3],
                false,
                Some(Cull::Near),
                tint,
            );
            n += 1;
        }
    }
    for river in &design.rivers {
        let half = metres(river.half_width);
        let salt = splitmix64(u64::from(river.name.len() as u32) ^ 0x0052_4956_4552);
        let mut station = 0;
        for reach in &river.reaches {
            for pair in reach.points.windows(2) {
                let [a, b] = [pair[0].map(metres), pair[1].map(metres)];
                let length = (b[0] - a[0]).hypot(b[1] - a[1]);
                if length < 1e-3 {
                    continue;
                }
                let (dx, dz) = ((b[0] - a[0]) / length, (b[1] - a[1]) / length);
                let steps = (length / 2.5).ceil() as i64;
                for step in 0..steps {
                    let t = (step as f64 + 0.5) / steps as f64;
                    let centre = [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
                    for side in [-1., 1.] {
                        let mut dice = Dice::at(salt, 0x4241_4e4b, station, side as i64);
                        let pick = dice.unit();
                        let (kind, asset, offset, scale, detail) = if pick < 0.28 {
                            (
                                "bank-stones",
                                BANK_STONES[dice.below(BANK_STONES.len() as u64) as usize],
                                half * dice.range(0.85, 1.15),
                                dice.range(0.7, 1.2),
                                true,
                            )
                        } else if pick < 0.36 {
                            (
                                "channel-stones",
                                CHANNEL_STONES[dice.below(CHANNEL_STONES.len() as u64) as usize],
                                half * dice.range(0.4, 0.85),
                                dice.range(0.6, 1.1),
                                true,
                            )
                        } else if pick < 0.6 {
                            (
                                "bank-plants",
                                pick_plant(&mut dice),
                                half + dice.range(0.3, 1.6),
                                dice.range(0.7, 1.2),
                                false,
                            )
                        } else {
                            continue;
                        };
                        let [x, z] = [
                            centre[0] - dz * side * offset,
                            centre[1] + dx * side * offset,
                        ];
                        if !ways_clear(x, z) || site.road(x, z) < FROM_ROAD {
                            continue;
                        }
                        let yaw = dice.yaw();
                        let tint = dice.tint();
                        // Ground detail stands at its height over the drawn ground.
                        let y = if detail {
                            -0.05
                        } else {
                            site.surface(x, z) - 0.03
                        };
                        out.put(
                            format!("waterside-{}-{n}", slug(&river.name)),
                            kind,
                            asset.to_owned(),
                            [x, y, z],
                            yaw,
                            [scale; 3],
                            false,
                            Some(if detail { Cull::Scatter } else { Cull::Near }),
                            tint,
                        );
                        if detail && let Some(placed) = out.placed.last_mut() {
                            placed.ground_detail = true;
                            placed.cull = None;
                        }
                        n += 1;
                    }
                    station += 1;
                }
            }
        }
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let zone = match args.iter().position(|arg| arg == "--zone") {
        Some(index) => {
            let name = args.get(index + 1).ok_or("--zone needs a zone")?;
            TerrainZone::named(name).ok_or_else(|| format!("no terrain zone {name}"))?
        }
        None => TerrainZone::Greyhaven,
    };
    if zone != TerrainZone::Greyhaven {
        mmorpg_greyhaven::install();
    }
    let mut site = Site::new(zone);
    let mut out = Out {
        placed: Vec::new(),
        next_collider: FIRST_COLLIDER,
        counts: BTreeMap::new(),
    };
    let land = site.land;
    for each in &land.design.forests {
        match each.species {
            design::Species::Taiga => taiga(&site, each, &mut out),
            design::Species::Broadleaf => {}
            _ if each.cover < MIN_COVER => {}
            _ => forest(&mut site, each, &mut out),
        }
    }
    if zone != TerrainZone::Greyhaven {
        waterside(&site, &mut out);
    }
    for (kind, count) in &out.counts {
        eprintln!("{kind}: {count}");
    }
    eprintln!(
        "{} placements, {} colliders",
        out.placed.len(),
        out.next_collider - FIRST_COLLIDER
    );
    let area = if zone == TerrainZone::Greyhaven {
        "cathedral-forest".to_owned()
    } else {
        format!("{}-cathedral-forest", zone.directory())
    };
    println!(
        "{}",
        mmorpg_scenery::layout::dressing_json(&area, &out.placed)?
    );
    Ok(())
}
