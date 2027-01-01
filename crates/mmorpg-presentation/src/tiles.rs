//! Visual terrain tiles with two levels of detail (#526).
//!
//! The terrain grid is cut into square tiles of [`TILE_CELLS`] grid cells (128 m). Each tile has
//! a **near** level, the textured ground of #525 (the opaque grass base and its masked overlays
//! over the tile's cells, built on demand by [`Tiles::near`]), and a **far** level built once
//! for every tile: the relief at every second grid sample, its vertex colours the ground
//! layers, roads, the plaza and the fields baked by their weights. Gentle ground stays flat
//! and untextured; steep faces share the existing rock material and face-aligned UVs so the
//! enclosing cliffs retain their detail from the village. The far levels together are the coarse terrain that is always resident; merged into chunks
//! ([`Tiles::far_cover`]) they cost a few dozen draws.
//!
//! Every level hangs a skirt below each tile edge, as deep as the coarse edge strays from the
//! fine one, so a near tile beside a far one shows no crack. A [`Streamer`] keeps the near
//! levels around the camera resident: it builds missing ones nearest first, a few per frame, and
//! evicts the ones left behind; a tile shows its near level only once that is resident, so a
//! tile is never blank. Tiles that hold a terrain hole (a platform's footprint) always draw near:
//! the coarse level would cover the hole.
//!
//! Presentation only: the authoritative ground is `mmorpg-core`'s physics; nothing here
//! changes a collider.
use std::collections::BTreeMap;
use std::sync::Arc;

use mmorpg_scenery::{Biome, Scenery, TerrainGrid};

use crate::batching::material;
use crate::colour::{mix, rgb};
use crate::geometry::{Geometry, ID, V, matrix, metres, norm, overlaps};
use crate::ground::{self, Ground, Layer, Layers, Weights};
use crate::terrain;
use crate::{Draw, Material};

/// Grid cells along a tile's side: 128 m of four-metre cells (64 m tiles drew twice as many
/// near and far draws for the same resident vertices).
pub const TILE_CELLS: usize = 32;
/// A tile draws its near level within this camera distance (metres, to its bounds).
pub const NEAR_METRES: f64 = 160.;
/// A near tile stays near until this much farther, so a tile on the edge does not flicker.
const NEAR_HYSTERESIS_METRES: f64 = 16.;
/// Near levels are built ahead of need within this distance.
pub const PREFETCH_METRES: f64 = 208.;
/// Near levels beyond this distance are evicted.
pub const EVICT_METRES: f64 = 256.;
/// Near levels a frame builds at most, once the first frame's are resident.
pub const BUILDS_PER_FRAME: usize = 2;
/// The far level samples every second grid sample (eight metres).
const FAR_STRIDE: usize = 2;
/// Far levels merge into chunks of this many tiles a side, smallest first ([`Tiles::far_cover`]).
pub const CHUNK_SIDES: [usize; 2] = [2, 4];

/// Several tiles' far levels merged into one draw per ground.
#[derive(Clone, Debug)]
pub struct FarChunk {
    /// The tiles it covers.
    pub tiles: Vec<usize>,
    pub far: Vec<Draw>,
}

/// `part`'s positions, normals, colours, texture coordinates, tangents, alphas and indices.
const fn lengths(part: &Geometry) -> [usize; 7] {
    [
        part.p.len(),
        part.n.len(),
        part.colors.len(),
        part.uv.len(),
        part.tangents.len(),
        part.alpha.len(),
        part.indices.len(),
    ]
}

/// Appends `part` to `out`, both with the same vertex attributes.
fn append(out: &mut Geometry, part: &Geometry) {
    let base = out.p.len() as u32;
    out.p.extend_from_slice(&part.p);
    out.n.extend_from_slice(&part.n);
    out.colors.extend_from_slice(&part.colors);
    out.uv.extend_from_slice(&part.uv);
    out.tangents.extend_from_slice(&part.tangents);
    out.alpha.extend_from_slice(&part.alpha);
    out.indices.extend(part.indices.iter().map(|i| base + i));
}

/// Which level a tile draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Near,
    Far,
}

/// One tile's bounds and far level.
#[derive(Clone, Debug)]
pub struct Tile {
    pub column: usize,
    pub row: usize,
    /// Grid cells `[first column, first row, end column, end row]`.
    cells: [usize; 4],
    /// Bounds in metres, skirts and overlays included.
    pub min: V,
    pub max: V,
    /// The tile holds a terrain hole, so it always draws its near level.
    pub always_near: bool,
    /// How far the skirts hang below the tile's edges, in metres.
    skirt: f64,
    /// The far level's draws; empty in tiles built without them ([`Tiles::far_level`]).
    pub far: Vec<Draw>,
    /// The tile's road and patch overlay pieces on its near level (#424, #525).
    extras: Vec<(Layer, Arc<Geometry>)>,
}

/// The terrain's tiles and what their near levels are built from.
#[derive(Clone, Debug)]
pub struct Tiles {
    /// Tiles across and along the grid.
    pub columns: usize,
    pub rows: usize,
    /// Row-major.
    pub tiles: Vec<Tile>,
    /// The far levels merged into square chunks of 2 and 4 tiles a side ([`Self::far_cover`]),
    /// so the distant terrain costs a few dozen draws, not one per tile; empty in tiles built
    /// without far levels.
    pub chunks: Vec<Vec<FarChunk>>,
    /// Prefixes the near levels' IDs and resource keys (`StaticScene::prefix`).
    prefix: String,
    grid: std::sync::Arc<TerrainGrid>,
    biomes: Vec<Biome>,
    weights: Weights,
    /// Per grid sample, how much a road, the plaza or a field covers it from afar, and its colour.
    worn: Vec<(f64, u32)>,
    holes: Vec<[f64; 4]>,
}

