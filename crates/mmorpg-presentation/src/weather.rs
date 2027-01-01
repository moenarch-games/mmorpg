//! Weather over a zone (#1306): rain, storm, fog, wind with leaves, and the rest of the weather
//! kit (kit-effects' `weather-effects`). Presentation only, and no system of its own: what falls
//! is a pure function of the zone's clock and the zone's authored timetable
//! (`content/<zone>/weather.json`), so every client shows the same weather and nothing of it
//! reaches the zone (Atlas 6.3.i769).
//!
//! [`Weather`] is one moment's weather. It reshapes the frame's shared light, distance fog, wind
//! and grade after the zone's look, and says how far clouds close the sky ([`Weather::clouds`],
//! [`Weather::dome`]). [`Kit`] holds the kit's emitters and [`Fall`] runs them round the camera:
//! it gives its [`Order`]s to render-engine's GPU particles (native and WebGPU) or three-lighting's
//! CPU port of them (WebGL 2).

use crate::foliage::WindState;
use crate::grading::Grade;
use crate::lighting::{Fog, SceneLight, smoothstep};
use crate::particles::{Emitter, Motion, Origin, Sprite};
use mmorpg_core::{DAY_TICKS, HOUR_TICKS, ZONE_START_TIME};
use mmorpg_greyhaven::terrain_zone::TerrainZone;
use std::sync::LazyLock;

/// The weathers of the kit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    LightRain,
    HeavyRain,
    Storm,
    LightSnow,
    HeavySnow,
    Hail,
    Fog,
    Dust,
    Leaves,
}

impl Kind {
    pub const ALL: [Self; 9] = [
        Self::LightRain,
        Self::HeavyRain,
        Self::Storm,
        Self::LightSnow,
        Self::HeavySnow,
        Self::Hail,
        Self::Fog,
        Self::Dust,
        Self::Leaves,
    ];

    /// Its key in the kit and in a zone's `weather.json`.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::LightRain => "rain.light",
            Self::HeavyRain => "rain.heavy",
            Self::Storm => "storm",
            Self::LightSnow => "snow.light",
            Self::HeavySnow => "snow.heavy",
            Self::Hail => "hail",
            Self::Fog => "fog",
            Self::Dust => "dust",
            Self::Leaves => "leaves",
        }
    }

    #[must_use]
    pub fn named(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.key() == key)
    }
}

/// What one weather at full strength does to a zone's sky.
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Sky {
    /// How far one sees, metres; none leaves the zone's own.
    visibility: Option<f32>,
    /// How much of the sky the clouds cover.
    overcast: f32,
    /// How many stops darker the day gets.
    gloom: f32,
    /// What the wind gains (1: a fresh breeze).
    wind: f32,
}

/// A zone's weather: its timetable and its skies.
#[derive(Debug)]
pub struct Climate {
    fade: f32,
    skies: [Sky; Kind::ALL.len()],
    /// Per day of the cycle its spells: the weather, from and to which hour.
    days: Vec<Vec<(Kind, [f32; 2])>>,
}

static GREYHAVEN: LazyLock<Climate> = LazyLock::new(|| {
    Climate::from_json(include_str!("../../../content/greyhaven/weather.json"))
        .expect("content/greyhaven/weather.json is valid")
});

