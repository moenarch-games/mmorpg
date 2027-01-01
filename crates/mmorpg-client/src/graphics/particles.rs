//! The game-owned GPU particle effects of the native world (#769) over render-engine's
//! emitters: Greyhaven's campfire flames, sparks and smoke, mist over its still water, the
//! ambient life (#1698), the weather (#1306) and the spell effects. render-engine owns the GPU simulation and
//! drawing; this adapter only decides where and when. Their descriptions are the shared ones
//! ([`mmorpg_presentation::particles`]), which the WebGL 2 page runs too. Anchors come from
//! authored scenery and from projections the zone already delivered, never the other way round:
//! nothing here feeds back into gameplay.
use crate::world::{MistPatch, ParticleSites};
use mmorpg_presentation::{
    ambient_life,
    particles::{self, Motion, Origin, Sprite},
    spell_particles::{self, Burst},
    weather::{self, Fall, Kit, Order},
};
use render_engine::{
    glam::{Mat4, UVec2, Vec2, Vec3, Vec4},
    material::{Sampler, TextureData},
    particles::{
        ColorBlend, ColorOverLife, Emitter, Flipbook, Gradient, InitModifier, Orient,
        ParticleBlend, ParticleLighting, ParticleTexture, ShapeDimension, Spawner, TextureMapping,
        Value,
    },
    wgpu,
    world::{EmitterId, TextureId, World},
};
use std::collections::BTreeMap;
use std::sync::Arc;

pub(super) const STEP_SECONDS: f32 = 1.0 / 60.0;
/// Most simulation steps one frame runs, so a stalled frame does not queue a GPU backlog.
const MAX_STEPS_PER_FRAME: u32 = 3;
/// Mist wisps per square metre of water, and the most one water body holds.
const MIST_DENSITY: f32 = 1.0 / 14.0;
const MIST_MAX: u32 = 96;
/// A mist wisp's height over its width: a wide, low sheet lying on the water (#1781). Square
/// wisps stood several metres tall, mostly faint puff above the mist or hidden under the water,
/// and every fragment of them was lit.
const MIST_ASPECT: f32 = 0.3;

/// Every GPU effect of one renderer. Shared textures are allocated once, on first use, and live
/// as long as the renderer; emitters live as long as the scene or effect that owns them.
#[derive(Default)]
pub(super) struct Effects {
    /// The soft white sprite the mist emitters share.
    puff: Option<TextureId>,
    environment: Option<Environment>,
    /// The spell effects' emitters by kind, each added with its first burst and kept with the
    /// renderer: none spawns on its own.
    spells: Vec<Option<EmitterId>>,
    life: Life,
    weather: Falling,
    /// The sprites, uploaded on first use and kept with the renderer.
    sprites: Sprites,
    last_seconds: Option<f64>,
    step_remainder: f64,
}

/// The ambient life's emitters at the sites nearest the camera (#1698).
#[derive(Default)]
struct Life {
    /// The scene whose sites run.
    sites: Option<Arc<ParticleSites>>,
    /// Where the nearest sites were chosen last.
    eye: Option<[f32; 3]>,
    near: Vec<u32>,
    /// Per running site its emitter and whether it spawns.
    live: BTreeMap<u32, (EmitterId, bool)>,
    /// Drawn unlit whatever the description says: review's before (#1759).
    unlit: bool,
}

/// The weather kit's emitters round the camera (#1306).
#[derive(Default)]
struct Falling {
    fall: Fall,
    /// By the kit's layer.
    emitters: BTreeMap<usize, EmitterId>,
}

/// What of a frame the weather falls by.
pub(super) struct WeatherView<'a> {
    pub weather: &'a weather::Weather,
    pub target: [f32; 3],
    pub interior: f32,
}

/// The emitters of one scene's [`ParticleSites`].
struct Environment {
    sites: Arc<ParticleSites>,
    emitters: Vec<EmitterId>,
}