/// Tiles a [`TilesBuild`] piece bounds at most (#1919): the tile loop is most of the build, about
/// 400 ms in one task on the browser's page, so it runs in pieces of this many tiles.
pub(crate) const TILES_PER_PIECE: usize = 48;

/// The [`Tiles`] of a terrain grid over the overlay weights [`ground::weights`] derived for it, in
/// pieces (#1919): the holes, biomes and overlays, the overlays cut into tiles, then
/// [`TILES_PER_PIECE`] tiles at a time and the worn ground. The browser runs one piece per task,
/// so the page never blocks on the whole. No tile holds its far level and there are no
/// [`Tiles::chunks`]: a client that receives the far levels from where the scene was derived
/// (#855) skips most of the cost, and [`Tiles::far_level`] builds one on demand.
pub(crate) struct TilesBuild {
    weights: Option<Weights>,
    holes: Vec<[f64; 4]>,
    biomes: Vec<Biome>,
    /// The road and patch overlays, until they are cut into tiles.
    extras: Layers,
    /// The overlays cut into tiles, by tile and layer, until the tiles take them.
    pieces: BTreeMap<(usize, Layer), Geometry>,
    tiles: Vec<Tile>,
    step: TilesStep,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum TilesStep {
    Overlays,
    Cut,
    Tiles,
    Worn,
}

/// Tiles across and along `g`, their side in metres and the grid's origin in metres.
fn tile_layout(g: &TerrainGrid) -> (usize, usize, f64, [f64; 2]) {
    let (cells_x, cells_z) = (g.columns - 1, g.rows - 1);
    let (columns, rows) = (cells_x.div_ceil(TILE_CELLS), cells_z.div_ceil(TILE_CELLS));
    let size = metres(g.step) * TILE_CELLS as f64;
    let origin = [metres(g.origin[0]), metres(g.origin[1])];
    (columns, rows, size, origin)
}

impl TilesBuild {
    /// A build of the tiles over the overlay `weights`.
    #[must_use]
    pub(crate) fn new(weights: Weights) -> Self {
        Self {
            weights: Some(weights),
            holes: Vec::new(),
            biomes: Vec::new(),
            extras: Layers::new(),
            pieces: BTreeMap::new(),
            tiles: Vec::new(),
            step: TilesStep::Overlays,
        }
    }

    /// Builds the next piece of `s`'s tiles over `g`, returning the finished tiles once. Use
    /// one build per grid.
    pub(crate) fn advance(&mut self, s: &Scenery, g: &TerrainGrid) -> Option<Tiles> {
        match self.step {
            TilesStep::Overlays => {
                self.overlays(s, g);
                self.step = TilesStep::Cut;
            }
            TilesStep::Cut => {
                self.cut(g);
                self.step = TilesStep::Tiles;
            }
            TilesStep::Tiles => {
                let (columns, rows, ..) = tile_layout(g);
                let end = (self.tiles.len() + TILES_PER_PIECE).min(columns * rows);
                for index in self.tiles.len()..end {
                    let tile = self.tile(g, index % columns, index / columns);
                    self.tiles.push(tile);
                }
                if end == columns * rows {
                    self.step = TilesStep::Worn;
                }
            }
            TilesStep::Worn => {
                let (columns, rows, ..) = tile_layout(g);
                return Some(Tiles {
                    columns,
                    rows,
                    tiles: std::mem::take(&mut self.tiles),
                    chunks: Vec::new(),
                    prefix: "scenery".into(),
                    grid: std::sync::Arc::new(g.clone()),
                    biomes: std::mem::take(&mut self.biomes),
                    weights: self.weights.take().expect("one build per grid"),
                    worn: worn(s, g),
                    holes: std::mem::take(&mut self.holes),
                });
            }
        }
        None
    }

    /// The holes, biomes and the road and patch overlays.
    fn overlays(&mut self, s: &Scenery, g: &TerrainGrid) {
        self.holes = s
            .terrain_holes
            .iter()
            .map(|hole| [hole.min[0], hole.min[1], hole.max[0], hole.max[1]].map(metres))
            .collect();
        self.biomes = terrain::ground_biomes(g);
        let extras = &mut self.extras;
        if let Some(plaza) = terrain::bounds(g, "plaza") {
            ground::patch(extras, g, Layer::Path, 0x8e7e61, plaza, 1.2);
        }
        for field in s.farmland() {
            let field = (field.min.map(metres), field.max.map(metres));
            ground::patch(extras, g, Layer::Mud, 0x7a5836, field, 1.);
        }
        // The walk-in cottages' (#843) packed-earth floors.
        for cottage in s.houses() {
            let [hx, hz] = cottage.half();
            let floor = (
                [
                    metres(cottage.centre[0] - hx),
                    metres(cottage.centre[1] - hz),
                ],
                [
                    metres(cottage.centre[0] + hx),
                    metres(cottage.centre[1] + hz),
                ],
            );
            ground::patch(extras, g, Layer::Path, 0x6e5a40, floor, 1.);
        }
        ground::roads(extras, s, g);
    }

