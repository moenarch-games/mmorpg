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
use mmorpg_core::{ZoneId, ZoneSnapshot};
use mmorpg_greyhaven::content_for_zone;
pub use mmorpg_presentation::quality::GraphicsQuality;
use mmorpg_scenery::{Scenery, SceneryBuild};
use render_engine_web::{App, DeviceLost, Error, FrameInfo, Gpu, wgpu};
use std::{sync::Arc, time::Duration};
use three_d_projective::picking::{PickError, PickRay};
use web_time::Instant;

/// Main-thread time one animation frame spends uploading a zone before it is drawn.
const UPLOAD_SLICE: Duration = Duration::from_millis(12);

/// How long an entered zone, its static world uploaded, is held back for the viewer's own
/// figure (#1470): half of what the page allows an entry before it gives up on the backend.
const VIEWER_WAIT: Duration = Duration::from_secs(30);

/// A zone's static scene, which takes seconds to build: kept while the page returns to its
/// character screen, so entering the same zone again builds only the presentation.
struct Scene {
    id: ZoneId,
    scenery: Arc<Scenery>,
    world: WorldScene,
}

/// The entered zone as one viewer sees it, over the [`Scene`] of the same zone.
struct Zone {
    viewer: u32,
    presentation: Presentation,
    /// Since when the zone's static world is uploaded while the viewer's own figure is still to
    /// come (#1470), and how many asked files the page had given back when the zone was entered.
    viewer_wait: Option<Instant>,
    given_back: usize,
}

impl Zone {
    /// Whether the entry is still held for the viewer's own figure, the static world being
    /// uploaded (#1470): a world is not shown without the character who entered it. Not held
    /// longer than [`VIEWER_WAIT`], nor once the page gave a file back as unavailable: the
    /// figure then appears in the world when its art arrives, as everyone else's does.
    fn waits_for_viewer(&mut self, now: Instant) -> bool {
        if !self.presentation.viewer_awaits_art() {
            return false;
        }
        let since = *self.viewer_wait.get_or_insert(now);
        now.saturating_duration_since(since) < VIEWER_WAIT
            && crate::bundled::given_back() == self.given_back
    }
}

/// Preparing a zone while the page still shows its character screen (#1455): everything
/// entering it would otherwise do on the way in, in pieces the page runs between its own frames.
///
/// What a zone's first frames cost is decoding: the scene, the kits, the residents' figures and
/// their textures, each cached for the page's life once decoded, and uploading them. So the
/// warm-up requests the selected viewer's look, builds the scene and presents its scoped entry
/// projection to a hidden presentation a unit at a time.
struct Warm {
    pieces: std::collections::VecDeque<crate::presentation::ViewerPiece>,
    zone: ZoneId,
    step: WarmStep,
    scenery: Option<Arc<Scenery>>,
    scenery_build: SceneryBuild,
    builder: mmorpg_presentation::SceneBuild,
    /// The built scene, then its placed pieces and its grass, until the world is made of them.
    built: Option<mmorpg_presentation::StaticScene>,
    placed: Option<crate::world::Placed>,
    grass: Option<mmorpg_presentation::grass::Grass>,
    projection: Option<ZoneSnapshot>,
    /// How many pieces of the viewer's surroundings are made ([`WorldScene::warm_view`]).
    viewed: u8,
    /// How many of the projection's units the presentation has been shown.
    shown: usize,
    presentation: Option<Presentation>,
    /// The count of art files at hand ([`crate::bundled::arrivals`]) when a frame last took up
    /// nothing of the art still to come (#1470): the next frame waits for another to arrive.
    waited_at: Option<usize>,
    /// Around: where the warmed viewer looks from, and how many building draws stood there.
    around: Option<(CameraView, usize)>,
}

/// What the warm-up does next. Everything before the frames is one call of
/// [`PageWorld::warm_step`] each; the units and the uploads take animation frames, which have
/// the device.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum WarmStep {
    Scenery,
    /// The scenery's terrain grid, which it keeps: about a third of the scene's build.
    Grid,
    Scene,
    /// What the first hidden frame draws around the viewer, then the figures' motions.
    View,
    Presentation,
    Frames,
    /// The warm-up is done and holds nobody up. While the character screen stays, its frames
    /// decode the buildings around the viewer, which the zone's first frames did (#1919).
    Around,
}