impl Climate {
    /// The weather of terrain zone `zone`; `None` where it is always clear.
    #[must_use]
    pub fn of_terrain_zone(zone: Option<TerrainZone>) -> Option<&'static Self> {
        match zone {
            Some(TerrainZone::Greyhaven) => Some(&GREYHAVEN),
            Some(TerrainZone::Isendale) | None => None,
        }
    }

    /// The weather of logical zone `zone` ([`Self::of_terrain_zone`]).
    #[must_use]
    pub fn of_zone(zone: mmorpg_core::ZoneId) -> Option<&'static Self> {
        Self::of_terrain_zone(
            TerrainZone::ALL
                .into_iter()
                .find(|terrain| terrain.id() == zone),
        )
    }

    /// A zone's `weather.json`.
    ///
    /// # Errors
    ///
    /// For malformed JSON, an unknown weather, a spell without a sky or one that does not last
    /// as long as it takes to come and go.
    pub fn from_json(json: &str) -> Result<Self, String> {
        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct File {
            #[allow(dead_code)]
            note: Option<String>,
            fade: f32,
            skies: std::collections::BTreeMap<String, Sky>,
            days: Vec<Vec<Spell>>,
        }
        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Spell {
            weather: String,
            from: f32,
            to: f32,
        }
        let file: File = serde_json::from_str(json).map_err(|error| format!("weather: {error}"))?;
        let kind = |key: &str| Kind::named(key).ok_or_else(|| format!("no weather {key:?}"));
        if file.fade.is_nan() || file.fade <= 0. || file.days.is_empty() {
            return Err("weather: a fade and at least one day are needed".into());
        }
        let mut skies = [Sky::default(); Kind::ALL.len()];
        for (key, sky) in &file.skies {
            if sky.visibility.is_some_and(|metres| metres < 60.) {
                return Err(format!("weather {key:?} hides what one fights"));
            }
            skies[kind(key)? as usize] = *sky;
        }
        let mut days = Vec::new();
        for day in &file.days {
            let mut spells = Vec::new();
            for spell in day {
                if !file.skies.contains_key(&spell.weather) {
                    return Err(format!("weather {:?} has no sky", spell.weather));
                }
                // One day carries over into the next, no further.
                if !(spell.from >= 0. && spell.from < 24. && spell.to <= 48.)
                    || spell.to - spell.from < 2. * file.fade
                {
                    return Err(format!(
                        "weather {:?} lasts from {} to {}",
                        spell.weather, spell.from, spell.to
                    ));
                }
                spells.push((kind(&spell.weather)?, [spell.from, spell.to]));
            }
            days.push(spells);
        }
        Ok(Self {
            fade: file.fade,
            skies,
            days,
        })
    }

    /// The weather at zone `tick`; with reduced motion that of the hour's start, as the sky
    /// ([`crate::clock::sky_hour`]).
    #[must_use]
    pub fn at(&self, tick: u64, animate: bool) -> Weather {
        let tick = if animate {
            tick
        } else {
            tick - tick % u64::from(HOUR_TICKS)
        };
        let time = tick + u64::from(ZONE_START_TIME);
        let day = time / u64::from(DAY_TICKS);
        let hour = (time % u64::from(DAY_TICKS)) as f32 / HOUR_TICKS as f32;
        let mut amounts = [0_f32; Kind::ALL.len()];
        for (day, hour) in [(Some(day), hour), (day.checked_sub(1), hour + 24.)] {
            let Some(day) = day else { continue };
            let spells = &self.days[(day % self.days.len() as u64) as usize];
            for &(kind, [from, to]) in spells {
                let amount = smoothstep(from, from + self.fade, hour)
                    * (1. - smoothstep(to - self.fade, to, hour));
                let slot = &mut amounts[kind as usize];
                *slot = slot.max(amount);
            }
        }
        self.weather(amounts)
    }

    /// `kind` alone at `amount`, for review.
    #[must_use]
    pub fn only(&self, kind: Kind, amount: f32) -> Weather {
        let mut amounts = [0.; Kind::ALL.len()];
        amounts[kind as usize] = amount.clamp(0., 1.);
        self.weather(amounts)
    }

    /// The weather of a review's `name`: a kind's [`Kind::key`] at full strength, or `clear`;
    /// `None` for another name.
    #[must_use]
    pub fn named(&self, name: &str) -> Option<Weather> {
        if name == "clear" {
            return Some(Weather::CLEAR);
        }
        Kind::named(name).map(|kind| self.only(kind, 1.))
    }

    /// The weather [`Weather::packed`] wrote; clear for no numbers.
    #[must_use]
    pub fn unpacked(&self, packed: &[f32]) -> Weather {
        let Some((amounts, &[flash])) = packed.split_first_chunk::<{ Kind::ALL.len() }>() else {
            return Weather::CLEAR;
        };
        Weather {
            flash,
            ..self.weather(*amounts)
        }
    }

    fn weather(&self, amounts: [f32; Kind::ALL.len()]) -> Weather {
        let mut weather = Weather {
            amounts,
            ..Weather::CLEAR
        };
        let mut open = 1.;
        for (sky, amount) in self.skies.iter().zip(amounts) {
            open *= 1. - amount * sky.overcast;
            weather.gloom = weather.gloom.max(amount * sky.gloom);
            weather.wind += amount * sky.wind;
            if let Some(metres) = sky.visibility {
                // Per metre the air thins what one sees by what each weather adds.
                weather.haze += amount / metres;
            }
        }
        weather.overcast = 1. - open;
        weather
    }
}

/// One moment's weather.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Weather {
    /// How much of each [`Kind`] there is, 0 to 1, in [`Kind::ALL`]'s order.
    pub amounts: [f32; Kind::ALL.len()],
    /// How much of the sky the clouds cover.
    pub overcast: f32,
    gloom: f32,
    wind: f32,
    /// What the weather adds to the air's `1 / visibility`, per metre.
    haze: f32,
    /// How bright lightning is right now ([`Strike::light`]).
    pub flash: f32,
}

/// The share of the sun's direct light that closed clouds take.
const SHADE: f32 = 0.94;
/// How many stops the eye opens under closed clouds by day, against the lost sun.
const ADAPTATION: f32 = 1.1;
/// How bright the blue sky still is by day behind closed clouds.
const BEHIND_CLOUDS: f32 = 0.08;
/// How much of the moon closed clouds take: nights stay playable.
const MOON_SHADE: f32 = 0.35;

impl Weather {
    pub const CLEAR: Self = Self {
        amounts: [0.; Kind::ALL.len()],
        overcast: 0.,
        gloom: 0.,
        wind: 0.,
        haze: 0.,
        flash: 0.,
    };

    #[must_use]
    pub fn is_clear(&self) -> bool {
        self.amounts.iter().all(|&amount| amount <= 0.)
    }

    /// The moment as numbers a page keeps for [`Climate::unpacked`]: the amounts, then the flash;
    /// none when it is clear.
    #[must_use]
    pub fn packed(&self) -> Vec<f32> {
        if self.is_clear() {
            return Vec::new();
        }
        self.amounts.into_iter().chain([self.flash]).collect()
    }

    /// Adds the lightning at `seconds` on the presentation clock; none with reduced motion.
    #[must_use]
    pub fn lit_at(mut self, seconds: f64, animate: bool) -> Self {
        self.flash = Strike::at(seconds, &self)
            .filter(|_| animate)
            .map_or(0., |strike| strike.light());
        self
    }

    /// The distance fog in this weather: nearer, greyer and, when it is gloomy, darker.
    pub fn fog(&self, fog: &mut Fog) {
        fog.visibility /= 1. + fog.visibility * self.haze;
        let [r, g, b] = fog.color;
        let grey = 0.2126 * r + 0.7152 * g + 0.0722 * b;
        // Clouds keep a little of the cold in it.
        let cloud = [grey * 0.96, grey, grey * 1.05];
        let dark = 1. - 0.3 * self.gloom;
        fog.color = std::array::from_fn(|i| {
            let grey = fog.color[i] + (cloud[i] - fog.color[i]) * 0.7 * self.overcast;
            (grey * dark + 0.3 * self.flash).min(1.)
        });
    }

