//! Where grass grows, for the clients' grass fields (#1760): render-engine's procedural grass
//! (render-engine#298) natively and on the WebGPU page, three-lighting's `GrassField` on WebGL 2.
//! Presentation only; gameplay never reads it.
//!
//! The renderers generate the blades from square tiles of ground heights and a coverage per
//! [`SPECIES`] (0 none to 255 full density). [`Grass::tile`] gives one per terrain tile
//! ([`crate::tiles::TILE_CELLS`] grid cells, 128 m), on a lattice [`FIELD_STEP`] apart whose
//! cells split along the terrain's own diagonal (render-engine's `TileSplit::AntiDiagonal`), so
//! every blade roots on the drawn ground, refined cells near water (#1625) included.
//!
//! The terrain's own ground decides the open country's grass: grass grows on the turf the near
//! terrain draws and thins where its overlays (forest floor, gravel, mud, sand, paths and rock),
//! its worn roads, plaza and fields cover it; it stays off the roads, fields, the plaza, water and
//! river beds, terrain holes and the footprints of everything that stands on the ground. Short
//! meadow grass is the sward; tall grass grows in drifts and on the banks, dry grass in patches
//! and on the high ground, tussocks in the hollows. Where the art direction composed the ground
//! (Greyhaven Outpost's ground, Stillwater's banks, the Wolfrun ruins: [`COMPOSED`]) the meadow
//! kit's grass placements decide instead, each card's density smoothed onto the lattice as its
//! own species, so lanes, posts and the market square stay as bare as the cards left them;
//! Southmeadow's recipe placements and meadow paint add to its turf. The kit's flowers stay
//! cards; its grass cards are no longer drawn ([`GRASS_CARDS`]).
use mmorpg_scenery::{Biome, Rect, Scenery, TerrainGrid};
use serde::Serialize;

use crate::{
    StaticScene,
    geometry::metres,
    ground::smoothstep,
    terrain::{self, ground_biomes, noise},
    tiles::TILE_CELLS,
};

/// The field's lattice spacing, in metres: a quarter of a terrain cell, fine enough for the
/// verges of a lane and the foot of a wall, and every refined cell's samples (#1625) on it.
pub const FIELD_STEP: f64 = 1.;

/// The meadow kit's grass entries, in [`SPECIES`] order: placed as ground detail they decide
/// the composed areas' coverage, and the field draws them instead of their cards.
pub const GRASS_CARDS: [&str; 4] = [
    "greyhaven-meadow.kit.grass-short",
    "greyhaven-meadow.kit.grass-tall",
    "greyhaven-meadow.kit.grass-clump",
    "greyhaven-meadow.kit.grass-dry",
];

/// The short grass's index into [`SPECIES`] and a tile's coverage channels.
pub const SHORT: usize = 0;

/// The ground details whose ids start with these were composed by the art direction (#1693,
/// #1737, #1750): within their placements' bounds the meadow kit's grass placements alone decide
/// where grass grows. Southmeadow's recipe placements (#782) add to the turf instead.
pub const COMPOSED: [&str; 3] = [
    "outpost-ground:cover:",
    "stillwater-shore:cover:",
    "wolfrun-ruins:cover:",
];

/// One kind of grass (render-engine's `GrassSpecies`, three-lighting's `GrassSpeciesParams` by
/// the same names in camelCase): lengths in metres, colours linear RGB.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Species {
    /// Blades per square metre at full coverage, near the camera.
    pub density: f32,
    /// The shortest and tallest blades.
    pub height: [f32; 2],
    /// The blade's width at its root.
    pub width: f32,
    /// 0 straight, 1 rising upright and bending over near the top.
    pub curvature: f32,
    /// The mean lean of a blade from vertical (radians), outwards from its clump.
    pub lean: f32,
    /// The size of a clump; blades of a clump share height, colour and lean.
    pub clump_size: f32,
    /// How strongly blades follow their clump, 0 to 1: the height, colour and lean they share
    /// and how tufted its centre is. It does not thin the coverage ([`Self::cover_clumping`]).
    pub clumping: f32,
    /// How partial coverage thins, 0 to 1 (render-engine #375): 0 keeps the coverage's share of
    /// the blades evenly everywhere, an even, thinner sward; 1 grows whole clumps at full
    /// density with the ground showing between them (render-engine #340).
    pub cover_clumping: f32,
    pub root_color: [f32; 3],
    pub tip_color: [f32; 3],
    /// The colour of dry blades, mixed in by patches of [`Self::dryness`].
    pub dry_color: [f32; 3],
    pub dryness: f32,
    /// Brightness and hue variation between clumps and blades, 0 to 1.
    pub variation: f32,
    pub perceptual_roughness: f32,
    /// The share of light passing through a blade.
    pub translucency: f32,
    /// How much darker the root is than the tip, 0 to 1.
    pub root_occlusion: f32,
    /// 1 the default response to the wind, 2 bends half as far.
    pub stiffness: f32,
    /// How much noise breaks up the edges of the coverage, 0 to 1.
    pub edge_noise: f32,
    /// The share of broad blades, 0 to 1 (render-engine #341): a few blades per clump grow
    /// twice as wide and a little shorter and darker, like the broader leaves among a meadow's
    /// grasses.
    pub broad_blades: f32,
}

