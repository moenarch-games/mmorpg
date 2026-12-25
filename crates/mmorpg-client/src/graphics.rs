//! Native wgpu adapter. The same submitted mesh frames drive presentation and picking.
mod frame;
pub mod pipeline_cache;
pub(crate) use frame::EMISSIVE_NITS;
/// Greyhaven's frame-time views in a browser (#1291).
#[cfg(target_arch = "wasm32")]
pub mod browser;
/// The browser page's world on WebGPU (#1382).
#[cfg(target_arch = "wasm32")]
pub mod page;
mod particles;
#[cfg(test)]
mod profile;
mod shadow;
use crate::{
    ClientError,
    camera::CameraView,
    hud::HudRect,
    world::{SceneDraw, WorldFrame, WorldScene},
};
#[cfg(any(test, not(target_arch = "wasm32")))]
use std::sync::Arc;
use std::time::Duration;
use three_d_camera::PerspectiveCamera;
use three_d_core::Vec3;
#[cfg(not(target_arch = "wasm32"))]
use winit::window::Window;

/// How large the 3D scene is drawn, as a share of the output per axis (#1383).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RenderScale {
    Fixed(f32),
    /// Dynamic: render-engine's controller between 50 % and 100 % from the GPU's frame time.
    Auto,
}

/// Screen-space interface painted into the finished, resolved frame after the
/// world, before it is presented. It owns its own GPU resources.
pub trait Overlay {
    fn paint(&mut self, target: OverlayTarget<'_>) -> Result<(), ClientError>;
}

/// The device and resolved colour target an [`Overlay`] paints into.
pub struct OverlayTarget<'a> {
    pub device: &'a wgpu::Device,
    pub queue: &'a wgpu::Queue,
    pub view: &'a wgpu::TextureView,
    pub format: wgpu::TextureFormat,
    pub size: [u32; 2],
}

pub struct SceneRenderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    frame: frame::FrameRenderer,
    format: wgpu::TextureFormat,
    width: u32,
    height: u32,
    /// The adapter's GPU class, which the `auto` graphics preset is suggested by (#1383); the
    /// browser page suggests from its own WebGL context.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    gpu: mmorpg_presentation::quality::GpuClass,
}
/// The adapter's GPU class: wgpu's device type, or its name where the type says nothing.
fn gpu_class(info: &wgpu::AdapterInfo) -> mmorpg_presentation::quality::GpuClass {
    use mmorpg_presentation::quality::{GpuClass, classify};
    match info.device_type {
        wgpu::DeviceType::DiscreteGpu => GpuClass::Discrete,
        wgpu::DeviceType::IntegratedGpu => GpuClass::Integrated,
        wgpu::DeviceType::Cpu => GpuClass::Software,
        wgpu::DeviceType::VirtualGpu | wgpu::DeviceType::Other => classify(&info.name),
    }
}
impl SceneRenderer {
    async fn new(
        adapter: &wgpu::Adapter,
        format: wgpu::TextureFormat,
        width: u32,
        height: u32,
    ) -> Result<Self, ClientError> {
        Self::build(adapter, format, width, height, false).await
    }

    /// The window's renderer: [`Self::new`] with the persistent pipeline cache where the adapter
    /// offers one (#1837, Vulkan).
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    async fn persistent(
        adapter: &wgpu::Adapter,
        format: wgpu::TextureFormat,
        width: u32,
        height: u32,
    ) -> Result<Self, ClientError> {
        Self::build(adapter, format, width, height, true).await
    }

    async fn build(
        adapter: &wgpu::Adapter,
        format: wgpu::TextureFormat,
        width: u32,
        height: u32,
        persistent: bool,
    ) -> Result<Self, ClientError> {
        // The persistent pipeline cache (#1837): its feature where the adapter has it.
        let cached = if persistent {
            adapter.features() & wgpu::Features::PIPELINE_CACHE
        } else {
            wgpu::Features::empty()
        };
        // render-engine's sky needs filterable float LUTs; unclipped shadow depth and the
        // sky's dual-source blend are used where the adapter has them, and timestamp queries
        // for the manual frame-time measurement (#692).
        if !adapter
            .features()
            .contains(wgpu::Features::FLOAT32_FILTERABLE)
        {
            return Err("the GPU adapter lacks FLOAT32_FILTERABLE, which the sky needs".into());
        }
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("MMORPG client"),
                required_features: adapter.features()
                    & (wgpu::Features::DEPTH_CLIP_CONTROL
                        | wgpu::Features::DUAL_SOURCE_BLENDING
                        | wgpu::Features::FLOAT32_FILTERABLE
                        | wgpu::Features::TIMESTAMP_QUERY
                        // Bloom's chain in Bevy's format, and the ambient occlusion's R16Float
                        // depth chain (#1698).
                        | wgpu::Features::RG11B10UFLOAT_RENDERABLE
                        | wgpu::Features::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES)
                    | cached,
                // The five storage textures per stage the ambient occlusion needs, where the
                // adapter has them.
                required_limits: render_engine::renderer::renderer_limits(&adapter.limits()),
                // Small blocks: the default's 64 and 128 MiB of upload memory lie in the 256 MiB
                // window the desktop maps graphics memory through too, on a card without resizable
                // BAR (render-engine#682).
                memory_hints: wgpu::MemoryHints::MemoryUsage,
                ..Default::default()
            })
            .await?;
        // The cache file of this adapter and driver, read into the device's pipeline cache; none
        // off Vulkan or without the feature.
        let cache = (!cached.is_empty())
            .then(|| pipeline_cache::PipelineCacheFile::for_adapter(&adapter.get_info()))
            .flatten()
            .and_then(|file| pipeline_cache::create(&device, &file).map(|cache| (cache, file)));
        let frame = frame::FrameRenderer::with_pipeline_cache(
            &device,
            &queue,
            format,
            [width, height],
            cache,
        );
        Ok(Self {
            device,
            queue,
            frame,
            format,
            width,
            height,
            gpu: gpu_class(&adapter.get_info()),
        })
    }
    /// The renderer's side of the effective graphics settings (#1383).
    #[cfg(not(target_arch = "wasm32"))]
    fn set_quality(&mut self, graphics: &crate::settings::Graphics) {
        self.frame.set_quality(
            &graphics.preset,
            graphics.render_scale,
            graphics.temporal_anti_aliasing,
        );
    }
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    fn resize(&mut self, width: u32, height: u32) {
        self.width = width;
        self.height = height;
        self.frame.resize([width, height]);
    }
    fn render(
        &mut self,
        target: &wgpu::TextureView,
        frame: &WorldFrame,
        hud: &[HudRect],
        view: CameraView,
        overlay: Option<&mut dyn Overlay>,
    ) -> Result<(), ClientError> {
        self.frame
            .render(&self.device, &self.queue, target, frame, hud, view)?;
        match overlay {
            Some(overlay) => overlay.paint(OverlayTarget {
                device: &self.device,
                queue: &self.queue,
                view: target,
                format: self.format,
                size: [self.width, self.height],
            }),
            None => Ok(()),
        }
    }
}
/// The CPU camera picking and nameplates project through; render-engine draws the same eye,
/// target and field of view (its projection is infinite reverse-Z).
pub(crate) fn scene_camera(
    view: CameraView,
    viewport: [u32; 2],
) -> Result<PerspectiveCamera, ClientError> {
    Ok(PerspectiveCamera::new(
        Vec3::new(view.eye[0], view.eye[1], view.eye[2]),
        Vec3::new(view.target[0], view.target[1], view.target[2]),
        Vec3::new(0.0, 1.0, 0.0),
        view.field_of_view_degrees.to_radians(),
        viewport[0] as f32 / viewport[1] as f32,
        mmorpg_client_model::camera::NEAR_PLANE_METRES as f32,
        mmorpg_client_model::camera::FAR_PLANE_METRES as f32,
    )?)
}

/// Where a world point lands in a `viewport` rendered from `view`, in pixels
/// from the top left; `None` behind the eye or beyond the far plane.
#[must_use]
pub fn project_to_viewport(
    view: CameraView,
    viewport: [u32; 2],
    point: [f32; 3],
) -> Option<[f32; 2]> {
    if viewport[0] == 0 || viewport[1] == 0 {
        return None;
    }
    let m = scene_camera(view, viewport)
        .ok()?
        .view_projection_matrix()
        .elements;
    let clip: [f32; 4] = std::array::from_fn(|r| {
        m[r] * point[0] + m[4 + r] * point[1] + m[8 + r] * point[2] + m[12 + r]
    });
    if clip[3] <= 1e-4 || !(-1.0..=1.0).contains(&(clip[2] / clip[3])) {
        return None;
    }
    let [x, y] = [clip[0] / clip[3], clip[1] / clip[3]];
    Some([
        (x + 1.0) * 0.5 * viewport[0] as f32,
        (1.0 - y) * 0.5 * viewport[1] as f32,
    ])
}

#[cfg(not(target_arch = "wasm32"))]
pub struct WindowRenderer {
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    renderer: SceneRenderer,
    suspended: bool,
    picking: crate::picking::WorldPicking,
    last_view: Option<CameraView>,
}
#[cfg(not(target_arch = "wasm32"))]
impl WindowRenderer {
    pub async fn new(window: Arc<Window>, _world: &WorldScene) -> Result<Self, ClientError> {
        let size = window.inner_size();
        let instance = wgpu::Instance::default();
        let surface = instance.create_surface(window)?;
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                compatible_surface: Some(&surface),
                ..Default::default()
            })
            .await?;
        let mut config = surface
            .get_default_config(&adapter, size.width.max(1), size.height.max(1))
            .ok_or("surface has no compatible format")?;
        config.present_mode = wgpu::PresentMode::AutoVsync;
        // A smoke frame, or the load graph's evidence frames (#1810), read the window back.
        let captured = ["MMORPG_SMOKE_FRAME", "MMORPG_LOAD_CAPTURE"]
            .iter()
            .any(|name| std::env::var_os(name).is_some_and(|path| !path.is_empty()));
        if captured
            && surface
                .get_capabilities(&adapter)
                .usages
                .contains(wgpu::TextureUsages::COPY_SRC)
        {
            config.usage |= wgpu::TextureUsages::COPY_SRC;
        }
        if let Some(format) = surface
            .get_capabilities(&adapter)
            .formats
            .into_iter()
            .find(|f| f.is_srgb())
        {
            config.format = format;
        }
        let renderer =
            SceneRenderer::persistent(&adapter, config.format, config.width, config.height).await?;
        surface.configure(&renderer.device, &config);
        Ok(Self {
            surface,
            config,
            renderer,
            suspended: false,
            picking: crate::picking::WorldPicking::default(),
            last_view: None,
        })
    }
    /// The presented surface size in physical pixels.
    #[must_use]
    pub fn viewport(&self) -> [u32; 2] {
        [self.config.width, self.config.height]
    }

    /// The graphics preset `auto` stands for on this adapter (#1383).
    #[must_use]
    pub fn suggested_quality(&self) -> mmorpg_presentation::quality::GraphicsQuality {
        mmorpg_presentation::quality::suggest(
            self.renderer.gpu,
            mmorpg_presentation::quality::Host::Native,
        )
    }

    /// Applies the effective graphics settings' shadow profile, ambient particles and render
    /// scale (#1383); cheap with unchanged settings.
    pub fn set_quality(&mut self, graphics: &crate::settings::Graphics) {
        self.renderer.set_quality(graphics);
    }

    /// Pick only the actual last successfully presented frame and viewport; a click
    /// within `margin` physical pixels of a creature, NPC or door may still select it.
    pub fn pick(
        &self,
        pixel: [f64; 2],
        margin: f64,
    ) -> Result<Option<crate::picking::Picked>, ClientError> {
        let Some(view) = self.last_view else {
            return Ok(None);
        };
        if self.suspended {
            return Ok(None);
        }
        use three_d_projective::picking::{PickError, PickRay};
        let viewport = [self.config.width, self.config.height];
        let view_projection = scene_camera(view, viewport)?.view_projection_matrix();
        let ray = match PickRay::from_viewport(view_projection, viewport, pixel) {
            Ok(ray) => ray,
            Err(PickError::InvalidViewport | PickError::InvalidViewportPoint) => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        self.picking.select_with_training(
            ray,
            Some(crate::picking::PickScreen {
                view_projection,
                viewport,
                pixel,
                margin,
            }),
            self.renderer.frame.training_meshes(),
        )
    }
    /// Stores the persistent pipeline cache (#1837) now: the window calls it on exit.
    pub fn save_pipeline_cache(&self) {
        self.renderer.frame.save_pipeline_cache();
    }

    /// Uploads what `frame` will draw without presenting it, until `deadline`; true once all of
    /// it is resident (#726). The window keeps presenting other frames meanwhile.
    pub fn preload(&mut self, frame: &WorldFrame, deadline: std::time::Instant) -> bool {
        self.renderer.frame.preload(frame, deadline)
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        self.last_view = None;
        self.suspended = width == 0 || height == 0;
        if self.suspended {
            return;
        }
        let limit = self.renderer.device.limits().max_texture_dimension_2d;
        self.config.width = width.min(limit);
        self.config.height = height.min(limit);
        self.renderer.resize(self.config.width, self.config.height);
        self.surface.configure(&self.renderer.device, &self.config);
    }
    pub fn render(
        &mut self,
        frame: &WorldFrame,
        hud: &[HudRect],
        view: CameraView,
        bodies: &[(mmorpg_core::EntityRef, SceneDraw)],
        overlay: Option<&mut dyn Overlay>,
        capture: Option<&std::path::Path>,
    ) -> Result<Option<usize>, ClientError> {
        self.last_view = None;
        if self.suspended {
            return Ok(None);
        }
        let target = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f)
            | wgpu::CurrentSurfaceTexture::Suboptimal(f) => f,
            wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => {
                return Ok(None);
            }
            wgpu::CurrentSurfaceTexture::Outdated => {
                self.resize(self.config.width, self.config.height);
                return Ok(None);
            }
            wgpu::CurrentSurfaceTexture::Lost => {
                return Err("GPU surface lost; restart the client".into());
            }
            wgpu::CurrentSurfaceTexture::Validation => {
                return Err("GPU surface validation failed".into());
            }
        };
        self.renderer.render(
            &target.texture.create_view(&Default::default()),
            frame,
            hud,
            view,
            overlay,
        )?;
        let colors = capture
            .map(|path| {
                if !self.config.usage.contains(wgpu::TextureUsages::COPY_SRC) {
                    return Err(
                        "The window surface cannot be captured on this graphics adapter".into(),
                    );
                }
                let mut bytes = texture_pixels(
                    &self.renderer,
                    &target.texture,
                    [self.config.width, self.config.height],
                    Duration::from_secs(10),
                )?;
                match self.config.format {
                    wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb => {
                        for pixel in bytes.as_chunks_mut::<4>().0 {
                            pixel.swap(0, 2);
                        }
                    }
                    wgpu::TextureFormat::Rgba8Unorm | wgpu::TextureFormat::Rgba8UnormSrgb => {}
                    _ => return Err("The window surface uses an unsupported capture format".into()),
                }
                image::save_buffer(
                    path,
                    &bytes,
                    self.config.width,
                    self.config.height,
                    image::ColorType::Rgba8,
                )?;
                frame_color_count(&bytes)
            })
            .transpose()?;
        self.renderer.queue.present(target);
        self.picking.present(frame, bodies);
        self.last_view = Some(view);
        Ok(colors)
    }
}
/// Explicit native GPU smoke over the production frame adapter.
pub async fn render_offscreen(
    world: &WorldScene,
    units: &[SceneDraw],
    hud: &[HudRect],
    view: CameraView,
) -> Result<usize, ClientError> {
    let mut frame = world.frame(0., true, view.eye, None);
    frame.draws.extend_from_slice(units);
    render_offscreen_frame(&frame, hud, view).await
}

/// Reads the complete production frame, including asynchronously installed ambient detail.
pub async fn render_offscreen_frame(
    frame: &WorldFrame,
    hud: &[HudRect],
    view: CameraView,
) -> Result<usize, ClientError> {
    let bytes = readback(frame, hud, view, SMOKE_SIZE, None).await?;
    if let Some(path) = std::env::var_os("MMORPG_SMOKE_FRAME") {
        image::save_buffer(
            std::path::Path::new(&path),
            &bytes,
            SMOKE_SIZE[0],
            SMOKE_SIZE[1],
            image::ColorType::Rgba8,
        )?;
    }
    frame_color_count(&bytes)
}
fn frame_color_count(bytes: &[u8]) -> Result<usize, ClientError> {
    let mut colors = std::collections::BTreeMap::<[u8; 3], usize>::new();
    for p in bytes.as_chunks::<4>().0 {
        *colors.entry([p[0], p[1], p[2]]).or_default() += 1;
    }
    if colors.len() < 3 || colors.values().copied().max().unwrap_or(0) * 4 > bytes.len() / 4 * 3 {
        return Err("GPU frame did not contain visible scene geometry".into());
    }
    Ok(colors.len())
}
const SMOKE_SIZE: [u32; 2] = [640, 360];

pub(crate) async fn readback(
    frame: &WorldFrame,
    hud: &[HudRect],
    view: CameraView,
    [width, height]: [u32; 2],
    overlay: Option<&mut dyn Overlay>,
) -> Result<Vec<u8>, ClientError> {
    readback_sequence(
        std::iter::once((frame.clone(), view)),
        hud,
        [width, height],
        overlay,
        0,
        Duration::from_secs(10),
    )
    .await
}

/// Keep one GPU world alive across frames for accumulated, presentation-only effects. A
/// screenshot may fast-forward GPU particles without hundreds of full Greyhaven draw passes.
async fn readback_sequence(
    frames: impl IntoIterator<Item = (WorldFrame, CameraView)>,
    hud: &[HudRect],
    [width, height]: [u32; 2],
    mut overlay: Option<&mut dyn Overlay>,
    #[allow(unused_variables)] prewarm_steps: u32,
    timeout: Duration,
) -> Result<Vec<u8>, ClientError> {
    let (mut renderer, texture) = offscreen([width, height]).await?;
    let view = texture.create_view(&Default::default());
    let mut frames = frames.into_iter().peekable();
    if frames.peek().is_none() {
        return Err("native readback requires at least one frame".into());
    }
    #[cfg(test)]
    let mut first = true;
    while let Some((frame, camera)) = frames.next() {
        // Only before the first frame: later frames advance on their own clock.
        #[cfg(test)]
        if std::mem::take(&mut first) && prewarm_steps > 0 {
            renderer.frame.prewarm_particles(
                &renderer.device,
                &renderer.queue,
                &frame,
                prewarm_steps,
            );
        }
        let last = frames.peek().is_none();
        renderer.render(
            &view,
            &frame,
            hud,
            camera,
            if last { overlay.take() } else { None },
        )?;
    }
    texture_pixels(&renderer, &texture, [width, height], timeout)
}

/// A renderer drawing into an offscreen texture of `size` that can be read back.
async fn offscreen(
    [width, height]: [u32; 2],
) -> Result<(SceneRenderer, wgpu::Texture), ClientError> {
    let instance = wgpu::Instance::default();
    let adapter = instance.request_adapter(&Default::default()).await?;
    let renderer =
        SceneRenderer::new(&adapter, wgpu::TextureFormat::Rgba8UnormSrgb, width, height).await?;
    let texture = renderer.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("native smoke"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    Ok((renderer, texture))
}

/// Draws `frames` in order on one GPU world and hands `each` every frame's pixels (#1693): a
/// review walk-through, whose levels of detail and particles carry on from frame to frame.
#[cfg(test)]
async fn readback_each(
    frames: impl IntoIterator<Item = (WorldFrame, CameraView)>,
    size: [u32; 2],
    temporal_anti_aliasing: bool,
    mut each: impl FnMut(usize, Vec<u8>),
) -> Result<(), ClientError> {
    let (mut renderer, texture) = offscreen(size).await?;
    if temporal_anti_aliasing {
        let quality = mmorpg_presentation::quality::GraphicsQuality::High;
        renderer.set_quality(&crate::settings::Graphics {
            quality,
            preset: *quality.preset(),
            render_scale: RenderScale::Fixed(1.),
            temporal_anti_aliasing,
        });
    }
    let view = texture.create_view(&Default::default());
    for (index, (frame, camera)) in frames.into_iter().enumerate() {
        renderer.render(&view, &frame, &[], camera, None)?;
        each(
            index,
            texture_pixels(&renderer, &texture, size, Duration::from_secs(30))?,
        );
    }
    Ok(())
}

/// Read pixels from an existing GPU world; a window capture never creates another renderer.
fn texture_pixels(
    renderer: &SceneRenderer,
    texture: &wgpu::Texture,
    [width, height]: [u32; 2],
    timeout: Duration,
) -> Result<Vec<u8>, ClientError> {
    let row_bytes = (width * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
        * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let buffer = renderer.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("native readback"),
        size: u64::from(row_bytes) * u64::from(height),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = renderer.device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row_bytes),
                rows_per_image: Some(height),
            },
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
    renderer.queue.submit([encoder.finish()]);
    let (sender, receiver) = std::sync::mpsc::sync_channel(1);
    buffer.slice(..).map_async(wgpu::MapMode::Read, move |r| {
        let _ = sender.send(r);
    });
    renderer.device.poll(wgpu::PollType::Wait {
        submission_index: None,
        timeout: Some(timeout),
    })?;
    receiver.recv_timeout(timeout)??;
    let mapped = buffer.slice(..).get_mapped_range()?;
    let pixels = mapped
        .chunks_exact(row_bytes as usize)
        .flat_map(|row| row[..(width * 4) as usize].iter().copied())
        .collect();
    drop(mapped);
    buffer.unmap();
    Ok(pixels)
}
#[cfg(test)]
async fn offscreen_frame_pixels(
    frame: &WorldFrame,
    units: &[SceneDraw],
    view: CameraView,
) -> Result<Vec<u8>, ClientError> {
    let mut frame = frame.clone();
    frame.draws.extend_from_slice(units);
    readback(&frame, &[], view, SMOKE_SIZE, None).await
}
// Compatibility for the existing explicit GPU regression fixtures. The live
// application submits SceneDraws directly; these boxes use that same adapter.
#[cfg(test)]
async fn offscreen_pixels(
    world: &WorldScene,
    boxes: &[crate::presentation::SceneBox],
    hud: &[HudRect],
    view: CameraView,
) -> Result<Vec<u8>, ClientError> {
    let mut frame = world.frame(0., false, view.eye, None);
    let cube = Arc::new(three_d_core::Mesh::unit_cube());
    for (i, b) in boxes.iter().enumerate() {
        let (s, c) = b.yaw.sin_cos();
        let [x, y, z] = b.size;
        let [tx, ty, tz] = b.position;
        frame.draws.push(SceneDraw {
            id: format!("compatibility-box-{i}").into(),
            resource_key: "compatibility-cube".into(),
            mesh: Arc::clone(&cube),
            model: three_d_animation::Mat4 {
                elements: [
                    c * x,
                    0.,
                    -s * x,
                    0.,
                    0.,
                    y,
                    0.,
                    0.,
                    s * z,
                    0.,
                    c * z,
                    0.,
                    tx,
                    ty,
                    tz,
                    1.,
                ],
            },
            material: crate::world::DrawMaterial {
                color: b.color.map(|v| {
                    if v <= 0.0031308 {
                        v * 12.92
                    } else {
                        1.055 * v.powf(1. / 2.4) - 0.055
                    }
                }),
                opacity: 1.,
                unlit: false,
                emissive: [0.; 3],
                double_sided: false,
                ground: None,
                water: None,
                texture: None,
            },
            skin: None,
        });
    }
    readback(&frame, hud, view, SMOKE_SIZE, None).await
}
/// The views `outpost_frame_time` and the browser profile (`browser`, #1291) time, the debug
/// viewpoints of the same names in `web/src/world/world-view.ts`.
#[cfg(any(test, target_arch = "wasm32"))]
pub(crate) const FRAME_TIME_VIEWS: [(&str, CameraView); 4] = [
    ("hub", debug_view([5.0, 8.5, 31.0], [-14.0, 3.0, 4.0])),
    ("woods", debug_view([-41.0, 18.0, 16.0], [-69.0, 14.0, 0.0])),
    ("vale", debug_view([0.0, 70.0, 95.0], [0.0, 0.0, -10.0])),
    (
        "lake",
        debug_view([-56.0, 33.0, -39.0], [-87.0, 11.0, -53.0]),
    ),
];

#[cfg(any(test, target_arch = "wasm32"))]
const fn debug_view(eye: [f32; 3], target: [f32; 3]) -> CameraView {
    CameraView {
        field_of_view_degrees: 50.0,
        eye,
        target,
    }
}