    /// The scene's light in this weather for a viewer `interior` (0 outdoors, 1 in a cave):
    /// the sun's own light is the cloud shadows' ([`Self::clouds`]).
    pub fn light(&self, light: &mut SceneLight, interior: f32) {
        let outdoors = 1. - interior.clamp(0., 1.);
        let day = (light.elevation / 10.).clamp(0., 1.);
        light.ev100 += (self.gloom - ADAPTATION * self.overcast) * day * outdoors;
        light.sun_glow[3] *= 1. - self.overcast;
        // In steps: the sky's environment light is filtered again whenever the moon changes.
        let covered = (self.overcast * 16.).round() / 16.;
        light.moon_lux *= 1. - MOON_SHADE * covered;
        // The atmosphere's blue sky darkens behind the clouds, or it would outline every far roof:
        // the sky pass draws whole pixels, the dome only the part of one that is sky. The light it
        // casts stays.
        let dim = BEHIND_CLOUDS.powf((self.overcast * day * 16.).round() / 16.);
        light.sun_lux *= dim;
        light.environment_intensity /= dim;
        // Lightning lights everything alike, as bright at noon as at night to the eye.
        light.bounce_nits += self.flash * outdoors * 1.2 * light.ev100.exp2();
        // Without the atmosphere there are no cloud shadows: the analytic sunlight takes them.
        for channel in &mut light.sunlight {
            *channel *= 1. - SHADE * self.overcast;
        }
    }

    /// The foliage's wind in this weather.
    #[must_use]
    pub fn wind(&self, wind: WindState) -> WindState {
        WindState {
            strength: (wind.strength + self.wind).max(0.1),
            gust_strength: (wind.gust_strength + 0.5 * self.wind).max(0.1),
            ..wind
        }
    }

    /// The grade in this weather: closed clouds take some of the colour.
    pub fn grade(&self, grade: &mut Grade) {
        grade.post_saturation *= 1. - 0.12 * self.overcast;
    }

    /// The clouds' shadows over the land, blown by `wind`; `None` under a clear sky.
    #[must_use]
    pub fn clouds(&self, wind: &WindState) -> Option<Clouds> {
        (self.overcast > 0.).then(|| Clouds {
            coverage: self.overcast,
            shade: SHADE,
            velocity: wind.direction.map(|axis| axis * 8.),
        })
    }

    /// The closed sky's colour (sRGB) overhead and at the horizon, and how much of it covers the
    /// blue one, in the distance `fog`'s colour ([`Self::fog`]); `None` under a clear sky.
    #[must_use]
    pub fn dome(&self, fog: &Fog) -> Option<Dome> {
        (self.overcast > 0.).then(|| Dome {
            zenith: fog
                .color
                .map(|channel| channel * (1. - 0.12 * self.overcast)),
            horizon: fog.color,
            cover: smoothstep(0., 0.9, self.overcast),
        })
    }
}

/// render-engine's cloud shadows: how much of the sky they cover, how much of the sun they take
/// and where they drift (m/s, x and z).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Clouds {
    pub coverage: f32,
    pub shade: f32,
    pub velocity: [f32; 2],
}

/// The closed sky as a dome round the camera ([`dome_mesh`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dome {
    pub zenith: [f32; 3],
    pub horizon: [f32; 3],
    pub cover: f32,
}

/// The dome's radius, metres: beyond everything a client draws.
pub const DOME_METRES: f32 = 6000.;
const DOME_SEGMENTS: u32 = 24;
const DOME_RINGS: u32 = 6;

/// The unit dome's directions, from below the horizon to overhead, and its triangles, seen from
/// inside. [`Dome::colour`] colours a direction.
#[must_use]
pub fn dome_mesh() -> (Vec<[f32; 3]>, Vec<u32>) {
    let mut directions = Vec::new();
    for ring in 0..=DOME_RINGS {
        // From 20 degrees below the horizon: a valley's end is lower than the camera.
        let height = -20. + 110. * ring as f32 / DOME_RINGS as f32;
        let (up, out) = height.to_radians().sin_cos();
        for segment in 0..DOME_SEGMENTS {
            let turn = segment as f32 / DOME_SEGMENTS as f32 * std::f32::consts::TAU;
            directions.push([out * turn.cos(), up, out * turn.sin()]);
        }
    }
    let mut triangles = Vec::new();
    for ring in 0..DOME_RINGS {
        for segment in 0..DOME_SEGMENTS {
            let next = (segment + 1) % DOME_SEGMENTS;
            let [a, b] = [segment, next].map(|at| ring * DOME_SEGMENTS + at);
            let [c, d] = [a, b].map(|at| at + DOME_SEGMENTS);
            triangles.extend([a, b, c, b, d, c]);
        }
    }
    (directions, triangles)
}

impl Dome {
    /// The sRGB colour and cover towards `direction`.
    #[must_use]
    pub fn colour(&self, direction: [f32; 3]) -> [f32; 4] {
        let high = direction[1].clamp(0., 1.);
        let mix = |i: usize| self.horizon[i] + (self.zenith[i] - self.horizon[i]) * high;
        [mix(0), mix(1), mix(2), self.cover]
    }
}