impl Species {
    /// The colour of the ground under dense grass of this species: the blades seen from above
    /// (render-engine's `GrassSpecies::ground_color`), so the field hands over to the terrain
    /// beyond its reach without a line.
    #[must_use]
    pub fn ground_color(&self) -> [f32; 3] {
        let shade = 1. - 0.25 * self.root_occlusion;
        std::array::from_fn(|k| {
            let green =
                (self.root_color[k] + (self.tip_color[k] - self.root_color[k]) * 0.72) * shade;
            green + (self.dry_color[k] * 0.9 - green) * self.dryness * 0.5
        })
    }
}

/// Greyhaven's grass, matched to the meadow kit's grass entries ([`GRASS_CARDS`]) and the art
/// direction's sap and olive greens (`docs/ART_DIRECTION.md`).
pub const SPECIES: [Species; 4] = [
    // Short meadow grass, the sward: fine, dense and soft (the kit's `grass-short`, 0.4 m).
    Species {
        density: 620.,
        height: [0.18, 0.42],
        width: 0.014,
        curvature: 0.45,
        lean: 0.3,
        clump_size: 0.38,
        clumping: 0.5,
        cover_clumping: 0.,
        root_color: [0.016, 0.034, 0.011],
        tip_color: [0.085, 0.18, 0.042],
        dry_color: [0.26, 0.22, 0.1],
        dryness: 0.08,
        variation: 0.55,
        perceptual_roughness: 0.85,
        translucency: 0.25,
        root_occlusion: 0.6,
        stiffness: 1.2,
        edge_noise: 0.55,
        broad_blades: 0.06,
    },
    // Tall meadow grass, in drifts and on the banks (`grass-tall`, 0.9 m).
    Species {
        density: 300.,
        height: [0.45, 0.9],
        width: 0.015,
        curvature: 0.6,
        lean: 0.3,
        clump_size: 0.5,
        clumping: 0.65,
        cover_clumping: 0.,
        root_color: [0.018, 0.038, 0.012],
        tip_color: [0.095, 0.19, 0.045],
        dry_color: [0.28, 0.23, 0.1],
        dryness: 0.12,
        variation: 0.6,
        perceptual_roughness: 0.85,
        translucency: 0.3,
        root_occlusion: 0.65,
        stiffness: 0.9,
        edge_noise: 0.55,
        broad_blades: 0.06,
    },
    // Tussocks: tight clumps of arching, bluer blades in the hollows and at the water
    // (`grass-clump`, 0.6 m).
    Species {
        density: 360.,
        height: [0.3, 0.6],
        width: 0.012,
        curvature: 0.75,
        lean: 0.5,
        clump_size: 0.4,
        clumping: 0.9,
        cover_clumping: 0.5,
        root_color: [0.014, 0.032, 0.014],
        tip_color: [0.07, 0.16, 0.05],
        dry_color: [0.24, 0.2, 0.09],
        dryness: 0.06,
        variation: 0.5,
        perceptual_roughness: 0.85,
        translucency: 0.25,
        root_occlusion: 0.7,
        stiffness: 1.1,
        edge_noise: 0.7,
        broad_blades: 0.,
    },
    // Dry grass: straw-touched patches on the sunny slopes and the high ground (`grass-dry`,
    // 0.55 m), olive rather than pale.
    Species {
        density: 280.,
        height: [0.28, 0.55],
        width: 0.011,
        curvature: 0.65,
        lean: 0.35,
        clump_size: 0.55,
        clumping: 0.7,
        cover_clumping: 0.,
        root_color: [0.03, 0.04, 0.014],
        tip_color: [0.15, 0.155, 0.065],
        dry_color: [0.25, 0.2, 0.095],
        dryness: 0.35,
        variation: 0.55,
        perceptual_roughness: 0.85,
        translucency: 0.3,
        root_occlusion: 0.6,
        stiffness: 0.85,
        edge_noise: 0.5,
        broad_blades: 0.03,
    },
];

/// The colour (sRGB `0xrrggbb`) the ground under the turf takes ([`crate::terrain`]'s tone):
/// the species' [`Species::ground_color`] in the open meadow's usual shares.
#[must_use]
pub fn ground_color() -> u32 {
    const SHARES: [f32; 4] = [0.62, 0.22, 0.08, 0.08];
    let linear: [f32; 3] = std::array::from_fn(|k| {
        SPECIES
            .iter()
            .zip(SHARES)
            .map(|(species, share)| species.ground_color()[k] * share)
            .sum()
    });
    linear.iter().fold(0, |packed, &c| {
        let srgb = if c <= 0.003_130_8 {
            c * 12.92
        } else {
            1.055 * c.powf(1. / 2.4) - 0.055
        };
        (packed << 8) | (srgb.clamp(0., 1.) * 255.).round() as u32
    })
}

