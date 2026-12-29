//! Ambient life (#1698): fireflies at night, butterflies by day, dust motes drifting through the
//! light and leaves falling from the canopy, one particle system both clients draw.
//!
//! A [`Site`] is a box of air over the ground where one [`Kind`] lives. Sites come from the
//! scene's authored presentation data alone: every 40 m cell of woodland (the placed broadleaf
//! and conifer trees) gets leaves, dust and fireflies, a cell with a few trees (a clearing or
//! the wood's edge) butterflies, and every still water body fireflies over its shore. A scene
//! may add its own sites ([`AmbientLife::with_sites`], the forest-ruins showcase #1693 places
//! them this way). Only the [`MAX_ACTIVE_SITES`] sites nearest the camera, within
//! [`NEAR_METRES`], run an emitter ([`AmbientLife::near`]); a kind spawns only in its hours of
//! the zone clock ([`Kind::active_at`]), and what it spawned lives out its life.
//!
//! [`emitter`] describes a site's emitter in renderer-neutral terms ([`Emitter`]): the native
//! and WebGPU client turn it into a render-engine GPU emitter, the WebGL 2 client into
//! three-lighting's CPU port of the same emitter, so the same seed spawns the same particles.
//! Every one is cosmetic: the graphics preset thins it (render-engine's `cosmetic_particles`)
//! or, on `low`, turns it off with the other ambient particles. The day kinds (butterflies,
//! dust, leaves) are shaded by the scene's lights (#1759); fireflies glow in their own HDR
//! colour. [`sprite`] draws the sprites.
//! Presentation only: nothing here reads or feeds gameplay.
use crate::geometry::metres_f32;
use crate::lod::Placement;
use crate::nature::{BROADLEAF, CONIFER};
use mmorpg_core::rng::splitmix64;
use std::collections::BTreeMap;

/// Most sites running an emitter at once.
pub const MAX_ACTIVE_SITES: usize = 12;
/// Sites farther than this (horizontally, from the camera to the site's box) run none.
pub const NEAR_METRES: f32 = 60.0;
/// The camera moves this far before the nearest sites are chosen again.
pub const RESELECT_METRES: f32 = 4.0;
/// The woodland cells' size.
pub const CELL_METRES: f32 = 40.0;
/// Trees in a cell from which it is woodland (leaves need this many broadleaves) ...
const WOODLAND_TREES: u32 = 8;
const LEAF_TREES: u32 = 4;
/// ... and from which a cell with fewer is a clearing or the wood's edge.
const EDGE_TREES: u32 = 2;
/// Most particles alive at one site.
const MAX_PER_SITE: u32 = 160;

/// What lives at a site.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    /// Glowing, slowly pulsing points at night.
    Fireflies,
    /// Fluttering, sunlit wings by day.
    Butterflies,
    /// Tiny motes drifting in the daylight.
    Dust,
    /// Leaves tumbling down from the canopy by day.
    Leaves,
}

impl Kind {
    pub const ALL: [Self; 4] = [Self::Fireflies, Self::Butterflies, Self::Dust, Self::Leaves];

    /// Its name in authored site lists: `fireflies`, `butterflies`, `dust` or `leaves`.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Fireflies => "fireflies",
            Self::Butterflies => "butterflies",
            Self::Dust => "dust",
            Self::Leaves => "leaves",
        }
    }

    /// The kind named `name`.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.name() == name)
    }

    /// The zone-clock hours it spawns in, `[from, to)`, wrapping past midnight.
    #[must_use]
    pub fn hours(self) -> [f32; 2] {
        match self {
            Self::Fireflies => [18.6, 5.5],
            Self::Butterflies => [7.0, 18.2],
            Self::Dust => [6.5, 19.0],
            Self::Leaves => [6.0, 20.0],
        }
    }

    /// Whether it spawns at zone-clock `hour`.
    #[must_use]
    pub fn active_at(self, hour: f32) -> bool {
        let [from, to] = self.hours();
        let hour = hour.rem_euclid(24.0);
        if from <= to {
            (from..to).contains(&hour)
        } else {
            hour >= from || hour < to
        }
    }

    /// Particles alive per 100 m² of a site's footprint.
    fn density(self) -> f32 {
        match self {
            Self::Fireflies => 12.0,
            Self::Butterflies => 2.5,
            Self::Dust => 10.0,
            Self::Leaves => 1.5,
        }
    }
}

