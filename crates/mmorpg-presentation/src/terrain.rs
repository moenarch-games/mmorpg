//! Terrain triangulation, overlays, roads, lake beds and water.
use super::{Draw, batching::*, colour::*, geometry::*};
use mmorpg_scenery::{Biome, Scenery, TerrainGrid};
use std::f64::consts::TAU;
use std::{collections::BTreeMap, sync::Arc};
pub fn height(g: &TerrainGrid, c: isize, r: isize) -> f64 {
    metres(
        g.heights[r.clamp(0, g.rows as isize - 1) as usize * g.columns
            + c.clamp(0, g.columns as isize - 1) as usize],
    )
}
/// The ground's shading normal at grid sample `(c, r)` (#1195): the central-difference
/// gradient over `stride` samples, averaged with a 1-2-1 kernel over the neighbouring samples
/// `stride` apart. A steep slope's flat four-metre triangles then shade as one smooth face
/// rather than as bands down it. Presentation only: the collider keeps its triangles.
pub(crate) fn smooth_normal(g: &TerrainGrid, c: isize, r: isize, stride: isize) -> V {
    let (mut dx, mut dz) = (0., 0.);
    for (dr, wr) in [(-1, 1.), (0, 2.), (1, 1.)] {
        for (dc, wc) in [(-1, 1.), (0, 2.), (1, 1.)] {
            let (c, r, w) = (c + dc * stride, r + dr * stride, wr * wc);
            dx += w * (height(g, c + stride, r) - height(g, c - stride, r));
            dz += w * (height(g, c, r + stride) - height(g, c, r - stride));
        }
    }
    let span = 16. * 2. * metres(g.step) * stride as f64;
    norm([-dx / span, 1., -dz / span])
}

/// [`smooth_normal`] (stride 1) of every grid sample of the grid cells `cells` (`[first
/// column, first row, end column, end row]`), computed once for the meshes drawn over them.
pub(crate) struct SampleNormals {
    first: [usize; 2],
    across: usize,
    columns: usize,
    normals: Vec<V>,
}

impl SampleNormals {
    pub(crate) fn new(g: &TerrainGrid, cells: [usize; 4]) -> Self {
        let last = [cells[2].min(g.columns - 1), cells[3].min(g.rows - 1)];
        let first = [cells[0].min(last[0]), cells[1].min(last[1])];
        let normals = (first[1]..=last[1])
            .flat_map(|r| (first[0]..=last[0]).map(move |c| (c as isize, r as isize)))
            .map(|(c, r)| smooth_normal(g, c, r, 1))
            .collect();
        Self {
            first,
            across: last[0] - first[0] + 1,
            columns: g.columns,
            normals,
        }
    }

    /// Grid sample `sample`'s normal; it lies within the cells.
    pub(crate) fn at(&self, sample: usize) -> V {
        let (c, r) = (sample % self.columns, sample / self.columns);
        self.normals[(r - self.first[1]) * self.across + c - self.first[0]]
    }
}