/// How thickly the turf of biome `b` grows, 0 to 1: the open meadow's fullest, the woods' and the
/// high ground's thinner, bare ground none. Also how far the ground under it takes the grass's
/// colour ([`crate::terrain`]'s tone).
#[must_use]
pub fn turf(b: Biome) -> f64 {
    match b.name() {
        "meadow" | "foothills" => 1.,
        "hub" | "hollow" => 0.85,
        "highland" => 0.55,
        "woods" => 0.4,
        _ => 0.,
    }
}

/// How far a grass card's density reaches, in metres at its scale 1, by species: about the card's
/// half width (the kit's short, tall and dry cards are 2 m wide, its clump 1.1 m).
const CARD_REACH: [f64; 4] = [1.35, 1.25, 0.85, 1.3];
/// A card's share of full coverage at its centre; neighbouring cards add up.
const CARD_GAIN: f64 = 0.9;
/// How far beyond its placements' bounds a composed area hands over to the turf, in metres.
const COMPOSED_FEATHER: f64 = 6.;
/// How far from a road's edge, from a field's and from water the field stays bare, in metres.
const ROAD_MARGIN: f64 = 0.4;
const FIELD_MARGIN: f64 = 0.5;
/// Shore thinning (#855): nothing within 0.4 m of water, full turf from 2 m.
const SHORE: [f64; 2] = [0.4, 2.];
/// How far from water the banks grow tall grass and tussocks, fading out.
const BANK_METRES: f64 = 6.;

/// A grass card of the meadow kit placed as ground detail: its species and where it stands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Card {
    species: usize,
    x: f64,
    z: f64,
    /// Its density's reach, in metres.
    reach: f64,
}

impl Card {
    /// Resolve a published meadow grass asset into its production coverage source.
    #[must_use]
    pub fn from_asset(asset: &str, x: f64, z: f64, scale: f64) -> Option<Self> {
        let species = GRASS_CARDS.iter().position(|&entry| entry == asset)?;
        Some(Self {
            species,
            x,
            z,
            reach: CARD_REACH[species] * scale,
        })
    }

    /// The inclusive XZ footprint of the influence.
    #[must_use]
    pub fn bounds(self) -> [f64; 4] {
        [
            self.x - self.reach,
            self.z - self.reach,
            self.x + self.reach,
            self.z + self.reach,
        ]
    }
}

/// Accumulate the meadow cards' density onto a square lattice in production species order.
#[must_use]
pub fn project_cards<'a>(
    cards: impl IntoIterator<Item = &'a Card>,
    origin: [f64; 2],
    step: f64,
    samples: usize,
) -> Vec<[f64; 4]> {
    let [x0, z0] = origin;
    let mut coverage = vec![[0.; 4]; samples * samples];
    for card in cards {
        let [xmin, zmin, xmax, zmax] = card.bounds();
        for l in span(zmin, zmax, z0, step, samples) {
            for k in span(xmin, xmax, x0, step, samples) {
                let (x, z) = (x0 + k as f64 * step, z0 + l as f64 * step);
                let d2 = ((x - card.x).powi(2) + (z - card.z).powi(2)) / (card.reach * card.reach);
                if d2 < 1. {
                    coverage[l * samples + k][card.species] += CARD_GAIN * (1. - d2) * (1. - d2);
                }
            }
        }
    }
    coverage
}

fn coverage_byte(value: f64) -> u8 {
    (value.clamp(0., 1.) * 255.).round() as u8
}

/// Quantize accumulated coverage to the renderer's four-byte representation.
#[must_use]
pub fn pack_coverage(coverage: [f64; 4], gain: f64) -> [u8; 4] {
    coverage.map(|value| coverage_byte(value * gain))
}

/// One tile of the field: heights and the coverage of each of [`SPECIES`] on a lattice of
/// `samples × samples` points spanning `size` metres from `origin` (world x, z), rows along +z,
/// its cells split along the anti-diagonal (render-engine's `TileSplit::AntiDiagonal`).
#[derive(Clone, Debug, PartialEq)]
pub struct FieldTile {
    pub origin: [f32; 2],
    pub size: f32,
    pub samples: u32,
    /// World y of every sample (m), row-major.
    pub heights: Vec<f32>,
    /// Coverage of each species at every sample, 0 none to 255 full density.
    pub coverage: Vec<[u8; 4]>,
}