/// A box of air one kind lives in: `centre` on the ground (metres, world), `half` its half
/// extents along x and z.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Site {
    pub kind: Kind,
    pub centre: [f32; 3],
    pub half: [f32; 2],
}

/// A scene's ambient-life sites and which run nearest the camera.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AmbientLife {
    sites: Vec<Site>,
}

impl AmbientLife {
    /// The sites of a scene: its woodland cells from the placed `placements` (only the trees
    /// count) and fireflies over each still water body in `water` (centre on the surface and
    /// half extents x, z), in that order.
    #[must_use]
    pub fn derive(placements: &[Placement], water: &[([f32; 3], [f32; 2])]) -> Self {
        // Per cell: trees, broadleaves and the sum of their ground heights.
        let mut cells: BTreeMap<(i32, i32), (u32, u32, f32)> = BTreeMap::new();
        for placement in placements {
            let broadleaf = placement.entry == BROADLEAF;
            if !broadleaf && placement.entry != CONIFER {
                continue;
            }
            let [x, y, z] = [
                placement.model[12],
                placement.model[13],
                placement.model[14],
            ];
            let cell = (
                (x / CELL_METRES).floor() as i32,
                (z / CELL_METRES).floor() as i32,
            );
            let (trees, broadleaves, ground) = cells.entry(cell).or_default();
            *trees += 1;
            *broadleaves += u32::from(broadleaf);
            *ground += y;
        }
        let mut sites = Vec::new();
        let half = [CELL_METRES / 2.0; 2];
        for (&(cx, cz), &(trees, broadleaves, ground)) in &cells {
            let centre = [
                (cx as f32 + 0.5) * CELL_METRES,
                ground / trees as f32,
                (cz as f32 + 0.5) * CELL_METRES,
            ];
            let at = |kind| Site { kind, centre, half };
            if trees >= WOODLAND_TREES {
                sites.push(at(Kind::Dust));
                sites.push(at(Kind::Fireflies));
            } else if trees >= EDGE_TREES {
                sites.push(at(Kind::Butterflies));
            }
            if broadleaves >= LEAF_TREES {
                sites.push(at(Kind::Leaves));
            }
        }
        for &(centre, [hx, hz]) in water {
            // Over the water and a little of its shore.
            sites.push(Site {
                kind: Kind::Fireflies,
                centre,
                half: [hx * 1.1, hz * 1.1],
            });
        }
        Self { sites }
    }

    /// The sites of the zone `scenery` presents: its woods among `placements`, its water and, in
    /// Greyhaven, the authored sites.
    #[must_use]
    pub fn of_scenery(scenery: &mmorpg_scenery::Scenery, placements: &[Placement]) -> Self {
        let water: Vec<_> = (scenery.water.iter())
            .map(|water| {
                let [x, z] = water.centre.map(metres_f32);
                (
                    [x, metres_f32(water.surface), z],
                    water.radii.map(metres_f32),
                )
            })
            .collect();
        let life = Self::derive(placements, &water);
        if scenery.greyhaven() {
            life.with_sites(greyhaven_sites())
        } else {
            life
        }
    }

    /// These sites and `authored` ones after them.
    #[must_use]
    pub fn with_sites(mut self, authored: impl IntoIterator<Item = Site>) -> Self {
        self.sites.extend(authored);
        self
    }

    /// Every site, in a stable order.
    #[must_use]
    pub fn sites(&self) -> &[Site] {
        &self.sites
    }

    /// The indices of the sites that run an emitter for a camera at `eye`: the nearest
    /// [`MAX_ACTIVE_SITES`] within [`NEAR_METRES`] of their box, nearest first (ties by index).
    /// Returns how many sites it looked at (its work).
    pub fn near(&self, eye: [f32; 3], out: &mut Vec<u32>) -> usize {
        let mut found: Vec<(f32, u32)> = Vec::new();
        for (index, site) in self.sites.iter().enumerate() {
            let dx = ((eye[0] - site.centre[0]).abs() - site.half[0]).max(0.0);
            let dz = ((eye[2] - site.centre[2]).abs() - site.half[1]).max(0.0);
            let squared = dx * dx + dz * dz;
            if squared <= NEAR_METRES * NEAR_METRES {
                found.push((squared, index as u32));
            }
        }
        found.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        out.clear();
        out.extend(
            found
                .into_iter()
                .take(MAX_ACTIVE_SITES)
                .map(|(_, index)| index),
        );
        self.sites.len()
    }
}