/// How far a warm-up is, for the page's report.
#[derive(Clone, Copy, Debug, Default)]
pub struct WarmStatus {
    /// 0: none was asked for; 1: running; 2: done; 3: ended by entering a zone first.
    pub state: u8,
    /// Main-thread milliseconds it took so far, its longest single piece, and the pieces run.
    pub ms: f64,
    pub longest_ms: f64,
    pub longest_piece: &'static str,
    /// Longest animation-frame slice decoding one piece of the selected viewer's outfit.
    pub viewer_decode_ms: f64,
    pub pieces: u32,
}

/// Capabilities of the same fitted body that the preview draws. The browser uses its existing
/// face editor and random-look controls with this descriptor.
#[must_use]
pub fn creator_capabilities(sex: mmorpg_core::Sex) -> String {
    use mmorpg_presentation::units::{
        creator, hair,
        imported::{Figure, HEADWEAR_FIGURE, Hat},
    };
    let figure = match sex {
        mmorpg_core::Sex::Male => Figure::Male,
        mmorpg_core::Sex::Female => Figure::Female,
    };
    let descriptor = crate::presentation::body_descriptor(sex);
    serde_json::json!({
        "descriptor": descriptor,
        "hair": hair::editor_options(figure),
        "headwear": Hat::ALL.into_iter()
            .filter(|hat| hat.attachments().is_empty() || figure == HEADWEAR_FIGURE)
            .map(Hat::name).chain(std::iter::once("none")).collect::<Vec<_>>(),
        "controls": creator::morphs(descriptor).iter().map(|p| p.key()).collect::<Vec<_>>(),
    })
    .to_string()
}

#[derive(PartialEq)]
struct PreviewLook {
    class: mmorpg_core::ClassChoice,
    appearance: Option<mmorpg_core::AppearanceView>,
    headwear: Option<String>,
}

/// The stage has its own projection and camera. Its fixed geometry is shared with the
/// WebGL picker, scaled to the native presentation's ordinary player height.
struct Preview {
    presentation: Presentation,
    camera: CameraView,
    frame: crate::world::WorldFrame,
    selected: Option<PreviewLook>,
    pieces: std::collections::VecDeque<crate::presentation::ViewerPiece>,
}

impl Preview {
    fn new(camera: CameraView) -> Result<Self, ClientError> {
        use mmorpg_presentation::geometry::{at, blob, box_shape, frustum, matrix};
        #[derive(serde::Deserialize)]
        struct Piece {
            id: String,
            kind: String,
            position: [f64; 3],
            size: [f64; 3],
            color: String,
        }
        let presentation = crate::stage::web_presentation(Instant::now())?;
        let mut lighting = crate::world::Lighting::at(15.);
        lighting.sky = false;
        let pieces: Vec<Piece> =
            serde_json::from_str(include_str!("../../../../content/ui/character-stage.json"))?;
        let mut lowering = crate::world::Lowering::default();
        let mut draws = Vec::new();
        for piece in pieces {
            let [x, mut y, z] = piece.position;
            let [w, h, d] = piece.size;
            let (shape, scale) = match piece.kind.as_str() {
                "box" => (box_shape(), [w / 2., h / 2., d / 2.]),
                "sphere" => (blob(2, true, 0., 0.), [w; 3]),
                "cylinder" => {
                    y -= h / 2.;
                    (frustum(48, 1., true, true, 0.), [w, h, w])
                }
                other => return Err(format!("unknown stage geometry {other}").into()),
            };
            let [sx, sy, sz] = scale;
            let k = 0.65;
            draws.push(lowering.draw(&mmorpg_presentation::Draw {
                resource_key: piece.id.as_str().into(),
                id: piece.id,
                geometry: std::sync::Arc::new(shape),
                model: matrix(at(
                    -(x + 1.2) * k,
                    (y - 0.1) * k,
                    -z * k,
                    sx * k,
                    sy * k,
                    sz * k,
                )),
                material: mmorpg_presentation::batching::material(
                    u32::from_str_radix(piece.color.trim_start_matches('#'), 16)?,
                    false,
                ),
            }));
        }
        let frame = crate::world::WorldFrame {
            eye: camera.eye,
            forward: [0.; 2],
            art_area: None,
            batches: vec![draws.into()],
            draws: Vec::new(),
            lighting,
            particle_sites: Default::default(),
            water_bodies: Default::default(),
            particle_seconds: 0.,
            particles_animated: false,
            spells: Default::default(),
            nature: Vec::new(),
            occluders: Vec::new(),
            grass: Vec::new(),
            look: mmorpg_presentation::look::Look::greyhaven(),
        };
        Ok(Self {
            presentation,
            camera,
            frame,
            selected: None,
            pieces: Default::default(),
        })
    }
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
    pub combat_mark_draws: usize,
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
    /// Pipelines still compiling in the background (#1758): the world is not shown until 0.
    pub pipelines_compiling: usize,
    /// Where entering the zone spent the main thread.
    pub entry: EntryTimes,
    /// The warm-up before it.
    pub warm: WarmStatus,
}