    /// The overlays cut into tiles by their triangles' centres.
    fn cut(&mut self, g: &TerrainGrid) {
        let (columns, rows, size, origin) = tile_layout(g);
        let extras = std::mem::take(&mut self.extras);
        // Each triangle's tile, by its centre.
        let tile_of = |geometry: &Geometry, tri: &[u32; 3]| {
            let centre = |axis: usize| {
                tri.iter()
                    .map(|&i| geometry.p[i as usize][axis])
                    .sum::<f64>()
                    / 3.
            };
            let column =
                (((centre(0) - origin[0]) / size).floor().max(0.) as usize).min(columns - 1);
            let row = (((centre(2) - origin[1]) / size).floor().max(0.) as usize).min(rows - 1);
            row * columns + column
        };
        let tiled: Vec<Vec<usize>> = extras
            .values()
            .map(|geometry| {
                geometry
                    .indices
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .map(|tri| tile_of(geometry, tri))
                    .collect()
            })
            .collect();
        // Every piece sized for three corners a triangle up front (#855).
        let mut triangles: BTreeMap<(usize, Layer), usize> = BTreeMap::new();
        for ((ground, _), tiles) in extras.iter().zip(&tiled) {
            for &tile in tiles {
                *triangles.entry((tile, ground.layer)).or_default() += 1;
            }
        }
        let mut pieces: BTreeMap<(usize, Layer), Geometry> = triangles
            .into_iter()
            .map(|(key, triangles)| {
                let corners = 3 * triangles;
                let piece = Geometry {
                    p: Vec::with_capacity(corners),
                    n: Vec::with_capacity(corners),
                    colors: Vec::with_capacity(corners),
                    uv: Vec::with_capacity(corners),
                    tangents: Vec::with_capacity(corners),
                    alpha: Vec::with_capacity(corners),
                    water: Vec::new(),
                    indices: Vec::with_capacity(corners),
                };
                (key, piece)
            })
            .collect();
        for ((ground, geometry), tiles) in extras.iter().zip(&tiled) {
            for (tri, &tile) in geometry.indices.as_chunks::<3>().0.iter().zip(tiles) {
                let piece = pieces
                    .get_mut(&(tile, ground.layer))
                    .expect("counted above");
                // A triangle's own corners, each copied once (#855: a map per triangle cost
                // the page a third of this loop).
                let mut remap: [(u32, u32); 3] = [(u32::MAX, 0); 3];
                for (corner, &i) in tri.iter().enumerate() {
                    let index = match remap[..corner].iter().find(|(from, _)| *from == i) {
                        Some(&(_, to)) => to,
                        None => {
                            let at = i as usize;
                            piece.p.push(geometry.p[at]);
                            piece.n.push(geometry.n[at]);
                            piece.colors.push(geometry.colors[at]);
                            piece.uv.push(geometry.uv[at]);
                            piece.tangents.push(geometry.tangents[at]);
                            piece.alpha.push(geometry.alpha[at]);
                            piece.p.len() as u32 - 1
                        }
                    };
                    remap[corner] = (i, index);
                    piece.indices.push(index);
                }
            }
        }
        self.pieces = pieces;
    }

    /// The tile at `column` and `row`, with its overlay pieces and bounds.
    fn tile(&mut self, g: &TerrainGrid, column: usize, row: usize) -> Tile {
        let (cells_x, cells_z) = (g.columns - 1, g.rows - 1);
        let (columns, ..) = tile_layout(g);
        let cells = [
            column * TILE_CELLS,
            row * TILE_CELLS,
            ((column + 1) * TILE_CELLS).min(cells_x),
            ((row + 1) * TILE_CELLS).min(cells_z),
        ];
        let ([x0, z0], [x1, z1]) = (
            g.sample_xz(cells[0], cells[1]),
            g.sample_xz(cells[2], cells[3]),
        );
        let rect = [x0, z0, x1, z1].map(metres);
        let index = row * columns + column;
        let extras: Vec<_> = Layer::ALL
            .iter()
            .filter_map(|&layer| {
                self.pieces
                    .remove(&(index, layer))
                    .map(|piece| (layer, Arc::new(piece)))
            })
            .collect();
        let skirt = skirt_depth(g, cells);
        let (mut low, mut high) = (f64::INFINITY, f64::NEG_INFINITY);
        for r in cells[1]..=cells[3] {
            for c in cells[0]..=cells[2] {
                let h = metres(g.heights[r * g.columns + c]);
                low = low.min(h);
                high = high.max(h);
            }
        }
        for (_, piece) in &extras {
            for p in &piece.p {
                low = low.min(p[1]);
                high = high.max(p[1]);
            }
        }
        if let Some((fine_low, fine_high)) = crate::fine::range(g, cells) {
            (low, high) = (low.min(fine_low), high.max(fine_high));
        }
        Tile {
            column,
            row,
            cells,
            min: [rect[0], low - skirt, rect[1]],
            max: [rect[2], high + 0.1, rect[3]],
            always_near: self.holes.iter().any(|hole| overlaps(*hole, rect)),
            skirt,
            far: Vec::new(),
            extras,
        }
    }
}

impl Tiles {
    /// Tile `index`'s far level: [`Tile::far`], or built now in tiles built without far levels.
    #[must_use]
    pub fn far_level(&self, index: usize) -> Vec<Draw> {
        let built = &self.tiles[index].far;
        if built.is_empty() {
            self.far(index)
        } else {
            built.clone()
        }
    }

    /// The overlay weights these tiles were built over.
    pub(crate) const fn weights(&self) -> &Weights {
        &self.weights
    }

