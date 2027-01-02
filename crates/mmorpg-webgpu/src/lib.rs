//! The browser page's WebGPU world (#1382): `mmorpg_client::graphics::page` exported to `web/`.
//! The page loads this module only when it selected the WebGPU backend, starts a
//! `WorldRenderer` on its canvas and hands over the bundle files the presentation reads
//! (`provide_bundle_file`): shared essentials before a world is entered
//! (`essential_bundle_paths`), spatial static art and figures when the presentation asks for them
//! (`wanted_bundle_files`, #1470). It owns no rules: the page's zone source stays the only
//! authority it draws from, and every projection arrives as the bytes that source decoded.
#![cfg(target_arch = "wasm32")]

pub use mmorpg_character_wasm::{
    appearance_from_save, committed_area, committed_level, committed_physique, committed_zone,
    creator_model, customize_appearance, customize_physique, face_editor_options,
    random_appearance, start_zones,
};
use mmorpg_client::{
    bundled,
    camera::CameraView,
    graphics::page::{self, PageStatus, Running},
    picking::Picked,
};
use mmorpg_core::EntityRef;
use wasm_bindgen::prelude::*;

fn js_error(error: impl std::fmt::Display) -> JsValue {
    JsError::new(&error.to_string()).into()
}

/// Makes Greyhaven the module's game when it is instantiated (#1633).
#[wasm_bindgen(start)]
fn start() {
    mmorpg_greyhaven::install();
}

/// Installs the site's nature dressing. The page prepares the world's content in tasks of their own
/// (#1919): this, [`seed_content_base`], [`load_fight_rules`], then [`load_content`].
#[wasm_bindgen(js_name = seedNature)]
pub fn seed_nature(nature: &[u8]) -> Result<(), JsValue> {
    mmorpg_presentation::world_dressing::seed_nature(nature).map_err(js_error)
}

/// Reuses the worker's immutable Greyhaven base parts. An invalid seed leaves the normal content
/// construction available.
#[wasm_bindgen(js_name = seedContentBase)]
pub fn seed_content_base(base: &[i32]) {
    mmorpg_greyhaven::greyhaven_vale::base_seed::install(base);
}

/// Loads the fight rules the content is validated against.
#[wasm_bindgen(js_name = loadFightRules)]
pub fn load_fight_rules() {
    let _ = mmorpg_core::authoring::authored_fight_rules();
}

/// Parses the collision files the content is built from.
#[wasm_bindgen(js_name = loadCollision)]
pub fn load_collision() {
    mmorpg_greyhaven::greyhaven_vale::load_collision();
}

/// Builds Greyhaven's content ahead of its first use.
#[wasm_bindgen(js_name = loadContent)]
pub fn load_content() {
    let _ = mmorpg_greyhaven::greyhaven_vale::content();
}

/// Creator capabilities from the shared fitted body's metadata.
#[wasm_bindgen(js_name = creatorCapabilities)]
pub fn creator_capabilities(female: bool) -> String {
    page::creator_capabilities(if female {
        mmorpg_core::Sex::Female
    } else {
        mmorpg_core::Sex::Male
    })
}

/// The compiled module a unit-texture worker can instantiate without fetching it again.
#[wasm_bindgen(js_name = compiledModule)]
#[must_use]
pub fn compiled_module() -> JsValue {
    wasm_bindgen::module()
}

/// Transcode a fetched unit texture for the glTF importer off the page thread.
#[wasm_bindgen(js_name = unitTextureRgba)]
#[must_use]
pub fn unit_texture_rgba(bytes: &[u8]) -> Result<Vec<u8>, JsValue> {
    mmorpg_client::ground::encoded_mips(bytes, Some(1))
        .ok_or_else(|| js_error("invalid unit texture"))
}

/// Transcode one ground or scenery image on the texture worker, including every authored mip level.
#[wasm_bindgen(js_name = textureMips)]
pub fn texture_mips(bytes: &[u8]) -> Result<Vec<u8>, JsValue> {
    mmorpg_client::ground::encoded_mips(bytes, None).ok_or_else(|| js_error("invalid texture"))
}

/// Transcode one image of a figure or building on the texture worker, with the mip levels filtered from it.
#[wasm_bindgen(js_name = filteredTextureMips)]
pub fn filtered_texture_mips(bytes: &[u8]) -> Result<Vec<u8>, JsValue> {
    mmorpg_client::ground::encoded_filtered_mips(bytes).ok_or_else(|| js_error("invalid texture"))
}