/// Main-thread milliseconds of entering a zone, by step (#1455).
#[derive(Clone, Copy, Debug, Default)]
pub struct EntryTimes {
    /// Creating the viewer's presentation.
    pub presentation_ms: f64,
    /// Building frames while the static world uploaded, and the uploads themselves, over
    /// `upload_frames` animation frames.
    pub upload_build_ms: f64,
    pub upload_ms: f64,
    pub upload_frames: u32,
}

fn ms_since(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1e3
}

/// The page's effective graphics settings (#1383), as its settings resolved them: the preset,
/// the world detail (the player's or the preset's), the render scale and the
/// anti-aliasing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PageQuality {
    pub preset: GraphicsQuality,
    pub world_detail: GraphicsQuality,
    pub render_scale: super::RenderScale,
    /// render-engine's temporal anti-aliasing in place of 4× MSAA (#1791).
    pub temporal_anti_aliasing: bool,
}

impl Default for PageQuality {
    /// What the page drew before it had graphics settings: the renderer as built.
    fn default() -> Self {
        Self {
            preset: GraphicsQuality::High,
            world_detail: GraphicsQuality::Medium,
            render_scale: super::RenderScale::Fixed(1.),
            temporal_anti_aliasing: false,
        }
    }
}

/// The page's world: at most one entered zone, drawn from the page's camera.
#[derive(Default)]
pub struct PageWorld {
    stage: Option<Preview>,
    preview_ready: bool,
    scene: Option<Scene>,
    zone: Option<Zone>,
    /// Preparing a zone before it is entered; `None` once a zone was entered.
    warm: Option<Warm>,
    entering: Option<ZoneSnapshot>,
    grid_seed: Vec<u8>,
    scene_seed: Vec<u8>,
    view: Option<CameraView>,
    reduced_motion: bool,
    training_geometry: bool,
    /// Review only (#1530): the water drawn without its effects (render-engine#229).
    water_effects_hidden: bool,
    /// Review only (#1698): drawn without ambient occlusion, bloom, sun glow and ambient life.
    phase0_hidden: bool,
    /// Review only (#1705): drawn without foliage wind, backlit leaves, alpha-to-coverage, kept
    /// back-face normals and the colour grade.
    phase1_hidden: bool,
    /// Review only (#1530): the hour the sky and lights are drawn at, instead of the zone's.
    review_hour: Option<f32>,
    /// Review only (#1306): the weather drawn instead of the zone's, by name.
    review_weather: Option<String>,
    /// The page's graphics settings (#1383): its preset, world detail and render scale.
    quality: PageQuality,
    /// The viewer's headwear style, as the page's look names it; `None` wears none.
    headwear: Option<String>,
    /// The last drawn frame, which [`PageWorld::pick`] picks in.
    drawn: Option<crate::world::WorldFrame>,
    /// The view and viewport of the last drawn frame, which [`PageWorld::pick`] answers for.
    presented: Option<(CameraView, [u32; 2])>,
    status: PageStatus,
}

impl PageWorld {
    /// The latest stage frame drew its fitted player.
    pub const fn preview_ready(&self) -> bool {
        self.preview_ready
    }

    /// Updates the isolated creator presentation and prioritizes the selected outfit in the shared cache.
    pub fn preview(
        &mut self,
        choice: mmorpg_core::ClassChoice,
        look: Option<mmorpg_core::AppearanceView>,
        headwear: Option<&str>,
        yaw: f32,
        view: CameraView,
    ) -> Result<(), ClientError> {
        if self.stage.is_none() {
            self.stage = Some(Preview::new(view)?);
        }
        let stage = self.stage.as_mut().expect("stage initialized");
        stage.camera = view;
        let next = PreviewLook {
            class: choice,
            appearance: look,
            headwear: headwear.map(String::from),
        };
        if stage.selected.as_ref() != Some(&next) {
            let mut selected = stage
                .presentation
                .latest()
                .expect("stage projection")
                .clone();
            selected.viewer.class = Some(choice);
            selected.looks = look
                .map(|look| mmorpg_core::PlayerLook {
                    player: selected.viewer_id,
                    look,
                })
                .into_iter()
                .collect();
            stage.pieces = crate::presentation::request_viewer_art(&selected, headwear);
            stage.selected = Some(next);
        }
        stage.presentation.set_reduced_motion(self.reduced_motion);
        stage.presentation.set_preview(Some((choice, yaw)));
        stage.presentation.set_preview_look(look);
        stage.presentation.set_headwear(headwear)?;
        self.preview_ready = false;
        Ok(())
    }