/// The sites authored in a scene's `ambient-life.json` (`{"sites": [{"kind", "centre",
/// "half"}]}`, metres).
///
/// # Errors
///
/// For malformed JSON or an unknown kind.
pub fn authored_sites(json: &str) -> Result<Vec<Site>, String> {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct File {
        #[allow(dead_code)]
        note: Option<String>,
        sites: Vec<Authored>,
    }
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Authored {
        kind: String,
        centre: [f32; 3],
        half: [f32; 2],
    }
    let file: File =
        serde_json::from_str(json).map_err(|error| format!("ambient life: {error}"))?;
    file.sites
        .into_iter()
        .map(|site| {
            Ok(Site {
                kind: Kind::from_name(&site.kind)
                    .ok_or_else(|| format!("unknown ambient life {:?}", site.kind))?,
                centre: site.centre,
                half: site.half,
            })
        })
        .collect()
}

/// Greyhaven's authored sites (`content/greyhaven/ambient-life.json`).
#[must_use]
pub fn greyhaven_sites() -> Vec<Site> {
    authored_sites(include_str!("../../../content/greyhaven/ambient-life.json"))
        .expect("content/greyhaven/ambient-life.json is valid")
}

/// A particle sprite.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Sprite {
    /// A soft white disc.
    Soft,
    /// A leaf tumbling over [`SPRITE_FRAMES`] flipbook frames.
    Leaf,
    /// A butterfly beating its wings over [`SPRITE_FRAMES`] flipbook frames.
    Butterfly,
}

impl Sprite {
    pub const ALL: [Self; 3] = [Self::Soft, Self::Leaf, Self::Butterfly];

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Soft => "soft",
            Self::Leaf => "leaf",
            Self::Butterfly => "butterfly",
        }
    }

    /// Its flipbook grid (columns, rows); one frame for [`Self::Soft`].
    #[must_use]
    pub fn grid(self) -> [u32; 2] {
        match self {
            Self::Soft => [1, 1],
            Self::Leaf | Self::Butterfly => [SPRITE_GRID, SPRITE_GRID],
        }
    }
}

/// The animated sprites' flipbook: an 8 × 8 grid of 32-pixel frames, run once over a
/// particle's life, so the poses repeat many times in it.
const SPRITE_GRID: u32 = 8;
const FRAME_PIXELS: u32 = 32;
pub const SPRITE_FRAMES: u32 = SPRITE_GRID * SPRITE_GRID;

/// A square sRGB RGBA8 sprite, `size` pixels a side, white where the particle's colour shows.
#[derive(Clone, Debug, PartialEq)]
pub struct SpriteImage {
    pub size: u32,
    pub rgba: Vec<u8>,
}

/// Draws `sprite`.
#[must_use]
pub fn sprite(sprite: Sprite) -> SpriteImage {
    match sprite {
        Sprite::Soft => {
            const N: u32 = 64;
            let mut rgba = Vec::with_capacity((N * N * 4) as usize);
            for y in 0..N {
                for x in 0..N {
                    let px = (x as f32 + 0.5) / N as f32 * 2.0 - 1.0;
                    let py = (y as f32 + 0.5) / N as f32 * 2.0 - 1.0;
                    let alpha = (1.0 - (px * px + py * py)).max(0.0).powi(2);
                    rgba.extend_from_slice(&[255, 255, 255, (alpha * 255.0).round() as u8]);
                }
            }
            SpriteImage { size: N, rgba }
        }
        Sprite::Leaf | Sprite::Butterfly => {
            let size = SPRITE_GRID * FRAME_PIXELS;
            let mut rgba = vec![0; (size * size * 4) as usize];
            for frame in 0..SPRITE_FRAMES {
                let (col, row) = (frame % SPRITE_GRID, frame / SPRITE_GRID);
                for y in 0..FRAME_PIXELS {
                    for x in 0..FRAME_PIXELS {
                        let p = [
                            (x as f32 + 0.5) / FRAME_PIXELS as f32 * 2.0 - 1.0,
                            (y as f32 + 0.5) / FRAME_PIXELS as f32 * 2.0 - 1.0,
                        ];
                        let (shade, alpha) = if sprite == Sprite::Leaf {
                            leaf(p, frame)
                        } else {
                            butterfly(p, frame)
                        };
                        let at = (((row * FRAME_PIXELS + y) * size + col * FRAME_PIXELS + x) * 4)
                            as usize;
                        let grey = (shade * 255.0).round() as u8;
                        rgba[at..at + 4].copy_from_slice(&[
                            grey,
                            grey,
                            grey,
                            (alpha * 255.0).round() as u8,
                        ]);
                    }
                }
            }
            SpriteImage { size, rgba }
        }
    }
}