/// One stroke of lightning.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Strike {
    /// Which stroke since the presentation clock began.
    pub index: u64,
    /// Seconds since it struck.
    pub age: f32,
    /// Where it struck from the viewer: a unit direction on the ground (x, z) and metres.
    pub towards: [f32; 2],
    pub metres: f32,
    /// Which of the kit's bolts.
    pub bolt: usize,
}

/// One stroke in each of these many seconds, somewhere in its first half: never two in a row
/// closer than half of it.
const STRIKE_SECONDS: f64 = 16.;
/// How long a stroke lights the land.
const FLASH_SECONDS: f32 = 0.45;
/// The kit's flash: `(seconds, light)`. It flares up twice, no more (photosensitive epilepsy).
const FLASH: [(f32, f32); 6] = [
    (0., 0.),
    (0.02, 0.45),
    (0.12, 0.15),
    (0.2, 0.15),
    (0.23, 0.35),
    (FLASH_SECONDS, 0.),
];

impl Strike {
    /// The stroke whose light still shows at `seconds` in a storm at its height.
    #[must_use]
    pub fn at(seconds: f64, weather: &Weather) -> Option<Self> {
        if weather.amounts[Kind::Storm as usize] < 0.6 || !seconds.is_finite() || seconds < 0. {
            return None;
        }
        let index = (seconds / STRIKE_SECONDS) as u64;
        let struck = f64::from(random(index, 0)) * STRIKE_SECONDS * 0.5;
        let age = (seconds - index as f64 * STRIKE_SECONDS - struck) as f32;
        let turn = random(index, 1) * std::f32::consts::TAU;
        (0. ..FLASH_SECONDS).contains(&age).then(|| Self {
            index,
            age,
            towards: [turn.cos(), turn.sin()],
            metres: 250. + 500. * random(index, 2),
            bolt: (random(index, 3) * 3.) as usize % 3,
        })
    }

    /// How bright it lights the land, in the exposed picture's units.
    #[must_use]
    pub fn light(&self) -> f32 {
        FLASH
            .windows(2)
            .find(|pair| self.age <= pair[1].0)
            .map_or(0., |pair| {
                let [(t0, a), (t1, b)] = [pair[0], pair[1]];
                a + (b - a) * ((self.age - t0) / (t1 - t0)).clamp(0., 1.)
            })
    }
}