/// Grid coordinates (fractional column and row, unclamped) of `(x, z)` metres.
pub(crate) fn grid_at(g: &TerrainGrid, x: f64, z: f64) -> [f64; 2] {
    let step = metres(g.step);
    [
        (x - metres(g.origin[0])) / step,
        (z - metres(g.origin[1])) / step,
    ]
}
pub fn surface(g: &TerrainGrid, x: f64, z: f64) -> f64 {
    let [gx, gz] = grid_at(g, x, z);
    let c = gx.floor().clamp(0., (g.columns - 2) as f64) as isize;
    let r = gz.floor().clamp(0., (g.rows - 2) as f64) as isize;
    // A refined cell's surface is its fine triangles (#1625).
    if let Some(patch) = crate::fine::patch(g, c as usize, r as usize) {
        return crate::fine::Cell::new(g, patch, c as usize, r as usize).surface(x, z);
    }
    let fx = (gx - c as f64).clamp(0., 1.);
    let fz = (gz - r as f64).clamp(0., 1.);
    let h = |dc, dr| height(g, c + dc, r + dr);
    if fx + fz <= 1. {
        h(0, 0) + (h(1, 0) - h(0, 0)) * fx + (h(0, 1) - h(0, 0)) * fz
    } else {
        h(1, 1) + (h(0, 1) - h(1, 1)) * (1. - fx) + (h(1, 0) - h(1, 1)) * (1. - fz)
    }
}
/// Biome `b`'s ground colour before its tone ([`Biome::base_color`]), packed `0xrrggbb`.
pub fn biome_color(b: Biome) -> u32 {
    let [r, g, b] = b.base_color();
    (u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b)
}
fn overlay(b: Biome) -> bool {
    matches!(
        b,
        Biome::Road | Biome::LakeBed | Biome::Shore | Biome::Plaza | Biome::Farmland
    )
}
pub(crate) fn ground_biomes(g: &TerrainGrid) -> Vec<Biome> {
    g.biomes
        .iter()
        .enumerate()
        .map(|(i, b)| {
            if !overlay(*b) {
                return *b;
            }
            let (c, r) = ((i % g.columns) as isize, (i / g.columns) as isize);
            let mut counts = BTreeMap::new();
            for dr in -2..=2 {
                for dc in -2..=2 {
                    let (x, z) = (c + dc, r + dr);
                    if x >= 0 && z >= 0 && x < g.columns as isize && z < g.rows as isize {
                        let b = g.biomes[z as usize * g.columns + x as usize];
                        if !overlay(b) {
                            *counts.entry(b).or_insert(0) += 1;
                        }
                    }
                }
            }
            let mut best = Biome::Meadow;
            let mut n = 0;
            for (b, count) in counts {
                if count > n {
                    best = b;
                    n = count;
                }
            }
            best
        })
        .collect()
}
pub(crate) fn noise(x: f64, z: f64, cell: f64, seed: f64) -> f64 {
    let (gx, gz) = (x / cell, z / cell);
    let (x0, z0) = (gx.floor(), gz.floor());
    let smooth = |t: f64| t * t * (3. - 2. * t);
    let (fx, fz) = (smooth(gx - x0), smooth(gz - z0));
    // The corners are whole numbers, which `hash` takes as they are, so hash their integers,
    // from the seed's state once (#855): the same values, about half the work. The world's noise
    // runs per terrain sample, ~0.18 s of the browser's scene derivation.
    let s = hash_step(HASH_START, hash_word(seed));
    let (ix, iz) = (x0 as i64 as u32, z0 as i64 as u32);
    let [near, far] = [ix, ix.wrapping_add(1)].map(|x| hash_step(s, x));
    let [a00, a10, a01, a11] = [
        (near, iz),
        (far, iz),
        (near, iz.wrapping_add(1)),
        (far, iz.wrapping_add(1)),
    ]
    .map(|(s, z)| hashed(hash_step(s, z)));
    let near = a00 + (a10 - a00) * fx;
    let far = a01 + (a11 - a01) * fx;
    near + (far - near) * fz
}
pub(crate) fn tone(b: Biome, x: f64, z: f64) -> u32 {
    let base = biome_color(b);
    if !matches!(
        b,
        Biome::Meadow
            | Biome::Hub
            | Biome::Woods
            | Biome::Hollow
            | Biome::Foothills
            | Biome::Highland
            | Biome::Rock
    ) {
        return base;
    }
    let v = noise(x, z, 22., 17.) * 0.7 + noise(x, z, 7., 29.) * 0.3;
    let toned = if v < 0.4 {
        shade(base, 0.9)
    } else if v < 0.62 {
        base
    } else {
        mix(base, 0xa4a46b, 0.2)
    };
    // The ground under the turf takes the grass field's colour seen from above (#1760), so thin
    // grass shows no pale ground between its blades and the field hands over to the terrain
    // beyond its reach without a line (worldgen's `tint_ground`).
    static GRASS: std::sync::LazyLock<u32> = std::sync::LazyLock::new(crate::grass::ground_color);
    mix(toned, *GRASS, GRASS_TINT * crate::grass::turf(b).sqrt())
}

/// How far the ground under full turf turns to the grass field's colour (#1760).
const GRASS_TINT: f64 = 0.5;