fn coverage(distance: f32) -> f32 {
    // About a pixel of edge at 32 pixels a frame.
    (0.5 - distance * 16.0).clamp(0.0, 1.0)
}

/// A leaf turning about its length and spinning: an ellipse whose width follows the turn, with
/// a darker midrib.
fn leaf([x, y]: [f32; 2], frame: u32) -> (f32, f32) {
    let turn = frame as f32 / 8.0 * std::f32::consts::TAU;
    let spin = frame as f32 / 23.0 * std::f32::consts::TAU;
    let (s, c) = spin.sin_cos();
    let (u, v) = (c * x + s * y, -s * x + c * y);
    let width = 0.35 * turn.cos().abs().max(0.15);
    let length = 0.8;
    let r = (u / width).powi(2) + (v / length).powi(2);
    let alpha = coverage((r.sqrt() - 1.0) * width.min(length));
    let shade = if u.abs() < 0.04 {
        0.7
    } else {
        1.0 - 0.15 * (v / length)
    };
    (shade, alpha)
}

/// A butterfly seen from above, its two pairs of wings folding up and opening again.
fn butterfly([x, y]: [f32; 2], frame: u32) -> (f32, f32) {
    // Open, half, closed, half: four frames a beat.
    let open = [1.0, 0.55, 0.15, 0.55][(frame % 4) as usize];
    let body = coverage(((x / 0.07).powi(2) + (y / 0.55).powi(2)).sqrt() - 1.0);
    let wx = x.abs() / open;
    let fore = ((wx - 0.45) / 0.45).powi(2) + ((y + 0.22) / 0.42).powi(2);
    let hind = ((wx - 0.35) / 0.35).powi(2) + ((y - 0.3) / 0.3).powi(2);
    let wing = coverage((fore.min(hind).sqrt() - 1.0) * 0.35 * open);
    let edge = fore.min(hind) > 0.55;
    let shade = if body > 0.5 {
        0.25
    } else if edge {
        0.45
    } else {
        1.0
    };
    (shade, body.max(wing))
}

/// One site's emitter in renderer-neutral terms (render-engine's `Emitter` and three-lighting's
/// `EmitterDescription`). Each particle's random values draw in this order: position, velocity,
/// lifetime, age, colour.
#[derive(Clone, Debug, PartialEq)]
pub struct Emitter {
    pub capacity: u32,
    /// Spawns per second.
    pub rate: f32,
    pub seed: u32,
    /// Spawn box, metres from the site's centre.
    pub position: [[f32; 3]; 2],
    /// Initial velocity, m/s, uniform per axis.
    pub velocity: [[f32; 3]; 2],
    pub lifetime: [f32; 2],
    /// Initial age, so a site that starts running is already populated.
    pub age: [f32; 2],
    /// Initial linear colour, uniform per channel; [`Self::color_over_life`] multiplies it.
    pub color: [[f32; 4]; 2],
    pub accel: [f32; 3],
    /// `(age fraction, [width, height])`, metres.
    pub size_over_life: Vec<(f32, [f32; 2])>,
    /// `(age fraction, rgba)` multiplying [`Self::color`].
    pub color_over_life: Vec<(f32, [f32; 4])>,
    pub sprite: Sprite,
    /// Shaded by the scene's lights (diffuse only), otherwise unlit HDR colour.
    pub lit: bool,
    /// Added to the frame, otherwise alpha blended.
    pub additive: bool,
    /// Metres of soft edge against the opaque scene.
    pub depth_fade: f32,
    /// Whether it spawns (its kind's hours).
    pub active: bool,
}