/// The shared sprites' textures by [`Sprite::ALL`]'s order.
#[derive(Default)]
struct Sprites([Option<TextureId>; Sprite::ALL.len()]);

/// The packed sprites under `web/public/effects/spells`.
mod sprite_bundle {
    include!(concat!(env!("OUT_DIR"), "/spell_sprites.rs"));
}

/// The fetched weather kit: its emitters' descriptor and their sprites.
mod weather_bundle {
    include!(concat!(env!("OUT_DIR"), "/weather_effects.rs"));
}

/// The weather kit's emitters; `None` while a page has not handed over the kit, which it is
/// asked for with the first weather.
fn weather_kit() -> Option<&'static Kit> {
    static KIT: std::sync::OnceLock<Kit> = std::sync::OnceLock::new();
    let files = weather_bundle::files();
    if KIT.get().is_none() {
        if crate::bundled::aside(|| files.base_ready()) != Some(true) {
            return None;
        }
        let json = files
            .get(weather::DESCRIPTOR)
            .expect("the fetched weather kit has its descriptor");
        let json = std::str::from_utf8(json).expect("the weather kit's descriptor is UTF-8");
        let _ = KIT.set(Kit::from_json(json).expect("the fetched weather kit is this build's"));
    }
    KIT.get()
}

impl Sprites {
    fn slot(sprite: Sprite) -> usize {
        Sprite::ALL
            .iter()
            .position(|&s| s == sprite)
            .expect("a listed sprite")
    }

    /// `sprite`'s texture; `None` while a page has not handed over its picture.
    fn texture(&mut self, world: &mut World, sprite: Sprite) -> Option<TextureId> {
        let slot = &mut self.0[Self::slot(sprite)];
        if slot.is_none() {
            *slot = texture_data(sprite).map(|data| world.add_texture(&data));
        }
        *slot
    }
}

/// `sprite`'s picture as an upload: drawn, or read from its packed file.
fn texture_data(sprite: Sprite) -> Option<TextureData> {
    if let Some(image) = ambient_life::sprite(sprite) {
        return Some(texture_with_mips(image.size, image.rgba));
    }
    let png = match sprite.weather_file() {
        // Read only once the whole kit is at hand ([`weather_kit`]).
        Some(name) => weather_bundle::files().get(&format!("{name}.png"))?,
        None => sprite_bundle::files().get(&format!("{}.png", sprite.name()))?,
    };
    let image = image::load_from_memory_with_format(png, image::ImageFormat::Png)
        .expect("a packed sprite is a PNG")
        .to_rgba8();
    let (width, height) = image.dimensions();
    Some(TextureData {
        width,
        height,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        // One level: mipmaps would bleed a flipbook's neighbouring frames into each other.
        levels: vec![image.into_raw()],
        sampler: Sampler {
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            ..Sampler::default()
        },
    })
}