/// Grass cover over the terrain grid.
#[derive(Clone, Debug)]
pub struct Grass {
    grid: TerrainGrid,
    /// Per grid sample, how thickly the turf grows (0–1), before the shores thin it.
    density: Vec<f32>,
    /// Ground nothing grows on: footprints of what stands there, terrain holes, the plaza and
    /// the fields, in units.
    blocked: Vec<Rect>,
    /// Road centre lines (metres) and the half widths kept bare (metres).
    roads: Vec<(Vec<[f64; 2]>, f64)>,
    /// Still water: centres and radii, in metres.
    waters: Vec<([f64; 2], [f64; 2])>,
    greyhaven: bool,
    /// The terrain zone's land, whose designed rivers grass keeps off.
    land: Option<&'static mmorpg_greyhaven::land::Land>,
    /// The meadow kit's grass cards: the composed areas' and Southmeadow's.
    cards: Vec<Card>,
    /// The composed areas' bounds, metres `[x0, z0, x1, z1]`.
    composed: Vec<[f64; 4]>,
    /// Terrain tiles across and along the grid.
    tiles: [usize; 2],
}

/// Per grid sample of `g`, how thickly the turf grows (0–1); `cover` holds how much the
/// terrain's overlays and worn ground cover each sample.
fn fields(g: &TerrainGrid, cover: &[f64]) -> Vec<f32> {
    let biomes = ground_biomes(g);
    (0..g.columns * g.rows)
        .map(|i| {
            if matches!(g.biomes[i].name(), "lake bed" | "rock" | "snow") {
                0.
            } else {
                (turf(biomes[i]) * (1. - cover[i]).clamp(0., 1.)) as f32
            }
        })
        .collect()
}

/// The lattice indices (of `n` a side, `step` apart from `origin`) within `[lo, hi]` metres.
fn span(lo: f64, hi: f64, origin: f64, step: f64, n: usize) -> std::ops::Range<usize> {
    let first = ((lo - origin) / step).ceil().max(0.);
    let last = ((hi - origin) / step).floor().min((n - 1) as f64);
    if last < first {
        0..0
    } else {
        first as usize..last as usize + 1
    }
}

/// The share of its turf a sample keeps under a closed taiga canopy (#2102): a few tufts in the
/// needles and moss, the woods' grass gone.
const TAIGA_TURF: f32 = 0.12;

/// Thins `density` (per sample of `g`) under the terrain zone's taiga forests (#2102,
/// design species `taiga`), whose floor is needles and moss. A zone without taiga is untouched.
fn thin_under_taiga(s: &Scenery, g: &TerrainGrid, density: &mut [f32]) {
    use mmorpg_greyhaven::greyhaven_vale::design::Species;
    let Some(land) = s.terrain_land() else {
        return;
    };
    if !land
        .design
        .forests
        .iter()
        .any(|forest| forest.species == Species::Taiga)
    {
        return;
    }
    for (k, turf) in density.iter_mut().enumerate() {
        if *turf <= 0. {
            continue;
        }
        let [x, z] = g.index_xz(k);
        if land
            .forest_at(x, z)
            .is_some_and(|forest| forest.species == Species::Taiga && forest.cover >= 30)
        {
            *turf *= TAIGA_TURF;
        }
    }
}

impl Grass {
    /// The cover over `scene`'s terrain, which was built from `s`. Built once per scene, apart
    /// from it, so a scene that draws no grass pays nothing for it.
    #[must_use]
    pub fn new(scene: &StaticScene, s: &Scenery) -> Self {
        let g = scene.terrain.grid();
        let mut density = fields(g, &scene.terrain.grass_cover());
        thin_under_taiga(s, g, &mut density);
        Self::with_fields(s, g, density)
    }

    /// The per-sample turf, most of the cover's cost, serialized for [`Self::from_seed`] in a
    /// client that derived `scene` elsewhere (#855).
    #[must_use]
    pub fn seed(&self, scene: &StaticScene) -> Vec<u8> {
        postcard::to_allocvec(&(scene.prefix.as_str(), &self.density))
            .expect("the grass seed is plain data")
    }

    /// The cover over `scene`'s terrain from a [`Self::seed`] of the same scene, which was built
    /// from `s`: `None` for damaged bytes or another scene's.
    #[must_use]
    pub fn from_seed(bytes: &[u8], scene: &StaticScene, s: &Scenery) -> Option<Self> {
        let (prefix, density): (String, Vec<f32>) = postcard::from_bytes(bytes).ok()?;
        let g = scene.terrain.grid();
        (prefix == scene.prefix && density.len() == g.columns * g.rows)
            .then(|| Self::with_fields(s, g, density))
    }