    /// Per grid sample, how much the near overlays and the worn roads, plaza and fields cover
    /// the turf, for [`crate::grass`].
    pub(crate) fn grass_cover(&self) -> Vec<f64> {
        self.worn
            .iter()
            .enumerate()
            .map(|(i, (worn, _))| self.weights.cover(i).max(*worn))
            .collect()
    }

    /// The far levels merged into chunks of `side` × `side` tiles, row-major.
    pub(crate) fn merge_far(&self, side: usize) -> Vec<FarChunk> {
        let (columns, rows) = (self.columns.div_ceil(side), self.rows.div_ceil(side));
        let mut chunks = Vec::with_capacity(columns * rows);
        for row in 0..rows {
            for column in 0..columns {
                let tiles: Vec<usize> = (row * side..((row + 1) * side).min(self.rows))
                    .flat_map(|r| {
                        (column * side..((column + 1) * side).min(self.columns))
                            .map(move |c| r * self.columns + c)
                    })
                    .collect();
                let draws = || {
                    tiles
                        .iter()
                        .flat_map(|&tile| &self.tiles[tile].far)
                        .map(|draw| {
                            let ground = draw.material.ground.expect("far draws are ground");
                            (ground, &*draw.geometry)
                        })
                };
                // Sized up front (#855): growing them part by part cost the browser's scene
                // derivation tens of milliseconds in copies.
                let mut sizes: BTreeMap<Ground, [usize; 7]> = BTreeMap::new();
                for (ground, part) in draws() {
                    let size = sizes.entry(ground).or_default();
                    for (total, len) in size.iter_mut().zip(lengths(part)) {
                        *total += len;
                    }
                }
                let mut merged: BTreeMap<Ground, Geometry> = sizes
                    .into_iter()
                    .map(|(ground, [p, n, colors, uv, tangents, alpha, indices])| {
                        let geometry = Geometry {
                            p: Vec::with_capacity(p),
                            n: Vec::with_capacity(n),
                            colors: Vec::with_capacity(colors),
                            uv: Vec::with_capacity(uv),
                            tangents: Vec::with_capacity(tangents),
                            alpha: Vec::with_capacity(alpha),
                            water: Vec::new(),
                            indices: Vec::with_capacity(indices),
                        };
                        (ground, geometry)
                    })
                    .collect();
                for (ground, part) in draws() {
                    append(merged.get_mut(&ground).expect("reserved above"), part);
                }
                let far = merged
                    .into_iter()
                    .map(|(ground, geometry)| {
                        let key =
                            format!("scenery:terrain-far{side}-{column}-{row}:{}", ground.name());
                        Draw {
                            id: key.clone(),
                            resource_key: key,
                            geometry: Arc::new(geometry),
                            model: matrix(ID),
                            material: Material {
                                ground: Some(ground),
                                water: None,
                                ..material(0xffffff, false)
                            },
                        }
                    })
                    .collect();
                chunks.push(FarChunk { tiles, far });
            }
        }
        chunks
    }

    /// Where the far levels draw while `near` tiles draw their near level: the fewest chunks
    /// (`(level, index)` into [`Self::chunks`]) and single tiles (`(CHUNK_SIDES.len(), tile)`)
    /// that cover every other tile, each chunk as large as holds no near tile.
    #[must_use]
    pub fn far_cover(&self, near: &dyn Fn(usize) -> bool) -> Vec<(usize, usize)> {
        let mut out = Vec::new();
        let top = CHUNK_SIDES.len() - 1;
        for index in 0..self.chunks[top].len() {
            self.cover(top, index, near, &mut out);
        }
        out
    }

    /// What the far level of the chunk or tile `(level, index)` of [`Self::far_cover`] draws.
    #[must_use]
    pub fn far_draws(&self, level: usize, index: usize) -> &[Draw] {
        if level == self.chunks.len() {
            &self.tiles[index].far
        } else {
            &self.chunks[level][index].far
        }
    }

    fn cover(
        &self,
        level: usize,
        index: usize,
        near: &dyn Fn(usize) -> bool,
        out: &mut Vec<(usize, usize)>,
    ) {
        let chunk = &self.chunks[level][index];
        if !chunk.tiles.iter().any(|&tile| near(tile)) {
            out.push((level, index));
        } else if level == 0 {
            out.extend(
                chunk
                    .tiles
                    .iter()
                    .filter(|&&tile| !near(tile))
                    .map(|&tile| (CHUNK_SIDES.len(), tile)),
            );
        } else {
            // The chunks of the level below inside this one.
            let (side, child) = (CHUNK_SIDES[level], CHUNK_SIDES[level - 1]);
            let per_row = self.columns.div_ceil(side);
            let child_row = self.columns.div_ceil(child);
            let (column, row) = (index % per_row, index / per_row);
            let ratio = side / child;
            for r in row * ratio..((row + 1) * ratio).min(self.rows.div_ceil(child)) {
                for c in column * ratio..((column + 1) * ratio).min(child_row) {
                    self.cover(level - 1, r * child_row + c, near, out);
                }
            }
        }
    }

    /// Hashes the near levels' identity input beyond the far draws: the grid, the layer weights
    /// and the holes.
    pub(crate) fn hash(&self, hash: &mut crate::Identity) {
        hash.each(&self.grid.heights, |height| {
            u64::from(height.cast_unsigned())
        });
        self.weights.hash(hash);
        hash.f64s(self.holes.as_flattened());
    }

