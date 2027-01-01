//! The application's renderer-neutral draw frames on render-engine (#529): meshes and
//! materials live in its `World` behind stable handles, the lighting is its physical `Scene`
//! (sun, moon, sky, cascaded shadows, sky ambient light, fog, point lights).
use super::{
    ClientError,
    particles::{Effects, STEP_SECONDS, WeatherView},
    shadow,
};
use crate::{
    camera::CameraView,
    environment::Lighting,
    srgb::decode as linear,
    world::{DrawBatch, DrawMaterial, DrawSkin, DrawTexture, SceneDraw, WaterSurface, WorldFrame},
};
use mmorpg_presentation::{
    ground::{Ground, Layer, MASK_CUTOFF, OVERLAY_ALPHA},
    lighting::{self, SceneLight},
    mist::Shape,
    quality::{Host, Shafts},
};
use render_engine::{
    glam::{Mat4, Vec2, Vec3, Vec4},
    grass::{GrassSpecies, GrassTile, GrassView, TileSplit},
    height_fog::{HeightFog, LightShafts, MistShape, MistVolume},
    material::{
        AlphaMode, FlowSpace, NormalMapSpace, StandardMaterial, TextureData, WaterMaterial,
        WaterReflections, WaterVolume,
    },
    mesh::MeshData,
    quality::{QualityProfile, ResolvedQuality},
    render_scale::{GpuFrameTimer, RenderScaleConfig, RenderScaleController},
    renderer::{
        AmbientOcclusion, AmbientOcclusionDepth, AmbientOcclusionQuality, Bloom, BloomComposite,
        Msaa, Renderer, TemporalAntiAliasing, Viewport, Warmup,
    },
    scene::{
        Ambient, Camera, DayCycle, Fog, FogFalloff, MAX_CASCADES, Moon, PointLight, RAW_SUNLIGHT,
        Scene, ShadowFilter, ShadowMapSizes, Sky, Sun, SunShadows, Tonemapping,
    },
    world::{
        Appearance, CoarserLevel, GrassTileId, Instance, InstanceId, MaterialId, MeshId,
        ShadowCasting, SkinId, TextureId, World,
    },
};
// The frame's per-draw lookups (meshes, materials, retained nature) are keyed by this process's own
// values, never by anything a peer sends, so they take a fast hash instead of SipHash (#1461).
use rustc_hash::FxHashMap;
use std::{
    collections::{BTreeMap, BTreeSet},
    mem,
    sync::{Arc, Weak},
};
use three_d_core::Mesh;
use three_d_projective::picking::CullMode;

/// Greyhaven's sun path (`mmorpg_presentation::lighting`) on render-engine.
pub const DAY_CYCLE: DayCycle = DayCycle {
    noon_elevation: lighting::NOON_ELEVATION_DEGREES.to_radians(),
    moon_lag_hours: lighting::MOON_LAG_HOURS,
};
/// Emissive presentation colours' luminance in cd/m² (`mmorpg_presentation::lighting`).
pub const EMISSIVE_NITS: f32 = lighting::EMISSIVE_NITS;
/// The shared sun cascades (`mmorpg_presentation::lighting::SUN_SHADOWS`), four of them here.
///
/// Their cost controls are the browser's (`web/src/world/lighting.ts`, #1083; here #1335): a
/// caster under [`lighting::MIN_CASTER_TEXELS`] of a cascade casts nothing there, and the far
/// cascades take turns ([`lighting::CASCADE_UPDATE_INTERVALS`]).
pub const SUN_SHADOWS: SunShadows = SunShadows {
    num_cascades: lighting::sun_cascades(Host::Native),
    min_distance: lighting::SUN_SHADOWS.min_distance as f32,
    first_cascade_far_bound: lighting::SUN_SHADOWS.first_cascade_far_bound as f32,
    max_distance: lighting::SUN_SHADOWS.max_distance as f32,
    overlap_proportion: lighting::SUN_SHADOWS.overlap_proportion as f32,
    depth_bias: lighting::SUN_SHADOWS.depth_bias as f32,
    normal_bias: lighting::SUN_SHADOWS.normal_bias as f32,
    min_caster_texels: lighting::MIN_CASTER_TEXELS,
    cascade_update_intervals: lighting::CASCADE_UPDATE_INTERVALS,
};

struct CachedMesh {
    id: MeshId,
    /// A skinned draw's simplified levels (#1335, #1709): its shadow proxies per sun cascade
    /// (`None` casts `id`) and what the camera draws far away.
    levels: shadow::UnitLevels,
    source: Weak<Mesh>,
    /// Uploaded for a draw at its authored levels of detail (#1735), without runtime ones.
    authored: bool,
    used: bool,
    /// Live cached batches whose instances use this mesh.
    batches: u32,
}

/// A figure's joint palette on the GPU (#595): added when the figure is first drawn, its pose
/// replaced when the figure's palette changes and removed once it is no longer drawn.
struct CachedSkin {
    id: SkinId,
    /// The palette uploaded last.
    palette: Weak<[[f32; 16]]>,
    used: bool,
}

struct CachedMaterial {
    id: MaterialId,
    used: bool,
    /// Live cached batches whose instances use this material.
    batches: u32,
    /// A ground material before a review look's colour shift (#1722).
    ground: Option<StandardMaterial>,
    /// Keeps the textures it draws with from being freed.
    _texture: Option<crate::world::DrawTexture>,
}

/// A material's exact field bits.
type MaterialKey = ([u32; 18], Option<[u32; 23]>);

/// A [`DrawBatch`] resolved into instances once (#588). It stays valid while the batch lives,
/// drawn or culled, and is dropped with it; its meshes and materials stay resident until then.
/// While drawn, its instances are retained in the world (#728), so a steady frame lists and
/// uploads none of them; they are removed when a frame no longer draws it or it dies.
struct CachedBatch {
    source: Weak<[SceneDraw]>,
    instances: Vec<Instance>,
    /// The world's retained copies of `instances` while the batch is drawn; empty otherwise.
    retained: Vec<InstanceId>,
    /// Whether this frame draws the batch.
    drawn: bool,
    meshes: Vec<crate::world::ResourceKey>,
    materials: Vec<MaterialKey>,
}

/// A live batch's identity: its allocation, which the cached `Weak` keeps from being reused.
fn batch_key(batch: &DrawBatch) -> usize {
    Arc::as_ptr(batch).cast::<SceneDraw>() as usize
}

/// Draws that render nothing are skipped.
fn drawn(draw: &SceneDraw) -> bool {
    draw.material.opacity > 0. && !draw.mesh.indices().is_empty()
}

fn linear3(c: [f32; 3]) -> Vec3 {
    Vec3::from(c.map(linear))
}

/// The simplified levels of a skinned opaque draw's mesh `data` (#1335, #1709), uploaded: units
/// cast their simplified bind pose and draw it far away ([`shadow::unit_proxies`]). Every other
/// draw casts and draws its own mesh.
fn proxies(world: &mut World, draw: &SceneDraw, data: &MeshData) -> shadow::UnitLevels {
    // A primitive drawn at its authored levels of detail (#1735) is neither simplified here nor
    // swapped far away: its figure chose the level, and it casts its authored coarser ones.
    if draw
        .skin
        .as_ref()
        .is_none_or(|skin| skin.authored.is_some())
        || draw.material.opacity < 1.
    {
        return shadow::UnitLevels::default();
    }
    shadow::unit_proxies(world, data)
}

/// render-engine's mesh for `mesh`, `draw`'s own or one of its levels of detail over its
/// vertices (#1735): a skinned draw's bind pose with its joints and weights, every other mesh
/// as it is; meshes without normals are flat shaded.
fn mesh_data_of(mesh: &Mesh, draw: &SceneDraw) -> MeshData {
    let mut data = mesh_data(mesh);
    if let Some(skin) = &draw.skin {
        assert!(
            mesh.attributes().normals.is_some()
                && skin.influences.joints.len() == data.positions.len(),
            "a skinned mesh has normals and one influence per vertex"
        );
        data.joints.clone_from(&skin.influences.joints);
        data.weights = skin
            .influences
            .weights
            .iter()
            .map(|&w| Vec4::from(w))
            .collect();
    }
    // A ground overlay's vertex colour alpha, which its mask cuts by (#525).
    if let Some(ground) = &draw.material.ground
        && ground.alpha.len() == data.positions.len()
    {
        if data.colors.len() != data.positions.len() {
            data.colors = vec![Vec4::ONE; data.positions.len()];
        }
        for (color, &alpha) in data.colors.iter_mut().zip(ground.alpha.iter()) {
            color.w = alpha;
        }
    }
    // A water surface's per-vertex inputs (#1530, render-engine#229): r its local current
    // factor, g the foam it allows; alpha 1 keeps the preset's fallback depth.
    if let Some(water) = &draw.material.water
        && water.inputs.len() == data.positions.len()
    {
        data.colors = water
            .inputs
            .iter()
            .map(|&[current, foam]| Vec4::new(current, foam, 0., 1.))
            .collect();
    }
    data
}

/// render-engine's mesh for a presentation mesh; meshes without normals are flat shaded.
fn mesh_data(mesh: &Mesh) -> MeshData {
    let colors = mesh.attributes().colors.as_ref();
    let color =
        |i: usize| colors.map_or(Vec4::ONE, |c| linear3([c[i].r, c[i].g, c[i].b]).extend(1.));
    let position = |i: usize| {
        let p = mesh.vertices()[i];
        Vec3::new(p.x, p.y, p.z)
    };
    let mut data = MeshData::default();
    if let Some(normals) = &mesh.attributes().normals {
        let count = mesh.vertices().len();
        data.positions = (0..count).map(position).collect();
        data.normals = normals.iter().map(|n| Vec3::new(n.x, n.y, n.z)).collect();
        if colors.is_some() {
            data.colors = (0..count).map(color).collect();
        }
        if let Some(uvs) = &mesh.attributes().uvs {
            data.uvs = uvs.iter().map(|uv| Vec2::new(uv.x, uv.y)).collect();
        }
        if let Some(tangents) = &mesh.attributes().tangents {
            data.tangents = tangents
                .iter()
                .map(|t| Vec4::new(t.x, t.y, t.z, t.w))
                .collect();
        }
        data.indices = mesh.indices().to_vec();
    } else {
        for (triangle, corners) in mesh.indices().as_chunks::<3>().0.iter().enumerate() {
            let Some(n) = mesh.triangle_normal(triangle) else {
                continue;
            };
            for &index in corners {
                let i = index as usize;
                data.indices.push(data.positions.len() as u32);
                data.positions.push(position(i));
                data.normals.push(Vec3::new(n.x, n.y, n.z));
                if colors.is_some() {
                    data.colors.push(color(i));
                }
            }
        }
    }
    data
}

fn material_key(m: &DrawMaterial) -> MaterialKey {
    let [r, g, b] = m.color.map(f32::to_bits);
    let [er, eg, eb] = m.emissive.map(f32::to_bits);
    let [normal, metallic_roughness, occlusion, emissive] = m
        .texture
        .as_ref()
        .map_or([0; 4], |t| t.maps().map(|map| map.map_or(0, |n| n.id + 1)));
    let fields = [
        r,
        g,
        b,
        er,
        eg,
        eb,
        m.opacity.to_bits(),
        u32::from(m.unlit),
        u32::from(m.double_sided),
        m.ground.as_ref().map_or(0, |g| {
            1 + 4 * g.ground.layer as u32
                + 2 * u32::from(g.ground.far)
                + u32::from(g.ground.overlay)
        }),
        m.texture.as_ref().map_or(0, |t| t.id + 1),
        m.texture.as_ref().map_or(0, |t| t.roughness.to_bits()),
        m.texture.as_ref().map_or(0, |t| t.metallic.to_bits()),
        normal,
        metallic_roughness,
        occlusion,
        emissive,
        // No cutoff is a NaN's bits, which no cutoff has.
        m.texture
            .as_ref()
            .and_then(|t| t.alpha_cutoff)
            .map_or(u32::MAX, f32::to_bits),
    ];
    (fields, m.water.as_ref().map(water_key))
}

/// Greyhaven's grass species (#1760, `mmorpg_presentation::grass::SPECIES`) as render-engine's.
fn grass_species() -> [GrassSpecies; 4] {
    mmorpg_presentation::grass::SPECIES.map(|s| GrassSpecies {
        density: s.density,
        height: s.height,
        width: s.width,
        curvature: s.curvature,
        lean: s.lean,
        clump_size: s.clump_size,
        clumping: s.clumping,
        cover_clumping: s.cover_clumping,
        root_color: Vec3::from(s.root_color),
        tip_color: Vec3::from(s.tip_color),
        dry_color: Vec3::from(s.dry_color),
        dryness: s.dryness,
        variation: s.variation,
        perceptual_roughness: s.perceptual_roughness,
        translucency: s.translucency,
        root_occlusion: s.root_occlusion,
        stiffness: s.stiffness,
        edge_noise: s.edge_noise,
        broad_blades: s.broad_blades,
        // Nothing moves through the grass yet (render-engine#590): no blade reads these.
        recovery: GrassSpecies::MEADOW.recovery,
        trail_tint: GrassSpecies::MEADOW.trail_tint,
    })
}

/// A preset's grass view (#1760): render-engine's of the same name.
fn grass_view(quality: mmorpg_presentation::quality::GraphicsQuality) -> GrassView {
    use mmorpg_presentation::quality::GraphicsQuality;
    match quality {
        GraphicsQuality::Low => GrassView::LOW,
        GraphicsQuality::Medium => GrassView::MEDIUM,
        GraphicsQuality::High => GrassView::HIGH,
    }
}

/// A grass field tile as render-engine's, its cells split along the terrain's own diagonal.
fn grass_tile(tile: &mmorpg_presentation::grass::FieldTile) -> GrassTile {
    GrassTile {
        origin: Vec2::from(tile.origin),
        size: tile.size,
        samples: tile.samples,
        heights: tile.heights.clone(),
        coverage: tile.coverage.clone(),
        // Four species fit the first set.
        coverage_1: Vec::new(),
        scatter: Vec::new(),
        split: TileSplit::AntiDiagonal,
    }
}

/// A quality profile's local reflections on water (#1530, render-engine#228): the provider's
/// defaults on high (half size, the two nearest planes, every frame); on medium a quarter of
/// the size and the nearest plane only, since each plane redraws the opaque scene (about
/// 2–5 ms of GPU time on high at 1280×720 on an RTX 3060 Ti); none on low, which keeps the
/// environment-only reflection. Both draw nature and the fort two levels coarser than the camera
/// (render-engine #294, over the links [`NatureGpu::link`] declares): one level since #1713, two
/// since #1750 (owner decision: 2.5–4 ms less on high at Stillwater, medium within 60 fps there,
/// and the shore still reads in the reflection).
fn water_reflections(profile: QualityProfile) -> Option<WaterReflections> {
    const LOD_BIAS: u32 = 2;
    match profile {
        QualityProfile::Low => None,
        QualityProfile::Medium => Some(WaterReflections {
            scale: 0.25,
            max_planes: 1,
            lod_bias: LOD_BIAS,
            ..WaterReflections::default()
        }),
        QualityProfile::High => Some(WaterReflections {
            lod_bias: LOD_BIAS,
            ..WaterReflections::default()
        }),
    }
}