/// The bundle files, as their paths under the site's root, the page hands over before it starts a world (#1470): the static
/// world's art. The others it fetches only when asked ([`wanted_bundle_files`]).
#[wasm_bindgen(js_name = essentialBundlePaths)]
#[must_use]
pub fn essential_bundle_paths() -> Vec<String> {
    bundled::essential()
        .iter()
        .map(|path| (*path).to_owned())
        .collect()
}

/// Hands over the fetched bytes of one bundle file by its path under the site's root.
#[wasm_bindgen(js_name = provideBundleFile)]
pub fn provide_bundle_file(path: &str, bytes: Vec<u8>) {
    bundled::provide(path, bytes);
}

/// The scenery's image files ([`provide_bundle_texture`]), as paths under the site's root.
#[wasm_bindgen(js_name = sceneryTexturePaths)]
#[must_use]
pub fn scenery_texture_paths() -> Vec<String> {
    mmorpg_client::nature::site_textures()
        .into_iter()
        .map(str::to_owned)
        .collect()
}

/// Hands over a fetched scenery image with the mip levels [`texture_mips`] made of it.
#[wasm_bindgen(js_name = provideBundleTexture)]
pub fn provide_bundle_texture(path: &str, bytes: Vec<u8>, mips: Vec<u8>) {
    bundled::provide_texture(path, bytes, mips);
}

/// Hands over a fetched image of a figure or building with the mip levels [`filtered_texture_mips`] made of it.
#[wasm_bindgen(js_name = provideUnitTexture)]
pub fn provide_unit_texture(path: &str, bytes: Vec<u8>, mips: Vec<u8>) {
    bundled::provide_unit_texture(path, bytes, mips);
}

/// Whether [`wanted_bundle_files`] has paths to report: cheap enough to ask many times a
/// second.
#[wasm_bindgen(js_name = bundleFilesWanted)]
#[must_use]
pub fn bundle_files_wanted() -> bool {
    bundled::any_wanted()
}

/// The unit art files the presentation asked for since the last call, in the order asked
/// (#1470): a figure, an outfit, a garment or a beast a projection shows and the page has not
/// handed over. The page fetches and hands over each, or says it could not
/// ([`bundle_file_unavailable`]); meanwhile its unit is not drawn.
#[wasm_bindgen(js_name = wantedBundleFiles)]
#[must_use]
pub fn wanted_bundle_files() -> Vec<String> {
    bundled::wanted().into_iter().map(str::to_owned).collect()
}

/// The page could not fetch `path`, or dropped its request with the zone it was for: the
/// presentation asks again when art next needs it.
#[wasm_bindgen(js_name = bundleFileUnavailable)]
pub fn bundle_file_unavailable(path: &str) {
    bundled::unavailable(path);
}

/// The bundle files read so far, as site paths: what the entries and frames so far needed.
#[wasm_bindgen(js_name = readBundleFiles)]
#[must_use]
pub fn read_bundle_files() -> Vec<String> {
    bundled::read_paths()
        .into_iter()
        .map(str::to_owned)
        .collect()
}

/// Whether this build presents the world of content `revision`: Greyhaven Vale's, as this build
/// carries it. The page draws any other world (the arena, a scenario) with its WebGL 2 client.
#[wasm_bindgen(js_name = carriesContent)]
#[must_use]
pub fn carries_content(revision: u64) -> bool {
    mmorpg_greyhaven::greyhaven_vale::content().revision() == revision
}

/// What [`WorldRenderer::frame`] reports.
#[wasm_bindgen]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorldState {
    /// No zone is entered: the canvas is clear.
    Empty = 0,
    /// The entered zone's static world is uploading; the canvas is clear.
    Uploading = 1,
    /// The zone is drawn.
    Drawing = 2,
    /// The device is lost and the next one is being created.
    Recovering = 3,
    /// No further device could be created: the page must fall back.
    Failed = 4,
}

fn state(status: &PageStatus, entered: bool) -> WorldState {
    if status.failed.is_some() {
        WorldState::Failed
    } else if status.lost.is_some() {
        WorldState::Recovering
    } else if !entered {
        WorldState::Empty
    } else if status.resident {
        WorldState::Drawing
    } else {
        WorldState::Uploading
    }
}

/// The page's world on one canvas.
#[wasm_bindgen]
pub struct WorldRenderer {
    running: Running,
    entered: bool,
}

