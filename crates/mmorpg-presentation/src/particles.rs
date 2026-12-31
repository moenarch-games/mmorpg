//! Particle emitters in renderer-neutral terms, the one vocabulary of the ambient life
//! ([`crate::ambient_life`]), the campfires ([`campfire`]) and the spell effects
//! ([`crate::spell_particles`]).
//!
//! The native and WebGPU client turns an [`Emitter`] into a render-engine GPU emitter, the
//! WebGL 2 client into three-lighting's CPU port of it, so the same seed spawns the same
//! particles on both. Presentation only: nothing here reads or feeds gameplay.

/// Where a particle starts, metres from its emitter.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Origin {
    /// Uniform in the box between two corners.
    Box([[f32; 3]; 2]),
    Sphere {
        centre: [f32; 3],
        radius: f32,
        /// On the sphere's surface only, otherwise anywhere in it.
        surface: bool,
    },
}

/// A particle's first velocity, m/s.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Motion {
    /// Uniform per axis between two velocities.
    Between([[f32; 3]; 2]),
    /// Within `spread` radians of `direction`.
    Cone {
        direction: [f32; 3],
        spread: f32,
        speed: [f32; 2],
    },
    /// Away from `centre`.
    Outward { centre: [f32; 3], speed: [f32; 2] },
}

/// One emitter (render-engine's `Emitter` and three-lighting's `EmitterDescription`). Each
/// particle's random values draw in this order: position, velocity, lifetime, age, colour.
#[derive(Clone, Debug, PartialEq)]
pub struct Emitter {
    pub capacity: u32,
    /// Spawns per second; 0 spawns by bursts alone.
    pub rate: f32,
    pub seed: u32,
    pub origin: Origin,
    pub motion: Motion,
    pub lifetime: [f32; 2],
    /// Initial age: an emitter that starts running is already populated, and a burst's
    /// flipbooks do not all show the same frame.
    pub age: [f32; 2],
    /// Initial linear colour, uniform per channel; [`Self::color_over_life`] multiplies it.
    pub color: [[f32; 4]; 2],
    pub accel: [f32; 3],
    /// `(age fraction, [width, height])`, metres.
    pub size_over_life: Vec<(f32, [f32; 2])>,
    /// `(age fraction, rgba)` multiplying [`Self::color`].
    pub color_over_life: Vec<(f32, [f32; 4])>,
    /// `None` draws a plain quad: a spark.
    pub sprite: Option<Sprite>,
    /// The quad's width lies along its velocity, otherwise it faces the camera upright.
    pub along_velocity: bool,
    /// Shaded by the scene's lights (diffuse only), otherwise unlit HDR colour.
    pub lit: bool,
    /// Added to the frame, otherwise alpha blended.
    pub additive: bool,
    /// Metres of soft edge against the opaque scene.
    pub depth_fade: f32,
    /// Whether it spawns on its own.
    pub active: bool,
    /// Thinned by the graphics preset's cosmetic budget.
    pub cosmetic: bool,
}

impl Default for Emitter {
    fn default() -> Self {
        Self {
            capacity: 1,
            rate: 0.,
            seed: 0,
            origin: Origin::Box([[0.; 3]; 2]),
            motion: Motion::Between([[0.; 3]; 2]),
            lifetime: [1.; 2],
            age: [0.; 2],
            color: [[1.; 4]; 2],
            accel: [0.; 3],
            size_over_life: Vec::new(),
            color_over_life: Vec::new(),
            sprite: None,
            along_velocity: false,
            lit: false,
            additive: false,
            depth_fade: 0.,
            active: true,
            cosmetic: false,
        }
    }
}

/// A particle sprite, white where the particle's colour shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Sprite {
    /// A soft white disc.
    Soft,
    /// A leaf tumbling over its flipbook.
    Leaf,
    /// A butterfly beating its wings.
    Butterfly,
    /// A churning ball of fire, in its own colours.
    Fireball,
    /// A standing flame licking upward, in its own colours; it burns on its frame's bottom edge.
    Flames,
    /// A fiery burst that rolls out into smoke, in its own colours.
    Explosion,
    /// A ragged wisp of smoke or fog.
    Wisp,
    /// Four crackles of lightning.
    Arcs,
    /// A four-pointed glint.
    Star,
    /// An ice splinter, long the way it flies.
    Shard,
    /// A splinter of bone, long the way it flies.
    Bone,
    /// The weather kit's (#1306): a falling drop, long the way it flies.
    Drop,
    /// A drop that hits the ground.
    Splash,
    /// A clump of snow that turns.
    Flake,
    /// A ragged wisp of mist or dust that changes slowly.
    Mist,
    /// A leaf the wind carries.
    BlownLeaf,
    /// Three strokes of lightning, flickering.
    Bolt1,
    Bolt2,
    Bolt3,
}