    /// The page left the picker or switched to a world drawn by the other backend.
    pub fn hide_preview(&mut self) {
        self.stage = None;
        self.preview_ready = false;
    }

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

    /// Presents `snapshot`. The first in a new zone schedules its scene in slices and returns true.
    ///
    /// # Errors
    ///
    /// The snapshot is of content this build does not carry, or the presentation refuses it.
    pub fn push(
        &mut self,
        snapshot: ZoneSnapshot,
        events: mmorpg_client_model::solo_combat::PresentedCombatEvents,
    ) -> Result<bool, ClientError> {
        self.hide_preview();
        let now = Instant::now();
        let built = self
            .scene
            .as_ref()
            .is_none_or(|scene| scene.id != snapshot.zone_id);
        if built {
            if self
                .warm
                .as_ref()
                .is_none_or(|warm| warm.zone != snapshot.zone_id)
            {
                self.zone = None;
                self.warm(snapshot.clone())?;
            }
            self.zone = None;
            self.left_frame();
            self.entering = Some(snapshot);
            return Ok(true);
        }
        self.entering = None;
        let prepared = self.warm.take().is_some();
        if prepared && self.status.warm.state == 1 {
            self.status.warm.state = 3;
        }
        let entered = self
            .zone
            .as_ref()
            .is_some_and(|zone| zone.viewer == snapshot.viewer_id);
        if !entered {
            self.status.entry = EntryTimes::default();
            if !prepared {
                // A hosted character's saved location and gear first become known here.
                // Ask before a frame can queue any other unit.
                let _ =
                    crate::presentation::request_viewer_art(&snapshot, self.headwear.as_deref());
            }
        }
        if !entered && let Some(scene) = &self.scene {
            let creating = Instant::now();
            let mut presentation = Presentation::new(
                snapshot.viewer_id,
                Arc::clone(&scene.scenery),
                content_for_zone(scene.id),
                now,
            )?;
            presentation.set_reduced_motion(self.reduced_motion);
            presentation.set_training_geometry(self.training_geometry);
            presentation.set_ambient(self.quality.world_detail != GraphicsQuality::Low);
            // An unknown style keeps the presentation's default, as a look it cannot draw would.
            let _ = presentation.set_headwear(self.headwear.as_deref());
            self.status.entry.presentation_ms = ms_since(creating);
            self.zone = Some(Zone {
                viewer: snapshot.viewer_id,
                presentation,
                viewer_wait: None,
                given_back: crate::bundled::given_back(),
            });
            self.left_frame();
        }
        if let Some(zone) = &mut self.zone {
            zone.presentation
                .push_after_prediction(snapshot, now, events)?;
        }
        Ok(false)
    }

    /// Replaces the selection warm-up with a read-only projection of the selected character.
    pub fn warm(&mut self, projection: ZoneSnapshot) -> Result<(), ClientError> {
        Self::content(&projection)?;
        if self.zone.is_some() {
            return Ok(());
        }
        let pieces = crate::presentation::request_viewer_art(&projection, self.headwear.as_deref());
        self.status.warm = WarmStatus {
            state: 1,
            ..WarmStatus::default()
        };
        self.warm = Some(Warm {
            pieces,
            zone: projection.zone_id,
            step: WarmStep::Scenery,
            scenery: None,
            scenery_build: SceneryBuild::default(),
            builder: Default::default(),
            built: None,
            placed: None,
            grass: None,
            projection: Some(projection),
            viewed: 0,
            shown: 0,
            presentation: None,
            waited_at: None,
            around: None,
        });
        Ok(())
    }