#[wasm_bindgen]
impl WorldRenderer {
    /// Creates the WebGPU device on `canvas` and starts the frame loop, drawing nothing yet.
    /// Rejects when the browser has no usable adapter, device or canvas surface, so the page's
    /// backend selection falls through to WebGL 2.
    pub async fn start(canvas: web_sys::HtmlCanvasElement) -> Result<WorldRenderer, JsValue> {
        std::panic::set_hook(Box::new(|info| {
            web_sys::console::error_1(&JsValue::from_str(&info.to_string()));
        }));
        let running = page::start(canvas).await.map_err(js_error)?;
        Ok(Self {
            running,
            entered: false,
        })
    }

    /// Sets the actual fitted figure and camera shown before Enter World.
    #[allow(clippy::too_many_arguments)]
    pub fn preview(
        &self,
        class: u8,
        sex: u8,
        appearance: &[u8],
        headwear: Option<String>,
        yaw: f32,
        fov: f32,
        eye_x: f32,
        eye_y: f32,
        eye_z: f32,
        target_x: f32,
        target_y: f32,
        target_z: f32,
    ) -> Result<(), JsValue> {
        let choice = mmorpg_core::ClassChoice {
            class: mmorpg_core::PlayerClass::from_code(class)
                .ok_or_else(|| js_error("unknown class"))?,
            sex: mmorpg_core::Sex::from_code(sex).ok_or_else(|| js_error("unknown sex"))?,
        };
        let look = if appearance.is_empty() {
            None
        } else {
            Some(
                mmorpg_protocol::decode_appearance_bytes(appearance)
                    .map_err(js_error)?
                    .view(),
            )
        };
        let view = CameraView {
            field_of_view_degrees: fov,
            eye: [eye_x, eye_y, eye_z],
            target: [target_x, target_y, target_z],
        };
        self.running
            .with(|world, _| world.preview(choice, look, headwear.as_deref(), yaw, view))
            .map_err(js_error)
    }

    #[wasm_bindgen(js_name = hidePreview)]
    pub fn hide_preview(&self) {
        self.running.with(|world, _| world.hide_preview());
    }

    /// The stage is drawing only after its fitted figure was rendered.
    #[wasm_bindgen(js_name = previewState)]
    pub fn preview_state(&self) -> WorldState {
        self.running.with(|world, _| {
            let status = world.status();
            if status.failed.is_some() || status.lost.is_some() {
                state(status, false)
            } else if world.preview_ready() {
                WorldState::Drawing
            } else {
                WorldState::Uploading
            }
        })
    }

    /// Presents a projection the page's zone source decoded, as `mmorpg_protocol` encodes one.
    /// The first of a zone builds that zone's scene, which takes seconds; resolves to
    /// whether it did. Throws for content this build does not carry, leaving the world as it was.
    pub fn push(&mut self, projection: &[u8], events: Option<Vec<f64>>) -> Result<bool, JsValue> {
        let snapshot = mmorpg_protocol::decode_complete_snapshot(projection).map_err(js_error)?;
        let built = self
            .running
            .with(|world, _| {
                world.push(
                    snapshot,
                    mmorpg_client_model::solo_combat::PresentedCombatEvents::from_components(
                        events.as_deref().unwrap_or_default(),
                    ),
                )
            })
            .map_err(js_error)?;
        self.entered = true;
        Ok(built)
    }

    #[wasm_bindgen(js_name = seedGrids)]
    pub fn seed_grids(&self, bytes: Vec<u8>) {
        self.running.with(|world, _| world.seed_grids(bytes));
    }

    #[wasm_bindgen(js_name=seedScene)]
    pub fn seed_scene(&self, bytes: Vec<u8>) {
        self.running.with(|world, _| world.seed_scene(bytes));
    }

    /// Prepares the selected character's scoped preview, asking for its worn art immediately.
    pub fn warm(&self, projection: &[u8]) -> Result<(), JsValue> {
        let snapshot = mmorpg_protocol::decode_complete_snapshot(projection).map_err(js_error)?;
        self.running
            .with(|world, _| world.warm(snapshot))
            .map_err(js_error)
    }

    /// Runs one piece of the warm-up, which may block for a second or two. Resolves to whether
    /// another call has more to do. Throws when the zone cannot be prepared here; entering it
    /// then does the work, as without a warm-up.
    #[wasm_bindgen(js_name = warmStep)]
    pub fn warm_step(&self) -> Result<bool, JsValue> {
        self.running
            .with(|world, _| world.warm_step())
            .map_err(js_error)
    }

    /// The zone source restored its connection: later projections do not blend with old ones.
    pub fn reset(&self) {
        self.running.with(|world, _| world.reset());
    }

    /// Leaves the zone; the canvas clears.
    pub fn leave(&mut self) {
        self.entered = false;
        self.running.with(|world, _| world.leave());
    }