/// Whether a water surface's material reads its mesh's per-vertex inputs (#1530): its preset
/// asks for them and the mesh has them.
fn reads_inputs(s: &WaterSurface) -> bool {
    s.water.vertex_inputs && !s.inputs.is_empty()
}

/// A water surface's exact preset field bits, and whether it reads its vertex inputs.
fn water_key(s: &WaterSurface) -> [u32; 23] {
    let w = &s.water;
    let [ar, ag, ab] = w.absorption.map(f32::to_bits);
    let [sr, sg, sb] = w.scattering.map(f32::to_bits);
    let [fu, fv] = w.flow.map(f32::to_bits);
    [
        ar,
        ag,
        ab,
        sr,
        sg,
        sb,
        fu,
        fv,
        u32::from(w.along_uv),
        w.ripple_scale.to_bits(),
        w.ripple_strength.to_bits(),
        w.ripple_drift.to_bits(),
        w.perceptual_roughness.to_bits(),
        w.refraction.to_bits(),
        w.fallback_depth.to_bits(),
        w.waves.to_bits(),
        w.wave_length.to_bits(),
        w.foam.to_bits(),
        w.foam_depth.to_bits(),
        w.foam_width.to_bits(),
        w.caustics.to_bits(),
        w.caustic_scale.to_bits(),
        u32::from(reads_inputs(s)),
    ]
}

/// render-engine's water material for a shared water preset (#1342).
fn water_material(m: &DrawMaterial, s: &WaterSurface) -> WaterMaterial {
    let w = &s.water;
    WaterMaterial {
        absorption: Vec3::from(w.absorption),
        scattering: Vec3::from(w.scattering),
        flow: Vec2::from(w.flow),
        flow_space: if w.along_uv {
            FlowSpace::Uv
        } else {
            FlowSpace::World
        },
        ripple_scale: w.ripple_scale,
        ripple_strength: w.ripple_strength,
        ripple_drift: w.ripple_drift,
        perceptual_roughness: w.perceptual_roughness,
        refraction: w.refraction,
        fallback_depth: w.fallback_depth,
        waves: w.waves,
        wave_length: w.wave_length,
        wave_direction: Vec2::ZERO,
        foam: w.foam,
        foam_depth: w.foam_depth,
        foam_width: w.foam_width,
        caustics: w.caustics,
        caustic_scale: w.caustic_scale,
        vertex_inputs: reads_inputs(s),
        double_sided: m.double_sided,
    }
}

/// One ground layer's uploaded textures (#525).
struct GroundLayerGpu {
    base_color: TextureId,
    normal: Option<TextureId>,
    occlusion_roughness_metal: Option<TextureId>,
    mean: Vec3,
}

/// The `greyhaven-terrain` layers uploaded once; a layer the bundle lacks is absent.
#[derive(Default)]
struct GroundGpu(BTreeMap<Layer, GroundLayerGpu>);

impl GroundGpu {
    fn ready(&mut self, world: &mut World, draw: &SceneDraw, budget: &mut usize) -> bool {
        let Some(ground) = draw.material.ground.as_ref().map(|g| g.ground) else {
            return true;
        };
        if ground.far && ground.layer != Layer::Rock || self.0.contains_key(&ground.layer) {
            return true;
        }
        if *budget == 0 {
            return false;
        }
        let Some(textures) = crate::ground::layer(ground.layer) else {
            return crate::bundled::holds_all();
        };
        self.0.insert(
            ground.layer,
            GroundLayerGpu {
                base_color: world.add_texture(&textures.base_color),
                normal: textures
                    .normal
                    .as_ref()
                    .map(|texture| world.add_texture(texture)),
                occlusion_roughness_metal: textures
                    .occlusion_roughness_metal
                    .as_ref()
                    .map(|texture| world.add_texture(texture)),
                mean: textures.mean,
            },
        );
        *budget -= 1;
        true
    }

    /// A ground draw's material: its layer's textures divided by their mean colour, so the
    /// vertex colours keep the palette; an overlay masked by weight × height
    /// (`mmorpg_presentation::ground`); the reads hex-tiled with macro variation as the kit
    /// declares (#1676, `crate::ground::sampling`). Coarse rock keeps colour/roughness detail without
    /// its near normal/occlusion maps. Other far ground and missing textures use flat vertex colours.
    fn material(&self, m: &DrawMaterial, ground: Ground) -> StandardMaterial {
        let (alpha, alpha_mode) = if ground.overlay {
            (OVERLAY_ALPHA, AlphaMode::Mask(MASK_CUTOFF))
        } else {
            (1., AlphaMode::Opaque)
        };
        let Some(layer) = self
            .0
            .get(&ground.layer)
            .filter(|_| !ground.far || ground.layer == Layer::Rock)
        else {
            // As matte as the textured ground (#870): the glossier flat surface lit the
            // distant meadows and hillsides facing the sun a pale beige beside the near turf.
            let flat = standard_material(m);
            return StandardMaterial {
                base_color: flat.base_color.truncate().extend(alpha),
                alpha_mode,
                metallic: 0.,
                perceptual_roughness: 1.,
                ..flat
            };
        };
        StandardMaterial {
            base_color: (linear3(m.color) / layer.mean).extend(alpha),
            base_color_texture: Some(layer.base_color),
            normal_map_texture: if ground.far { None } else { layer.normal },
            metallic_roughness_texture: layer.occlusion_roughness_metal,
            occlusion_texture: if ground.far {
                None
            } else {
                layer.occlusion_roughness_metal
            },
            metallic: 0.,
            perceptual_roughness: 1.,
            alpha_mode,
            // Hex tiling and macro variation as the layer's kit declares them (#1676).
            sampling: crate::ground::sampling(ground.layer, ground.overlay),
            ..StandardMaterial::default()
        }
    }
}

/// An imported model's textured material (#1001): its base-colour texture `id` sampled per
/// fragment over the vertex colours' factor, with its authored roughness and metalness (a garment
/// layer its library's, #1338); its `maps` ([`DrawTexture::maps`]), uploaded: the normal map
/// (#1338, #1699) in object space or where the mesh has tangents (render-engine skips it on a mesh without), the
/// metallic-roughness map scaling both factors (#1699), the occlusion and emissive maps (#1962).
fn textured_material(
    m: &DrawMaterial,
    texture: &DrawTexture,
    id: TextureId,
    maps: [Option<TextureId>; 4],
) -> StandardMaterial {
    let [normal, metallic_roughness, occlusion, emissive] = maps;
    StandardMaterial {
        base_color_texture: Some(id),
        normal_map_texture: normal,
        normal_map_space: texture.normal_space,
        metallic_roughness_texture: metallic_roughness,
        occlusion_texture: occlusion,
        emissive_texture: emissive,
        perceptual_roughness: texture.roughness,
        metallic: texture.metallic,
        ..standard_material(m)
    }
}

fn standard_material(m: &DrawMaterial) -> StandardMaterial {
    StandardMaterial {
        base_color: linear3(m.color).extend(m.opacity),
        emissive: linear3(m.emissive) * EMISSIVE_NITS,
        // Match the shared browser presentation's wet/translucent surface response.
        perceptual_roughness: if m.opacity < 1. { 0.3 } else { 0.86 },
        metallic: if m.opacity < 1. { 0. } else { 0.02 },
        // A masked card is cut at its texture's alpha (#1962).
        alpha_mode: if let Some(cutoff) = m.texture.as_ref().and_then(|t| t.alpha_cutoff) {
            AlphaMode::Mask(cutoff)
        } else if m.opacity < 1. {
            AlphaMode::Blend
        } else {
            AlphaMode::Opaque
        },
        // Procedural water/foam receives shadows without casting an opaque silhouette,
        // matching the browser's blended-material shadow cutoff. Opaque modes ignore it.
        blend_shadow_alpha_cutoff: 1.,
        double_sided: m.double_sided,
        unlit: m.unlit,
        ..StandardMaterial::default()
    }
}

/// render-engine's scene for one frame's lighting seen from `view` in `look` (Greyhaven's,
/// `Look::greyhaven`, or a review look, #1722, #1727): the shared presentation's [`SceneLight`]
/// by the sun's height and the distance fog, both as the look has them (as the browser's
/// `sceneLight` does), the sun and moon placed by [`DAY_CYCLE`].
#[must_use]
pub fn scene(
    lighting: &Lighting,
    view: CameraView,
    look: &mmorpg_presentation::look::Look,
) -> Scene {
    use mmorpg_presentation::look::Tonemapping as Display;
    let to_sun = DAY_CYCLE.to_sun(lighting.hour);
    let mut light = SceneLight::new(
        to_sun.y,
        lighting.interior,
        true,
        RAW_SUNLIGHT,
        lighting.outpost,
    );
    look.light(&mut light);
    lighting.weather.light(&mut light, lighting.interior);
    let fog = distance_fog(lighting, look);
    Scene {
        camera: Camera {
            eye: Vec3::from(view.eye),
            target: Vec3::from(view.target),
            up: Vec3::Y,
            fov_y: view.field_of_view_degrees.to_radians(),
            near: mmorpg_client_model::camera::NEAR_PLANE_METRES as f32,
            ev100: light.ev100,
            shadow_filter: ShadowFilter::Gaussian,
            tonemapping: match look.tonemapping {
                Display::TonyMcMapface => Tonemapping::TonyMcMapface,
                Display::Agx => Tonemapping::AgX,
                Display::AcesFitted => Tonemapping::AcesFitted,
            },
        },
        clear_color: Vec3::ZERO,
        sun: Some(Sun {
            direction: -to_sun,
            color: Vec3::from(light.sun_color),
            illuminance: light.sun_lux * light.transmission,
            shadows: light.sun_shadows.then_some(SUN_SHADOWS),
        }),
        moon: Some(Moon {
            direction: -DAY_CYCLE.to_moon(lighting.hour),
            color: Vec3::from(light.moon_color),
            illuminance: light.moon_lux * light.transmission,
        }),
        // The sky's environment light is the ambient light.
        // Below the horizon the look's ground, which past the far plane reads as haze (#2102).
        sky: lighting.sky.then_some(Sky {
            environment_intensity: Some(light.environment_intensity),
            ground_albedo: look
                .sky_ground
                .map_or(Sky::default().ground_albedo, Vec3::from),
            ..Sky::default()
        }),
        point_lights: lighting
            .point_lights
            .iter()
            .map(|light| PointLight {
                position: Vec3::from(light.position),
                color: linear3(light.color),
                intensity: light.lumens,
                range: light.range,
                radius: 0.1,
                shadows: None,
            })
            .collect(),
        spot_lights: Vec::new(),
        shadow_maps: ShadowMapSizes::default(),
        // The sunlit ground's bounce by day, beside the sky's environment light.
        ambient: Ambient {
            color: Vec3::from(light.bounce_color),
            brightness: light.bounce_nits,
        },
        environment: None,
        fog: lighting.sky.then_some(Fog {
            color: linear3(fog.color).extend(1.),
            // The warm haze towards the sun (#1698).
            directional_light_color: Vec4::from(light.sun_glow),
            directional_light_exponent: light.sun_glow_exponent,
            falloff: {
                let (extinction, inscattering) = lighting::fog_coefficients(fog.visibility);
                FogFalloff::Atmospheric {
                    extinction: Vec3::from(extinction),
                    inscattering: Vec3::from(inscattering),
                }
            },
        }),
        // The HUD is drawn by egui over the frame, not as render-engine overlay quads.
        overlay: Vec::new(),
        // The presentation clock water ripples move with; set per frame by `render`.
        time: 0.,
    }
}

/// A preset's screen-space post effects on render-engine (#1698): ambient occlusion at its
/// quality, emissive bloom, the light shafts through the ground mist (#1713), and how the
/// frame is anti-aliased.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Post {
    occlusion: Option<AmbientOcclusion>,
    bloom: Option<Bloom>,
    shafts: LightShafts,
    /// Temporal anti-aliasing in place of the main pass's 4× MSAA (render-engine #356, #1791):
    /// thin, cut-out and dithered detail (leaf cards, grass, cross-fading levels) stops
    /// shimmering in motion. The player's setting, not a preset's ([`FrameRenderer::set_quality`]).
    taa: bool,
}

impl Post {
    fn of(preset: &mmorpg_presentation::quality::QualityPreset) -> Self {
        use mmorpg_presentation::quality::Occlusion;
        let quality = match preset.ambient_occlusion {
            Occlusion::Off => None,
            Occlusion::Low => Some(AmbientOcclusionQuality::Low),
            Occlusion::Medium => Some(AmbientOcclusionQuality::Medium),
            Occlusion::High => Some(AmbientOcclusionQuality::High),
        };
        Self {
            occlusion: quality.map(|quality| AmbientOcclusion {
                quality,
                depth: AmbientOcclusionDepth::MainPass,
                ..AmbientOcclusion::DEFAULT
            }),
            bloom: preset.bloom.then_some(Bloom::EMISSIVE),
            shafts: match preset.light_shafts {
                Shafts::Off => LightShafts::Off,
                Shafts::Half => LightShafts::Half,
                Shafts::Full => LightShafts::Full,
            },
            taa: false,
        }
    }
}

/// The distance fog at the frame's hour in `look` and in its weather (#1306).
fn distance_fog(
    lighting: &Lighting,
    look: &mmorpg_presentation::look::Look,
) -> mmorpg_presentation::lighting::Fog {
    let mut fog = lighting.fog.clone();
    look.fog(&mut fog);
    lighting.weather.fog(&mut fog);
    fog
}

/// render-engine's height fog for one frame seen from `view` (#1713): Greyhaven's authored
/// ground mist ([`mmorpg_presentation::mist`]) round the camera in the distance fog's colour,
/// glowing towards the sun; `None` elsewhere, off the world's sky and in other scenes. No
/// zone-wide layer: the mist volumes only. `areas` are Greyhaven's, or a review's.
fn height_fog(
    lighting: &Lighting,
    view: CameraView,
    look: &mmorpg_presentation::look::Look,
    areas: &[mmorpg_presentation::mist::Area],
) -> Option<HeightFog> {
    if !(lighting.sky && lighting.mist) {
        return None;
    }
    // The look's haze (#1722, #1727): the distance fog's, then the mist's own.
    let fog = distance_fog(lighting, look);
    let elevation = lighting::sun_elevation(DAY_CYCLE.to_sun(lighting.hour).y);
    let mut mist = mmorpg_presentation::mist::fog_at(
        areas,
        f64::from(view.eye[0]),
        f64::from(view.eye[2]),
        fog.color,
        elevation,
    )?;
    look.mist(&mut mist);
    // No sun reaches the mist under closed clouds.
    mist.glow[3] *= 1. - lighting.weather.overcast;
    Some(HeightFog {
        color: linear3(mist.color),
        density: 0.,
        base_height: 0.,
        falloff: 0.,
        directional_light_color: Vec4::from(mist.glow),
        directional_light_exponent: mist.glow_exponent,
        volumes: mist
            .volumes
            .iter()
            .map(|volume| MistVolume {
                shape: match volume.shape {
                    Shape::Box {
                        min,
                        max,
                        falloff,
                        edge,
                    } => MistShape::Box {
                        min: Vec3::from(min),
                        max: Vec3::from(max),
                        falloff,
                        edge,
                    },
                    Shape::Sphere { centre, radius } => MistShape::Sphere {
                        center: Vec3::from(centre),
                        radius,
                    },
                },
                density: volume.density,
            })
            .collect(),
        shaft_distance: mist.shaft_distance,
    })
}

