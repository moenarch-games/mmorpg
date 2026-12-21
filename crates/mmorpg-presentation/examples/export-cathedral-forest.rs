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
use std::collections::BTreeMap;

use mmorpg_core::rng::splitmix64;
use mmorpg_greyhaven::greyhaven_vale::{self, design, ids, landscape, rares};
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
    scenery: Scenery,
    /// Trunks: existing ones and those placed so far.
    trunks: Obstacles,
    bodies: Obstacles,
    /// Creatures' wander circles, NPCs and the rares' rounds: `(x, z, radius)` metres.
    posts: Vec<[f64; 3]>,
    /// Paths and roam rounds as polylines (metres).
    lines: Vec<Vec<[f64; 2]>>,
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
    fn new() -> Self {
        let scenery = mmorpg_scenery::greyhaven_vale_scenery();
        let definition = greyhaven_vale::greyhaven_vale_definition();
        let mut trunks = Obstacles {
            boxes: BTreeMap::new(),
        };
        let mut bodies = Obstacles {
            boxes: BTreeMap::new(),
        };
        let is_trunk = |id: u32| ids::TREES.contains(&id) || ids::REGION_TREES.contains(&id);
        // This composition's own colliders (their meshes and footprints), once generated, are no
        // obstacle to itself.
        let own = |id: u32| (FIRST_COLLIDER..=LAST_COLLIDER).contains(&id);
        for collider in definition.colliders() {
            if collider.id == ids::GROUND
                || greyhaven_vale::is_boundary_wall_id(collider.id)
                || own(collider.id)
            {
                continue;
            }
            let [x, _, z] = collider.position.map(metres);
            let [hx, _, hz] = collider.half_extents.map(metres);
            if is_trunk(collider.id) {
                trunks.add([x, z], [x, z], FROM_TRUNK);
            } else {
                bodies.add([x - hx, z - hz], [x + hx, z + hz], FROM_BODY);
            }
        }
        for mesh in definition.static_meshes() {
            if own(mesh.id) || greyhaven_vale::is_boundary_wall(mesh) {
                continue;
            }
            let Ok(bounds) = mesh.bounds() else { continue };
            let [x, _, z] = bounds.position.map(metres);
            let [hx, _, hz] = bounds.half_extents.map(metres);
            bodies.add([x - hx, z - hz], [x + hx, z + hz], FROM_BODY);
        }
        let content = greyhaven_vale::content();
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
        let to_metres = |points: &[[i32; 2]]| -> Vec<[f64; 2]> {
            points
                .iter()
                .map(|p| [metres(p[0]), metres(p[1])])
                .collect()
        };
        let mut lines: Vec<Vec<[f64; 2]>> = landscape::data()
            .paths
            .iter()
            .map(|path| to_metres(&path.points))
            .collect();
        let round: Vec<[i32; 2]> = rares::deserter_route()
            .stops
            .iter()
            .map(|stop| stop.at)
            .collect();
        lines.push(to_metres(&round));
        Self {
            scenery,
            trunks,
            bodies,
            posts,
            lines,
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
        let river = design::river_distance(point[0], point[1]);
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
            .all(|(dx, dz)| greyhaven_vale::inside_walls(ux + dx, uz + dz))
            && !design::on_pad(ux, uz, units(FROM_PAD + radius))
            && !design::in_lake(ux, uz, units(FROM_WATER + radius))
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
fn grows(forest: &design::Forest, x: f64, z: f64) -> bool {
    design::forest_at(units(x), units(z)).is_some_and(|grows| grows.seed == forest.seed)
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
        tilt: [i16; 2],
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
            tilt,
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
            if dice.unit() >= layer.chance || !(layer.band)(stand(x, z)) || !grows(forest, x, z) {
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
                [0, 0],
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
        if !site.free(x, z, 0.5, COVER_FROM_ROAD) || !grows(forest, x, z) {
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
            [0, 0],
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
            || !grows(forest, x, z)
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
                [0, 0],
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

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut site = Site::new();
    let mut out = Out {
        placed: Vec::new(),
        next_collider: FIRST_COLLIDER,
        counts: BTreeMap::new(),
    };
    for each in &design::data().forests {
        if each.species == design::Species::Broadleaf || each.cover < MIN_COVER {
            continue;
        }
        forest(&mut site, each, &mut out);
    }
    for (kind, count) in &out.counts {
        eprintln!("{kind}: {count}");
    }
    eprintln!(
        "{} placements, {} colliders",
        out.placed.len(),
        out.next_collider - FIRST_COLLIDER
    );
    println!(
        "{}",
        mmorpg_scenery::layout::dressing_json("cathedral-forest", &out.placed)?
    );
    Ok(())
}