    /// Cosmetic feedback from the page's current local prediction.
    #[wasm_bindgen(js_name = predictCombat)]
    pub fn predict_combat(&mut self, values: &[f64]) {
        self.running.with(|world, _| world.predict_combat(values));
    }

    /// The next animation frame's camera (metres, degrees) and optional predicted viewer pose.
    pub fn frame(
        &self,
        eye_x: f32,
        eye_y: f32,
        eye_z: f32,
        target_x: f32,
        target_y: f32,
        target_z: f32,
        field_of_view_degrees: f32,
        own_body: &[f64],
    ) -> WorldState {
        self.running.with(|world, _| {
            world.set_view(
                CameraView {
                    field_of_view_degrees,
                    eye: [eye_x, eye_y, eye_z],
                    target: [target_x, target_y, target_z],
                },
                own_body,
            );
            state(world.status(), self.entered)
        })
    }

    #[wasm_bindgen(js_name = setReducedMotion)]
    pub fn set_reduced_motion(&self, reduced: bool) {
        self.running
            .with(|world, _| world.set_reduced_motion(reduced));
    }

    /// Review only (#1530): hides or shows the water effects (render-engine#229), so one build
    /// shoots the water before and after them.
    #[wasm_bindgen(js_name = setWaterEffects)]
    pub fn set_water_effects(&self, shown: bool) {
        self.running.with(|world, _| world.set_water_effects(shown));
    }

    /// Review only (#1698): hides or shows the ambient occlusion, bloom, the fog's sun glow and
    /// the ambient life, so one build shoots the world before and after them.
    #[wasm_bindgen(js_name = setRenderEffects)]
    pub fn set_render_effects(&self, shown: bool) {
        self.running
            .with(|world, _| world.set_render_effects(shown));
    }

    /// Review only (#1705): hides or shows the foliage wind, backlit leaves, alpha-to-coverage,
    /// kept back-face normals and colour grade, so one build shoots the world before and after.
    #[wasm_bindgen(js_name = setFoliageEffects)]
    pub fn set_foliage_effects(&self, shown: bool) {
        self.running
            .with(|world, _| world.set_foliage_effects(shown));
    }

    /// Review only (#1530): draws the sky and lights at `hour` instead of the zone's, as the
    /// WebGL 2 page's presentation time does; NaN follows the zone again.
    #[wasm_bindgen(js_name = setReviewHour)]
    pub fn set_review_hour(&self, hour: f32) {
        self.running
            .with(|world, _| world.set_review_hour(Some(hour)));
    }

    /// Review only (#1306): draws this weather at full strength (`rain.heavy`, `clear`) instead of
    /// the zone's; `undefined` or an unknown name follows the zone again.
    #[wasm_bindgen(js_name = setReviewWeather)]
    pub fn set_review_weather(&self, name: Option<String>) {
        self.running.with(|world, _| world.set_review_weather(name));
    }

    #[wasm_bindgen(js_name = setTrainingGeometry)]
    pub fn set_training_geometry(&self, shown: bool) {
        self.running
            .with(|world, _| world.set_training_geometry(shown));
    }

    /// The viewer's headwear style as the page's look names it (`wayfarer-hood`, `class`);
    /// `undefined` wears none. Throws for a style the presentation does not know, keeping
    /// what the viewer wore.
    #[wasm_bindgen(js_name = setHeadwear)]
    pub fn set_headwear(&self, headwear: Option<String>) -> Result<(), JsValue> {
        self.running
            .with(|world, _| world.set_headwear(headwear))
            .map_err(js_error)
    }

    /// The page's graphics settings (#1383): the preset and world detail (`low`, `medium` or
    /// `high`), the render scale (a share of the canvas, or 0 for dynamic) and whether the
    /// world anti-aliases temporally instead of by 4× MSAA (#1791). Throws for a preset name it
    /// does not know, keeping the settings it had.
    #[wasm_bindgen(js_name = setGraphicsQuality)]
    pub fn set_graphics_quality(
        &self,
        preset: &str,
        world_detail: &str,
        render_scale: f32,
        temporal_anti_aliasing: bool,
    ) -> Result<(), JsValue> {
        use mmorpg_client::graphics::{
            RenderScale,
            page::{GraphicsQuality, PageQuality},
        };
        let named = |name: &str| {
            GraphicsQuality::from_name(name)
                .ok_or_else(|| JsValue::from_str(&format!("unknown graphics preset {name}")))
        };
        let quality = PageQuality {
            preset: named(preset)?,
            world_detail: named(world_detail)?,
            render_scale: if render_scale > 0. {
                RenderScale::Fixed(render_scale)
            } else {
                RenderScale::Auto
            },
            temporal_anti_aliasing,
        };
        self.running.with(|world, _| world.set_quality(quality));
        Ok(())
    }