/// An even number in 0..1 for `index` and `salt` (`splitmix64`).
fn random(index: u64, salt: u64) -> f32 {
    let mut z = index
        .wrapping_mul(8)
        .wrapping_add(salt)
        .wrapping_add(1)
        .wrapping_mul(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    ((z ^ (z >> 31)) >> 40) as f32 / (1_u64 << 24) as f32
}

/// Where a kit's layer belongs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
enum Anchor {
    /// On the ground below what the camera looks at.
    View,
    /// The same place, on the ground itself, whatever its slope.
    Ground,
    /// Where lightning strikes.
    Strike,
}

/// The kit's file beside its sprites.
pub const DESCRIPTOR: &str = "weather-effects.descriptor.json";

/// One emitter of one weather.
#[derive(Clone, Debug, PartialEq)]
struct Layer {
    kind: Kind,
    anchor: Anchor,
    emitter: Emitter,
    /// A ground layer's spawns per second and how far (m) from the middle they reach: its
    /// `emitter` waits for bursts, each a [`PATCH_METRES`] patch laid on the land.
    ground: Option<(f32, f32)>,
}

/// The weather kit's emitters.
#[derive(Clone, Debug, PartialEq)]
pub struct Kit {
    layers: Vec<Layer>,
}

/// Half the side of a patch of splashes, metres ...
const PATCH_METRES: f32 = 1.5;
/// ... and how many of them a frame lays.
const PATCHES: usize = 6;

impl Kit {
    /// The kit's [`DESCRIPTOR`].
    ///
    /// # Errors
    ///
    /// For a kit whose schema, sprites or emitters this game does not know.
    pub fn from_json(json: &str) -> Result<Self, String> {
        let file: file::Descriptor =
            serde_json::from_str(json).map_err(|error| format!("weather kit: {error}"))?;
        if file.schema != "weather-effects-descriptor-v1" {
            return Err(format!("weather kit: unknown schema {:?}", file.schema));
        }
        let mut layers = Vec::new();
        for weather in file.weathers {
            let kind = Kind::named(&weather.key)
                .ok_or_else(|| format!("weather kit: no weather {:?}", weather.key))?;
            for layer in weather.layers {
                let mut emitter = layer.emitter.shared().map_err(|error| {
                    format!("weather kit: {} {}: {error}", weather.key, layer.name)
                })?;
                let mut ground = None;
                if layer.anchor == Anchor::Ground
                    && let Origin::Box([min, max]) = &mut emitter.origin
                {
                    ground = Some((emitter.rate, max[0]));
                    for axis in [0, 2] {
                        min[axis] = -PATCH_METRES;
                        max[axis] = PATCH_METRES;
                    }
                    emitter.rate = 0.;
                    emitter.active = false;
                }
                layers.push(Layer {
                    kind,
                    anchor: layer.anchor,
                    emitter,
                    ground,
                });
            }
        }
        Ok(Self { layers })
    }
}

/// The kit's descriptor as it is written.
mod file {
    use super::{Anchor, Emitter, Motion, Origin, Sprite};
    use serde::Deserialize;

    #[derive(Deserialize)]
    pub struct Descriptor {
        pub schema: String,
        pub weathers: Vec<Weather>,
    }
    #[derive(Deserialize)]
    pub struct Weather {
        pub key: String,
        pub layers: Vec<Layer>,
    }
    #[derive(Deserialize)]
    pub struct Layer {
        pub name: String,
        pub anchor: Anchor,
        pub emitter: Described,
    }
    /// The part of three-lighting's `EmitterDescription` that the shared [`Emitter`] has.
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct Described {
        capacity: u32,
        spawner: Spawner,
        seed: u32,
        init: Vec<Init>,
        accel: [f32; 3],
        size_over_life: Vec<(f32, [f32; 2])>,
        color_over_life: Colours,
        orient: String,
        texture: Texture,
        depth_fade: f32,
        lighting: Option<serde_json::Value>,
        blend: String,
        active: bool,
        cosmetic: bool,
    }
    #[derive(Deserialize)]
    struct Spawner {
        count: f32,
        period: f32,
    }
    #[derive(Deserialize)]
    struct Colours {
        gradient: Vec<(f32, [f32; 4])>,
    }
    #[derive(Deserialize)]
    struct Texture {
        sprite: String,
        flipbook: Option<Flipbook>,
    }
    #[derive(Deserialize)]
    struct Flipbook {
        grid: [u32; 2],
    }
    #[derive(Deserialize)]
    struct Between<T> {
        min: T,
        max: T,
    }
    #[derive(Deserialize)]
    #[serde(tag = "kind", content = "value", rename_all = "camelCase")]
    enum Init {
        Position(Between<[f32; 3]>),
        Velocity(Between<[f32; 3]>),
        Lifetime(Between<f32>),
        Age(Between<f32>),
        Color(Between<[f32; 4]>),
    }

    impl Described {
        pub fn shared(self) -> Result<Emitter, String> {
            let sprite = Sprite::weather(&self.texture.sprite)
                .ok_or_else(|| format!("no sprite {:?}", self.texture.sprite))?;
            if self.texture.flipbook.map(|book| book.grid) != sprite.flipbook() {
                return Err(format!("another flipbook for {:?}", self.texture.sprite));
            }
            let mut emitter = Emitter {
                capacity: self.capacity,
                rate: self.spawner.count / self.spawner.period,
                seed: self.seed,
                accel: self.accel,
                size_over_life: self.size_over_life,
                color_over_life: self.color_over_life.gradient,
                sprite: Some(sprite),
                along_velocity: self.orient == "alongVelocity",
                lit: self.lighting.is_some(),
                additive: self.blend == "add",
                depth_fade: self.depth_fade,
                active: self.active,
                cosmetic: self.cosmetic,
                ..Emitter::default()
            };
            for init in self.init {
                match init {
                    Init::Position(v) => emitter.origin = Origin::Box([v.min, v.max]),
                    Init::Velocity(v) => emitter.motion = Motion::Between([v.min, v.max]),
                    Init::Lifetime(v) => emitter.lifetime = [v.min, v.max],
                    Init::Age(v) => emitter.age = [v.min, v.max],
                    Init::Color(v) => emitter.color = [v.min, v.max],
                }
            }
            Ok(emitter)
        }
    }
}

/// What a renderer does with one of the kit's emitters, named by its number.
#[derive(Clone, Debug, PartialEq)]
pub enum Order {
    /// Adds it, or replaces its description and leaves what already falls.
    Set { layer: usize, emitter: Emitter },
    /// Where it spawns from now on: a column-major `world_from_emitter`.
    Place { layer: usize, model: [f32; 16] },
    /// Spawns `count` on the next step at `model`.
    Burst {
        layer: usize,
        count: u32,
        model: [f32; 16],
    },
    /// Its last particle is gone.
    Remove { layer: usize },
}

/// Where the weather falls this frame.
pub struct Scene<'a> {
    pub eye: [f32; 3],
    pub target: [f32; 3],
    /// The viewer stands in a cave or a building (0 to 1): nothing falls there, for a particle
    /// knows no roof.
    pub interior: f32,
    pub wind: WindState,
    /// The presentation clock, seconds.
    pub seconds: f64,
    /// The land's height (m) at x, z.
    pub ground: &'a dyn Fn(f32, f32) -> f32,
}

/// The running emitters of the weather round one camera.
#[derive(Clone, Debug, Default)]
pub struct Fall {
    running: Vec<Run>,
    last: Option<f64>,
    struck: Option<u64>,
    /// Counts the patches laid, for their places.
    patch: u64,
}

#[derive(Clone, Copy, Debug, Default)]
struct Run {
    /// Its strength in [`LEVELS`]ths; `None` without an emitter.
    level: Option<u32>,
    /// Seconds since it last spawned.
    idle: f32,
    /// Splashes owed.
    carry: f32,
}

/// Steps an emitter's rate changes in while a weather comes and goes.
const LEVELS: u32 = 8;

impl Fall {
    /// Whether nothing falls and nothing is left of it.
    #[must_use]
    pub fn is_idle(&self) -> bool {
        self.running.iter().all(|run| run.level.is_none())
    }