    /// Runs the warm-up's next piece that needs no device. Returns whether another call has
    /// more to do: `false` once the rest happens in animation frames, or nothing is left.
    ///
    /// # Errors
    ///
    /// The zone's content is not one this build presents, or its throwaway zone refuses the
    /// character; the warm-up ends and entering the zone does the work instead.
    pub fn warm_step(&mut self) -> Result<bool, ClientError> {
        let Some(warm) = &mut self.warm else {
            return Ok(false);
        };
        let began = Instant::now();
        let piece = match warm.step {
            WarmStep::Scenery => "scenery",
            WarmStep::Grid => "terrain grids",
            WarmStep::Scene if !self.scene_seed.is_empty() => "scene seed",
            WarmStep::Scene if warm.grass.is_some() => "world scene",
            WarmStep::Scene if warm.placed.is_some() => "grass",
            WarmStep::Scene if warm.built.is_some() => "placements",
            WarmStep::Scene => warm.builder.phase(),
            WarmStep::View => "first view",
            WarmStep::Presentation => "presentation",
            WarmStep::Frames | WarmStep::Around => "hidden frame",
        };
        let outcome = match warm.step {
            WarmStep::Scenery => {
                if let Some(scenery) = warm.scenery_build.advance(warm.zone) {
                    warm.scenery = Some(Arc::new(scenery));
                    warm.step = WarmStep::Grid;
                }
                Ok(true)
            }
            WarmStep::Grid => {
                if let Some(scenery) = &warm.scenery {
                    let _ = mmorpg_scenery::grid_cache::seed(scenery, &self.grid_seed);
                    let _ = scenery.terrain_grid(mmorpg_presentation::TERRAIN_STEP_UNITS);
                }
                warm.step = WarmStep::Scene;
                Ok(true)
            }
            WarmStep::Scene => {
                // A scene of this zone built by an earlier visit is the one the entry uses.
                if self
                    .scene
                    .as_ref()
                    .is_none_or(|scene| scene.id != warm.zone)
                {
                    let scenery = warm.scenery.as_ref().expect("scenery prepared");
                    if !self.scene_seed.is_empty() {
                        // Decoding the seed is a piece of its own (#1919: with the first build
                        // step it blocked the page for half a second).
                        warm.builder
                            .seed(&std::mem::take(&mut self.scene_seed), scenery);
                    } else if warm.built.is_none() {
                        warm.built = warm.builder.advance(scenery);
                    } else if warm.placed.is_none() {
                        warm.placed = Some(crate::world::Placed::new(scenery));
                    } else if let (Some(built), None) = (&warm.built, &warm.grass) {
                        warm.grass = Some(mmorpg_presentation::grass::Grass::new(built, scenery));
                    } else if let (Some(built), Some(placed), Some(grass)) =
                        (warm.built.take(), warm.placed.take(), warm.grass.take())
                    {
                        let world = WorldScene::from_static(scenery, built, placed, grass);
                        world.set_lod_bias(self.quality.preset.preset().lod_bias);
                        self.scene = Some(Scene {
                            id: warm.zone,
                            scenery: warm.scenery.take().expect("scenery prepared"),
                            world,
                        });
                        warm.step = WarmStep::View;
                    }
                } else {
                    warm.step = WarmStep::View;
                }
                Ok(true)
            }
            WarmStep::View => {
                let viewer = warm.projection.as_ref().and_then(|projection| {
                    projection.entities.iter().find(|unit| {
                        unit.entity() == mmorpg_core::EntityRef::Player(projection.viewer_id)
                    })
                });
                let done = match (&self.scene, viewer) {
                    (Some(scene), Some(viewer)) => scene.world.warm_view(
                        viewer
                            .position
                            .map(mmorpg_presentation::geometry::metres_f32),
                        &mut warm.viewed,
                    ),
                    _ => true,
                };
                if done {
                    crate::presentation::warm_motions();
                    warm.step = WarmStep::Presentation;
                }
                Ok(true)
            }
            WarmStep::Presentation => match (&self.scene, &warm.projection) {
                (Some(scene), Some(projection)) => Presentation::new(
                    projection.viewer_id,
                    Arc::clone(&scene.scenery),
                    content_for_zone(scene.id),
                    began,
                )
                .map(|mut presentation| {
                    let _ = presentation.set_headwear(self.headwear.as_deref());
                    warm.presentation = Some(presentation);
                    warm.step = WarmStep::Frames;
                    false
                }),
                _ => Err("the warm-up lost its scene".into()),
            },
            WarmStep::Frames | WarmStep::Around => Ok(false),
        };
        Self::warmed(&mut self.status.warm, began, piece);
        if outcome.is_err() {
            self.warm = None;
            self.status.warm.state = 3;
        }
        outcome
    }

    /// Counts one piece of the warm-up that began at `began`.
    fn warmed(status: &mut WarmStatus, began: Instant, piece: &'static str) {
        let ms = ms_since(began);
        status.ms += ms;
        if ms > status.longest_ms {
            status.longest_ms = ms;
            status.longest_piece = piece;
        }
        status.pieces += 1;
    }