    /// The open loot window and the NPC the viewer talks to, which their units turn to.
    #[wasm_bindgen(js_name = setInteraction)]
    pub fn set_interaction(&self, loot_window: bool, npc: Option<u32>) {
        self.running
            .with(|world, _| world.set_interaction(loot_window, npc));
    }

    /// Where the player's held placed spell points and its radius, `[x, y, z, radius]` in zone
    /// units; empty once it is let go.
    #[wasm_bindgen(js_name = setPlacing)]
    pub fn set_placing(&self, placing: &[i32]) {
        self.running.with(|world, _| world.set_placing(placing));
    }

    /// The object the Interact prompt names (#1649), as `interactPrompt`'s `cue` words; empty
    /// hides its ring.
    #[wasm_bindgen(js_name = setInteractionCue)]
    pub fn set_interaction_cue(&self, words: &[i32]) {
        self.running
            .with(|world, _| world.set_interaction_cue(words));
    }

    /// The unit or door under a canvas point (physical pixels from the top left) in the last
    /// drawn frame, as the page keys them (`creature:108`, `door:3`); `undefined` over none.
    pub fn pick(&self, x: f64, y: f64, pixel_ratio: f64) -> Result<Option<String>, JsValue> {
        let picked = self
            .running
            .with(|world, device| match device {
                Some((_, state)) => world.pick(state, [x, y], pixel_ratio),
                None => Ok(None),
            })
            .map_err(js_error)?;
        Ok(picked.map(|picked| match picked {
            Picked::Unit(EntityRef::Player(id)) => format!("player:{id}"),
            Picked::Unit(EntityRef::Creature(id)) => format!("creature:{}", id.get()),
            Picked::Unit(EntityRef::Npc(id)) => format!("npc:{}", id.get()),
            Picked::Unit(EntityRef::Minion(id)) => format!("minion:{}", id.get()),
            Picked::Door(id) => format!("door:{}", id.get()),
        }))
    }

    /// The renderer's counters as JSON, for the debug overlay and acceptance scripts; never a
    /// frame's hot path.
    #[must_use]
    pub fn report(&self) -> String {
        self.running.with(|world, live| {
            let status = world.status();
            let (gpu_errors, last_gpu_error) = live.map_or((0, None), |(gpu, _)| gpu.errors());
            serde_json::json!({
                "state": state(status, self.entered) as u8,
                "generation": status.generation,
                "frames": status.frames,
                "draws": status.draws,
                "combatMarkDraws": status.combat_mark_draws,
                "shadowDraws": status.shadow_draws,
                "triangles": status.triangles,
                "shadowTriangles": status.shadow_triangles,
                "buildMs": status.build_ms,
                "renderMs": status.render_ms,
                "entry": {
                    "presentationMs": status.entry.presentation_ms,
                    "uploadBuildMs": status.entry.upload_build_ms,
                    "uploadMs": status.entry.upload_ms,
                    "uploadFrames": status.entry.upload_frames,
                    "warm": { "state": status.warm.state, "ms": status.warm.ms, "longestMs": status.warm.longest_ms, "longestPiece": status.warm.longest_piece, "viewerDecodeMs": status.warm.viewer_decode_ms, "pieces": status.warm.pieces },
                },
                "frameErrors": status.frame_errors,
                "lastFrameError": status.last_frame_error,
                "gpuErrors": gpu_errors,
                "lastGpuError": last_gpu_error,
                "lost": status.lost,
                "failed": status.failed,
                // Unit art still to come (#1470): kinds not decoded and units not drawn yet.
                "pendingArt": world.pending_art(),
                "trainingGeometry": world.training_geometry_drawn(),
                // The graphics settings in effect (#1383).
                "quality": world.quality().preset.name(),
                "worldDetail": world.quality().world_detail.name(),
                "shadows": status.shadows,
                "degradations": status.degradations,
                "renderScale": status.render_scale,
                // Kit pipelines still compiling in the background (#1758).
                "pipelinesCompiling": status.pipelines_compiling,
            })
            .to_string()
        })
    }

    /// Loses the device as a GPU reset would, for acceptance of the recovery.
    #[wasm_bindgen(js_name = loseDevice)]
    pub fn lose_device(&self) {
        page::lose_device(&self.running);
    }

    /// Stops the loop and releases the device; the canvas keeps its last frame.
    pub fn stop(&self) {
        self.running.stop();
    }
}