/// A square sRGB RGBA8 sprite, `size` pixels a side.
#[derive(Clone, Debug, PartialEq)]
pub struct SpriteImage {
    pub size: u32,
    pub rgba: Vec<u8>,
}

impl Sprite {
    pub const ALL: [Self; 19] = [
        Self::Soft,
        Self::Leaf,
        Self::Butterfly,
        Self::Fireball,
        Self::Flames,
        Self::Explosion,
        Self::Wisp,
        Self::Arcs,
        Self::Star,
        Self::Shard,
        Self::Bone,
        Self::Drop,
        Self::Splash,
        Self::Flake,
        Self::Mist,
        Self::BlownLeaf,
        Self::Bolt1,
        Self::Bolt2,
        Self::Bolt3,
    ];

    /// The weather kit's sprite `name` ([`crate::weather::Kit`]).
    #[must_use]
    pub fn weather(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|sprite| sprite.weather_file() == Some(name))
    }

    /// The name of its picture in the weather kit; `None` for a sprite of this game's own.
    #[must_use]
    pub const fn weather_file(self) -> Option<&'static str> {
        match self {
            Self::Drop => Some("drop"),
            Self::Splash => Some("splash"),
            Self::Flake => Some("flake"),
            Self::Mist => Some("wisp"),
            Self::BlownLeaf => Some("leaf"),
            Self::Bolt1 => Some("bolt-1"),
            Self::Bolt2 => Some("bolt-2"),
            Self::Bolt3 => Some("bolt-3"),
            _ => None,
        }
    }

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Soft => "soft",
            Self::Leaf => "leaf",
            Self::Butterfly => "butterfly",
            Self::Fireball => "fireball",
            Self::Flames => "flames",
            Self::Explosion => "explosion",
            Self::Wisp => "wisp",
            Self::Arcs => "arcs",
            Self::Star => "star",
            Self::Shard => "shard",
            Self::Bone => "bone",
            Self::Drop => "drop",
            Self::Splash => "splash",
            Self::Flake => "flake",
            Self::Mist => "mist",
            Self::BlownLeaf => "blown-leaf",
            Self::Bolt1 => "bolt-1",
            Self::Bolt2 => "bolt-2",
            Self::Bolt3 => "bolt-3",
        }
    }

    /// Its flipbook's columns and rows, played once over a particle's life; `None` for a still
    /// picture.
    #[must_use]
    pub const fn flipbook(self) -> Option<[u32; 2]> {
        match self {
            Self::Soft | Self::Star | Self::Shard | Self::Bone | Self::Drop => None,
            Self::Leaf | Self::Butterfly | Self::Flake | Self::Mist | Self::BlownLeaf => {
                Some([8, 8])
            }
            Self::Fireball | Self::Wisp | Self::Splash => Some([4, 4]),
            Self::Bolt1 | Self::Bolt2 | Self::Bolt3 => Some([4, 1]),
            Self::Flames => Some([8, 4]),
            Self::Explosion => Some([5, 5]),
            Self::Arcs => Some([2, 2]),
        }
    }

    /// The picture under `web/public` it is read from: a committed one
    /// (`kits/recipes/spell-sprites.py` packs them) or the fetched weather kit's; `None` for one [`crate::ambient_life::sprite`] draws.
    #[must_use]
    pub const fn file(self) -> Option<&'static str> {
        match self {
            Self::Soft | Self::Leaf | Self::Butterfly => None,
            Self::Fireball => Some("effects/spells/fireball.png"),
            Self::Flames => Some("effects/spells/flames.png"),
            Self::Explosion => Some("effects/spells/explosion.png"),
            Self::Wisp => Some("effects/spells/wisp.png"),
            Self::Arcs => Some("effects/spells/arcs.png"),
            Self::Star => Some("effects/spells/star.png"),
            Self::Shard => Some("effects/spells/shard.png"),
            Self::Bone => Some("effects/spells/bone.png"),
            Self::Drop => Some("effects/weather/drop.png"),
            Self::Splash => Some("effects/weather/splash.png"),
            Self::Flake => Some("effects/weather/flake.png"),
            Self::Mist => Some("effects/weather/wisp.png"),
            Self::BlownLeaf => Some("effects/weather/leaf.png"),
            Self::Bolt1 => Some("effects/weather/bolt-1.png"),
            Self::Bolt2 => Some("effects/weather/bolt-2.png"),
            Self::Bolt3 => Some("effects/weather/bolt-3.png"),
        }
    }
}