impl Effects {
    /// Reconciles the emitters with `frame`'s scene, spawns its spells' bursts and returns how
    /// many fixed steps to simulate this frame. A new scene (not a moved camera or a flickering
    /// light) replaces the environment emitters; reduced motion retires them. The ambient life follows the camera at `eye`
    /// and the zone clock's `hour`. Steps run at a bounded fixed 60 Hz, so a
    /// high-refresh display does not multiply the GPU work per second.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn sync(
        &mut self,
        world: &mut World,
        sites: &Arc<ParticleSites>,
        environment: bool,
        life: bool,
        bursts: &[Burst],
        seconds: f64,
        animate: bool,
        eye: [f32; 3],
        hour: f32,
        weather: &WeatherView<'_>,
    ) -> u32 {
        self.life
            .sync(world, &mut self.sprites, sites, life && animate, eye, hour);
        // `environment`: the graphics preset's ambient particles (#1383). Spells, which present
        // what the zone resolved, always burst.
        let wanted =
            environment && animate && !(sites.campfires.is_empty() && sites.mist.is_empty());
        if self
            .environment
            .as_ref()
            .is_some_and(|live| !wanted || !Arc::ptr_eq(&live.sites, sites))
            && let Some(old) = self.environment.take()
        {
            for id in old.emitters {
                world.remove_emitter(id);
            }
        }
        if wanted && self.environment.is_none() {
            let puff = *self.puff.get_or_insert_with(|| puff_texture(world));
            let sprites = &mut self.sprites;
            self.environment = Some(Environment::new(world, puff, sprites, Arc::clone(sites)));
        }
        // Every preset draws the weather, thinned by its cosmetic budget: its sky changes too.
        if animate && seconds.is_finite() {
            let wind = weather
                .weather
                .wind(mmorpg_presentation::foliage::wind_at(hour));
            #[allow(clippy::cast_possible_truncation)]
            let ground = |x: f32, z: f32| sites.land.surface_y(f64::from(x), f64::from(z)) as f32;
            let scene = weather::Scene {
                eye,
                target: weather.target,
                interior: weather.interior,
                wind,
                seconds,
                ground: &ground,
            };
            self.weather
                .sync(world, &mut self.sprites, weather.weather, &scene);
        } else {
            self.weather.clear(world);
        }
        self.burst(world, bursts);
        if self.environment.is_none()
            && self.spells.is_empty()
            && self.life.live.is_empty()
            && self.weather.emitters.is_empty()
            || !seconds.is_finite()
        {
            self.last_seconds = None;
            return 0;
        }
        // Do not catch up minutes of hidden-window time with one enormous particle step.
        let dt = self.last_seconds.map_or(f64::from(STEP_SECONDS), |last| {
            (seconds - last).clamp(0.0, 0.05)
        });
        self.last_seconds = Some(seconds);
        self.step_remainder += dt;
        let steps = ((self.step_remainder / f64::from(STEP_SECONDS)).floor() as u32)
            .min(MAX_STEPS_PER_FRAME);
        self.step_remainder =
            (self.step_remainder - f64::from(steps) * f64::from(STEP_SECONDS)).max(0.0);
        steps
    }

    /// Spawns `bursts` on the next step. A kind whose picture a page has not handed over yet
    /// shows nothing.
    fn burst(&mut self, world: &mut World, bursts: &[Burst]) {
        if bursts.is_empty() {
            return;
        }
        self.spells.resize(spell_particles::Kind::ALL.len(), None);
        for burst in bursts {
            let slot = &mut self.spells[burst.kind.index()];
            if slot.is_none() {
                let description = spell_particles::emitter(burst.kind);
                let texture = description
                    .sprite
                    .map(|sprite| self.sprites.texture(world, sprite));
                if texture == Some(None) {
                    continue;
                }
                *slot = Some(world.add_emitter(&engine_emitter(&description, texture.flatten())));
            }
            if let Some(id) = *slot {
                world.burst(id, burst.count, Mat4::from_cols_array(&burst.model));
            }
        }
    }

    /// Live environment emitters (campfires and mist), for lifetime checks.
    #[cfg(test)]
    pub(super) fn environment_emitters(&self) -> usize {
        self.environment
            .as_ref()
            .map_or(0, |live| live.emitters.len())
    }

    /// Review only (#1759): draws the ambient life unlit (`lit` false), the frame before it was
    /// lit; a change respawns its emitters on the next sync.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(super) fn light_life(&mut self, world: &mut World, lit: bool) {
        if self.life.unlit != lit {
            return;
        }
        self.life.unlit = !lit;
        for (_, (id, _)) in std::mem::take(&mut self.life.live) {
            world.remove_emitter(id);
        }
        self.life.eye = None;
    }

    /// The spell effects' emitters added so far.
    #[cfg(test)]
    pub(super) fn spell_emitters(&self) -> usize {
        self.spells.iter().flatten().count()
    }
}

