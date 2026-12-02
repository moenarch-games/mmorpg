//! The browser page's world on WebGPU (#1382): the zone presentation and frame renderer the
//! desktop client draws with, as a `render-engine-web` [`App`] on the page's canvas. The page
//! keeps everything else (input, camera, interface, audio, network and the zone source) and
//! hands over what a frame needs: the projections it received, its camera and its presentation
//! preferences. Nothing here decides gameplay; `mmorpg-webgpu` exports it to the page.
//!
//! A device loss drops the device's state; `render-engine-web` creates the next device and
//! [`App::init`] starts an empty frame renderer, which uploads the zone again from the CPU-side
//! presentation kept here.

use super::{frame::FrameRenderer, scene_camera};
use crate::{
    ClientError,
    camera::CameraView,
    picking::{NEAR_MISS_PIXELS, PickScreen, Picked, WorldPicking},
    presentation::Presentation,
    world::WorldScene,
};
use mmorpg_core::{ZoneId, ZoneSnapshot, content_for_zone};
pub use mmorpg_presentation::quality::GraphicsQuality;
use mmorpg_scenery::{Scenery, scenery_for_zone};
use render_engine_web::{App, DeviceLost, Error, FrameInfo, Gpu, wgpu};
use std::time::Duration;
use three_d_projective::picking::{PickError, PickRay};
use web_time::Instant;

/// Main-thread time one animation frame spends uploading a zone before it is drawn.
const UPLOAD_SLICE: Duration = Duration::from_millis(12);

/// A zone's static scene, which takes seconds to build: kept while the page returns to its
/// character screen, so entering the same zone again builds only the presentation.
struct Scene {
    id: ZoneId,
    scenery: Scenery,
    world: WorldScene,
}

/// The entered zone as one viewer sees it, over the [`Scene`] of the same zone.
struct Zone {
    viewer: u32,
    presentation: Presentation,
}

/// What lives on one device.
pub struct OnDevice {
    frame: FrameRenderer,
    /// The zone's static world is uploaded: frames are drawn, not preloaded.
    resident: bool,
}

/// What the page reads back each frame.
#[derive(Clone, Debug, Default)]
pub struct PageStatus {
    /// Which device this is: 1 for the first, one more after each loss.
    pub generation: u32,
    /// A zone is entered and its static world is uploaded on this device.
    pub resident: bool,
    /// World frames drawn on any device.
    pub frames: u64,
    /// The device is lost and the next one is not ready yet.
    pub lost: Option<String>,
    /// No further device could be created; the loop stopped.
    pub failed: Option<String>,
    /// Frames that could not be drawn, and the last one's reason.
    pub frame_errors: u32,
    pub last_frame_error: Option<String>,
    /// What render-engine's last `prepare` drew.
    pub draws: u32,
    pub shadow_draws: u32,
    pub triangles: u64,
    pub shadow_triangles: u64,
    /// The last frame's main-thread milliseconds: building it and rendering it.
    pub build_ms: f64,
    pub render_ms: f64,
    /// The shadow profile the frame renderer resolved on this device (#1383), what the device
    /// could not give it, and the scene's render scale.
    pub shadows: &'static str,
    pub degradations: Vec<String>,
    pub render_scale: f32,
}

/// The page's effective graphics settings (#1383), as its settings resolved them: the preset,
/// the world detail (the player's or the preset's) and the render scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PageQuality {
    pub preset: GraphicsQuality,
    pub world_detail: GraphicsQuality,
    pub render_scale: super::RenderScale,
}

impl Default for PageQuality {
    /// What the page drew before it had graphics settings: the renderer as built.
    fn default() -> Self {
        Self {
            preset: GraphicsQuality::High,
            world_detail: GraphicsQuality::Medium,
            render_scale: super::RenderScale::Fixed(1.),
        }
    }
}

/// The page's world: at most one entered zone, drawn from the page's camera.
#[derive(Default)]
pub struct PageWorld {
    scene: Option<Scene>,
    zone: Option<Zone>,
    view: Option<CameraView>,
    reduced_motion: bool,
    /// The page's graphics settings (#1383): its preset, world detail and render scale.
    quality: PageQuality,
    /// The viewer's headwear style, as the page's look names it; `None` wears none.
    headwear: Option<String>,
    picking: WorldPicking,
    /// The view and viewport of the last drawn frame, which [`PageWorld::pick`] answers for.
    presented: Option<(CameraView, [u32; 2])>,
    status: PageStatus,
}

impl PageWorld {
    /// Whether `snapshot` belongs to a zone whose content this build can present.
    fn content(snapshot: &ZoneSnapshot) -> Result<(), ClientError> {
        let content = content_for_zone(snapshot.zone_id);
        if content.revision() == snapshot.content_revision {
            Ok(())
        } else {
            Err(format!(
                "zone {} serves content revision {}, which this renderer does not carry",
                snapshot.zone_id.get(),
                snapshot.content_revision
            )
            .into())
        }
    }