    /// The cover of `density` over `g`, kept off everything standing on the ground.
    fn with_fields(s: &Scenery, g: &TerrainGrid, density: Vec<f32>) -> Self {
        let mut blocked: Vec<Rect> = s
            .props
            .iter()
            .filter(|prop| prop.collider.is_some())
            .map(|prop| prop.footprint().expanded(25))
            .collect();
        blocked.extend(s.collision_surfaces.iter().map(|mesh| {
            let bound = |axis: usize, pick: fn(i32, i32) -> i32| {
                mesh.vertices
                    .iter()
                    .map(|p| p[axis] + mesh.position[axis])
                    .reduce(pick)
                    .unwrap_or(mesh.position[axis])
            };
            Rect {
                min: [bound(0, i32::min), bound(2, i32::min)],
                max: [bound(0, i32::max), bound(2, i32::max)],
            }
            .expanded(25)
        }));
        blocked.extend(s.terrain_holes.iter().map(|hole| hole.expanded(100)));
        let margin = (FIELD_MARGIN * 100.) as i32;
        blocked.extend(s.farmland().iter().map(|field| field.expanded(margin)));
        if let Some((lo, hi)) = terrain::bounds(g, "plaza") {
            let units = |v: f64| (v * 100.).round() as i32;
            blocked.push(Rect {
                min: lo.map(units),
                max: hi.map(units),
            });
        }
        // The walk-in cottages (#843) have no house box, but nothing grows on their floors.
        blocked.extend(
            s.houses()
                .iter()
                .map(|house| Rect::around(house.centre, house.half()).expanded(25)),
        );
        blocked.extend(s.built().iter().map(|built| built.expanded(25)));
        let mut cards = Vec::new();
        let mut composed: Vec<[f64; 4]> = Vec::new();
        let mut area = [[
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ]; COMPOSED.len()];
        for placed in crate::world_dressing::placed(s) {
            if !placed.ground_detail {
                continue;
            }
            let [x, z] = [placed.position[0], placed.position[2]].map(metres);
            let scale = placed
                .scale
                .into_iter()
                .map(|v| f64::from(v) / 1000.)
                .fold(0., f64::max)
                .max(0.5);
            let Some(card) = Card::from_asset(&placed.asset, x, z, scale) else {
                continue;
            };
            cards.push(card);
            if let Some(k) = COMPOSED.iter().position(|p| placed.id.starts_with(p)) {
                let a = &mut area[k];
                *a = [a[0].min(x), a[1].min(z), a[2].max(x), a[3].max(z)];
            }
        }
        composed.extend(area.into_iter().filter(|a| a[0] <= a[2]));
        let (cells_x, cells_z) = (g.columns - 1, g.rows - 1);
        Self {
            grid: g.clone(),
            density,
            blocked,
            roads: s
                .roads
                .iter()
                .map(|road| {
                    (
                        road.points.iter().map(|p| p.map(metres)).collect(),
                        metres(road.half_width),
                    )
                })
                .collect(),
            waters: s
                .water
                .iter()
                .map(|water| (water.centre.map(metres), water.radii.map(metres)))
                .collect(),
            greyhaven: s.greyhaven(),
            land: s.terrain_land(),
            cards,
            composed,
            tiles: [cells_x.div_ceil(TILE_CELLS), cells_z.div_ceil(TILE_CELLS)],
        }
    }

    /// How many field tiles there are: one per terrain tile, row-major
    /// ([`crate::tiles::Tiles::tiles`]' order).
    #[must_use]
    pub const fn tile_count(&self) -> usize {
        self.tiles[0] * self.tiles[1]
    }

    /// Tile `index`'s square, metres `[x0, z0, x1, z1]`.
    #[must_use]
    pub fn tile_rect(&self, index: usize) -> [f64; 4] {
        let g = &self.grid;
        let (column, row) = (index % self.tiles[0], index / self.tiles[0]);
        let [x0, z0] = g
            .sample_xz(column * TILE_CELLS, row * TILE_CELLS)
            .map(metres);
        let size = TILE_CELLS as f64 * metres(g.step);
        [x0, z0, x0 + size, z0 + size]
    }

    /// The horizontal distance (metres) from `eye` to tile `index`'s square.
    #[must_use]
    pub fn distance(&self, index: usize, eye: [f64; 3]) -> f64 {
        let [x0, z0, x1, z1] = self.tile_rect(index);
        let dx = (x0 - eye[0]).max(eye[0] - x1).max(0.);
        let dz = (z0 - eye[2]).max(eye[2] - z1).max(0.);
        (dx * dx + dz * dz).sqrt()
    }

    /// Metres from `(x, z)` to the nearest still or running water's edge, at most `limit`:
    /// negative in still water and river channels, zero on the brook's wet banks.
    fn wet(&self, x: f64, z: f64, limit: f64) -> f64 {
        let mut nearest = limit;
        for ([cx, cz], [rx, rz]) in &self.waters {
            let (dx, dz) = ((x - cx) / rx, (z - cz) / rz);
            if dx.abs() > 1. + limit / rx || dz.abs() > 1. + limit / rz {
                continue;
            }
            let norm = (dx * dx + dz * dz).sqrt();
            nearest = nearest.min((norm - 1.) * rx.min(*rz));
        }
        let units = |v: f64| (v * 100.).round() as i32;
        let (ux, uz) = (units(x), units(z));
        if let Some(land) = self.land {
            let river = land.river_distance(ux, uz);
            if river != i64::MAX {
                nearest = nearest.min(river as f64 / 100.);
            }
        }
        if self.greyhaven && mmorpg_greyhaven::greyhaven_vale::brook::wet_ground(ux, uz) {
            nearest = nearest.min(0.);
        }
        nearest
    }