    /// Forgets every emitter: the renderer dropped them itself.
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// One frame of `weather`: what each emitter of `kit` does.
    pub fn frame(&mut self, kit: &Kit, weather: &Weather, scene: &Scene<'_>) -> Vec<Order> {
        let mut orders = Vec::new();
        if weather.is_clear() && self.is_idle() {
            self.last = None;
            return orders;
        }
        self.running.resize(kit.layers.len(), Run::default());
        let dt = self
            .last
            .map_or(0., |last| (scene.seconds - last).clamp(0., 0.05)) as f32;
        self.last = Some(scene.seconds);
        // Between the camera and what it looks at, so what falls is round both.
        let middle: [f32; 2] =
            [0, 2].map(|axis| scene.target[axis] + (scene.eye[axis] - scene.target[axis]) * 0.4);
        let floor = (scene.ground)(middle[0], middle[1]);
        let [wx, wz] = scene.wind.direction;
        // The kit's wind blows along +X.
        let blown = |[x, z]: [f32; 2], floor: f32| {
            [
                wx, 0., wz, 0., 0., 1., 0., 0., -wz, 0., wx, 0., x, floor, z, 1.,
            ]
        };
        let open = scene.interior < 0.5;
        let strike = Strike::at(scene.seconds, weather).filter(|_| open);
        for (index, layer) in kit.layers.iter().enumerate() {
            let run = &mut self.running[index];
            let amount = if open {
                weather.amounts[layer.kind as usize]
            } else {
                0.
            };
            let level = (amount * LEVELS as f32).ceil() as u32;
            if level == 0 {
                let Some(before) = run.level else { continue };
                if before > 0 {
                    run.level = Some(0);
                    run.idle = 0.;
                    orders.push(Order::Set {
                        layer: index,
                        emitter: Emitter {
                            active: false,
                            ..layer.emitter.clone()
                        },
                    });
                }
                run.idle += dt;
                if run.idle > layer.emitter.lifetime[1] {
                    *run = Run::default();
                    orders.push(Order::Remove { layer: index });
                }
                continue;
            }
            let share = level as f32 / LEVELS as f32;
            if run.level != Some(level) {
                run.level = Some(level);
                orders.push(Order::Set {
                    layer: index,
                    emitter: Emitter {
                        rate: layer.emitter.rate * share,
                        ..layer.emitter.clone()
                    },
                });
            }
            match layer.anchor {
                Anchor::View => orders.push(Order::Place {
                    layer: index,
                    model: match ahead(&layer.emitter, scene) {
                        Some(place) => {
                            let near = (scene.ground)(scene.eye[0], scene.eye[2]);
                            let far = (scene.ground)(place[0], place[1]);
                            blown(place, (near + far) / 2.)
                        }
                        None => blown(middle, floor),
                    },
                }),
                Anchor::Ground => {
                    let Some((rate, reach)) = layer.ground else {
                        continue;
                    };
                    run.carry += rate * share * dt;
                    let count = (run.carry / PATCHES as f32) as u32;
                    if count == 0 {
                        continue;
                    }
                    run.carry -= (count as usize * PATCHES) as f32;
                    for _ in 0..PATCHES {
                        self.patch += 1;
                        let at = [0, 1].map(|axis| {
                            middle[axis] + (2. * random(self.patch, axis as u64) - 1.) * reach
                        });
                        if let Some(model) = on_ground(at, scene.ground) {
                            orders.push(Order::Burst {
                                layer: index,
                                count,
                                model,
                            });
                        }
                    }
                }
                Anchor::Strike => {
                    let Some(strike) = strike else { continue };
                    // The three bolts are a storm's last layers, in order.
                    let first = kit.layers.iter().position(|l| l.anchor == Anchor::Strike);
                    if Some(index) != first.map(|first| first + strike.bolt)
                        || self.struck == Some(strike.index)
                    {
                        continue;
                    }
                    let [x, z] = [
                        scene.eye[0] + strike.towards[0] * strike.metres,
                        scene.eye[2] + strike.towards[1] * strike.metres,
                    ];
                    let y = (scene.ground)(x, z);
                    orders.push(Order::Burst {
                        layer: index,
                        count: 1,
                        model: [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., x, y, z, 1.],
                    });
                }
            }
        }
        if let Some(strike) = strike {
            self.struck = Some(strike.index);
        }
        orders
    }
}

/// How far from the lens the nearest drop falls, metres: a nearer one is a bar across the fight.
const LENS_METRES: f32 = 1.5;

/// The middle (x, z) of what falls fast, wholly in front of the camera, however the wind blows it;
/// `None` for what lives longer than the camera takes to turn, and for a view straight down.
fn ahead(emitter: &Emitter, scene: &Scene<'_>) -> Option<[f32; 2]> {
    let (Origin::Box([_, half]), Motion::Between([_, fastest])) = (emitter.origin, emitter.motion)
    else {
        return None;
    };
    let life = emitter.lifetime[1];
    let [x, z] = [0, 2].map(|axis| scene.target[axis] - scene.eye[axis]);
    let length = x.hypot(z);
    if life > 1. || length < 0.1 {
        return None;
    }
    let [x, z] = [x / length, z / length];
    let [wx, wz] = scene.wind.direction;
    let (along, across) = (x * wx + z * wz, z * wx - x * wz);
    let reach = half[0] * along.abs() + half[2] * across.abs();
    let towards_lens = (-along * fastest[0]).max(0.) * life;
    let metres = reach + towards_lens + LENS_METRES;
    Some([scene.eye[0] + x * metres, scene.eye[2] + z * metres])
}