/// One uploaded primitive of a tree or rock level (#49).
struct NaturePart {
    mesh: MeshId,
    /// One material for every placement: colour variations (#1675) are the instances' tints and
    /// cross-fades their dither fades (render-engine #277, #1705).
    material: MaterialId,
    /// The glTF material with its textures, before the preset's foliage look.
    base: StandardMaterial,
    plant: Option<crate::nature::Plant>,
    /// A layered surface's overlay (`crate::nature::Part::overlay`).
    overlay: bool,
    /// What the part is across its entry's levels (#1709): whether it is alpha masked, whether
    /// it is textured, and a masked part's texture, which a stand-in's UVs must match (bark,
    /// canopy shell or leaf cards; a rock's levels each bake their own texture).
    kind: (bool, bool, Option<usize>),
    training_mesh: Option<Box<(Mesh, CullMode)>>,
}

/// The coarsest level a settled tree, bush or rock casts into each sun cascade at least, nearest
/// first (#1709, `docs/reviews/frame-budget/`): a part casts the same part (by
/// [`NaturePart::kind`]) of that level instead, a masked part that level lacks casts no
/// further, and any other casts itself. The nearest cascade keeps the drawn level, leaf cards
/// and all, for the dappled light round the viewer and the light shafts through the canopy; the
/// others take the second level (#1719): a tree's bark and opaque canopy core without its leaf
/// cards, a rock's or ruin's third mesh. Mid-distance canopies self-shadow a little more softly
/// (the owner accepts it, #1719, after #1709 kept the first level), and the Wolfrun ruins' shadow
/// passes take 1.0–1.2 ms less on high (`docs/reviews/ruins-atmosphere/`).
const SHADOW_LEVEL_FLOORS: [usize; MAX_CASCADES] = [0, 2, 2, 2];

/// A listed draw that moves farther than this (metres) between two frames jumped (a teleport,
/// a respawn): TAA reprojects it as standing still rather than along a streak across the view.
const MAX_DRAW_STEP: f32 = 8.;
/// The camera moving farther than this (metres) between two frames is a cut (a teleport, a
/// review jump): TAA's history starts over (render-engine `Viewport::reset_temporal_history`).
const CAMERA_CUT_METRES: f32 = 25.;

/// Review knobs for timing and shots in one build (#1719): what the shipped frame draws unless a
/// review asks otherwise ([`FrameRenderer::review`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Review {
    /// The grass field (#1760) and the meadow kit's flower cards are drawn
    /// ([`crate::nature::is_grass`]).
    pub grass: bool,
    /// The coarsest level settled nature casts into each sun cascade ([`SHADOW_LEVEL_FLOORS`]).
    pub shadow_floors: [usize; MAX_CASCADES],
    /// Light shafts at this resolution instead of the preset's.
    pub shafts: Option<LightShafts>,
    /// Ambient occlusion at this quality (`Some(None)` off) instead of the preset's.
    pub occlusion: Option<Option<AmbientOcclusionQuality>>,
    /// Water reflections at this scale, plane count and level bias instead of the preset's.
    pub reflections: Option<(f32, u32, u32)>,
    /// Leaves lit through from behind instead of as the preset says.
    pub backlight: Option<bool>,
    /// Dressed figures draw their authored levels of detail (#1735); off draws them at lod0 with
    /// the runtime levels (#1709), the frame before.
    pub figure_lods: bool,
    /// Kit stone's detail normals and moss (#1745) drawn.
    pub surface_detail: bool,
    /// Trees' and bushes' crown volume (render-engine #342, #1791) drawn.
    pub crown: bool,
    /// The meadow and old-growth kits' placements in this x, z rectangle (metres: min x, min z,
    /// max x, max z) are left out: an area's ground cover before its art pass (#1750).
    pub hidden: Option<[f32; 4]>,
    /// These mist areas instead of Greyhaven's (`content/greyhaven/mist.json`): an area's mist
    /// before its art pass (#1750).
    pub mist: Option<&'static [mmorpg_presentation::mist::Area]>,
    /// Temporal anti-aliasing (`Some(true)`) or 4× MSAA (`Some(false)`) instead of the
    /// player's choice (#1791).
    pub taa: Option<bool>,
    /// The ambient life (#1698) drawn, and lit by the scene's lights (#1759); unlit draws it
    /// as before #1759.
    pub life: bool,
    pub life_lit: bool,
    /// The weather drawn instead of the zone's (#1306), by name.
    pub weather: Option<&'static str>,
}

impl Review {
    /// The shipped frame.
    pub const SHIPPED: Self = Self {
        grass: true,
        shadow_floors: SHADOW_LEVEL_FLOORS,
        shafts: None,
        occlusion: None,
        reflections: None,
        backlight: None,
        figure_lods: true,
        surface_detail: true,
        crown: true,
        hidden: None,
        mist: None,
        taa: None,
        life: true,
        life_lit: true,
        weather: None,
    };
}

/// The `greyhaven-nature` library, uploaded once: its textures, then per entry, per level, its
/// primitives. It fills in library order, all at once or a few items per frame
/// ([`FrameRenderer::preload`]), and is drawn only once `complete`.
#[derive(Default)]
struct NatureGpu {
    textures: Vec<TextureId>,
    levels: Vec<Vec<Vec<NaturePart>>>,
    complete: bool,
    decoder: crate::nature::Decoder,
    streamed: FxHashMap<(usize, usize), Vec<NaturePart>>,
    waiting: FxHashMap<(usize, usize), usize>,
    /// The preset's foliage look its plants' materials have.
    look: FoliageLook,
}

/// What the graphics preset turns on for foliage (#1705): wind, backlit leaves and
/// alpha-to-coverage edges.
/// A review look (#1722) adds its colour shifts.
#[derive(Clone, Copy, Debug, PartialEq)]
struct FoliageLook {
    wind: bool,
    backlight: bool,
    coverage: bool,
    /// Leaf cards with bent normals keep them on their back faces; off only for review's
    /// before shots.
    normals: bool,
    /// The review look's leaves, then its wood and rock (#1722); Greyhaven's are identity.
    leaves: mmorpg_presentation::look::Material,
    wood_and_rock: mmorpg_presentation::look::Material,
    /// Kit stone keeps its detail normals and moss (#1745); off only for review's before shots.
    surface_detail: bool,
    /// Trees' and bushes' leaves shade by their crown (render-engine #342, #1791,
    /// `crate::nature::Part::crown`); off only for review's before shots.
    crown: bool,
}

impl Default for FoliageLook {
    /// `high`'s, as the frame draws until a preset is applied.
    fn default() -> Self {
        Self::of(mmorpg_presentation::quality::GraphicsQuality::High.preset())
    }
}

impl FoliageLook {
    /// Before phase 1: still, unlit through, cut out hard, back faces flipped.
    const NONE: Self = Self {
        wind: false,
        backlight: false,
        coverage: false,
        normals: false,
        leaves: NO_SHIFT,
        wood_and_rock: NO_SHIFT,
        surface_detail: true,
        crown: false,
    };

    fn of(preset: &mmorpg_presentation::quality::QualityPreset) -> Self {
        Self {
            wind: preset.foliage_wind,
            backlight: preset.backlit_leaves,
            coverage: preset.alpha_to_coverage,
            normals: true,
            leaves: NO_SHIFT,
            wood_and_rock: NO_SHIFT,
            surface_detail: true,
            crown: true,
        }
    }
}

/// No colour shift: Greyhaven's own materials.
const NO_SHIFT: mmorpg_presentation::look::Material = mmorpg_presentation::look::Material {
    tint: [1.; 3],
    roughness: None,
    backlight: 1.,
};

/// `base` with a review look's colour `shift` (#1722): its linear base colour tinted, its
/// roughness replaced.
fn shifted(
    base: &StandardMaterial,
    shift: &mmorpg_presentation::look::Material,
) -> StandardMaterial {
    let [r, g, b] = shift.tint;
    StandardMaterial {
        base_color: base.base_color * Vec4::new(r, g, b, 1.),
        perceptual_roughness: shift.roughness.unwrap_or(base.perceptual_roughness),
        ..*base
    }
}

/// A plant part's material in a foliage `look` (#1705, `mmorpg_presentation::foliage`): the
/// whole plant bends in the wind from its origin, its leaves flutter, let the light through,
/// keep their authored normals on back faces and anti-alias their masked edges by coverage.
/// A review look (#1722) shifts the leaves' colour, roughness and light through and the other
/// parts' colour (trunks, roots, rocks); every other part keeps `base`.
fn foliage_material(
    base: &StandardMaterial,
    plant: Option<crate::nature::Plant>,
    look: FoliageLook,
) -> StandardMaterial {
    use mmorpg_presentation::foliage;
    use render_engine::{
        material::{BackFaceNormals, Translucency},
        wind::{FoliageWind, WindWeights},
    };
    let Some(plant) = plant else {
        let mut material = shifted(base, &look.wood_and_rock);
        if !look.surface_detail {
            material.detail_normal = None;
            material.moss = None;
        }
        if !look.crown {
            material.foliage_volume = None;
        }
        return material;
    };
    let mut material = shifted(
        base,
        if plant.leaves {
            &look.leaves
        } else {
            &look.wood_and_rock
        },
    );
    if !look.crown {
        material.foliage_volume = None;
    }
    if look.wind {
        let wind = foliage::plant_wind(plant.kind, plant.height, plant.leaves);
        material.wind = Some(FoliageWind {
            sway: wind.sway,
            height: wind.height,
            branch: wind.branch,
            flutter: wind.flutter,
            weights: if plant.vertex_weights {
                WindWeights::VertexColor
            } else {
                WindWeights::Height
            },
        });
    }
    if plant.leaves {
        if look.normals && plant.bent_normals {
            material.back_face_normals = BackFaceNormals::Keep;
        }
        if look.backlight
            && let Some(light) = foliage::backlight(plant.kind)
        {
            material.translucency = Some(Translucency {
                diffuse_transmission: (light.diffuse_transmission * look.leaves.backlight).min(1.),
                thickness: light.thickness,
                forward_scatter: light.forward_scatter * look.leaves.backlight,
                forward_scatter_exponent: light.forward_scatter_exponent,
            });
        }
        if look.coverage && matches!(material.alpha_mode, AlphaMode::Mask(_)) {
            material.alpha_mode = AlphaMode::AlphaToCoverage;
        }
    }
    material
}

/// One material of each kind Greyhaven's kits draw with (#1758, render-engine #322), for the
/// warm-up before the first frame. A pipeline is chosen by a material's alpha mode,
/// double-sidedness and wind, not by its textures or surface detail (detail normals, moss and
/// wetness are branches of one lit shader), so one stands for each kind: kit stone (the ruins'
/// and the shrine's, with their detail) and the opaque ground, the ground's masked overlays,
/// translucent surfaces, double-sided cards, the nature kits' wood and leaves in the preset's
/// foliage `look`, and the garments and monsters' textured layers. Water and the skinned figures
/// are [`FrameRenderer::kit_warmup`]'s flags.
fn kit_materials(look: FoliageLook) -> [StandardMaterial; 7] {
    use crate::nature::Plant;
    use mmorpg_presentation::foliage::PlantKind;
    let draw = |opacity: f32, double_sided: bool| DrawMaterial {
        color: [0.5; 3],
        emissive: [0.; 3],
        opacity,
        unlit: false,
        double_sided,
        ground: None,
        texture: None,
        water: None,
    };
    let stone = standard_material(&draw(1., false));
    let overlay = StandardMaterial {
        alpha_mode: AlphaMode::Mask(mmorpg_presentation::ground::MASK_CUTOFF),
        ..stone
    };
    let leaf = StandardMaterial {
        alpha_mode: AlphaMode::Mask(mmorpg_presentation::ground::MASK_CUTOFF),
        double_sided: true,
        ..stone
    };
    let plant = |leaves: bool| Plant {
        kind: PlantKind::Tree,
        height: 8.,
        leaves,
        bent_normals: leaves,
        vertex_weights: false,
    };
    [
        stone,
        overlay,
        standard_material(&draw(0.5, false)),
        standard_material(&draw(1., true)),
        foliage_material(&stone, Some(plant(false)), look),
        foliage_material(&leaf, Some(plant(true)), look),
        foliage_material(&leaf, None, look),
    ]
}
/// A drawn tree or rock level's identity among the frame's nature draws (#728): its entry,
/// level, placement, dissolve state and colour variation.
type NatureKey = (usize, usize, [u32; 16], u32, i8);

/// A nature draw's tint and dither fade (render-engine #277): its colour variation in percent
/// (#1675) as a grey tint; settled whole, incoming at its share `t` of pixels, outgoing (`-t`)
/// at `t − 1`, exactly the pixels the incoming level leaves.
fn nature_appearance(draw: &crate::world::NatureDraw) -> Appearance {
    let factor = 1. + f32::from(draw.tint) / 100.;
    Appearance {
        tint: Vec3::splat(factor),
        fade: if draw.fade >= 1. {
            1.
        } else if draw.fade > 0. {
            draw.fade
        } else {
            -draw.fade - 1.
        },
    }
}

fn nature_key(draw: &crate::world::NatureDraw) -> NatureKey {
    (
        draw.entry,
        draw.level,
        draw.model.map(f32::to_bits),
        draw.fade.to_bits(),
        draw.tint,
    )
}

/// The retained instances of the nature draws sharing one [`NatureKey`], one group per draw.
#[derive(Default)]
struct RetainedNature {
    groups: Vec<Vec<InstanceId>>,
    /// How many groups this frame drew.
    used: usize,
}

/// How long a frame goes on decoding streamed textures and levels; one already begun ends later.
const STREAM_SLICE: std::time::Duration = std::time::Duration::from_millis(8);

/// Whether an upload spread over frames has used up this frame's share.
fn past(deadline: Option<web_time::Instant>) -> bool {
    deadline.is_some_and(|deadline| web_time::Instant::now() >= deadline)
}