    /// One animation frame of the warm-up: shows its presentation one more unit of the
    /// projection, so each frame decodes at most that unit's figure, and uploads a slice of
    /// what the frame would draw. Nothing is drawn.
    fn warm_frame(&mut self, state: &mut OnDevice) {
        if let Some(warm) = &mut self.warm
            && let Some(piece) = warm.pieces.front()
        {
            let began = Instant::now();
            if piece.prepare() {
                self.status.warm.viewer_decode_ms = self
                    .status
                    .warm
                    .viewer_decode_ms
                    .max(began.elapsed().as_secs_f64() * 1000.);
                warm.pieces.pop_front();
            }
            return;
        }
        let (Some(warm), Some(scene)) = (&mut self.warm, &self.scene) else {
            return;
        };
        if let (Some(presentation), Some((view, stood))) =
            (&mut warm.presentation, &mut warm.around)
        {
            let arrived = crate::bundled::arrivals();
            if warm.waited_at != Some(arrived) {
                let began = Instant::now();
                if !presentation.warm_surroundings(began, *view, stood) {
                    warm.waited_at = Some(arrived);
                }
                Self::warmed(&mut self.status.warm, began, "surroundings");
            }
            return;
        }
        let (Some(presentation), Some(projection)) = (&mut warm.presentation, &warm.projection)
        else {
            return;
        };
        if warm.step != WarmStep::Frames {
            return;
        }
        let all = projection.entities.len();
        // Every unit is shown and the last frame took up none of the art still to come
        // (#1470): nothing changes until the page hands over another file.
        let arrived = crate::bundled::arrivals();
        if warm.shown >= all && warm.waited_at == Some(arrived) {
            return;
        }
        let began = Instant::now();
        let pending = presentation.pending_art();
        if warm.shown < all {
            warm.shown += 1;
            // Each prefix is a later tick of the same view, so the presentation takes it.
            let mut shown = projection.clone();
            shown.entities.truncate(warm.shown);
            shown.tick += warm.shown as u64;
            if presentation.push(shown, began).is_err() {
                warm.shown = all;
            }
        }
        let view = presentation.camera_view(
            &mut crate::camera::OrbitCamera::default(),
            &scene.world,
            began,
        );
        let frame = presentation.frame_for_entry(&scene.world, began, view, true);
        let uploaded = state.frame.preload(&frame, Instant::now() + UPLOAD_SLICE);
        // Done once the units' own art arrived and is uploaded too: until then each is the
        // missing, as it would be on entering.
        let waiting = presentation.pending_art();
        if uploaded && warm.shown >= all {
            if waiting == 0 {
                warm.step = WarmStep::Around;
                warm.around = Some((view, 0));
                warm.waited_at = None;
                warm.projection = None;
                self.status.warm.state = 2;
            } else if waiting == pending {
                warm.waited_at = Some(arrived);
            }
        }
        Self::warmed(&mut self.status.warm, began, "hidden frame");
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
        self.warm = None;
        self.entering = None;
        self.status.warm = WarmStatus::default();
        self.zone = None;
        self.left_frame();
    }

    fn left_frame(&mut self) {
        self.presented = None;
        self.drawn = None;
        self.status.resident = false;
    }

    /// The other browser module already derived or restored these grids. Their content revision
    /// is checked when the selected zone's scenery takes them.
    pub fn seed_grids(&mut self, bytes: Vec<u8>) {
        self.grid_seed = bytes;
    }

    pub fn seed_scene(&mut self, bytes: Vec<u8>) {
        self.scene_seed = bytes;
    }

    /// Cosmetic feedback from the page's ordinary hosted prediction.
    pub fn predict_combat(&mut self, values: &[f64]) {
        if let Some(zone) = &mut self.zone {
            zone.presentation.set_combat_overlay(
                mmorpg_client_model::solo_combat::CombatOverlay::from_components(values),
                Instant::now(),
            );
        }
    }

    /// The camera and predicted own pose the next frames are drawn with.
    pub fn set_view(&mut self, view: CameraView, own_body: &[f64]) {
        self.view = Some(view);
        if let Some(zone) = &mut self.zone {
            zone.presentation.set_predicted_body(
                mmorpg_client_model::prediction::OwnBodyPose::from_components(own_body),
            );
        }
    }

    pub fn set_reduced_motion(&mut self, reduced: bool) {
        self.reduced_motion = reduced;
        if let Some(stage) = &mut self.stage {
            stage.presentation.set_reduced_motion(reduced);
        }
        if let Some(zone) = &mut self.zone {
            zone.presentation.set_reduced_motion(reduced);
        }
    }

    /// Review only (#1530): hides or shows the water effects (render-engine#229), so one build
    /// shoots the water before and after them.
    pub fn set_water_effects(&mut self, shown: bool) {
        self.water_effects_hidden = !shown;
    }