    /// Prefixes every ID and resource key with `prefix` (`StaticScene::prefix`).
    pub(crate) fn set_prefix(&mut self, prefix: &str) {
        for draw in self.tiles.iter_mut().flat_map(|tile| &mut tile.far).chain(
            self.chunks
                .iter_mut()
                .flatten()
                .flat_map(|chunk| &mut chunk.far),
        ) {
            crate::reprefix(&mut draw.resource_key, prefix);
            crate::reprefix(&mut draw.id, prefix);
        }
        prefix.clone_into(&mut self.prefix);
    }

    /// The rendered terrain grid.
    pub(crate) fn grid(&self) -> &TerrainGrid {
        &self.grid
    }

    /// The rendered terrain grid, shared.
    pub(crate) fn shared_grid(&self) -> std::sync::Arc<TerrainGrid> {
        std::sync::Arc::clone(&self.grid)
    }

    /// Camera distance from `eye` (metres) to tile `index`'s bounds.
    #[must_use]
    pub fn distance(&self, index: usize, eye: [f64; 3]) -> f64 {
        let tile = &self.tiles[index];
        let d: [f64; 3] = std::array::from_fn(|axis| {
            (tile.min[axis] - eye[axis])
                .max(eye[axis] - tile.max[axis])
                .max(0.)
        });
        // `sqrt` rather than `hypot`, which is a slow software routine in wasm; this runs per tile per frame.
        (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
    }

    fn draw(&self, index: usize, name: &str, geometry: Arc<Geometry>, ground: Ground) -> Draw {
        let tile = &self.tiles[index];
        let key = format!(
            "{}:terrain-{}-{}:{name}",
            self.prefix, tile.column, tile.row
        );
        Draw {
            id: key.clone(),
            resource_key: key,
            geometry,
            model: matrix(ID),
            material: Material {
                ground: Some(ground),
                water: None,
                ..material(0xffffff, false)
            },
        }
    }

    /// Tile `index`'s near level: the textured grass base and its overlays over the tile's
    /// cells (#525), with skirts, and the tile's road and patch overlays.
    #[must_use]
    pub fn near(&self, index: usize) -> Vec<Draw> {
        let tile = &self.tiles[index];
        let g = &self.grid;
        let mut layers = Layers::new();
        let base = layers.entry(Ground::near(Layer::Grass, false)).or_default();
        terrain::grid(
            base,
            g,
            &self.biomes,
            false,
            terrain::extent(g),
            &self.holes,
            &|tri| self.weights.covers(tri),
            tile.cells,
        );
        skirts(
            base,
            g,
            tile.cells,
            1,
            tile.skirt,
            &self.holes,
            &|sample, x, z| terrain::tone(self.biomes[sample], x, z),
        );
        ground::project_top(base, Layer::Grass);
        ground::grid_overlays(&mut layers, &self.weights, g, &self.holes, tile.cells);
        let mut draws: Vec<_> = layers
            .into_iter()
            .filter(|(_, geometry)| !geometry.indices.is_empty())
            .map(|(ground, geometry)| self.draw(index, &ground.name(), Arc::new(geometry), ground))
            .collect();
        draws.extend(tile.extras.iter().map(|(layer, piece)| {
            self.draw(
                index,
                &format!("extra-{}", layer.name()),
                Arc::clone(piece),
                Ground::near(*layer, true),
            )
        }));
        draws
    }

    /// Tile `index`'s far level: the relief every [`FAR_STRIDE`] samples with the ground layers,
    /// roads and patches baked into its vertex colours, with skirts. Steep faces retain
    /// the rock material on these same coarse triangles; the remaining ground draws flat.
    fn far(&self, index: usize) -> Vec<Draw> {
        let tile = &self.tiles[index];
        let g = &self.grid;
        let [c0, r0, c1, r1] = tile.cells;
        let (columns, rows) = (strided(c0, c1, FAR_STRIDE), strided(r0, r1, FAR_STRIDE));
        let color = |sample: usize, x: f64, z: f64| {
            let (cover, worn) = self.worn[sample];
            mix(
                self.weights
                    .baked(sample, terrain::tone(self.biomes[sample], x, z)),
                worn,
                cover,
            )
        };
        // The grid's and its skirts' vertices, and at most their triangles, sized up front (#855).
        let (grid, edges) = (rows.len() * columns.len(), rows.len() + columns.len());
        let mut out = Geometry {
            p: Vec::with_capacity(grid + 4 * edges),
            n: Vec::with_capacity(grid + 4 * edges),
            colors: Vec::with_capacity(grid + 4 * edges),
            indices: Vec::with_capacity(6 * grid + 24 * edges),
            ..Geometry::default()
        };
        let mut rocky = Vec::with_capacity(grid);
        for &r in &rows {
            for &c in &columns {
                let sample = r * g.columns + c;
                let [x, z] = g.sample_xz(c, r).map(metres);
                out.p.push([x, metres(g.heights[sample]), z]);
                out.n.push(terrain::smooth_normal(
                    g,
                    c as isize,
                    r as isize,
                    FAR_STRIDE as isize,
                ));
                out.colors.push(rgb(color(sample, x, z)).map(f64::from));
                rocky.push(self.weights.weight(Layer::Rock, sample));
            }
        }
        let across = columns.len() as u32;
        let mut rock = Geometry::default();
        for r in 0..rows.len() as u32 - 1 {
            for c in 0..across - 1 {
                let a = r * across + c;
                for tri in [[a, a + across, a + 1], [a + 1, a + across, a + across + 1]] {
                    let points = tri.map(|i| out.p[i as usize]);
                    let [p, q, r] = points;
                    let u: V = std::array::from_fn(|i| q[i] - p[i]);
                    let v: V = std::array::from_fn(|i| r[i] - p[i]);
                    let up = norm([
                        u[1] * v[2] - u[2] * v[1],
                        u[2] * v[0] - u[0] * v[2],
                        u[0] * v[1] - u[1] * v[0],
                    ])[1];
                    // The near terrain already assigns rock to these steep shoulders.
                    // Keep PR #642's rock PBR material on the coarse level as well, or
                    // the same cliff turns back into a smooth green-grey slope at range.
                    // Only a face the near rock fully covers takes it (#1195): the grey
                    // and green meet in the baked colours' soft, noisy blend, not along
                    // an eight-metre staircase of textured faces. A sheer wall is rock
                    // whatever its corners' weights.
                    let solid = tri.iter().all(|&i| rocky[i as usize] >= 0.8);
                    if (solid && up < 0.92) || up < 0.5 {
                        // Split only the material ownership of the original coarse face.
                        // Per-face vertices keep its rock projection from stretching over
                        // a near-vertical wall; they introduce no new terrain samples.
                        ground::coarse_rock_face(
                            &mut rock,
                            points,
                            tri.map(|i| out.n[i as usize]),
                            tri.map(|i| out.colors[i as usize]),
                        );
                    } else {
                        out.indices.extend(tri);
                    }
                }
            }
        }
        skirts(&mut out, g, tile.cells, FAR_STRIDE, tile.skirt, &[], &color);
        let base = Ground {
            layer: Layer::Grass,
            overlay: false,
            far: true,
        };
        let mut draws = vec![self.draw(index, &base.name(), Arc::new(out), base)];
        if !rock.indices.is_empty() {
            // Material detail is independent of tile residency. Coarse rock retains colour
            // and roughness while omitting small-scale normal/occlusion detail.
            let textured = Ground {
                layer: Layer::Rock,
                overlay: false,
                far: true,
            };
            draws.push(self.draw(index, "coarse-rock", Arc::new(rock), textured));
        }
        draws
    }
}

/// How much the roads, the plaza and the ploughed fields cover each grid sample from afar, and
/// their colours (#526): the far levels bake them in, widened over [`WORN_FADE_METRES`] so a
/// road a few metres wide does not break into dots between eight-metre samples.
fn worn(s: &Scenery, g: &TerrainGrid) -> Vec<(f64, u32)> {
    const WORN_FADE_METRES: f64 = 6.;
    let mut out = vec![(0., 0); g.columns * g.rows];
    let step = metres(g.step);
    let origin = [metres(g.origin[0]), metres(g.origin[1])];
    // Covers every sample within `reach` of the box `lo`..`hi` by `cover(x, z)`, keeping the most.
    let mut paint = |lo: [f64; 2], hi: [f64; 2], color: u32, cover: &dyn Fn(f64, f64) -> f64| {
        let range = |axis: usize, count: usize| {
            let at = |v: f64| ((v - origin[axis]) / step).clamp(0., (count - 1) as f64);
            at(lo[axis]).floor() as usize..=at(hi[axis]).ceil() as usize
        };
        for r in range(1, g.rows) {
            for c in range(0, g.columns) {
                let (x, z) = (origin[0] + c as f64 * step, origin[1] + r as f64 * step);
                let value = cover(x, z);
                let cell = &mut out[r * g.columns + c];
                if value > cell.0 {
                    *cell = (value, color);
                }
            }
        }
    };
    let fade = |inside: f64, d: f64| 0.9 * (1. - ((d - inside) / WORN_FADE_METRES).clamp(0., 1.));
    let rect = |lo: [f64; 2], hi: [f64; 2]| {
        move |x: f64, z: f64| {
            let dx = (lo[0] - x).max(x - hi[0]).max(0.);
            let dz = (lo[1] - z).max(z - hi[1]).max(0.);
            dx.hypot(dz)
        }
    };
    let grow = |lo: [f64; 2], hi: [f64; 2], by: f64| (lo.map(|v| v - by), hi.map(|v| v + by));
    if let Some((lo, hi)) = terrain::bounds(g, "plaza") {
        let (glo, ghi) = grow(lo, hi, WORN_FADE_METRES);
        paint(glo, ghi, 0x8e7e61, &|x, z| fade(0., rect(lo, hi)(x, z)));
    }
    for field in s.farmland() {
        let (lo, hi) = (field.min.map(metres), field.max.map(metres));
        let (glo, ghi) = grow(lo, hi, WORN_FADE_METRES);
        paint(glo, ghi, 0x7a5836, &|x, z| fade(0., rect(lo, hi)(x, z)));
    }
    for road in &s.roads {
        let width = metres(road.half_width);
        for pair in road.points.windows(2) {
            let (a, b) = (pair[0].map(metres), pair[1].map(metres));
            let reach = width + WORN_FADE_METRES;
            let lo = [a[0].min(b[0]) - reach, a[1].min(b[1]) - reach];
            let hi = [a[0].max(b[0]) + reach, a[1].max(b[1]) + reach];
            paint(lo, hi, 0x827154, &|x, z| {
                let (dx, dz) = (b[0] - a[0], b[1] - a[1]);
                let length = dx * dx + dz * dz;
                let t = if length == 0. {
                    0.
                } else {
                    (((x - a[0]) * dx + (z - a[1]) * dz) / length).clamp(0., 1.)
                };
                fade(
                    ground::path_width(s, width, x, z),
                    (x - a[0] - t * dx).hypot(z - a[1] - t * dz),
                )
            });
        }
    }
    out
}

/// How deep a tile's skirts hang: the most its coarse edges stray from the fine ones, and a
/// margin.
fn skirt_depth(g: &TerrainGrid, [c0, r0, c1, r1]: [usize; 4]) -> f64 {
    let h = |c: usize, r: usize| metres(g.heights[r * g.columns + c]);
    let mut stray: f64 = 0.;
    let mut edge = |at: &dyn Fn(usize) -> f64, lo: usize, hi: usize| {
        let mut i = lo;
        while i + FAR_STRIDE <= hi {
            let line = (at(i) + at(i + FAR_STRIDE)) / 2.;
            for j in i + 1..i + FAR_STRIDE {
                stray = stray.max((at(j) - line).abs());
            }
            i += FAR_STRIDE;
        }
    };
    edge(&|c| h(c, r0), c0, c1);
    edge(&|c| h(c, r1), c0, c1);
    edge(&|r| h(c0, r), r0, r1);
    edge(&|r| h(c1, r), r0, r1);
    // Fine ground (#1625) may lie below the coarse edges: a far neighbour's skirt must reach it.
    let fine = g
        .patches
        .iter()
        .flat_map(|patch| patch.offsets.iter().map(|&offset| metres(offset).abs()))
        .fold(0., f64::max);
    stray + fine + 0.5
}

/// Every `stride`-th sample from `lo` to `hi`, and `hi`.
fn strided(lo: usize, hi: usize, stride: usize) -> Vec<usize> {
    let mut out: Vec<usize> = (lo..=hi).step_by(stride).collect();
    if out.last() != Some(&hi) {
        out.push(hi);
    }
    out
}

/// Hangs a skirt `depth` metres below each edge of the cells `cells`, through every `stride`-th
/// grid sample, facing both ways and lit like the ground above it; `color` gives a sample's
/// colour. Segments in a terrain hole are left out.
fn skirts(
    out: &mut Geometry,
    g: &TerrainGrid,
    [c0, r0, c1, r1]: [usize; 4],
    stride: usize,
    depth: f64,
    holes: &[[f64; 4]],
    color: &dyn Fn(usize, f64, f64) -> u32,
) {
    let s = stride as isize;
    let sides: [Vec<(usize, usize)>; 4] = [
        strided(c0, c1, stride)
            .into_iter()
            .map(|c| (c, r0))
            .collect(),
        strided(c0, c1, stride)
            .into_iter()
            .map(|c| (c, r1))
            .collect(),
        strided(r0, r1, stride)
            .into_iter()
            .map(|r| (c0, r))
            .collect(),
        strided(r0, r1, stride)
            .into_iter()
            .map(|r| (c1, r))
            .collect(),
    ];
    // Fine cells along the edge between neighbouring samples `a` and `b` (#1625): the finest
    // patch refining a cell on either side of it, so the skirt's top follows the fine ground.
    let fine_cells = |a: (usize, usize), b: (usize, usize)| {
        if stride != 1 || g.patches.is_empty() {
            return 1;
        }
        let (c, r) = (a.0.min(b.0), a.1.min(b.1));
        let beside = if a.1 == b.1 {
            [(c, r.wrapping_sub(1)), (c, r)]
        } else {
            [(c.wrapping_sub(1), r), (c, r)]
        };
        beside
            .iter()
            .filter(|&&(c, r)| c < g.columns - 1 && r < g.rows - 1)
            .filter_map(|&(c, r)| crate::fine::patch(g, c, r))
            .map(|patch| usize::from(patch.subdivision))
            .max()
            .unwrap_or(1)
    };
    for side in sides {
        // The skirt's top: the side's samples, and the fine points between them.
        let mut tops: Vec<(V, V, [f64; 3])> = Vec::new();
        for (index, &(c, r)) in side.iter().enumerate() {
            let sample = r * g.columns + c;
            let [x, z] = g.sample_xz(c, r).map(metres);
            let n = terrain::smooth_normal(g, c as isize, r as isize, s);
            let y = metres(g.heights[sample]);
            let colour = color(sample, x, z);
            if let Some(&(c1, r1)) = side.get(index + 1) {
                let cells = fine_cells((c, r), (c1, r1));
                let next = r1 * g.columns + c1;
                let [x1, z1] = g.sample_xz(c1, r1).map(metres);
                let n1 = terrain::smooth_normal(g, c1 as isize, r1 as isize, s);
                let colour1 = color(next, x1, z1);
                tops.push(([x, y, z], n, rgb(colour).map(f64::from)));
                for k in 1..cells {
                    let t = k as f64 / cells as f64;
                    let (px, pz) = (x + (x1 - x) * t, z + (z1 - z) * t);
                    let n = norm(std::array::from_fn(|axis| {
                        n[axis] * (1. - t) + n1[axis] * t
                    }));
                    let c = rgb(mix(colour, colour1, t)).map(f64::from);
                    tops.push(([px, terrain::surface(g, px, pz), pz], n, c));
                }
            } else {
                tops.push(([x, y, z], n, rgb(colour).map(f64::from)));
            }
        }
        let base = out.p.len() as u32;
        for &(p, n, c) in &tops {
            for y in [p[1], p[1] - depth] {
                out.p.push([p[0], y, p[2]]);
                out.n.push(n);
                out.colors.push(c);
            }
        }
        for (k, pair) in tops.windows(2).enumerate() {
            let mid = |axis: usize| (pair[0].0[axis] + pair[1].0[axis]) / 2.;
            let (x, z) = (mid(0), mid(2));
            if holes
                .iter()
                .any(|hole| hole[0] <= x && x <= hole[2] && hole[1] <= z && z <= hole[3])
            {
                continue;
            }
            let (top, bottom) = (base + 2 * k as u32, base + 2 * k as u32 + 1);
            let (next_top, next_bottom) = (top + 2, bottom + 2);
            out.indices.extend([
                top,
                bottom,
                next_top,
                next_top,
                bottom,
                next_bottom,
                top,
                next_top,
                bottom,
                next_top,
                next_bottom,
                bottom,
            ]);
        }
    }
}

/// One streamed thing for a camera eye (#526): how far it is and how far its levels reach.
#[derive(Clone, Copy, Debug)]
pub struct Site {
    /// XZ distance (metres) from the eye to it.
    pub distance: f64,
    /// It wants its near level within this distance (plus hysteresis once wanted).
    pub near: f64,
    /// Its near level is built ahead of need within this distance.
    pub prefetch: f64,
    /// Its near level is dropped beyond this distance.
    pub evict: f64,
    /// Wanted at any distance and never dropped.
    pub always: bool,
    /// Built on the first update when wanted, so the first frame has it; the rest stream in.
    pub essential: bool,
}

/// Keeps the near levels around the camera resident (#526): `R` is what a client keeps per
/// resident near level (its lowered draws, or nothing when the renderer keeps them).
#[derive(Clone, Debug)]
pub struct Streamer<R> {
    resident: BTreeMap<usize, R>,
    /// Per site, whether it wants its near level (with hysteresis).
    wanted: Vec<bool>,
}

impl<R> Default for Streamer<R> {
    fn default() -> Self {
        Self {
            resident: BTreeMap::new(),
            wanted: Vec::new(),
        }
    }
}

impl<R> Streamer<R> {
    /// Advances residency for the camera `eye` (metres): evicts near levels beyond
    /// [`EVICT_METRES`] and builds missing ones within [`PREFETCH_METRES`], nearest first, at
    /// most `budget` (on the first update every wanted one, so the first frame is complete).
    /// `build` makes a tile's resident value; returns the evicted tiles and their values.
    pub fn update(
        &mut self,
        tiles: &Tiles,
        eye: [f64; 3],
        budget: usize,
        build: impl FnMut(usize) -> R,
    ) -> Vec<(usize, R)> {
        self.update_entry(tiles, eye, true, budget, build)
    }

