//! Greyhaven's frame-time views through render-engine in a browser (WebGPU, #1291): the zone,
//! scenery, presentation and renderer `outpost_frame_time` runs natively, compiled to
//! `wasm32-unknown-unknown` and timed on the page's clock. Evidence for Atlas 6.3.5, not a
//! client: no input, interface, audio or network. `mmorpg-webgpu-spike` exports it to a page.
//!
//! A browser gives no blocking wait for the GPU, so a view's frames are submitted back to back
//! and awaited in batches. Per frame the main thread's time is split into building the frame
//! (`Presentation::frame`) and rendering it (render-engine's particle step, `prepare`, `encode`
//! and `submit`); the wall time per frame, waits included, is the whole pipeline's.

use super::{CROWD_VIEW, FRAME_TIME_VIEWS, SceneRenderer};
use crate::{
    ClientError,
    camera::{CameraView, OrbitCamera},
    presentation::Presentation,
    world::WorldScene,
};
use mmorpg_core::{ZoneCommand, ZoneId, ZoneSimulation};
use mmorpg_greyhaven::greyhaven_vale;
use mmorpg_scenery::greyhaven_vale_scenery;
use std::{
    future::Future,
    pin::Pin,
    sync::{Arc, Mutex},
    task::{Context, Poll, Waker},
    time::Duration,
};
use web_time::Instant;

/// The colour target of the native profile.
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
/// Frames of a view left out of its statistics: uploads and pipeline creation.
const WARM: usize = 40;
/// Frames submitted between waits for the GPU.
const BATCH: usize = 16;

/// A flag a GPU callback sets, as a future.
#[derive(Clone, Default)]
struct Signal(Arc<Mutex<(bool, Option<Waker>)>>);

impl Signal {
    fn set(&self) {
        let mut state = self.0.lock().expect("signal");
        state.0 = true;
        if let Some(waker) = state.1.take() {
            waker.wake();
        }
    }
}

impl Future for Signal {
    type Output = ();

    fn poll(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<()> {
        let mut state = self.0.lock().expect("signal");
        if state.0 {
            Poll::Ready(())
        } else {
            state.1 = Some(context.waker().clone());
            Poll::Pending
        }
    }
}

/// What timing one view measured, in milliseconds.
#[derive(Clone, Debug)]
pub struct ViewTiming {
    pub view: String,
    pub frames: usize,
    /// The first frame's main-thread time: the view's uploads and pipelines.
    pub first_ms: f64,
    /// Medians and 95th percentiles over the frames after the first [`WARM`].
    pub build_ms: [f64; 2],
    pub render_ms: [f64; 2],
    /// Medians of the stages of rendering: collecting the frame's instances (with the particle
    /// emitters' bookkeeping), render-engine's `prepare`, its `encode`, and finishing and
    /// submitting the commands.
    pub stages_ms: [f64; 4],
    /// Wall time per frame over those frames, the waits for the GPU included.
    pub wall_ms: f64,
    /// What render-engine's last `prepare` did.
    pub instances: u32,
    pub draws: u32,
    pub shadow_draws: u32,
    pub triangles: u64,
    pub shadow_triangles: u64,
}

/// Greyhaven with one player (and, for the `crowd` view, as many as a projection shows), its
/// renderer and an offscreen target.
pub struct GreyhavenProfile {
    renderer: SceneRenderer,
    adapter: wgpu::AdapterInfo,
    world: WorldScene,
    presentation: Presentation,
    crowded: Presentation,
    start: Instant,
    target: wgpu::Texture,
    size: [u32; 2],
    views: Vec<(&'static str, CameraView, bool)>,
    /// Frames presented so far: the simulated clock advances 16 ms a frame, as natively.
    frame: u64,
}

impl GreyhavenProfile {
    pub async fn new(size: [u32; 2]) -> Result<Self, ClientError> {
        let content = greyhaven_vale::content();
        let player = |zone: &mut ZoneSimulation, id: u32, class: u8, sex: u8| {
            zone.add_player(id)?;
            zone.apply_command(id, 1, ZoneCommand::ChooseClass { class, sex })
        };
        let mut zone = ZoneSimulation::with_content(ZoneId::new(1), Arc::clone(&content))?;
        player(&mut zone, 1, 1, 0)?;
        zone.advance_tick()?;
        let mut crowd = ZoneSimulation::with_content(ZoneId::new(1), Arc::clone(&content))?;
        for id in 1..=mmorpg_core::MAX_VISIBLE_ENTITIES as u32 {
            player(&mut crowd, id, (id % 7) as u8, (id / 7 % 2) as u8)?;
        }
        crowd.advance_tick()?;
        let scenery = greyhaven_vale_scenery();
        let world = WorldScene::new(&scenery);
        let start = Instant::now();
        let mut presentation = Presentation::new(1, scenery.clone(), Arc::clone(&content), start)?;
        presentation.push(zone.snapshot_for_player(1)?, start)?;
        let mut crowded = Presentation::new(1, scenery, content, start)?;
        crowded.push(crowd.snapshot_for_player(1)?, start)?;
        let starter = presentation.camera_view(&mut OrbitCamera::default(), &world, start);

        let instance = wgpu::Instance::default();
        let adapter = instance.request_adapter(&Default::default()).await?;
        let renderer = SceneRenderer::new(&adapter, FORMAT, size[0], size[1]).await?;
        let target = renderer.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("browser profile"),
            size: wgpu::Extent3d {
                width: size[0],
                height: size[1],
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        Ok(Self {
            renderer,
            adapter: adapter.get_info(),
            world,
            presentation,
            crowded,
            start,
            target,
            size,
            views: FRAME_TIME_VIEWS
                .map(|(name, view)| (name, view, false))
                .into_iter()
                .chain([("starter", starter, false), ("crowd", CROWD_VIEW, true)])
                .collect(),
            frame: 0,
        })
    }

    /// The adapter's name and driver, as the browser reports them.
    pub fn adapter(&self) -> String {
        format!("{} {}", self.adapter.name, self.adapter.driver)
            .trim()
            .to_owned()
    }

    pub fn views(&self) -> Vec<&'static str> {
        self.views.iter().map(|(name, ..)| *name).collect()
    }