    /// Presents `snapshot`. The first one of a zone or viewer builds that zone's scene, which
    /// takes seconds; returns whether it did.
    ///
    /// # Errors
    ///
    /// The snapshot is of content this build does not carry, or the presentation refuses it.
    pub fn push(&mut self, snapshot: ZoneSnapshot) -> Result<bool, ClientError> {
        let now = Instant::now();
        let built = self
            .scene
            .as_ref()
            .is_none_or(|scene| scene.id != snapshot.zone_id);
        if built {
            Self::content(&snapshot)?;
            let scenery = scenery_for_zone(snapshot.zone_id);
            let world = WorldScene::new(&scenery);
            world.set_lod_bias(self.quality.preset.preset().lod_bias);
            self.zone = None;
            self.scene = Some(Scene {
                id: snapshot.zone_id,
                scenery,
                world,
            });
        }
        let entered = self
            .zone
            .as_ref()
            .is_some_and(|zone| zone.viewer == snapshot.viewer_id);
        if !entered && let Some(scene) = &self.scene {
            let mut presentation = Presentation::new(
                snapshot.viewer_id,
                scene.scenery.clone(),
                content_for_zone(scene.id),
                now,
            )?;
            presentation.set_reduced_motion(self.reduced_motion);
            presentation.set_ambient(self.quality.world_detail != GraphicsQuality::Low);
            // An unknown style keeps the presentation's default, as a look it cannot draw would.
            let _ = presentation.set_headwear(self.headwear.as_deref());
            self.zone = Some(Zone {
                viewer: snapshot.viewer_id,
                presentation,
            });
            self.left_frame();
        }
        if let Some(zone) = &mut self.zone {
            zone.presentation.push(snapshot, now)?;
        }
        Ok(built)
    }

    /// The viewer's headwear style as the page's look names it (`wayfarer-hood`, `class`);
    /// `None` wears none.
    ///
    /// # Errors
    ///
    /// The presentation knows no such style; the viewer keeps what it wore.
    pub fn set_headwear(&mut self, headwear: Option<String>) -> Result<(), ClientError> {
        if let Some(zone) = &mut self.zone {
            zone.presentation.set_headwear(headwear.as_deref())?;
        }
        self.headwear = headwear;
        Ok(())
    }

    /// The source's connection was restored: the next projections do not blend with old ones.
    pub fn reset(&mut self) {
        if let Some(zone) = &mut self.zone {
            zone.presentation.reset(Instant::now());
        }
    }

    /// Leaves the zone, keeping its static scene; the canvas clears until one is entered.
    pub fn leave(&mut self) {
        self.zone = None;
        self.left_frame();
    }

    fn left_frame(&mut self) {
        self.presented = None;
        self.picking = WorldPicking::default();
        self.status.resident = false;
    }

    /// The camera the next frames are drawn from.
    pub fn set_view(&mut self, view: CameraView) {
        self.view = Some(view);
    }

    pub fn set_reduced_motion(&mut self, reduced: bool) {
        self.reduced_motion = reduced;
        if let Some(zone) = &mut self.zone {
            zone.presentation.set_reduced_motion(reduced);
        }
    }

    /// The page's graphics settings (#1383): the preset's shadow profile, ambient particles
    /// and level-of-detail bias, the ambient creatures by world detail, and the render scale.
    /// Visual only, as on the desktop.
    pub fn set_quality(&mut self, quality: PageQuality) {
        self.quality = quality;
        if let Some(scene) = &self.scene {
            scene.world.set_lod_bias(quality.preset.preset().lod_bias);
        }
        if let Some(zone) = &mut self.zone {
            zone.presentation
                .set_ambient(quality.world_detail != GraphicsQuality::Low);
        }
    }

    /// The graphics settings the page handed over last.
    #[must_use]
    pub const fn quality(&self) -> PageQuality {
        self.quality
    }

    /// The open loot window and the NPC the viewer talks to, which their units turn to.
    pub fn set_interaction(&mut self, loot_window: bool, npc: Option<u32>) {
        if let Some(zone) = &mut self.zone {
            zone.presentation
                .set_interaction(loot_window, npc.map(mmorpg_core::NpcId::new));
        }
    }

    #[must_use]
    pub const fn status(&self) -> &PageStatus {
        &self.status
    }