/// A patch laid on the land at `at` (x, z), along its slope; `None` on a cliff.
fn on_ground([x, z]: [f32; 2], ground: &dyn Fn(f32, f32) -> f32) -> Option<[f32; 16]> {
    let r = PATCH_METRES;
    let [east, west] = [ground(x + r, z), ground(x - r, z)];
    let [south, north] = [ground(x, z + r), ground(x, z - r)];
    let [dx, dz] = [(east - west) / (2. * r), (south - north) / (2. * r)];
    let slope = dx.hypot(dz);
    if slope.is_nan() || slope >= 1.5 {
        return None;
    }
    // A shear keeps the patch square seen from above and its every point on the slope.
    let y = (east + west + south + north) / 4.;
    Some([1., dx, 0., 0., 0., 1., 0., 0., 0., dz, 1., 0., x, y, z, 1.])
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOUR: u64 = HOUR_TICKS as u64;

    /// The tick of `hour` on day `day` of the zone, which began at eight.
    fn tick(day: u64, hour: u64) -> u64 {
        day * 24 * HOUR + hour * HOUR - u64::from(ZONE_START_TIME)
    }

    fn flat(_: f32, _: f32) -> f32 {
        2.
    }

    fn scene(seconds: f64) -> Scene<'static> {
        Scene {
            eye: [0., 6., 10.],
            target: [0., 3., 0.],
            interior: 0.,
            wind: crate::foliage::wind_at(15.),
            seconds,
            ground: &flat,
        }
    }

    fn kit() -> Kit {
        let emitter = |rate: f32, active: bool, sprite: &str, grid: &str| {
            format!(
                r#"{{"capacity": 64, "spawner": {{"count": {rate}, "period": 1}}, "seed": 1,
                "init": [{{"kind": "position", "value": {{"min": [-10, 0, -10], "max": [10, 8, 10]}}}},
                    {{"kind": "lifetime", "value": {{"min": 0.5, "max": 0.5}}}}],
                "accel": [0, 0, 0], "sizeOverLife": [[0, [1, 1]]],
                "colorOverLife": {{"gradient": [[0, [1, 1, 1, 1]]]}}, "orient": "cameraPlane",
                "texture": {{"sprite": "{sprite}", "flipbook": {grid}}}, "depthFade": 0,
                "lighting": null, "blend": "alpha", "active": {active}, "cosmetic": true}}"#
            )
        };
        let layer = |name: &str, anchor: &str, emitter: String| {
            format!(r#"{{"name": "{name}", "anchor": "{anchor}", "emitter": {emitter}}}"#)
        };
        let bolts = ["bolt-1", "bolt-2", "bolt-3"].map(|bolt| {
            layer(
                bolt,
                "strike",
                emitter(0., false, bolt, r#"{"grid": [4, 1]}"#),
            )
        });
        Kit::from_json(&format!(
            r#"{{"schema": "weather-effects-descriptor-v1", "weathers": [{{"key": "storm", "layers": [{}, {}, {}]}}]}}"#,
            layer("drops", "view", emitter(800., true, "drop", "null")),
            layer("splashes", "ground", emitter(600., true, "splash", r#"{"grid": [4, 4]}"#)),
            bolts.join(", "),
        ))
        .unwrap()
    }

    #[test]
    fn greyhavens_weather_follows_the_zones_clock() {
        let climate = Climate::of_terrain_zone(Some(TerrainZone::Greyhaven)).unwrap();
        // The zone's first morning is clear, its afternoon rainy.
        assert!(climate.at(0, true).is_clear());
        let rain = climate.at(tick(0, 15), true);
        assert_eq!(rain.amounts[Kind::LightRain as usize], 1.);
        // The second night's rain lasts into the third day.
        let later = climate.at(tick(2, 0), true);
        assert!(later.amounts[Kind::LightRain as usize] > 0.9);
        // The timetable repeats.
        assert_eq!(climate.at(tick(6, 15), true), rain);
        // Reduced motion keeps the hour's weather.
        assert_eq!(
            climate.at(tick(0, 15) + HOUR / 2, false),
            climate.at(tick(0, 15), false)
        );
        // It comes and goes without a jump.
        let mut before = climate.at(0, true);
        for step in 1..24 * 6 * 60 {
            let now = climate.at(step * HOUR / 60, true);
            assert!(
                (now.overcast - before.overcast).abs() < 0.08,
                "minute {step}"
            );
            before = now;
        }
        assert!(Climate::of_terrain_zone(None).is_none());

        // A page keeps the moment as numbers.
        let storm = Weather {
            flash: 0.3,
            ..climate.named("storm").unwrap()
        };
        assert_eq!(climate.unpacked(&storm.packed()), storm);
        assert_eq!(climate.unpacked(&[]), climate.named("clear").unwrap());
        assert!(climate.named("drizzle").is_none());
    }

    #[test]
    fn rain_closes_the_sky_and_a_clear_one_changes_nothing() {
        let clear = Fog::at(15., 0.);
        let mut fog = clear.clone();
        Weather::CLEAR.fog(&mut fog);
        assert!((fog.visibility - clear.visibility).abs() < 1.);
        assert_eq!(fog.color, clear.color);
        let wind = crate::foliage::wind_at(15.);
        assert_eq!(Weather::CLEAR.wind(wind), wind);
        assert!(Weather::CLEAR.clouds(&wind).is_none() && Weather::CLEAR.dome(&fog).is_none());
        let light = SceneLight::new(0.7, 0., true, 1., 0.);
        let mut same = light;
        Weather::CLEAR.light(&mut same, 0.);
        assert_eq!(same, light);

        let climate = Climate::of_terrain_zone(Some(TerrainZone::Greyhaven)).unwrap();
        for kind in [Kind::LightRain, Kind::HeavyRain, Kind::Storm, Kind::Fog] {
            let weather = climate.only(kind, 1.);
            let mut fog = clear.clone();
            weather.fog(&mut fog);
            // Nearer, and never so near that a fight is hidden.
            assert!(fog.visibility < 500. && fog.visibility > 60., "{kind:?}");
            assert!(weather.clouds(&wind).unwrap().coverage > 0.8);
        }
        assert!(climate.only(Kind::Storm, 1.).wind(wind).strength > wind.strength + 0.5);
    }

    #[test]
    fn a_storm_flashes_seldom_and_only_in_motion() {
        let climate = Climate::of_terrain_zone(Some(TerrainZone::Greyhaven)).unwrap();
        let storm = climate.only(Kind::Storm, 1.);
        let mut struck: Vec<(u64, f64)> = Vec::new();
        for frame in 0..60 * 600 {
            let seconds = f64::from(frame) / 60.;
            if let Some(strike) = Strike::at(seconds, &storm)
                && struck
                    .last()
                    .is_none_or(|&(index, _)| index != strike.index)
            {
                struck.push((strike.index, seconds));
            }
            assert_eq!(storm.lit_at(seconds, false).flash, 0.);
            assert_eq!(
                climate
                    .only(Kind::HeavyRain, 1.)
                    .lit_at(seconds, true)
                    .flash,
                0.
            );
        }
        assert!(struck.len() > 30, "{}", struck.len());
        assert!(struck.windows(2).all(|pair| pair[1].1 - pair[0].1 > 7.));
    }

    #[test]
    fn what_falls_is_added_once_laid_on_the_land_and_removed_when_it_is_over() {
        let climate = Climate::of_terrain_zone(Some(TerrainZone::Greyhaven)).unwrap();
        let (kit, storm) = (kit(), climate.only(Kind::Storm, 1.));
        let mut fall = Fall::default();
        assert!(fall.frame(&kit, &Weather::CLEAR, &scene(0.)).is_empty());
        let first = fall.frame(&kit, &storm, &scene(0.));
        let set = |orders: &[Order]| {
            orders
                .iter()
                .filter(|order| matches!(order, Order::Set { .. }))
                .count()
        };
        assert_eq!(set(&first), 5);
        let mut splashes = 0;
        let mut bolts = 0;
        for frame in 1..=60 * 16 {
            let orders = fall.frame(&kit, &storm, &scene(f64::from(frame) / 60.));
            assert_eq!(set(&orders), 0);
            for order in orders {
                match order {
                    Order::Burst {
                        layer: 1,
                        count,
                        model,
                    } => {
                        assert!((model[13] - 2.).abs() < 1e-5);
                        splashes += count;
                    }
                    Order::Burst {
                        layer, count: 1, ..
                    } if layer > 1 => bolts += 1,
                    Order::Place { layer: 0, .. } => {}
                    other => panic!("{other:?}"),
                }
            }
        }
        assert!((9_000..=9_600).contains(&splashes), "{splashes}");
        assert_eq!(bolts, 1);
        // Indoors it stops, and the emitters go once the last drop has landed.
        let mut indoors = scene(17.);
        indoors.interior = 1.;
        assert_eq!(set(&fall.frame(&kit, &storm, &indoors)), 5);
        for frame in 0..60 {
            indoors.seconds = 17. + f64::from(frame) / 60.;
            fall.frame(&kit, &storm, &indoors);
        }
        assert!(fall.is_idle());
    }

    #[test]
    fn a_patch_lies_along_the_slope_and_none_on_a_cliff() {
        let slope = |x: f32, z: f32| 0.5 * x - 0.25 * z;
        let model = on_ground([4., 8.], &slope).unwrap();
        // The patch's corner at (1.5, 1.5) from its middle.
        let y = model[13] + 1.5 * model[1] + 1.5 * model[9];
        assert!((y - slope(5.5, 9.5)).abs() < 1e-4);
        assert!(on_ground([0., 0.], &|x, _| 10. * x).is_none());
    }

    #[test]
    fn no_drop_falls_through_the_lens() {
        let rain = Emitter {
            origin: Origin::Box([[-14., 0., -14.], [14., 11., 14.]]),
            motion: Motion::Between([[4., -10., -1.], [6., -8., 1.]]),
            lifetime: [0.6, 0.6],
            ..Emitter::default()
        };
        for turn in 0..16 {
            let (sin, cos) = (turn as f32 * std::f32::consts::TAU / 16.).sin_cos();
            let mut scene = scene(0.);
            scene.target = [scene.eye[0] + cos * 8., 2., scene.eye[2] + sin * 8.];
            let [x, z] = ahead(&rain, &scene).unwrap();
            let [wx, wz] = scene.wind.direction;
            // Every corner, where a drop starts and where the wind has carried it.
            for (u, v, seconds) in [-14., 14.]
                .into_iter()
                .flat_map(|u| [-14., 14.].map(|v| (u, v)))
                .flat_map(|(u, v)| [0., 0.6].map(|seconds| (u, v, seconds)))
            {
                let u: f32 = u + 6. * seconds;
                let corner = [x + u * wx - v * wz, z + u * wz + v * wx];
                let depth = (corner[0] - scene.eye[0]) * cos + (corner[1] - scene.eye[2]) * sin;
                assert!(depth > LENS_METRES - 0.01, "turn {turn}: {depth}");
            }
        }
        // Fog lives longer than a turn takes, and stays round the viewer.
        let fog = Emitter {
            lifetime: [6., 9.],
            ..rain
        };
        assert!(ahead(&fog, &scene(0.)).is_none());
    }

    #[test]
    fn a_wrong_timetable_is_refused() {
        let file = |spell: &str| {
            Climate::from_json(&format!(
                r#"{{"fade": 0.5, "skies": {{"fog": {{"visibility": 100}}}}, "days": [[{spell}]]}}"#
            ))
        };
        assert!(file(r#"{"weather": "fog", "from": 4, "to": 8}"#).is_ok());
        assert!(file(r#"{"weather": "storm", "from": 4, "to": 8}"#).is_err());
        assert!(file(r#"{"weather": "sleet", "from": 4, "to": 8}"#).is_err());
        assert!(file(r#"{"weather": "fog", "from": 4, "to": 4.5}"#).is_err());
    }
}