    /// Review only (#1698): hides or shows the ambient occlusion, bloom, the fog's sun glow and
    /// the ambient life, so one build shoots the world before and after them.
    pub fn set_render_effects(&mut self, shown: bool) {
        self.phase0_hidden = !shown;
    }

    /// Review only (#1705): hides or shows the foliage wind, backlit leaves, alpha-to-coverage,
    /// kept back-face normals and colour grade, so one build shoots the world before and after.
    pub fn set_foliage_effects(&mut self, shown: bool) {
        self.phase1_hidden = !shown;
    }

    /// Review only (#1530): draws the sky and lights at `hour` (0 to 24) instead of the zone's
    /// hour, as the WebGL 2 page's presentation time does; `None` follows the zone again.
    pub fn set_review_hour(&mut self, hour: Option<f32>) {
        self.review_hour = hour.filter(|hour| hour.is_finite());
    }

    /// Review only (#1306): draws the weather of this name at full strength
    /// ([`mmorpg_presentation::weather::Climate::named`]); `None` follows the zone again.
    pub fn set_review_weather(&mut self, name: Option<String>) {
        self.review_weather = name;
    }

    pub fn set_training_geometry(&mut self, shown: bool) {
        self.training_geometry = shown;
        if let Some(zone) = &mut self.zone {
            zone.presentation.set_training_geometry(shown);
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
            zone.presentation
                .set_lod_bias(quality.preset.preset().lod_bias);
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

    /// Where the player's held placed spell points and its radius, `[x, y, z, radius]` in zone
    /// units; empty once it is let go.
    pub fn set_placing(&mut self, placing: &[i32]) {
        if let Some(zone) = &mut self.zone {
            zone.presentation.set_placing(match *placing {
                [x, y, z, radius] => Some(([x, y, z], radius)),
                _ => None,
            });
        }
    }

    /// The object the Interact prompt names (#1649), as [`mmorpg_client_model::interaction::Cue::words`];
    /// no words hide its ring.
    pub fn set_interaction_cue(&mut self, words: &[i32]) {
        if let Some(zone) = &mut self.zone {
            zone.presentation
                .set_interaction_cue(mmorpg_client_model::interaction::Cue::from_words(words));
        }
    }

    #[must_use]
    pub const fn status(&self) -> &PageStatus {
        &self.status
    }

    /// How many pieces of unit art the entered zone (or the warm-up) still waits for (#1470):
    /// kinds not decoded and units not drawn yet. For the page's report, not a frame.
    #[must_use]
    pub fn pending_art(&self) -> usize {
        self.zone
            .as_ref()
            .map(|zone| &zone.presentation)
            .or_else(|| self.warm.as_ref()?.presentation.as_ref())
            .map_or(0, Presentation::pending_art)
    }

    /// The last presented frame included the depth-tested training geometry.
    #[must_use]
    pub fn training_geometry_drawn(&self) -> bool {
        self.drawn.as_ref().is_some_and(|frame| {
            frame
                .draws
                .iter()
                .any(|draw| draw.id.named() == Some("fx-training-guides"))
        })
    }

    /// The unit or door under `pixel` (physical pixels from the canvas's top left) in the last
    /// drawn frame, within the shared near-miss margin scaled by `pixel_ratio`.
    ///
    /// # Errors
    ///
    /// The last frame's camera cannot be rebuilt.
    pub fn pick(
        &self,
        device: &OnDevice,
        pixel: [f64; 2],
        pixel_ratio: f64,
    ) -> Result<Option<Picked>, ClientError> {
        let (Some((view, viewport)), Some(frame), Some(zone)) =
            (self.presented, &self.drawn, &self.zone)
        else {
            return Ok(None);
        };
        let view_projection = scene_camera(view, viewport)?.view_projection_matrix();
        let ray = match PickRay::from_viewport(view_projection, viewport, pixel) {
            Ok(ray) => ray,
            Err(PickError::InvalidViewport | PickError::InvalidViewportPoint) => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        // Picking reads the kept frame when a click asks (#1461): a page clicks a few times a
        // minute, and copying every frame's draws for it cost a quarter millisecond a frame.
        let mut picking = WorldPicking::default();
        picking.present(frame, zone.presentation.picked_draws());
        picking.select_with_training(
            ray,
            Some(PickScreen {
                view_projection,
                viewport,
                pixel,
                margin: NEAR_MISS_PIXELS * pixel_ratio,
            }),
            device.frame.training_meshes(),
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
        crate::bundled::next_frame();
        if info.resized {
            state.frame.resize([info.width.max(1), info.height.max(1)]);
        }
        state.frame.set_quality(
            self.quality.preset.preset(),
            self.quality.render_scale,
            self.quality.temporal_anti_aliasing,
        );
        state.frame.set_world_detail(self.quality.world_detail);
        state.frame.show_water_effects(!self.water_effects_hidden);
        state.frame.show_phase0(!self.phase0_hidden);
        state.frame.show_phase1(!self.phase1_hidden);
        let (resolved, render_scale) = state.frame.quality();
        self.status.render_scale = render_scale;
        self.status.pipelines_compiling = state.frame.pipelines_compiling();
        if self.status.shadows != resolved.profile.name() {
            self.status.shadows = resolved.profile.name();
            self.status.degradations = resolved
                .degradations
                .iter()
                .map(ToString::to_string)
                .collect();
        }
        if let Some(snapshot) = self.entering.take() {
            let deadline = Instant::now() + UPLOAD_SLICE;
            while self
                .scene
                .as_ref()
                .is_none_or(|scene| scene.id != snapshot.zone_id)
            {
                if let Err(error) = self.warm_step() {
                    self.status.failed = Some(error.to_string());
                    return;
                }
                if Instant::now() >= deadline {
                    self.entering = Some(snapshot);
                    Self::clear(gpu, target);
                    return;
                }
            }
            if let Err(error) = self.push(snapshot, Default::default()) {
                self.status.failed = Some(error.to_string());
                return;
            }
        }
        let (Some(scene), Some(zone), Some(view)) = (&self.scene, &mut self.zone, self.view) else {
            state.resident = false;
            // No zone is entered: the frame's time goes to the warm-up, if one runs.
            self.warm_frame(state);
            if let Some(stage) = &mut self.stage {
                if stage.pieces.front().is_some_and(|piece| piece.prepare()) {
                    stage.pieces.pop_front();
                }
                stage.frame.eye = stage.camera.eye;
                if stage.pieces.is_empty() {
                    stage.frame.draws = stage.presentation.unit_draws(Instant::now(), stage.camera);
                } else {
                    stage.frame.draws.clear();
                }
                match state.frame.render(
                    &gpu.device,
                    &gpu.queue,
                    target,
                    &stage.frame,
                    stage.camera,
                ) {
                    Ok(()) => {
                        self.preview_ready = stage.pieces.is_empty()
                            && !stage.presentation.viewer_awaits_art()
                            && state.frame.pipelines_compiling() == 0
                    }
                    Err(error) => self.status.failed = Some(error.to_string()),
                }
            } else {
                Self::clear(gpu, target);
            }
            return;
        };
        let begin = Instant::now();
        let mut frame = zone.presentation.page_frame(
            &scene.world,
            begin,
            view,
            [info.width, info.height],
            !state.resident,
        );
        if let Some(hour) = self.review_hour {
            frame.lighting.set_hour(hour);
        }
        if let Some(weather) = (self.review_weather.as_deref()).and_then(|name| {
            let animate = frame.particles_animated;
            (scene.world).review_weather(name, frame.particle_seconds, animate)
        }) {
            frame.lighting.weather = weather;
        }
        let built = Instant::now();
        if !state.resident {
            // Uploaded, and the viewer's own figure with it: its art is asked for by these
            // frames and uploaded as it arrives.
            state.resident = state.frame.preload(&frame, built + UPLOAD_SLICE)
                && !zone.waits_for_viewer(built)
                // The kits' pipelines compiled in the background (#1758): no frame skips a
                // draw for one, nor stalls compiling it.
                && state.frame.pipelines_compiling() == 0;
            self.status.resident = state.resident;
            let entry = &mut self.status.entry;
            entry.upload_build_ms += (built - begin).as_secs_f64() * 1e3;
            entry.upload_ms += ms_since(built);
            entry.upload_frames += 1;
            if !state.resident {
                Self::clear(gpu, target);
                return;
            }
        }
        match state
            .frame
            .render(&gpu.device, &gpu.queue, target, &frame, view)
        {
            Ok(()) => {
                self.presented = Some((view, [info.width.max(1), info.height.max(1)]));
                let work = state.frame.prepare_work();
                let status = &mut self.status;
                status.frames += 1;
                status.draws = work.draws;
                status.combat_mark_draws = zone.presentation.combat_mark_draws();
                status.shadow_draws = work.shadow_draws;
                status.triangles = work.cpu_triangles;
                status.shadow_triangles = work.cpu_shadow_triangles;
                status.build_ms = (built - begin).as_secs_f64() * 1e3;
                status.render_ms = built.elapsed().as_secs_f64() * 1e3;
                // Kept for a click to pick in; the presentation's picked draws are this frame's
                // until it builds the next.
                self.drawn = Some(frame);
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