impl NatureGpu {
    /// Uploads the rest of the library, stopping at `deadline`; true once all of it is resident.
    fn upload(&mut self, world: &mut World, deadline: Option<web_time::Instant>) -> bool {
        if self.complete {
            return true;
        }
        let library = crate::nature::library();
        for texture in &library.textures[self.textures.len()..] {
            if past(deadline) {
                return false;
            }
            self.textures.push(world.add_texture(texture));
        }
        let textures = &self.textures;
        for (entry, levels) in library.levels.iter().enumerate() {
            if self.levels.len() == entry {
                self.levels.push(Vec::new());
            }
            let uploaded = &mut self.levels[entry];
            for (level, parts) in levels.iter().enumerate() {
                if uploaded.len() == level {
                    uploaded.push(Vec::new());
                }
                let uploaded = &mut uploaded[level];
                let training = crate::nature::is_training_part(entry, level);
                for part in &parts[uploaded.len()..] {
                    if past(deadline) {
                        return false;
                    }
                    uploaded.push(Self::part(world, textures, part, training, self.look));
                }
            }
        }
        for (entry, levels) in self.levels.iter().enumerate() {
            if crate::nature::is_fort(entry) {
                if let Some((coarsest, finer)) = levels.split_last() {
                    for fine in finer {
                        Self::link_to_proxy(world, fine, coarsest);
                    }
                }
                continue;
            }
            for pair in levels.windows(2) {
                Self::link(world, &pair[0], &pair[1]);
            }
        }
        self.complete = true;
        true
    }

    /// Declares `coarse` the next level of `fine` for the water reflections' mirrored views
    /// (#1713, render-engine #294, which draw `WaterReflections::lod_bias` levels coarser than
    /// the camera): part by part at the same index, as the levels' primitives follow one another
    /// by material (bark, leaf core, leaf cards). A part the coarser level lacks is dropped
    /// there; one whose counterpart looks different (an impostor's atlas) keeps its own level
    /// in the mirror. Looks compare the glTF materials' base-colour texture and alpha mode.
    fn link(world: &mut World, fine: &[NaturePart], coarse: &[NaturePart]) {
        for (index, part) in fine.iter().enumerate() {
            let look = |part: &NaturePart| (part.base.base_color_texture, part.base.alpha_mode);
            let link = match coarse.get(index) {
                Some(next) if look(next) == look(part) => CoarserLevel::Mesh(next.mesh),
                Some(_) => continue,
                None => CoarserLevel::Dropped,
            };
            world.set_coarser_level(part.mesh, Some(link));
        }
    }

    /// The authored fort's pieces (#1742) reflect as their coarsest level, their shadow and
    /// reflection proxy, whatever level the camera draws: each part of a finer level links to
    /// the proxy's part of the same material ([`Self::stand_in`]), and a detail the proxy lacks
    /// (iron, glass, banners) is dropped there.
    fn link_to_proxy(world: &mut World, fine: &[NaturePart], proxy: &[NaturePart]) {
        for part in fine {
            let link = Self::stand_in(part, proxy).map_or(CoarserLevel::Dropped, |stand_in| {
                CoarserLevel::Mesh(stand_in.mesh)
            });
            world.set_coarser_level(part.mesh, Some(link));
        }
    }

    /// The part of a fort piece's `proxy` level drawn with `part`'s material (its base colour
    /// and texture): each level joins the piece's objects by material, in one order.
    fn stand_in<'a>(part: &NaturePart, proxy: &'a [NaturePart]) -> Option<&'a NaturePart> {
        proxy.iter().find(|p| {
            p.base.base_color_texture == part.base.base_color_texture
                && p.base.base_color == part.base.base_color
        })
    }

    /// An entry level's uploaded parts, bundled or streamed.
    fn level(&self, entry: usize, level: usize) -> Option<&[NaturePart]> {
        self.levels
            .get(entry)
            .and_then(|levels| levels.get(level))
            .or_else(|| self.streamed.get(&(entry, level)))
            .map(Vec::as_slice)
    }

    fn part(
        world: &mut World,
        textures: &[TextureId],
        part: &crate::nature::Part,
        training: bool,
        look: FoliageLook,
    ) -> NaturePart {
        let texture = |slot: Option<usize>| slot.map(|i| textures[i]);
        let base = StandardMaterial {
            base_color_texture: texture(part.textures.base_color),
            // A tangent-space map needs the mesh's tangents; an object-space one, a level baked
            // from full detail (#1791), none.
            normal_map_texture: part
                .textures
                .normal
                .filter(|_| {
                    !part.mesh.tangents.is_empty()
                        || part.material.normal_map_space == NormalMapSpace::Object
                })
                .map(|i| textures[i]),
            metallic_roughness_texture: texture(part.textures.metallic_roughness),
            occlusion_texture: texture(part.textures.occlusion),
            // Its tree's or bush's crown (render-engine #342, #1791).
            foliage_volume: part.crown,
            // A kit's surface detail (#1745): its tiling detail normal map at the entry's
            // repeat; its moss is already in the material.
            detail_normal: part.textures.detail_normal.map(|detail| {
                render_engine::material::DetailNormal {
                    texture: textures[detail.texture],
                    uv_scale: detail.uv_scale,
                    strength: detail.strength,
                    fade_start: detail.fade_start,
                    fade_end: detail.fade_end,
                }
            }),
            ..part.material
        };
        NaturePart {
            mesh: world.add_mesh(&part.mesh),
            material: world.add_material(&foliage_material(&base, part.plant, look)),
            base,
            plant: part.plant,
            overlay: part.overlay,
            kind: {
                let masked = matches!(part.material.alpha_mode, AlphaMode::Mask(_));
                let texture = part.textures.base_color;
                (masked, texture.is_some(), texture.filter(|_| masked))
            },
            training_mesh: training.then(|| {
                let vertices = part
                    .mesh
                    .positions
                    .iter()
                    .map(|p| three_d_core::Vec3::new(p.x, p.y, p.z))
                    .collect();
                let mesh = Mesh::new(vertices, part.mesh.indices.clone())
                    .expect("the authored training mesh has valid triangles");
                let cull = if part.material.double_sided {
                    CullMode::None
                } else {
                    CullMode::Back
                };
                Box::new((mesh, cull))
            }),
        }
    }

    /// The closest missing entry levels in view. First draw an object's own coarsest level,
    /// then refine it when its desired level arrives. Only a handful of new requests are allowed per
    /// frame, even when the camera travels across the whole zone, and no decode of a texture or a
    /// level starts after the first [`STREAM_SLICE`] (#1919).
    fn stream(&mut self, world: &mut World, frame: &WorldFrame, entering: bool) -> bool {
        let arrivals = crate::bundled::arrivals();
        let mut candidates = crate::nature::NearestLevels::default();
        let mut near_ready = true;
        for draw in &frame.nature {
            let dx = draw.model[12] - frame.eye[0];
            let dz = draw.model[14] - frame.eye[2];
            let distance = dx * dx + dz * dz;
            let local = frame.art_area.is_none_or(|[min, max]| {
                draw.model[12] >= min[0]
                    && draw.model[12] <= max[0]
                    && draw.model[14] >= min[1]
                    && draw.model[14] <= max[1]
            });
            let nearest = distance <= (mmorpg_presentation::GROUP_ENTRY_METRES as f32).powi(2);
            if entering && (!local || !crate::world::entry_art_in_view([dx, dz], frame.forward))
                || !entering && !nearest && !local
            {
                continue;
            }
            let Some(coarse) = crate::nature::level_count(draw.entry).checked_sub(1) else {
                continue;
            };
            let level = if !entering && self.streamed.contains_key(&(draw.entry, coarse)) {
                draw.level
            } else {
                coarse
            };
            let key = (draw.entry, level);
            if self.streamed.contains_key(&key) {
                continue;
            }
            if nearest && level == coarse {
                near_ready = false;
            }
            if self.waiting.get(&key) != Some(&arrivals) {
                candidates.consider(key, distance);
            }
        }
        let slice = Some(web_time::Instant::now() + STREAM_SLICE);
        for key in candidates.keys() {
            let mut ahead = self.decoder.texture_ahead(key.0, key.1);
            while ahead && !past(slice) {
                ahead = self.decoder.texture_ahead(key.0, key.1);
            }
            let parts = if ahead {
                None
            } else {
                self.decoder.level(key.0, key.1)
            };
            for texture in &self.decoder.textures()[self.textures.len()..] {
                self.textures.push(world.add_texture(texture));
            }
            // The next frame goes on with this level.
            if ahead {
                break;
            }
            if let Some(parts) = parts {
                let training = crate::nature::is_training_part(key.0, key.1);
                self.streamed.insert(
                    key,
                    parts
                        .iter()
                        .map(|part| Self::part(world, &self.textures, part, training, self.look))
                        .collect(),
                );
                self.waiting.remove(&key);
                // Link it with its streamed neighbours for the reflections (#1713), a fort
                // piece's levels with their proxy (#1742).
                let (entry, level) = key;
                if crate::nature::is_fort(entry) {
                    let last = crate::nature::level_count(entry) - 1;
                    if let Some(proxy) = self.level(entry, last) {
                        for fine in (0..last).filter_map(|fine| self.level(entry, fine)) {
                            Self::link_to_proxy(world, fine, proxy);
                        }
                    }
                    if past(slice) {
                        break;
                    }
                    continue;
                }
                for (fine, coarse) in [
                    (level.checked_sub(1), Some(level)),
                    (Some(level), Some(level + 1)),
                ] {
                    if let (Some(fine), Some(coarse)) = (
                        fine.and_then(|fine| self.level(entry, fine)),
                        coarse.and_then(|coarse| self.level(entry, coarse)),
                    ) {
                        Self::link(world, fine, coarse);
                    }
                }
                if past(slice) {
                    break;
                }
                continue;
            }
            self.waiting.insert(key, arrivals);
        }
        near_ready
    }

    fn parts(&self, draw: &crate::world::NatureDraw) -> Option<&[NaturePart]> {
        self.level(draw.entry, draw.level)
    }

    /// How part `index` of a settled `draw` casts (#1709): into each cascade whose
    /// [`SHADOW_LEVEL_FLOORS`] is coarser than the drawn level, the same part of that level,
    /// when resident. A masked part that level lacks casts only into the cascades before it.
    /// A fort piece (#1742) casts its coarsest level, its proxy, there instead, by material, and
    /// a detail the proxy lacks casts only into the cascades before it.
    fn shadow(
        &self,
        draw: &crate::world::NatureDraw,
        parts: &[NaturePart],
        index: usize,
        floors: [usize; MAX_CASCADES],
    ) -> ShadowCasting {
        let part = &parts[index];
        if crate::nature::is_fort(draw.entry) {
            let mut shadow = ShadowCasting::ALL;
            let proxy = crate::nature::level_count(draw.entry).saturating_sub(1);
            let Some(coarse) = self.level(draw.entry, proxy).filter(|_| draw.level < proxy) else {
                return shadow;
            };
            for (cascade, floor) in floors.into_iter().enumerate() {
                if floor <= draw.level {
                    continue;
                }
                match Self::stand_in(part, coarse) {
                    Some(stand_in) => shadow.proxies[cascade] = Some(stand_in.mesh),
                    None => {
                        shadow.sun_cascades = cascade as u8;
                        break;
                    }
                }
            }
            return shadow;
        }
        let same = |p: &&NaturePart| p.kind == part.kind && p.overlay == part.overlay;
        let mut shadow = ShadowCasting::ALL;
        let last = crate::nature::level_count(draw.entry).saturating_sub(1);
        // The same kind's rank among the drawn level's parts, to pair repeated kinds in order.
        let rank = parts[..index].iter().filter(same).count();
        for (cascade, floor) in floors.into_iter().enumerate() {
            let floor = floor.min(last);
            if floor <= draw.level {
                continue;
            }
            let Some(coarse) = self.level(draw.entry, floor) else {
                continue;
            };
            match coarse.iter().filter(same).nth(rank) {
                Some(stand_in) => shadow.proxies[cascade] = Some(stand_in.mesh),
                None if part.kind.0 => {
                    shadow.sun_cascades = cascade as u8;
                    break;
                }
                None => {}
            }
        }
        shadow
    }

    /// The instances of one drawn tree or rock level, tinted and, while it cross-fades,
    /// dithered ([`nature_appearance`]). A settled level casts its coarser stand-ins
    /// ([`Self::shadow`]).
    fn instances(
        &self,
        draw: &crate::world::NatureDraw,
        floors: [usize; MAX_CASCADES],
        out: &mut Vec<Instance>,
    ) {
        let Some(parts) = self.parts(draw) else {
            return;
        };
        let world_from_local = Mat4::from_cols_array(&draw.model);
        let appearance = nature_appearance(draw);
        for (index, part) in parts.iter().enumerate() {
            // A layered surface's overlay (#732) covers only a settled level.
            if part.overlay && draw.fade < 1. {
                continue;
            }
            let shadow = if draw.fade >= 1. {
                self.shadow(draw, parts, index, floors)
            } else {
                ShadowCasting::ALL
            };
            out.push(Instance {
                mesh: part.mesh,
                material: part.material,
                world_from_local,
                skin: None,
                shadow,
                appearance,
                // Retained: the viewport remembers where it last drew them.
                previous_world_from_local: None,
            });
        }
    }

    /// Gives every uploaded plant part the preset's foliage `look` (#1705), once per change.
    fn restyle(&mut self, world: &mut World, look: FoliageLook) {
        if look == self.look {
            return;
        }
        // Rocks change only with a review look's wood and rock shift (#1722), or kit stone's
        // surface detail switched for review (#1745); the old-growth trees, no plants, with
        // their crown (#1791).
        let rocks = look.wood_and_rock != self.look.wood_and_rock
            || look.surface_detail != self.look.surface_detail
            || look.crown != self.look.crown;
        self.look = look;
        let parts = self
            .levels
            .iter()
            .flatten()
            .flatten()
            .chain(self.streamed.values().flatten());
        for part in parts.filter(|part| rocks || part.plant.is_some()) {
            world.set_material(
                part.material,
                &foliage_material(&part.base, part.plant, look),
            );
        }
    }
}