impl Environment {
    fn new(
        world: &mut World,
        puff: TextureId,
        sprites: &mut Sprites,
        sites: Arc<ParticleSites>,
    ) -> Self {
        let mut emitters = Vec::new();
        for (index, &embers) in sites.campfires.iter().enumerate() {
            let seed = 0x5A0C_E000 ^ (index as u32).wrapping_mul(0x9E37_79B9);
            let at = Mat4::from_translation(Vec3::from(embers));
            for description in particles::campfire(seed) {
                let texture =
                    (description.sprite).and_then(|sprite| sprites.texture(world, sprite));
                let id = world.add_emitter(&engine_emitter(&description, texture));
                world.set_emitter_transform(id, at);
                emitters.push(id);
            }
        }
        for (index, patch) in sites.mist.iter().enumerate() {
            let seed = 0x0315_7000 ^ (index as u32).wrapping_mul(0x85EB_CA6B);
            let id = world.add_emitter(&mist(Some(puff), patch, seed));
            world.set_emitter_transform(id, Mat4::from_translation(Vec3::from(patch.centre)));
            emitters.push(id);
        }
        Self { sites, emitters }
    }
}

impl Falling {
    fn clear(&mut self, world: &mut World) {
        for (_, id) in std::mem::take(&mut self.emitters) {
            world.remove_emitter(id);
        }
        self.fall.clear();
    }

    /// Runs the emitters of `weather` round the camera of `scene`.
    fn sync(
        &mut self,
        world: &mut World,
        sprites: &mut Sprites,
        weather: &weather::Weather,
        scene: &weather::Scene<'_>,
    ) {
        if weather.is_clear() && self.fall.is_idle() {
            return;
        }
        let Some(kit) = weather_kit() else { return };
        for order in self.fall.frame(kit, weather, scene) {
            match order {
                Order::Set { layer, emitter } => {
                    let texture =
                        (emitter.sprite).and_then(|sprite| sprites.texture(world, sprite));
                    let described = engine_emitter(&emitter, texture);
                    if let Some(&id) = self.emitters.get(&layer) {
                        world.set_emitter(id, &described);
                    } else {
                        self.emitters.insert(layer, world.add_emitter(&described));
                    }
                }
                Order::Place { layer, model } => {
                    if let Some(&id) = self.emitters.get(&layer) {
                        world.set_emitter_transform(id, Mat4::from_cols_array(&model));
                    }
                }
                Order::Burst {
                    layer,
                    count,
                    model,
                } => {
                    if let Some(&id) = self.emitters.get(&layer) {
                        world.burst(id, count, Mat4::from_cols_array(&model));
                    }
                }
                Order::Remove { layer } => {
                    if let Some(id) = self.emitters.remove(&layer) {
                        world.remove_emitter(id);
                    }
                }
            }
        }
    }
}