/// The emitter of `sites[index]` at zone-clock `hour`.
#[must_use]
pub fn emitter(site: &Site, index: u32, hour: f32) -> Emitter {
    let [hx, hz] = site.half;
    let kind = site.kind;
    let area = 4.0 * hx * hz;
    let count = ((area / 100.0 * kind.density()).ceil() as u32).clamp(2, MAX_PER_SITE);
    let seed = splitmix64(u64::from(index) << 8 | kind as u64) as u32;
    let box_at = |low: f32, high: f32| [[-hx, low, -hz], [hx, high, hz]];
    let fade = |rgb: [f32; 3], keys: &[(f32, f32)]| -> Vec<(f32, [f32; 4])> {
        keys.iter()
            .map(|&(t, a)| (t, [rgb[0], rgb[1], rgb[2], a]))
            .collect()
    };
    let (lifetime, mut description) = match kind {
        Kind::Fireflies => (
            [4.0, 7.0],
            Emitter {
                position: box_at(0.3, 2.4),
                velocity: [[-0.25, -0.08, -0.25], [0.25, 0.12, 0.25]],
                color: [[2.4, 3.6, 0.5, 1.0], [3.4, 4.2, 0.9, 1.0]],
                accel: [0.0, 0.0, 0.0],
                size_over_life: vec![(0.0, [0.09, 0.09])],
                // Pulsing: lit, dim, lit, dark.
                color_over_life: fade(
                    [1.0; 3],
                    &[
                        (0.0, 0.0),
                        (0.12, 1.0),
                        (0.3, 0.15),
                        (0.48, 1.0),
                        (0.66, 0.1),
                        (0.82, 0.9),
                        (1.0, 0.0),
                    ],
                ),
                sprite: Sprite::Soft,
                lit: false,
                additive: true,
                depth_fade: 0.0,
                ..base()
            },
        ),
        Kind::Butterflies => (
            [6.0, 10.0],
            Emitter {
                position: box_at(0.3, 1.8),
                velocity: [[-0.7, -0.15, -0.7], [0.7, 0.25, 0.7]],
                color: [[0.95, 0.55, 0.12, 1.0], [1.0, 0.95, 0.85, 1.0]],
                accel: [0.0, -0.01, 0.0],
                size_over_life: vec![(0.0, [0.2, 0.2])],
                color_over_life: fade([1.0; 3], &[(0.0, 0.0), (0.1, 1.0), (0.9, 1.0), (1.0, 0.0)]),
                sprite: Sprite::Butterfly,
                lit: true,
                additive: false,
                depth_fade: 0.05,
                ..base()
            },
        ),
        Kind::Dust => (
            [8.0, 12.0],
            Emitter {
                position: box_at(0.4, 6.0),
                velocity: [[-0.06, -0.03, -0.06], [0.06, 0.04, 0.06]],
                color: [[0.3, 0.28, 0.22, 1.0], [0.42, 0.39, 0.3, 1.0]],
                accel: [0.0, 0.0, 0.0],
                size_over_life: vec![(0.0, [0.04, 0.04])],
                color_over_life: fade([1.0; 3], &[(0.0, 0.0), (0.2, 0.6), (0.8, 0.6), (1.0, 0.0)]),
                sprite: Sprite::Soft,
                lit: true,
                additive: true,
                depth_fade: 0.0,
                ..base()
            },
        ),
        Kind::Leaves => (
            [9.0, 12.0],
            Emitter {
                position: box_at(3.5, 8.5),
                velocity: [[-0.15, -0.75, -0.3], [0.45, -0.5, 0.3]],
                color: [[0.42, 0.42, 0.12, 1.0], [0.72, 0.44, 0.14, 1.0]],
                accel: [0.04, 0.0, 0.02],
                size_over_life: vec![(0.0, [0.15, 0.15])],
                color_over_life: fade([1.0; 3], &[(0.0, 0.0), (0.05, 1.0), (0.9, 1.0), (1.0, 0.0)]),
                sprite: Sprite::Leaf,
                lit: true,
                additive: false,
                depth_fade: 0.1,
                ..base()
            },
        ),
    };
    description.capacity = count + count / 3 + 1;
    description.rate = count as f32 / ((lifetime[0] + lifetime[1]) / 2.0);
    description.seed = seed;
    description.lifetime = lifetime;
    description.age = [0.0, lifetime[0] * 0.8];
    description.active = kind.active_at(hour);
    description
}