pub(super) struct FrameRenderer {
    renderer: Renderer,
    /// Where the renderer's pipeline cache is stored (#1837); None without one.
    pipeline_cache_file: Option<super::pipeline_cache::PipelineCacheFile>,
    world: World,
    /// The GPU particle effects (#769); independent of camera visibility and zone gameplay.
    effects: Effects,
    nature: NatureGpu,
    /// The ground layer textures (#525), uploaded with the first ground material.
    ground: GroundGpu,
    /// Imported animals' base-colour textures (#1001) by `DrawTexture::id`, uploaded once.
    textures: FxHashMap<u32, (TextureId, Weak<TextureData>)>,
    viewport: Viewport,
    /// The graphics preset's shadow profile resolved for this device (render-engine #202,
    /// #1383); `High` keeps the scene as built.
    quality: ResolvedQuality,
    /// Whether campfire smoke and mist and the ambient life are simulated (the preset's
    /// ambient particles).
    ambient_particles: bool,
    /// The preset's ambient occlusion and bloom (#1698) ...
    post: Post,
    /// ... as the viewport has them; `None` until first applied.
    post_applied: Option<Post>,
    /// #1698's effects are drawn: ambient occlusion, bloom, the fog's sun glow and the ambient
    /// life. Off only for review's before shots.
    phase0: bool,
    /// The render plan's phase 3 is drawn (#1713): the ground mist ([`height_fog`]), its light
    /// shafts and nature one level coarser in the water reflections. Off only for review's before
    /// shots.
    phase3: bool,
    /// Water v2 is drawn (#1530); off only for review's before shots.
    water_v2: bool,
    /// Review knobs (#1719); [`Review::SHIPPED`] but for review timings and shots.
    review: Review,
    /// The preset's foliage look, wind and colour grade (#1705) ...
    foliage: FoliageLook,
    color_grading: bool,
    /// ... drawn; off only for review's before shots.
    phase1: bool,
    /// The look drawn: the zone's (#1727, #2102), or a review look (#1722); never the player's
    /// settings.
    look: mmorpg_presentation::look::Look,
    /// The drawn zone's look (#2102), and whether a review look replaces it.
    zone_look: &'static mmorpg_presentation::look::Look,
    review_look: bool,
    /// The viewport draws local reflections on water (render-engine#228).
    water_reflections: Option<WaterReflections>,
    /// The grass field's tiles the world holds, by terrain tile index (#1760) ...
    grass: FxHashMap<usize, (Arc<mmorpg_presentation::grass::FieldTile>, GrassTileId)>,
    /// ... and the preset's view of it.
    grass_view: GrassView,
    /// What the last kit warm-up compiled for (#1758): the foliage look, post effects and water
    /// reflections it saw. Another warms up again.
    warmed: Option<(FoliageLook, Option<Post>, Option<WaterReflections>)>,
    /// The dynamic render scale's controller and GPU timer while the player asks for it.
    auto_scale: Option<(RenderScaleController, Option<GpuFrameTimer>)>,
    /// The player's anti-aliasing: temporal instead of 4× MSAA (render-engine #356, #1791).
    taa: bool,
    /// The listed draws' models the frame before and this frame, by draw, for TAA's motion
    /// vectors ([`Self::previous_model`]); empty while TAA is off.
    models: [FxHashMap<crate::world::DrawKey, Mat4>; 2],
    /// The eye the frame before: TAA's history starts over after a camera cut.
    eye: Option<Vec3>,
    meshes: FxHashMap<crate::world::ResourceKey, CachedMesh>,
    materials: FxHashMap<MaterialKey, CachedMaterial>,
    /// Joint palettes by figure.
    skins: FxHashMap<crate::world::DrawKey, CachedSkin>,
    /// A palette converted for upload; the allocation is kept across frames.
    palette: Vec<Mat4>,
    batches: FxHashMap<usize, CachedBatch>,
    /// The drawn trees and rocks, retained in the world while drawn (#728).
    nature_drawn: FxHashMap<NatureKey, RetainedNature>,
    /// Scratch space for one nature draw's instances; the allocation is kept across frames.
    nature_scratch: Vec<Instance>,
    training_drawn: Vec<(mmorpg_core::CreatureId, crate::world::NatureDraw)>,
    /// The spells' glowing shapes: one mesh rewritten each frame that has any, and its material.
    glow: Option<(MeshId, MaterialId, MeshData)>,
    /// The closed sky of a rainy frame ([`Self::push_dome`]) and its directions and triangles.
    dome: Option<(MeshId, MaterialId)>,
    dome_shape: Option<(Vec<[f32; 3]>, Vec<u32>)>,
    /// This frame's listed (not retained) instances; the allocation is kept across frames.
    instances: Vec<Instance>,
    /// The last frame's CPU spans and work counts (#692).
    #[cfg(test)]
    profile: super::profile::FrameProfile,
    /// GPU pass timing, once enabled (#692).
    #[cfg(test)]
    gpu_timer: Option<super::profile::GpuTimer>,
    #[cfg(test)]
    particle_timer: Option<super::profile::GpuTimer>,
    #[cfg(test)]
    particle_step_timed: bool,
}