/// The far ring's colour at grid sample `(c, r)` of normal `n` (#526): the distant ranges
/// shaded by their relief, so they read as rock faces, ridges, gullies and snowfields rather
/// than one flat grey. Ridges are lighter and gullies darker; rock shows strata and grass holds
/// on its gentler slopes; snow lies only where it is not too steep, and steep snow faces show
/// rock through it; a baked hillshade keeps their form against the light.
fn far_color(g: &TerrainGrid, biome: Biome, c: usize, r: usize, n: V) -> u32 {
    let (ci, ri) = (c as isize, r as isize);
    let h = height(g, ci, ri);
    let [x, z] = g.sample_xz(c, r).map(metres);
    let around = (height(g, ci - 2, ri)
        + height(g, ci + 2, ri)
        + height(g, ci, ri - 2)
        + height(g, ci, ri + 2))
        / 4.;
    let ridge = ((h - around) / 10.).clamp(-1., 1.);
    let steep = 1. - n[1];
    let strata = noise(x * 0.4 + z * 0.3, h * 2.5, 7., 61.);
    let rock = mix(
        0x5e5347,
        0xa8998a,
        strata * 0.8 + 0.1 * noise(x, z, 30., 67.),
    );
    let grassy = |rock: u32, upto: f64| {
        let hold =
            (1. - steep / 0.32).clamp(0., 1.) * (1. - (h - 10.) / (upto - 10.)).clamp(0., 1.);
        mix(
            rock,
            mix(0x5f7442, 0x7b7a52, noise(x, z, 18., 71.)),
            hold * 0.85,
        )
    };
    let color = match biome {
        Biome::Snow | Biome::Rock => {
            // Snow gathers in gullies and on gentle ground above the snow line; ridges and steep
            // faces stay bare.
            let lying = (h - 85.) + 30. * (noise(x, z, 24., 79.) - 0.5) - 20. * ridge;
            let snow =
                ((lying + 5.) / 20.).clamp(0., 1.) * (1. - ((steep - 0.25) / 0.2).clamp(0., 1.));
            let white = mix(0xf2f5f8, 0xb9c6d6, (-ridge).max(0.) * 0.9);
            mix(grassy(rock, 28.), white, snow)
        }
        Biome::Highland | Biome::Foothills => {
            grassy(mix(tone(biome, x, z), rock, steep.min(0.5)), 40.)
        }
        _ => tone(biome, x, z),
    };
    // A soft hillshade from a fixed high light over the macro relief (40 m), baked in: the
    // ranges keep their form against the light at any hour, as distant terrain does in a
    // painted backdrop.
    let span = 4. * metres(g.step);
    let macro_normal = norm([
        -(height(g, ci + 2, ri) - height(g, ci - 2, ri)) / span,
        1.,
        -(height(g, ci, ri + 2) - height(g, ci, ri - 2)) / span,
    ]);
    let light = norm([-0.45, 0.7, 0.55]);
    let lit = (0..3)
        .map(|axis| macro_normal[axis] * light[axis])
        .sum::<f64>()
        .max(0.);
    shade(color, (0.5 + 0.65 * lit) * (0.9 + 0.25 * ridge))
}

/// Grid cell `cell` (metres; its first sample `s`) cut along the edges of the `holes` in it,
/// every piece outside them drawn on the cell's bilinear surface.
fn around_holes(
    out: &mut Geometry,
    g: &TerrainGrid,
    biomes: &[Biome],
    s: usize,
    cell: [f64; 4],
    holes: &[[f64; 4]],
) {
    let cuts = |lo: f64, hi: f64, axis: usize| {
        let mut cuts = vec![lo, hi];
        for hole in holes {
            cuts.extend(
                [hole[axis], hole[axis + 2]]
                    .into_iter()
                    .filter(|&v| lo < v && v < hi),
            );
        }
        cuts.sort_by(f64::total_cmp);
        cuts.dedup();
        cuts
    };
    let (xs, zs) = (cuts(cell[0], cell[2], 0), cuts(cell[1], cell[3], 1));
    let h = |sample: usize| metres(g.heights[sample]);
    let corners = [h(s), h(s + 1), h(s + g.columns), h(s + g.columns + 1)];
    // The cell's corner normals blended like its heights, so a cut cell shades like its
    // neighbours (#1195).
    let normals = [s, s + 1, s + g.columns, s + g.columns + 1].map(|sample| {
        let (c, r) = ((sample % g.columns) as isize, (sample / g.columns) as isize);
        smooth_normal(g, c, r, 1)
    });
    let (width, depth) = (cell[2] - cell[0], cell[3] - cell[1]);
    let mut vertex = |x: f64, z: f64| {
        let (u, v) = ((x - cell[0]) / width, (z - cell[1]) / depth);
        let y = (corners[0] * (1. - u) + corners[1] * u) * (1. - v)
            + (corners[2] * (1. - u) + corners[3] * u) * v;
        let normal = norm(std::array::from_fn(|axis| {
            (normals[0][axis] * (1. - u) + normals[1][axis] * u) * (1. - v)
                + (normals[2][axis] * (1. - u) + normals[3][axis] * u) * v
        }));
        let index = out.p.len() as u32;
        out.p.push([x, y, z]);
        out.n.push(normal);
        out.colors.push(rgb(tone(biomes[s], x, z)).map(f64::from));
        index
    };
    for z in zs.windows(2) {
        for x in xs.windows(2) {
            let piece = [x[0], z[0], x[1], z[1]];
            if holes.iter().any(|hole| overlaps(*hole, piece)) {
                continue;
            }
            let (a, b, c, d) = (
                vertex(x[0], z[0]),
                vertex(x[0], z[1]),
                vertex(x[1], z[0]),
                vertex(x[1], z[1]),
            );
            out.indices.extend([a, b, c, c, b, d]);
        }
    }
}