    /// The same distance and tile order, optionally spreading even the initial near levels
    /// across frames. The coarse authored tile remains visible while its near level builds.
    pub fn update_entry(
        &mut self,
        tiles: &Tiles,
        eye: [f64; 3],
        eager: bool,
        budget: usize,
        build: impl FnMut(usize) -> R,
    ) -> Vec<(usize, R)> {
        let sites = tiles.tiles.iter().enumerate().map(|(index, tile)| Site {
            distance: tiles.distance(index, eye),
            near: NEAR_METRES,
            prefetch: PREFETCH_METRES,
            evict: EVICT_METRES,
            always: tile.always_near,
            essential: eager || tile.always_near,
        });
        self.stream(sites, budget, build)
    }

    /// Advances residency over `sites` (one per streamed thing, in a stable order): drops near
    /// levels past their [`Site::evict`] and builds missing ones within their
    /// [`Site::prefetch`], wanted ones first, nearest first, at most `budget`. The first update
    /// also builds every wanted [`Site::essential`] one, so the first frame has them.
    pub fn stream(
        &mut self,
        sites: impl IntoIterator<Item = Site>,
        budget: usize,
        mut build: impl FnMut(usize) -> R,
    ) -> Vec<(usize, R)> {
        let first = self.resident.is_empty();
        let mut evicted = Vec::new();
        let mut missing = Vec::new();
        for (index, site) in sites.into_iter().enumerate() {
            if index == self.wanted.len() {
                self.wanted.push(false);
            }
            let reach = site.near
                + if self.wanted[index] {
                    NEAR_HYSTERESIS_METRES
                } else {
                    0.
                };
            self.wanted[index] = site.always || site.distance <= reach;
            if !site.always && site.distance > site.evict {
                if let Some(value) = self.resident.remove(&index) {
                    evicted.push((index, value));
                }
            } else if !self.resident.contains_key(&index)
                && (site.always || site.distance <= site.prefetch)
            {
                let urgent = self.wanted[index];
                missing.push((!urgent, site.distance, site.essential, index));
            }
        }
        missing.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
        let limit = if first {
            missing
                .iter()
                .filter(|&&(later, _, essential, _)| !later && essential)
                .count()
                .max(budget)
        } else {
            budget
        };
        for &(_, _, _, index) in missing.iter().take(limit) {
            self.resident.insert(index, build(index));
        }
        evicted
    }

    /// The level tile `index` draws: near once it wants and has its near level.
    #[must_use]
    pub fn level(&self, index: usize) -> Level {
        if self.wanted.get(index).copied().unwrap_or(false) && self.resident.contains_key(&index) {
            Level::Near
        } else {
            Level::Far
        }
    }

    /// Tile `index`'s resident value, if its near level is resident.
    #[must_use]
    pub fn resident(&self, index: usize) -> Option<&R> {
        self.resident.get(&index)
    }

    /// How many near levels are resident.
    #[must_use]
    pub fn resident_count(&self) -> usize {
        self.resident.len()
    }

    /// Every resident value with its index, in index order.
    pub fn residents(&self) -> impl Iterator<Item = (usize, &R)> {
        self.resident.iter().map(|(index, value)| (*index, value))
    }
}