/// Where the `crowd` view of `outpost_frame_time` looks: the hub plaza's first two spawn
/// rows, where the crowd's players stand.
#[cfg(any(test, target_arch = "wasm32"))]
pub(crate) const CROWD_VIEW: CameraView = debug_view([0.0, 9.0, 32.0], [0.0, 1.0, 13.0]);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{camera::OrbitCamera, presentation::Presentation};
    use mmorpg_core::{ZoneId, ZoneSimulation};
    use mmorpg_greyhaven::greyhaven_vale;
    use mmorpg_scenery::greyhaven_vale_scenery;
    use std::time::Instant;

    #[test]
    #[ignore = "requires a GPU; regression for bounded native world entry"]
    fn preloading_advances_even_when_each_upload_slice_has_expired() {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async {
            let instance = wgpu::Instance::default();
            let adapter = instance.request_adapter(&Default::default()).await.unwrap();
            let mut renderer =
                SceneRenderer::new(&adapter, wgpu::TextureFormat::Rgba8UnormSrgb, 32, 32)
                    .await
                    .unwrap();
            let frame = WorldFrame {
                eye: [0.; 3],
                forward: [0.; 2],
                art_area: None,
                batches: Vec::new(),
                draws: (0..3)
                    .map(|id| crate::world::SceneDraw {
                        id: format!("loading-{id}").into(),
                        resource_key: format!("loading-{id}").into(),
                        mesh: Arc::new(three_d_core::Mesh::unit_cube()),
                        model: three_d_animation::Mat4::IDENTITY,
                        material: crate::world::DrawMaterial {
                            color: [1.; 3],
                            emissive: [0.; 3],
                            opacity: 1.,
                            unlit: false,
                            double_sided: false,
                            ground: None,
                            water: None,
                            texture: None,
                        },
                        skin: None,
                    })
                    .collect(),
                lighting: crate::environment::Lighting::at(12.),
                particle_sites: Default::default(),
                water_bodies: Default::default(),
                particle_seconds: 0.,
                particles_animated: false,
                impacts: Vec::new(),
                nature: Vec::new(),
                occluders: Vec::new(),
                grass: Vec::new(),
            };
            assert!((0..3).any(|_| renderer.frame.preload(&frame, Instant::now())));
        });
    }

    #[test]
    #[ignore = "requires a GPU; scripts/smoke-native.py runs this explicitly"]
    fn authored_outpost_relief_approaches_render_on_the_native_gpu() {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async {
            let scenery = greyhaven_vale_scenery();
            for [x, z] in [
                [1_050, 650],
                [250, 950],
                [-850, 1_050],
                [-1_100, 2_950],
                [1_050, 2_950],
            ] {
                assert_eq!(scenery.height_at(x, z), 0);
            }
            let world = WorldScene::new(&scenery);
            for (name, view) in [
                (
                    "relief",
                    CameraView {
                        field_of_view_degrees: 50.0,
                        eye: [20.0, 8.0, 39.0],
                        target: [0.0, 0.0, 18.0],
                    },
                ),
                (
                    "hub",
                    CameraView {
                        field_of_view_degrees: 50.0,
                        eye: [5.0, 8.5, 31.0],
                        target: [-14.0, 3.0, 4.0],
                    },
                ),
            ] {
                let pixels = offscreen_pixels(&world, &[], &[], view).await.unwrap();
                let colours: std::collections::BTreeSet<_> = pixels
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|pixel| [pixel[0], pixel[1], pixel[2]])
                    .collect();
                assert!(colours.len() > 100, "{name} must show the rendered Outpost");
                save_smoke_frame(&format!("outpost-relief-{name}.ppm"), &pixels);
                println!("authored Outpost {name} frame: {} colours", colours.len());
            }
        });
    }

    /// The four debug views, then `starter`, the camera a new character gets on entering (the
    /// `OrbitCamera` default at spawn, as `greyhaven_lighting_shots` poses it), and `crowd`,
    /// [`CROWD_VIEW`] over a zone holding as many players as a projection shows (#724).
    /// `MMORPG_PROFILE_VIEW=<name>` times that view alone.
    ///
    /// Advisory frame time (PRINCIPLE-015): the Outpost hub with its units and the woods
    /// (#49), 1280×720, each frame posed, submitted and waited for. Per view it prints the
    /// median, p95, p99 and maximum of the frame's wall time, `render` (prepare, encode,
    /// submission and the wait for the GPU), render-engine's CPU `prepare` and `encode` and the
    /// GPU time (the sum of the passes' timestamp spans, where the adapter has
    /// `TIMESTAMP_QUERY`) over the frames after the first 40, then the first frame alone, the
    /// median GPU time per pass, the work counts of the last frame and the world uploads over
    /// the view, and the raw per-frame lists including the first frames (#692).
    #[test]
    #[ignore = "requires a GPU; manual frame-time measurement"]
    fn outpost_frame_time() {
        use mmorpg_core::ZoneCommand;
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async {
            let content = greyhaven_vale::content();
            let mut zone =
                ZoneSimulation::with_content(ZoneId::new(1), Arc::clone(&content)).unwrap();
            zone.add_player(1).unwrap();
            zone.apply_command(1, 1, ZoneCommand::ChooseClass { class: 1, sex: 0 })
                .unwrap();
            zone.advance_tick().unwrap();
            let projection = zone.snapshot_for_player(1).unwrap();
            let scenery = greyhaven_vale_scenery();
            let world = WorldScene::new(&scenery);
            let start = Instant::now();
            let mut presentation =
                Presentation::new(1, scenery.clone(), Arc::clone(&content), start).unwrap();
            presentation.push(projection, start).unwrap();
            // The crowd: as many players as a projection shows, on the plaza's spawn grid (two
            // rows of 32, one metre apart), each with a class and sex of its own.
            // `MMORPG_PROFILE_CROWD=<players>` stands fewer there (#1421).
            let crowd_size = std::env::var("MMORPG_PROFILE_CROWD")
                .ok()
                .and_then(|value| value.parse::<u32>().ok())
                .map_or(mmorpg_core::MAX_VISIBLE_ENTITIES as u32, |players| {
                    players.clamp(1, mmorpg_core::MAX_VISIBLE_ENTITIES as u32)
                });
            let mut crowd =
                ZoneSimulation::with_content(ZoneId::new(1), Arc::clone(&content)).unwrap();
            for player in 1..=crowd_size {
                crowd.add_player(player).unwrap();
                let [class, sex] = [player % 7, player / 7 % 2].map(|code| code as u8);
                crowd
                    .apply_command(player, 1, ZoneCommand::ChooseClass { class, sex })
                    .unwrap();
            }
            crowd.advance_tick().unwrap();
            let mut crowded =
                Presentation::new(1, scenery.clone(), Arc::clone(&content), start).unwrap();
            crowded
                .push(crowd.snapshot_for_player(1).unwrap(), start)
                .unwrap();
            let starter = presentation.camera_view(&mut OrbitCamera::default(), &world, start);
            let only = std::env::var("MMORPG_PROFILE_VIEW").ok();
            // `MMORPG_PROFILE_POSE=<eye x,y,z>/<target x,y,z>` (metres) also times that view as
            // `pose` (#1693): an area the fixed views do not look at.
            let pose = std::env::var("MMORPG_PROFILE_POSE").ok().map(|value| {
                let point = |text: &str| -> [f32; 3] {
                    let axes: Vec<f32> = text.split(',').map(|v| v.trim().parse().unwrap()).collect();
                    [axes[0], axes[1], axes[2]]
                };
                let (eye, target) = value
                    .split_once('/')
                    .expect("MMORPG_PROFILE_POSE is <eye x,y,z>/<target x,y,z>");
                ("pose".to_owned(), debug_view(point(eye), point(target)), false, None)
            });
            // `MMORPG_PROFILE_REVIEW_POSES=<name>,<name>` also times those fixed poses of
            // `scripts/review-poses.json` under their own names, each at its `hour` (#1713).
            let review: Vec<(String, CameraView, bool, Option<f32>)> = std::env::var("MMORPG_PROFILE_REVIEW_POSES")
                .ok()
                .map(|names| {
                    let manifest: serde_json::Value = serde_json::from_str(
                        &std::fs::read_to_string(
                            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                                .join("../../scripts/review-poses.json"),
                        )
                        .unwrap(),
                    )
                    .unwrap();
                    let point = |value: &serde_json::Value| -> [f32; 3] {
                        std::array::from_fn(|axis| value[axis].as_f64().unwrap() as f32)
                    };
                    names
                        .split(',')
                        .map(|name| {
                            let pose = manifest["poses"]
                                .as_array()
                                .unwrap()
                                .iter()
                                .find(|pose| pose["name"] == name)
                                .unwrap_or_else(|| panic!("no review pose {name}"));
                            (
                                name.to_owned(),
                                debug_view(point(&pose["eye"]), point(&pose["target"])),
                                false,
                                pose["hour"].as_f64().map(|hour| hour as f32),
                            )
                        })
                        .collect()
                })
                .unwrap_or_default();
            let views: Vec<_> = FRAME_TIME_VIEWS
                .map(|(name, view)| (name.to_owned(), view, false, None))
                .into_iter()
                .chain([
                    ("starter".to_owned(), starter, false, None),
                    ("crowd".to_owned(), CROWD_VIEW, true, None),
                ])
                .chain(pose)
                .chain(review)
                .filter(|(name, ..)| only.as_deref().is_none_or(|only| only.split(',').any(|only| only == name)))
                .collect();
            assert!(!views.is_empty(), "MMORPG_PROFILE_VIEW names no view");
            // `MMORPG_PROFILE_SIZE=<width>x<height>` renders another resolution (#1381).
            let size: [u32; 2] = std::env::var("MMORPG_PROFILE_SIZE").map_or([1280, 720], |value| {
                let parsed = value.split_once('x').and_then(|(width, height)| {
                    Some([width.parse().ok()?, height.parse().ok()?])
                });
                parsed.expect("MMORPG_PROFILE_SIZE is <width>x<height>")
            });
            let instance = wgpu::Instance::default();
            let adapter = instance.request_adapter(&Default::default()).await.unwrap();
            let format = wgpu::TextureFormat::Rgba8UnormSrgb;
            let started = Instant::now();
            let mut renderer = SceneRenderer::new(&adapter, format, size[0], size[1])
                .await
                .unwrap();
            let created = started.elapsed();
            // `MMORPG_PROFILE_AA=taa` anti-aliases temporally (#1791), its pipelines warmed up
            // after the renderer's own as the player's setting is; `startup` prints both
            // warm-ups (with an empty driver shader cache, a first launch's).
            let taa = std::env::var("MMORPG_PROFILE_AA").is_ok_and(|aa| aa == "taa");
            let started = Instant::now();
            if taa {
                let quality = mmorpg_presentation::quality::GraphicsQuality::High;
                renderer.set_quality(&crate::settings::Graphics {
                    quality,
                    preset: *quality.preset(),
                    render_scale: crate::settings::RenderScale::Fixed(1.),
                    temporal_anti_aliasing: true,
                });
            }
            println!(
                "startup renderer_ms={:.0} anti_aliasing_ms={:.0}",
                created.as_secs_f64() * 1e3,
                started.elapsed().as_secs_f64() * 1e3
            );
            let target = renderer.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("frame time"),
                size: wgpu::Extent3d {
                    width: size[0],
                    height: size[1],
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            let target_texture = target;
            let target = target_texture.create_view(&Default::default());
            // `MMORPG_PROFILE_QUALITY=<low|medium|high>` draws at that graphics preset (#1383),
            // its render scale included; without it the renderer draws as `high` does.
            let quality = std::env::var("MMORPG_PROFILE_QUALITY").ok().map(|name| {
                mmorpg_presentation::quality::GraphicsQuality::from_name(&name)
                    .expect("MMORPG_PROFILE_QUALITY is low, medium or high")
            });
            if let Some(quality) = quality {
                let preset = *quality.preset();
                renderer.set_quality(&crate::settings::Graphics {
                    quality,
                    preset,
                    render_scale: crate::settings::RenderScale::Fixed(preset.render_scale as f32),
                    temporal_anti_aliasing: taa,
                });
                world.set_lod_bias(preset.lod_bias);
                presentation.set_lod_bias(preset.lod_bias);
                let ambient = preset.world_detail != mmorpg_presentation::quality::GraphicsQuality::Low;
                presentation.set_ambient(ambient);
                crowded.set_ambient(ambient);
            }
            let timed = renderer
                .device
                .features()
                .contains(wgpu::Features::TIMESTAMP_QUERY);
            if timed {
                renderer.frame.enable_gpu_timing(&renderer.device);
            }
            let particles_enabled = std::env::var_os("MMORPG_PROFILE_NO_PARTICLES").is_none();
            // `MMORPG_PROFILE_PHASE3=off` draws without the ground mist, its light shafts and
            // the reflections' coarser nature (#1713): the same build's before; `both` times
            // each view without them as `<view>@before`, then with them.
            let phase3 = std::env::var("MMORPG_PROFILE_PHASE3").unwrap_or_default();
            // `MMORPG_PROFILE_VARIANTS=<name>:<knob>,<knob>;<name>:…` times each view once per
            // variant as `<view>@<name>` (#1719), in one process: `nograss` leaves out the
            // meadow grass and flowers, `floors=<four digits>` sets the coarsest level settled
            // nature casts per sun cascade, `shafts=off|half|full`, `ssao=off|low|medium|high`
            // and `phase3=off` override the preset, `figlods=off` draws dressed figures at lod0
            // (#1735), `detail=off` draws kit stone without its detail normals and moss (#1745),
            // `aa=taa|msaa` anti-aliases temporally or by 4× MSAA and `crown=off` draws trees
            // without their crown volume (#1791), `life=off|unlit` draws without the ambient
            // life or with it unlit, as before #1759;
            // an empty variant is the shipped frame. An
            // area's art pass before it (#1750): `hide=<x0>/<z0>/<x1>/<z1>` leaves out the meadow
            // and old-growth kits' placements in that rectangle (metres), `mist=<path>` draws the
            // mist of that file instead of `content/greyhaven/mist.json` and `animals=off` the
            // ambient animals.
            let variants: Vec<(String, super::frame::Review, (bool, bool))> =
                std::env::var("MMORPG_PROFILE_VARIANTS")
                    .ok()
                    .map(|spec| {
                        spec.split(';')
                            .map(|variant| {
                                let (name, knobs) = variant.split_once(':').unwrap_or((variant, ""));
                                let mut review = super::frame::Review::SHIPPED;
                                let mut shown = true;
                                let mut animals = true;
                                for knob in knobs.split(',').filter(|knob| !knob.is_empty()) {
                                    let (key, value) = knob.split_once('=').unwrap_or((knob, ""));
                                    match key {
                                        "nograss" => review.grass = false,
                                        "floors" => {
                                            let digits: Vec<usize> = value
                                                .chars()
                                                .map(|c| c.to_digit(10).unwrap() as usize)
                                                .collect();
                                            review.shadow_floors = digits.try_into().unwrap();
                                        }
                                        "shafts" => {
                                            review.shafts = Some(match value {
                                                "off" => render_engine::height_fog::LightShafts::Off,
                                                "half" => render_engine::height_fog::LightShafts::Half,
                                                _ => render_engine::height_fog::LightShafts::Full,
                                            });
                                        }
                                        "ssao" => {
                                            use render_engine::renderer::AmbientOcclusionQuality as Q;
                                            review.occlusion = Some(match value {
                                                "off" => None,
                                                "low" => Some(Q::Low),
                                                "high" => Some(Q::High),
                                                _ => Some(Q::Medium),
                                            });
                                        }
                                        "phase3" => shown = value != "off",
                                        "backlight" => review.backlight = Some(value != "off"),
                                        "figlods" => review.figure_lods = value != "off",
                                        "detail" => review.surface_detail = value != "off",
                                        "aa" => review.taa = Some(value == "taa"),
                                        "crown" => review.crown = value != "off",
                                        "life" => {
                                            review.life = value != "off";
                                            review.life_lit = value != "unlit";
                                        }
                                        "animals" => animals = value != "off",
                                        "hide" => {
                                            let rect: Vec<f32> = value
                                                .split('/')
                                                .map(|v| v.parse().expect("hide=<x0>/<z0>/<x1>/<z1>"))
                                                .collect();
                                            review.hidden = Some(
                                                rect.try_into().expect("hide=<x0>/<z0>/<x1>/<z1>"),
                                            );
                                        }
                                        "mist" => {
                                            let json = std::fs::read_to_string(value)
                                                .unwrap_or_else(|error| panic!("{value}: {error}"));
                                            review.mist = Some(Vec::leak(
                                                mmorpg_presentation::mist::authored_areas(&json)
                                                    .unwrap(),
                                            ));
                                        }
                                        "refl" => {
                                            let [scale, planes, bias] = value
                                                .split('/')
                                                .collect::<Vec<_>>()
                                                .try_into()
                                                .expect("refl=<scale>/<planes>/<lod bias>");
                                            review.reflections = Some((
                                                scale.parse().unwrap(),
                                                planes.parse().unwrap(),
                                                bias.parse().unwrap(),
                                            ));
                                        }
                                        other => panic!("unknown profile knob {other}"),
                                    }
                                }
                                (name.to_owned(), review, (shown, animals))
                            })
                            .collect()
                    })
                    .unwrap_or_default();
            let views: Vec<_> = views
                .into_iter()
                .flat_map(|(name, view, crowd, hour)| {
                    let shipped = super::frame::Review::SHIPPED;
                    let mut timed: Vec<_> = variants
                        .iter()
                        .map(|(variant, review, shown)| {
                            (format!("{name}@{variant}"), view, crowd, hour, *shown, *review)
                        })
                        .collect();
                    if timed.is_empty() {
                        if phase3 == "both" {
                            timed.push((
                                format!("{name}@before"),
                                view,
                                crowd,
                                hour,
                                (false, true),
                                shipped,
                            ));
                        }
                        timed.push((name, view, crowd, hour, (phase3 != "off", true), shipped));
                    }
                    timed
                })
                .collect();
            // `MMORPG_PROFILE_LOOKS=default,painterly,...` times each view under each art-direction
            // look (#1722) as `<view>@<look>`, read from `content/greyhaven/looks/<look>.json` at
            // run time, so a look's file can be tuned between runs (`default` is Greyhaven's as
            // built, `greyhaven` its file, `base` the look before #1727: the hour curves alone).
            let looks: Vec<(String, Option<mmorpg_presentation::look::Look>)> =
                std::env::var("MMORPG_PROFILE_LOOKS").map_or_else(
                    |_| vec![(String::new(), None)],
                    |names| {
                        names
                            .split(',')
                            .map(|name| {
                                let look = (name != "default").then(|| {
                                    if name == "base" {
                                        return mmorpg_presentation::look::Look::default();
                                    }
                                    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                                        .join(format!("../../content/greyhaven/looks/{name}.json"));
                                    mmorpg_presentation::look::Look::from_json(
                                        &std::fs::read_to_string(&path)
                                            .unwrap_or_else(|error| panic!("{path:?}: {error}")),
                                    )
                                    .unwrap()
                                });
                                (format!("@{name}"), look)
                            })
                            .collect()
                    },
                );
            let views: Vec<_> = views
                .into_iter()
                .flat_map(|(name, view, crowd, hour, shown, review)| {
                    looks.iter().map(move |(suffix, look)| {
                        (
                            format!("{name}{suffix}"),
                            view,
                            crowd,
                            hour,
                            shown,
                            review,
                            look.clone(),
                        )
                    })
                })
                .collect();
            let info = adapter.get_info();
            let (resolved, render_scale) = renderer.frame.quality();
            println!(
                "adapter={} backend={:?} driver={} driver_info={} size={}x{} gpu_timestamps={timed} lights={:?} particles_enabled={particles_enabled} quality={} shadows={} render_scale={render_scale} degradations={:?}",
                info.name,
                info.backend,
                info.driver,
                info.driver_info,
                size[0],
                size[1],
                renderer.frame.light_assignment(),
                quality.map_or("default", |quality| quality.name()),
                resolved.profile.name(),
                resolved.degradations,
            );
            // Statistics leave out the first frames of each view (uploads, pipeline
            // creation); the first frame and the raw lists keep them.
            const WARM: usize = 40;
            let samples = std::env::var("MMORPG_PROFILE_FRAMES")
                .ok()
                .and_then(|value| value.parse::<usize>().ok())
                .filter(|count| *count >= 8)
                .unwrap_or(240);
            let warmup = WARM.min(samples / 4);
            let ms = |span: Duration| span.as_secs_f64() * 1e3;
            let stats = |name: &str, samples: &[f64]| {
                let mut warm = samples.get(warmup..).unwrap_or_default().to_vec();
                if warm.is_empty() {
                    return format!("{name} n/a");
                }
                warm.sort_by(f64::total_cmp);
                let at = |percent: usize| warm[(warm.len() * percent / 100).min(warm.len() - 1)];
                format!(
                    "{name} median={:.2} p95={:.2} p99={:.2} max={:.2} first={:.2}",
                    at(50),
                    at(95),
                    at(99),
                    warm[warm.len() - 1],
                    samples[0]
                )
            };
            let list = |samples: &[f64]| {
                samples
                    .iter()
                    .map(|value| format!("{value:.2}"))
                    .collect::<Vec<_>>()
                    .join(",")
            };
            for (name, view, crowd_view, hour, (shown, animals), review, look) in views {
                renderer.frame.show_phase3(shown);
                renderer.frame.review(review);
                crate::presentation::review_figure_lods(review.figure_lods);
                renderer.frame.set_look(look);
                let presentation = if crowd_view {
                    &mut crowded
                } else {
                    &mut presentation
                };
                presentation.set_ambient(
                    animals
                        && quality.is_none_or(|quality| {
                            quality.preset().world_detail
                                != mmorpg_presentation::quality::GraphicsQuality::Low
                        }),
                );
                let [mut frames, mut renders, mut prepares, mut encodes, mut gpus] =
                    std::array::from_fn(|_| Vec::new());
                let [mut presents, mut resolves] = std::array::from_fn(|_| Vec::new());
                let mut particle_steps = Vec::new();
                // GPU time per pass label (several sky or shadow passes summed), in pass order.
                let mut passes: Vec<(&str, Vec<f64>)> = Vec::new();
                let world_before = renderer.frame.profile().world;
                for index in 0..samples {
                    let now = start
                        + Duration::from_millis(
                            16 * u64::try_from(index).expect("benchmark frame index fits u64"),
                        );
                    let begin = Instant::now();
                    let mut frame = presentation.frame(&world, now, view);
                    if let Some(hour) = hour {
                        frame.lighting.set_hour(hour);
                    }
                    frame.particles_animated &= particles_enabled;
                    let rendering = Instant::now();
                    presents.push(ms(rendering - begin));
                    renderer.render(&target, &frame, &[], view, None).unwrap();
                    renderer
                        .device
                        .poll(wgpu::PollType::Wait {
                            submission_index: None,
                            // The manual profile also runs on software Vulkan, where the
                            // first full-scene shader compilation exceeds ten seconds.
                            timeout: Some(Duration::from_secs(120)),
                        })
                        .unwrap();
                    frames.push(ms(begin.elapsed()));
                    renders.push(ms(rendering.elapsed()));
                    let profile = renderer.frame.profile();
                    resolves.push(ms(profile.instances));
                    prepares.push(ms(profile.prepare));
                    encodes.push(ms(profile.encode));
                    particle_steps.push(ms(profile.particle_step));
                    let Some(spans) = renderer
                        .frame
                        .gpu_passes(&renderer.device, &renderer.queue)
                        .unwrap()
                    else {
                        continue;
                    };
                    gpus.push(spans.iter().map(|(_, span)| span).sum());
                    let mut summed: Vec<(&str, f64)> = Vec::new();
                    for (label, span) in spans {
                        match summed.iter_mut().find(|(seen, _)| *seen == label) {
                            Some((_, total)) => *total += span,
                            None => summed.push((label, span)),
                        }
                    }
                    for (label, span) in summed {
                        match passes.iter_mut().find(|(seen, _)| *seen == label) {
                            Some((_, samples)) => samples.push(span),
                            None => passes.push((label, vec![span])),
                        }
                    }
                }
                println!(
                    "view={name} {} | {} | {} | {} | {} | {} | {} | {}",
                    stats("frame_ms", &frames),
                    stats("render_ms", &renders),
                    stats("prepare_ms", &prepares),
                    stats("encode_ms", &encodes),
                    stats("presentation_ms", &presents),
                    stats("instances_ms", &resolves),
                    stats("particle_step_cpu_ms", &particle_steps),
                    stats("gpu_ms", &gpus),
                );
                let passes: Vec<_> = passes
                    .iter_mut()
                    .map(|(label, samples)| {
                        let skip = warmup.min(samples.len() - 1);
                        let warm = &mut samples[skip..];
                        warm.sort_by(f64::total_cmp);
                        format!("{}={:.3}", label.replace(' ', "_"), warm[warm.len() / 2])
                    })
                    .collect();
                println!("view={name} gpu_pass_median_ms {}", passes.join(" "));                let profile = renderer.frame.profile();
                println!(
                    "view={name} prepare_work {:?} world_work_over_view {:?}",
                    profile.work,
                    profile.world - world_before
                );
                // `MMORPG_PROFILE_SHOTS=<dir>` saves the view's next frame as `frame-<view>.png`
                // (#1421): after the same frames at the same clock, two builds' shots match.
                if let Some(directory) = std::env::var_os("MMORPG_PROFILE_SHOTS") {
                    let directory = std::path::PathBuf::from(directory);
                    std::fs::create_dir_all(&directory).unwrap();
                    let now = start
                        + Duration::from_millis(
                            16 * u64::try_from(samples).expect("benchmark frame count fits u64"),
                        );
                    let mut frame = presentation.frame(&world, now, view);
                    if let Some(hour) = hour {
                        frame.lighting.set_hour(hour);
                    }
                    // The timed renderer draws the shot, so the graphics preset applies to it.
                    renderer.render(&target, &frame, &[], view, None).unwrap();
                    let pixels = texture_pixels(
                        &renderer,
                        &target_texture,
                        size,
                        Duration::from_secs(120),
                    )
                    .unwrap();
                    image::save_buffer(
                        directory.join(format!("frame-{name}.png")),
                        &pixels,
                        size[0],
                        size[1],
                        image::ExtendedColorType::Rgba8,
                    )
                    .unwrap();
                }
                println!("view={name} raw frame_ms=[{}]", list(&frames));
                println!("view={name} raw render_ms=[{}]", list(&renders));
                println!("view={name} raw gpu_ms=[{}]", list(&gpus));
            }
        });
    }

    /// GPU particle lifecycle (#769): a new scene replaces the environment emitters, a moved
    /// camera keeps them and reduced motion retires them; repeated confirmed impacts reuse the
    /// same few burst emitters, stay within their capacity and die out after their sequence.
    /// No server tick or projection drives the environment particles.
    #[test]
    #[ignore = "requires a GPU; native particle lifetime"]
    fn greyhaven_particle_lifetime() {
        use crate::world::{ImpactBurst, ImpactKind};
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async {
            let scenery = greyhaven_vale_scenery();
            let world = WorldScene::new(&scenery);
            let view = CameraView {
                field_of_view_degrees: 50.0,
                eye: [5.0, 8.5, 31.0],
                target: [-14.0, 3.0, 4.0],
            };
            let adapter = wgpu::Instance::default()
                .request_adapter(&Default::default())
                .await
                .unwrap();
            let mut renderer =
                SceneRenderer::new(&adapter, wgpu::TextureFormat::Rgba8UnormSrgb, 640, 360)
                    .await
                    .unwrap();
            let target = renderer.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("particle lifetime"),
                size: wgpu::Extent3d {
                    width: 640,
                    height: 360,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8UnormSrgb,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            });
            let target = target.create_view(&Default::default());
            let first = world.frame(0.0, true, view.eye, None);
            let sites = &first.particle_sites;
            assert!(!sites.campfires.is_empty() && !sites.mist.is_empty());
            let environment = 3 * sites.campfires.len() + sites.mist.len();
            renderer.render(&target, &first, &[], view, None).unwrap();
            assert_eq!(renderer.frame.environment_emitter_count(), environment);

            // Repeated confirmed impacts at 60 Hz for two thirds of a second, then quiet.
            let moved = CameraView {
                eye: [view.eye[0] + 3.0, view.eye[1], view.eye[2]],
                ..view
            };
            let impacts = [
                (ImpactKind::Hit, [-2.0, 3.0, 12.0]),
                (ImpactKind::Hit, [-4.0, 3.0, 10.0]),
                (ImpactKind::Block, [-3.0, 3.0, 11.0]),
            ]
            .map(|(kind, position)| ImpactBurst {
                kind,
                position,
                direction: [0.0, 0.0, -1.0],
            });
            let mut seconds = 0.0;
            for step in 0..40 {
                seconds += 1.0 / 60.0;
                let mut frame = world.frame(seconds, true, moved.eye, None);
                if step % 2 == 0 {
                    frame.impacts = impacts.to_vec();
                }
                renderer.render(&target, &frame, &[], moved, None).unwrap();
            }
            assert_eq!(renderer.frame.environment_emitter_count(), environment);
            let alive = renderer.frame.alive_particles().await;
            assert_eq!(alive.len(), environment + 6, "impacts reuse six emitters");
            let impact_ids = renderer.frame.impact_emitters();
            let impact_alive = |alive: &[(render_engine::world::EmitterId, u32)]| {
                alive
                    .iter()
                    .filter(|(id, _)| impact_ids.contains(id))
                    .map(|(_, count)| *count)
                    .collect::<Vec<_>>()
            };
            let during = impact_alive(&alive);
            println!("impact particles alive during the bursts: {during:?}");
            assert!(during.iter().any(|count| *count > 0));
            assert!(during.iter().all(|count| *count <= 128));
            for _ in 0..60 {
                seconds += 1.0 / 60.0;
                let frame = world.frame(seconds, true, moved.eye, None);
                renderer.render(&target, &frame, &[], moved, None).unwrap();
            }
            let after = impact_alive(&renderer.frame.alive_particles().await);
            assert!(after.iter().all(|count| *count == 0), "{after:?}");

            // A newly loaded world with the same sites is nevertheless a new source owner, so
            // it must replace the previous set, never accumulate emitters.
            let next = WorldScene::new(&scenery);
            renderer
                .render(
                    &target,
                    &next.frame(seconds, true, moved.eye, None),
                    &[],
                    moved,
                    None,
                )
                .unwrap();
            assert_eq!(renderer.frame.environment_emitter_count(), environment);
            assert_eq!(
                renderer.frame.alive_particles().await.len(),
                environment + 6
            );
            renderer
                .render(
                    &target,
                    &next.frame(seconds + 0.016, false, moved.eye, None),
                    &[],
                    moved,
                    None,
                )
                .unwrap();
            assert_eq!(renderer.frame.environment_emitter_count(), 0);
            assert_eq!(renderer.frame.alive_particles().await.len(), 6);
        });
    }

    /// Reviewable GPU particle evidence (#769), as PNGs in `MMORPG_PARTICLE_SHOTS`: a campfire
    /// by day and night after five seconds of genuine GPU simulation, mist on Stillwater Lake
    /// at dawn, and confirmed hit and block bursts from a gameplay camera a fifth of a second
    /// after they landed.
    #[test]
    #[ignore = "requires GPU; manual native particle screenshots"]
    fn greyhaven_particle_shots() {
        use crate::world::{ImpactBurst, ImpactKind};
        let Some(directory) = std::env::var_os("MMORPG_PARTICLE_SHOTS") else {
            return;
        };
        let directory = std::path::PathBuf::from(directory);
        std::fs::create_dir_all(&directory).unwrap();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async {
            let world = WorldScene::new(&greyhaven_vale_scenery());
            let sites = Arc::clone(&world.frame(0.0, false, [0.0; 3], None).particle_sites);
            let fire = sites.campfires[0];
            let view = CameraView {
                field_of_view_degrees: 50.0,
                eye: [fire[0] + 6.0, fire[1] + 2.9, fire[2] + 7.0],
                target: [fire[0], fire[1] + 0.8, fire[2]],
            };
            let size = [1280, 720];
            let save = |name: &str, pixels: &[u8]| {
                image::save_buffer(
                    directory.join(format!("particles-{name}.png")),
                    pixels,
                    size[0],
                    size[1],
                    image::ExtendedColorType::Rgba8,
                )
                .unwrap();
            };
            let shot = |frames: Vec<(WorldFrame, CameraView)>, prewarm: u32| {
                readback_sequence(frames, &[], size, None, prewarm, Duration::from_secs(120))
            };
            let mut daytime = None;
            for (name, hour) in [("campfire-day", 15.0), ("campfire-night", 22.0)] {
                let mut frame = world.frame(5.0, true, view.eye, None);
                frame.lighting.hour = hour;
                let pixels = shot(vec![(frame, view)], 300).await.unwrap();
                save(name, &pixels);
                daytime.get_or_insert(pixels);
            }
            let mut baseline = world.frame(5.0, true, view.eye, None);
            baseline.lighting.hour = 15.0;
            baseline.particles_animated = false;
            let without = shot(vec![(baseline, view)], 0).await.unwrap();
            let changed = daytime
                .unwrap()
                .as_chunks::<4>()
                .0
                .iter()
                .zip(without.as_chunks::<4>().0.iter())
                .filter(|(a, b)| a != b)
                .count();
            println!(
                "campfire particles change {changed} of {} pixels",
                size[0] * size[1]
            );
            assert!(changed > 0, "the GPU campfire must be visible");

            let lake = sites.mist[0];
            let mist_view = CameraView {
                field_of_view_degrees: 50.0,
                eye: [
                    lake.centre[0],
                    lake.centre[1] + 4.0,
                    lake.centre[2] + lake.half[1] + 14.0,
                ],
                target: [lake.centre[0], lake.centre[1] + 0.5, lake.centre[2]],
            };
            let mut dawn = world.frame(5.0, true, mist_view.eye, None);
            dawn.lighting.hour = 6.5;
            save(
                "mist-dawn",
                &shot(vec![(dawn, mist_view)], 300).await.unwrap(),
            );

            // Over the shoulder of a player facing the fire, as the orbit camera frames it.
            let struck = [fire[0] + 1.5, fire[1] + 0.9, fire[2] + 1.5];
            let gameplay = CameraView {
                field_of_view_degrees: 60.0,
                eye: [struck[0] + 3.5, struck[1] + 1.6, struck[2] + 4.5],
                target: struck,
            };
            let mut frames = Vec::new();
            for step in 0..=12 {
                let mut frame = world.frame(5.0 + f64::from(step) / 60.0, true, gameplay.eye, None);
                frame.lighting.hour = 17.0;
                if step == 0 {
                    frame.impacts = vec![
                        ImpactBurst {
                            kind: ImpactKind::Hit,
                            position: struck,
                            direction: [-0.6, 0.0, -0.8],
                        },
                        ImpactBurst {
                            kind: ImpactKind::Block,
                            position: [struck[0] + 1.4, struck[1], struck[2] - 0.6],
                            direction: [0.8, 0.0, -0.6],
                        },
                    ];
                }
                frames.push((frame, gameplay));
            }
            save("impacts", &shot(frames, 120).await.unwrap());
        });
    }

    /// Reviewable lighting evidence (#529): the Outpost at noon, dusk and night, and a
    /// campfire and the lantern post by night, the woods' levels of detail and the
    /// `outpost_frame_time` views at the zone's hour (`re9-frame-*`), as PNGs in
    /// `MMORPG_LIGHTING_SHOTS` with each shot's pose and hour in `views.json`.
    ///
    /// The browser captures the same shots (scripts/capture-browser-reference.py), so both
    /// differ only in rendering (#753): the browser's default character (a male Warden), and
    /// reduced motion, which holds the flames' flicker, the reeds and the idle poses still and
    /// switches levels of detail at once instead of cross-fading.
    #[test]
    #[ignore = "requires a GPU; manual lighting evidence"]
    fn greyhaven_lighting_shots() {
        use mmorpg_core::ZoneCommand;
        let Some(directory) = std::env::var_os("MMORPG_LIGHTING_SHOTS") else {
            return;
        };
        let directory = std::path::PathBuf::from(directory);
        std::fs::create_dir_all(&directory).unwrap();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async {
            let content = greyhaven_vale::content();
            let mut zone =
                ZoneSimulation::with_content(ZoneId::new(1), Arc::clone(&content)).unwrap();
            zone.add_player(1).unwrap();
            zone.apply_command(1, 1, ZoneCommand::ChooseClass { class: 0, sex: 1 })
                .unwrap();
            zone.advance_tick().unwrap();
            let projection = zone.snapshot_for_player(1).unwrap();
            let scenery = greyhaven_vale_scenery();
            let world = WorldScene::new(&scenery);
            let now = Instant::now();
            let mut presentation =
                Presentation::new(1, scenery.clone(), Arc::clone(&content), now).unwrap();
            presentation.set_reduced_motion(true);
            presentation.push(projection, now).unwrap();
            let hub = presentation.camera_view(&mut OrbitCamera::default(), &world, now);
            let lights = world.frame(0.0, false, hub.eye, None).lighting.point_lights;
            let near = |light: &crate::environment::PointLight| CameraView {
                field_of_view_degrees: 50.0,
                eye: [
                    light.position[0] + 5.0,
                    light.position[1] + 2.5,
                    light.position[2] + 6.0,
                ],
                target: [
                    light.position[0],
                    light.position[1] - 1.2,
                    light.position[2],
                ],
            };
            let campfire = near(lights.first().unwrap());
            let lantern = near(lights.last().unwrap());
            let size = [1280, 720];
            // The woods (#49) near, at the debug `woods` viewpoint and far, so the trees show
            // each level of detail.
            let woods = |along: f32, rise: f32| {
                let (eye, target) = ([-41.0f32, 18.0, 16.0], [-69.0f32, 14.0, 0.0]);
                CameraView {
                    field_of_view_degrees: 50.0,
                    eye: std::array::from_fn(|axis| {
                        eye[axis] + (target[axis] - eye[axis]) * along + [0.0, rise, 0.0][axis]
                    }),
                    target,
                }
            };
            // `None` keeps the zone's own hour, as `outpost_frame_time` renders it.
            let shots = [
                ("noon", Some(12.0), hub),
                ("dusk", Some(17.8), hub),
                ("night", Some(23.5), hub),
                ("torch-campfire", Some(22.0), campfire),
                ("torch-lantern", Some(22.0), lantern),
                ("woods-near", Some(15.0), woods(0.62, 0.0)),
                ("woods-mid", Some(15.0), woods(0.0, 0.0)),
                ("woods-far", Some(15.0), woods(-2.5, 22.0)),
            ];
            let shots = shots
                .map(|(name, hour, view)| (name.to_owned(), hour, view))
                .into_iter()
                .chain(FRAME_TIME_VIEWS.map(|(name, view)| (format!("frame-{name}"), None, view)));
            // Each shot's pose and hour, so the browser can be captured the same way
            // (scripts/capture-browser-reference.py).
            let mut manifest = Vec::new();
            for (index, (name, hour, view)) in shots.enumerate() {
                // Settle the trees' cross-fades at this view before the shot.
                let now = now + Duration::from_secs(2 * index as u64);
                for step in 0..4 {
                    let _ = presentation.frame(
                        &world,
                        now - Duration::from_millis(250 * (4 - step)),
                        view,
                    );
                }
                let mut frame = presentation.frame(&world, now, view);
                if let Some(hour) = hour {
                    // The shot's hour sets the fog colour too, as in the browser capture
                    // (render-engine#102); the content's lights stay.
                    frame.lighting.set_hour(hour);
                }
                let pixels = readback(&frame, &[], view, size, None).await.unwrap();
                image::save_buffer(
                    directory.join(format!("re9-{name}.png")),
                    &pixels,
                    size[0],
                    size[1],
                    image::ExtendedColorType::Rgba8,
                )
                .unwrap();
                println!("saved re9-{name}.png");
                manifest.push(serde_json::json!({
                    "name": name,
                    "hour": frame.lighting.hour,
                    "fieldOfViewDegrees": view.field_of_view_degrees,
                    "eye": view.eye,
                    "target": view.target,
                }));
            }
            let manifest = serde_json::json!({ "size": size, "shots": manifest });
            std::fs::write(
                directory.join("views.json"),
                serde_json::to_string_pretty(&manifest).unwrap() + "\n",
            )
            .unwrap();
        });
    }

    /// Native frames at the browser review shots' named poses (#865): every fixed `eye`/`target`
    /// pose (metres) in `scripts/review-poses.json`, or `MMORPG_REVIEW_POSES`, as `<name>.png` in
    /// `MMORPG_REVIEW_SHOTS`, 1440×900 at the pose's `hour` (#1693) or else the zone's.
    /// Entity-relative and player poses are the browser's alone.
    /// `scripts/smoke-native.py --review-shots DIR` runs it.
    #[test]
    #[ignore = "requires a GPU; scripts/smoke-native.py --review-shots runs this explicitly"]
    fn review_pose_shots() {
        use mmorpg_core::ZoneCommand;
        let Some(directory) = std::env::var_os("MMORPG_REVIEW_SHOTS") else {
            return;
        };
        let directory = std::path::PathBuf::from(directory);
        std::fs::create_dir_all(&directory).unwrap();
        let poses = std::env::var_os("MMORPG_REVIEW_POSES").map_or_else(
            || {
                std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../../scripts/review-poses.json")
            },
            std::path::PathBuf::from,
        );
        let manifest: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(poses).unwrap()).unwrap();
        let point = |value: &serde_json::Value| -> Option<[f32; 3]> {
            let axes = value.as_array()?;
            let axis = |index: usize| axes.get(index)?.as_f64().map(|v| v as f32);
            Some([axis(0)?, axis(1)?, axis(2)?])
        };
        let views: Vec<(String, CameraView, Option<f32>)> = manifest["poses"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|pose| {
                Some((
                    pose["name"].as_str()?.to_owned(),
                    debug_view(point(&pose["eye"])?, point(&pose["target"])?),
                    pose["hour"].as_f64().map(|hour| hour as f32),
                ))
            })
            .collect();
        assert!(!views.is_empty(), "the review poses name no fixed pose");
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async {
            let content = greyhaven_vale::content();
            let mut zone =
                ZoneSimulation::with_content(ZoneId::new(1), Arc::clone(&content)).unwrap();
            zone.add_player(1).unwrap();
            zone.apply_command(1, 1, ZoneCommand::ChooseClass { class: 0, sex: 1 })
                .unwrap();
            zone.advance_tick().unwrap();
            let projection = zone.snapshot_for_player(1).unwrap();
            let scenery = greyhaven_vale_scenery();
            let world = WorldScene::new(&scenery);
            let now = Instant::now();
            let mut presentation =
                Presentation::new(1, scenery.clone(), Arc::clone(&content), now).unwrap();
            presentation.set_reduced_motion(true);
            presentation.push(projection, now).unwrap();
            let size = [1440, 900];
            for (index, (name, view, hour)) in views.into_iter().enumerate() {
                // Settle the levels of detail at this view before the shot.
                let now = now + Duration::from_secs(2 * index as u64);
                for step in 0..4 {
                    let _ = presentation.frame(
                        &world,
                        now - Duration::from_millis(250 * (4 - step)),
                        view,
                    );
                }
                let mut frame = presentation.frame(&world, now, view);
                if let Some(hour) = hour {
                    // The sky, sun and fog at the pose's hour, as `greyhaven_lighting_shots`.
                    frame.lighting.set_hour(hour);
                }
                let pixels = readback(&frame, &[], view, size, None).await.unwrap();
                let path = directory.join(format!("{name}.png"));
                image::save_buffer(
                    &path,
                    &pixels,
                    size[0],
                    size[1],
                    image::ExtendedColorType::Rgba8,
                )
                .unwrap();
                println!("saved {}", path.display());
            }
        });
    }

    /// Water v2 evidence (#1530), in `MMORPG_WATER_SHOTS`: Greyhaven's shores by day and dusk,
    /// the brook at its crossing and close up, a Stillwater panorama, the lake from under its
    /// surface and at its waterline, each as `<shot>-before.png` (the water as before Water
    /// v2: no waves, foam, caustics, local currents, reflections or underwater optics) and
    /// `<shot>-after.png`, 1280×720 at the high preset; `dive-NNN.png`, a camera crossing
    /// Stillwater's surface with the ripples moving; and `cost.json`, each shot's median GPU
    /// time per pass and CPU prepare and encode over 60 frames before and after.
    #[test]
    #[ignore = "requires a GPU; manual water evidence"]
    fn greyhaven_water_shots() {
        use mmorpg_core::ZoneCommand;
        let Some(directory) = std::env::var_os("MMORPG_WATER_SHOTS") else {
            return;
        };
        let directory = std::path::PathBuf::from(directory);
        std::fs::create_dir_all(&directory).unwrap();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async {
            let content = greyhaven_vale::content();
            let mut zone =
                ZoneSimulation::with_content(ZoneId::new(1), Arc::clone(&content)).unwrap();
            zone.add_player(1).unwrap();
            zone.apply_command(1, 1, ZoneCommand::ChooseClass { class: 0, sex: 1 })
                .unwrap();
            zone.advance_tick().unwrap();
            let projection = zone.snapshot_for_player(1).unwrap();
            let scenery = greyhaven_vale_scenery();
            let world = WorldScene::new(&scenery);
            let start = Instant::now();
            let mut presentation =
                Presentation::new(1, scenery.clone(), Arc::clone(&content), start).unwrap();
            presentation.set_reduced_motion(true);
            presentation.push(projection, start).unwrap();
            let lake = greyhaven_vale::stillwater_lake().surface as f32 / 100.;
            let ground = |x: f32, z: f32| world.surface_y(x, z);
            let at = |eye: [f32; 2], above: f32, target: [f32; 3]| {
                debug_view([eye[0], ground(eye[0], eye[1]) + above, eye[1]], target)
            };
            let shots = [
                (
                    "shore-day",
                    10.0,
                    at([-63.5, -49.0], 1.9, [-82.0, lake, -56.0]),
                ),
                (
                    "shore-dusk",
                    18.3,
                    at([-63.5, -49.0], 1.9, [-82.0, lake, -56.0]),
                ),
                ("bridge", 15.0, at([7.0, 29.0], 1.9, [0.0, 0.3, 32.0])),
                (
                    "brook-close",
                    13.0,
                    debug_view([-3.0, 1.7, 28.5], [-9.0, -0.1, 32.3]),
                ),
                (
                    "lake-panorama",
                    14.0,
                    debug_view([-56.0, 33.0, -39.0], [-87.0, 11.0, -53.0]),
                ),
                (
                    "under",
                    13.0,
                    debug_view([-82.0, lake - 1.4, -51.0], [-94.0, lake - 2.2, -57.0]),
                ),
                (
                    "waterline",
                    13.0,
                    debug_view([-80.0, lake + 0.03, -50.0], [-95.0, lake, -58.0]),
                ),
            ];
            let size = [1280, 720];
            let instance = wgpu::Instance::default();
            let adapter = instance.request_adapter(&Default::default()).await.unwrap();
            let format = wgpu::TextureFormat::Rgba8UnormSrgb;
            let mut renderer = SceneRenderer::new(&adapter, format, size[0], size[1])
                .await
                .unwrap();
            let texture = renderer.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("water shots"),
                size: wgpu::Extent3d {
                    width: size[0],
                    height: size[1],
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            let target = texture.create_view(&Default::default());
            let timed = renderer
                .device
                .features()
                .contains(wgpu::Features::TIMESTAMP_QUERY);
            if timed {
                renderer.frame.enable_gpu_timing(&renderer.device);
            }
            let info = adapter.get_info();
            println!(
                "adapter={} backend={:?} driver={} {} gpu_timestamps={timed}",
                info.name, info.backend, info.driver, info.driver_info
            );
            let save = |name: &str, pixels: &[u8]| {
                image::save_buffer(
                    directory.join(format!("{name}.png")),
                    pixels,
                    size[0],
                    size[1],
                    image::ExtendedColorType::Rgba8,
                )
                .unwrap();
            };
            let median = |values: &mut Vec<f64>| {
                values.sort_by(f64::total_cmp);
                values.get(values.len() / 2).copied().unwrap_or(f64::NAN)
            };
            let ms = |span: Duration| span.as_secs_f64() * 1e3;
            let mut costs = Vec::new();
            for (index, (name, hour, view)) in shots.into_iter().enumerate() {
                let now = start + Duration::from_secs(2 * index as u64);
                for step in 0..4 {
                    let _ = presentation.frame(
                        &world,
                        now - Duration::from_millis(250 * (4 - step)),
                        view,
                    );
                }
                let mut frame = presentation.frame(&world, now, view);
                frame.lighting.set_hour(hour);
                let mut cost = serde_json::Map::new();
                for (state, shown) in [("before", false), ("after", true)] {
                    renderer.frame.show_water_effects(shown);
                    let mut gpu = Vec::new();
                    let mut prepare = Vec::new();
                    let mut encode = Vec::new();
                    let mut passes: Vec<(&str, Vec<f64>)> = Vec::new();
                    for sample in 0..70 {
                        renderer.render(&target, &frame, &[], view, None).unwrap();
                        renderer
                            .device
                            .poll(wgpu::PollType::Wait {
                                submission_index: None,
                                timeout: Some(Duration::from_secs(120)),
                            })
                            .unwrap();
                        if sample < 10 {
                            continue;
                        }
                        let profile = renderer.frame.profile();
                        prepare.push(ms(profile.prepare));
                        encode.push(ms(profile.encode));
                        let Some(spans) = renderer
                            .frame
                            .gpu_passes(&renderer.device, &renderer.queue)
                            .unwrap()
                        else {
                            continue;
                        };
                        gpu.push(spans.iter().map(|(_, span)| span).sum());
                        for (label, span) in spans {
                            match passes.iter_mut().find(|(seen, _)| *seen == label) {
                                Some((_, samples)) => samples.push(span),
                                None => passes.push((label, vec![span])),
                            }
                        }
                    }
                    let pixels =
                        texture_pixels(&renderer, &texture, size, Duration::from_secs(10)).unwrap();
                    save(&format!("{name}-{state}"), &pixels);
                    let passes: serde_json::Map<_, _> = passes
                        .into_iter()
                        .map(|(label, mut spans)| (label.to_owned(), median(&mut spans).into()))
                        .collect();
                    println!(
                        "shot={name} {state} gpu_ms={:.3} prepare_ms={:.3} encode_ms={:.3} passes={}",
                        median(&mut gpu),
                        median(&mut prepare),
                        median(&mut encode),
                        serde_json::Value::Object(passes.clone()),
                    );
                    cost.insert(
                        state.to_owned(),
                        serde_json::json!({
                            "gpuMs": median(&mut gpu),
                            "prepareMs": median(&mut prepare),
                            "encodeMs": median(&mut encode),
                            "passes": passes,
                        }),
                    );
                }
                costs.push(serde_json::json!({
                    "name": name,
                    "hour": hour,
                    "eye": view.eye,
                    "target": view.target,
                    "cost": cost,
                }));
            }
            // A camera diving into Stillwater and up again, the ripples moving.
            presentation.set_reduced_motion(false);
            renderer.frame.show_water_effects(true);
            const DIVE_FRAMES: usize = 96;
            for index in 0..DIVE_FRAMES {
                let phase = index as f32 / (DIVE_FRAMES - 1) as f32;
                // From 1.2 m above the surface to 1.6 m under it and back.
                let dive = (std::f32::consts::PI * phase).sin();
                let view = debug_view(
                    [
                        -74.0 - 6.0 * phase,
                        lake + 1.2 - 2.8 * dive,
                        -48.0 - 3.0 * phase,
                    ],
                    [-95.0, lake - 0.8, -58.0],
                );
                let now = start + Duration::from_millis(60_000 + 40 * index as u64);
                let mut frame = presentation.frame(&world, now, view);
                frame.lighting.set_hour(13.0);
                renderer.render(&target, &frame, &[], view, None).unwrap();
                let pixels =
                    texture_pixels(&renderer, &texture, size, Duration::from_secs(10)).unwrap();
                save(&format!("dive-{index:03}"), &pixels);
            }
            let report = serde_json::json!({
                "adapter": info.name,
                "backend": format!("{:?}", info.backend),
                "driver": format!("{} {}", info.driver, info.driver_info),
                "size": size,
                "shots": costs,
            });
            std::fs::write(
                directory.join("cost.json"),
                serde_json::to_string_pretty(&report).unwrap() + "\n",
            )
            .unwrap();
        });
    }

    /// A native walk-through for review (#1693): the camera eases through the keys of
    /// `MMORPG_REVIEW_WALK_PATH` (JSON: optional `size`, `fps` and `hour`, and `keys`, each an
    /// `eye` and `target` in metres, its time `at` in seconds and optionally the `hour` from it
    /// on) in full motion, the ambient
    /// animals walking and the particles drifting, as `frame-NNNN.png` in `MMORPG_REVIEW_WALK`;
    /// `ffmpeg -framerate <fps> -i frame-%04d.png` makes the recording. `"antiAliasing": "taa"`
    /// records it under temporal anti-aliasing (#1791).
    #[test]
    #[ignore = "requires a GPU; manual review evidence"]
    fn review_walk_frames() {
        use mmorpg_core::ZoneCommand;
        let (Some(directory), Some(path)) = (
            std::env::var_os("MMORPG_REVIEW_WALK"),
            std::env::var_os("MMORPG_REVIEW_WALK_PATH"),
        ) else {
            return;
        };
        let directory = std::path::PathBuf::from(directory);
        std::fs::create_dir_all(&directory).unwrap();
        let walk: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        let point = |value: &serde_json::Value| -> [f32; 3] {
            std::array::from_fn(|axis| {
                value[axis].as_f64().expect("a point is three numbers") as f32
            })
        };
        // A key's time, eye and target.
        type Key = (f32, [f32; 3], [f32; 3]);
        let keys: Vec<Key> = walk["keys"]
            .as_array()
            .expect("the walk lists its keys")
            .iter()
            .map(|key| {
                (
                    key["at"].as_f64().expect("each key has its time") as f32,
                    point(&key["eye"]),
                    point(&key["target"]),
                )
            })
            .collect();
        assert!(keys.len() >= 2, "a walk needs two keys");
        let fps = walk["fps"].as_f64().unwrap_or(30.) as f32;
        let size = [0, 1].map(|axis| {
            walk["size"][axis]
                .as_u64()
                .map_or([1280, 720][axis], |v| v as u32)
        });
        // The walk's hour, or from a key on that key's own (a tour of stills at their hours).
        let walk_hour = walk["hour"].as_f64().map(|hour| hour as f32);
        let key_hours: Vec<(f32, Option<f32>)> = walk["keys"]
            .as_array()
            .expect("the walk lists its keys")
            .iter()
            .map(|key| {
                (
                    key["at"].as_f64().unwrap_or(0.) as f32,
                    key["hour"].as_f64().map(|hour| hour as f32),
                )
            })
            .collect();
        let hour_at = |seconds: f32| {
            key_hours
                .iter()
                .rev()
                .find(|(at, hour)| *at <= seconds && hour.is_some())
                .and_then(|(_, hour)| *hour)
                .or(walk_hour)
        };
        // Catmull-Rom through the keys, so the camera neither stops nor turns sharply at one.
        let view_at = |seconds: f32| {
            let last = keys.len() - 1;
            let segment = keys
                .iter()
                .rposition(|key| key.0 <= seconds)
                .unwrap_or(0)
                .min(last - 1);
            let span = (keys[segment + 1].0 - keys[segment].0).max(f32::EPSILON);
            let u = ((seconds - keys[segment].0) / span).clamp(0., 1.);
            let at = |index: usize| &keys[index.min(last)];
            let (p0, p1, p2, p3) = (
                at(segment.saturating_sub(1)),
                at(segment),
                at(segment + 1),
                at(segment + 2),
            );
            let blend = |pick: fn(&Key) -> [f32; 3]| -> [f32; 3] {
                let (a, b, c, d) = (pick(p0), pick(p1), pick(p2), pick(p3));
                std::array::from_fn(|axis| {
                    0.5 * (2. * b[axis]
                        + (c[axis] - a[axis]) * u
                        + (2. * a[axis] - 5. * b[axis] + 4. * c[axis] - d[axis]) * u * u
                        + (3. * b[axis] - a[axis] - 3. * c[axis] + d[axis]) * u * u * u)
                })
            };
            debug_view(blend(|key| key.1), blend(|key| key.2))
        };
        let count = (keys[keys.len() - 1].0 * fps).floor() as usize + 1;
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async {
            let content = greyhaven_vale::content();
            let mut zone =
                ZoneSimulation::with_content(ZoneId::new(1), Arc::clone(&content)).unwrap();
            zone.add_player(1).unwrap();
            zone.apply_command(1, 1, ZoneCommand::ChooseClass { class: 0, sex: 1 })
                .unwrap();
            zone.advance_tick().unwrap();
            let projection = zone.snapshot_for_player(1).unwrap();
            let scenery = greyhaven_vale_scenery();
            let world = WorldScene::new(&scenery);
            let now = Instant::now();
            let mut presentation =
                Presentation::new(1, scenery.clone(), Arc::clone(&content), now).unwrap();
            presentation.push(projection, now).unwrap();
            let frames = (0..count).map(|index| {
                let seconds = index as f32 / fps;
                let view = view_at(seconds);
                let at = now + Duration::from_secs_f32(seconds);
                let mut frame = presentation.frame(&world, at, view);
                if let Some(hour) = hour_at(seconds) {
                    frame.lighting.set_hour(hour);
                }
                (frame, view)
            });
            readback_each(
                frames,
                size,
                walk["antiAliasing"] == "taa",
                |index, pixels| {
                    image::save_buffer(
                        directory.join(format!("frame-{index:04}.png")),
                        &pixels,
                        size[0],
                        size[1],
                        image::ExtendedColorType::Rgba8,
                    )
                    .unwrap();
                },
            )
            .await
            .unwrap();
            println!("saved {count} frames in {}", directory.display());
        });
    }

    /// The render plan's phase 0 natively (#1698): Greyhaven at a few poses, at 1920 × 1080,
    /// before (no ambient occlusion, bloom, sun glow or ambient life) and after, at each
    /// preset. Writes `<pose>-<preset>-<before|after>.png` and `cost.json` (GPU time per pass and
    /// CPU prepare and encode, medians of 60 frames) into `MMORPG_PHASE0_SHOTS`.
    #[test]
    #[ignore = "requires a GPU; manual render evidence"]
    fn greyhaven_phase0_shots() {
        greyhaven_phase_shots("MMORPG_PHASE0_SHOTS", 0);
    }

    /// The render plan's phase 1 natively (#1705): as [`greyhaven_phase0_shots`], before
    /// (still foliage, cut-out edges, no backlight, flipped back faces, ungraded, no ambient
    /// occlusion) and after, into `MMORPG_PHASE1_SHOTS`, at the Wolfrun ruins' key-art poses and
    /// the woods. With `MMORPG_PHASE1_FEATURES=1` also each feature alone over the before
    /// (`wind`, `backlight`, `coverage`, `grading`, `ssao`) and `ssao-rescale`: ambient
    /// occlusion on while the render scale steps every 20 frames as the automatic scale does,
    /// its slowest frame reported (render-engine #285).
    #[test]
    #[ignore = "requires a GPU; manual render evidence"]
    fn greyhaven_phase1_shots() {
        greyhaven_phase_shots("MMORPG_PHASE1_SHOTS", 1);
    }

    fn greyhaven_phase_shots(directory_variable: &str, phase: u8) {
        use mmorpg_core::ZoneCommand;
        use mmorpg_presentation::{
            ambient_life::Kind,
            quality::{GraphicsQuality, Occlusion, QualityPreset},
        };
        let Some(directory) = std::env::var_os(directory_variable) else {
            return;
        };
        let features = std::env::var_os("MMORPG_PHASE1_FEATURES").is_some();
        // A phase's states at one preset: its name, the preset drawn, whether the phase's
        // effects show and whether the render scale steps.
        type State = (&'static str, QualityPreset, bool, bool);
        let states = |preset: QualityPreset| -> Vec<State> {
            if phase == 0 {
                return vec![
                    ("before", preset, false, false),
                    ("after", preset, true, false),
                ];
            }
            let before = QualityPreset {
                foliage_wind: false,
                backlit_leaves: false,
                alpha_to_coverage: false,
                color_grading: false,
                ambient_occlusion: Occlusion::Off,
                ..preset
            };
            let mut states = vec![
                ("before", before, false, false),
                ("after", preset, true, false),
            ];
            if features {
                states.extend([
                    (
                        "wind",
                        QualityPreset {
                            foliage_wind: true,
                            ..before
                        },
                        true,
                        false,
                    ),
                    (
                        "backlight",
                        QualityPreset {
                            backlit_leaves: true,
                            ..before
                        },
                        true,
                        false,
                    ),
                    (
                        "coverage",
                        QualityPreset {
                            alpha_to_coverage: true,
                            ..before
                        },
                        true,
                        false,
                    ),
                    (
                        "grading",
                        QualityPreset {
                            color_grading: true,
                            ..before
                        },
                        true,
                        false,
                    ),
                    (
                        "ssao",
                        QualityPreset {
                            ambient_occlusion: preset.ambient_occlusion,
                            ..before
                        },
                        true,
                        false,
                    ),
                    ("ssao-rescale", preset, true, true),
                ]);
            }
            states
        };
        let directory = std::path::PathBuf::from(directory);
        std::fs::create_dir_all(&directory).unwrap();
        let only: Option<Vec<String>> = std::env::var("MMORPG_PHASE0_ONLY")
            .ok()
            .map(|names| names.split(',').map(str::to_owned).collect());
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async {
            let content = greyhaven_vale::content();
            let mut zone =
                ZoneSimulation::with_content(ZoneId::new(1), Arc::clone(&content)).unwrap();
            zone.add_player(1).unwrap();
            zone.apply_command(1, 1, ZoneCommand::ChooseClass { class: 0, sex: 1 })
                .unwrap();
            zone.advance_tick().unwrap();
            let projection = zone.snapshot_for_player(1).unwrap();
            let scenery = greyhaven_vale_scenery();
            let world = WorldScene::new(&scenery);
            let start = Instant::now();
            let mut presentation =
                Presentation::new(1, scenery.clone(), Arc::clone(&content), start).unwrap();
            presentation.push(projection, start).unwrap();
            let ground = |x: f32, z: f32| world.surface_y(x, z);
            // The woods: the dust site nearest the Wolfrun approach, looking towards the sun.
            let probe = presentation.frame(&world, start, debug_view([0.; 3], [1., 0., 0.]));
            let woods = probe
                .particle_sites
                .life
                .sites()
                .iter()
                .filter(|site| site.kind == Kind::Dust)
                .min_by(|a, b| {
                    let d = |s: &&mmorpg_presentation::ambient_life::Site| {
                        (s.centre[0] + 110.).hypot(s.centre[2] - 20.)
                    };
                    d(a).total_cmp(&d(b))
                })
                .map(|site| [site.centre[0], site.centre[2]])
                .unwrap();
            let towards_sun = |hour: f32, eye: [f32; 2], above: f32| {
                let sun = super::frame::DAY_CYCLE.to_sun(hour);
                let flat = render_engine::glam::Vec2::new(sun.x, sun.z)
                    .normalize_or(render_engine::glam::Vec2::X);
                let y = ground(eye[0], eye[1]) + above;
                debug_view(
                    [eye[0], y, eye[1]],
                    [eye[0] + flat.x * 30., y + 1.5, eye[1] + flat.y * 30.],
                )
            };
            let phase1_shots = [
                // The Wolfrun ruins' key art (#1693, `scripts/review-poses.json`) and the woods.
                (
                    "wolfrun-ruins-arch",
                    17.6,
                    debug_view([-76.5, 12.7, 47.7], [-92., 13., 47.6]),
                ),
                (
                    "wolfrun-ruins-glade",
                    12.5,
                    debug_view([-100.5, 14.2, 55.2], [-84., 11.6, 44.5]),
                ),
                (
                    "wolfrun-ruins-dusk",
                    18.75,
                    debug_view([-92.8, 12.7, 52.], [-101., 12.4, 46.6]),
                ),
                ("woods-golden", 17.4, towards_sun(17.4, woods, 1.8)),
            ];
            let phase0_shots = [
                ("woods-golden", 17.4, towards_sun(17.4, woods, 1.8)),
                ("woods-night", 22.5, towards_sun(10., woods, 1.8)),
                (
                    "stillwater-night",
                    21.5,
                    debug_view([-63.5, 13.74, -49.], [-82., 11.15, -56.]),
                ),
                (
                    "barrowdown-cottage",
                    10.,
                    debug_view([521.5, 11., 642.], [516., 10.5, 636.5]),
                ),
                (
                    "meadow-hillside",
                    16.5,
                    debug_view([530., 35., 640.], [750., 0., 620.]),
                ),
                // The Wolfrun ruins' glade at dusk (#1693): its authored fireflies.
                (
                    "wolfrun-ruins-dusk",
                    18.75,
                    debug_view([-92.8, 12.7, 52.], [-101., 12.4, 46.6]),
                ),
                (
                    "wolfrun-ruins-glade",
                    12.5,
                    debug_view([-100.5, 14.2, 55.2], [-84., 11.6, 44.5]),
                ),
            ];
            let shots: Vec<_> = if phase == 0 {
                phase0_shots.into_iter().collect()
            } else {
                phase1_shots.into_iter().collect()
            };
            let size = [1920, 1080];
            let instance = wgpu::Instance::default();
            let adapter = instance.request_adapter(&Default::default()).await.unwrap();
            let format = wgpu::TextureFormat::Rgba8UnormSrgb;
            let mut renderer = SceneRenderer::new(&adapter, format, size[0], size[1])
                .await
                .unwrap();
            let texture = renderer.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("phase 0 shots"),
                size: wgpu::Extent3d {
                    width: size[0],
                    height: size[1],
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            let target = texture.create_view(&Default::default());
            let timed = renderer
                .device
                .features()
                .contains(wgpu::Features::TIMESTAMP_QUERY);
            if timed {
                renderer.frame.enable_gpu_timing(&renderer.device);
            }
            let info = adapter.get_info();
            println!(
                "adapter={} backend={:?} driver={} {} gpu_timestamps={timed}",
                info.name, info.backend, info.driver, info.driver_info
            );
            let median = |values: &mut Vec<f64>| {
                values.sort_by(f64::total_cmp);
                values.get(values.len() / 2).copied().unwrap_or(f64::NAN)
            };
            let ms = |span: Duration| span.as_secs_f64() * 1e3;
            let mut costs = Vec::new();
            // One presentation clock through every render, so the particles always step forwards.
            let mut clock = 0u64;
            for (name, hour, view) in shots {
                if only
                    .as_ref()
                    .is_some_and(|only| !only.iter().any(|o| o == name))
                {
                    continue;
                }
                let mut cost = serde_json::Map::new();
                for quality in GraphicsQuality::ALL {
                    for (state, preset, shown, rescale) in states(*quality.preset()) {
                        let scale = preset.render_scale as f32;
                        renderer.set_quality(&crate::settings::Graphics {
                            quality,
                            preset,
                            render_scale: RenderScale::Fixed(scale),
                            temporal_anti_aliasing: false,
                        });
                        if phase == 0 {
                            renderer.frame.show_phase0(shown);
                        } else {
                            renderer.frame.show_phase1(shown);
                        }
                        let mut gpu = Vec::new();
                        let mut prepare = Vec::new();
                        let mut encode = Vec::new();
                        let mut wall = Vec::new();
                        let mut passes: Vec<(&str, Vec<f64>)> = Vec::new();
                        for sample in 0..300 {
                            // The first 240 frames (4 s) let the art stream in and the ambient
                            // life populate; the last 60 are measured.
                            clock += 1;
                            let at = start + Duration::from_millis(1000 / 60 * clock);
                            let mut frame = presentation.frame(&world, at, view);
                            frame.lighting.set_hour(hour);
                            if sample == 0 {
                                // Every art the pose draws, uploaded before the first frame.
                                for _ in 0..20 {
                                    let deadline = Instant::now() + Duration::from_secs(5);
                                    if renderer.frame.preload(&frame, deadline) {
                                        break;
                                    }
                                }
                            }
                            if rescale && sample >= 240 && sample % 20 == 0 {
                                // The automatic scale's steps (render-engine #285's rebuilds).
                                let steps = [1., 0.85, 0.7, 0.85];
                                renderer.frame.set_quality(
                                    &preset,
                                    RenderScale::Fixed(scale * steps[sample / 20 % 4]),
                                    false,
                                );
                            }
                            let began = Instant::now();
                            renderer.render(&target, &frame, &[], view, None).unwrap();
                            renderer
                                .device
                                .poll(wgpu::PollType::Wait {
                                    submission_index: None,
                                    timeout: Some(Duration::from_secs(120)),
                                })
                                .unwrap();
                            if sample < 240 {
                                continue;
                            }
                            let profile = renderer.frame.profile();
                            prepare.push(ms(profile.prepare));
                            wall.push(ms(began.elapsed()));
                            encode.push(ms(profile.encode));
                            let Some(spans) = renderer
                                .frame
                                .gpu_passes(&renderer.device, &renderer.queue)
                                .unwrap()
                            else {
                                continue;
                            };
                            gpu.push(spans.iter().map(|(_, span)| span).sum());
                            for (label, span) in spans {
                                match passes.iter_mut().find(|(seen, _)| *seen == label) {
                                    Some((_, samples)) => samples.push(span),
                                    None => passes.push((label, vec![span])),
                                }
                            }
                        }
                        let pixels =
                            texture_pixels(&renderer, &texture, size, Duration::from_secs(10))
                                .unwrap();
                        image::save_buffer(
                            directory.join(format!("{name}-{}-{state}.png", quality.name())),
                            &pixels,
                            size[0],
                            size[1],
                            image::ExtendedColorType::Rgba8,
                        )
                        .unwrap();
                        let passes: serde_json::Map<_, _> = passes
                            .into_iter()
                            .map(|(label, mut spans)| (label.to_owned(), median(&mut spans).into()))
                            .collect();
                        let (life, sites) = renderer.frame.ambient_life();
                        let wall_max = wall.iter().copied().fold(0., f64::max);
                        let gpu_max = gpu.iter().copied().fold(0., f64::max);
                        println!(
                            "shot={name} {} {state} wall_ms={:.3} wall_max_ms={wall_max:.3} gpu_ms={:.3} gpu_max_ms={gpu_max:.3} prepare_ms={:.3} encode_ms={:.3} life_emitters={life} sites={sites} passes={}",
                            quality.name(),
                            median(&mut wall),
                            median(&mut gpu),
                            median(&mut prepare),
                            median(&mut encode),
                            serde_json::Value::Object(passes.clone()),
                        );
                        cost.insert(
                            format!("{}-{state}", quality.name()),
                            serde_json::json!({
                                "gpuMs": median(&mut gpu),
                                "prepareMs": median(&mut prepare),
                                "wallMs": median(&mut wall),
                                "wallMaxMs": wall_max,
                                "gpuMaxMs": gpu_max,
                                "encodeMs": median(&mut encode),
                                "ambientLifeEmitters": life,
                                "passes": passes,
                            }),
                        );
                    }
                }
                costs.push(serde_json::json!({
                    "name": name,
                    "hour": hour,
                    "eye": view.eye,
                    "target": view.target,
                    "cost": cost,
                }));
            }
            let report = serde_json::json!({
                "adapter": info.name,
                "backend": format!("{:?}", info.backend),
                "driver": format!("{} {}", info.driver, info.driver_info),
                "size": size,
                "shots": costs,
            });
            std::fs::write(
                directory.join("cost.json"),
                serde_json::to_string_pretty(&report).unwrap() + "\n",
            )
            .unwrap();
        });
    }

    /// A camera-aimed swing drawn natively (#1319): the viewer's Warden swings its sword with the
    /// camera level, looking down and looking up, through the zone, the projection's
    /// `StrikeBegan` aim and the shared presenter, and each is shot from the side at its
    /// contact, as `strike-<aim>.png` in `MMORPG_STRIKE_SHOTS`.
    #[test]
    #[ignore = "requires a GPU; manual strike aim evidence"]
    fn strike_aim_shots() {
        use mmorpg_core::ZoneCommand;
        let Some(directory) = std::env::var_os("MMORPG_STRIKE_SHOTS") else {
            return;
        };
        let directory = std::path::PathBuf::from(directory);
        std::fs::create_dir_all(&directory).unwrap();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async {
            let content = greyhaven_vale::content();
            let scenery = greyhaven_vale_scenery();
            let world = WorldScene::new(&scenery);
            for (name, aim) in [
                ("level", 0_i16),
                ("down", -mmorpg_core::trace::MAX_AIM_DOWN * 2 / 3),
                ("up", mmorpg_core::trace::MAX_AIM_UP),
            ] {
                let mut zone =
                    ZoneSimulation::with_content(ZoneId::new(1), Arc::clone(&content)).unwrap();
                zone.add_player(1).unwrap();
                zone.apply_command(1, 1, ZoneCommand::ChooseClass { class: 0, sex: 1 })
                    .unwrap();
                zone.advance_tick().unwrap();
                let start = Instant::now();
                let mut presentation =
                    Presentation::new(1, scenery.clone(), Arc::clone(&content), start).unwrap();
                presentation.set_reduced_motion(true);
                let tick = Duration::from_secs(1) / u32::from(mmorpg_core::TICK_HZ);
                let mut now = start;
                let mut projection = zone.snapshot_for_player(1).unwrap();
                presentation.push(projection.clone(), now).unwrap();
                let facing = projection.entities[0].facing;
                zone.apply_command(
                    1,
                    2,
                    ZoneCommand::Swing {
                        facing,
                        aim: Some(aim),
                    },
                )
                .unwrap();
                // To the contact: the sword's first strike, plus the tick it begins on.
                let contact = mmorpg_core::FamilyMelee::of(mmorpg_core::WeaponFamily::Sword).chain
                    [0]
                .contact_ticks;
                for _ in 0..=contact {
                    zone.advance_tick().unwrap();
                    now += tick;
                    projection = zone.snapshot_for_player(1).unwrap();
                    presentation.push(projection.clone(), now).unwrap();
                }
                let at =
                    mmorpg_presentation::geometry::position_f32(projection.entities[0].position);
                let yaw = f32::from(facing) / 65_536. * std::f32::consts::TAU;
                let (ahead, right) = ([yaw.sin(), yaw.cos()], [yaw.cos(), -yaw.sin()]);
                let view = CameraView {
                    field_of_view_degrees: 55.0,
                    eye: [at[0] + right[0] * 3.2, at[1] + 0.6, at[2] + right[1] * 3.2],
                    target: [at[0] + ahead[0] * 0.6, at[1] + 0.3, at[2] + ahead[1] * 0.6],
                };
                // The bend eases in over the wind-up; shoot it at the contact.
                let frame = presentation.frame(&world, now, view);
                let size = [960, 720];
                let pixels = readback(&frame, &[], view, size, None).await.unwrap();
                let path = directory.join(format!("strike-{name}.png"));
                image::save_buffer(
                    &path,
                    &pixels,
                    size[0],
                    size[1],
                    image::ExtendedColorType::Rgba8,
                )
                .unwrap();
                println!("saved {}", path.display());
            }
        });
    }

    /// Close-up held-item evidence (#1699): a Warden holding the great axe and an Arcanist the
    /// tome, idle, from the front and from the held hand's side, as `<item>-<side>.png` in
    /// `MMORPG_HELD_SHOTS`.
    #[test]
    #[ignore = "requires a GPU; manual held-item evidence"]
    fn held_item_shots() {
        use mmorpg_core::{
            CharacterId, CharacterRecord, ClassChoice, Equipment, GreatWeapon, PlayerClass, Sex,
        };
        let Some(directory) = std::env::var_os("MMORPG_HELD_SHOTS") else {
            return;
        };
        let directory = std::path::PathBuf::from(directory);
        std::fs::create_dir_all(&directory).unwrap();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async {
            let content = greyhaven_vale::content();
            let scenery = greyhaven_vale_scenery();
            let world = WorldScene::new(&scenery);
            // The item, its holder, the side its hand holds it on (-1 right, +1 left), the shot's
            // distance and aim above the body's centre (metres), whether the weapon is drawn and
            // whether the shots look from behind (a back item, #1718).
            for (name, class, item, side, reach, lift, drawn, behind) in [
                (
                    "great-axe",
                    PlayerClass::Warden,
                    Some(GreatWeapon::GreatAxe.item()),
                    -1.,
                    1.2,
                    0.45,
                    true,
                    false,
                ),
                (
                    "tome",
                    PlayerClass::Arcanist,
                    None,
                    1.,
                    0.6,
                    -0.05,
                    true,
                    false,
                ),
                (
                    "great-axe-back",
                    PlayerClass::Warden,
                    Some(GreatWeapon::GreatAxe.item()),
                    -1.,
                    1.2,
                    0.3,
                    false,
                    true,
                ),
                (
                    "quiver-back",
                    PlayerClass::Ranger,
                    None,
                    1.,
                    0.9,
                    0.3,
                    false,
                    true,
                ),
                // A sword stowed at the right hip.
                (
                    "sword-hip",
                    PlayerClass::Warden,
                    None,
                    -1.,
                    0.7,
                    -0.05,
                    false,
                    false,
                ),
            ] {
                let mut zone =
                    ZoneSimulation::with_content(ZoneId::new(1), Arc::clone(&content)).unwrap();
                let mut record = CharacterRecord::fresh(
                    ZoneId::new(1),
                    Arc::clone(&content),
                    ClassChoice {
                        class,
                        sex: Sex::Male,
                    },
                    CharacterId::new(format!("held-{name}")).unwrap(),
                )
                .unwrap();
                record.level = 10;
                if let Some(item) = item {
                    let mut slots = *record.equipment.slots();
                    slots[0] = Some(item);
                    slots[1] = None;
                    record.equipment = Equipment::from_slots(slots).unwrap();
                }
                zone.admit_character(1, &record).unwrap();
                // In hand rather than stowed, or stowed on the back.
                zone.apply_command(1, 1, mmorpg_core::ZoneCommand::SetWeaponDrawn(drawn))
                    .unwrap();
                let start = Instant::now();
                let mut presentation =
                    Presentation::new(1, scenery.clone(), Arc::clone(&content), start).unwrap();
                presentation.set_reduced_motion(true);
                let tick = Duration::from_secs(1) / u32::from(mmorpg_core::TICK_HZ);
                let mut now = start;
                let mut projection = zone.snapshot_for_player(1).unwrap();
                for _ in 0..30 {
                    zone.advance_tick().unwrap();
                    now += tick;
                    projection = zone.snapshot_for_player(1).unwrap();
                    presentation.push(projection.clone(), now).unwrap();
                }
                let at =
                    mmorpg_presentation::geometry::position_f32(projection.entities[0].position);
                let facing = projection.entities[0].facing;
                let yaw = f32::from(facing) / 65_536. * std::f32::consts::TAU;
                let (ahead, right) = ([yaw.sin(), yaw.cos()], [yaw.cos(), -yaw.sin()]);
                // A held item beside the body, a back item on it.
                let aside = if behind { 0. } else { 0.3 * side };
                for (view_name, [a, r]) in
                    [("front", [1.8, 0.5 * side]), ("side", [0.6, 1.7 * side])]
                        .map(|(view, [a, r])| (view, if behind { [-a, r] } else { [a, r] }))
                {
                    let view = CameraView {
                        field_of_view_degrees: 45.0,
                        eye: [
                            at[0] + (ahead[0] * a + right[0] * r) * reach,
                            at[1] + lift + 0.3,
                            at[2] + (ahead[1] * a + right[1] * r) * reach,
                        ],
                        target: [
                            at[0] + right[0] * aside,
                            at[1] + lift,
                            at[2] + right[1] * aside,
                        ],
                    };
                    let frame = presentation.frame(&world, now, view);
                    let size = [960, 720];
                    let pixels = readback(&frame, &[], view, size, None).await.unwrap();
                    let path = directory.join(format!("{name}-{view_name}.png"));
                    image::save_buffer(
                        &path,
                        &pixels,
                        size[0],
                        size[1],
                        image::ExtendedColorType::Rgba8,
                    )
                    .unwrap();
                    println!("saved {}", path.display());
                }
            }
        });
    }

    /// Close-up garment evidence (#1053): the viewer's male Warden in its class outfit and
    /// plates (or the class whose code is `MMORPG_GARMENT_CLASS`: 1 draws the Ranger in the
    /// garment library, #1338) and Tanner Hilda Brook in her skirt and belt, from the front and
    /// the side, as `<unit>-<side>.png` in `MMORPG_GARMENT_SHOTS`.
    #[test]
    #[ignore = "requires a GPU; manual garment-fit evidence"]
    fn garment_fit_shots() {
        use mmorpg_core::{EntityKind, PlayerClass, ZoneCommand};
        let Some(directory) = std::env::var_os("MMORPG_GARMENT_SHOTS") else {
            return;
        };
        let class = std::env::var("MMORPG_GARMENT_CLASS")
            .ok()
            .and_then(|code| code.parse().ok())
            .and_then(PlayerClass::from_code)
            .unwrap_or(PlayerClass::Warden);
        let directory = std::path::PathBuf::from(directory);
        std::fs::create_dir_all(&directory).unwrap();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async {
            let content = greyhaven_vale::content();
            let mut zone =
                ZoneSimulation::with_content(ZoneId::new(1), Arc::clone(&content)).unwrap();
            zone.add_player(1).unwrap();
            let choice = ZoneCommand::ChooseClass {
                class: class.code(),
                sex: 1,
            };
            zone.apply_command(1, 1, choice).unwrap();
            zone.advance_tick().unwrap();
            let projection = zone.snapshot_for_player(1).unwrap();
            let units: Vec<(&str, [f32; 3])> = projection
                .entities
                .iter()
                .filter_map(|unit| {
                    let name = match (unit.kind, unit.id) {
                        (EntityKind::Player, 1) => class.name(),
                        (EntityKind::Npc, 2) => "hilda",
                        _ => return None,
                    };
                    Some((
                        name,
                        mmorpg_presentation::geometry::position_f32(unit.position),
                    ))
                })
                .collect();
            let scenery = greyhaven_vale_scenery();
            let world = WorldScene::new(&scenery);
            let now = Instant::now();
            let mut presentation =
                Presentation::new(1, scenery.clone(), Arc::clone(&content), now).unwrap();
            presentation.set_reduced_motion(true);
            // The class's own headwear, as a new character starts.
            presentation.set_default_appearance(class);
            presentation.push(projection, now).unwrap();
            let size = [960, 960];
            let mut index = 0;
            let mut manifest = Vec::new();
            for (name, at) in units {
                for (side, offset) in [("front", [0.3, 0.0, 1.7]), ("side", [1.7, 0.0, 0.3])] {
                    for (sign, label) in [(1.0f32, ""), (-1.0, "-back")] {
                        let view = CameraView {
                            field_of_view_degrees: 60.0,
                            eye: [
                                at[0] + sign * offset[0],
                                at[1] + 1.3,
                                at[2] + sign * offset[2],
                            ],
                            target: [at[0], at[1] + 0.85, at[2]],
                        };
                        index += 1;
                        let now = now + Duration::from_secs(2 * index);
                        for step in 0..4 {
                            let _ = presentation.frame(
                                &world,
                                now - Duration::from_millis(250 * (4 - step)),
                                view,
                            );
                        }
                        let frame = presentation.frame(&world, now, view);
                        let pixels = readback(&frame, &[], view, size, None).await.unwrap();
                        let path = directory.join(format!("{name}-{side}{label}.png"));
                        image::save_buffer(
                            &path,
                            &pixels,
                            size[0],
                            size[1],
                            image::ExtendedColorType::Rgba8,
                        )
                        .unwrap();
                        println!("saved {}", path.display());
                        manifest.push(serde_json::json!({
                            "name": format!("{name}-{side}{label}"),
                            "hour": frame.lighting.hour,
                            "fieldOfViewDegrees": view.field_of_view_degrees,
                            "eye": view.eye,
                            "target": view.target,
                        }));
                    }
                }
            }
            let manifest = serde_json::json!({ "size": size, "shots": manifest });
            std::fs::write(
                directory.join("views.json"),
                serde_json::to_string_pretty(&manifest).unwrap() + "\n",
            )
            .unwrap();
        });
    }

    /// Dressed figures at their levels of detail (#1735): the male Ranger, the Warden in plate
    /// and a farmer on the Outpost plaza, each shot near (lod0), just past the body chain's
    /// first switch and past its last, at their authored levels and again at lod0, cropped
    /// round the figure and enlarged without filtering, as
    /// `<figure>-<near|switch|far>-<lods|lod0>.png` in `MMORPG_FIGURE_LOD_SHOTS`.
    #[test]
    #[ignore = "requires a GPU; manual level-of-detail evidence"]
    fn figure_lod_shots() {
        use mmorpg_core::{EntityKind, EntitySnapshot, PlayerClass, ZoneCommand};
        use mmorpg_presentation::units::imported::Resident;
        let Some(directory) = std::env::var_os("MMORPG_FIGURE_LOD_SHOTS") else {
            return;
        };
        let directory = std::path::PathBuf::from(directory);
        std::fs::create_dir_all(&directory).unwrap();
        let descriptor: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(
                "../../web/public/characters/humanoid.body.male/humanoid-body-male.lods.json",
            ))
            .unwrap(),
        )
        .unwrap();
        let chain = mmorpg_presentation::lod::body_lods(&descriptor, "default").unwrap();
        let fov: f32 = 50.;
        let tan = (f64::from(fov).to_radians() / 2.).tan();
        // Where a level ends on the high preset: its threshold's distance.
        let ends = |level: usize| chain.radius / (chain.levels[level].1 * tan);
        let last = chain.levels.len() - 2;
        let distances = [
            ("near", 4.),
            ("switch", ends(0) * 1.12),
            ("far", ends(last) * 1.25),
        ];
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async {
            let content = greyhaven_vale::content();
            let mut zone =
                ZoneSimulation::with_content(ZoneId::new(1), Arc::clone(&content)).unwrap();
            for (player, class) in [(1, PlayerClass::Ranger), (2, PlayerClass::Warden)] {
                zone.add_player(player).unwrap();
                zone.apply_command(
                    player,
                    1,
                    ZoneCommand::ChooseClass {
                        class: class.code(),
                        sex: 0,
                    },
                )
                .unwrap();
            }
            zone.advance_tick().unwrap();
            let mut projection = zone.snapshot_for_player(1).unwrap();
            let scenery = greyhaven_vale_scenery();
            let world = WorldScene::new(&scenery);
            let farmer = content
                .npcs()
                .iter()
                .find(|npc| Resident::of_name(&npc.name) == Some(Resident::Farmer))
                .unwrap();
            let ranger = projection
                .entities
                .iter()
                .find(|unit| unit.kind == EntityKind::Player && unit.id == 1)
                .cloned()
                .unwrap();
            projection
                .entities
                .retain(|unit| unit.kind == EntityKind::Player);
            projection.entities.push(EntitySnapshot {
                kind: EntityKind::Npc,
                id: farmer.id.get(),
                appearance: farmer.id.get(),
                ..ranger.clone()
            });
            // Side by side on the plaza, four metres apart, on the ground.
            let metre = mmorpg_core::UNITS_PER_METRE;
            let lift =
                ranger.position[1] - scenery.ground_at(ranger.position[0], ranger.position[2]);
            let mut figures = Vec::new();
            for (index, unit) in projection.entities.iter_mut().enumerate() {
                let [x, z] = [(index as i32 - 1) * 4 * metre, 8 * metre];
                unit.position = [x, scenery.ground_at(x, z) + lift, z];
                unit.facing = 0;
                let name = match unit.kind {
                    EntityKind::Npc => "farmer",
                    _ if unit.id == 1 => "ranger",
                    _ => "warden",
                };
                figures.push((
                    name,
                    mmorpg_presentation::geometry::position_f32(unit.position),
                ));
            }
            projection.entities.sort_by_key(|unit| (unit.kind, unit.id));
            let now = Instant::now();
            let mut presentation =
                Presentation::new(1, scenery.clone(), Arc::clone(&content), now).unwrap();
            presentation.set_reduced_motion(true);
            presentation.push(projection, now).unwrap();
            let size = [1280_u32, 720];
            let mut index = 0;
            for (name, at) in figures {
                for (label, distance) in distances {
                    let distance = distance as f32;
                    let centre = [at[0], at[1] + chain.centre[1] as f32, at[2]];
                    // From the front and a little above, the figure at the frame's centre.
                    let view = CameraView {
                        field_of_view_degrees: fov,
                        eye: [
                            centre[0],
                            centre[1] + distance * 0.25,
                            centre[2] + distance * 0.97,
                        ],
                        target: centre,
                    };
                    for (levels, drawn) in [(true, "lods"), (false, "lod0")] {
                        crate::presentation::review_figure_lods(levels);
                        index += 1;
                        let now = now + Duration::from_secs(2 * index);
                        for step in 0..4 {
                            let _ = presentation.frame(
                                &world,
                                now - Duration::from_millis(250 * (4 - step)),
                                view,
                            );
                        }
                        let frame = presentation.frame(&world, now, view);
                        let pixels = readback(&frame, &[], view, size, None).await.unwrap();
                        let image = image::RgbaImage::from_raw(size[0], size[1], pixels).unwrap();
                        // The sphere's projected diameter and a margin, enlarged to 512 px.
                        let across = (chain.radius / (f64::from(distance) * tan)
                            * f64::from(size[1])
                            * 1.1) as u32;
                        let across = across.clamp(16, size[1]);
                        let crop = image::imageops::crop_imm(
                            &image,
                            (size[0] - across) / 2,
                            (size[1] - across) / 2,
                            across,
                            across,
                        )
                        .to_image();
                        let crop = image::imageops::resize(
                            &crop,
                            512,
                            512,
                            image::imageops::FilterType::Nearest,
                        );
                        let path = directory.join(format!("{name}-{label}-{drawn}.png"));
                        crop.save(&path).unwrap();
                        println!("saved {} ({distance:.1} m)", path.display());
                    }
                }
            }
            crate::presentation::review_figure_lods(true);
        });
    }

    /// Every named resident and humanoid enemy (#1646) at the game camera: each stands in a row
    /// beside the viewer in the Outpost, a varied one twice (two seeds), and is shot from the
    /// front at third-person distance as `<resident>[-<seed>].png` in `MMORPG_RESIDENT_SHOTS`.
    /// Captain Thorn's template is the Redbrand Depths', so he is drawn over its content.
    #[test]
    #[ignore = "requires a GPU; manual resident evidence"]
    fn resident_shots() {
        use mmorpg_core::{EntityFlags, EntityKind, EntitySnapshot, ZoneCommand};
        use mmorpg_greyhaven::redbrand_depths;
        use mmorpg_presentation::units::imported::Resident;
        use strum::VariantArray;
        let Some(directory) = std::env::var_os("MMORPG_RESIDENT_SHOTS") else {
            return;
        };
        let directory = std::path::PathBuf::from(directory);
        std::fs::create_dir_all(&directory).unwrap();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async {
            let size = [960, 1080];
            let mut manifest = Vec::new();
            let passes = [
                (ZoneId::new(1), greyhaven_vale::content(), false),
                (
                    ZoneId::new(redbrand_depths::ZONE_IDS.start),
                    redbrand_depths::content(),
                    true,
                ),
            ];
            for (zone_id, content, depths) in passes {
                let mut zone = ZoneSimulation::with_content(zone_id, Arc::clone(&content)).unwrap();
                zone.add_player(1).unwrap();
                zone.apply_command(1, 1, ZoneCommand::ChooseClass { class: 0, sex: 1 })
                    .unwrap();
                zone.advance_tick().unwrap();
                let base = zone.snapshot_for_player(1).unwrap();
                let player = base
                    .entities
                    .iter()
                    .find(|unit| unit.kind == EntityKind::Player && unit.id == 1)
                    .cloned()
                    .unwrap();
                let scenery = mmorpg_scenery::scenery_for_zone(zone_id);
                let world = WorldScene::new(&scenery);
                // Each resident as an NPC of its name or a creature of its template.
                let mut row: Vec<(String, EntitySnapshot)> = Vec::new();
                for &resident in Resident::VARIANTS {
                    if (resident == Resident::Thorn) != depths {
                        continue;
                    }
                    let npc = content
                        .npcs()
                        .iter()
                        .find(|npc| Resident::of_name(&npc.name) == Some(resident));
                    let template = content
                        .creature_templates()
                        .iter()
                        .find(|template| Resident::of_creature(&template.name) == Some(resident));
                    let seeds: &[u32] = if resident.varied() { &[0, 1] } else { &[0] };
                    for &seed in seeds {
                        let (kind, id, appearance) = match (npc, template) {
                            (Some(npc), _) if seed == 0 => {
                                (EntityKind::Npc, npc.id.get(), npc.id.get())
                            }
                            (Some(_), _) => {
                                // A second villager or guard of the same kind.
                                let Some(other) = content
                                    .npcs()
                                    .iter()
                                    .filter(|other| {
                                        Resident::of_name(&other.name) == Some(resident)
                                    })
                                    .nth(1)
                                else {
                                    continue;
                                };
                                (EntityKind::Npc, other.id.get(), other.id.get())
                            }
                            (None, Some(template)) => (
                                EntityKind::Creature,
                                10_000 + row.len() as u32 * 7 + seed,
                                template.id.get(),
                            ),
                            (None, None) => continue,
                        };
                        let name = format!("{resident:?}").to_lowercase();
                        let name = if seed == 0 {
                            name
                        } else {
                            format!("{name}-{seed}")
                        };
                        row.push((
                            name,
                            EntitySnapshot {
                                kind,
                                id,
                                appearance,
                                position: player.position,
                                velocity: [0; 3],
                                facing: 0,
                                level: 1,
                                health_percent: 100,
                                flags: EntityFlags::default(),
                            },
                        ));
                    }
                }
                // On the Outpost's open plaza in rows 3.5 m apart, each row 6 m behind the last
                // (Thorn three metres in front of the viewer in the depths), on the ground.
                let metre = mmorpg_core::UNITS_PER_METRE;
                let lift =
                    player.position[1] - scenery.ground_at(player.position[0], player.position[2]);
                let mut projection = base.clone();
                projection
                    .entities
                    .retain(|unit| unit.kind == EntityKind::Player);
                for (index, (_, unit)) in row.iter_mut().enumerate() {
                    let index = index as i32;
                    let [x, z] = if depths {
                        [player.position[0], player.position[2] + 3 * metre]
                    } else {
                        [
                            -7 * metre + (index % 5) * 350,
                            8 * metre + (index / 5) * 6 * metre,
                        ]
                    };
                    unit.position = [x, scenery.ground_at(x, z) + lift, z];
                    projection.entities.push(unit.clone());
                }
                projection.entities.sort_by_key(|unit| (unit.kind, unit.id));
                let now = Instant::now();
                let mut presentation =
                    Presentation::new(1, scenery.clone(), Arc::clone(&content), now).unwrap();
                presentation.set_reduced_motion(true);
                presentation.push(projection, now).unwrap();
                for (index, (name, unit)) in row.iter().enumerate() {
                    let at = mmorpg_presentation::geometry::position_f32(unit.position);
                    let view = CameraView {
                        field_of_view_degrees: 50.0,
                        eye: [at[0] + 0.6, at[1] + 2.2, at[2] + 4.2],
                        target: [at[0], at[1] + 1.05, at[2]],
                    };
                    let now = now + Duration::from_secs(2 * index as u64 + 2);
                    for step in 0..6 {
                        let _ = presentation.frame(
                            &world,
                            now - Duration::from_millis(250 * (6 - step)),
                            view,
                        );
                    }
                    let frame = presentation.frame(&world, now, view);
                    let pixels = readback(&frame, &[], view, size, None).await.unwrap();
                    let path = directory.join(format!("{name}.png"));
                    image::save_buffer(
                        &path,
                        &pixels,
                        size[0],
                        size[1],
                        image::ExtendedColorType::Rgba8,
                    )
                    .unwrap();
                    println!("saved {}", path.display());
                    manifest.push(serde_json::json!({
                        "name": name,
                        "eye": view.eye,
                        "target": view.target,
                    }));
                }
            }
            let manifest = serde_json::json!({ "size": size, "shots": manifest });
            std::fs::write(
                directory.join("views.json"),
                serde_json::to_string_pretty(&manifest).unwrap() + "\n",
            )
            .unwrap();
        });
    }

    /// One GPU world reused across a clip's frames (#1378): render, then read the pixels back.
    struct Recorder {
        renderer: SceneRenderer,
        texture: wgpu::Texture,
        target: wgpu::TextureView,
        size: [u32; 2],
    }

    impl Recorder {
        async fn new(size: [u32; 2]) -> Self {
            let instance = wgpu::Instance::default();
            let adapter = instance.request_adapter(&Default::default()).await.unwrap();
            let renderer = SceneRenderer::new(
                &adapter,
                wgpu::TextureFormat::Rgba8UnormSrgb,
                size[0],
                size[1],
            )
            .await
            .unwrap();
            let texture = renderer.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("combat video"),
                size: wgpu::Extent3d {
                    width: size[0],
                    height: size[1],
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8UnormSrgb,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            let target = texture.create_view(&Default::default());
            Self {
                renderer,
                texture,
                target,
                size,
            }
        }

        fn shoot(&mut self, frame: &WorldFrame, camera: CameraView) -> Vec<u8> {
            self.renderer
                .render(&self.target, frame, &[], camera, None)
                .unwrap();
            texture_pixels(
                &self.renderer,
                &self.texture,
                self.size,
                Duration::from_secs(10),
            )
            .unwrap()
        }
    }

    /// 3×5 digit glyphs, a bit per pixel row-major from the top left.
    const DIGITS: [u16; 10] = [
        0b111_101_101_101_111,
        0b010_110_010_010_111,
        0b111_001_111_100_111,
        0b111_001_111_001_111,
        0b101_101_111_001_001,
        0b111_100_111_001_111,
        0b111_100_111_101_111,
        0b111_001_010_010_010,
        0b111_101_111_101_111,
        0b111_101_111_001_111,
    ];

    /// An RGBA image being annotated.
    struct Canvas<'a> {
        pixels: &'a mut [u8],
        size: [u32; 2],
    }

    impl Canvas<'_> {
        fn dot(&mut self, x: i32, y: i32, colour: [u8; 3]) {
            if x < 0 || y < 0 || x >= self.size[0] as i32 || y >= self.size[1] as i32 {
                return;
            }
            let i = ((y as u32 * self.size[0] + x as u32) * 4) as usize;
            self.pixels[i..i + 3].copy_from_slice(&colour);
        }

        fn rect(&mut self, [x, y, w, h]: [i32; 4], colour: [u8; 3]) {
            for dy in 0..h {
                for dx in 0..w {
                    self.dot(x + dx, y + dy, colour);
                }
            }
        }

        /// A capsule's outline as `camera` sees it (#1604): a ring about each end, its radius
        /// projected across the view, and the two sides joining them.
        fn capsule(
            &mut self,
            camera: CameraView,
            ends: [[f32; 3]; 2],
            radius: f32,
            colour: [u8; 3],
        ) {
            let forward = std::array::from_fn::<f32, 3, _>(|i| camera.target[i] - camera.eye[i]);
            let right = [-forward[2], 0., forward[0]];
            let length = right[0].hypot(right[2]).max(1e-6);
            let project = |p: [f32; 3]| project_to_viewport(camera, self.size, p);
            let ring = |p: [f32; 3], at: [f32; 2]| {
                project(std::array::from_fn(|i| p[i] + right[i] / length * radius))
                    .map_or(0., |edge| (edge[0] - at[0]).hypot(edge[1] - at[1]))
            };
            let (Some(a), Some(b)) = (project(ends[0]), project(ends[1])) else {
                return;
            };
            let (ra, rb) = (ring(ends[0], a), ring(ends[1], b));
            for (centre, r) in [(a, ra), (b, rb)] {
                let point = |n: u32| {
                    let angle = n as f32 / 24. * std::f32::consts::TAU;
                    [centre[0] + r * angle.cos(), centre[1] + r * angle.sin()]
                };
                for n in 0..24 {
                    self.line(point(n), point(n + 1), colour, 0);
                }
            }
            let d = [b[0] - a[0], b[1] - a[1]];
            let len = d[0].hypot(d[1]);
            if len > 0.5 {
                let n = [-d[1] / len, d[0] / len];
                for side in [1., -1.] {
                    self.line(
                        [a[0] + side * n[0] * ra, a[1] + side * n[1] * ra],
                        [b[0] + side * n[0] * rb, b[1] + side * n[1] * rb],
                        colour,
                        0,
                    );
                }
            }
        }

        fn line(&mut self, a: [f32; 2], b: [f32; 2], colour: [u8; 3], width: i32) {
            let steps = ((b[0] - a[0]).abs().max((b[1] - a[1]).abs()) as i32).max(1);
            for s in 0..=steps {
                let t = s as f32 / steps as f32;
                let [x, y] = [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
                for dx in -width..=width {
                    for dy in -width..=width {
                        self.dot(x as i32 + dx, y as i32 + dy, colour);
                    }
                }
            }
        }

        /// `value` in 3×5 digits scaled by `scale`, on a dark plate, from (`x`, `y`).
        fn number(&mut self, value: u32, [x, y]: [i32; 2], scale: i32, colour: [u8; 3]) {
            let text = value.to_string();
            let width = text.len() as i32 * 4 * scale + scale;
            self.rect(
                [x - scale, y - scale, width + scale, 7 * scale],
                [20, 20, 20],
            );
            for (n, digit) in text.bytes().enumerate() {
                let glyph = DIGITS[usize::from(digit - b'0')];
                for row in 0..5 {
                    for column in 0..3 {
                        if glyph >> (14 - (row * 3 + column)) & 1 == 1 {
                            self.rect(
                                [
                                    x + (n as i32 * 4 + column) * scale,
                                    y + row * scale,
                                    scale,
                                    scale,
                                ],
                                colour,
                            );
                        }
                    }
                }
            }
        }
    }

    /// The masonry kit's longest flight (asset-tooling greyhaven-masonry, #1640): its `tread…`
    /// collision proxies' centres and sizes in metres, read from the fetched bundle.
    fn kit_flight_treads() -> Vec<([f32; 3], [f32; 3])> {
        let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../web/public/scenery/greyhaven-masonry.kit/attachments");
        let descriptor = std::fs::read_dir(&directory)
            .expect("the masonry kit is fetched (scripts/fetch-bundles.sh)")
            .map(|entry| entry.unwrap().path())
            .find(|path| {
                path.extension()
                    .is_some_and(|extension| extension == "json")
            })
            .unwrap();
        let descriptor: serde_json::Value =
            serde_json::from_slice(&std::fs::read(descriptor).unwrap()).unwrap();
        let vector = |value: &serde_json::Value| -> [f32; 3] {
            std::array::from_fn(|axis| value[axis].as_f64().unwrap() as f32)
        };
        descriptor["assets"]
            .as_array()
            .unwrap()
            .iter()
            .map(|asset| {
                asset["collisionProxies"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|proxy| {
                        proxy["name"]
                            .as_str()
                            .is_some_and(|name| name.starts_with("tread"))
                    })
                    .map(|proxy| (vector(&proxy["center"]), vector(&proxy["size"])))
                    .collect::<Vec<_>>()
            })
            .max_by_key(Vec::len)
            .unwrap()
    }

    /// Combat congruence videos (#1378): each listed class and main-hand weapon's standing chain
    /// (three strikes) or running strike, or a Ranger's shot with a sword in hand, drawn by the
    /// real zone and shared presenter at the game's speed (one frame per 60 Hz tick) from three
    /// cameras side by side (side, front three-quarter, the game's over-the-shoulder view), at a
    /// second player standing in reach (free-for-all combat) so its hit reaction, the hitstop
    /// and the hit effects show. Over each view: the winding strike's zone slash (yellow where
    /// its blade has passed and dim ahead of it, #1603; its contact segment red; orange whole at
    /// the contact), every nearby body's hurt volumes (#1604: the striker cyan, the others
    /// magenta, at the body's drawn place, which the client interpolates 2 ticks behind, #1058),
    /// a beast's blow ball white while it winds up, and, top left, the tick since the clip began,
    /// a red plate on each contact tick and a green one on each tick the zone dealt damage.
    /// Further cases (#1604) jump and jump-strike, roll in place and on the run, raise the
    /// Warden's guard lanes against a striking target, kill a 1-health target, and fight a
    /// Greyhaven wolf; the cameras follow a jumper or roller. The #1672 cases strike a Greyhaven
    /// wolf and bear (an ordinary hit, a critical one and Shield Bash), the cameras on the beast
    /// through its own reaction. The #1692 case pulls a Greyhaven wolf with a Ranger's Aimed Shot
    /// from 15 m, the cameras on the wolf running in. The #1692 slice 6 cases draw every body's
    /// collision capsule: a Druid shifting to the wolf and back (`wolf-form`), a Warden in a wolf
    /// pack (`wolf-pack`) and a cave spider's ball (`spider-ball`). The #1723 case raises a
    /// skeleton on the Wolfrun rim with the drop behind (`rim-raise`). Each clip is an H.264
    /// MP4 `<case>.mp4` in `MMORPG_COMBAT_VIDEOS`, with its first contact frame `<case>.png`;
    /// `MMORPG_COMBAT_ONLY` keeps the cases whose name contains it. Needs `ffmpeg`.
    #[test]
    #[ignore = "requires a GPU and ffmpeg; manual combat congruence evidence"]
    fn combat_congruence_videos() {
        use mmorpg_core::{
            CharacterId, CharacterRecord, ClassChoice, EntityRef, Equipment, GreatWeapon, ItemId,
            PlayerClass, PlayerCombatPolicy, Sex, ZoneCommand, ZoneContent, ZoneEvent,
        };
        use std::time::Duration;
        let Some(directory) = std::env::var_os("MMORPG_COMBAT_VIDEOS") else {
            return;
        };
        let only = std::env::var("MMORPG_COMBAT_ONLY").unwrap_or_default();
        let directory = std::path::PathBuf::from(directory);
        std::fs::create_dir_all(&directory).unwrap();
        #[derive(Clone, Copy, PartialEq)]
        enum Act {
            Chain,
            Running,
            Shot,
            // #1604: the hurt volumes through a jump and a jumping strike, rolls, the guard
            // lanes against a striking target, a killing chain and a wolf's fight.
            Jump,
            Roll,
            Guard,
            Death,
            Beast,
            // #1605: the collision capsule's posture: a running jump over a wall its tucked
            // legs clear, a roll under a slab, held low under it, then walking out to stand.
            Over,
            Under,
            // #1645: the hurt volumes through the loops (standing, a snared walk, the run) and a
            // class cast.
            Idle,
            Walk,
            Run,
            Cast,
            // #1640: step-up and step-down: running and walking (backpedalling) up the masonry
            // kit's flight onto its landing and back down, running over a 15 cm kerb and back,
            // and running into a 35 cm ledge, above the step-up's reach, which stops it.
            Flight,
            FlightWalk,
            Kerb,
            Ledge,
            // #1627: the target's hit reactions: a light hit, a critical (heavy) one and a
            // Shield Bash's knockback, the cameras on the target.
            Light,
            Heavy,
            Knock,
            // #1627 holds (Atlas 5.2.i1627-3): the knocked-down Cleric tries to strike, cast,
            // jump and walk until it is up; the Cleric casting Smite at the Warden is staggered
            // out of its cast by a critical blow and recasts after the lockout.
            Down,
            Staggered,
            // #1672: a Greyhaven beast of this family struck by the Warden: 0 an ordinary hit
            // (a flinch), 1 a critical one (a stagger), 2 Shield Bash (a knockback), the
            // cameras on the beast.
            Struck(mmorpg_core::CreatureFamily, u8),
            // #1692: a plain jump's landing and a standing roll, each left to play out while the
            // body stands, so the zone's volumes follow the drawn tail after the zone has ended
            // the action.
            Land,
            Recover,
            // #1692: a Greyhaven wolf the Ranger pulls with Aimed Shot from 15 m, running in at
            // it, the cameras on the wolf: its volumes follow its drawn run.
            Chase,
            // #1704: a monster of this family fights the Warden, who only stands guard; and a
            // Necromancer raises a skeleton and sends it at a field rat.
            Monster(mmorpg_core::CreatureFamily),
            Raise,
            // #1723: a Necromancer on the Wolfrun rim (the necromancer-drain review spot) raises
            // a skeleton with the basin's drop behind her, the cameras on the rim and the drop.
            Rim,
            // #1692 slice 6, every body's collision capsule drawn: a Druid takes the wolf's
            // shape, runs at a standing Cleric, backs off and returns to caster form; a
            // Warden among a Greyhaven wolf pack; a cave spider's ball engaging a Warden.
            Shift,
            Pack,
            Ball,
            // #1802: the arcade cleave: a Warden in a wolf pack striking its chain into it, the
            // blade carving through every wolf on its arc; and a directed Heroic Strike of this
            // height (centre) at a standing target: the overhead and the low flat sweep.
            Cleave,
            Directed(mmorpg_core::StrikeHeight),
        }
        use Act::{
            Ball, Beast, Cast, Chain, Chase, Cleave, Death, Directed, Down, Flight, FlightWalk,
            Guard, Heavy, Idle, Jump, Kerb, Knock, Land, Ledge, Light, Monster, Over, Pack, Raise,
            Recover, Rim, Roll, Run, Running, Shift, Shot, Staggered, Struck, Under, Walk,
        };
        // The commands a step case's walker sends on `frame` (#1640): up (+Z) and back down.
        let step_script = |act: Act, frame: u32| -> Vec<ZoneCommand> {
            let go = |forward, facing| ZoneCommand::Move {
                forward,
                strafe: 0,
                facing,
            };
            match (act, frame) {
                (Flight | Kerb | Ledge, 0 | 60 | 130) => vec![go(0, 0)],
                (Flight | Kerb | Ledge, 10) => vec![go(1, 0)],
                (Flight | Kerb | Ledge, 80) => vec![go(1, 32_768)],
                (FlightWalk, 0 | 90 | 190) => vec![go(0, 32_768)],
                (FlightWalk, 10) => vec![go(-1, 32_768)],
                (FlightWalk, 110) => vec![go(-1, 0)],
                _ => Vec::new(),
            }
        };
        // The commands a reaction case's striker sends on `frame` (#1627).
        let reaction_script = |act: Act, frame: u32| -> Vec<ZoneCommand> {
            match (act, frame) {
                (Light | Heavy, 0) | (Staggered, 10) => vec![ZoneCommand::Swing {
                    facing: 0,
                    aim: Some(0),
                }],
                (Knock | Down, 5) => vec![ZoneCommand::UseAbility {
                    ability: mmorpg_core::ability::ids::SHIELD_BASH.get(),
                    target: Some(EntityRef::Player(2)),
                    facing: Some(0),
                }],
                _ => Vec::new(),
            }
        };
        // The commands a struck beast's case (#1672) sends on `frame`: from `start`, a swing at
        // the beast wherever it stands, or Shield Bash 5 ticks later.
        let beast_script = |act: Act,
                            frame: u32,
                            start: u32,
                            zone: &ZoneSimulation,
                            beast: EntityRef|
         -> Vec<ZoneCommand> {
            let Struck(_, blow) = act else {
                return Vec::new();
            };
            let debug = zone.hitbox_debug();
            let centre = |unit: EntityRef| {
                debug
                    .bodies
                    .iter()
                    .find(|body| body.entity == unit)
                    .map(|body| body.centre)
            };
            let facing = match (centre(EntityRef::Player(1)), centre(beast)) {
                (Some(me), Some(it)) => {
                    let turn = ((it[0] - me[0]) as f32).atan2((it[2] - me[2]) as f32)
                        / std::f32::consts::TAU;
                    (turn.rem_euclid(1.) * 65_536.) as u32 as u16
                }
                _ => 0,
            };
            match blow {
                0 | 1 if frame == start => vec![ZoneCommand::Swing { facing, aim: None }],
                2 if frame == start + 5 => vec![ZoneCommand::UseAbility {
                    ability: mmorpg_core::ability::ids::SHIELD_BASH.get(),
                    target: Some(beast),
                    facing: Some(facing),
                }],
                _ => Vec::new(),
            }
        };
        // The commands a hold case's target (the Cleric) sends on `frame` (#1627).
        let target_script = |act: Act, frame: u32| -> Vec<ZoneCommand> {
            let smite = ZoneCommand::UseAbility {
                ability: mmorpg_core::ability::ids::SMITE.get(),
                target: Some(EntityRef::Player(1)),
                facing: Some(32_768),
            };
            let walk = |forward| ZoneCommand::Move {
                forward,
                strafe: 0,
                facing: 32_768,
            };
            match (act, frame) {
                (Down, 20 | 35 | 50 | 65 | 80) => vec![
                    ZoneCommand::Swing {
                        facing: 32_768,
                        aim: Some(0),
                    },
                    smite,
                    ZoneCommand::Jump,
                    walk(1),
                ],
                (Down, 110) => vec![walk(0)],
                (Staggered, 0 | 32 | 70) => vec![smite],
                _ => Vec::new(),
            }
        };
        // The commands a posture case's striker sends on `frame` (#1605).
        let posture_script = |act: Act, frame: u32| -> Vec<ZoneCommand> {
            let run = |forward| ZoneCommand::Move {
                forward,
                strafe: 0,
                facing: 0,
            };
            match (act, frame) {
                (Over | Under, 0) | (Over, 90) | (Under, 50 | 150) => vec![run(0)],
                (Over, 10) | (Under, 10 | 110) => vec![run(1)],
                (Over, 20) => vec![ZoneCommand::Jump],
                (Under, 12) => vec![ZoneCommand::Roll],
                _ => Vec::new(),
            }
        };
        let shortsword = Some(ItemId::new(3));
        let cases: Vec<(PlayerClass, Option<ItemId>, &str, Act)> = vec![
            (PlayerClass::Warden, None, "sword", Chain),
            (PlayerClass::Warden, None, "sword", Running),
            (PlayerClass::Druid, None, "staff", Chain),
            (PlayerClass::Druid, None, "staff", Running),
            (PlayerClass::Arcanist, None, "staff", Chain),
            (PlayerClass::Rogue, None, "daggers", Chain),
            (PlayerClass::Rogue, None, "daggers", Running),
            (PlayerClass::Ranger, None, "bow", Chain),
            (PlayerClass::Ranger, None, "bow", Running),
            (PlayerClass::Ranger, shortsword, "shortsword", Chain),
            (PlayerClass::Ranger, shortsword, "shortsword", Shot),
            (PlayerClass::Ranger, Some(ItemId::new(2)), "dagger", Chain),
            (PlayerClass::Arcanist, shortsword, "shortsword", Chain),
            (PlayerClass::Rogue, shortsword, "shortsword", Chain),
            (PlayerClass::Cleric, Some(ItemId::new(4)), "wand", Chain),
            (PlayerClass::Druid, Some(ItemId::new(12)), "mace", Chain),
            (PlayerClass::Warden, Some(ItemId::new(12)), "mace", Chain),
            (PlayerClass::Warden, Some(ItemId::new(2)), "dagger", Chain),
            (PlayerClass::Warden, Some(ItemId::new(27)), "cleaver", Chain),
            (
                PlayerClass::Warden,
                Some(ItemId::new(30)),
                "hollowpine",
                Chain,
            ),
            (
                PlayerClass::Warden,
                Some(ItemId::new(30)),
                "hollowpine",
                Running,
            ),
            (
                PlayerClass::Warden,
                Some(GreatWeapon::Maul.item()),
                "maul",
                Chain,
            ),
            (
                PlayerClass::Warden,
                Some(GreatWeapon::Maul.item()),
                "maul",
                Running,
            ),
            (
                PlayerClass::Warden,
                Some(GreatWeapon::GreatHammer.item()),
                "greathammer",
                Chain,
            ),
            (
                PlayerClass::Warden,
                Some(GreatWeapon::GreatAxe.item()),
                "greataxe",
                Chain,
            ),
            (
                PlayerClass::Warden,
                Some(GreatWeapon::GreatAxe.item()),
                "greataxe",
                Running,
            ),
            (
                PlayerClass::Warden,
                Some(GreatWeapon::Greatsword.item()),
                "greatsword",
                Chain,
            ),
            (
                PlayerClass::Warden,
                Some(GreatWeapon::Greatsword.item()),
                "greatsword",
                Running,
            ),
            (PlayerClass::Warden, None, "sword", Jump),
            (PlayerClass::Ranger, Some(ItemId::new(2)), "dagger", Jump),
            (PlayerClass::Warden, None, "sword", Roll),
            (PlayerClass::Ranger, Some(ItemId::new(2)), "dagger", Roll),
            (PlayerClass::Warden, None, "sword", Land),
            (PlayerClass::Warden, None, "sword", Recover),
            (PlayerClass::Warden, None, "sword", Guard),
            (PlayerClass::Warden, None, "sword", Death),
            (PlayerClass::Ranger, Some(ItemId::new(2)), "dagger", Death),
            (PlayerClass::Warden, None, "sword", Beast),
            (PlayerClass::Ranger, Some(ItemId::new(2)), "dagger", Beast),
            (
                PlayerClass::Warden,
                None,
                "sword",
                Monster(mmorpg_core::CreatureFamily::Mirefin),
            ),
            (
                PlayerClass::Warden,
                None,
                "sword",
                Monster(mmorpg_core::CreatureFamily::Ogre),
            ),
            // #1692 slice 5: a cave spider's fangs and a cave bat's jaw bite the Warden.
            (
                PlayerClass::Warden,
                None,
                "sword",
                Monster(mmorpg_core::CreatureFamily::Spider),
            ),
            (
                PlayerClass::Warden,
                None,
                "sword",
                Monster(mmorpg_core::CreatureFamily::Bat),
            ),
            (PlayerClass::Necromancer, None, "staff", Raise),
            (PlayerClass::Necromancer, None, "staff", Rim),
            (PlayerClass::Warden, None, "sword", Over),
            (PlayerClass::Ranger, Some(ItemId::new(2)), "dagger", Over),
            (PlayerClass::Warden, None, "sword", Under),
            (PlayerClass::Ranger, Some(ItemId::new(2)), "dagger", Under),
            (PlayerClass::Warden, None, "sword", Idle),
            (PlayerClass::Warden, None, "sword", Walk),
            (PlayerClass::Warden, None, "sword", Run),
            (PlayerClass::Ranger, None, "bow", Run),
            (PlayerClass::Arcanist, None, "staff", Cast),
            (PlayerClass::Warden, None, "sword", Flight),
            (PlayerClass::Warden, None, "sword", FlightWalk),
            (PlayerClass::Warden, None, "sword", Kerb),
            (PlayerClass::Warden, None, "sword", Ledge),
            (PlayerClass::Warden, None, "sword", Light),
            (PlayerClass::Warden, None, "sword", Heavy),
            (PlayerClass::Warden, None, "sword", Knock),
            (PlayerClass::Warden, None, "sword", Down),
            (PlayerClass::Warden, None, "sword", Staggered),
        ];
        let mut cases = cases;
        cases.push((PlayerClass::Ranger, None, "bow", Chase));
        cases.push((PlayerClass::Druid, None, "staff", Shift));
        cases.push((PlayerClass::Warden, None, "sword", Pack));
        cases.push((PlayerClass::Warden, None, "sword", Cleave));
        cases.push((
            PlayerClass::Warden,
            None,
            "sword",
            Directed(mmorpg_core::StrikeHeight::High),
        ));
        cases.push((
            PlayerClass::Warden,
            None,
            "sword",
            Directed(mmorpg_core::StrikeHeight::Low),
        ));
        cases.push((PlayerClass::Warden, None, "sword", Ball));
        // #1770: Ironback's charge, rolled out of as it takes off, and the Redbrand Brute's
        // Overhead Smash, its footprint filling until the Warden steps out of it.
        cases.push((
            PlayerClass::Warden,
            None,
            "sword",
            Monster(mmorpg_core::CreatureFamily::Boar),
        ));
        cases.push((
            PlayerClass::Warden,
            None,
            "sword",
            Monster(mmorpg_core::CreatureFamily::Redbrand),
        ));
        for family in [
            mmorpg_core::CreatureFamily::Wolf,
            mmorpg_core::CreatureFamily::Bear,
        ] {
            for blow in 0..3 {
                cases.push((PlayerClass::Warden, None, "sword", Struck(family, blow)));
            }
        }
        let content = Arc::new(
            ZoneContent::clone(&greyhaven_vale::content())
                .with_player_combat(PlayerCombatPolicy::FreeForAll),
        );
        let mut scenery = greyhaven_vale_scenery();
        scenery.content_revision = content.revision();
        let world = WorldScene::new(&scenery);
        let view_size = [480, 480];
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async {
            let mut recorder = Recorder::new(view_size).await;
            for (class, item, label, act) in cases {
                let act_name = match act {
                    Chain => "chain",
                    Running => "running",
                    Shot => "shot",
                    Jump => "jump",
                    Roll => "roll",
                    Land => "landing-tail",
                    Recover => "roll-recovery",
                    Guard => "guard",
                    Death => "death",
                    Beast => "wolf",
                    Monster(mmorpg_core::CreatureFamily::Mirefin) => "mirefin",
                    Monster(mmorpg_core::CreatureFamily::Ogre) => "ogre",
                    Monster(mmorpg_core::CreatureFamily::Spider) => "spider-bite",
                    Monster(mmorpg_core::CreatureFamily::Bat) => "bat-bite",
                    Monster(mmorpg_core::CreatureFamily::Boar) => "threat-boar-roll",
                    Monster(mmorpg_core::CreatureFamily::Redbrand) => "threat-brute-smash",
                    Monster(_) => "monster",
                    Raise => "raised-skeleton",
                    Rim => "rim-raise",
                    Over => "over-wall",
                    Under => "under-slab",
                    Idle => "idle",
                    Walk => "walk",
                    Run => "run",
                    Cast => "cast",
                    Flight => "steps-run",
                    FlightWalk => "steps-walk",
                    Kerb => "kerb",
                    Ledge => "ledge-35",
                    Light => "light-hit",
                    Heavy => "heavy-hit",
                    Knock => "knockback",
                    Down => "knockdown-acts",
                    Staggered => "staggered-cast",
                    Struck(mmorpg_core::CreatureFamily::Wolf, 0) => "wolf-light-hit",
                    Struck(mmorpg_core::CreatureFamily::Wolf, 1) => "wolf-heavy-hit",
                    Struck(mmorpg_core::CreatureFamily::Wolf, _) => "wolf-knockback",
                    Struck(mmorpg_core::CreatureFamily::Bear, 0) => "bear-light-hit",
                    Struck(mmorpg_core::CreatureFamily::Bear, 1) => "bear-heavy-hit",
                    Struck(mmorpg_core::CreatureFamily::Bear, _) => "bear-knockback",
                    Struck(..) => "beast-hit",
                    Chase => "wolf-chase",
                    Shift => "wolf-form",
                    Pack => "wolf-pack",
                    Cleave => "cleave-pack",
                    Directed(mmorpg_core::StrikeHeight::High) => "directed-overhead",
                    Directed(_) => "directed-low-sweep",
                    Ball => "spider-ball",
                };
                let name = format!("{}-{label}-{act_name}", class.name().to_lowercase());
                if !name.contains(&only) {
                    continue;
                }
                // A posture case's obstacle (#1605), as a fixed platform box on the green: a wall
                // 18 cm over a running jump's highest feet where it peaks, or a slab 1.4 m up
                // across the roll's path. A probe zone runs the case's script without it first.
                let obstacle = matches!(act, Over | Under).then(|| {
                    let mut probe =
                        ZoneSimulation::with_content(ZoneId::new(1), Arc::clone(&content)).unwrap();
                    let mut record = CharacterRecord::fresh(
                        ZoneId::new(1),
                        Arc::clone(&content),
                        ClassChoice {
                            class,
                            sex: Sex::Male,
                        },
                        CharacterId::new(format!("probe-{name}")).unwrap(),
                    )
                    .unwrap();
                    record.location.position =
                        [-1_550, mmorpg_core::PLAYER_HALF_EXTENTS_UNITS[1], 1_250];
                    probe.admit_character(1, &record).unwrap();
                    let feet = |probe: &ZoneSimulation| {
                        let debug = probe.hitbox_debug();
                        let body = debug
                            .bodies
                            .iter()
                            .find(|body| body.entity == EntityRef::Player(1))
                            .unwrap();
                        [
                            body.centre[0],
                            body.centre[1] - body.half[1],
                            body.centre[2],
                        ]
                    };
                    // The recording's warm-up: settle, a swing away to draw the weapon, rest.
                    for tick in 0..121 {
                        if tick == 20 {
                            let away = ZoneCommand::Swing {
                                facing: 32_768,
                                aim: Some(0),
                            };
                            probe.apply_command(1, 1, away).unwrap();
                        }
                        probe.advance_tick().unwrap();
                    }
                    let ground = feet(&probe);
                    let mut sequence = 2;
                    let mut path = Vec::new();
                    for frame in 0..100 {
                        for command in posture_script(act, frame) {
                            probe.apply_command(1, sequence, command).unwrap();
                            sequence += 1;
                        }
                        probe.advance_tick().unwrap();
                        path.push(feet(&probe));
                    }
                    let (low, half) = if act == Over {
                        let apex = path.iter().max_by_key(|at| at[1]).unwrap();
                        let top = apex[1] - ground[1] + 18;
                        (
                            [ground[0], ground[1] + top / 2, apex[2]],
                            [150, top / 2, 10],
                        )
                    } else {
                        (
                            [ground[0], ground[1] + 155, ground[2] + 400],
                            [150, 15, 250],
                        )
                    };
                    // The first static body ID past every collider, door and platform.
                    let body = content
                        .definition()
                        .colliders()
                        .iter()
                        .map(|collider| collider.id)
                        .chain(content.doors().iter().map(|door| door.body))
                        .chain(content.platforms().iter().map(|platform| platform.body))
                        .chain(content.ramps().iter().map(|ramp| ramp.body))
                        .chain(content.rocks().iter().map(|(body, _)| *body))
                        .max()
                        .unwrap_or(0)
                        + 1;
                    mmorpg_core::Platform {
                        id: mmorpg_core::PlatformId::new(9_605),
                        body,
                        half_extents: half,
                        low,
                        high: [low[0], low[1], low[2] + 1],
                        speed: 1,
                        dwell: 1_000_000,
                    }
                });
                // Where a step case starts (#1640): the open green west of the inn.
                let step_start = [-1_550, 0, 1_250];
                // A step case's steps (#1640), as fixed platform boxes ahead (+Z) of where its
                // walker settles: the masonry kit's flight (its seven `tread…` proxies, turned to
                // rise along +Z, the lowest riser 1.34 m ahead) with a 2 m landing at the top, or
                // a 15 cm kerb 2 m deep, or a 35 cm ledge as deep.
                let steps: Vec<([i32; 3], [i32; 3])> = match act {
                    Flight | FlightWalk | Kerb | Ledge => {
                        let mut probe =
                            ZoneSimulation::with_content(ZoneId::new(1), Arc::clone(&content))
                                .unwrap();
                        let mut record = CharacterRecord::fresh(
                            ZoneId::new(1),
                            Arc::clone(&content),
                            ClassChoice {
                                class,
                                sex: Sex::Male,
                            },
                            CharacterId::new(format!("probe-{name}")).unwrap(),
                        )
                        .unwrap();
                        record.location.position = [
                            step_start[0],
                            step_start[1] + mmorpg_core::PLAYER_HALF_EXTENTS_UNITS[1],
                            step_start[2],
                        ];
                        probe.admit_character(1, &record).unwrap();
                        for _ in 0..30 {
                            probe.advance_tick().unwrap();
                        }
                        let body = probe
                            .hitbox_debug()
                            .bodies
                            .into_iter()
                            .find(|body| body.entity == EntityRef::Player(1))
                            .unwrap();
                        let [x, ground, z] = [
                            body.centre[0],
                            body.centre[1] - body.half[1],
                            body.centre[2],
                        ];
                        if act == Kerb {
                            vec![([x, ground + 7, z + 250], [150, 8, 100])]
                        } else if act == Ledge {
                            vec![([x, ground + 17, z + 250], [150, 18, 100])]
                        } else {
                            let mut boxes: Vec<_> = kit_flight_treads()
                                .into_iter()
                                .map(|(centre, size)| {
                                    let units = |metres: f32| (metres * 100.).round() as i32;
                                    (
                                        [
                                            x,
                                            ground + units(centre[1] + 2.0),
                                            z + 134 + units(-centre[2]),
                                        ],
                                        [units(size[0] / 2.), units(size[1] / 2.), 16],
                                    )
                                })
                                .collect();
                            let top = boxes.iter().map(|(c, h)| c[2] + h[2]).max().unwrap();
                            boxes.push(([x, ground + 88, top + 100], [60, 88, 100]));
                            boxes
                        }
                    }
                    _ => Vec::new(),
                };
                // The first static body ID past every collider, door and platform.
                let first_body = content
                    .definition()
                    .colliders()
                    .iter()
                    .map(|collider| collider.id)
                    .chain(content.doors().iter().map(|door| door.body))
                    .chain(content.platforms().iter().map(|platform| platform.body))
                    .chain(content.ramps().iter().map(|ramp| ramp.body))
                    .chain(content.rocks().iter().map(|(body, _)| *body))
                    .max()
                    .unwrap_or(0)
                    + 1;
                let obstacles: Vec<mmorpg_core::Platform> = obstacle
                    .into_iter()
                    .chain(steps.iter().zip(0..).map(|(&(low, half), index)| {
                        mmorpg_core::Platform {
                            id: mmorpg_core::PlatformId::new(9_640 + index),
                            body: first_body + index,
                            half_extents: half,
                            low,
                            high: [low[0], low[1], low[2] + 1],
                            speed: 1,
                            dwell: 1_000_000,
                        }
                    }))
                    .collect();
                let content = if obstacles.is_empty() {
                    Arc::clone(&content)
                } else {
                    let mut platforms = content.platforms().to_vec();
                    platforms.extend(obstacles.iter().copied());
                    Arc::new(
                        ZoneContent::clone(&content)
                            .with_platforms(platforms)
                            .unwrap(),
                    )
                };
                let mut scenery = scenery.clone();
                scenery.content_revision = content.revision();
                let mut zone =
                    ZoneSimulation::with_content(ZoneId::new(1), Arc::clone(&content)).unwrap();
                // The striker stands at the open green west of the inn, facing +Z (yaw 0), the
                // target in reach ahead facing it; a runner starts further back, a shooter 6 m.
                // A wolf's fight (#1604) stands 1.3 m before a Greyhaven wolf's spawn, on its
                // ground, and the aggressive wolf engages; there is no second player. A struck
                // beast's case (#1672) stands as far before its family's spawn nearest the green
                // as its body is deep, plus 0.6 m.
                let mut beast = None;
                let feet = if matches!(
                    act,
                    Beast | Chase | Struck(..) | Monster(_) | Raise | Pack | Cleave | Ball
                ) {
                    let family = match act {
                        Struck(family, _) | Monster(family) => family,
                        Ball => mmorpg_core::CreatureFamily::Spider,
                        _ => mmorpg_core::CreatureFamily::Wolf,
                    };
                    // A pack's case (#1692) stands at the wolf with the most wolves spawned
                    // within 8 m of it.
                    let crowd = |at: [i32; 2], spawns: &[&mmorpg_core::CreatureSpawn]| {
                        spawns
                            .iter()
                            .filter(|other| {
                                (i64::from(other.position[0] - at[0])).pow(2)
                                    + (i64::from(other.position[1] - at[1])).pow(2)
                                    <= 800 * 800
                            })
                            .count()
                    };
                    // The aggressive wolf spawned nearest the green, where its body stands.
                    let wolves: Vec<_> = content
                        .creature_templates()
                        .iter()
                        .filter(|template| {
                            // The raised skeleton's case (#1704) at a field rat in the open.
                            if act == Raise {
                                return template.family == mmorpg_core::CreatureFamily::Vermin
                                    && template.prop().is_none();
                            }
                            template.family == family
                                && template.prop().is_none()
                                // The Brute's case (#1770) faces the Brute alone of its family.
                                && (act != Monster(mmorpg_core::CreatureFamily::Redbrand)
                                    || template.id
                                        == mmorpg_greyhaven::greyhaven_vale::units::templates::REDBRAND_BRUTE)
                                && (matches!(act, Struck(..))
                                    || matches!(
                                        template.behaviour,
                                        mmorpg_core::CreatureBehaviour::Aggressive
                                    ))
                        })
                        .map(|template| template.id)
                        .collect();
                    // A monster's case (#1704) on dry ground: most Mirefins swim the lakes.
                    let bodies = zone.hitbox_debug().bodies;
                    let dry = |spawn: &&mmorpg_core::CreatureSpawn| {
                        !matches!(act, Monster(_) | Raise)
                            || bodies
                                .iter()
                                .find(|body| body.entity == EntityRef::Creature(spawn.id))
                                .is_some_and(|body| {
                                    mmorpg_core::WaterMode::of_player(
                                        content.waters(),
                                        [
                                            body.centre[0],
                                            body.centre[1] - body.half[1]
                                                + mmorpg_core::PLAYER_HALF_EXTENTS_UNITS[1],
                                            body.centre[2],
                                        ],
                                    ) == mmorpg_core::WaterMode::Dry
                                })
                    };
                    // `MMORPG_COMBAT_SPAWN` picks the spawn by its ID.
                    let chosen = std::env::var("MMORPG_COMBAT_SPAWN")
                        .ok()
                        .and_then(|id| id.parse::<u32>().ok());
                    let family_spawns: Vec<_> = content
                        .creature_spawns()
                        .iter()
                        .filter(|spawn| wolves.contains(&spawn.template))
                        .filter(dry)
                        .filter(|spawn| chosen.is_none_or(|id| spawn.id.get() == id))
                        .collect();
                    let spawn = if matches!(act, Pack | Cleave) {
                        family_spawns
                            .iter()
                            .copied()
                            .max_by_key(|spawn| {
                                (
                                    crowd(spawn.position, &family_spawns),
                                    std::cmp::Reverse(spawn.id),
                                )
                            })
                            .unwrap()
                    } else {
                        family_spawns
                            .iter()
                            .copied()
                            .min_by_key(|spawn| {
                                (i64::from(spawn.position[0]) + 1_550).pow(2)
                                    + (i64::from(spawn.position[1]) - 1_250).pow(2)
                            })
                            .unwrap()
                    };
                    let body = zone
                        .hitbox_debug()
                        .bodies
                        .into_iter()
                        .find(|body| body.entity == EntityRef::Creature(spawn.id))
                        .unwrap();
                    beast = Some(EntityRef::Creature(spawn.id));
                    // A monster's case (#1704) stands just out of its reach, so the monster
                    // steps in and winds up; the Necromancer 3 m before a field rat, which
                    // her skeleton attacks.
                    let gap = match act {
                        Beast => 130,
                        Chase => 1_500,
                        Monster(family) => mmorpg_core::attack_reach(family) + 80,
                        Raise => 300,
                        Pack | Cleave => 150,
                        Ball => body.half[0].max(body.half[2]) + 150,
                        _ => body.half[0].max(body.half[2]) + 60,
                    };
                    let (x, z) = (body.centre[0], body.centre[2] - gap);
                    // A roosting bat (#995) hangs over the cave floor: the Warden stands on it.
                    let y = if family == mmorpg_core::CreatureFamily::Bat {
                        content.definition().ground_at(x, z)
                    } else {
                        body.centre[1] - body.half[1]
                    };
                    [x, y, z]
                } else if act == Rim {
                    // Where the review scenario stands her: on the rim's rock band.
                    let [x, z] = [-5_000, -2_800];
                    let ground = content
                        .definition()
                        .terrain()
                        .map_or(0, |terrain| terrain.height_at(x, z))
                        .max(
                            mmorpg_greyhaven::greyhaven_vale::landscape_rock_top([x, z])
                                .unwrap_or(i32::MIN),
                        );
                    [x, ground, z]
                } else {
                    step_start
                };
                let gap = match act {
                    Directed(_) => 110,
                    Cleave => 130,
                    Chain => std::env::var("MMORPG_COMBAT_GAP")
                        .ok()
                        .and_then(|g| g.parse().ok())
                        .unwrap_or(130),
                    Running => 650,
                    Shot => 600,
                    Jump | Roll | Land | Recover | Death | Beast | Monster(_) | Raise | Rim
                    | Over | Under | Flight | FlightWalk | Kerb | Ledge | Light | Heavy | Knock
                    | Down | Staggered | Struck(..) | Chase | Pack | Ball => 130,
                    Shift => 300,
                    Guard => 120,
                    Idle => 300,
                    Walk | Run => 3_000,
                    Cast => 600,
                };
                let record = |id: &str, class, at: [i32; 3], facing: u16, item: Option<ItemId>| {
                    let mut record = CharacterRecord::fresh(
                        ZoneId::new(1),
                        Arc::clone(&content),
                        ClassChoice {
                            class,
                            sex: Sex::Male,
                        },
                        CharacterId::new(id.to_owned()).unwrap(),
                    )
                    .unwrap();
                    record.level = 10;
                    if let Some(item) = item {
                        let mut slots = *record.equipment.slots();
                        slots[0] = Some(item);
                        if GreatWeapon::of_item(item).is_some() {
                            slots[1] = None;
                        }
                        record.equipment = Equipment::from_slots(slots).unwrap();
                    }
                    record.location.zone_id = ZoneId::new(1);
                    record.location.position = [
                        at[0],
                        at[1] + mmorpg_core::PLAYER_HALF_EXTENTS_UNITS[1],
                        at[2],
                    ];
                    record.location.facing = facing;
                    record
                };
                // The rim's Necromancer faces west, her back to the drop.
                let facing = if act == Rim { 49_152 } else { 0 };
                let mut striker = record(&format!("striker-{name}"), class, feet, facing, item);
                // A knockback case's Warden (#1627) has been taught Shield Bash.
                if matches!(act, Knock | Down | Struck(_, 2)) {
                    striker
                        .quests
                        .taught
                        .insert(mmorpg_core::ability::ids::SHIELD_BASH);
                }
                // The raising Necromancer (#1704) knows Raise Skeleton.
                if matches!(act, Raise | Rim) {
                    striker
                        .quests
                        .taught
                        .insert(mmorpg_core::ability::ids::RAISE_SKELETON);
                }
                // A pack's Warden (#1692) is the wolves' level, so the whole pack takes it on
                // (its fresh record's health is a level-1 body's, within that level's).
                if matches!(act, Pack | Cleave) {
                    striker.level = 2;
                }
                // A directed case's Warden (#1802) has been taught Heroic Strike's directed mode.
                if matches!(act, Directed(_)) {
                    striker
                        .quests
                        .taught
                        .insert(mmorpg_core::ability::ids::HEROIC_STRIKE);
                }
                zone.admit_character(1, &striker).unwrap();
                let target_at = [feet[0], feet[1], feet[2] + gap];
                if !matches!(
                    act,
                    Beast
                        | Chase
                        | Monster(_)
                        | Raise
                        | Rim
                        | Over
                        | Under
                        | Flight
                        | FlightWalk
                        | Kerb
                        | Ledge
                        | Struck(..)
                        | Pack
                        | Cleave
                        | Ball
                ) {
                    // A walker's snare is the target Ranger's Concussive Shot.
                    let class = if act == Walk {
                        PlayerClass::Ranger
                    } else {
                        PlayerClass::Cleric
                    };
                    let mut target =
                        record(&format!("target-{name}"), class, target_at, 32_768, None);
                    if act == Death {
                        target.health = 1;
                    }
                    zone.admit_character(2, &target).unwrap();
                }
                // The directed case's Warden (#1802) has the rage for its Heroic Strike.
                if matches!(act, Directed(_)) {
                    let mut state = zone.snapshot().unwrap();
                    for player in &mut state.players {
                        player.combat.abilities.resource = 100;
                    }
                    zone = ZoneSimulation::from_snapshot(state, Arc::clone(&content)).unwrap();
                }
                // A reaction case (#1627) plays the seed whose blow lands as the case wants it:
                // a light case's blow an ordinary hit, a heavy one's critical, a knockback the
                // target thrown back. A probe zone runs the recording's warm-up and script.
                if matches!(act, Light | Heavy | Knock | Down | Staggered) {
                    let mut base = zone.snapshot().unwrap();
                    for player in &mut base.players {
                        player.combat.abilities.resource = 100;
                    }
                    let target_z = |probe: &ZoneSimulation| {
                        let state = probe.snapshot().unwrap();
                        state
                            .players
                            .iter()
                            .find(|player| player.player_id == 2)
                            .map_or(0., |player| player.position[2])
                    };
                    let lands = |seed: u64| {
                        let mut state = base.clone();
                        state.rng_state = seed;
                        let mut probe =
                            ZoneSimulation::from_snapshot(state, Arc::clone(&content)).unwrap();
                        let mut sequence = 1;
                        let mut send = |probe: &mut ZoneSimulation, command| {
                            probe.apply_command(1, sequence, command).unwrap();
                            sequence += 1;
                        };
                        for _ in 0..20 {
                            probe.advance_tick().unwrap();
                        }
                        let away = ZoneCommand::Swing {
                            facing: 32_768,
                            aim: Some(0),
                        };
                        send(&mut probe, away);
                        probe.advance_tick().unwrap();
                        for _ in 0..100 {
                            probe.advance_tick().unwrap();
                        }
                        let start = target_z(&probe);
                        let mut target_sequence = 1;
                        for frame in 0..60 {
                            for command in reaction_script(act, frame) {
                                send(&mut probe, command);
                            }
                            for command in target_script(act, frame) {
                                probe.apply_command(2, target_sequence, command).unwrap();
                                target_sequence += 1;
                            }
                            probe.advance_tick().unwrap();
                            let events = probe.snapshot_for_player(1).unwrap().events;
                            for event in events {
                                if let ZoneEvent::DamageDealt { critical, .. } = event
                                    && !matches!(act, Knock | Down)
                                {
                                    return critical == matches!(act, Heavy | Staggered);
                                }
                            }
                        }
                        matches!(act, Knock | Down) && (target_z(&probe) - start).abs() > 150.
                    };
                    let seed = (1..4_000u64).find(|&seed| lands(seed)).expect("a seed");
                    println!("{name}: seed {seed}");
                    base.rng_state = seed;
                    zone = ZoneSimulation::from_snapshot(base, Arc::clone(&content)).unwrap();
                }
                // A struck beast's case (#1672) plays the seed and start whose blow gives the beast
                // the reaction the case wants (a flinch, a stagger, a knockback), preferring one it
                // shows to its end. A probe zone runs the recording's warm-up and script.
                let mut struck_at = 0u32;
                if let (Struck(family, blow), Some(beast)) = (act, beast) {
                    use mmorpg_core::HitReaction;
                    let plan = match family {
                        mmorpg_core::CreatureFamily::Bear => mmorpg_core::hurt::BodyPlan::Bear,
                        _ => mmorpg_core::hurt::BodyPlan::Wolf,
                    };
                    // The zone's stream and the beast's own, which rolls the blows it takes.
                    let seeded = |state: &mut mmorpg_core::CanonicalZoneSnapshot, seed: u64| {
                        state.rng_state = seed;
                        for creature in &mut state.creatures {
                            if EntityRef::Creature(creature.creature_id) == beast {
                                creature.rng_state = seed;
                            }
                        }
                    };
                    let mut base = zone.snapshot().unwrap();
                    for player in &mut base.players {
                        player.combat.abilities.resource = 100;
                    }
                    let wanted = |reaction: HitReaction| match blow {
                        0 => matches!(reaction, HitReaction::FlinchLeft | HitReaction::FlinchRight),
                        1 => reaction == HitReaction::Stagger,
                        _ => reaction == HitReaction::Knockback,
                    };
                    // Whether the blow gives the wanted reaction, and whether it runs its length.
                    let lands = |seed: u64, start: u32| -> Option<bool> {
                        let mut state = base.clone();
                        seeded(&mut state, seed);
                        let mut probe =
                            ZoneSimulation::from_snapshot(state, Arc::clone(&content)).unwrap();
                        let mut sequence = 1;
                        for _ in 0..20 {
                            probe.advance_tick().unwrap();
                        }
                        let away = ZoneCommand::Swing {
                            facing: 32_768,
                            aim: Some(0),
                        };
                        probe.apply_command(1, sequence, away).unwrap();
                        sequence += 1;
                        for _ in 0..101 {
                            probe.advance_tick().unwrap();
                        }
                        let mut began = None;
                        for frame in 0..start + 200 {
                            for command in beast_script(act, frame, start, &probe, beast) {
                                probe.apply_command(1, sequence, command).unwrap();
                                sequence += 1;
                            }
                            probe.advance_tick().unwrap();
                            match (began, probe.reaction(beast)) {
                                (None, Some(state)) if state.elapsed == 0 => {
                                    if !wanted(state.reaction) {
                                        return None;
                                    }
                                    began = Some(state.reaction);
                                }
                                (None, _) if frame > start + 60 => return None,
                                (Some(reaction), Some(state)) if state.reaction != reaction => {
                                    return Some(false);
                                }
                                (Some(reaction), None) => {
                                    // Ended: on its own once it ran its length.
                                    return Some(
                                        frame >= start + u32::from(reaction.ticks(plan)) - 1,
                                    );
                                }
                                _ => {}
                            }
                        }
                        began.map(|_| false)
                    };
                    let mut fallback = None;
                    let mut chosen = None;
                    'search: for start in [0u32, 10, 20, 30, 40, 50] {
                        for seed in 1..300u64 {
                            match lands(seed, start) {
                                Some(true) => {
                                    chosen = Some((seed, start));
                                    break 'search;
                                }
                                Some(false) if fallback.is_none() => {
                                    fallback = Some((seed, start));
                                }
                                _ => {}
                            }
                        }
                    }
                    let whole = chosen.is_some();
                    let (seed, start) = chosen.or(fallback).expect("a seed and start");
                    println!("{name}: seed {seed}, start {start}, shown to its end {whole}");
                    seeded(&mut base, seed);
                    struck_at = start;
                    zone = ZoneSimulation::from_snapshot(base, Arc::clone(&content)).unwrap();
                }
                let mut target_sequence = 1;
                let start = Instant::now();
                let mut presentation =
                    Presentation::new(1, scenery.clone(), Arc::clone(&content), start).unwrap();
                presentation.set_reduced_motion(false);
                let at = |tick: u32| start + Duration::from_micros(u64::from(tick) * 16_667);
                let mut tick = 0u32;
                let mut sequence = 1;
                // Advances one tick with `commands`; the zone's contact and damage this tick.
                let mut step = |zone: &mut ZoneSimulation,
                                presentation: &mut Presentation,
                                tick: &mut u32,
                                commands: &[ZoneCommand]| {
                    for command in commands {
                        zone.apply_command(1, sequence, *command).unwrap();
                        sequence += 1;
                    }
                    let winding = zone
                        .hitbox_debug()
                        .strikes
                        .iter()
                        .any(|strike| strike.player == 1);
                    zone.advance_tick().unwrap();
                    *tick += 1;
                    let snapshot = zone.snapshot_for_player(1).unwrap();
                    let contact = winding
                        && !zone
                            .hitbox_debug()
                            .strikes
                            .iter()
                            .any(|strike| strike.player == 1);
                    let hit = snapshot
                        .events
                        .iter()
                        .any(|event| matches!(event, ZoneEvent::DamageDealt { .. }));
                    assert!(presentation.push(snapshot, at(*tick)).unwrap());
                    (contact, hit)
                };
                // Settle and draw the weapon with a first swing away from the target.
                for _ in 0..20 {
                    step(&mut zone, &mut presentation, &mut tick, &[]);
                }
                let away = ZoneCommand::Swing {
                    facing: 32_768,
                    aim: Some(0),
                };
                step(&mut zone, &mut presentation, &mut tick, &[away]);
                for _ in 0..100 {
                    step(&mut zone, &mut presentation, &mut tick, &[]);
                }
                let swing = ZoneCommand::Swing {
                    facing: 0,
                    aim: Some(0),
                };
                let run = ZoneCommand::Move {
                    forward: 1,
                    strafe: 0,
                    facing: 0,
                };
                let stop = ZoneCommand::Move {
                    forward: 0,
                    strafe: 0,
                    facing: 0,
                };
                let shot = ZoneCommand::UseAbility {
                    ability: mmorpg_core::ability::ids::AIMED_SHOT.get(),
                    target: Some(EntityRef::Player(2)),
                    facing: Some(0),
                };
                let chain_frames = 3 * u32::from(
                    mmorpg_core::FamilyMelee::of(mmorpg_core::WeaponFamily::TwoHanded).chain[2]
                        .interval_ticks,
                ) + 30;
                let (frames, chain_presses): (u32, &[u32]) = match act {
                    Chain => (chain_frames, &[0, 1, 2]),
                    Cleave => (420, &[]),
                    Directed(_) => (90, &[]),
                    Death | Beast => (chain_frames + 60, &[0, 1, 2]),
                    Monster(mmorpg_core::CreatureFamily::Redbrand) => (540, &[]),
                    Monster(_) => (300, &[]),
                    Raise => (480, &[]),
                    Rim => (240, &[]),
                    Running | Shot => (110, &[]),
                    Jump => (150, &[]),
                    Roll => (130, &[]),
                    Land => (170, &[]),
                    Recover => (120, &[]),
                    Over => (130, &[]),
                    Under => (175, &[]),
                    Flight | Kerb | Ledge => (160, &[]),
                    FlightWalk => (220, &[]),
                    Guard => (200, &[]),
                    Idle | Walk => (150, &[]),
                    Run => (130, &[]),
                    Cast => (160, &[]),
                    Light | Heavy => (110, &[]),
                    Knock => (130, &[]),
                    Struck(..) => (150, &[]),
                    Chase => (330, &[]),
                    Shift => (260, &[]),
                    Pack => (360, &[]),
                    Ball => (240, &[]),
                    Down => (160, &[]),
                    Staggered => (120, &[]),
                };
                let guard = |lane| ZoneCommand::Guard { lane };
                // A tall monster's case (#1704) frames its whole body: the cameras stand back
                // by its height over the player's.
                #[allow(clippy::cast_precision_loss)]
                let zoom = match act {
                    Monster(family) => (mmorpg_core::family_height(family) as f32 / 180.).max(1.),
                    _ => 1.,
                };
                let cameras = |feet: [f32; 3]| {
                    // The rim's cameras (#1723) frame its edge and the 10 m drop east of it.
                    if act == Rim {
                        let view = |eye: [f32; 3], target: [f32; 3]| CameraView {
                            field_of_view_degrees: 50.,
                            eye: [feet[0] + eye[0], feet[1] + eye[1], feet[2] + eye[2]],
                            target: [
                                feet[0] + target[0],
                                feet[1] + target[1],
                                feet[2] + target[2],
                            ],
                        };
                        return [
                            view([2., 3., 13.], [2., -4., 0.]),
                            view([14., 0., -4.], [1., -4., 0.]),
                            view([-5., 6., -9.], [2., -4., 0.]),
                        ];
                    }
                    let view = |eye: [f32; 3], target: [f32; 3]| CameraView {
                        field_of_view_degrees: 50.,
                        eye: [
                            feet[0] + eye[0] * zoom,
                            feet[1] + eye[1] * zoom,
                            feet[2] + eye[2] * zoom,
                        ],
                        target: [
                            feet[0] + target[0] * zoom,
                            feet[1] + target[1] * zoom,
                            feet[2] + target[2] * zoom,
                        ],
                    };
                    [
                        view([3.6, 1.45, 0.9], [0., 1.0, 0.8]),
                        view([2.2, 1.7, 3.6], [0., 1.0, 0.6]),
                        view([0.5, 2.4, -3.0], [0., 1.1, 1.4]),
                    ]
                };
                let frames_dir = directory.join(format!("{name}.frames"));
                let _ = std::fs::remove_dir_all(&frames_dir);
                std::fs::create_dir_all(&frames_dir).unwrap();
                let composite_size = [view_size[0] * 3, view_size[1]];
                let mut still = None;
                // A slash and the frames of it the blade has passed (#1603); the contact tests all.
                let mut slash: Option<(mmorpg_core::trace::PlacedTrace, usize)> = None;
                let mut resolved: Option<(mmorpg_core::trace::PlacedTrace, usize)> = None;
                let mut contact_left = 0u32;
                let mut hit_left = 0u32;
                let mut pressed = 0usize;
                let mut since_press = 0u32;
                // The cameras frame the striker, a runner where it strikes, 2 m before its target.
                let lift = presentation.rendered(feet)[1] - feet[1] as f32 / 100.;
                // A struck beast's camera axis (#1672), from the striker to the beast.
                let mut struck_axis: Option<[f32; 2]> = None;
                let mut camera_at = {
                    let z = if act == Running {
                        target_at[2] - 200
                    } else {
                        feet[2]
                    };
                    [
                        feet[0] as f32 / 100.,
                        feet[1] as f32 / 100. + lift,
                        z as f32 / 100.,
                    ]
                };
                for frame_index in 0..frames {
                    let mut commands = Vec::new();
                    let mut target_commands = Vec::new();
                    match act {
                        Chain | Death | Beast => {
                            // Each press once the previous strike has resolved; at the wolf
                            // wherever it stands.
                            let debug = zone.hitbox_debug();
                            let winding = debug.strikes.iter().any(|strike| strike.player == 1);
                            let me = debug
                                .bodies
                                .iter()
                                .find(|body| body.entity == EntityRef::Player(1));
                            let wolf = debug
                                .bodies
                                .iter()
                                .filter(|body| matches!(body.entity, EntityRef::Creature(_)))
                                .min_by_key(|body| {
                                    me.map_or(0, |me| {
                                        (i64::from(body.centre[0] - me.centre[0])).pow(2)
                                            + (i64::from(body.centre[2] - me.centre[2])).pow(2)
                                    })
                                });
                            let swing = match (act, me, wolf) {
                                (Beast, Some(me), Some(wolf)) => {
                                    let dx = (wolf.centre[0] - me.centre[0]) as f32;
                                    let dz = (wolf.centre[2] - me.centre[2]) as f32;
                                    let turn = dx.atan2(dz) / std::f32::consts::TAU;
                                    ZoneCommand::Swing {
                                        facing: (turn.rem_euclid(1.) * 65_536.) as u32 as u16,
                                        aim: None,
                                    }
                                }
                                _ => swing,
                            };
                            if pressed < chain_presses.len() && !winding && since_press > 8 {
                                commands.push(swing);
                                pressed += 1;
                                since_press = 0;
                            }
                            if frame_index == 0 {
                                commands.push(swing);
                                pressed = 1;
                                since_press = 0;
                            }
                        }
                        // The pack comes to the Warden, which strikes its chain at the nearest wolf
                        // in reach whenever no strike winds (#1802).
                        Cleave => {
                            if frame_index == 0 {
                                commands.push(stop);
                            }
                            let debug = zone.hitbox_debug();
                            let winding = debug.strikes.iter().any(|strike| strike.player == 1);
                            let me = debug
                                .bodies
                                .iter()
                                .find(|body| body.entity == EntityRef::Player(1));
                            let near = me.and_then(|me| {
                                debug
                                    .bodies
                                    .iter()
                                    .filter(|body| matches!(body.entity, EntityRef::Creature(_)))
                                    .map(|body| {
                                        let dx = body.centre[0] - me.centre[0];
                                        let dz = body.centre[2] - me.centre[2];
                                        (i64::from(dx).pow(2) + i64::from(dz).pow(2), dx, dz)
                                    })
                                    .min()
                            });
                            if let Some((distance, dx, dz)) = near
                                && distance <= 160 * 160
                                && !winding
                                && since_press > 8
                            {
                                let turn = (dx as f32).atan2(dz as f32) / std::f32::consts::TAU;
                                commands.push(ZoneCommand::Swing {
                                    facing: (turn.rem_euclid(1.) * 65_536.) as u32 as u16,
                                    aim: None,
                                });
                                since_press = 0;
                            }
                        }
                        // One directed Heroic Strike of the case's height, centre, at the target.
                        Directed(height) => {
                            if frame_index == 10 {
                                commands.push(ZoneCommand::DirectedStrike {
                                    ability: mmorpg_core::ability::ids::HEROIC_STRIKE.get(),
                                    facing: 0,
                                    aim: mmorpg_core::StrikeAim::new(
                                        mmorpg_core::StrikeSide::Centre,
                                        height,
                                    ),
                                });
                            }
                        }
                        Running => {
                            commands.push(if frame_index < 40 { run } else { stop });
                            if frame_index == 24 {
                                commands.push(swing);
                            }
                        }
                        Shot => {
                            if frame_index == 5 {
                                commands.push(shot);
                            }
                        }
                        // The monster (#1704) steps in and strikes the Warden, who stands.
                        Monster(family) => {
                            if frame_index == 0 {
                                commands.push(stop);
                            }
                            let state = zone.snapshot().unwrap();
                            let creature = state.creatures.iter().find(|creature| {
                                Some(EntityRef::Creature(creature.creature_id)) == beast
                            });
                            let sidestep = ZoneCommand::Move {
                                forward: 0,
                                strafe: 1,
                                facing: 0,
                            };
                            match (family, creature) {
                                // #1770: the Warden rolls aside as Ironback's charge takes off.
                                (mmorpg_core::CreatureFamily::Boar, Some(boar))
                                    if boar.attack.is_some_and(|attack| {
                                        attack.contact == mmorpg_core::BOAR_RUSH_TICKS + 2
                                    }) =>
                                {
                                    commands.push(sidestep);
                                    commands.push(ZoneCommand::Roll);
                                }
                                // #1770: the Warden watches the Brute's smash footprint fill to
                                // its middle, then steps out of its arc.
                                (mmorpg_core::CreatureFamily::Redbrand, Some(brute)) => {
                                    match brute.abilities.cast {
                                        Some(cast) if cast.elapsed == 60 => {
                                            commands.push(sidestep);
                                        }
                                        Some(cast) if cast.elapsed == 100 => commands.push(stop),
                                        _ => {}
                                    }
                                }
                                _ => {}
                            }
                        }
                        // The Necromancer raises her skeleton (#1704), then sends it at the
                        // rat.
                        Rim => {
                            if frame_index == 0 {
                                commands.push(ZoneCommand::UseAbility {
                                    ability: mmorpg_core::ability::ids::RAISE_SKELETON.get(),
                                    target: None,
                                    facing: Some(49_152),
                                });
                            }
                        }
                        Raise => match (frame_index, beast) {
                            (0, _) => commands.push(ZoneCommand::UseAbility {
                                ability: mmorpg_core::ability::ids::RAISE_SKELETON.get(),
                                target: None,
                                facing: Some(0),
                            }),
                            (120, Some(rat)) => commands.push(ZoneCommand::CommandMinions(
                                mmorpg_core::MinionOrder::Attack(rat),
                            )),
                            _ => {}
                        },
                        Jump => match frame_index {
                            0 => commands.push(stop),
                            4 | 70 => commands.push(ZoneCommand::Jump),
                            74 => commands.push(swing),
                            _ => {}
                        },
                        Land | Recover => match frame_index {
                            0 => commands.push(stop),
                            4 if act == Land => commands.push(ZoneCommand::Jump),
                            4 => commands.push(ZoneCommand::Roll),
                            _ => {}
                        },
                        Roll => match frame_index {
                            0 | 76 => commands.push(stop),
                            4 | 72 => commands.push(ZoneCommand::Roll),
                            70 => commands.push(run),
                            _ => {}
                        },
                        Over | Under => commands.extend(posture_script(act, frame_index)),
                        Idle => {
                            if frame_index == 0 {
                                commands.push(stop);
                            }
                        }
                        Walk | Run => {
                            // A walk is the run slowed by half, as Concussive Shot's snare does.
                            if act == Walk && frame_index == 0 {
                                let mut state = zone.snapshot().unwrap();
                                let snare = mmorpg_core::ability::ids::CONCUSSIVE_SHOT;
                                let player = state
                                    .players
                                    .iter_mut()
                                    .find(|player| player.player_id == 1)
                                    .unwrap();
                                player.combat.abilities.auras.push(mmorpg_core::Aura {
                                    ability: snare,
                                    caster: EntityRef::Player(2),
                                    remaining: mmorpg_core::ability::ability_by_id(snare)
                                        .and_then(|ability| ability.aura())
                                        .unwrap()
                                        .duration,
                                    amount: 50,
                                });
                                zone = ZoneSimulation::from_snapshot(state, Arc::clone(&content))
                                    .unwrap();
                            }
                            if frame_index == 2 {
                                commands.push(run);
                            }
                        }
                        Cast => {
                            if frame_index == 5 {
                                commands.push(ZoneCommand::UseAbility {
                                    ability: mmorpg_core::ability::ids::FIREBOLT.get(),
                                    target: Some(EntityRef::Player(2)),
                                    facing: Some(0),
                                });
                            }
                        }
                        Flight | FlightWalk | Kerb | Ledge => {
                            commands.extend(step_script(act, frame_index));
                        }
                        Light | Heavy | Knock | Down | Staggered => {
                            commands.extend(reaction_script(act, frame_index));
                            target_commands.extend(target_script(act, frame_index));
                        }
                        // The Druid shifts, runs at the Cleric 3 m ahead (sliding round it), backs
                        // off and shifts back (#1692 slice 6).
                        Shift => {
                            let wolf_form = ZoneCommand::UseAbility {
                                ability: mmorpg_core::ability::ids::WOLF_FORM.get(),
                                target: None,
                                facing: Some(0),
                            };
                            let back = ZoneCommand::Move {
                                forward: -1,
                                strafe: 0,
                                facing: 0,
                            };
                            match frame_index {
                                0 | 100 | 135 => commands.push(stop),
                                10 | 160 => commands.push(wolf_form),
                                40 => commands.push(run),
                                115 => commands.push(back),
                                _ => {}
                            }
                            if frame_index == 30 {
                                let trim = zone
                                    .hitbox_debug()
                                    .bodies
                                    .into_iter()
                                    .find(|body| body.entity == EntityRef::Player(1))
                                    .map(|body| body.trim);
                                assert_eq!(trim, Some([0, 90, 12]), "the Druid is the wolf");
                            }
                        }
                        // The pack and the spider come to the Warden, which stands.
                        Pack | Ball => {
                            if frame_index == 0 {
                                commands.push(stop);
                            }
                        }
                        // The Ranger pulls the wolf, then stands while it runs in.
                        Chase => {
                            if frame_index == 0
                                && let Some(beast) = beast
                            {
                                commands.push(ZoneCommand::UseAbility {
                                    ability: mmorpg_core::ability::ids::AIMED_SHOT.get(),
                                    target: Some(beast),
                                    facing: Some(0),
                                });
                            }
                        }
                        Struck(..) => {
                            if let Some(beast) = beast {
                                commands.extend(beast_script(
                                    act,
                                    frame_index,
                                    struck_at,
                                    &zone,
                                    beast,
                                ));
                            }
                        }
                        Guard => {
                            use mmorpg_core::StrikeHeight::{High, Low, Middle};
                            match frame_index {
                                0 => commands.push(stop),
                                2 => commands.push(guard(Some(High))),
                                62 => commands.push(guard(Some(Middle))),
                                122 => commands.push(guard(Some(Low))),
                                182 => commands.push(guard(None)),
                                _ => {}
                            }
                            // The target strikes into each lane.
                            if matches!(frame_index, 10 | 70 | 130) {
                                target_commands.push(ZoneCommand::Swing {
                                    facing: 32_768,
                                    aim: Some(0),
                                });
                            }
                        }
                    }
                    for command in target_commands {
                        zone.apply_command(2, target_sequence, command).unwrap();
                        target_sequence += 1;
                    }
                    since_press += 1;
                    if let Some(area) = zone
                        .hitbox_debug()
                        .strikes
                        .iter()
                        .find(|strike| strike.player == 1)
                    {
                        slash = Some((area.slash.clone(), area.slash.segments.len()));
                    }
                    let (contact, hit) = step(&mut zone, &mut presentation, &mut tick, &commands);
                    if contact {
                        resolved = slash.clone();
                        contact_left = 4;
                    }
                    if hit {
                        hit_left = 4;
                    }
                    let winding_now = zone
                        .hitbox_debug()
                        .strikes
                        .iter()
                        .find(|strike| strike.player == 1)
                        .map(|area| (area.slash.clone(), area.swept));
                    // The zone's hurt volumes this tick (#1604) of every body near the cameras,
                    // and a creature's blow ball while it winds up.
                    let debug = zone.hitbox_debug();
                    // A jump or roll carries the striker away: the cameras follow its body.
                    if matches!(
                        act,
                        Jump | Roll | Land | Recover | Over | Under | Walk | Run | Shift
                    ) && let Some(body) = debug
                        .bodies
                        .iter()
                        .find(|body| body.entity == EntityRef::Player(1))
                    {
                        camera_at = [
                            body.centre[0] as f32 / 100.,
                            (body.centre[1] - body.half[1]) as f32 / 100. + lift,
                            body.centre[2] as f32 / 100.,
                        ];
                    }
                    let drawn = presentation.units(at(tick));
                    // A step case's cameras follow the drawn body, smoothed over the risers
                    // (#1640), as the game camera does: the green capsule shows the zone's.
                    if matches!(act, Flight | FlightWalk | Kerb | Ledge)
                        && let Some(unit) = drawn.get(&EntityRef::Player(1))
                    {
                        let [x, y, z] = unit.pose.position;
                        camera_at = [
                            x,
                            y - mmorpg_core::PLAYER_HALF_EXTENTS_UNITS[1] as f32 / 100.,
                            z,
                        ];
                    }
                    // A reaction case (#1627) frames the target, wherever the blow throws it.
                    let framed = match act {
                        Struck(..) => beast,
                        _ => Some(EntityRef::Player(2)),
                    };
                    if matches!(act, Light | Heavy | Knock | Down | Staggered | Struck(..))
                        && let Some(body) =
                            debug.bodies.iter().find(|body| Some(body.entity) == framed)
                    {
                        camera_at = [
                            body.centre[0] as f32 / 100.,
                            (body.centre[1] - body.half[1]) as f32 / 100. + lift,
                            body.centre[2] as f32 / 100. - 0.6,
                        ];
                    }
                    // A chase's cameras (#1692) follow the running wolf.
                    if act == Chase
                        && let Some(body) =
                            debug.bodies.iter().find(|body| Some(body.entity) == beast)
                    {
                        camera_at = [
                            body.centre[0] as f32 / 100.,
                            (body.centre[1] - body.half[1]) as f32 / 100. + lift,
                            body.centre[2] as f32 / 100.,
                        ];
                    }
                    // A struck beast's cameras (#1672) stand round the beast off the line from the
                    // striker (fixed once it reacts), so the striker never hides it: at its
                    // flank, higher at its other flank and high over the first, as far off
                    // as its body is large.
                    let struck_views = match (act, beast) {
                        (Struck(..) | Monster(_) | Raise, Some(beast)) => {
                            let body = debug.bodies.iter().find(|body| body.entity == beast);
                            let me = debug
                                .bodies
                                .iter()
                                .find(|body| body.entity == EntityRef::Player(1));
                            body.zip(me).map(|(body, me)| {
                                let m = |value: i32| value as f32 / 100.;
                                let feet = [
                                    m(body.centre[0]),
                                    m(body.centre[1] - body.half[1]) + lift,
                                    m(body.centre[2]),
                                ];
                                let [dx, dz] = struck_axis.unwrap_or_else(|| {
                                    let dx = m(body.centre[0] - me.centre[0]);
                                    let dz = m(body.centre[2] - me.centre[2]);
                                    let length = dx.hypot(dz).max(0.01);
                                    [dx / length, dz / length]
                                });
                                // Fixed once the beast reacts, wherever the blow throws it.
                                if zone.reaction(beast).is_some() {
                                    struck_axis.get_or_insert([dx, dz]);
                                }
                                let [px, pz] = [dz, -dx];
                                // An upright monster (#1704) is framed by its height, aimed
                                // at its middle.
                                let (size, aim) = if matches!(act, Monster(_)) {
                                    let size = (m(body.half[1]) / 0.9).max(1.);
                                    (size, m(body.half[1]))
                                } else {
                                    let size = (m(body.half[1]) / 0.4).max(1.);
                                    (size, 0.4 * size)
                                };
                                let view = |along: f32, across: f32, up: f32| CameraView {
                                    field_of_view_degrees: 50.,
                                    eye: [
                                        feet[0] + (dx * along + px * across) * size,
                                        feet[1] + up * size,
                                        feet[2] + (dz * along + pz * across) * size,
                                    ],
                                    target: [feet[0], feet[1] + aim, feet[2]],
                                };
                                [
                                    view(0.2, 2.8, 0.9),
                                    view(-0.6, -2.6, 1.6),
                                    view(0.9, 1.9, 2.8),
                                ]
                            })
                        }
                        _ => None,
                    };
                    let near = |centre: [i32; 3]| {
                        let dx = centre[0] as f32 / 100. - camera_at[0];
                        let dz = centre[2] as f32 / 100. - camera_at[2];
                        dx.hypot(dz) < 5.
                    };
                    let mut composite =
                        vec![0u8; (composite_size[0] * composite_size[1] * 4) as usize];
                    let shown = if contact_left > 0 {
                        resolved.clone()
                    } else {
                        winding_now.clone()
                    };
                    for (index, camera) in struck_views
                        .unwrap_or_else(|| cameras(camera_at))
                        .into_iter()
                        .enumerate()
                    {
                        let frame = presentation.frame(&world, at(tick), camera);
                        let mut pixels = recorder.shoot(&frame, camera);
                        let mut canvas = Canvas {
                            pixels: &mut pixels,
                            size: view_size,
                        };
                        if let Some((trace, swept)) = &shown {
                            let metres = |p: [i32; 3]| {
                                [
                                    p[0] as f32 / 100.,
                                    p[1] as f32 / 100. + lift,
                                    p[2] as f32 / 100.,
                                ]
                            };
                            for (n, [grip, far]) in trace.segments.iter().enumerate() {
                                let red = n == mmorpg_core::trace::CONTACT_FRAME;
                                let (Some(a), Some(b)) = (
                                    project_to_viewport(camera, view_size, metres(*grip)),
                                    project_to_viewport(camera, view_size, metres(*far)),
                                ) else {
                                    continue;
                                };
                                let resolved = contact_left > 0;
                                let colour = match (red, resolved, n < *swept) {
                                    (true, _, _) => [255, 40, 40],
                                    (false, true, _) => [255, 140, 0],
                                    (false, false, true) => [255, 220, 0],
                                    // Still ahead of the blade (#1603).
                                    (false, false, false) => [110, 95, 34],
                                };
                                canvas.line(a, b, colour, i32::from(red));
                            }
                        }
                        let metres = |p: [i32; 3]| {
                            [
                                p[0] as f32 / 100.,
                                p[1] as f32 / 100. + lift,
                                p[2] as f32 / 100.,
                            ]
                        };
                        for body in debug.bodies.iter().filter(|body| near(body.centre)) {
                            let colour = if body.entity == EntityRef::Player(1) {
                                [0, 230, 255]
                            } else {
                                [255, 70, 220]
                            };
                            // The client draws a body where the projection 2 ticks back had it
                            // (#1058); its volumes ride there, so the view compares the pose.
                            let at = drawn.get(&body.entity).map(|unit| unit.pose.position);
                            let place = |p: [i32; 3]| match at {
                                Some(at) => std::array::from_fn(|axis| {
                                    at[axis] + (p[axis] - body.centre[axis]) as f32 / 100.
                                }),
                                None => metres(p),
                            };
                            for volume in &body.volumes {
                                canvas.capsule(
                                    camera,
                                    volume.ends.map(place),
                                    volume.radius as f32 / 100.,
                                    colour,
                                );
                            }
                            // The striker's collision capsule (#1605), trimmed by its posture, where
                            // the zone holds it now: green standing, yellow trimmed. A collision
                            // case (#1692 slice 6) draws every body's, others in blue, a wide body
                            // as the ball on its feet.
                            let striker = body.entity == EntityRef::Player(1);
                            if striker || matches!(act, Shift | Pack | Ball) {
                                let [x, y, z] = body.centre;
                                let radius = body.half[0].max(body.half[2]) - body.trim[2];
                                let bottom = y - body.half[1] + body.trim[0];
                                let top =
                                    (y + body.half[1] - body.trim[1]).max(bottom + 2 * radius);
                                let colour = if !striker {
                                    [70, 150, 255]
                                } else if body.trim == [0, 0, 0] {
                                    [60, 255, 90]
                                } else {
                                    [255, 230, 40]
                                };
                                canvas.capsule(
                                    camera,
                                    [[x, bottom + radius, z], [x, top - radius, z]].map(metres),
                                    radius as f32 / 100.,
                                    colour,
                                );
                            }
                        }
                        // A posture case's obstacle box (#1605), in orange.
                        for platform in &obstacles {
                            let (c, h) = (platform.low, platform.half_extents);
                            let corner = |i: usize| {
                                let sign = |bit: usize| if i & bit == 0 { -1 } else { 1 };
                                metres([
                                    c[0] + sign(1) * h[0],
                                    c[1] + sign(2) * h[1],
                                    c[2] + sign(4) * h[2],
                                ])
                            };
                            for (a, b) in [
                                (0, 1),
                                (2, 3),
                                (4, 5),
                                (6, 7),
                                (0, 2),
                                (1, 3),
                                (4, 6),
                                (5, 7),
                                (0, 4),
                                (1, 5),
                                (2, 6),
                                (3, 7),
                            ] {
                                if let (Some(a), Some(b)) = (
                                    project_to_viewport(camera, view_size, corner(a)),
                                    project_to_viewport(camera, view_size, corner(b)),
                                ) {
                                    canvas.line(a, b, [255, 140, 30], 1);
                                }
                            }
                        }
                        for bite in &debug.bites {
                            if let Some((centre, radius)) = bite.blow {
                                let biter = EntityRef::Creature(bite.creature);
                                let shift = drawn
                                    .get(&biter)
                                    .zip(debug.bodies.iter().find(|body| body.entity == biter))
                                    .map_or([0.; 3], |(unit, body)| {
                                        let zone = metres(body.centre);
                                        std::array::from_fn(|axis| {
                                            unit.pose.position[axis] - zone[axis]
                                        })
                                    });
                                let at = metres(centre);
                                let at = std::array::from_fn(|axis| at[axis] + shift[axis]);
                                canvas.capsule(
                                    camera,
                                    [at, at],
                                    radius as f32 / 100.,
                                    [255, 255, 255],
                                );
                            }
                        }
                        canvas.number(tick, [12, 12], 4, [255, 255, 255]);
                        if contact_left > 0 {
                            canvas.rect([12, 48, 36, 20], [230, 30, 30]);
                        }
                        if hit_left > 0 {
                            canvas.rect([54, 48, 36, 20], [30, 200, 60]);
                        }
                        // While the target's reaction holds its actions (#1627): a blue plate,
                        // with the ticks it has left.
                        if let Some(hold) = zone.hold(EntityRef::Player(2)) {
                            canvas.rect([96, 48, 36, 20], [40, 90, 230]);
                            canvas.number(u32::from(hold.ticks), [96, 74], 3, [120, 160, 255]);
                        }
                        for y in 0..view_size[1] {
                            let from = (y * view_size[0] * 4) as usize;
                            let to = ((y * composite_size[0] + index as u32 * view_size[0]) * 4)
                                as usize;
                            composite[to..to + (view_size[0] * 4) as usize]
                                .copy_from_slice(&pixels[from..from + (view_size[0] * 4) as usize]);
                        }
                    }
                    if (contact || (hit && matches!(act, Knock | Down))) && still.is_none() {
                        still = Some(composite.clone());
                    }
                    contact_left = contact_left.saturating_sub(1);
                    hit_left = hit_left.saturating_sub(1);
                    let path = frames_dir.join(format!("{frame_index:05}.png"));
                    image::save_buffer(
                        &path,
                        &composite,
                        composite_size[0],
                        composite_size[1],
                        image::ExtendedColorType::Rgba8,
                    )
                    .unwrap();
                }
                if let Some(still) = still {
                    image::save_buffer(
                        directory.join(format!("{name}.png")),
                        &still,
                        composite_size[0],
                        composite_size[1],
                        image::ExtendedColorType::Rgba8,
                    )
                    .unwrap();
                }
                let video = directory.join(format!("{name}.mp4"));
                let status = std::process::Command::new("ffmpeg")
                    .args(["-loglevel", "error", "-y", "-framerate", "60", "-i"])
                    .arg(frames_dir.join("%05d.png"))
                    .args(["-c:v", "libx264", "-pix_fmt", "yuv420p", "-crf", "20"])
                    .arg(&video)
                    .status()
                    .unwrap();
                assert!(status.success(), "ffmpeg failed for {name}");
                std::fs::remove_dir_all(&frames_dir).unwrap();
                println!("saved {}", video.display());
            }
        });
    }

    /// Projected looks evidence (#1371): four Arcanists (bare-headed in their outfit) in a row, a man
    /// and a woman each in the
    /// default look and in a chosen one (hair, colour, face and cosmetic morphs), as everyone
    /// sees them through the projection, as `looks-row.png` and a close-up of each in
    /// `MMORPG_APPEARANCE_SHOTS`.
    #[test]
    #[ignore = "requires a GPU; manual appearance evidence"]
    fn appearance_shots() {
        use mmorpg_core::{
            Appearance, ClassChoice, Face, HairColour, HairStyle, Physique, PhysiqueParam,
            PlayerClass, Sex,
        };
        let Some(directory) = std::env::var_os("MMORPG_APPEARANCE_SHOTS") else {
            return;
        };
        let directory = std::path::PathBuf::from(directory);
        std::fs::create_dir_all(&directory).unwrap();
        // `MMORPG_APPEARANCE_CLASS` (a class code) dresses them in another class: 0 the Warden,
        // sword in hand, shows her weapons at the man's world size.
        let class = std::env::var("MMORPG_APPEARANCE_CLASS")
            .ok()
            .and_then(|code| code.parse().ok())
            .and_then(PlayerClass::from_code)
            .unwrap_or(PlayerClass::Arcanist);
        let chosen = |hair, hair_colour, face, glutes| Appearance {
            physique: Physique::NEUTRAL
                .with(PhysiqueParam::GluteFullness, glutes)
                .unwrap()
                .with(PhysiqueParam::JawWidth, 8_500)
                .unwrap(),
            hair,
            hair_colour,
            face: Face::from_codes(face).unwrap(),
            ..Appearance::DEFAULT
        };
        let looks = [
            ("man-default", Sex::Male, Appearance::DEFAULT),
            (
                "man-chosen",
                Sex::Male,
                chosen(HairStyle::Long, HairColour::Blond, [1, 2, 1, 1], 5_000),
            ),
            ("woman-default", Sex::Female, Appearance::DEFAULT),
            (
                "woman-chosen",
                Sex::Female,
                chosen(HairStyle::Long, HairColour::Black, [2, 1, 0, 1], 9_000),
            ),
        ];
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async {
            let content = greyhaven_vale::content();
            let mut zone =
                ZoneSimulation::with_content(ZoneId::new(1), Arc::clone(&content)).unwrap();
            for (index, (_, sex, look)) in looks.iter().enumerate() {
                let player = u32::try_from(index).unwrap() + 1;
                let choice = ClassChoice { class, sex: *sex };
                zone.create_character(player, choice).unwrap();
                zone.customize_appearance(player, *look).unwrap();
            }
            // In a row along x, 1.3 m apart, all facing +z.
            let mut state = zone.snapshot().unwrap();
            let origin = state.players[0].position;
            for (index, player) in state.players.iter_mut().enumerate() {
                // 130 units: 1.3 m.
                let along = 130. * index as f32;
                player.position = [origin[0] + along, origin[1], origin[2]];
                player.facing = 0;
                // Weapons in hand.
                player.combat.weapon_drawn = true;
            }
            let zone = ZoneSimulation::from_snapshot(state, Arc::clone(&content)).unwrap();
            let projection = zone.snapshot_for_player(1).unwrap();
            let at = |id: u32| {
                let unit = projection
                    .entities
                    .iter()
                    .find(|unit| unit.id == id)
                    .expect("every player is projected");
                mmorpg_presentation::geometry::position_f32(unit.position)
            };
            let scenery = greyhaven_vale_scenery();
            let world = WorldScene::new(&scenery);
            let now = Instant::now();
            let mut presentation =
                Presentation::new(1, scenery.clone(), Arc::clone(&content), now).unwrap();
            presentation.set_reduced_motion(true);
            presentation.push(projection.clone(), now).unwrap();
            let (first, last) = (at(1), at(4));
            let centre = std::array::from_fn::<f32, 3, _>(|i| (first[i] + last[i]) / 2.);
            let mut shots = vec![(
                "looks-row".to_owned(),
                [1600, 900],
                CameraView {
                    field_of_view_degrees: 45.0,
                    eye: [centre[0], centre[1] + 1.2, centre[2] + 5.2],
                    target: [centre[0], centre[1] + 0.6, centre[2]],
                },
            )];
            // From their right front: the right hands and what they hold.
            shots.push((
                "looks-row-right".to_owned(),
                [1600, 900],
                CameraView {
                    field_of_view_degrees: 45.0,
                    eye: [first[0] - 2.6, centre[1] + 1.0, centre[2] + 3.2],
                    target: [centre[0], centre[1] + 0.3, centre[2]],
                },
            ));
            for (index, (name, _, _)) in looks.iter().enumerate() {
                let head = at(u32::try_from(index).unwrap() + 1);
                shots.push((
                    format!("{name}-face"),
                    [800, 800],
                    CameraView {
                        field_of_view_degrees: 30.0,
                        eye: [head[0], head[1] + 0.75, head[2] + 0.95],
                        target: [head[0], head[1] + 0.68, head[2]],
                    },
                ));
            }
            for (index, (name, size, view)) in shots.into_iter().enumerate() {
                let now = now + Duration::from_secs(2 * (index as u64 + 1));
                for step in 0..4 {
                    let _ = presentation.frame(
                        &world,
                        now - Duration::from_millis(250 * (4 - step)),
                        view,
                    );
                }
                let frame = presentation.frame(&world, now, view);
                let pixels = readback(&frame, &[], view, size, None).await.unwrap();
                let path = directory.join(format!("native-{}-{name}.png", class.name()));
                image::save_buffer(
                    &path,
                    &pixels,
                    size[0],
                    size[1],
                    image::ExtendedColorType::Rgba8,
                )
                .unwrap();
                println!("saved {}", path.display());
            }
        });
    }

    /// Hair evidence (#1373): four men and four women in a row, each in a fitted nondefault
    /// hairstyle, colour and facial hair (the hair kit's, the woman's own and the textured kit's in
    /// either fit), as everyone sees them through the projection: `hair-row.png`, and a front and
    /// a back close-up of each head, in `MMORPG_HAIR_SHOTS`. `MMORPG_APPEARANCE_CLASS` dresses them
    /// in another class: 0 the Warden, whose plate helm hides the hair and keeps the beard. Then
    /// one man and one woman walk a few metres (`walk-<body>.mp4`, side and back views, needs
    /// `ffmpeg`) so the hair and braids follow the animation.
    #[test]
    #[ignore = "requires a GPU and ffmpeg; manual hair evidence"]
    fn hair_shots() {
        use mmorpg_core::{
            Appearance, ClassChoice, FacialHair, HairColour, HairStyle, PlayerClass, Sex,
            ZoneCommand,
        };
        let Some(directory) = std::env::var_os("MMORPG_HAIR_SHOTS") else {
            return;
        };
        let directory = std::path::PathBuf::from(directory);
        std::fs::create_dir_all(&directory).unwrap();
        let class = std::env::var("MMORPG_APPEARANCE_CLASS")
            .ok()
            .and_then(|code| code.parse().ok())
            .and_then(PlayerClass::from_code)
            .unwrap_or(PlayerClass::Arcanist);
        let look = |hair, hair_colour, facial_hair, facial_hair_colour| Appearance {
            hair,
            hair_colour,
            facial_hair,
            facial_hair_colour,
            ..Appearance::DEFAULT
        };
        use FacialHair::{CleanShaven, FullBeard, Moustache, Stubble};
        use HairColour::{Black, Blond, Brown, Grey};
        use HairStyle::{
            Balding, BoxBraids, Buns, CurlyBun, LooseCurls, RoundedAfro, ShortCoils, Tied,
        };
        let looks = [
            ("man-tied", Sex::Male, look(Tied, Black, Stubble, None)),
            (
                "man-balding",
                Sex::Male,
                look(Balding, Grey, FullBeard, Some(Grey)),
            ),
            (
                "man-short-coils",
                Sex::Male,
                look(ShortCoils, Black, Moustache, None),
            ),
            (
                "man-afro",
                Sex::Male,
                look(RoundedAfro, Brown, CleanShaven, None),
            ),
            (
                "woman-buns",
                Sex::Female,
                look(Buns, Blond, CleanShaven, None),
            ),
            (
                "woman-box-braids",
                Sex::Female,
                look(BoxBraids, Black, CleanShaven, Some(Brown)),
            ),
            (
                "woman-loose-curls",
                Sex::Female,
                look(LooseCurls, Brown, CleanShaven, None),
            ),
            (
                "woman-curly-bun",
                Sex::Female,
                look(CurlyBun, Grey, CleanShaven, None),
            ),
        ];
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async {
            let content = greyhaven_vale::content();
            let scenery = greyhaven_vale_scenery();
            let world = WorldScene::new(&scenery);
            // A zone of `looks` in a row along x, 1.3 m apart, all facing +z.
            let zone_of = |looks: &[(&str, Sex, Appearance)]| {
                let mut zone =
                    ZoneSimulation::with_content(ZoneId::new(1), Arc::clone(&content)).unwrap();
                for (index, (_, sex, look)) in looks.iter().enumerate() {
                    let player = u32::try_from(index).unwrap() + 1;
                    zone.create_character(player, ClassChoice { class, sex: *sex })
                        .unwrap();
                    zone.customize_appearance(player, *look).unwrap();
                }
                let mut state = zone.snapshot().unwrap();
                let origin = state.players[0].position;
                for (index, player) in state.players.iter_mut().enumerate() {
                    player.position = [origin[0] + 130. * index as f32, origin[1], origin[2]];
                    player.facing = 0;
                }
                ZoneSimulation::from_snapshot(state, Arc::clone(&content)).unwrap()
            };
            let zone = zone_of(&looks);
            let projection = zone.snapshot_for_player(1).unwrap();
            let at = |projection: &mmorpg_core::ZoneSnapshot, id: u32| {
                let unit = projection
                    .entities
                    .iter()
                    .find(|unit| unit.id == id)
                    .expect("every player is projected");
                mmorpg_presentation::geometry::position_f32(unit.position)
            };
            let now = Instant::now();
            let mut presentation =
                Presentation::new(1, scenery.clone(), Arc::clone(&content), now).unwrap();
            presentation.set_reduced_motion(true);
            presentation.push(projection.clone(), now).unwrap();
            let (first, last) = (at(&projection, 1), at(&projection, 8));
            let centre = std::array::from_fn::<f32, 3, _>(|i| (first[i] + last[i]) / 2.);
            let mut shots = vec![(
                "hair-row".to_owned(),
                [1800, 800],
                CameraView {
                    field_of_view_degrees: 45.0,
                    eye: [centre[0], centre[1] + 1.0, centre[2] + 7.0],
                    target: [centre[0], centre[1] + 0.5, centre[2]],
                },
            )];
            for (index, (name, _, _)) in looks.iter().enumerate() {
                let head = at(&projection, u32::try_from(index).unwrap() + 1);
                for (side, z) in [("face", 1.), ("back", -1.)] {
                    shots.push((
                        format!("{name}-{side}"),
                        [700, 700],
                        CameraView {
                            field_of_view_degrees: 30.0,
                            eye: [head[0] + 0.35 * z, head[1] + 0.8, head[2] + 1.05 * z],
                            target: [head[0], head[1] + 0.62, head[2]],
                        },
                    ));
                }
            }
            for (index, (name, size, view)) in shots.into_iter().enumerate() {
                let now = now + Duration::from_secs(2 * (index as u64 + 1));
                for step in 0..4 {
                    let _ = presentation.frame(
                        &world,
                        now - Duration::from_millis(250 * (4 - step)),
                        view,
                    );
                }
                let frame = presentation.frame(&world, now, view);
                let pixels = readback(&frame, &[], view, size, None).await.unwrap();
                let path = directory.join(format!("native-{}-{name}.png", class.name()));
                image::save_buffer(
                    &path,
                    &pixels,
                    size[0],
                    size[1],
                    image::ExtendedColorType::Rgba8,
                )
                .unwrap();
                println!("saved {}", path.display());
            }
            // A man and a woman walk 2 s forward; side and back views follow them.
            let view_size = [480, 480];
            let mut recorder = Recorder::new(view_size).await;
            for walker in [looks[2], looks[5]] {
                let (name, sex, _) = walker;
                let body = if sex == Sex::Male { "man" } else { "woman" };
                let mut zone = zone_of(&[walker]);
                let start = Instant::now();
                let at_tick = |tick: u32| start + Duration::from_micros(u64::from(tick) * 16_667);
                let mut presentation =
                    Presentation::new(1, scenery.clone(), Arc::clone(&content), start).unwrap();
                presentation.set_reduced_motion(false);
                let frames_dir = directory.join(format!("walk-{body}.frames"));
                let _ = std::fs::remove_dir_all(&frames_dir);
                std::fs::create_dir_all(&frames_dir).unwrap();
                let composite = [view_size[0] * 2, view_size[1]];
                for tick in 0..150u32 {
                    let forward = i8::from((20..120).contains(&tick));
                    let walk = ZoneCommand::Move {
                        forward,
                        strafe: 0,
                        facing: 0,
                    };
                    zone.apply_command(1, tick + 1, walk).unwrap();
                    zone.advance_tick().unwrap();
                    let snapshot = zone.snapshot_for_player(1).unwrap();
                    let feet = at(&snapshot, 1);
                    presentation.push(snapshot, at_tick(tick + 1)).unwrap();
                    let mut pixels = vec![0u8; (composite[0] * composite[1] * 4) as usize];
                    let cameras = [
                        CameraView {
                            field_of_view_degrees: 40.,
                            eye: [feet[0] + 3.2, feet[1] + 1.2, feet[2] + 0.4],
                            target: [feet[0], feet[1] + 0.5, feet[2]],
                        },
                        CameraView {
                            field_of_view_degrees: 40.,
                            eye: [feet[0] + 1.0, feet[1] + 1.4, feet[2] - 2.8],
                            target: [feet[0], feet[1] + 0.6, feet[2]],
                        },
                    ];
                    for (index, camera) in cameras.into_iter().enumerate() {
                        let frame = presentation.frame(&world, at_tick(tick + 1), camera);
                        let view = recorder.shoot(&frame, camera);
                        for row in 0..view_size[1] {
                            let from = (row * view_size[0] * 4) as usize;
                            let to =
                                ((row * composite[0] + index as u32 * view_size[0]) * 4) as usize;
                            let width = (view_size[0] * 4) as usize;
                            pixels[to..to + width].copy_from_slice(&view[from..from + width]);
                        }
                    }
                    image::save_buffer(
                        frames_dir.join(format!("{tick:05}.png")),
                        &pixels,
                        composite[0],
                        composite[1],
                        image::ExtendedColorType::Rgba8,
                    )
                    .unwrap();
                }
                let video = directory.join(format!("native-walk-{body}-{name}.mp4"));
                let status = std::process::Command::new("ffmpeg")
                    .args(["-loglevel", "error", "-y", "-framerate", "60", "-i"])
                    .arg(frames_dir.join("%05d.png"))
                    .args(["-c:v", "libx264", "-pix_fmt", "yuv420p", "-crf", "20"])
                    .arg(&video)
                    .status()
                    .unwrap();
                assert!(status.success(), "ffmpeg failed for {body}");
                std::fs::remove_dir_all(&frames_dir).unwrap();
                println!("saved {}", video.display());
            }
        });
    }

    /// Face evidence (#1372): three men and three women with distinct saved faces (skin tone,
    /// iris, age, face controls and marks) beside a default man and woman, as everyone sees them
    /// through the projection: `face-row.png` at gameplay distance, and a front and a
    /// three-quarter close-up of each face, in `MMORPG_FACE_SHOTS`. `MMORPG_APPEARANCE_CLASS`
    /// dresses them in another class (default Arcanist, whose hood is down).
    #[test]
    #[ignore = "requires a GPU; manual face evidence"]
    fn face_shots() {
        use mmorpg_core::{
            Age, Appearance, ClassChoice, FaceControl, FaceDetail, FacialHair, HairColour,
            HairStyle, Iris, PlayerClass, Sex, value_byte,
        };
        let Some(directory) = std::env::var_os("MMORPG_FACE_SHOTS") else {
            return;
        };
        let directory = std::path::PathBuf::from(directory);
        std::fs::create_dir_all(&directory).unwrap();
        let class = std::env::var("MMORPG_APPEARANCE_CLASS")
            .ok()
            .and_then(|code| code.parse().ok())
            .and_then(PlayerClass::from_code)
            .unwrap_or(PlayerClass::Arcanist);
        let face = |tone: f32,
                    iris,
                    age,
                    controls: &[(FaceControl, f32)],
                    marks: [f32; 6],
                    hair,
                    facial_hair| {
            let mut detail = FaceDetail {
                iris,
                age,
                marks: marks.map(|mark| {
                    // In 0..=255 by the clamp.
                    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                    let byte = (mark.clamp(0., 1.) * 255.).round() as u8;
                    byte
                }),
                ..FaceDetail::DEFAULT
            };
            for (control, value) in controls {
                detail.controls[*control as usize] = value_byte(*value);
            }
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let skin_tone = (tone * 255.).round() as u8;
            Appearance {
                hair,
                hair_colour: HairColour::Black,
                facial_hair,
                skin_tone,
                detail,
                ..Appearance::DEFAULT
            }
        };
        use FaceControl::{
            BrowRidge, CheekFullness, Cheekbones, ChinProjection, EyeSize, FaceLength, FaceWidth,
            JawAngle, LowerLip, NoseBridge, NoseLength, NoseWidth, UpperLip,
        };
        let looks = [
            ("man-default", Sex::Male, Appearance::DEFAULT),
            (
                "man-stern-deep",
                Sex::Male,
                face(
                    0.95,
                    Iris::Amber,
                    Age::MiddleAged,
                    &[(JawAngle, 1.), (BrowRidge, 0.95), (ChinProjection, 0.85)],
                    [0., 0., 1., 0., 0., 0.],
                    HairStyle::Buzzed,
                    FacialHair::CleanShaven,
                ),
            ),
            (
                "man-old-fair",
                Sex::Male,
                face(
                    0.,
                    Iris::Blue,
                    Age::Old,
                    &[(FaceLength, 0.9), (NoseLength, 0.9), (CheekFullness, 0.1)],
                    [0.6, 1., 0., 0., 0., 0.],
                    HairStyle::Bald,
                    FacialHair::Stubble,
                ),
            ),
            (
                "man-round-olive",
                Sex::Male,
                face(
                    0.45,
                    Iris::Green,
                    Age::Young,
                    &[(FaceWidth, 1.), (CheekFullness, 1.), (NoseWidth, 0.9)],
                    [0., 0., 0., 0., 1., 0.],
                    HairStyle::ShortCoils,
                    FacialHair::CleanShaven,
                ),
            ),
            ("woman-default", Sex::Female, Appearance::DEFAULT),
            (
                "woman-freckled-fair",
                Sex::Female,
                face(
                    0.05,
                    Iris::Green,
                    Age::Young,
                    &[(EyeSize, 1.), (NoseLength, 0.1), (UpperLip, 0.9)],
                    [1., 0., 0., 0., 0., 0.],
                    HairStyle::Long,
                    FacialHair::CleanShaven,
                ),
            ),
            (
                "woman-regal-brown",
                Sex::Female,
                face(
                    0.8,
                    Iris::Hazel,
                    Age::MiddleAged,
                    &[(Cheekbones, 1.), (NoseBridge, 0.9), (LowerLip, 0.95)],
                    [0., 0., 0., 1., 0., 0.],
                    HairStyle::BoxBraids,
                    FacialHair::CleanShaven,
                ),
            ),
            (
                "woman-weathered-tan",
                Sex::Female,
                face(
                    0.6,
                    Iris::Grey,
                    Age::Weathered,
                    &[(FaceWidth, 0.15), (JawAngle, 0.9), (EyeSize, 0.2)],
                    [0., 0., 0., 0., 0., 1.],
                    HairStyle::CurlyBun,
                    FacialHair::CleanShaven,
                ),
            ),
        ];
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async {
            let content = greyhaven_vale::content();
            let scenery = greyhaven_vale_scenery();
            let world = WorldScene::new(&scenery);
            let mut zone =
                ZoneSimulation::with_content(ZoneId::new(1), Arc::clone(&content)).unwrap();
            for (index, (_, sex, look)) in looks.iter().enumerate() {
                let player = u32::try_from(index).unwrap() + 1;
                zone.create_character(player, ClassChoice { class, sex: *sex })
                    .unwrap();
                zone.customize_appearance(player, *look).unwrap();
            }
            let mut state = zone.snapshot().unwrap();
            let origin = state.players[0].position;
            for (index, player) in state.players.iter_mut().enumerate() {
                player.position = [origin[0] + 130. * index as f32, origin[1], origin[2]];
                player.facing = 0;
            }
            let zone = ZoneSimulation::from_snapshot(state, Arc::clone(&content)).unwrap();
            let projection = zone.snapshot_for_player(1).unwrap();
            let at = |id: u32| {
                let unit = projection
                    .entities
                    .iter()
                    .find(|unit| unit.id == id)
                    .expect("every player is projected");
                mmorpg_presentation::geometry::position_f32(unit.position)
            };
            let now = Instant::now();
            let mut presentation =
                Presentation::new(1, scenery.clone(), Arc::clone(&content), now).unwrap();
            presentation.set_reduced_motion(true);
            presentation.push(projection.clone(), now).unwrap();
            let (first, last) = (at(1), at(8));
            let centre = std::array::from_fn::<f32, 3, _>(|i| (first[i] + last[i]) / 2.);
            let mut shots = vec![(
                "face-row".to_owned(),
                [1800, 800],
                CameraView {
                    field_of_view_degrees: 45.0,
                    eye: [centre[0], centre[1] + 1.0, centre[2] + 7.0],
                    target: [centre[0], centre[1] + 0.5, centre[2]],
                },
            )];
            for (index, (name, _, _)) in looks.iter().enumerate() {
                let head = at(u32::try_from(index).unwrap() + 1);
                for (side, x, z) in [("front", 0., 0.75), ("three-quarter", 0.42, 0.62)] {
                    shots.push((
                        format!("{name}-{side}"),
                        [700, 700],
                        CameraView {
                            field_of_view_degrees: 24.0,
                            eye: [head[0] + x, head[1] + 0.7, head[2] + z],
                            target: [head[0], head[1] + 0.665, head[2] + 0.08],
                        },
                    ));
                }
            }
            for (index, (name, size, view)) in shots.into_iter().enumerate() {
                let now = now + Duration::from_secs(2 * (index as u64 + 1));
                for step in 0..4 {
                    let _ = presentation.frame(
                        &world,
                        now - Duration::from_millis(250 * (4 - step)),
                        view,
                    );
                }
                let frame = presentation.frame(&world, now, view);
                let pixels = readback(&frame, &[], view, size, None).await.unwrap();
                let path = directory.join(format!("native-{}-{name}.png", class.name()));
                image::save_buffer(
                    &path,
                    &pixels,
                    size[0],
                    size[1],
                    image::ExtendedColorType::Rgba8,
                )
                .unwrap();
                println!("saved {}", path.display());
            }
        });
    }

    /// The rare enemies natively (#1388): Ironback in its Southwood hollow and the Redbrand
    /// Deserter at his northern camp, each with a Warden a few metres off facing it, as they come
    /// through the projection, as `native-<rare>.png` and `native-<rare>-side.png` in
    /// `MMORPG_RARE_SHOTS`.
    #[test]
    #[ignore = "requires a GPU; manual rare enemy evidence"]
    fn rare_shots() {
        use mmorpg_core::{ClassChoice, EntityKind, PLAYER_HALF_EXTENTS_UNITS, PlayerClass, Sex};
        let Some(directory) = std::env::var_os("MMORPG_RARE_SHOTS") else {
            return;
        };
        let directory = std::path::PathBuf::from(directory);
        std::fs::create_dir_all(&directory).unwrap();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async {
            let content = greyhaven_vale::content();
            let scenery = greyhaven_vale_scenery();
            let world = WorldScene::new(&scenery);
            for (name, rare, offset) in [
                ("ironback", 3_300, [420, 380]),
                ("redbrand-deserter", 3_301, [380, 420]),
            ] {
                let mut zone =
                    ZoneSimulation::with_content(ZoneId::new(1), Arc::clone(&content)).unwrap();
                zone.create_character(
                    1,
                    ClassChoice {
                        class: PlayerClass::Warden,
                        sex: Sex::Female,
                    },
                )
                .unwrap();
                let mut state = zone.snapshot().unwrap();
                let creature = state
                    .creatures
                    .iter()
                    .find(|creature| creature.creature_id.get() == rare)
                    .unwrap();
                let [x, _, z] = mmorpg_core::physics::to_units(creature.position);
                let feet = [x + offset[0], z + offset[1]];
                let y = zone.stand_y(feet[0], feet[1], PLAYER_HALF_EXTENTS_UNITS);
                state.players[0].position = mmorpg_core::physics::from_units([feet[0], y, feet[1]]);
                state.players[0].facing =
                    mmorpg_core::trig::yaw_from_vector(-offset[0], -offset[1]).unwrap_or(0);
                state.players[0].combat.weapon_drawn = true;
                let zone = ZoneSimulation::from_snapshot(state, Arc::clone(&content)).unwrap();
                let projection = zone.snapshot_for_player(1).unwrap();
                let unit = projection
                    .entities
                    .iter()
                    .find(|unit| unit.kind == EntityKind::Creature && unit.id == rare)
                    .expect("the rare is in view");
                let at = mmorpg_presentation::geometry::position_f32(unit.position);
                let now = Instant::now();
                let mut presentation =
                    Presentation::new(1, scenery.clone(), Arc::clone(&content), now).unwrap();
                presentation.set_reduced_motion(true);
                presentation.push(projection.clone(), now).unwrap();
                let shots = [
                    (
                        format!("native-{name}"),
                        CameraView {
                            field_of_view_degrees: 45.0,
                            eye: [at[0] - 3.2, at[1] + 1.4, at[2] + 3.6],
                            target: [at[0] + 0.6, at[1] + 0.4, at[2] + 0.8],
                        },
                    ),
                    (
                        format!("native-{name}-side"),
                        CameraView {
                            field_of_view_degrees: 45.0,
                            eye: [at[0] + 3.8, at[1] + 1.3, at[2] - 0.6],
                            target: [at[0], at[1] + 0.4, at[2]],
                        },
                    ),
                ];
                for (index, (file, view)) in shots.into_iter().enumerate() {
                    let now = now + Duration::from_secs(2 * (index as u64 + 1));
                    for step in 0..4 {
                        let _ = presentation.frame(
                            &world,
                            now - Duration::from_millis(250 * (4 - step)),
                            view,
                        );
                    }
                    let frame = presentation.frame(&world, now, view);
                    let size = [1440, 900];
                    let pixels = readback(&frame, &[], view, size, None).await.unwrap();
                    let path = directory.join(format!("{file}.png"));
                    image::save_buffer(
                        &path,
                        &pixels,
                        size[0],
                        size[1],
                        image::ExtendedColorType::Rgba8,
                    )
                    .unwrap();
                    println!("saved {}", path.display());
                }
            }
        });
    }

    /// The `greyhaven-monsters` creatures at the shipped game camera (#1962): the Hill Ogre and a
    /// Mirefin Lurker before a Warden, and a Necromancer's raised skeleton, each as
    /// `<creature>/native.png` in `MMORPG_CREATURE_SHOTS`, 1440×900 at noon. Beside it lie the
    /// projections that led there and the camera, as the combat-mark recordings, so
    /// `scripts/review-shots.py --combat-recordings DIR --still` draws the same moment in both
    /// browser renderers.
    #[test]
    #[ignore = "requires a GPU; manual creature material evidence"]
    fn creature_shots() {
        use mmorpg_core::{
            CharacterId, CharacterRecord, ClassChoice, PLAYER_HALF_EXTENTS_UNITS, PlayerClass, Sex,
            ZoneCommand,
        };
        use mmorpg_greyhaven::greyhaven_vale::units::templates;
        let Some(directory) = std::env::var_os("MMORPG_CREATURE_SHOTS") else {
            return;
        };
        let directory = std::path::PathBuf::from(directory);
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async {
            let content = greyhaven_vale::content();
            let scenery = greyhaven_vale_scenery();
            let world = WorldScene::new(&scenery);
            let spawn = |template, id: Option<u32>| {
                content
                    .creature_spawns()
                    .iter()
                    .find(|spawn| {
                        spawn.template == template && id.is_none_or(|id| spawn.id.get() == id)
                    })
                    .expect("the creature spawns in the vale")
                    .position
            };
            let [ogre_x, ogre_z] = spawn(templates::HILL_OGRE, None);
            // Lurker 800 stands on Eastwater Fen's wet ground; most others swim.
            let [lurker_x, lurker_z] = spawn(templates::MIREFIN_LURKER, Some(800));
            let warden = PlayerClass::Warden;
            for (name, class, [x, z], facing, ticks) in [
                ("hill-ogre", warden, [ogre_x + 60, ogre_z - 420], 0, 20),
                (
                    "mirefin-lurker",
                    warden,
                    [lurker_x - 220, lurker_z - 130],
                    16_384,
                    20,
                ),
                // On Millbrook Farm's flat yard, once the skeleton has risen behind its master.
                ("skeleton", PlayerClass::Necromancer, [6_900, 4_400], 0, 200),
            ] {
                let case = directory.join(name);
                std::fs::create_dir_all(&case).unwrap();
                let mut zone =
                    ZoneSimulation::with_content(ZoneId::new(1), Arc::clone(&content)).unwrap();
                let mut record = CharacterRecord::fresh(
                    ZoneId::new(1),
                    Arc::clone(&content),
                    ClassChoice {
                        class,
                        sex: Sex::Male,
                    },
                    CharacterId::new(name.to_owned()).unwrap(),
                )
                .unwrap();
                record.level = 10;
                record
                    .quests
                    .taught
                    .insert(mmorpg_core::ability::ids::RAISE_SKELETON);
                record.location.position = [x, zone.stand_y(x, z, PLAYER_HALF_EXTENTS_UNITS), z];
                record.location.facing = facing;
                zone.admit_character(1, &record).unwrap();
                if class == PlayerClass::Necromancer {
                    zone.apply_command(
                        1,
                        1,
                        ZoneCommand::UseAbility {
                            ability: mmorpg_core::ability::ids::RAISE_SKELETON.get(),
                            target: None,
                            facing: Some(facing),
                        },
                    )
                    .unwrap();
                }
                let start = Instant::now();
                let mut presentation =
                    Presentation::new(1, scenery.clone(), Arc::clone(&content), start).unwrap();
                presentation.set_reduced_motion(true);
                let mut camera = OrbitCamera::default();
                camera.look_along(f32::from(facing) / 65_536. * std::f32::consts::TAU);
                let mut shot = None;
                for tick in 0..ticks {
                    zone.advance_tick().unwrap();
                    let projection = zone.snapshot_for_player(1).unwrap();
                    let packed = mmorpg_protocol::pack_snapshot(&projection).unwrap();
                    std::fs::write(case.join(format!("{tick:03}.bin")), packed.payload).unwrap();
                    let focus = mmorpg_presentation::geometry::position_f32(
                        projection.entities[0].position,
                    );
                    let view = camera.view_above_ground(focus, |x, z| world.surface_y(x, z));
                    let now = start + Duration::from_secs_f64(f64::from(tick) / 60.);
                    presentation.push(projection, now).unwrap();
                    shot = Some((presentation.frame(&world, now, view), view));
                }
                let (mut frame, view) = shot.unwrap();
                frame.lighting.set_hour(12.);
                std::fs::write(
                    case.join("camera.json"),
                    serde_json::json!({
                        "eye": view.eye,
                        "target": view.target,
                        "fov": view.field_of_view_degrees,
                    })
                    .to_string(),
                )
                .unwrap();
                let size = [1440, 900];
                let pixels = readback(&frame, &[], view, size, None).await.unwrap();
                let path = case.join("native.png");
                image::save_buffer(
                    &path,
                    &pixels,
                    size[0],
                    size[1],
                    image::ExtendedColorType::Rgba8,
                )
                .unwrap();
                println!("saved {}", path.display());
            }
        });
    }

    /// A Young Boar and a Brown Bear watched as they wander, then fought to their deaths by a
    /// Warden who runs from them once (#1979), at the shipped game camera at noon:
    /// `<beast>/<tick>.png` in `MMORPG_BEAST_SHOTS`, 960×600 every eighth tick of what they do.
    #[test]
    #[ignore = "requires a GPU; manual beast evidence"]
    fn beast_shots() {
        use mmorpg_core::{
            CharacterId, CharacterRecord, ClassChoice, EntityKind, PLAYER_HALF_EXTENTS_UNITS,
            PlayerClass, Sex, ZoneCommand,
        };
        use mmorpg_greyhaven::greyhaven_vale::units::templates;
        let Some(directory) = std::env::var_os("MMORPG_BEAST_SHOTS") else {
            return;
        };
        let directory = std::path::PathBuf::from(directory);
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async {
            let content = greyhaven_vale::content();
            let scenery = greyhaven_vale_scenery();
            let world = WorldScene::new(&scenery);
            for (name, template, level) in [
                ("young-boar", templates::YOUNG_BOAR, 3),
                ("brown-bear", templates::BROWN_BEAR, 8),
            ] {
                let case = directory.join(name);
                std::fs::create_dir_all(&case).unwrap();
                let spawn = content
                    .creature_spawns()
                    .iter()
                    .find(|spawn| spawn.template == template)
                    .expect("the beast spawns in the vale");
                let beast = spawn.id.get();
                let [x, z] = [spawn.position[0], spawn.position[1] - 900];
                let mut zone =
                    ZoneSimulation::with_content(ZoneId::new(1), Arc::clone(&content)).unwrap();
                let mut record = CharacterRecord::fresh(
                    ZoneId::new(1),
                    Arc::clone(&content),
                    ClassChoice {
                        class: PlayerClass::Warden,
                        sex: Sex::Male,
                    },
                    CharacterId::new(name.to_owned()).unwrap(),
                )
                .unwrap();
                record.level = level;
                record.location.position = [x, zone.stand_y(x, z, PLAYER_HALF_EXTENTS_UNITS), z];
                record.location.facing = 0;
                zone.admit_character(1, &record).unwrap();
                let start = Instant::now();
                let mut presentation =
                    Presentation::new(1, scenery.clone(), Arc::clone(&content), start).unwrap();
                presentation.set_reduced_motion(false);
                let mut camera = OrbitCamera::default();
                let mut sequence = 0;
                let mut fallen = 0;
                // The tick the fight starts, and the one the Warden stops running away.
                let fight = 900;
                let mut flight = None;
                let mut frames = Vec::new();
                for tick in 0..3_600_u32 {
                    let projection = zone.snapshot_for_player(1).unwrap();
                    let of = |kind, id| {
                        projection
                            .entities
                            .iter()
                            .find(|unit| unit.kind == kind && unit.id == id)
                    };
                    let warden = of(EntityKind::Player, 1).unwrap();
                    let Some(foe) = of(EntityKind::Creature, beast) else {
                        break;
                    };
                    let [dx, dz] = [0, 2].map(|axis| foe.position[axis] - warden.position[axis]);
                    let facing =
                        mmorpg_core::trig::yaw_from_vector(dx, dz).unwrap_or(warden.facing);
                    let mut send = |command| {
                        sequence += 1;
                        // A press the zone refuses (mid-reaction) is simply not made.
                        let _ = zone.apply_command(1, sequence, command);
                    };
                    if tick == fight {
                        send(ZoneCommand::SetWeaponDrawn(true));
                    }
                    if foe.health_percent < 80 && flight.is_none() {
                        flight = Some(tick + 150);
                    }
                    let fleeing = flight.is_some_and(|until| tick < until);
                    let [from, to] = [warden.position, foe.position]
                        .map(mmorpg_presentation::geometry::position_f32);
                    let near = (to[0] - from[0]).hypot(to[2] - from[2]) < 1.8;
                    if tick > fight && tick % 6 == 0 && !foe.flags.dead {
                        send(ZoneCommand::Move {
                            forward: i8::from(fleeing || !near),
                            strafe: 0,
                            facing: if fleeing {
                                facing.wrapping_add(32_768)
                            } else {
                                facing
                            },
                        });
                    }
                    if tick > fight && tick % 50 == 0 && near && !fleeing && !foe.flags.dead {
                        send(ZoneCommand::Swing { facing, aim: None });
                    }
                    // Standing still before the fight shows once.
                    let shown =
                        tick % 8 == 0 && (tick > fight || tick == 120 || foe.velocity != [0, 0, 0]);
                    if shown {
                        println!(
                            "{name} {tick}: health {} velocity {:?} reaction {:?} dead {}",
                            foe.health_percent, foe.velocity, foe.flags.reaction, foe.flags.dead
                        );
                    }
                    fallen += u32::from(foe.flags.dead);
                    // Beside the pair, so the beast is seen from its flank.
                    camera.look_along(
                        f32::from(facing) / 65_536. * std::f32::consts::TAU
                            + std::f32::consts::FRAC_PI_3,
                    );
                    let focus = mmorpg_presentation::geometry::position_f32(foe.position);
                    let view = camera.view_above_ground(focus, |x, z| world.surface_y(x, z));
                    let now = start + Duration::from_secs_f64(f64::from(tick) / 60.);
                    presentation.push(projection, now).unwrap();
                    let mut frame = presentation.frame(&world, now, view);
                    if shown {
                        frame.lighting.set_hour(12.);
                        frames.push((tick, frame, view));
                    }
                    if fallen > 120 {
                        break;
                    }
                    zone.advance_tick().unwrap();
                }
                let ticks: Vec<_> = frames.iter().map(|&(tick, ..)| tick).collect();
                let size = [960, 600];
                readback_each(
                    frames.into_iter().map(|(_, frame, view)| (frame, view)),
                    size,
                    false,
                    |index, pixels| {
                        image::save_buffer(
                            case.join(format!("{:04}.png", ticks[index])),
                            &pixels,
                            size[0],
                            size[1],
                            image::ExtendedColorType::Rgba8,
                        )
                        .unwrap();
                    },
                )
                .await
                .unwrap();
            }
        });
    }

    /// Replays the combat-mark acceptance recordings through the native world renderer.
    #[test]
    #[ignore = "requires a GPU and MMORPG_COMBAT_MARK_RECORDINGS"]
    fn combat_mark_shots() {
        let directory = std::path::PathBuf::from(
            std::env::var_os("MMORPG_COMBAT_MARK_RECORDINGS").expect("combat mark recordings"),
        );
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async {
            let content = greyhaven_vale::content();
            let scenery = greyhaven_vale_scenery();
            let world = WorldScene::new(&scenery);
            for case in std::fs::read_dir(directory).unwrap() {
                let case = case.unwrap().path();
                let mut files: Vec<_> = std::fs::read_dir(&case)
                    .unwrap()
                    .map(|file| file.unwrap().path())
                    .filter(|file| file.extension().is_some_and(|ext| ext == "bin"))
                    .collect();
                files.sort();
                let camera: std::collections::BTreeMap<String, [f32; 3]> =
                    serde_json::from_slice(&std::fs::read(case.join("camera.json")).unwrap())
                        .unwrap();
                let view = CameraView {
                    eye: camera["eye"],
                    target: camera["target"],
                    field_of_view_degrees: 45.0,
                };
                let base = Instant::now();
                let mut presentation =
                    Presentation::new(1, scenery.clone(), Arc::clone(&content), base).unwrap();
                let mut at = base;
                for (index, file) in files.into_iter().enumerate() {
                    let projection =
                        mmorpg_protocol::decode_complete_snapshot(&std::fs::read(file).unwrap())
                            .unwrap();
                    at = base + Duration::from_secs_f64(index as f64 / 60.);
                    presentation.push(projection, at).unwrap();
                    let _ = presentation.frame(&world, at, view);
                }
                let size = [960, 720];
                let impact = presentation.frame(&world, at, view);
                assert_eq!(
                    impact
                        .draws
                        .iter()
                        .any(|draw| draw.id.starts_with("fx-combat-mark-")),
                    !case.ends_with("miss"),
                    "{case:?}"
                );
                let expired = presentation.frame(&world, at + Duration::from_secs(4), view);
                assert!(
                    !expired
                        .draws
                        .iter()
                        .any(|draw| draw.id.starts_with("fx-combat-mark-")),
                    "{case:?}"
                );
                for (phase, frame) in [("contact", impact), ("expired", expired)] {
                    let pixels = readback(&frame, &[], view, size, None).await.unwrap();
                    image::save_buffer(
                        case.join(format!("native-{phase}.png")),
                        &pixels,
                        size[0],
                        size[1],
                        image::ExtendedColorType::Rgba8,
                    )
                    .unwrap();
                }
            }
        });
    }

    /// Reviewable ground evidence (#525): the woods, vale, lake and hub debug viewpoints and a
    /// walking-height view of the Outpost road at noon, and the climbing kit (#621), as PNGs in
    /// `MMORPG_GROUND_SHOTS`.
    #[test]
    #[ignore = "requires a GPU; manual ground evidence"]
    fn greyhaven_ground_shots() {
        use mmorpg_core::ZoneCommand;
        let Some(directory) = std::env::var_os("MMORPG_GROUND_SHOTS") else {
            return;
        };
        let directory = std::path::PathBuf::from(directory);
        std::fs::create_dir_all(&directory).unwrap();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async {
            let content = greyhaven_vale::content();
            let mut zone =
                ZoneSimulation::with_content(ZoneId::new(1), Arc::clone(&content)).unwrap();
            zone.add_player(1).unwrap();
            zone.apply_command(1, 1, ZoneCommand::ChooseClass { class: 1, sex: 0 })
                .unwrap();
            zone.advance_tick().unwrap();
            let projection = zone.snapshot_for_player(1).unwrap();
            let scenery = greyhaven_vale_scenery();
            let world = WorldScene::new(&scenery);
            let now = Instant::now();
            let mut presentation =
                Presentation::new(1, scenery.clone(), Arc::clone(&content), now).unwrap();
            presentation.push(projection, now).unwrap();
            let view = |eye: [f32; 3], target: [f32; 3]| CameraView {
                field_of_view_degrees: 50.0,
                eye,
                target,
            };
            // `DEBUG_VIEWPOINTS` in web/src/world/world-view.ts, and a walking-height view.
            let views = [
                ("woods", view([-41.0, 18.0, 16.0], [-69.0, 14.0, 0.0])),
                ("vale", view([0.0, 70.0, 95.0], [0.0, 0.0, -10.0])),
                ("lake", view([-56.0, 33.0, -39.0], [-87.0, 11.0, -53.0])),
                ("hub", view([5.0, 8.5, 31.0], [-14.0, 3.0, 4.0])),
                ("road", view([2.0, 2.2, 30.0], [-6.0, 0.5, 12.0])),
                // The wood and rock materials (#53): the market props and a limestone outcrop.
                ("market", view([15.6, 2.6, 27.1], [23.5, 0.6, 30.4])),
                ("rock", view([-2.2, 2.6, 78.2], [-6.5, 0.5, 82.0])),
                // The terrain tiles' levels and the distant ranges (#526).
                (
                    "overview",
                    view([-150.0, 160.0, 560.0], [260.0, 0.0, -300.0]),
                ),
                (
                    "mountains",
                    view([300.0, 60.0, -560.0], [420.0, 40.0, -900.0]),
                ),
                // The climbing kit (#621): the watchtower's ladder, the sheer crag's rope and
                // the ivy up the highland escarpment's climbing route.
                ("ladder", view([169.5, 7.8, -55.0], [167.0, 6.3, -58.0])),
                ("rope", view([-137.5, 31.0, -348.5], [-134.0, 29.5, -354.0])),
                ("ivy", view([118.0, 4.0, -205.0], [123.5, 6.0, -213.0])),
            ];
            let size = [1280, 800];
            for (index, (name, view)) in views.into_iter().enumerate() {
                let now = now + Duration::from_secs(2 * index as u64);
                for step in 0..4 {
                    let _ = presentation.frame(
                        &world,
                        now - Duration::from_millis(250 * (4 - step)),
                        view,
                    );
                }
                let mut frame = presentation.frame(&world, now, view);
                frame.lighting.hour = 12.0;
                let pixels = readback(&frame, &[], view, size, None).await.unwrap();
                image::save_buffer(
                    directory.join(format!("{name}.png")),
                    &pixels,
                    size[0],
                    size[1],
                    image::ExtendedColorType::Rgba8,
                )
                .unwrap();
            }
        });
    }

    pub(super) fn save_smoke_frame(name: &str, pixels: &[u8]) {
        save_frame(name, pixels, SMOKE_SIZE);
    }

    fn save_frame(name: &str, pixels: &[u8], [width, height]: [u32; 2]) {
        if let Some(directory) = std::env::var_os("MMORPG_SMOKE_FRAME_DIR") {
            let directory = std::path::PathBuf::from(directory);
            std::fs::create_dir_all(&directory).unwrap();
            let mut ppm = format!("P6\n{width} {height}\n255\n").into_bytes();
            for pixel in pixels.as_chunks::<4>().0 {
                ppm.extend_from_slice(&pixel[..3]);
            }
            std::fs::write(directory.join(name), ppm).unwrap();
        }
    }

    #[test]
    #[ignore = "requires a GPU; scripts/smoke-native.py runs this explicitly"]
    fn the_egui_interface_paints_over_the_native_world() {
        use crate::{
            interaction::NpcContext,
            ui::{GameUi, UiFrame, overlay::EguiPaint},
        };
        use mmorpg_client_model::hud::CombatHud;
        use mmorpg_core::{EntityRef, NpcId, ZoneCommand};
        let high_dpi = std::env::var("MMORPG_NATIVE_ABILITY_ART_DPI").as_deref() == Ok("2");
        let training_evidence = std::env::var_os("MMORPG_NATIVE_TRAINING_SNAPSHOT");
        let size = if training_evidence.is_some() {
            [1600, 1080]
        } else if high_dpi {
            [2560, 1440]
        } else {
            [1280, 720]
        };
        let scale = if high_dpi { 2.0 } else { 1.0 };
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async {
            let content = greyhaven_vale::content();
            let mut zone =
                ZoneSimulation::with_content(ZoneId::new(1), Arc::clone(&content)).unwrap();
            zone.add_player(1).unwrap();
            let warden_art =
                std::env::var("MMORPG_NATIVE_ABILITY_ART_EVIDENCE").as_deref() == Ok("1");
            zone.apply_command(
                1,
                1,
                ZoneCommand::ChooseClass {
                    class: if warden_art { 0 } else { 1 },
                    sex: 0,
                },
            )
            .unwrap();
            zone.apply_command(
                1,
                2,
                ZoneCommand::SelectTarget(Some(EntityRef::Npc(NpcId::new(3)))),
            )
            .unwrap();
            // Advance to a projection that carries the self sheets.
            let projection = loop {
                zone.advance_tick().unwrap();
                let projection = zone.snapshot_for_player(1).unwrap();
                if projection.inventory.is_some() {
                    break projection;
                }
            };
            let projection = if let Some(path) = &training_evidence {
                let snapshot =
                    mmorpg_protocol::decode_complete_snapshot(&std::fs::read(path).unwrap())
                        .unwrap();
                assert!(
                    snapshot
                        .viewer
                        .training
                        .as_ref()
                        .is_some_and(|view| view.hits == 3)
                );
                snapshot
            } else {
                projection
            };
            // The Characters screen on the selection stage, with two roster characters.
            let selection_evidence =
                std::env::var("MMORPG_NATIVE_SELECTION_EVIDENCE").as_deref() == Ok("1");
            // The appearance editor (#1374): `<group>:<female|male|new>` opens that group on Mira
            // (female), Aelric (male) or the creation draft, in a fixed random look.
            let creator_evidence = std::env::var("MMORPG_NATIVE_CREATOR_EVIDENCE")
                .ok()
                .and_then(|value| {
                    let (group, who) = value.split_once(':')?;
                    let group = mmorpg_client_model::creator::CreatorGroup::ALL
                        .into_iter()
                        .find(|candidate| candidate.id() == group)?;
                    let sex = if who == "male" {
                        mmorpg_core::Sex::Male
                    } else {
                        mmorpg_core::Sex::Female
                    };
                    let look = mmorpg_presentation::units::creator::random_look(
                        match sex {
                            mmorpg_core::Sex::Male => {
                                mmorpg_presentation::units::imported::Figure::Male
                            }
                            mmorpg_core::Sex::Female => {
                                mmorpg_presentation::units::imported::Figure::Female
                            }
                        },
                        crate::presentation::body_descriptor(sex),
                        if who == "male" { 11 } else { 4 },
                    );
                    // The man shows hair and a beard, whatever the seed drew.
                    let mut look = look;
                    if sex == mmorpg_core::Sex::Male {
                        look.hair = mmorpg_core::HairStyle::Swept;
                        look.facial_hair = mmorpg_core::FacialHair::ShortBeard;
                    }
                    Some((group, who.to_owned(), sex, look))
                });
            let selection_evidence = selection_evidence || creator_evidence.is_some();
            let now = Instant::now();
            let (scenery, world, mut presentation) = if selection_evidence {
                let scenery = crate::stage::scenery(&content);
                let world = crate::stage::world(&scenery);
                let presentation = crate::stage::presentation(
                    scenery.clone(),
                    Arc::clone(&content),
                    ZoneId::new(1),
                    now,
                )
                .unwrap();
                (scenery, world, presentation)
            } else {
                let scenery = greyhaven_vale_scenery();
                let world = WorldScene::new(&scenery);
                let mut presentation =
                    Presentation::new(1, scenery.clone(), Arc::clone(&content), now).unwrap();
                presentation.push(projection.clone(), now).unwrap();
                (scenery, world, presentation)
            };
            let mut camera = OrbitCamera::default();
            let view = if selection_evidence {
                crate::stage::framed_camera(
                    camera.view([0.0; 3]).field_of_view_degrees,
                    creator_evidence
                        .as_ref()
                        .map_or(0.0, |(group, ..)| group.framing().close_up()),
                )
            } else {
                presentation.camera_view(&mut camera, &world, now)
            };
            let frame = if selection_evidence {
                // The previewed Warden turned to face the camera, as the window does.
                let choice = match &creator_evidence {
                    Some((_, _, mmorpg_core::Sex::Female, look)) => {
                        presentation.set_preview_look(Some(look.view()));
                        mmorpg_core::ClassChoice {
                            class: mmorpg_core::PlayerClass::Ranger,
                            sex: mmorpg_core::Sex::Female,
                        }
                    }
                    Some((_, _, mmorpg_core::Sex::Male, look)) => {
                        presentation.set_preview_look(Some(look.view()));
                        mmorpg_core::ClassChoice {
                            class: mmorpg_core::PlayerClass::Warden,
                            sex: mmorpg_core::Sex::Male,
                        }
                    }
                    None => mmorpg_core::ClassChoice {
                        class: mmorpg_core::PlayerClass::Warden,
                        sex: mmorpg_core::Sex::Male,
                    },
                };
                presentation.set_default_appearance(choice.class);
                // Every group but Body shows the head bare: the face close-ups do, and the Hair
                // evidence picks No hat so the hair shows.
                if creator_evidence.as_ref().is_some_and(|(group, ..)| {
                    *group != mmorpg_client_model::creator::CreatorGroup::Body
                }) {
                    presentation.set_headwear(None).unwrap();
                }
                presentation.set_preview(Some((choice, crate::stage::FACING_CAMERA)));
                presentation.frame(&world, now, view)
            } else {
                let mut frame = world.frame(0.0, false, view.eye, None);
                frame
                    .draws
                    .extend(presentation.unit_draws(now, view).iter().cloned());
                frame
            };

            let mut ui = GameUi::new(&scenery);
            let settings_evidence =
                std::env::var("MMORPG_NATIVE_SETTINGS_EVIDENCE").as_deref() == Ok("1");
            // The game menu (`menu`) or Reset Character's confirmation in it (`confirm`, #1525).
            let reset_evidence = std::env::var("MMORPG_NATIVE_RESET_EVIDENCE").ok();
            if let Some(view) = reset_evidence.as_deref() {
                ui.game_menu_open = true;
                ui.reset_confirming = view == "confirm";
            }
            if settings_evidence {
                ui.settings.open = true;
                ui.settings
                    .bindings
                    .select_character(Some("settings-evidence"));
            }
            if selection_evidence {
                use crate::roster::{Headwear, Roster};
                let mut roster = Roster::default();
                roster
                    .create(
                        "Aelric Stormward",
                        mmorpg_core::PlayerClass::Warden,
                        mmorpg_core::Sex::Male,
                        Headwear::IroncrestHelm,
                        mmorpg_core::Appearance::DEFAULT,
                    )
                    .unwrap();
                roster
                    .create(
                        "Mira Ashvale",
                        mmorpg_core::PlayerClass::Ranger,
                        mmorpg_core::Sex::Female,
                        Headwear::RangerCap,
                        mmorpg_core::Appearance::DEFAULT,
                    )
                    .unwrap();
                ui.set_roster(Ok(roster));
                if let Some((group, who, _, look)) = &creator_evidence {
                    ui.show_creator_evidence(who, *group, *look);
                }
            }
            let names = |entity| presentation.unit_name(entity);
            // Cosmetic combat events float over the units they concern.
            let mut struck = projection.clone();
            if training_evidence.is_none() {
                struck.events.extend([
                    mmorpg_core::ZoneEvent::DamageDealt {
                        source: EntityRef::Player(1),
                        target: EntityRef::Npc(NpcId::new(3)),
                        amount: 27,
                        critical: true,
                    },
                    mmorpg_core::ZoneEvent::Healed {
                        source: EntityRef::Player(1),
                        target: EntityRef::Player(1),
                        ability: mmorpg_core::AbilityId::new(1),
                        amount: 12,
                    },
                ]);
            }
            ui.observe(&struck, &content, now);
            let world_map_evidence =
                std::env::var("MMORPG_NATIVE_WORLD_MAP_EVIDENCE").as_deref() == Ok("1");
            if world_map_evidence {
                ui.toggle(crate::controls::Panel::WorldMap);
            } else if training_evidence.is_none() && reset_evidence.is_none() {
                ui.bags_open = true;
                ui.character_open = true;
            }
            let mut npc = NpcContext::default();
            npc.observe(&projection);
            if !world_map_evidence && training_evidence.is_none() && reset_evidence.is_none() {
                npc.open(NpcId::new(3));
            }
            let hud = CombatHud::from_projection(&projection);
            let ui_frame = UiFrame {
                combat_overlay: Default::default(),
                snapshot: (!selection_evidence).then_some(&projection),
                content: &content,
                hud: Some(&hud),
                names: &names,
                forward: [view.target[0] - view.eye[0], view.target[2] - view.eye[2]],
                connection: None,
                choosing: selection_evidence,
                labels: presentation.labels(),
                project: &|point| {
                    project_to_viewport(view, size, point).map(|[x, y]| egui::pos2(x, y))
                },
                eye: view.eye,
                interact_prompt: None,
            };
            assert!(
                selection_evidence || presentation.labels().len() > 1,
                "the presented units carry nameplate anchors"
            );
            let context = egui::Context::default();
            crate::ui::theme::apply(&context);
            context.set_pixels_per_point(scale);
            let mut paint = EguiPaint::default();
            // Passes advance time so window layout and fade-in animations settle.
            // The opening splash at this many milliseconds, over the selection stage.
            let splash_ms = std::env::var("MMORPG_NATIVE_SPLASH_EVIDENCE_MS")
                .ok()
                .and_then(|ms| ms.parse::<u64>().ok());
            if splash_ms.is_some() {
                ui.play_splash();
            }
            for pass in 0..10 {
                let at = splash_ms.map_or(now, |ms| {
                    now + std::time::Duration::from_millis(
                        ms * u64::try_from(pass).unwrap_or(0) / 9,
                    )
                });
                let input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(size[0] as f32 / scale, size[1] as f32 / scale),
                    )),
                    time: Some(f64::from(pass) * 0.1),
                    // over the map's Carrowmark farmland, so its hover label shows
                    events: if world_map_evidence {
                        vec![egui::Event::PointerMoved(egui::pos2(380.0, 470.0))]
                    } else {
                        Vec::new()
                    },
                    ..Default::default()
                };
                let output = context.run_pass(input, |ctx| {
                    let intents = ui.show(ctx, &ui_frame, &mut npc, at);
                    assert!(intents.is_empty(), "showing alone sends nothing");
                });
                let _ = paint.prepare(&context, output);
            }
            let bare = readback(&frame, &[], view, size, None).await.unwrap();
            let shown = readback(&frame, &[], view, size, Some(&mut paint))
                .await
                .unwrap();
            save_frame(
                if training_evidence.is_some() {
                    "training.ppm"
                } else if warden_art && high_dpi {
                    "warden-2x.ppm"
                } else if warden_art {
                    "warden.ppm"
                } else if world_map_evidence {
                    "world-map.ppm"
                } else if let Some((group, who, ..)) = &creator_evidence {
                    &*Box::leak(format!("creator-{}-{who}.ppm", group.id()).into_boxed_str())
                } else if splash_ms.is_some() {
                    "splash.ppm"
                } else if selection_evidence {
                    "selection.ppm"
                } else if let Some(view) = reset_evidence.as_deref() {
                    if view == "confirm" {
                        "reset-confirm.ppm"
                    } else {
                        "reset-menu.ppm"
                    }
                } else if settings_evidence {
                    "settings.ppm"
                } else {
                    "interface.ppm"
                },
                &shown,
                size,
            );
            let changed = bare
                .as_chunks::<4>()
                .0
                .iter()
                .zip(shown.as_chunks::<4>().0)
                .filter(|(bare, shown)| bare != shown)
                .count();
            assert!(
                changed >= 50_000,
                "the interface must cover much of the frame: {changed} pixels"
            );
            println!("egui interface changed {changed} GPU pixels");
        });
    }

    /// Nameplate evidence (#1651): the viewer, a selected wounded wolf, an idle wolf, a quest NPC
    /// and four players at ordinary play distance, with the interface over the world, by day and
    /// by night, as `day.png` and `night.png` in `MMORPG_NAMEPLATE_SHOTS`.
    #[test]
    #[ignore = "requires a GPU; writes review evidence"]
    fn nameplate_evidence_shots() {
        use crate::{
            interaction::NpcContext,
            ui::{GameUi, UiFrame, overlay::EguiPaint},
        };
        use mmorpg_client_model::hud::CombatHud;
        use mmorpg_core::{EntityKind, EntityRef, NpcId, UNITS_PER_METRE, ZoneCommand};
        use mmorpg_greyhaven::greyhaven_vale::units::templates::TIMBER_WOLF;
        let Some(directory) = std::env::var_os("MMORPG_NAMEPLATE_SHOTS") else {
            return;
        };
        let directory = std::path::PathBuf::from(directory);
        std::fs::create_dir_all(&directory).unwrap();
        let size = [1280, 720];
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async {
            let content = greyhaven_vale::content();
            let mut zone =
                ZoneSimulation::with_content(ZoneId::new(1), Arc::clone(&content)).unwrap();
            for player in 1..=5 {
                zone.add_player(player).unwrap();
                zone.apply_command(
                    player,
                    1,
                    ZoneCommand::ChooseClass {
                        class: u8::try_from(player % 4).unwrap(),
                        sex: u8::try_from(player % 2).unwrap(),
                    },
                )
                .unwrap();
            }
            let mut projection = loop {
                zone.advance_tick().unwrap();
                let projection = zone.snapshot_for_player(1).unwrap();
                if projection.inventory.is_some() {
                    break projection;
                }
            };
            let scenery = greyhaven_vale_scenery();
            let world = WorldScene::new(&scenery);
            let now = Instant::now();
            let mut presentation =
                Presentation::new(1, scenery.clone(), Arc::clone(&content), now).unwrap();
            presentation.push(projection.clone(), now).unwrap();
            let mut camera = OrbitCamera::default();
            let view = presentation.camera_view(&mut camera, &world, now);
            // Stand the scene in front of the camera, on the ground.
            let viewer = projection
                .entities
                .iter()
                .find(|unit| unit.entity() == EntityRef::Player(1))
                .unwrap()
                .clone();
            let [vx, _, vz] = viewer.position.map(|p| p as f32 / UNITS_PER_METRE as f32);
            let (fx, fz) = {
                let (x, z) = (view.target[0] - view.eye[0], view.target[2] - view.eye[2]);
                let length = x.hypot(z).max(1e-3);
                (x / length, z / length)
            };
            let at = |ahead: f32, right: f32| {
                let x = vx + fx * ahead - fz * right;
                let z = vz + fz * ahead + fx * right;
                let y = world.surface_y(x, z);
                [x, y, z].map(|m| (m * UNITS_PER_METRE as f32).round() as i32)
            };
            let wolf = |id: u32, position, health_percent, level| {
                let mut wolf = viewer.clone();
                wolf.kind = EntityKind::Creature;
                wolf.id = id;
                wolf.appearance = TIMBER_WOLF.get();
                wolf.position = position;
                wolf.level = level;
                wolf.health_percent = health_percent;
                wolf.flags = mmorpg_core::EntityFlags {
                    hostile: true,
                    attackable: true,
                    in_combat: health_percent < 100,
                    ..Default::default()
                };
                wolf
            };
            let selected = wolf(9001, at(6.0, 1.8), 62, 4);
            let idle = wolf(9002, at(13.0, -4.5), 100, 3);
            projection.viewer.target = Some(selected.entity());
            // A quest giver with a marker over its head (#1648).
            let quest_npc = projection
                .quests
                .as_ref()
                .and_then(|sheet| sheet.markers.first())
                .map_or(NpcId::new(3), |marker| marker.npc);
            projection.entities.retain(|unit| match unit.entity() {
                EntityRef::Player(_) => true,
                EntityRef::Npc(npc) => npc == quest_npc,
                _ => false,
            });
            for (index, unit) in projection.entities.iter_mut().enumerate() {
                match unit.entity() {
                    EntityRef::Player(1) => {}
                    EntityRef::Player(player) => {
                        unit.position = at(9.5 + index as f32 * 0.4, 1.0 + player as f32 * 1.1);
                        if player == 3 {
                            unit.health_percent = 71;
                        }
                    }
                    EntityRef::Npc(_) => unit.position = at(8.0, -2.6),
                    _ => {}
                }
            }
            assert!(
                projection
                    .entities
                    .iter()
                    .any(|unit| unit.entity() == EntityRef::Npc(quest_npc)),
                "the quest NPC is in sight"
            );
            projection.entities.extend([selected, idle]);
            // Several ticks, so interpolation settles every unit where it now stands.
            for step in 1..=12 {
                projection.tick += 1;
                presentation
                    .push(projection.clone(), now + Duration::from_millis(50 * step))
                    .unwrap();
            }
            let later = now + Duration::from_millis(50 * 12 + 300);
            for (name, hour) in [("day", 15.0), ("night", 22.5)] {
                let view = presentation.camera_view(&mut camera, &world, later);
                let mut frame = world.frame(0.0, false, view.eye, None);
                frame
                    .draws
                    .extend(presentation.unit_draws(later, view).iter().cloned());
                frame.lighting.set_hour(hour);
                let mut ui = GameUi::new(&scenery);
                ui.observe(&projection, &content, later);
                let mut npc = NpcContext::default();
                npc.observe(&projection);
                let hud = CombatHud::from_projection(&projection);
                let names = |entity| presentation.unit_name(entity);
                let ui_frame = UiFrame {
                    combat_overlay: Default::default(),
                    snapshot: Some(&projection),
                    content: &content,
                    hud: Some(&hud),
                    names: &names,
                    forward: [fx, fz],
                    connection: None,
                    choosing: false,
                    labels: presentation.labels(),
                    project: &|point| {
                        project_to_viewport(view, size, point).map(|[x, y]| egui::pos2(x, y))
                    },
                    eye: view.eye,
                    interact_prompt: None,
                };
                let context = egui::Context::default();
                crate::ui::theme::apply(&context);
                let mut paint = EguiPaint::default();
                for pass in 0..10 {
                    let input = egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(size[0] as f32, size[1] as f32),
                        )),
                        time: Some(f64::from(pass) * 0.1),
                        ..Default::default()
                    };
                    let output = context.run_pass(input, |ctx| {
                        let _ = ui.show(ctx, &ui_frame, &mut npc, later);
                    });
                    let _ = paint.prepare(&context, output);
                }
                let pixels = readback(&frame, &[], view, size, Some(&mut paint))
                    .await
                    .unwrap();
                image::save_buffer(
                    directory.join(format!("{name}.png")),
                    &pixels,
                    size[0],
                    size[1],
                    image::ExtendedColorType::Rgba8,
                )
                .unwrap();
                println!("saved {name}.png");
            }
        });
    }

    #[test]
    #[ignore = "requires a GPU; scripts/smoke-native.py runs this explicitly"]
    fn the_projected_combat_hud_changes_gpu_pixels() {
        use mmorpg_client_model::hud::{CombatHud, class_kit};
        use mmorpg_core::{PlayerClass, ZoneCommand};
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async {
            let content = greyhaven_vale::content();
            let mut zone =
                ZoneSimulation::with_content(ZoneId::new(1), Arc::clone(&content)).unwrap();
            zone.add_player(1).unwrap();
            zone.apply_command(1, 1, ZoneCommand::ChooseClass { class: 2, sex: 0 })
                .unwrap();
            zone.advance_tick().unwrap();
            let projection = zone.snapshot_for_player(1).unwrap();
            let hud = CombatHud::from_projection(&projection);
            assert_eq!(
                hud.slots
                    .iter()
                    .map(|slot| slot.ability)
                    .collect::<Vec<_>>(),
                // The kit's own list, which `class_kits_hold_the_catalog_order` pins (#1161).
                class_kit(PlayerClass::Arcanist),
                "the complete Arcanist kit fills the bar"
            );
            let mut drained = hud.clone();
            if let Some(resource) = &mut drained.resource {
                resource.value /= 2;
            }
            let scenery = greyhaven_vale_scenery();
            let world = WorldScene::new(&scenery);
            let view = CameraView {
                field_of_view_degrees: 50.0,
                eye: [5.0, 8.5, 31.0],
                target: [-14.0, 3.0, 4.0],
            };
            let mut frames = Vec::new();
            for rects in [
                Vec::new(),
                crate::hud::rects(&hud),
                crate::hud::rects(&drained),
            ] {
                frames.push(offscreen_pixels(&world, &[], &rects, view).await.unwrap());
            }
            save_smoke_frame("combat-hud.ppm", &frames[1]);
            let changed = |left: &[u8], right: &[u8]| {
                left.as_chunks::<4>()
                    .0
                    .iter()
                    .zip(right.as_chunks::<4>().0)
                    .filter(|(left, right)| left != right)
                    .count()
            };
            let shown = changed(&frames[0], &frames[1]);
            let drained = changed(&frames[1], &frames[2]);
            assert!(
                shown >= 1_000,
                "the HUD must cover the frame: {shown} pixels"
            );
            assert!(
                drained >= 100,
                "a projected resource change must move the bar: {drained} pixels"
            );
            println!("combat HUD changed {shown} GPU pixels, half the mana {drained}");
        });
    }
}

#[cfg(test)]
#[path = "../tests/support/world_gpu_acceptance.rs"]
mod world_gpu_acceptance;

#[cfg(test)]
#[path = "../tests/support/skinned_allocation_observation.rs"]
mod skinned_allocation_observation;

#[cfg(test)]
#[path = "../tests/support/structure_visuals.rs"]
mod structure_visuals;