/// Grid cell `(c, r)`, refined by `patch` (#1625), as its fine triangles: the cell's corner
/// colours blended, the base drawn whole under any overlay.
fn fine_cell(
    out: &mut Geometry,
    g: &TerrainGrid,
    biomes: &[Biome],
    patch: &mmorpg_core::TerrainPatch,
    c: usize,
    r: usize,
) {
    let cell = crate::fine::Cell::new(g, patch, c, r);
    let colors = [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(dc, dr)| {
        let sample = (r + dr) * g.columns + c + dc;
        let [x, z] = g.sample_xz(c + dc, r + dr).map(metres);
        tone(biomes[sample], x, z)
    });
    let sub = cell.subdivision();
    let first = out.p.len() as u32;
    for l in 0..=sub {
        for k in 0..=sub {
            let sample = cell.sample(k, l);
            out.p.push(sample.p);
            out.n.push(sample.n);
            out.colors
                .push(rgb(crate::fine::blend(colors, sample.u, sample.v)).map(f64::from));
        }
    }
    for triangle in cell.triangles() {
        out.indices
            .extend(triangle.map(|(k, l)| first + (l * (sub + 1) + k) as u32));
    }
}

/// Triangulates a grid. A far ring leaves out the cells inside `inner`, the near grid's
/// rectangle `[min x, min z, max x, max z]` in metres, and sinks its vertices inside it. A cell
/// overlapping one of `holes` (`[min x, min z, max x, max z]`, metres) is drawn around it, and
/// a triangle (its grid samples) a ground overlay `covered` entirely is left out (#525).
/// Only the grid cells `cells` (`[first column, first row, end column, end row]`) are drawn.
#[allow(clippy::too_many_arguments)]
pub(crate) fn grid(
    out: &mut Geometry,
    g: &TerrainGrid,
    biomes: &[Biome],
    far: bool,
    inner: [f64; 4],
    holes: &[[f64; 4]],
    covered: &dyn Fn([usize; 3]) -> bool,
    cells: [usize; 4],
) {
    let mut map = BTreeMap::new();
    let normals = SampleNormals::new(g, cells);
    let within = |x: f64, z: f64| inner[0] < x && x < inner[2] && inner[1] < z && z < inner[3];
    let at = |c: usize, r: usize| {
        let [x, z] = g.sample_xz(c, r).map(metres);
        within(x, z)
    };
    for r in cells[1]..cells[3].min(g.rows - 1) {
        for c in cells[0]..cells[2].min(g.columns - 1) {
            if far && at(c, r) && at(c + 1, r) && at(c, r + 1) && at(c + 1, r + 1) {
                continue;
            }
            let s = r * g.columns + c;
            let cell = g.cell_rect(c, r).map(metres);
            if holes.iter().any(|hole| overlaps(*hole, cell)) {
                around_holes(out, g, biomes, s, cell, holes);
                continue;
            }
            if !far && let Some(patch) = crate::fine::patch(g, c, r) {
                fine_cell(out, g, biomes, patch, c, r);
                continue;
            }
            for sample in [
                [s, s + g.columns, s + 1],
                [s + 1, s + g.columns, s + g.columns + 1],
            ]
            .into_iter()
            .filter(|tri| !covered(*tri))
            .flatten()
            {
                let idx = *map.entry(sample).or_insert_with(|| {
                    let (c, r) = (sample % g.columns, sample / g.columns);
                    let [x, z] = g.sample_xz(c, r).map(metres);
                    let h = metres(g.heights[sample]);
                    let y = if far && within(x, z) { h - 4. } else { h };
                    let index = out.p.len() as u32;
                    out.p.push([x, y, z]);
                    let n = normals.at(sample);
                    out.n.push(n);
                    let color = if far {
                        far_color(g, biomes[sample], c, r, n)
                    } else {
                        tone(biomes[sample], x, z)
                    };
                    out.colors.push(rgb(color).map(f64::from));
                    index
                });
                out.indices.push(idx);
            }
        }
    }
}
pub fn bounds(g: &TerrainGrid, name: &str) -> Option<([f64; 2], [f64; 2])> {
    let mut lo = [f64::INFINITY; 2];
    let mut hi = [f64::NEG_INFINITY; 2];
    for (i, b) in g.biomes.iter().enumerate() {
        if b.name() != name {
            continue;
        }
        let p = g.index_xz(i).map(metres);
        for j in 0..2 {
            lo[j] = lo[j].min(p[j]);
            hi[j] = hi[j].max(p[j]);
        }
    }
    lo[0].is_finite().then_some((lo, hi))
}
/// The decorative bed must follow the *rendered* terrain, not world Y=0. Stillwater's
/// shore is eleven metres above that datum; the old flat discs were buried in the bank.
fn bed_ellipse(
    m: &mut Geometry,
    g: &TerrainGrid,
    c: [f64; 2],
    r: [f64; 2],
    band: [f64; 2],
    water_level: f64,
    lift: f64,
) {
    let [inner, outer] = band;
    let segments = 96;
    let rings = ((outer - inner) * r[0].max(r[1]) / 1.5).ceil().max(1.) as usize;
    let point = |radius: f64, angle: f64| {
        // The bed's colour bands can meander, but adjoining bands share the exact
        // same boundary positions so no cracks or overlapping translucent decals form.
        let ideal_x = c[0] + angle.sin() * r[0] * radius;
        let ideal_z = c[1] + angle.cos() * r[1] * radius;
        let shaped = radius * (1. + 0.055 * (noise(ideal_x, ideal_z, 5.3, 711.) - 0.5));
        let x = c[0] + angle.sin() * r[0] * shaped;
        let z = c[1] + angle.cos() * r[1] * shaped;
        [x, surface(g, x, z) + lift, z]
    };
    let face = |corners: &[[f64; 3]]| {
        // Marsh islands and rocks that emerge within a pool are not lake bed.
        if outer >= 0.9 || corners.iter().all(|p| p[1] - lift < water_level - 0.012) {
            m.face(corners);
        }
    };
    ring_faces(band, rings, segments, point, face);
}