impl FrameRenderer {
    /// A renderer without a pipeline cache: the browser's WebGPU page.
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        format: wgpu::TextureFormat,
        size: [u32; 2],
    ) -> Self {
        Self::with_pipeline_cache(device, queue, format, size, None)
    }

    /// [`Self::new`] creating every pipeline through `cache` (#1837, render-engine#391), whose
    /// data is stored in its file after the warm-up and on [`Self::save_pipeline_cache`].
    pub fn with_pipeline_cache(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        format: wgpu::TextureFormat,
        [width, height]: [u32; 2],
        cache: Option<(
            wgpu::PipelineCache,
            super::pipeline_cache::PipelineCacheFile,
        )>,
    ) -> Self {
        let (cache, pipeline_cache_file) = cache.unzip();
        let renderer = Renderer::with_pipeline_cache(device, queue, format, cache);
        // In the browser the kits' pipelines compile in the background (render-engine #322,
        // #1758): a draw whose pipeline is not ready yet is skipped, and the page holds its
        // loading state until none is compiling ([`Self::pipelines_compiling`]). Natively this
        // changes nothing.
        renderer.set_async_pipelines(cfg!(target_arch = "wasm32"));
        let mut world = World::new(&renderer);
        // Greyhaven's grass (#1760): its tiles come and go with the frames' `grass`.
        world.set_grass_species(&grass_species());
        // Until a preset is applied it draws as `high` does, its texture filtering included.
        world.set_texture_anisotropy(u16::from(
            mmorpg_presentation::quality::GraphicsQuality::High
                .preset()
                .texture_anisotropy,
        ));
        // Clustered light assignment where the device supports it, the per-fragment loop
        // otherwise (render-engine#94, #725): each fragment shades only its cluster's point
        // lights instead of all of Greyhaven's lamps and campfires.
        let mut viewport = Viewport::new(&renderer, width, height);
        let quality = QualityProfile::High.resolve(&renderer.capabilities());
        // High's local reflections on water (#1530); `set_quality` keeps them to the profile.
        viewport.set_water_reflections(&renderer, water_reflections(QualityProfile::High));
        // Greyhaven's look (#1727) from the first frame: its light, grade, post effects and
        // the nature library's and ground's colour shifts.
        let greyhaven = mmorpg_presentation::look::Look::greyhaven();
        let mut frame = Self {
            renderer,
            pipeline_cache_file,
            world,
            effects: Effects::default(),
            nature: NatureGpu::default(),
            ground: GroundGpu::default(),
            textures: FxHashMap::default(),
            viewport,
            quality,
            ambient_particles: true,
            post: Post::of(mmorpg_presentation::quality::GraphicsQuality::High.preset()),
            post_applied: None,
            phase0: true,
            phase3: true,
            water_v2: true,
            review: Review::SHIPPED,
            foliage: FoliageLook {
                leaves: greyhaven.foliage,
                wood_and_rock: greyhaven.wood_and_rock,
                ..FoliageLook::default()
            },
            color_grading: true,
            phase1: true,
            look: greyhaven.clone(),
            zone_look: greyhaven,
            review_look: false,
            water_reflections: water_reflections(QualityProfile::High),
            grass: FxHashMap::default(),
            grass_view: GrassView::HIGH,
            warmed: None,
            auto_scale: None,
            taa: false,
            models: Default::default(),
            eye: None,
            meshes: FxHashMap::default(),
            materials: FxHashMap::default(),
            skins: FxHashMap::default(),
            palette: Vec::new(),
            batches: FxHashMap::default(),
            nature_drawn: FxHashMap::default(),
            nature_scratch: Vec::new(),
            training_drawn: Vec::new(),
            glow: None,
            dome: None,
            dome_shape: None,
            instances: Vec::new(),
            #[cfg(test)]
            profile: Default::default(),
            #[cfg(test)]
            gpu_timer: None,
            #[cfg(test)]
            particle_timer: None,
            #[cfg(test)]
            particle_step_timed: false,
        };
        // Review only (#1722, #1727): `MMORPG_LOOK=<name>` (`look::NAMES`: painterly, grounded,
        // storybook, blend-painterly, blend-grounded; or `base`, the look before #1727) draws
        // that art-direction look instead of Greyhaven's; never a setting.
        if let Some(name) = std::env::var("MMORPG_LOOK")
            .ok()
            .filter(|name| !name.is_empty())
        {
            let look = mmorpg_presentation::look::Look::named(&name);
            if look.is_none() {
                eprintln!("MMORPG_LOOK: no look {name:?}");
            }
            frame.set_look(look);
        }
        // Until a preset is applied it draws as `high` does, its ambient occlusion and bloom too.
        frame.apply_post();
        frame.apply_foliage();
        frame.warm_up();
        frame
    }

    /// The pipeline variants the zone draws with (#1758): what the world holds, the kits'
    /// materials ([`kit_materials`]) in the preset's foliage look, the skinned figures
    /// (garments, residents, monsters), the water, the grass field (#1760) and the
    /// sky. In the browser these all compile in the background; the particle simulation and the
    /// underwater part would compile synchronously, holding up the GPU process, so they stay with the frame
    /// that first needs them, as do natively the particles (the first effect) and the underwater
    /// part (the first dive): on a cold driver cache, compiling all of them up front cost more
    /// than the frames it spared.
    fn kit_warmup(&self) -> Warmup {
        Warmup {
            skinned: true,
            water: true,
            sky: true,
            // The grass field (#1760) draws at every preset, before its first tile arrives: with
            // a cold shader cache the WebGPU page's first grass frame stalled for seconds.
            grass: true,
            ..Warmup::of(&self.world)
        }
        .materials(&kit_materials(self.foliage))
    }

    /// Compiles the zone's pipeline variants ([`Self::kit_warmup`]) for the viewport's post
    /// effects and water reflections, before a frame draws with them (#1758): natively here,
    /// in the browser started in the background. Again only once the foliage look, post
    /// effects or reflections changed; render-engine skips what is compiled already.
    fn warm_up(&mut self) {
        let key = (self.foliage, self.post_applied, self.water_reflections);
        if self.warmed == Some(key) {
            return;
        }
        self.warmed = Some(key);
        // The load graph (#1810): one warm-up compiles every family the zone draws with.
        use mmorpg_presentation::load_graph::NodeState;
        const FAMILIES: [&str; 6] = [
            "pipeline:static",
            "pipeline:batched",
            "pipeline:skinned",
            "pipeline:terrain",
            "pipeline:water",
            "pipeline:grass",
        ];
        for family in FAMILIES {
            crate::load_graph::report(family, NodeState::Fetching, 0);
        }
        self.renderer.warm_up(&self.viewport, &self.kit_warmup());
        for family in FAMILIES {
            crate::load_graph::report(family, NodeState::Warmed, 0);
        }
        // What the warm-up compiled goes to the pipeline cache's file at once (#1837).
        self.save_pipeline_cache();
    }

    /// Stores the pipeline cache's data in its file (#1837): after the warm-up and on exit.
    /// Nothing without a cache; a failed write is reported and the next launch compiles anew.
    pub(super) fn save_pipeline_cache(&self) {
        let (Some(file), Some(cache)) = (&self.pipeline_cache_file, self.renderer.pipeline_cache())
        else {
            return;
        };
        if let Err(error) = file.write(cache) {
            eprintln!(
                "pipeline cache not written to {}: {error}",
                file.path().display()
            );
        }
    }

    /// Pipelines still compiling in the background (#1758); always 0 natively.
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    pub(super) fn pipelines_compiling(&self) -> usize {
        self.renderer.pipelines_compiling()
    }

    /// How the viewport assigns point lights to fragments: clustered, or per fragment on a
    /// device without the clustered path's storage buffers (#725).
    #[cfg(test)]
    pub(super) fn light_assignment(&self) -> render_engine::renderer::LightAssignment {
        self.viewport.light_assignment()
    }

    /// What render-engine's last `prepare` did, for the browser page.
    #[cfg(target_arch = "wasm32")]
    pub(super) fn prepare_work(&self) -> render_engine::renderer::PrepareWork {
        self.viewport.work()
    }

    #[cfg(test)]
    pub(super) fn profile(&self) -> super::profile::FrameProfile {
        self.profile
    }

    /// Writes timestamps around each pass from the next frame on; the device needs
    /// `TIMESTAMP_QUERY`.
    #[cfg(test)]
    pub(super) fn enable_gpu_timing(&mut self, device: &wgpu::Device) {
        self.gpu_timer = Some(super::profile::GpuTimer::new(device, 64));
        self.particle_timer = Some(super::profile::GpuTimer::particle(device));
    }

    /// The last submitted frame's GPU time per pass, in milliseconds.
    #[cfg(test)]
    pub(super) fn gpu_passes(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) -> Result<Option<Vec<(&'static str, f64)>>, ClientError> {
        let mut passes = self
            .gpu_timer
            .as_ref()
            .map(|timer| timer.read(device, queue))
            .transpose()?;
        if self.particle_step_timed
            && let (Some(passes), Some(timer)) = (&mut passes, &self.particle_timer)
        {
            passes.splice(0..0, timer.read(device, queue)?);
        }
        Ok(passes)
    }

    #[cfg(test)]
    pub(super) fn environment_emitter_count(&self) -> usize {
        self.effects.environment_emitters()
    }

    #[cfg(test)]
    pub(super) fn spell_emitter_count(&self) -> usize {
        self.effects.spell_emitters()
    }

    /// Every live emitter and its particles alive after the last step (a GPU readback).
    #[cfg(test)]
    pub(super) async fn alive_particles(&self) -> Vec<(render_engine::world::EmitterId, u32)> {
        self.world.read_alive_particles().await
    }

    /// Screenshot-only fast-forward: warm the *real GPU simulation* without redrawing all
    /// Greyhaven scenery hundreds of times on a software Vulkan adapter. The frame's impacts
    /// burst when it is rendered, not here; the weather runs up to the frame's clock (#1306).
    #[cfg(test)]
    pub(super) fn prewarm_particles(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        frame: &WorldFrame,
        steps: u32,
    ) {
        for step in (1..=steps).rev() {
            let _ = self.effects.sync(
                &mut self.world,
                &frame.particle_sites,
                self.ambient_particles,
                self.ambient_particles && self.phase0 && self.review.life,
                &[],
                frame.particle_seconds - f64::from(step) * f64::from(STEP_SECONDS),
                frame.particles_animated,
                frame.eye,
                frame.lighting.hour,
                &WeatherView {
                    weather: &frame.lighting.weather,
                    target: std::array::from_fn(|axis| {
                        frame.eye[axis] + [frame.forward[0], 0., frame.forward[1]][axis]
                    }),
                    interior: frame.lighting.interior,
                },
            );
            // One submission a step: the bursts of a step are uploaded with it.
            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("campfire screenshot warmup"),
            });
            self.world.step_particles(&mut encoder, STEP_SECONDS, None);
            queue.submit([encoder.finish()]);
        }
    }

    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    pub fn resize(&mut self, [width, height]: [u32; 2]) {
        self.viewport.resize(&self.renderer, width, height);
        if let Some((control, _)) = &mut self.auto_scale {
            control.reset();
        }
    }

    /// The graphics preset's renderer side (#1383): its shadow profile, whether ambient
    /// particles run and how many cosmetic ones spawn, its ambient occlusion and bloom
    /// (#1698), its textures' anisotropic filtering (#1676; the ground's hex-tiled reads above
    /// all), the render scale and the player's anti-aliasing (#1791). Cheap to call every
    /// frame with the same values.
    pub fn set_quality(
        &mut self,
        preset: &mmorpg_presentation::quality::QualityPreset,
        scale: super::RenderScale,
        temporal_anti_aliasing: bool,
    ) {
        // The player's anti-aliasing (#1791): render-engine's temporal anti-aliasing in place
        // of the main pass's 4× MSAA (render-engine #356), applied with the post effects.
        self.taa = temporal_anti_aliasing;
        self.world
            .set_texture_anisotropy(u16::from(preset.texture_anisotropy));
        let profile = QualityProfile::from_name(preset.shadows.name()).unwrap_or_default();
        if profile != self.quality.profile {
            self.quality = profile.resolve(&self.renderer.capabilities());
            self.apply_water();
            for degradation in &self.quality.degradations {
                eprintln!("graphics quality {}: {degradation}", profile.name());
            }
        }
        // The profile's cosmetic particle budget: the ambient life spawns a share (#1698).
        self.quality.apply_particles(&mut self.world);
        self.ambient_particles = preset.ambient_particles;
        self.post = Post::of(preset);
        self.apply_post();
        self.foliage = FoliageLook {
            leaves: self.foliage.leaves,
            wood_and_rock: self.foliage.wood_and_rock,
            ..FoliageLook::of(preset)
        };
        self.color_grading = preset.color_grading;
        self.apply_foliage();
        // The preset's grass view (#1760): how far and how densely the field grows.
        self.grass_view = grass_view(preset.grass);
        match scale {
            super::RenderScale::Fixed(scale) => {
                self.auto_scale = None;
                if (self.viewport.render_scale() - scale).abs() > f32::EPSILON {
                    self.viewport.set_render_scale(&self.renderer, scale);
                }
            }
            super::RenderScale::Auto => {
                if self.auto_scale.is_none() {
                    // Without timestamp queries the controller is never fed and holds 100 %.
                    let control = RenderScaleController::new(RenderScaleConfig::default());
                    self.viewport
                        .set_render_scale(&self.renderer, control.scale());
                    self.auto_scale = Some((control, GpuFrameTimer::new(&self.renderer)));
                }
            }
        }
        // A preset with other post effects, reflections or foliage draws with other variants.
        self.warm_up();
    }

    /// Review only (#1698): draws without ambient occlusion, bloom, the fog's sun glow and the
    /// ambient life, for before/after shots in one build. Cheap every frame.
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    pub(super) fn show_phase0(&mut self, shown: bool) {
        if shown != self.phase0 {
            self.phase0 = shown;
            self.apply_post();
        }
    }

    /// Review only (#1713): draws without the ground mist, its light shafts and the water
    /// reflections' coarser nature, for before/after shots in one build. Cheap every frame.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(super) fn show_phase3(&mut self, shown: bool) {
        if shown != self.phase3 {
            self.phase3 = shown;
            self.apply_post();
            self.apply_water();
        }
    }

    /// Review only (#1722): draws the art-direction `look` (`mmorpg_presentation::look`)
    /// instead of Greyhaven's (`Look::greyhaven`, #1727), or Greyhaven's again with `None`.
    /// Restyles the nature library's
    /// and the ground's materials, so call it on a change, not every frame.
    pub(super) fn set_look(&mut self, look: Option<mmorpg_presentation::look::Look>) {
        self.review_look = look.is_some();
        self.restyle_look(look.unwrap_or_else(|| self.zone_look.clone()));
    }

    /// Follows the zone's look (#2102, `WorldFrame::look`) unless a review look is drawn.
    fn follow_zone_look(&mut self, zone: &'static mmorpg_presentation::look::Look) {
        if std::ptr::eq(zone, self.zone_look) {
            return;
        }
        self.zone_look = zone;
        if !self.review_look {
            self.restyle_look(zone.clone());
        }
    }

    fn restyle_look(&mut self, look: mmorpg_presentation::look::Look) {
        if look == self.look {
            return;
        }
        self.foliage.leaves = look.foliage;
        self.foliage.wood_and_rock = look.wood_and_rock;
        let ground = look.ground;
        for cached in self.materials.values() {
            if let Some(base) = &cached.ground {
                self.world.set_material(cached.id, &shifted(base, &ground));
            }
        }
        self.look = look;
        self.apply_foliage();
        self.apply_post();
    }

    /// Review only (#1719): draws with other [`Review`] knobs, for timings and shots in one
    /// build. A change of shadow floors re-creates the drawn nature's instances.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(super) fn review(&mut self, review: Review) {
        if review == self.review {
            return;
        }
        if review.shadow_floors != self.review.shadow_floors {
            for retained in mem::take(&mut self.nature_drawn).into_values() {
                for id in retained.groups.into_iter().flatten() {
                    self.world.remove_instance(id);
                }
            }
        }
        self.effects.light_life(&mut self.world, review.life_lit);
        self.review = review;
        self.apply_post();
        self.apply_water();
        self.apply_foliage();
    }

    /// Review only (#1705): draws without phase 1's foliage wind, backlit leaves,
    /// alpha-to-coverage, kept back-face normals and colour grade, for before/after shots in
    /// one build. Cheap every frame.
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    pub(super) fn show_phase1(&mut self, shown: bool) {
        if shown != self.phase1 {
            self.phase1 = shown;
            self.apply_foliage();
        }
    }

    /// The preset's foliage look on the nature library's plants, once per change.
    fn apply_foliage(&mut self) {
        let mut look = if self.phase1 {
            self.foliage
        } else {
            FoliageLook::NONE
        };
        if let Some(backlight) = self.review.backlight {
            look.backlight = backlight;
        }
        look.surface_detail = self.review.surface_detail;
        look.crown &= self.review.crown;
        self.nature.restyle(&mut self.world, look);
    }

    /// The day's wind and Greyhaven's grade for one frame's `lighting` (#1705), both in its
    /// weather (#1306): the viewport's wind while the preset moves foliage, the grade blended by
    /// the sun's height, the forest interior and the cave or building the viewer is in; and the
    /// clouds that take the sun, which every preset draws: without them it would shine in the rain.
    fn apply_atmosphere(&mut self, lighting: &Lighting) {
        use mmorpg_presentation::{foliage, grading};
        use render_engine::grading::{ColorGrading, ColorGradingGlobal, ColorGradingSection};
        let w = lighting.weather.wind(foliage::wind_at(lighting.hour));
        let clouds = (lighting.weather.clouds(&w)).filter(|_| lighting.sky);
        self.viewport.set_cloud_shadows(clouds.map(|clouds| {
            render_engine::cloud_shadows::CloudShadows {
                coverage: clouds.coverage,
                shade: clouds.shade,
                velocity: Vec2::from(clouds.velocity),
                ..render_engine::cloud_shadows::CloudShadows::default()
            }
        }));
        let wind =
            (self.phase1 && self.foliage.wind && lighting.sky).then(|| render_engine::wind::Wind {
                direction: Vec2::from(w.direction),
                strength: w.strength,
                gust_strength: w.gust_strength,
                gust_spacing: w.gust_spacing,
                gust_speed: w.gust_speed,
            });
        self.viewport.set_wind(wind);
        let grade = (self.phase1 && self.color_grading && lighting.sky).then(|| {
            let elevation = lighting::sun_elevation(DAY_CYCLE.to_sun(lighting.hour).y);
            let mut grade = self
                .look
                .grade(elevation, lighting.forest, lighting.interior);
            lighting.weather.grade(&mut grade);
            grade
        });
        let section = |s: grading::Section| ColorGradingSection {
            saturation: s.saturation,
            contrast: s.contrast,
            gamma: s.gamma,
            gain: s.gain,
            lift: s.lift,
        };
        let grading = grade.map_or_else(ColorGrading::default, |g| ColorGrading {
            global: ColorGradingGlobal {
                exposure: g.exposure,
                temperature: g.temperature,
                tint: g.tint,
                post_saturation: g.post_saturation,
                ..ColorGradingGlobal::default()
            },
            shadows: section(g.shadows),
            midtones: section(g.midtones),
            highlights: section(g.highlights),
        });
        if grading != self.viewport.color_grading() {
            self.viewport.set_color_grading(grading);
        }
        self.viewport.set_deband_dither(grade.is_some());
    }

    /// The preset's ambient occlusion, bloom and light shafts on the viewport (render-engine
    /// #232, #233, #279), once per change. A device that cannot run the occlusion or the shafts
    /// draws without them.
    fn apply_post(&mut self) {
        let mut post = if self.phase0 {
            self.post
        } else {
            Post::default()
        };
        if let Some(shafts) = self.review.shafts {
            post.shafts = shafts;
        }
        if let Some(quality) = self.review.occlusion {
            post.occlusion = quality.map(|quality| AmbientOcclusion {
                quality,
                depth: AmbientOcclusionDepth::MainPass,
                ..AmbientOcclusion::DEFAULT
            });
        }
        if !self.phase3 || !self.renderer.capabilities().light_shafts {
            post.shafts = LightShafts::Off;
        }
        post.taa = self.review.taa.unwrap_or(self.taa);
        // The look's bloom and occlusion reach (#1722, #1727), where the preset draws them.
        {
            let look = &self.look;
            if let (Some(bloom), Some(terms)) = (&mut post.bloom, look.bloom) {
                *bloom = Bloom {
                    intensity: terms.intensity,
                    low_frequency_boost: terms.low_frequency_boost,
                    threshold: terms.threshold,
                    threshold_softness: terms.threshold_softness,
                    composite: if terms.energy_conserving {
                        BloomComposite::EnergyConserving
                    } else {
                        BloomComposite::Additive
                    },
                    ..*bloom
                };
            }
            if let Some(occlusion) = &mut post.occlusion {
                occlusion.radius *= look.occlusion.radius;
                occlusion.thickness *= look.occlusion.thickness;
            }
        }
        if self.post_applied == Some(post) {
            return;
        }
        self.post_applied = Some(post);
        if let Err(error) = self
            .viewport
            .set_ambient_occlusion(&self.renderer, post.occlusion)
        {
            eprintln!("graphics quality: no ambient occlusion on this device ({error:?})");
        }
        self.viewport.set_bloom(&self.renderer, post.bloom);
        self.viewport.set_light_shafts(post.shafts);
        // TAA replaces MSAA, as Bevy runs it (render-engine docs/temporal-anti-aliasing.md):
        // over 4× MSAA it gains little and costs both.
        self.viewport.set_msaa(
            &self.renderer,
            if post.taa { Msaa::Off } else { Msaa::Sample4 },
        );
        self.viewport.set_temporal_anti_aliasing(
            &self.renderer,
            post.taa.then_some(TemporalAntiAliasing::DEFAULT),
        );
        if !post.taa {
            self.models.iter_mut().for_each(FxHashMap::clear);
            self.eye = None;
        }
    }

    /// A listed draw's model the frame before, for TAA's motion vectors (render-engine #356):
    /// `None` where it stood still, appeared this frame or jumped (a teleport, a respawn), which
    /// the history's disocclusion test then covers. Remembers `model` for the next frame.
    fn previous_model(&mut self, draw: &crate::world::DrawKey, model: Mat4) -> Option<Mat4> {
        let [before, now] = &mut self.models;
        now.insert(draw.clone(), model);
        before.get(draw).copied().filter(|previous| {
            *previous != model
                && previous.w_axis.truncate().distance(model.w_axis.truncate()) < MAX_DRAW_STEP
        })
    }

    /// Review only (#1530): draws the water as before Water v2, without its effects
    /// (render-engine#229), local reflections (#228) or underwater optics (#230), for
    /// before/after shots in one build; shown, the profile's water tier. Cheap every frame.
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    pub(super) fn show_water_effects(&mut self, shown: bool) {
        if shown != self.water_v2 {
            self.water_v2 = shown;
            self.apply_water();
        }
    }

    /// The profile's water (#1530): its tier of the water effects (render-engine#229: none on
    /// low, all but caustics on medium) and its local reflections ([`water_reflections`]), which
    /// draw nature one level coarser (#1713) unless phase 3 is hidden for review.
    fn apply_water(&mut self) {
        let reflections = if self.water_v2 {
            water_reflections(self.quality.profile)
                .map(|reflections| WaterReflections {
                    lod_bias: if self.phase3 { reflections.lod_bias } else { 0 },
                    ..reflections
                })
                .map(|reflections| match self.review.reflections {
                    Some((scale, max_planes, lod_bias)) => WaterReflections {
                        scale,
                        max_planes,
                        lod_bias,
                        ..reflections
                    },
                    None => reflections,
                })
        } else {
            None
        };
        if self.water_v2 {
            self.quality.apply_water(&mut self.viewport);
        } else {
            self.viewport
                .set_water_effects(render_engine::material::WaterEffects::NONE);
        }
        if reflections != self.water_reflections {
            self.water_reflections = reflections;
            self.viewport
                .set_water_reflections(&self.renderer, reflections);
        }
    }

    /// The resolved shadow profile and the scene's current render scale.
    #[cfg(any(test, target_arch = "wasm32"))]
    pub(super) fn quality(&self) -> (&ResolvedQuality, f32) {
        (&self.quality, self.viewport.render_scale())
    }

    /// The mesh handle for `draw`: uploaded once per resource and rewritten in place when the
    /// resource's geometry changed. Skinned units keep their bind pose; only their palettes move.
    /// With it the mesh's simplified levels: a skinned draw's simplified bind pose (#1335,
    /// #1709), made with the mesh.
    /// `mesh` under `key` is `draw`'s own, or one of its authored levels of detail over its
    /// vertices (#1735).
    fn mesh_of(
        &mut self,
        key: &crate::world::ResourceKey,
        mesh: &Arc<Mesh>,
        draw: &SceneDraw,
    ) -> (MeshId, shadow::UnitLevels) {
        let source = Arc::downgrade(mesh);
        let authored = draw
            .skin
            .as_ref()
            .is_some_and(|skin| skin.authored.is_some());
        if let Some(cached) = self.meshes.get_mut(key) {
            cached.used = true;
            // A review drawing figures without their authored levels (#1735) remakes the runtime
            // ones; a shipped mesh is always drawn the one way.
            if cached.source.ptr_eq(&source) && cached.authored == authored {
                return (cached.id, cached.levels);
            }
            cached.source = source;
            cached.authored = authored;
            let data = mesh_data_of(mesh, draw);
            self.world.set_mesh(cached.id, &data);
            shadow::remove_proxies(&mut self.world, cached.levels.proxies);
            cached.levels = proxies(&mut self.world, draw, &data);
            return (cached.id, cached.levels);
        }
        let data = mesh_data_of(mesh, draw);
        let id = self.world.add_mesh(&data);
        let levels = proxies(&mut self.world, draw, &data);
        self.meshes.insert(
            key.clone(),
            CachedMesh {
                id,
                levels,
                source,
                authored,
                used: true,
                batches: 0,
            },
        );
        (id, levels)
    }

    /// The figure's skin for a skinned draw, its palette uploaded when it changed.
    fn skin(&mut self, skin: &DrawSkin) -> SkinId {
        let Self {
            world,
            skins,
            palette,
            ..
        } = self;
        let mut convert = || {
            palette.clear();
            palette.extend(skin.palette.iter().map(Mat4::from_cols_array));
        };
        match skins.get_mut(&skin.figure) {
            Some(cached) => {
                cached.used = true;
                if std::ptr::addr_eq(cached.palette.as_ptr(), Arc::as_ptr(&skin.palette)) {
                    return cached.id;
                }
                convert();
                world.set_skin(cached.id, palette);
                cached.palette = Arc::downgrade(&skin.palette);
                cached.id
            }
            None => {
                convert();
                let id = world.add_skin(palette);
                skins.insert(
                    skin.figure.clone(),
                    CachedSkin {
                        id,
                        palette: Arc::downgrade(&skin.palette),
                        used: true,
                    },
                );
                id
            }
        }
    }

    fn material(&mut self, material: &DrawMaterial) -> MaterialId {
        let key = material_key(material);
        let Self {
            world,
            ground,
            textures,
            materials,
            look,
            ..
        } = self;
        let entry = materials.entry(key).or_insert_with(|| {
            if let Some(water) = &material.water {
                return CachedMaterial {
                    id: world.add_water_material(&water_material(material, water)),
                    used: true,
                    batches: 0,
                    ground: None,
                    _texture: None,
                };
            }
            let standard = match &material.ground {
                Some(draw) => ground.material(material, draw.ground),
                None => match &material.texture {
                    Some(texture) => {
                        let mut upload = |id: u32, data: &Arc<TextureData>| {
                            textures
                                .entry(id)
                                .or_insert_with(|| (world.add_texture(data), Arc::downgrade(data)))
                                .0
                        };
                        let id = upload(texture.id, &texture.data);
                        let maps = texture
                            .maps()
                            .map(|map| map.map(|map| upload(map.id, &map.data)));
                        textured_material(material, texture, id, maps)
                    }
                    None => standard_material(material),
                },
            };
            let ground = material.ground.is_some().then_some(standard);
            let shift = look.ground;
            CachedMaterial {
                id: world.add_material(&match ground {
                    Some(base) => shifted(&base, &shift),
                    None => standard,
                }),
                used: true,
                batches: 0,
                ground,
                _texture: material.texture.clone(),
            }
        });
        entry.used = true;
        entry.id
    }

    /// `draw`'s instance; `seen` (the eye and the metres a pixel spans one metre from it) draws
    /// a skinned figure's coarser level far away (#1709, [`shadow::UnitLevels::camera_mesh`]).
    fn instance(&mut self, draw: &SceneDraw, seen: Option<([f32; 3], f32)>) -> Instance {
        let (mesh, levels) = self.mesh_of(&draw.resource_key, &draw.mesh, draw);
        let mesh = seen.map_or(mesh, |(eye, pixel)| {
            let m = &draw.model.elements;
            let distance = Vec3::new(m[12], m[13], m[14]).distance(Vec3::from(eye));
            levels.camera_mesh(mesh, distance, pixel)
        });
        let mut proxies = levels.proxies;
        // A primitive drawn at its authored levels (#1735) casts its authored coarser ones: the
        // near cascade one level, the farther ones another.
        if let Some(authored) = draw.skin.as_ref().and_then(|skin| skin.authored.as_ref()) {
            let mut cast = |level: &Option<(crate::world::ResourceKey, Arc<Mesh>)>| {
                level
                    .as_ref()
                    .map(|(key, level)| self.mesh_of(key, level, draw).0)
            };
            let far = cast(&authored.far);
            proxies = [far; MAX_CASCADES];
            proxies[0] = cast(&authored.near);
        }
        Instance {
            mesh,
            material: self.material(&draw.material),
            world_from_local: Mat4::from_cols_array(&draw.model.elements),
            skin: draw.skin.as_ref().map(|skin| self.skin(skin)),
            shadow: ShadowCasting {
                sun_cascades: draw
                    .id
                    .named()
                    .map_or(MAX_CASCADES as u8, shadow::sun_cascades),
                proxies,
                ..ShadowCasting::ALL
            },
            appearance: Appearance::DEFAULT,
            // Set on a listed draw that moves while TAA is on ([`Self::render`]); a batch's
            // instances are retained, which the viewport keeps track of itself.
            previous_world_from_local: None,
        }
    }

    /// Draws `batch`, resolving it only the first time it is seen and retaining its instances
    /// in the world while it stays drawn (#728). A batch drawn twice in one frame lists its
    /// second copy.
    fn push_batch(&mut self, batch: &DrawBatch) {
        let key = self.resolve_batch(batch);
        let Self {
            world,
            batches,
            instances,
            ..
        } = self;
        let cached = batches.get_mut(&key).expect("resolved above");
        if cached.drawn {
            instances.extend_from_slice(&cached.instances);
            return;
        }
        cached.drawn = true;
        if cached.retained.is_empty() {
            cached.retained = cached
                .instances
                .iter()
                .map(|instance| world.add_instance(*instance))
                .collect();
        }
    }

    /// Retains this frame's trees and rocks (#728): a draw seen last frame keeps its instances,
    /// a new one adds them, and those no longer drawn are removed.
    fn push_nature(&mut self, frame: &WorldFrame) {
        let Self {
            nature,
            world,
            nature_drawn,
            nature_scratch,
            training_drawn,
            review,
            ..
        } = self;
        training_drawn.clear();
        if !frame.nature.is_empty() {
            if crate::bundled::holds_all() {
                nature.upload(world, None);
            } else {
                nature.stream(world, frame, false);
            }
        }
        for draw in &frame.nature {
            if !review.grass && crate::nature::is_grass(draw.entry) {
                continue;
            }
            if let Some([x0, z0, x1, z1]) = review.hidden {
                let [x, z] = [draw.model[12], draw.model[14]];
                if (x0..=x1).contains(&x)
                    && (z0..=z1).contains(&z)
                    && crate::nature::is_ground_cover(draw.entry)
                {
                    continue;
                }
            }
            let mut shown = *draw;
            if !nature.complete && !nature.streamed.contains_key(&(shown.entry, shown.level)) {
                shown.level = crate::nature::level_count(shown.entry).saturating_sub(1);
                if shown.fade < 0. || !nature.streamed.contains_key(&(shown.entry, shown.level)) {
                    continue;
                }
                shown.fade = 1.;
            }
            if let Some(target) = shown.training_target {
                training_drawn.push((target, shown));
            }
            let draw = &shown;
            let retained = nature_drawn.entry(nature_key(draw)).or_default();
            if retained.used == retained.groups.len() {
                nature_scratch.clear();
                nature.instances(draw, review.shadow_floors, nature_scratch);
                retained.groups.push(
                    nature_scratch
                        .iter()
                        .map(|instance| world.add_instance(*instance))
                        .collect(),
                );
            }
            retained.used += 1;
        }
        nature_drawn.retain(|_, retained| {
            for group in retained.groups.drain(retained.used..) {
                for id in group {
                    world.remove_instance(id);
                }
            }
            let keep = retained.used > 0;
            retained.used = 0;
            keep
        });
    }

    /// The authored training-target meshes from the last submitted frame.
    pub(super) fn training_meshes(&self) -> impl Iterator<Item = crate::picking::TrainingMesh<'_>> {
        self.training_drawn.iter().flat_map(|(id, draw)| {
            self.nature
                .parts(draw)
                .into_iter()
                .flatten()
                .filter_map(|part| {
                    let (mesh, cull) = part.training_mesh.as_deref()?;
                    Some(crate::picking::TrainingMesh {
                        target: mmorpg_core::EntityRef::Creature(*id),
                        mesh,
                        model: three_d_animation::Mat4 {
                            elements: draw.model,
                        },
                        cull: *cull,
                    })
                })
        })
    }

    /// Uploads what `frame` draws into the world without drawing it, stopping at `deadline`
    /// (#726): the nature library, the static batches, then the frame's own draws. Returns true
    /// once its resources are resident. Animation geometry and palettes refresh on the draw
    /// as usual; replaying their updates in every loading slice can starve later resources.
    /// A window keeps presenting another frame meanwhile; the static batches stay resident while they
    /// live, the per-frame draws until a drawn frame no longer uses them.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    pub fn preload(&mut self, frame: &WorldFrame, deadline: web_time::Instant) -> bool {
        if !frame.nature.is_empty()
            && !(if crate::bundled::holds_all() {
                self.nature.upload(&mut self.world, Some(deadline))
            } else {
                self.nature.stream(&mut self.world, frame, true)
            })
        {
            return false;
        }
        let mut ground_budget = if crate::bundled::holds_all() {
            usize::MAX
        } else {
            1
        };
        let mut ground_ready = true;
        for batch in &frame.batches {
            if self.batches.contains_key(&batch_key(batch)) {
                continue;
            }
            if past(Some(deadline)) {
                return false;
            }
            if !batch
                .iter()
                .all(|draw| self.ground.ready(&mut self.world, draw, &mut ground_budget))
            {
                ground_ready = false;
                continue;
            }
            self.resolve_batch(batch);
        }
        let mut uploaded = false;
        for draw in frame.draws.iter().filter(|draw| drawn(draw)) {
            if !self.ground.ready(&mut self.world, draw, &mut ground_budget) {
                ground_ready = false;
                continue;
            }
            // Keep these handles through the loading-stage draw's eviction, without
            // repeatedly rewriting poses that will change again before world entry.
            let mesh = self
                .meshes
                .get_mut(&draw.resource_key)
                .is_some_and(|cached| {
                    cached.used = true;
                    true
                });
            let material = self
                .materials
                .get_mut(&material_key(&draw.material))
                .is_some_and(|cached| {
                    cached.used = true;
                    true
                });
            let skin = draw.skin.as_ref().is_none_or(|skin| {
                self.skins.get_mut(&skin.figure).is_some_and(|cached| {
                    cached.used = true;
                    true
                })
            });
            if mesh && material && skin {
                continue;
            }
            // A slow resident prefix must still allow one missing draw to progress.
            if uploaded && past(Some(deadline)) {
                return false;
            }
            self.instance(draw, None);
            uploaded = true;
        }
        ground_ready
    }

    /// Resolves `batch` into cached instances the first time it is seen; returns its key.
    fn resolve_batch(&mut self, batch: &DrawBatch) -> usize {
        let key = batch_key(batch);
        if !self.batches.contains_key(&key) {
            let mut instances = Vec::with_capacity(batch.len());
            let mut meshes = BTreeSet::new();
            let mut materials = BTreeSet::new();
            for draw in batch.iter().filter(|draw| drawn(draw)) {
                debug_assert!(draw.skin.is_none(), "a batch never changes, so never poses");
                instances.push(self.instance(draw, None));
                meshes.insert(draw.resource_key.clone());
                materials.insert(material_key(&draw.material));
            }
            for mesh in &meshes {
                self.meshes.get_mut(mesh).expect("resolved above").batches += 1;
            }
            for material in &materials {
                self.materials
                    .get_mut(material)
                    .expect("resolved above")
                    .batches += 1;
            }
            self.batches.insert(
                key,
                CachedBatch {
                    source: Arc::downgrade(batch),
                    instances,
                    retained: Vec::new(),
                    drawn: false,
                    meshes: meshes.into_iter().collect(),
                    materials: materials.into_iter().collect(),
                },
            );
        }
        key
    }

    /// Drops the batches that are gone, then frees meshes whose resource was not drawn, whose
    /// geometry is gone and that no live batch uses (static scenery stays uploaded while
    /// culled), and materials neither drawn this frame nor used by a live batch.
    fn evict(&mut self) {
        let Self {
            world,
            meshes,
            materials,
            skins,
            batches,
            textures,
            ..
        } = self;
        skins.retain(|_, cached| {
            let keep = cached.used;
            cached.used = false;
            if !keep {
                world.remove_skin(cached.id);
            }
            keep
        });
        batches.retain(|_, batch| {
            let live = batch.source.strong_count() > 0;
            // Retained instances go before their meshes and materials can be freed.
            if !(live && batch.drawn) {
                for id in batch.retained.drain(..) {
                    world.remove_instance(id);
                }
            }
            batch.drawn = false;
            if !live {
                for key in &batch.meshes {
                    if let Some(mesh) = meshes.get_mut(key) {
                        mesh.batches -= 1;
                    }
                }
                for key in &batch.materials {
                    if let Some(material) = materials.get_mut(key) {
                        material.batches -= 1;
                    }
                }
            }
            live
        });
        meshes.retain(|_, cached| {
            let keep = cached.used || cached.source.strong_count() > 0 || cached.batches > 0;
            cached.used = false;
            if !keep {
                world.remove_mesh(cached.id);
                shadow::remove_proxies(world, cached.levels.proxies);
            }
            keep
        });
        materials.retain(|_, cached| {
            let keep = cached.used || cached.batches > 0;
            cached.used = false;
            if !keep {
                world.remove_material(cached.id);
            }
            keep
        });
        // After the materials, which hold the textures they draw with.
        textures.retain(|_, (id, source)| {
            let keep = source.strong_count() > 0;
            if !keep {
                world.remove_texture(*id);
            }
            keep
        });
    }

    /// The page's World detail setting (`graphics.world_detail`) picks the grass view of the
    /// preset it names, as on WebGL 2 (#1760); call after [`Self::set_quality`].
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    pub(super) fn set_world_detail(
        &mut self,
        detail: mmorpg_presentation::quality::GraphicsQuality,
    ) {
        self.grass_view = grass_view(detail.preset().grass);
    }

    /// Lists the spells' glowing shapes (`mmorpg_presentation::units::effect_mesh`): one unlit,
    /// blended mesh over the scene. Its buffers keep a size that seldom changes, so a frame
    /// rewrites them in place; what a frame leaves over is empty triangles.
    fn push_glow(&mut self, glow: &mmorpg_presentation::units::effect_mesh::EffectMesh) {
        if glow.indices.is_empty() {
            return;
        }
        let (_, _, data) = self.glow.get_or_insert_with(|| {
            let data = MeshData {
                positions: vec![Vec3::ZERO; 3],
                normals: vec![Vec3::Y; 3],
                colors: vec![Vec4::ZERO; 3],
                indices: vec![0; 3],
                ..MeshData::default()
            };
            let material = self.world.add_material(&StandardMaterial {
                unlit: true,
                double_sided: true,
                alpha_mode: AlphaMode::Blend,
                ..StandardMaterial::default()
            });
            (self.world.add_mesh(&data), material, data)
        });
        let vertices = glow
            .positions
            .len()
            .next_power_of_two()
            .max(data.positions.len());
        let indices =
            (glow.indices.len().div_ceil(3).next_power_of_two() * 3).max(data.indices.len());
        // About its first point, which places it among the other blended draws.
        let origin = Vec3::from(glow.positions[0]);
        data.positions.clear();
        data.positions
            .extend(glow.positions.iter().map(|&p| Vec3::from(p) - origin));
        data.positions.resize(vertices, Vec3::ZERO);
        data.normals.resize(vertices, Vec3::Y);
        data.colors.clear();
        data.colors
            .extend(glow.colors.iter().map(|&c| Vec4::from(c)));
        data.colors.resize(vertices, Vec4::ZERO);
        data.indices.clear();
        data.indices.extend_from_slice(&glow.indices);
        data.indices.resize(indices, 0);
        let Some((mesh, material, data)) = &self.glow else {
            return;
        };
        self.world.set_mesh(*mesh, data);
        self.instances.push(Instance {
            mesh: *mesh,
            material: *material,
            world_from_local: Mat4::from_translation(origin),
            skin: None,
            shadow: ShadowCasting::NONE,
            appearance: Appearance::DEFAULT,
            previous_world_from_local: None,
        });
    }

    /// Lists the closed sky of the frame's weather (#1306): an unlit, blended dome round the eye
    /// in the distance fog's colour, over the atmosphere's blue sky, sun and stars.
    fn push_dome(&mut self, lighting: &Lighting, view: CameraView) {
        use mmorpg_presentation::weather::{DOME_METRES, dome_mesh};
        if !lighting.sky {
            return;
        }
        let Some(dome) = lighting.weather.dome(&distance_fog(lighting, &self.look)) else {
            return;
        };
        let (directions, indices) = self.dome_shape.get_or_insert_with(dome_mesh);
        // About a point far ahead of the eye, which draws it behind every other blended draw.
        let eye = Vec3::from(view.eye);
        let ahead = (Vec3::from(view.target) - eye).normalize_or(Vec3::Z) * 2. * DOME_METRES;
        let data = MeshData {
            positions: directions
                .iter()
                .map(|&towards| Vec3::from(towards) * DOME_METRES - ahead)
                .collect(),
            normals: vec![Vec3::Y; directions.len()],
            colors: directions
                .iter()
                .map(|&towards| {
                    let [r, g, b, cover] = dome.colour(towards);
                    linear3([r, g, b]).extend(cover)
                })
                .collect(),
            indices: indices.clone(),
            ..MeshData::default()
        };
        let (mesh, material) = *self.dome.get_or_insert_with(|| {
            let material = self.world.add_material(&StandardMaterial {
                unlit: true,
                double_sided: true,
                alpha_mode: AlphaMode::Blend,
                ..StandardMaterial::default()
            });
            (self.world.add_mesh(&data), material)
        });
        self.world.set_mesh(mesh, &data);
        self.instances.push(Instance {
            mesh,
            material,
            world_from_local: Mat4::from_translation(eye + ahead),
            skin: None,
            shadow: ShadowCasting::NONE,
            appearance: Appearance::DEFAULT,
            previous_world_from_local: None,
        });
    }

    /// Keeps render-engine's grass tiles to the frame's (#1760): adds the ones it lists anew and
    /// removes the ones it no longer lists; draws them in the preset's view, or none for review's
    /// frames without grass (#1719).
    fn sync_grass(&mut self, tiles: &[(usize, Arc<mmorpg_presentation::grass::FieldTile>)]) {
        self.viewport
            .set_grass(self.review.grass.then_some(self.grass_view));
        let world = &mut self.world;
        self.grass.retain(|index, (tile, id)| {
            let listed = tiles
                .iter()
                .any(|(listed, held)| listed == index && Arc::ptr_eq(held, tile));
            if !listed {
                world.remove_grass_tile(*id);
            }
            listed
        });
        for (index, tile) in tiles {
            self.grass
                .entry(*index)
                .or_insert_with(|| (Arc::clone(tile), world.add_grass_tile(&grass_tile(tile))));
        }
    }

    pub fn render(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        target: &wgpu::TextureView,
        frame: &WorldFrame,
        view: CameraView,
    ) -> Result<(), ClientError> {
        #[cfg(test)]
        let resolving = web_time::Instant::now();
        self.instances.clear();
        let mut budget = if crate::bundled::holds_all() {
            usize::MAX
        } else {
            1
        };
        for batch in &frame.batches {
            if self.batches.contains_key(&batch_key(batch))
                || batch
                    .iter()
                    .all(|draw| self.ground.ready(&mut self.world, draw, &mut budget))
            {
                self.push_batch(batch);
            }
        }
        // A pixel's span one metre from the eye, for distant figures' levels (#1709).
        let rows = self.viewport.size().1.max(1) as f32;
        let pixel = 2. * (view.field_of_view_degrees.to_radians() / 2.).tan() / rows;
        let seen = Some((view.eye, pixel));
        // Under TAA each listed draw that moves (figures, mounts, projectiles, effects) carries
        // its model the frame before (render-engine #356): without it, it smears.
        let taa = self.viewport.temporal_anti_aliasing().is_some();
        if taa {
            let [before, now] = &mut self.models;
            mem::swap(before, now);
            now.clear();
            let eye = Vec3::from(view.eye);
            if self
                .eye
                .is_some_and(|previous| previous.distance(eye) > CAMERA_CUT_METRES)
            {
                self.viewport.reset_temporal_history();
            }
            self.eye = Some(eye);
        }
        for draw in frame.draws.iter().filter(|draw| drawn(draw)) {
            if !self.ground.ready(&mut self.world, draw, &mut budget) {
                continue;
            }
            let mut instance = self.instance(draw, seen);
            if taa {
                instance.previous_world_from_local =
                    self.previous_model(&draw.id, instance.world_from_local);
            }
            self.instances.push(instance);
        }
        self.push_glow(&frame.spells.glow);
        self.push_dome(&frame.lighting, view);
        self.push_nature(frame);
        self.sync_grass(&frame.grass);
        self.evict();
        #[cfg(test)]
        {
            self.profile.instances = resolving.elapsed();
        }
        let particle_steps = self.effects.sync(
            &mut self.world,
            &frame.particle_sites,
            self.ambient_particles,
            self.ambient_particles && self.phase0 && self.review.life,
            &frame.spells.bursts,
            frame.particle_seconds,
            frame.particles_animated,
            frame.eye,
            frame.lighting.hour,
            &WeatherView {
                weather: &frame.lighting.weather,
                target: view.target,
                interior: frame.lighting.interior,
            },
        );
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("presented world"),
        });
        #[cfg(test)]
        let particle_started = web_time::Instant::now();
        #[cfg(test)]
        {
            self.particle_step_timed = particle_steps > 0 && self.particle_timer.is_some();
        }
        for _step in 0..particle_steps {
            // The GPU runs this before the draw pass, at a bounded presentation-only dt.
            // Prepare follows the step, as in render-engine's kit_showcase.
            #[cfg(test)]
            let timestamps = if _step == 0 {
                self.particle_timer.as_ref().map(|timer| timer.stamp())
            } else {
                None
            };
            #[cfg(not(test))]
            let timestamps = None;
            self.world
                .step_particles(&mut encoder, STEP_SECONDS, timestamps);
        }
        #[cfg(test)]
        {
            self.profile.particle_step = particle_started.elapsed();
        }
        self.follow_zone_look(frame.look);
        let mut scene = scene(&frame.lighting, view, &self.look);
        self.apply_atmosphere(&frame.lighting);
        // Water ripples move with the presentation clock; reduced motion holds them still.
        if frame.particles_animated {
            scene.time = frame.particle_seconds as f32;
        }
        // The graphics preset's shadow profile only limits the scene's own options (#1383).
        self.quality.apply(&mut scene);
        if !self.phase0
            && let Some(fog) = &mut scene.fog
        {
            fog.directional_light_color = Vec4::ZERO;
        }
        // The body of water the camera is in or just above (#1530, render-engine#230): the
        // view from under water, its waterline and what is seen through the surface.
        let body = self
            .water_v2
            .then(|| mmorpg_presentation::water::body_at(&frame.water_bodies, view.eye))
            .flatten();
        self.viewport.set_water_volume(body.map(|body| WaterVolume {
            min: Vec3::from(body.min),
            max: Vec3::from(body.max),
            absorption: Vec3::from(body.water.absorption),
            scattering: Vec3::from(body.water.scattering),
        }));
        // The authored ground mist round the camera (#1713), set again only when it changed.
        let mist = if self.phase3 {
            let areas = self
                .review
                .mist
                .unwrap_or_else(mmorpg_presentation::mist::greyhaven);
            height_fog(&frame.lighting, view, &self.look, areas)
        } else {
            None
        };
        if self.viewport.height_fog() != mist.as_ref() {
            self.viewport.set_height_fog(mist);
        }
        #[cfg(test)]
        let started = web_time::Instant::now();
        self.renderer
            .prepare(&mut self.viewport, &self.world, &scene, &self.instances);
        #[cfg(test)]
        {
            self.profile.prepare = started.elapsed();
        }
        // The dynamic render scale times the frame on the GPU; the test profile's own timer
        // takes the timestamps there instead.
        #[cfg(not(test))]
        let timestamps = self
            .auto_scale
            .as_mut()
            .and_then(|(_, timer)| timer.as_mut())
            .and_then(|timer| timer.begin(&self.viewport));
        #[cfg(test)]
        let timestamps = self
            .gpu_timer
            .as_mut()
            .map(|timer| timer.frame(device, &self.viewport));
        #[cfg(test)]
        let started = web_time::Instant::now();
        self.renderer.encode(
            &mut encoder,
            &self.viewport,
            &self.world,
            target,
            timestamps,
        );
        if let Some((_, Some(timer))) = &mut self.auto_scale {
            timer.end(&mut encoder);
        }
        #[cfg(test)]
        {
            self.profile.encode = started.elapsed();
            self.profile.work = self.viewport.work();
            self.profile.world = self.world.work();
            if let Some(timer) = &self.gpu_timer {
                timer.resolve(&mut encoder);
            }
            if self.particle_step_timed
                && let Some(timer) = &self.particle_timer
            {
                timer.resolve(&mut encoder);
            }
        }
        queue.submit([encoder.finish()]);
        if let Some((control, Some(timer))) = &mut self.auto_scale {
            timer.submitted();
            if let Some(gpu_ms) = timer.poll(device) {
                self.viewport
                    .set_render_scale(&self.renderer, control.update(gpu_ms));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_zone_clock_moves_the_sun_and_moon() {
        const VIEW: CameraView = CameraView {
            field_of_view_degrees: 50.0,
            eye: [0.0, 5.0, 10.0],
            target: [0.0, 0.0, 0.0],
        };
        let look = mmorpg_presentation::look::Look::greyhaven();
        let noon = scene(&Lighting::at(12.0), VIEW, look);
        let night = scene(&Lighting::at(0.0), VIEW, look);
        assert!(noon.sun.unwrap().direction.y < -0.8, "noon sun shines down");
        assert!(noon.sun.unwrap().shadows.is_some());
        assert!(
            night.sun.unwrap().shadows.is_none(),
            "no sun shadows at night"
        );
        assert!(
            night.moon.unwrap().direction.y < -0.8,
            "midnight moon shines down"
        );
        assert!(noon.camera.ev100 > night.camera.ev100);
    }

    /// A masked creature card (#1962) draws with its cutoff and maps, under a key of its own.
    #[test]
    fn a_textured_draw_lowers_its_maps_and_cutoff() {
        let data = Arc::new(TextureData {
            width: 1,
            height: 1,
            format: wgpu::TextureFormat::Rgba8Unorm,
            levels: vec![vec![255; 4]],
            sampler: Default::default(),
        });
        let map = |id| {
            Some(crate::world::MaterialMap {
                id,
                data: Arc::clone(&data),
            })
        };
        let texture = DrawTexture {
            id: 0,
            data: Arc::clone(&data),
            roughness: 1.,
            metallic: 1.,
            normal: map(1),
            normal_space: NormalMapSpace::Tangent,
            metallic_roughness: map(2),
            occlusion: map(2),
            emissive: map(3),
            alpha_cutoff: Some(0.4),
        };
        let material = |texture: &DrawTexture| DrawMaterial {
            color: [1.; 3],
            emissive: [1.; 3],
            opacity: 1.,
            unlit: false,
            double_sided: true,
            ground: None,
            water: None,
            texture: Some(texture.clone()),
        };
        let mode = |texture| standard_material(&material(texture)).alpha_mode;
        assert_eq!(mode(&texture), AlphaMode::Mask(0.4));
        let mut opaque = texture.clone();
        opaque.alpha_cutoff = None;
        assert_eq!(mode(&opaque), AlphaMode::Opaque);
        let mut dark = texture.clone();
        dark.occlusion = None;
        let keys = [&texture, &opaque, &dark].map(|t| material_key(&material(t)));
        assert!(keys[0] != keys[1] && keys[0] != keys[2] && keys[1] != keys[2]);
    }

    #[test]
    fn a_skinned_draw_uploads_its_bind_pose_with_joints_and_weights() {
        let cube = Mesh::unit_cube();
        let mut attributes = cube.attributes().clone();
        let count = cube.vertices().len();
        attributes.normals = Some(vec![three_d_core::Vec3::new(0., 1., 0.); count]);
        let cube = Mesh::with_attributes(
            cube.vertices().to_vec(),
            cube.indices().to_vec(),
            attributes,
        )
        .unwrap();
        let draw = SceneDraw {
            id: "unit".into(),
            resource_key: "unit".into(),
            mesh: Arc::new(cube.clone()),
            model: three_d_animation::Mat4::IDENTITY,
            material: DrawMaterial {
                color: [1.; 3],
                emissive: [0.; 3],
                opacity: 1.,
                unlit: false,
                double_sided: false,
                ground: None,
                water: None,
                texture: None,
            },
            skin: Some(crate::world::DrawSkin {
                figure: "unit".into(),
                influences: Arc::new(crate::world::Influences {
                    joints: vec![[1, 0, 0, 0]; count],
                    weights: vec![[1., 0., 0., 0.]; count],
                }),
                palette: Arc::from([Mat4::IDENTITY.to_cols_array(); 2]),
                authored: None,
            }),
        };
        let data = mesh_data_of(&draw.mesh, &draw);
        assert_eq!(data.positions[0].x, cube.vertices()[0].x, "the bind pose");
        assert_eq!(data.joints, vec![[1, 0, 0, 0]; count]);
        assert_eq!(data.weights, vec![Vec4::X; count]);
    }

    #[test]
    fn unnormalled_meshes_are_flat_shaded() {
        let mesh = Mesh::unit_cube();
        let data = mesh_data(&mesh);
        assert_eq!(data.positions.len(), data.indices.len());
        assert_eq!(data.normals.len(), data.positions.len());
    }
}