fn base() -> Emitter {
    Emitter {
        capacity: 1,
        rate: 0.0,
        seed: 0,
        position: [[0.0; 3]; 2],
        velocity: [[0.0; 3]; 2],
        lifetime: [1.0; 2],
        age: [0.0; 2],
        color: [[1.0; 4]; 2],
        accel: [0.0; 3],
        size_over_life: Vec::new(),
        color_over_life: Vec::new(),
        sprite: Sprite::Soft,
        lit: false,
        additive: false,
        depth_fade: 0.0,
        active: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree(entry: &'static str, x: f32, z: f32) -> Placement {
        let mut model = [0.0; 16];
        model[0] = 1.0;
        model[5] = 1.0;
        model[10] = 1.0;
        model[15] = 1.0;
        model[12] = x;
        model[13] = 2.0;
        model[14] = z;
        Placement {
            entry,
            model,
            scale: 1.0,
            cull: crate::Cull::Far,
            tint: 0,
        }
    }

    #[test]
    fn woods_clearings_and_water_get_their_kinds() {
        let mut placements: Vec<_> = (0..10)
            .map(|i| tree(BROADLEAF, 5.0 + i as f32, 5.0))
            .collect();
        placements.extend((0..3).map(|i| tree(CONIFER, 45.0 + i as f32, 5.0)));
        let life = AmbientLife::derive(&placements, &[([200.0, 1.0, 0.0], [10.0, 5.0])]);
        let kinds: Vec<_> = life.sites().iter().map(|site| site.kind).collect();
        assert_eq!(
            kinds,
            [
                Kind::Dust,
                Kind::Fireflies,
                Kind::Leaves,
                Kind::Butterflies,
                Kind::Fireflies
            ]
        );
        assert_eq!(life.sites()[0].centre, [20.0, 2.0, 20.0]);
        let mut near = Vec::new();
        assert_eq!(life.near([60.0, 0.0, 20.0], &mut near), 5);
        assert_eq!(
            near,
            [3, 0, 1, 2],
            "the clearing first, the far water out of reach"
        );
    }

    #[test]
    fn at_most_the_nearest_sites_run() {
        let sites = (0..40).map(|i| Site {
            kind: Kind::Dust,
            centre: [i as f32 * 3.0, 0.0, 0.0],
            half: [1.0, 1.0],
        });
        let life = AmbientLife::default().with_sites(sites);
        let mut near = Vec::new();
        life.near([0.0; 3], &mut near);
        assert_eq!(near, (0..MAX_ACTIVE_SITES as u32).collect::<Vec<_>>());
    }

    #[test]
    fn kinds_keep_their_hours() {
        assert!(Kind::Fireflies.active_at(23.0) && Kind::Fireflies.active_at(2.0));
        assert!(!Kind::Fireflies.active_at(12.0));
        assert!(Kind::Butterflies.active_at(12.0) && !Kind::Butterflies.active_at(21.0));
        assert!(!Kind::Leaves.active_at(3.0) && Kind::Leaves.active_at(15.0));
    }

    #[test]
    fn emitters_are_bounded_and_stable() {
        for kind in Kind::ALL {
            let site = Site {
                kind,
                centre: [0.0; 3],
                half: [200.0, 200.0],
            };
            let a = emitter(&site, 3, 12.0);
            assert_eq!(a, emitter(&site, 3, 12.0));
            assert!(a.capacity <= MAX_PER_SITE * 2 && a.rate > 0.0);
            assert!(a.color_over_life.len() <= 8 && a.size_over_life.len() <= 8);
            assert_ne!(a.seed, emitter(&site, 4, 12.0).seed);
        }
    }

    #[test]
    fn sprites_fill_their_frames() {
        for kind in Sprite::ALL {
            let image = sprite(kind);
            assert_eq!(image.rgba.len(), (image.size * image.size * 4) as usize);
            assert!(image.size.is_power_of_two());
            assert!(image.rgba.chunks(4).any(|texel| texel[3] == 255));
        }
    }

    #[test]
    fn greyhaven_authored_sites_parse() {
        mmorpg_greyhaven::install();
        // Each stands on Greyhaven's drawn ground (the Wolfrun ruins' glade, #1693, among them).
        let scenery = mmorpg_scenery::greyhaven_vale_scenery();
        for site in greyhaven_sites() {
            let units = |metres: f32| (metres * mmorpg_core::UNITS_PER_METRE as f32) as i32;
            let ground = scenery.surface_at(units(site.centre[0]), units(site.centre[2])) as f32
                / mmorpg_core::UNITS_PER_METRE as f32;
            assert!(
                (site.centre[1] - ground).abs() < 0.5,
                "{site:?} on ground {ground}"
            );
        }
        assert!(
            authored_sites(r#"{"sites":[{"kind":"moths","centre":[0,0,0],"half":[1,1]}]}"#)
                .is_err()
        );
    }
}