/// The polar tessellation of an elliptical band, shared by the lake beds, water and surface
/// hazards: `rings` rings from `band[0]` to `band[1]` of the radii, each of `segments` quads
/// whose corners are `point(radius, angle)`, a band from the centre starting as a triangle fan.
fn ring_faces(
    band: [f64; 2],
    rings: usize,
    segments: usize,
    point: impl Fn(f64, f64) -> V,
    mut face: impl FnMut(&[V]),
) {
    let [inner, outer] = band;
    for ring in 0..rings {
        let from = inner + (outer - inner) * ring as f64 / rings as f64;
        let to = inner + (outer - inner) * (ring + 1) as f64 / rings as f64;
        for i in 0..segments {
            let a = i as f64 / segments as f64 * TAU;
            let b = (i + 1) as f64 / segments as f64 * TAU;
            if ring == 0 && inner == 0. {
                face(&[point(0., a), point(to, a), point(to, b)]);
            } else {
                face(&[point(from, a), point(to, a), point(to, b), point(from, b)]);
            }
        }
    }
}

/// Flat authoritative water level, clipped where the drawn ground rises through it; the water
/// material (#1342) shows the bed through it by depth. More than one radial sample is needed for
/// the shallows to meet a raised bank.
fn water_ellipse(g: &TerrainGrid, c: [f64; 2], r: [f64; 2], level: f64, clipped: bool) -> Geometry {
    let mut out = Geometry::default();
    let segments = 96;
    let rings = (r[0].max(r[1]) / 2.).ceil().max(2.) as usize;
    let point = |radius: f64, angle: f64| {
        let x = c[0] + angle.sin() * r[0] * radius;
        let z = c[1] + angle.cos() * r[1] * radius;
        [x, level + 0.012, z]
    };
    // Unclipped, the drawn ground hides what lies under it (#2102).
    let wet = |p: [f64; 3]| !clipped || surface(g, p[0], p[2]) < level - 0.008;
    let face = |corners: &[[f64; 3]]| {
        // Clip cosmetic water triangles against the same interpolated ground that both
        // clients draw. A raised shore or rock can emerge without a blue glass plane
        // passing through it; this never changes the zone's authored water volume.
        let mut clipped = Vec::with_capacity(corners.len() + 2);
        let mut previous = corners[corners.len() - 1];
        let mut was_wet = wet(previous);
        for &next in corners {
            let is_wet = wet(next);
            if was_wet != is_wet {
                let (mut inside, mut outside) = if was_wet {
                    (previous, next)
                } else {
                    (next, previous)
                };
                for _ in 0..8 {
                    let middle = std::array::from_fn(|axis| (inside[axis] + outside[axis]) / 2.);
                    if wet(middle) {
                        inside = middle;
                    } else {
                        outside = middle;
                    }
                }
                clipped.push(inside);
            }
            if is_wet {
                clipped.push(next);
            }
            previous = next;
            was_wet = is_wet;
        }
        if clipped.len() >= 3 {
            out.face(&clipped);
        }
    };
    ring_faces([0., 1.], rings, segments, point, face);
    // A flat surface: the material's ripples are its only relief.
    out.n.fill([0., 1., 0.]);
    out
}
/// The sea's surface at `level` metres over far grid `ring` (#2102): one flat quad per block of
/// [`SEA_BLOCK`] × [`SEA_BLOCK`] samples that holds a sample below the level. Ground above it hides
/// the rest, so the shoreline is where the drawn terrain meets the surface.
fn sea(ring: &TerrainGrid, level: f64) -> Geometry {
    let mut out = Geometry::default();
    let step = metres(ring.step);
    let [x0, z0] = ring.origin.map(metres);
    for row in (0..ring.rows.saturating_sub(1)).step_by(SEA_BLOCK) {
        for column in (0..ring.columns.saturating_sub(1)).step_by(SEA_BLOCK) {
            let (end_row, end_column) = (
                (row + SEA_BLOCK).min(ring.rows - 1),
                (column + SEA_BLOCK).min(ring.columns - 1),
            );
            let wet = (row..=end_row).any(|r| {
                (column..=end_column).any(|c| metres(ring.heights[r * ring.columns + c]) < level)
            });
            if !wet {
                continue;
            }
            let (ax, bx) = (x0 + step * column as f64, x0 + step * end_column as f64);
            let (az, bz) = (z0 + step * row as f64, z0 + step * end_row as f64);
            out.face(&[
                [ax, level, az],
                [ax, level, bz],
                [bx, level, bz],
                [bx, level, az],
            ]);
        }
    }
    out
}