impl Life {
    /// Keeps an emitter at each of the sites nearest `eye` while `wanted`, chosen again once
    /// the camera moved [`ambient_life::RESELECT_METRES`]; each spawns only in its kind's hours.
    fn sync(
        &mut self,
        world: &mut World,
        sprites: &mut Sprites,
        sites: &Arc<ParticleSites>,
        wanted: bool,
        eye: [f32; 3],
        hour: f32,
    ) {
        let same_scene = self
            .sites
            .as_ref()
            .is_some_and(|live| Arc::ptr_eq(live, sites));
        if !wanted || !same_scene {
            for (_, (id, _)) in std::mem::take(&mut self.live) {
                world.remove_emitter(id);
            }
            self.eye = None;
            self.sites = wanted.then(|| Arc::clone(sites));
            if !wanted {
                return;
            }
        }
        let moved = self.eye.is_none_or(|last| {
            let (dx, dz) = (eye[0] - last[0], eye[2] - last[2]);
            dx * dx + dz * dz >= ambient_life::RESELECT_METRES * ambient_life::RESELECT_METRES
        });
        let life = &sites.life;
        if moved {
            self.eye = Some(eye);
            life.near(eye, &mut self.near);
            let near = &self.near;
            self.live.retain(|index, (id, _)| {
                let keep = near.contains(index);
                if !keep {
                    world.remove_emitter(*id);
                }
                keep
            });
            for &index in &self.near {
                if self.live.contains_key(&index) {
                    continue;
                }
                let site = &life.sites()[index as usize];
                let mut description = ambient_life::emitter(site, index, hour);
                description.lit &= !self.unlit;
                let texture =
                    (description.sprite).and_then(|sprite| sprites.texture(world, sprite));
                let id = world.add_emitter(&engine_emitter(&description, texture));
                world.set_emitter_transform(id, Mat4::from_translation(Vec3::from(site.centre)));
                self.live.insert(index, (id, description.active));
            }
        }
        // A kind's hours began or ended: it starts or stops spawning; what lives finishes.
        for (&index, (id, active)) in &mut self.live {
            let site = &life.sites()[index as usize];
            if site.kind.active_at(hour) != *active {
                let mut description = ambient_life::emitter(site, index, hour);
                description.lit &= !self.unlit;
                *active = description.active;
                let texture =
                    (description.sprite).and_then(|sprite| sprites.texture(world, sprite));
                world.set_emitter(*id, &engine_emitter(&description, texture));
            }
        }
    }
}

/// render-engine's emitter for a shared description; a cosmetic one is thinned by the quality
/// profile's `cosmetic_particles`.
fn engine_emitter(e: &particles::Emitter, texture: Option<TextureId>) -> Emitter {
    let range = |[min, max]: [f32; 2]| Value::Uniform { min, max };
    let between = |[min, max]: [[f32; 3]; 2]| Value::Uniform {
        min: Vec3::from(min),
        max: Vec3::from(max),
    };
    Emitter {
        capacity: e.capacity,
        spawner: if e.rate > 0. {
            Spawner::rate(e.rate)
        } else {
            Spawner::once(0.)
        },
        seed: e.seed,
        init: vec![
            match e.origin {
                Origin::Box(corners) => InitModifier::Position(between(corners)),
                Origin::Sphere {
                    centre,
                    radius,
                    surface,
                } => InitModifier::PositionSphere {
                    center: Vec3::from(centre),
                    radius,
                    dimension: if surface {
                        ShapeDimension::Surface
                    } else {
                        ShapeDimension::Volume
                    },
                },
            },
            match e.motion {
                Motion::Between(corners) => InitModifier::Velocity(between(corners)),
                Motion::Cone {
                    direction,
                    spread,
                    speed,
                } => InitModifier::VelocityCone {
                    direction: Vec3::from(direction),
                    spread,
                    speed: range(speed),
                },
                Motion::Outward { centre, speed } => InitModifier::VelocitySphere {
                    center: Vec3::from(centre),
                    speed: range(speed),
                },
            },
            InitModifier::Lifetime(range(e.lifetime)),
            InitModifier::Age(range(e.age)),
            InitModifier::Color(Value::Uniform {
                min: Vec4::from(e.color[0]),
                max: Vec4::from(e.color[1]),
            }),
        ],
        accel: Vec3::from(e.accel),
        size_over_life: Some(Gradient::new(
            e.size_over_life
                .iter()
                .map(|&(t, size)| (t, Vec2::from(size)))
                .collect(),
        )),
        color_over_life: Some(ColorOverLife {
            gradient: Gradient::new(
                e.color_over_life
                    .iter()
                    .map(|&(t, rgba)| (t, Vec4::from(rgba)))
                    .collect(),
            ),
            blend: ColorBlend::Multiply,
        }),
        orient: if e.along_velocity {
            Orient::AlongVelocity
        } else {
            Orient::CameraPlane
        },
        texture: texture.map(|texture| ParticleTexture {
            texture,
            mapping: TextureMapping::Modulate,
            flipbook: (e.sprite.and_then(Sprite::flipbook)).map(|grid| Flipbook {
                grid: UVec2::from(grid),
                frames: grid[0] * grid[1],
            }),
        }),
        roundness: 0.0,
        depth_fade: e.depth_fade,
        lighting: e.lit.then(ParticleLighting::diffuse),
        fog: true,
        blend: if e.additive {
            ParticleBlend::Add
        } else {
            ParticleBlend::Alpha
        },
        active: e.active,
        cosmetic: e.cosmetic,
    }
}