    /// The unit or door under `pixel` (physical pixels from the canvas's top left) in the last
    /// drawn frame, within the shared near-miss margin scaled by `pixel_ratio`.
    ///
    /// # Errors
    ///
    /// The last frame's camera cannot be rebuilt.
    pub fn pick(&self, pixel: [f64; 2], pixel_ratio: f64) -> Result<Option<Picked>, ClientError> {
        let Some((view, viewport)) = self.presented else {
            return Ok(None);
        };
        let view_projection = scene_camera(view, viewport)?.view_projection_matrix();
        let ray = match PickRay::from_viewport(view_projection, viewport, pixel) {
            Ok(ray) => ray,
            Err(PickError::InvalidViewport | PickError::InvalidViewportPoint) => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        self.picking.select_frame(
            ray,
            Some(PickScreen {
                view_projection,
                viewport,
                pixel,
                margin: NEAR_MISS_PIXELS * pixel_ratio,
            }),
        )
    }

    /// Clears `target`: no zone is entered, or its world is still uploading.
    fn clear(gpu: &Gpu, target: &wgpu::TextureView) {
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        drop(encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("empty world"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        }));
        gpu.queue.submit([encoder.finish()]);
    }
}

impl App for PageWorld {
    type State = OnDevice;

    fn init(&mut self, gpu: &Gpu, (width, height): (u32, u32)) -> OnDevice {
        self.status.resident = false;
        self.presented = None;
        OnDevice {
            frame: FrameRenderer::new(
                &gpu.device,
                &gpu.queue,
                gpu.color_format,
                [width.max(1), height.max(1)],
            ),
            resident: false,
        }
    }

    fn frame(
        &mut self,
        state: &mut OnDevice,
        gpu: &Gpu,
        target: &wgpu::TextureView,
        info: &FrameInfo,
    ) {
        if info.resized {
            state.frame.resize([info.width.max(1), info.height.max(1)]);
        }
        let preset = self.quality.preset.preset();
        state.frame.set_quality(
            preset.shadows,
            preset.ambient_particles,
            self.quality.render_scale,
        );
        let (resolved, render_scale) = state.frame.quality();
        self.status.render_scale = render_scale;
        if self.status.shadows != resolved.profile.name() {
            self.status.shadows = resolved.profile.name();
            self.status.degradations = resolved
                .degradations
                .iter()
                .map(ToString::to_string)
                .collect();
        }
        let (Some(scene), Some(zone), Some(view)) = (&self.scene, &mut self.zone, self.view) else {
            state.resident = false;
            Self::clear(gpu, target);
            return;
        };
        let begin = Instant::now();
        let frame = zone.presentation.frame(&scene.world, begin, view);
        let built = Instant::now();
        if !state.resident {
            state.resident = state.frame.preload(&frame, built + UPLOAD_SLICE);
            self.status.resident = state.resident;
            if !state.resident {
                Self::clear(gpu, target);
                return;
            }
        }
        match state
            .frame
            .render(&gpu.device, &gpu.queue, target, &frame, &[], view)
        {
            Ok(()) => {
                self.picking
                    .present(&frame, zone.presentation.picked_draws());
                self.presented = Some((view, [info.width.max(1), info.height.max(1)]));
                let work = state.frame.prepare_work();
                let status = &mut self.status;
                status.frames += 1;
                status.draws = work.draws;
                status.shadow_draws = work.shadow_draws;
                status.triangles = work.cpu_triangles;
                status.shadow_triangles = work.cpu_shadow_triangles;
                status.build_ms = (built - begin).as_secs_f64() * 1e3;
                status.render_ms = built.elapsed().as_secs_f64() * 1e3;
            }
            Err(error) => {
                self.presented = None;
                self.status.frame_errors += 1;
                self.status.last_frame_error = Some(error.to_string());
                Self::clear(gpu, target);
            }
        }
    }

    fn device_lost(&mut self, lost: &DeviceLost) {
        self.presented = None;
        self.status.resident = false;
        self.status.lost = Some(format!("{:?}: {}", lost.reason, lost.message));
    }

    fn ready(&mut self, _gpu: &Gpu, generation: u32) {
        self.status.generation = generation;
        self.status.lost = None;
    }

    fn failed(&mut self, error: &Error) {
        self.status.failed = Some(error.to_string());
    }
}

/// The page's running world: the frame loop, and through it the [`PageWorld`].
pub type Running = render_engine_web::Running<PageWorld>;

/// Creates the WebGPU device on `canvas` and starts drawing an empty world on every animation
/// frame.
///
/// # Errors
///
/// The browser has no WebGPU adapter, device or canvas surface: the page falls back to WebGL 2.
pub async fn start(canvas: web_sys::HtmlCanvasElement) -> Result<Running, Error> {
    render_engine_web::start(
        canvas,
        render_engine_web::Options::default(),
        PageWorld::default(),
    )
    .await
}

/// Loses the device as a GPU reset would; the loop recovers onto a new one. For acceptance of
/// the recovery, not for play.
pub fn lose_device(running: &Running) {
    running.with(|_, live| {
        if let Some((gpu, _)) = live {
            gpu.destroy();
        }
    });
}