/// Far samples per side of one sea quad: 400 m at the horizon's 40 m.
const SEA_BLOCK: usize = 10;

/// `g` with every triangle on its own vertices, lit by its face normal softened towards the
/// smooth one (#526): the distant ranges' crags and gullies catch the light at any sun angle
/// instead of shading as one smooth grey swell.
fn faceted(g: &Geometry) -> Geometry {
    let mut out = Geometry::default();
    for tri in g.indices.as_chunks::<3>().0 {
        let [a, b, c] = [0, 1, 2].map(|k| g.p[tri[k] as usize]);
        let face = norm(cross(sub(b, a), sub(c, a)));
        for &i in tri {
            let smooth = g.n[i as usize];
            out.indices.push(out.p.len() as u32);
            out.p.push(g.p[i as usize]);
            out.n.push(norm(std::array::from_fn(|axis| {
                0.65 * face[axis] + 0.35 * smooth[axis]
            })));
            out.colors.push(g.colors[i as usize]);
        }
    }
    out
}

/// The terrain rectangle `[min x, min z, max x, max z]` of grid `g`, in metres.
pub(crate) fn extent(g: &TerrainGrid) -> [f64; 4] {
    g.extent().map(metres)
}

/// An authored surface hazard (#294) lying on the rendered ground: a fan of rings, ice pale
/// and tar near-black, each with a small colour breakup.
fn hazard_ellipse(
    g: &TerrainGrid,
    c: [f64; 2],
    r: [f64; 2],
    kind: mmorpg_core::SurfaceKind,
) -> Geometry {
    let mut out = Geometry::default();
    let segments = 72;
    let rings = (r[0].max(r[1]) / 1.5).ceil().max(2.) as usize;
    let point = |radius: f64, angle: f64| {
        let x = c[0] + angle.sin() * r[0] * radius;
        let z = c[1] + angle.cos() * r[1] * radius;
        [x, surface(g, x, z) + 0.03, z]
    };
    let (near, far) = match kind {
        mmorpg_core::SurfaceKind::Ice => (0xcfe9f5, 0x8fc4dc),
        mmorpg_core::SurfaceKind::Tar => (0x241b12, 0x0f0b08),
    };
    let tint = |p: [f64; 3]| rgb(mix(near, far, noise(p[0], p[2], 3.0, 311.))).map(f64::from);
    let face = |corners: &[[f64; 3]]| {
        out.face(corners);
        out.colors.extend(corners.iter().copied().map(&tint));
    };
    ring_faces([0., 1.], rings, segments, point, face);
    out
}