/// The shared soft sprite, untouched by a flipbook.
fn soft(puff: Option<TextureId>) -> Option<ParticleTexture> {
    puff.map(|texture| ParticleTexture {
        texture,
        mapping: TextureMapping::Modulate,
        flipbook: None,
    })
}

/// Thin, lit wisps lying on one water body (the showcase's `mist`): large, slow, long-lived
/// and faint, so they read as localized mist rather than the renderer's distance fog.
fn mist(puff: Option<TextureId>, patch: &MistPatch, seed: u32) -> Emitter {
    let lifetime = 12.0;
    let [hx, hz] = patch.half;
    let count = ((4.0 * hx * hz * MIST_DENSITY).ceil() as u32).clamp(4, MIST_MAX);
    let size = (hx.min(hz) * 0.8).clamp(1.5, 5.0);
    let color = Vec4::new(0.82, 0.85, 0.88, 0.16);
    Emitter {
        // Spawns in full under every quality profile.
        cosmetic: false,
        capacity: count,
        spawner: Spawner::rate(count as f32 / lifetime),
        seed,
        init: vec![
            InitModifier::Position(Value::Uniform {
                min: Vec3::new(-hx, 0.15, -hz),
                max: Vec3::new(hx, 0.7, hz),
            }),
            InitModifier::Velocity(Value::Uniform {
                min: Vec3::new(-0.08, -0.005, -0.08),
                max: Vec3::new(0.12, 0.02, 0.08),
            }),
            InitModifier::Lifetime(Value::Const(lifetime)),
            // Start part-way through life so the mist is already established.
            InitModifier::Age(Value::Uniform { min: 0.0, max: 7.0 }),
        ],
        accel: Vec3::ZERO,
        size_over_life: Some(Gradient::new(vec![
            (0.0, Vec2::new(size, size * MIST_ASPECT) * 0.7),
            (1.0, Vec2::new(size, size * MIST_ASPECT) * 1.3),
        ])),
        color_over_life: Some(ColorOverLife {
            gradient: Gradient::new(vec![
                (0.0, color.with_w(0.0)),
                (0.3, color),
                (0.7, color),
                (1.0, color.with_w(0.0)),
            ]),
            blend: ColorBlend::Overwrite,
        }),
        orient: Orient::CameraPlane,
        texture: soft(puff),
        roundness: 0.0,
        depth_fade: 1.5,
        lighting: Some(ParticleLighting::diffuse()),
        fog: true,
        blend: ParticleBlend::Alpha,
        active: true,
    }
}

/// The showcase's 64×64 white soft puff, with an alpha mask and box-filtered mip levels.
/// Procedural at startup: no extra asset format or copy per emitter.
fn puff_texture(world: &mut World) -> TextureId {
    const N: u32 = 64;
    let mut rgba = Vec::with_capacity((N * N * 4) as usize);
    for y in 0..N {
        for x in 0..N {
            let p = (Vec2::new(x as f32, y as f32) + 0.5) / N as f32 * 2.0 - 1.0;
            let r2 = p.length_squared();
            let wobble = 1.0 + 0.18 * ((p.x * 5.1).sin() * (p.y * 4.3 + 1.0).cos());
            let alpha = ((1.0 - r2 * wobble).max(0.0)).powi(2);
            rgba.extend_from_slice(&[255, 255, 255, (alpha * 255.0).round() as u8]);
        }
    }
    world.add_texture(&texture_with_mips(N, rgba))
}