    /// Each species' share of the turf at grid sample `(x, z)` of biome `b`, `bank` how much of
    /// a bank it is (1 at the water) and `paint` Southmeadow's meadow paint.
    fn shares(b: Biome, x: f64, z: f64, bank: f64, paint: f64) -> [f64; 4] {
        // Tall drifts, dry patches and tussocks, as each ground grows them.
        let [tall, dry, clump] = match b.name() {
            "meadow" | "foothills" => [1., 1., 0.5],
            "hub" => [0.35, 0.7, 0.3],
            "hollow" => [0.8, 0.3, 1.],
            "highland" => [0.4, 1.6, 0.6],
            "woods" => [0.25, 0.2, 0.7],
            _ => [0.6, 0.6, 0.5],
        };
        let drift = smoothstep(0.48, 0.74, noise(x, z, 9., 6107.));
        let tall = (0.7 * drift * tall + 0.65 * bank)
            .max(0.55 * paint)
            .min(0.85);
        let dry = ((noise(x, z, 18., 6101.) - 0.6) * 2.2).clamp(0., 0.4) * dry * (1. - bank);
        let clump = (clump * 0.2 * (0.3 + noise(x, z, 6., 6113.)) + 0.25 * bank).min(0.45);
        let mut shares = [0., tall, clump, dry.min(0.5)];
        let others: f64 = shares.iter().sum();
        if others > 1. {
            shares = shares.map(|share| share / others);
        }
        shares[SHORT] = (1. - shares.iter().sum::<f64>()).max(0.);
        shares
    }