    fn view(&self, name: &str) -> Result<(CameraView, bool), ClientError> {
        self.views
            .iter()
            .find(|(view, ..)| *view == name)
            .map(|(_, view, crowd)| (*view, *crowd))
            .ok_or_else(|| format!("no view named {name}").into())
    }

    /// Builds and renders one frame of `view`; returns the main thread's milliseconds for
    /// building it and for rendering it.
    fn draw(&mut self, view: CameraView, crowd: bool) -> Result<[f64; 2], ClientError> {
        let now = self.start + Duration::from_millis(16 * self.frame);
        self.frame += 1;
        let presentation = if crowd {
            &mut self.crowded
        } else {
            &mut self.presentation
        };
        let begin = Instant::now();
        let frame = presentation.frame(&self.world, now, view);
        let built = Instant::now();
        let target = self.target.create_view(&Default::default());
        self.renderer.render(&target, &frame, &[], view, None)?;
        let rendered = Instant::now();
        let ms = |span: Duration| span.as_secs_f64() * 1e3;
        Ok([ms(built - begin), ms(rendered - built)])
    }

    /// Resolves when the GPU has finished everything submitted so far.
    async fn finished(&self) {
        let done = Signal::default();
        let set = done.clone();
        self.renderer
            .queue
            .on_submitted_work_done(move || set.set());
        done.await;
    }

    /// Times `frames` frames of the view `name` after its warm-up frames.
    pub async fn time(&mut self, name: &str, frames: usize) -> Result<ViewTiming, ClientError> {
        let (view, crowd) = self.view(name)?;
        let first = self.draw(view, crowd)?;
        self.finished().await;
        for index in 1..WARM {
            self.draw(view, crowd)?;
            if index % BATCH == 0 {
                self.finished().await;
            }
        }
        self.finished().await;
        let (mut builds, mut renders) = (Vec::new(), Vec::new());
        let mut stages: [Vec<f64>; 4] = Default::default();
        let timed = Instant::now();
        for index in 0..frames {
            let [build, render] = self.draw(view, crowd)?;
            builds.push(build);
            renders.push(render);
            for (samples, stage) in stages.iter_mut().zip(self.renderer.frame.stages()) {
                samples.push(stage);
            }
            if index % BATCH == BATCH - 1 {
                self.finished().await;
            }
        }
        self.finished().await;
        let wall_ms = timed.elapsed().as_secs_f64() * 1e3 / frames.max(1) as f64;
        let spread = |mut samples: Vec<f64>| {
            samples.sort_by(f64::total_cmp);
            let at = |percent: usize| {
                samples
                    .get((samples.len() * percent / 100).min(samples.len().saturating_sub(1)))
                    .copied()
                    .unwrap_or(f64::NAN)
            };
            [at(50), at(95)]
        };
        let work = self.renderer.frame.prepare_work();
        Ok(ViewTiming {
            view: name.to_owned(),
            frames,
            first_ms: first[0] + first[1],
            build_ms: spread(builds),
            render_ms: spread(renders),
            stages_ms: stages.map(|samples| spread(samples)[0]),
            wall_ms,
            instances: work.instances,
            draws: work.draws,
            shadow_draws: work.shadow_draws,
            triangles: work.cpu_triangles,
            shadow_triangles: work.cpu_shadow_triangles,
        })
    }

    /// One more frame of the view `name`, read back: its size and RGBA8 pixels (sRGB), rows top
    /// to bottom.
    pub async fn capture(&mut self, name: &str) -> Result<([u32; 2], Vec<u8>), ClientError> {
        let (view, crowd) = self.view(name)?;
        self.draw(view, crowd)?;
        let [width, height] = self.size;
        let row_bytes = (width * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
            * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let device = &self.renderer.device;
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("browser capture"),
            size: u64::from(row_bytes) * u64::from(height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            self.target.as_image_copy(),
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
        self.renderer.queue.submit([encoder.finish()]);
        let mapped = Signal::default();
        let outcome = Arc::new(Mutex::new(None));
        let (set, result) = (mapped.clone(), Arc::clone(&outcome));
        buffer.slice(..).map_async(wgpu::MapMode::Read, move |r| {
            *result.lock().expect("map outcome") = Some(r);
            set.set();
        });
        mapped.await;
        outcome
            .lock()
            .expect("map outcome")
            .take()
            .ok_or("the capture was not mapped")??;
        let rows = buffer.slice(..).get_mapped_range()?;
        let pixels = rows
            .chunks_exact(row_bytes as usize)
            .flat_map(|row| row[..(width * 4) as usize].iter().copied())
            .collect();
        drop(rows);
        buffer.unmap();
        Ok(([width, height], pixels))
    }
}