/// A square sRGB RGBA8 sprite `size` pixels a side (a power of two) with box-filtered mip
/// levels, clamped at its edges.
fn texture_with_mips(size: u32, rgba: Vec<u8>) -> TextureData {
    TextureData {
        sampler: Sampler {
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            ..Sampler::default()
        },
        ..crate::nature::mipmapped(size, size, rgba, wgpu::TextureFormat::Rgba8UnormSrgb)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every kind's emitter is cosmetic, fogged and draws its own sprite (#1698), the day kinds
    /// lit (#1759).
    #[test]
    fn ambient_life_emitters_are_cosmetic_and_textured() {
        use ambient_life::{Kind, Site};
        for kind in Kind::ALL {
            let site = Site {
                kind,
                centre: [0.0; 3],
                half: [20.0, 20.0],
            };
            let description = ambient_life::emitter(&site, 0, 12.0);
            let effect = engine_emitter(&description, None);
            assert!(effect.cosmetic && effect.fog);
            assert_eq!(effect.init.len(), 5);
            assert_eq!(effect.active, kind.active_at(12.0));
            // The day kinds are shaded by the scene's lights (#1759); fireflies glow.
            let lit = kind != Kind::Fireflies;
            assert_eq!(effect.lighting, lit.then(ParticleLighting::diffuse));
        }
    }

    /// Every spell's emitter spawns by bursts alone, in full under every quality profile, and
    /// its picture fills its flipbook.
    #[test]
    fn spell_emitters_wait_for_bursts_and_their_pictures_load() {
        for &kind in spell_particles::Kind::ALL {
            let description = spell_particles::emitter(kind);
            let effect = engine_emitter(&description, None);
            assert!(!effect.active && !effect.cosmetic, "{kind:?}");
            assert_eq!(effect.init.len(), 5);
        }
        for sprite in Sprite::ALL {
            let data = texture_data(sprite).unwrap_or_else(|| panic!("{sprite:?} loads"));
            let [columns, rows] = sprite.flipbook().unwrap_or([1, 1]);
            assert_eq!(
                (data.width % columns, data.height % rows),
                (0, 0),
                "{sprite:?}"
            );
        }
    }

    /// The fetched weather kit is one this build reads (#1306), and its rain falls.
    #[test]
    fn the_fetched_weather_kit_rains() {
        let kit = weather_kit().expect("the kit is packed");
        let climate = weather::Climate::of_zone(mmorpg_core::ZoneId::new(1)).unwrap();
        let rain = climate.named("rain.heavy").unwrap();
        let scene = weather::Scene {
            eye: [0., 6., 10.],
            target: [0., 2., 0.],
            interior: 0.,
            wind: mmorpg_presentation::foliage::wind_at(15.),
            seconds: 1.,
            ground: &|_, _| 0.,
        };
        let orders = Fall::default().frame(kit, &rain, &scene);
        assert!(
            orders
                .iter()
                .any(|order| matches!(order, Order::Set { emitter, .. } if emitter.rate > 1000.))
        );
    }

    #[test]
    fn mist_is_bounded_by_its_water() {
        let lake = mist(
            None,
            &MistPatch {
                centre: [0.0; 3],
                half: [16.5, 12.0],
            },
            1,
        );
        assert!(lake.capacity <= MIST_MAX);
        // Wide, low sheets, not tall puffs (#1781).
        let sizes = lake.size_over_life.as_ref().expect("mist sizes");
        for t in [0.0, 0.5, 1.0] {
            let size = sizes.sample(t).expect("a size at every age");
            assert!(size.y <= size.x * MIST_ASPECT + 1e-4, "{size:?}");
        }
        assert_eq!(
            lake.init[0],
            InitModifier::Position(Value::Uniform {
                min: Vec3::new(-16.5, 0.15, -12.0),
                max: Vec3::new(16.5, 0.7, 12.0),
            })
        );
    }
}