/// `rgb` at each key's alpha.
pub(crate) fn fade(rgb: [f32; 3], keys: &[(f32, f32)]) -> Vec<(f32, [f32; 4])> {
    keys.iter()
        .map(|&(t, a)| (t, [rgb[0], rgb[1], rgb[2], a]))
        .collect()
}

/// A campfire's emitters at its embers: licking flames, sparks and smoke that drifts off with
/// the breeze. `seed` keeps two fires apart.
#[must_use]
pub fn campfire(seed: u32) -> [Emitter; 3] {
    let ball = |y: f32, radius: f32| Origin::Sphere {
        centre: [0., y, 0.],
        radius,
        surface: false,
    };
    [
        Emitter {
            capacity: 48,
            rate: 45.,
            seed,
            origin: ball(0.08, 0.16),
            motion: Motion::Between([[-0.1, 0.5, -0.1], [0.1, 1.1, 0.1]]),
            lifetime: [0.4, 0.7],
            accel: [0., 0.6, 0.],
            size_over_life: vec![(0., [0.36; 2]), (1., [0.08; 2])],
            color_over_life: vec![
                (0., [6., 2.6, 0.7, 0.85]),
                (0.45, [3.2, 0.9, 0.15, 0.65]),
                (1., [0.6, 0.08, 0., 0.]),
            ],
            sprite: Some(Sprite::Soft),
            additive: true,
            depth_fade: 0.3,
            ..Emitter::default()
        },
        Emitter {
            capacity: 48,
            rate: 14.,
            seed: seed ^ 0x51,
            origin: ball(0.2, 0.15),
            motion: Motion::Between([[-0.5, 1., -0.5], [0.6, 2.6, 0.5]]),
            lifetime: [0.9, 2.],
            accel: [0.2, -0.6, 0.],
            size_over_life: vec![(0., [0.05, 0.012]), (1., [0.025, 0.008])],
            color_over_life: vec![(0., [9., 3.5, 0.6, 1.]), (1., [2., 0.25, 0., 0.])],
            along_velocity: true,
            additive: true,
            ..Emitter::default()
        },
        Emitter {
            capacity: 128,
            rate: 16.,
            seed: seed ^ 0xA7,
            origin: ball(0.9, 0.2),
            motion: Motion::Between([[-0.1, 0.5, -0.1], [0.1, 0.9, 0.1]]),
            lifetime: [4., 6.],
            accel: [0.12, 0.05, 0.03],
            size_over_life: vec![(0., [0.35; 2]), (1., [1.8; 2])],
            color_over_life: vec![
                (0., [0.35, 0.34, 0.33, 0.]),
                (0.08, [0.48, 0.47, 0.46, 0.26]),
                (0.6, [0.58, 0.59, 0.59, 0.14]),
                (1., [0.64, 0.65, 0.65, 0.]),
            ],
            sprite: Some(Sprite::Soft),
            lit: true,
            depth_fade: 0.8,
            ..Emitter::default()
        },
    ]
}

/// The most emitters a renderer runs for campfires: those nearest the camera.
pub const MAX_CAMPFIRES: usize = 6;
/// Campfires farther from the camera than this run none on the WebGL 2 page, whose particles
/// the CPU moves.
pub const CAMPFIRE_METRES: f32 = 70.;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_packed_sprite_fills_its_flipbook() {
        for sprite in Sprite::ALL {
            // The weather kit's are fetched; the client's own test loads them.
            let Some(file) = sprite.file().filter(|_| sprite.weather_file().is_none()) else {
                continue;
            };
            let path = format!("{}/../../web/public/{file}", env!("CARGO_MANIFEST_DIR"));
            let bytes = std::fs::read(&path).unwrap_or_else(|error| panic!("{path}: {error}"));
            assert!(bytes.starts_with(b"\x89PNG"), "{file}");
            let side = |at: usize| u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap());
            let (width, height) = (side(16), side(20));
            assert_eq!(width, height, "{file}");
            let [columns, rows] = sprite.flipbook().unwrap_or([1, 1]);
            assert!(width % columns == 0 && height % rows == 0, "{file}");
        }
    }
}