    /// Terrain tile `index`'s field, or `None` where no grass grows in it.
    #[must_use]
    pub fn tile(&self, index: usize) -> Option<FieldTile> {
        let g = &self.grid;
        let step = metres(g.step);
        let sub = (step / FIELD_STEP).round().max(1.) as usize;
        let fine = step / sub as f64;
        let (column, row) = (index % self.tiles[0], index / self.tiles[0]);
        let (c0, r0) = (column * TILE_CELLS, row * TILE_CELLS);
        let rect = self.tile_rect(index);
        let [x0, z0, ..] = rect;
        let overlaps = |r: [f64; 4], by: f64, of: [f64; 4]| {
            r[0] - by <= of[2] && r[2] + by >= of[0] && r[1] - by <= of[3] && r[3] + by >= of[1]
        };
        let cards: Vec<&Card> = self
            .cards
            .iter()
            .filter(|card| overlaps([card.x, card.z, card.x, card.z], card.reach, rect))
            .collect();
        let composed: Vec<[f64; 4]> = self
            .composed
            .iter()
            .copied()
            .filter(|area| overlaps(*area, COMPOSED_FEATHER, rect))
            .collect();
        // The grid samples' turf as species coverage, and how near water each is.
        let side = TILE_CELLS + 1;
        let mut coarse = vec![[0f64; 4]; side * side];
        let mut wet = vec![f64::INFINITY; side * side];
        let mut grows = !cards.is_empty();
        for j in 0..side {
            for i in 0..side {
                let (c, r) = (c0 + i, r0 + j);
                if c >= g.columns || r >= g.rows {
                    continue;
                }
                let k = r * g.columns + c;
                let [x, z] = g.sample_xz(c, r).map(metres);
                wet[j * side + i] = self.wet(x, z, BANK_METRES + step);
                let turf = f64::from(self.density[k]);
                if turf <= 0. {
                    continue;
                }
                // Southmeadow's meadow paint thickens its turf.
                let paint = crate::terrain_patch::meadow_paint(self.greyhaven, x, z);
                let turf = turf.max(paint);
                grows = true;
                let bank =
                    1. - ((wet[j * side + i] - SHORE[1]) / (BANK_METRES - SHORE[1])).clamp(0., 1.);
                // Turf is a share of ground; render-engine sharpens coverage around one half into tufts
                // and clearings, so take its square root, in stands over a few metres.
                let stands = 0.8 + 0.2 * noise(x, z, 5., 6103.);
                let lush = (turf * stands).sqrt();
                let shares = Self::shares(g.biomes[k], x, z, bank, paint);
                coarse[j * side + i] = shares.map(|share| lush * share);
            }
        }
        if !grows {
            return None;
        }
        // The fine lattice: heights on the drawn ground, the turf interpolated, the composed
        // areas' cards, then everything kept bare.
        let n = TILE_CELLS * sub + 1;
        let mut heights = vec![0f32; n * n];
        // Heights on the drawn ground a terrain cell at a time: its two triangles (as
        // `terrain::surface`), or a refined cell's fine ones (#1625).
        for j in 0..TILE_CELLS {
            for i in 0..TILE_CELLS {
                let (c, r) = ((c0 + i).min(g.columns - 2), (r0 + j).min(g.rows - 2));
                let refined =
                    crate::fine::patch(g, c, r).map(|patch| crate::fine::Cell::new(g, patch, c, r));
                let h =
                    |dc: usize, dr: usize| terrain::height(g, (c + dc) as isize, (r + dr) as isize);
                let [h00, h10, h01, h11] = [h(0, 0), h(1, 0), h(0, 1), h(1, 1)];
                let [cx, cz] = g.sample_xz(c, r).map(metres);
                for l in 0..=sub {
                    for k in 0..=sub {
                        let (kk, ll) = (i * sub + k, j * sub + l);
                        let (x, z) = (x0 + kk as f64 * fine, z0 + ll as f64 * fine);
                        let y = if let Some(cell) = &refined {
                            cell.surface(x, z)
                        } else {
                            let fx = ((x - cx) / step).clamp(0., 1.);
                            let fz = ((z - cz) / step).clamp(0., 1.);
                            if fx + fz <= 1. {
                                h00 + (h10 - h00) * fx + (h01 - h00) * fz
                            } else {
                                h11 + (h01 - h11) * (1. - fx) + (h10 - h11) * (1. - fz)
                            }
                        };
                        heights[ll * n + kk] = y as f32;
                    }
                }
            }
        }
        // The turf interpolated from the grid samples, thinned at the shores by the samples'
        // signed distance to water, and kept out of the composed areas.
        let mut coverage = vec![[0f64; 4]; n * n];
        let extent = terrain::extent(g);
        for j in 0..TILE_CELLS {
            for i in 0..TILE_CELLS {
                let at = |di: usize, dj: usize| (j + dj) * side + i + di;
                let corners = [at(0, 0), at(1, 0), at(0, 1), at(1, 1)];
                if corners.iter().all(|&corner| coarse[corner] == [0.; 4]) {
                    continue;
                }
                let [cx, cz] = [x0 + i as f64 * step, z0 + j as f64 * step];
                let shore = corners.iter().any(|&corner| wet[corner] < SHORE[1] + step);
                let cell = [cx, cz, cx + step, cz + step];
                let near: Vec<[f64; 4]> = composed
                    .iter()
                    .copied()
                    .filter(|area| overlaps(*area, COMPOSED_FEATHER, cell))
                    .collect();
                // Each cell writes its own samples; the shared edges belong to the cell before.
                let first = |at: usize| usize::from(at > 0);
                for l in first(j)..=sub {
                    for k in first(i)..=sub {
                        let (kk, ll) = (i * sub + k, j * sub + l);
                        let (x, z) = (x0 + kk as f64 * fine, z0 + ll as f64 * fine);
                        if x > extent[2] || z > extent[3] {
                            continue;
                        }
                        let (fx, fz) = (k as f64 / sub as f64, l as f64 / sub as f64);
                        let weights = [
                            (1. - fx) * (1. - fz),
                            fx * (1. - fz),
                            (1. - fx) * fz,
                            fx * fz,
                        ];
                        let mut turf = [0.; 4];
                        let mut d = 0.;
                        for (&corner, weight) in corners.iter().zip(weights) {
                            for (t, c) in turf.iter_mut().zip(coarse[corner]) {
                                *t += c * weight;
                            }
                            d += wet[corner].min(BANK_METRES + step) * weight;
                        }
                        if shore {
                            let thin = ((d - SHORE[0]) / (SHORE[1] - SHORE[0])).clamp(0., 1.);
                            turf = turf.map(|t| t * thin);
                        }
                        // Where the art direction composed the ground, its cards replace the turf.
                        let kept = near.iter().fold(1., |kept: f64, area| {
                            let dx = (area[0] - x).max(x - area[2]).max(0.);
                            let dz = (area[1] - z).max(z - area[3]).max(0.);
                            kept.min(smoothstep(0., COMPOSED_FEATHER, (dx * dx + dz * dz).sqrt()))
                        });
                        coverage[ll * n + kk] = turf.map(|t| t * kept);
                    }
                }
            }
        }
        // The cards' density, smoothed onto the lattice, each as its own species.
        if !cards.is_empty() {
            let cards_cover = project_cards(cards, [x0, z0], fine, n);
            for (cover, cards) in coverage.iter_mut().zip(cards_cover) {
                for (c, card) in cover.iter_mut().zip(cards) {
                    *c = c.max(card.min(1.));
                }
            }
        }
        // Bare ground: footprints, holes, fields and the plaza; then the roads.
        let bare = |coverage: &mut [[f64; 4]], lo: [f64; 2], hi: [f64; 2]| {
            for l in span(lo[1], hi[1], z0, fine, n) {
                for k in span(lo[0], hi[0], x0, fine, n) {
                    coverage[l * n + k] = [0.; 4];
                }
            }
        };
        let half = fine * 0.5;
        for b in &self.blocked {
            let (lo, hi) = (b.min.map(metres), b.max.map(metres));
            bare(&mut coverage, lo.map(|v| v - half), hi.map(|v| v + half));
        }
        for (points, width) in &self.roads {
            let keep = width + ROAD_MARGIN;
            for pair in points.windows(2) {
                let ([ax, az], [bx, bz]) = (pair[0], pair[1]);
                let lo = [ax.min(bx) - keep, az.min(bz) - keep];
                let hi = [ax.max(bx) + keep, az.max(bz) + keep];
                if hi[0] < x0 || hi[1] < z0 || lo[0] > rect[2] || lo[1] > rect[3] {
                    continue;
                }
                let (dx, dz) = (bx - ax, bz - az);
                let length = dx * dx + dz * dz;
                for l in span(lo[1], hi[1], z0, fine, n) {
                    for k in span(lo[0], hi[0], x0, fine, n) {
                        let (x, z) = (x0 + k as f64 * fine, z0 + l as f64 * fine);
                        let t = if length == 0. {
                            0.
                        } else {
                            (((x - ax) * dx + (z - az) * dz) / length).clamp(0., 1.)
                        };
                        let (px, pz) = (x - ax - t * dx, z - az - t * dz);
                        if px * px + pz * pz <= keep * keep {
                            coverage[l * n + k] = [0.; 4];
                        }
                    }
                }
            }
        }
        let coverage: Vec<[u8; 4]> = coverage
            .into_iter()
            .map(|cover| cover.map(coverage_byte))
            .collect();
        let grown = coverage.iter().any(|cover| cover.iter().any(|&c| c > 0));
        grown.then_some(FieldTile {
            origin: [x0 as f32, z0 as f32],
            size: (TILE_CELLS as f64 * step) as f32,
            samples: n as u32,
            heights,
            coverage,
        })
    }
}