/// The terrain's static draws: the far ring, lake beds and water. The terrain grid
/// itself is drawn in visual tiles ([`crate::tiles::Tiles`], #526).
pub fn build(b: &mut Batcher, s: &Scenery, g: &TerrainGrid) -> Vec<Draw> {
    let ring = s.far_terrain_grid(s.far_step_units());
    let mut far = Geometry::default();
    grid(
        &mut far,
        &ring,
        &ring.biomes,
        true,
        extent(g),
        &[],
        &|_| false,
        [0, 0, usize::MAX, usize::MAX],
    );
    *b.global("far", 0xffffff) = faceted(&far);
    let mut water = Vec::new();
    // The atlas's sea at its level over the far ring (#2102), where the far terrain lies below it.
    if let Some(horizon) = s.horizon() {
        let mut mat = material(0xffffff, false);
        mat.water = Some(crate::water::SEA);
        water.push(Draw {
            id: "sea".into(),
            resource_key: "scenery:sea".into(),
            geometry: Arc::new(sea(&ring, metres(horizon.sea_level))),
            model: matrix(ID),
            material: mat,
        });
    }
    for (i, w) in s.water.iter().enumerate() {
        let c = w.centre.map(metres);
        let r = w.radii.map(metres);
        // Stillwater's bed is its submerged terrain's own ground layers, by depth (#1343,
        // `ground::weights`), so it follows the basin rather than rings of the ellipse.
        // Another terrain zone's lake (Isen Tarn, #2102) has an irregular shore inside its
        // ellipse, shaped in the ground: its bed is the ground's own layers, and its surface is
        // the whole ellipse, which the ground cuts at the real shoreline (the depth test).
        let shaped = !s.greyhaven() && s.terrain_land().is_some();
        let ringed = !shaped
            && !(s.greyhaven()
                && w.name == mmorpg_greyhaven::greyhaven_vale::stillwater_lake().name);
        // The shore beyond the water's edge is the sand overlay; these rings dress
        // the actual submerged terrain of the other lakes and pools.
        for (outer, inner, col, lift) in [
            (1.02, 0.9, mix(0xcdbb88, 0x4f5a44, 0.35), 0.035),
            (0.9, 0.72, mix(0xcdbb88, 0x4f5a44, 0.7), 0.042),
            (0.72, 0.45, 0x4f5a44, 0.05),
            (0.45, 0., shade(0x4f5a44, 0.85), 0.058),
        ]
        .into_iter()
        .filter(|_| ringed)
        {
            bed_ellipse(
                b.global("lake-bed", col),
                g,
                c,
                r,
                [inner, outer],
                metres(w.surface),
                lift,
            );
        }
        let mesh = water_ellipse(g, c, r, metres(w.surface), !shaped);
        let mut mat = material(0xffffff, false);
        // The wetlands' waters are peat-stained pools; every other lake is clear (#1342).
        mat.water = Some(crate::water::still(w.name));
        water.push(Draw {
            id: format!("water-{i}"),
            resource_key: format!("scenery:water:{i}"),
            geometry: Arc::new(mesh),
            model: matrix(ID),
            material: mat,
        });
    }
    // Authored surface hazards (#294): ice and tar, drawn on the ground like water.
    for patch in &s.surfaces {
        let mesh = hazard_ellipse(
            g,
            patch.centre.map(metres),
            patch.radii.map(metres),
            patch.kind,
        );
        let mut mat = material(0xffffff, false);
        mat.opacity = match patch.kind {
            mmorpg_core::SurfaceKind::Ice => 0.82,
            mmorpg_core::SurfaceKind::Tar => 0.94,
        };
        water.push(Draw {
            id: format!("surface-{}", patch.id),
            resource_key: format!("scenery:surface:{}", patch.id),
            geometry: Arc::new(mesh),
            model: matrix(ID),
            material: mat,
        });
    }
    water
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Isendale's horizon (#2102) is drawn as the far ring over its atlas terrain and one sea
    /// draw at the atlas's sea level, its quads only where the far terrain lies below it. Prints
    /// the draws' cost.
    #[test]
    fn isendales_horizon_is_far_terrain_and_sea() {
        mmorpg_greyhaven::install();
        let s = mmorpg_scenery::scenery_for_zone(mmorpg_greyhaven::isendale::ZONE);
        let g = s.terrain_grid(crate::TERRAIN_STEP_UNITS);
        let mut b = Batcher::default();
        let water = build(&mut b, &s, &g);
        let level = metres(s.horizon().expect("a horizon").sea_level);
        let draws: std::collections::BTreeMap<_, _> =
            water.iter().map(|draw| (draw.id.as_str(), draw)).collect();
        assert_eq!(draws.len(), water.len(), "water draw names must be unique");
        let sea = draws["sea"];
        assert!(sea.material.water.is_some());
        assert!(sea.geometry.p.iter().all(|p| (p[1] - level).abs() < 1e-9));
        let tarn = draws["water-0"];
        let far = b.global("far", 0xffffff).indices.len() / 3;
        eprintln!(
            "far ring {far} triangles; sea {} triangles; tarn {} triangles",
            sea.geometry.indices.len() / 3,
            tarn.geometry.indices.len() / 3
        );
        assert!(sea.geometry.indices.len() / 3 < 2_000);
    }

    /// [`noise`] as it hashed every corner before its integer path (#855).
    fn reference(x: f64, z: f64, cell: f64, seed: f64) -> f64 {
        let (gx, gz) = (x / cell, z / cell);
        let (x0, z0) = (gx.floor(), gz.floor());
        let smooth = |t: f64| t * t * (3. - 2. * t);
        let (fx, fz) = (smooth(gx - x0), smooth(gz - z0));
        let a = |x, z| hash(&[seed, x0 + x, z0 + z]);
        let near = a(0., 0.) + (a(1., 0.) - a(0., 0.)) * fx;
        let far = a(0., 1.) + (a(1., 1.) - a(0., 1.)) * fx;
        near + (far - near) * fz
    }

    #[test]
    fn noise_hashes_corners_as_before() {
        let mut checked = 0;
        for (cell, seed) in [
            (11., 41.),
            (4., 43.),
            (22., 17.),
            (0.37, 549.),
            (9., 51398.),
        ] {
            for i in -300..300 {
                let (x, z) = (f64::from(i) * 1.37 - 0.5, f64::from(i * 7 % 401) * -2.11);
                for (x, z) in [(x, z), (-0., z), (x, -0.), (x * 1e9, z * 3e7)] {
                    assert_eq!(
                        noise(x, z, cell, seed).to_bits(),
                        reference(x, z, cell, seed).to_bits(),
                        "noise({x}, {z}, {cell}, {seed})"
                    );
                    checked += 1;
                }
            }
        }
        assert!(checked > 10_000);
    }
}