/// How far from the eye (metres) the field's tiles are resident: beyond the farthest blade of the
/// high view (render-engine's and three-lighting's `GrassView::HIGH`, 120 m).
pub const REACH_METRES: f64 = 136.;
/// How far ahead of need a tile is built while the eye moves.
pub const PREFETCH_METRES: f64 = 16.;

/// What one [`FieldStream::update`] did, for the performance contract (#1760).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StreamWork {
    /// Tiles whose distance it measured: every terrain tile.
    pub tiles_considered: usize,
    /// Tiles it built ([`Grass::tile`]), and their lattice samples.
    pub tiles_built: usize,
    pub samples_built: usize,
    /// Tiles it dropped.
    pub tiles_dropped: usize,
    /// Tiles resident after it, and those of them that grow grass (the renderer's tiles).
    pub resident: usize,
    pub listed: usize,
}

/// The field's tiles resident around a moving eye (#1760), for both clients: within
/// [`REACH_METRES`], built nearest first. After a jump (the first frame, a teleport, a review
/// pose) every tile within reach is built at once so the view is whole, or up to the caller's limit
/// an update ahead of a view nobody sees yet (#1919); while the eye moves, one a frame,
/// [`PREFETCH_METRES`] before it is needed.
#[derive(Clone, Debug, Default)]
pub struct FieldStream {
    streamer: crate::tiles::Streamer<Option<std::sync::Arc<FieldTile>>>,
    /// The last update's work.
    pub work: StreamWork,
}

impl FieldStream {
    /// Advances residency for `eye` (metres) over `grass`'s tiles, building every missing tile
    /// after a jump.
    pub fn update(&mut self, grass: &Grass, eye: [f64; 3]) {
        self.update_within(grass, eye, usize::MAX);
    }

    /// [`Self::update`] building at most `most` tiles.
    pub fn update_within(&mut self, grass: &Grass, eye: [f64; 3], most: usize) {
        let count = grass.tile_count();
        let missing = (0..count)
            .filter(|&index| {
                grass.distance(index, eye) <= REACH_METRES
                    && self.streamer.resident(index).is_none()
            })
            .count();
        let sites = (0..count).map(|index| crate::tiles::Site {
            distance: grass.distance(index, eye),
            near: REACH_METRES,
            prefetch: REACH_METRES + PREFETCH_METRES,
            evict: REACH_METRES + 4. * PREFETCH_METRES,
            always: false,
            essential: true,
        });
        let budget = if missing > 2 { missing.min(most) } else { 1 };
        let (mut built, mut samples) = (0, 0);
        let dropped = self
            .streamer
            .stream(sites, budget, |index| {
                built += 1;
                let tile = grass.tile(index).map(std::sync::Arc::new);
                samples += tile.as_ref().map_or(0, |tile| tile.heights.len());
                tile
            })
            .len();
        self.work = StreamWork {
            tiles_considered: count,
            tiles_built: built,
            samples_built: samples,
            tiles_dropped: dropped,
            resident: self.streamer.resident_count(),
            listed: self.tiles().count(),
        };
    }

    /// The resident tiles that grow grass, by terrain tile index, in index order.
    pub fn tiles(&self) -> impl Iterator<Item = (usize, &std::sync::Arc<FieldTile>)> {
        self.streamer
            .residents()
            .filter_map(|(index, tile)| Some((index, tile.as_ref()?)))
    }
}
