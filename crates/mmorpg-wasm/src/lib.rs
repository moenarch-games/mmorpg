//! WebAssembly adapter for the GitHub Pages demo ([ADR 0002]).
//!
//! The browser runs the shared `mmorpg-core` zone simulation as a **local
//! single-player zone host**, like a listen server: [`LocalZone`] builds the
//! same `ZoneSimulation` and content revision as `mmorpg-zone-host`, accepts
//! `mmorpg-protocol` command bytes with increasing sequences, advances fixed
//! `TICK_HZ` ticks, and returns only encoded player-scoped projections, which the
//! browser decodes like a network source's, through [`wire`]: the
//! `mmorpg-protocol` decoder and command encoder exported to JavaScript.
//! There is no handoff or shared world here. Characters persist through the
//! same `mmorpg-characters` record and lease contract as zone hosts, over
//! the page's [`CharacterEntries`] (the browser keeps them in `localStorage`).
//!
//! This crate is a thin adapter: gameplay rules live in `mmorpg-core`, wire
//! formats in `mmorpg-protocol`. The static scenery export lives in
//! [`scenery`](mod@scenery), the content catalog (creature, NPC and area names by ID) in
//! [`catalog`]. Everything testable is plain Rust in [`host`], [`scenery`](mod@scenery)
//! and [`catalog`]; the `#[wasm_bindgen]` items below only translate types.
//!
//! The workspace `unsafe_code = "forbid"` lint applies unchanged: the code
//! `wasm-bindgen` 0.2.129 generates compiles under it, so this crate needs no
//! lint exception.
//!
//! [ADR 0002]: https://github.com/moenarch-games/mmorpg/blob/main/docs/adr/0002-browser-embeds-zone-simulation.md
#![forbid(unsafe_code)]

pub use mmorpg_local_host::{
    action_lab, host, lab_diagnostics, lab_experiment, lab_promotion, sandbox, sandbox_analysis,
    sandbox_recording, scenario,
};
pub mod account;
pub mod arena_presentation;
pub mod assets;
pub mod camera;
pub mod catalog;
pub mod client_model;
pub mod constants;
#[cfg(feature = "dev-content")]
pub mod dev_content;
pub mod fight;
pub mod front_end;
pub mod garments;
pub mod hitboxes;
pub mod hud_layout;
pub mod load_graph;
pub mod nameplates;
pub mod page_frame;
pub mod panels;
pub mod party;
pub mod projections;
pub mod scenery;
pub mod shared_presentation;
pub mod static_scene;
pub mod texts;
pub mod unit_layout;
pub mod units;
pub mod wire;
pub mod world_map;

pub use mmorpg_character_wasm::{
    CharacterEntries, appearance_from_save, committed_appearance, committed_area, committed_level,
    committed_physique, creator_model, customize_appearance, customize_physique, face_detail_of,
    face_editor_options, face_look, migrate_saved_look, physique_model, random_appearance,
};
use mmorpg_character_wasm::{appearance, character_id, physique, store};
use mmorpg_characters::LeaseHolder;
use mmorpg_core::{ClassChoice, PlayerClass, Sex};
use tsify::Tsify as _;
use wasm_bindgen::prelude::{JsError, JsValue, wasm_bindgen};

use crate::host::{LOCAL_ZONE_ID, LocalZoneHost, SubmitOutcome};
use crate::scenario::Scenario;

/// Makes Greyhaven the module's game when it is instantiated (#1633). Its ruleset is built on the
/// first read of a rule, after the dev build's edited tuning files are installed.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen(start)]
fn start() {
    mmorpg_greyhaven::install();
}

/// Installs the site's nature dressing before deriving the static scene.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen(js_name = seedNatureDressing)]
pub fn seed_nature_dressing(bytes: &[u8]) -> Result<(), JsError> {
    mmorpg_presentation::world_dressing::seed_nature(bytes).map_err(|error| JsError::new(&error))
}

/// The authoritative simulation rate (`mmorpg_core::TICK_HZ`) the local host
/// advances at; the browser's `TICK_HZ` must equal it.
#[wasm_bindgen(js_name = tickHz)]
#[must_use]
pub fn tick_hz() -> u16 {
    mmorpg_core::TICK_HZ
}

/// The off hand's socket for an item the main hand holds on `socket` (#1718,
/// `units::grip::offhand_socket`), or undefined for a one-handed socket.
#[wasm_bindgen(js_name = offhandSocket)]
#[must_use]
pub fn offhand_socket(socket: &str) -> Option<String> {
    mmorpg_presentation::units::grip::offhand_socket(socket).map(str::to_owned)
}

/// The shared two-handed grip fit (#1718, `units::grip::offhand_fit`), over the browser
/// provider's already mixed pose: six frames (the left arm's parent, upper arm, forearm and
/// hand, the held item's grip frame in model space and the off hand's socket in the hand's
/// frame), each position + quaternion; the item's off-hand point; the pelvis, chest and neck
/// positions; and how firmly the off hand holds. The left upper arm's, forearm's and hand's
/// local quaternions, or none.
#[wasm_bindgen(js_name = offhandArmPose)]
pub fn offhand_arm_pose(
    frames: &[f64],
    point: &[f64],
    trunk: &[f64],
    weight: f32,
) -> Result<Vec<f64>, JsError> {
    use mmorpg_presentation::units::{grip, kit::Frame};
    if frames.len() != 42
        || point.len() != 3
        || trunk.len() != 9
        || frames
            .iter()
            .chain(point)
            .chain(trunk)
            .any(|value| !value.is_finite())
        || !weight.is_finite()
    {
        return Err(JsError::new(
            "a grip needs six finite frames, a point and the trunk's three joints",
        ));
    }
    let frame = |i: usize| Frame {
        p: [frames[i], frames[i + 1], frames[i + 2]],
        q: [frames[i + 3], frames[i + 4], frames[i + 5], frames[i + 6]],
    };
    let joint = |i: usize| [trunk[i], trunk[i + 1], trunk[i + 2]];
    let trunk = grip::trunk([joint(0), joint(3), joint(6)]);
    Ok(grip::offhand_fit(
        [frame(0), frame(7), frame(14), frame(21)],
        frame(28),
        [point[0], point[1], point[2]],
        frame(35),
        &trunk,
        weight,
    )
    .map_or_else(Vec::new, |rotations| {
        rotations.into_iter().flatten().collect()
    }))
}

/// The body surface's joints (#1718 slice 2b, `units::surface`): `body` the segments' ends,
/// `shell` the joints whose vertices measure the clothes, as JSON.
#[wasm_bindgen(js_name = surfaceJoints)]
#[must_use]
pub fn surface_joints() -> String {
    use mmorpg_presentation::units::surface::{BODY_JOINTS, SHELL_JOINTS};
    serde_json::json!({ "body": BODY_JOINTS, "shell": SHELL_JOINTS }).to_string()
}

/// Whether an item on `socket` rides the body's surface (#1718 slice 2b, `surface::on_surface`).
#[wasm_bindgen(js_name = onBodySurface)]
#[must_use]
pub fn on_body_surface(socket: &str) -> bool {
    mmorpg_presentation::units::surface::on_surface(socket)
}

/// The body surface of a figure (#1718 slice 2b) from its body joints (`surfaceJoints().body`,
/// seven positions) and its clothes' reach (`garmentShell`, or empty for a bare body).
fn surface_body(
    joints: &[f64],
    shell: &[f64],
) -> Result<mmorpg_presentation::units::surface::Body, JsError> {
    use mmorpg_presentation::units::surface::{SHELL_BINS, body};
    if joints.len() != 21 || joints.iter().chain(shell).any(|value| !value.is_finite()) {
        return Err(JsError::new("a body needs seven finite joints"));
    }
    let bare = body(std::array::from_fn(|i| {
        [joints[i * 3], joints[i * 3 + 1], joints[i * 3 + 2]]
    }));
    if shell.len() != 4 * SHELL_BINS {
        return Ok(bare);
    }
    Ok(bare.dressed(&std::array::from_fn(|segment| {
        std::array::from_fn(|bin| shell[segment * SHELL_BINS + bin])
    })))
}

/// Triples of a flat list as points.
fn points_of(flat: &[f64]) -> Vec<[f64; 3]> {
    flat.as_chunks::<3>().0.to_vec()
}

/// How far a dressed figure's clothes reach over its body (#1718 slice 2b, `surface::shell`):
/// its body joints and its trunk and thigh vertices (`surfaceJoints().shell`) in its rest pose,
/// model space. Per segment and stretch, flat.
#[wasm_bindgen(js_name = garmentShell)]
pub fn garment_shell(joints: &[f64], points: &[f64]) -> Result<Vec<f64>, JsError> {
    let bare = surface_body(joints, &[])?;
    Ok(
        mmorpg_presentation::units::surface::shell(&bare, &points_of(points))
            .into_iter()
            .flatten()
            .collect(),
    )
}

/// An item's place (column-major matrix in its joint's frame) seated on the body (#1718 slice
/// 2b, `surface::seat_place`): the joint's model-space matrix at rest, the item's vertices in the
/// place's frame, the figure's body joints at rest, its clothes' reach, its trunk and thigh
/// vertices at rest (`surfaceJoints().shell`, flat) and, for a long item stowed across the back,
/// the right hip's and left shoulder's positions at rest (six values, else none). The place as
/// it is when nothing seats it.
#[wasm_bindgen(js_name = seatPlace)]
pub fn seat_place(
    place: &[f64],
    joint: &[f64],
    points: &[f64],
    joints: &[f64],
    shell: &[f64],
    contact: &[f64],
    diagonal: &[f64],
) -> Result<Vec<f64>, JsError> {
    use mmorpg_presentation::units::surface;
    let (Ok(place), Ok(joint)) = (<[f64; 16]>::try_from(place), <[f64; 16]>::try_from(joint))
    else {
        return Err(JsError::new("a place and a joint are 4×4 matrices"));
    };
    let body = surface_body(joints, shell)?;
    let contact = points_of(contact);
    let seating = surface::Seating {
        body: &body,
        contact: &contact,
        diagonal: (diagonal.len() == 6).then(|| {
            (
                [diagonal[0], diagonal[1], diagonal[2]],
                [diagonal[3], diagonal[4], diagonal[5]],
            )
        }),
    };
    let seated = surface::seat_place(&place, &joint, &points_of(points), &seating);
    Ok(seated.to_vec())
}

/// The shared clearing of a book on the relaxed left hand (#1718 slice 2b,
/// `surface::clear_fit`), over the browser provider's already mixed pose: four frames (the left
/// arm's parent, upper arm, forearm and hand), each position + quaternion; the book's vertices in
/// model space; the figure's body joints now and its clothes' reach; how firmly the hand holds the
/// book. The left upper arm's, forearm's and hand's local quaternions, or none.
#[wasm_bindgen(js_name = clearArmPose)]
pub fn clear_arm_pose(
    frames: &[f64],
    points: &[f64],
    joints: &[f64],
    shell: &[f64],
    weight: f32,
) -> Result<Vec<f64>, JsError> {
    use mmorpg_presentation::units::{kit::Frame, surface};
    if frames.len() != 28 || frames.iter().chain(points).any(|value| !value.is_finite()) {
        return Err(JsError::new("a clearing needs four finite frames"));
    }
    let body = surface_body(joints, shell)?;
    let frame = |i: usize| Frame {
        p: [frames[i], frames[i + 1], frames[i + 2]],
        q: [frames[i + 3], frames[i + 4], frames[i + 5], frames[i + 6]],
    };
    Ok(surface::clear_fit(
        [frame(0), frame(7), frame(14), frame(21)],
        &points_of(points),
        &body,
        weight,
    )
    .map_or_else(Vec::new, |rotations| {
        rotations.into_iter().flatten().collect()
    }))
}

/// Where and when the selected character's next local entry is expected to start (#855), so the
/// selection screen can prepare that view before Enter World: `[x, feetY, z, centreY]` in core
/// units, the facing in radians and the zone tick of its first projection. A character stored in
/// the local zone enters at its committed location, any other at the first spawn slot; the tick
/// is the saved world's (`checkpoint`), or a fresh zone's (0) without a usable one. Presentation
/// only: the zone decides where the character enters.
#[wasm_bindgen(js_name = entryPreview)]
pub fn entry_preview(
    entries: &CharacterEntries,
    character: &str,
    checkpoint: Option<Vec<u8>>,
) -> Result<Vec<f64>, JsError> {
    let id = character_id(character)?;
    let committed = store(entries)
        .committed(&id)
        .map_err(|error| JsError::new(&error.to_string()))?;
    let stored = committed
        .map(|committed| committed.record.location)
        .filter(|location| location.zone_id == LOCAL_ZONE_ID);
    let (feet, facing) = match stored {
        Some(location) => {
            let [x, y, z] = location.position;
            (
                [x, y - mmorpg_core::PLAYER_HALF_EXTENTS_UNITS[1], z],
                location.facing,
            )
        }
        None => (
            mmorpg_greyhaven::greyhaven_vale::SPAWN_GRID
                .feet(0)
                .unwrap_or([0, 0, 0]),
            0,
        ),
    };
    let tick = checkpoint
        .and_then(|bytes| mmorpg_protocol::decode_upgradable_canonical_snapshot(&bytes).ok())
        .map_or(0, |snapshot| snapshot.tick);
    #[expect(
        clippy::cast_precision_loss,
        reason = "a zone tick stays far below 2^53"
    )]
    let tick = tick as f64;
    Ok(vec![
        f64::from(feet[0]),
        f64::from(feet[1]),
        f64::from(feet[2]),
        f64::from(feet[1] + mmorpg_core::PLAYER_HALF_EXTENTS_UNITS[1]),
        f64::from(facing) / 65_536.0 * std::f64::consts::TAU,
        tick,
    ])
}

/// A read-only preview of the selected local character's entry. Resume a throwaway copy of
/// the world and admit the saved record there, so the renderer receives the same scoped view
/// (equipment, look and nearby units included) without taking a lease or writing storage.
#[wasm_bindgen(js_name = entryProjection)]
pub fn entry_projection(
    entries: &CharacterEntries,
    character: &str,
    class: u8,
    sex: u8,
    checkpoint: Option<Vec<u8>>,
    look: Option<Vec<u8>>,
    physique_values: Option<Vec<u16>>,
) -> Result<Vec<u8>, JsError> {
    let id = character_id(character)?;
    let saved = store(entries)
        .committed(&id)
        .map_err(|error| JsError::new(&error.to_string()))?;
    let choice = PlayerClass::from_code(class)
        .zip(Sex::from_code(sex))
        .map(|(class, sex)| ClassChoice { class, sex })
        .ok_or_else(|| JsError::new("invalid preview class"))?;
    let look = match look {
        Some(bytes) => appearance(&bytes)?,
        None => mmorpg_core::Appearance::DEFAULT.with_physique(
            physique_values
                .as_deref()
                .map(physique)
                .transpose()?
                .unwrap_or(mmorpg_core::Physique::NEUTRAL),
        ),
    };
    host::LocalZoneHost::entry_preview(
        checkpoint.as_deref(),
        saved.map(|saved| saved.record),
        choice,
        look,
    )
    .map_err(js_error)
}

/// The `combat-sounds` bundle's SoundManifest JSON with mmorpg's cues and distance curve
/// added, the same manifest the native client plays (#447).
#[wasm_bindgen(js_name = soundManifest)]
pub fn sound_manifest(bundle: &str) -> Result<String, JsError> {
    mmorpg_presentation::audio::sound_manifest(bundle).map_err(|error| JsError::new(&error))
}

/// The sway chains (Atlas 6.6.39) an appearance JSON declares on its hair, beards and outfits:
/// a JSON array of `{ joints, limit }` with `limit` in radians, shared with the native client.
#[wasm_bindgen(js_name = declaredChains)]
pub fn declared_chains(appearance: &str) -> Result<String, JsError> {
    let appearance: serde_json::Value = serde_json::from_str(appearance)?;
    let chains: Vec<_> = mmorpg_presentation::units::sway::chains_of(&[&appearance])
        .into_iter()
        .map(|chain| serde_json::json!({ "joints": chain.joints, "limit": chain.limit }))
        .collect();
    Ok(serde_json::Value::Array(chains).to_string())
}

/// The `humanoid-appearance` JSON the Ranger figure `character` draws from (#39, #493): the
/// bundle's own, with the game's humanoid enemy presets beside the male figure's, the presets
/// the native client draws too. `kit` is the Redbrand kit's descriptor JSON when it was fetched
/// (#675): its outfit joins the male's and dresses the bandits. `hair_kit` is the hair kit's
/// descriptor JSON when it was fetched (#677): its pieces are the male's hair and beards.
/// `textured` is the textured hair kit's descriptor JSON when it was fetched (#1373): its styles
/// fitted to the figure's head join its hair.
#[wasm_bindgen(js_name = figureAppearance)]
pub fn figure_appearance(
    character: &str,
    appearance: &str,
    kit: Option<String>,
    hair_kit: Option<String>,
    textured: Option<String>,
) -> Result<String, JsError> {
    use mmorpg_presentation::units::imported::Figure;
    // The generic bodies (#1332) take the same hair kit as the Ranger figures.
    let figure = Figure::of_character(character)
        .or_else(|| Figure::of_body(character))
        .ok_or_else(|| JsError::new(&format!("no Ranger figure {character}")))?;
    let appearance: serde_json::Value = serde_json::from_str(appearance)?;
    let kit: Option<serde_json::Value> = kit.as_deref().map(serde_json::from_str).transpose()?;
    let hair_kit: Option<serde_json::Value> =
        hair_kit.as_deref().map(serde_json::from_str).transpose()?;
    let textured: Option<serde_json::Value> =
        textured.as_deref().map(serde_json::from_str).transpose()?;
    Ok(mmorpg_presentation::units::presets::figure_appearance(
        figure,
        &appearance,
        kit.as_ref(),
        hair_kit.as_ref(),
        textured.as_ref(),
    )
    .to_string())
}

/// A unit's own seeded variation of the preset `id` (asset-tooling #380) over `appearance`
/// (with the enemy presets), as preset JSON: the same man the native client draws for that seed.
#[wasm_bindgen(js_name = varyPreset)]
pub fn vary_preset(appearance: &str, id: &str, seed: u32) -> Result<String, JsError> {
    let appearance: serde_json::Value = serde_json::from_str(appearance)?;
    mmorpg_presentation::units::presets::vary_preset(&appearance, id, seed)
        .map(|preset| preset.to_string())
        .ok_or_else(|| JsError::new(&format!("the Ranger bundle has no preset {id}")))
}

/// Per shared loadout name, the bundle items it wears and their sockets (`Loadout::attachments`,
/// #1012), as JSON `{"sword-and-shield": [{"key": "equipment.sword.arming", "socket":
/// "hand_r.weapon"}, …], …}`: the one table both clients attach from.
#[wasm_bindgen(js_name = loadoutAttachments)]
#[must_use]
pub fn loadout_attachments() -> String {
    use mmorpg_presentation::units::imported::Loadout;
    use strum::VariantArray;
    let table: serde_json::Map<_, _> = Loadout::VARIANTS
        .iter()
        .map(|loadout| {
            let items = loadout
                .attachments()
                .iter()
                .map(|at| serde_json::json!({ "key": at.item, "socket": at.socket }))
                .collect();
            (loadout.name().to_owned(), serde_json::Value::Array(items))
        })
        .collect();
    serde_json::Value::Object(table).to_string()
}

/// Per area, the imported unit models its creature spawns use, and `"residents"` where a named
/// resident (#418) or a humanoid enemy (#39) with an appearance preset stands, as JSON
/// `[{"area": id, "models": ["Wolf", …]}]` in area order (#240).
#[wasm_bindgen(js_name = regionModels)]
pub fn region_models() -> String {
    let content = mmorpg_greyhaven::greyhaven_vale::content();
    let regions: Vec<_> = mmorpg_presentation::load_graph::region_models(
        &content,
        mmorpg_greyhaven::greyhaven_vale::areas(),
    )
    .into_iter()
    .map(|(area, models)| serde_json::json!({ "area": area, "models": models }))
    .collect();
    serde_json::Value::Array(regions).to_string()
}

thread_local! {
    /// How far [`LocalZone::prepare_hosted_physics_step`] has prepared the hosted content.
    static HOSTED_PREWARM: std::cell::RefCell<mmorpg_core::CollisionPrewarm> =
        std::cell::RefCell::default();
}

/// The local world built a part at a time (#1919, `host::LocalWorldBuild`): the page steps it
/// in tasks of their own on the way into the world instead of building the zone in one.
#[wasm_bindgen]
pub struct LocalZoneBuild {
    build: host::LocalWorldBuild,
}

#[wasm_bindgen]
impl LocalZoneBuild {
    /// The build of [`LocalZone::with_world_seed`].
    #[wasm_bindgen(js_name = withWorldSeed)]
    pub fn with_world_seed(world_seed: u64) -> Result<LocalZoneBuild, JsError> {
        Ok(Self {
            build: host::LocalWorldBuild::fresh(world_seed).map_err(js_error)?,
        })
    }

    /// The build of [`LocalZone::from_checkpoint`]; throws for bytes of another version or zone.
    #[wasm_bindgen(js_name = fromCheckpoint)]
    pub fn from_checkpoint(bytes: &[u8]) -> Result<LocalZoneBuild, JsError> {
        Ok(Self {
            build: host::LocalWorldBuild::from_checkpoint(bytes).map_err(js_error)?,
        })
    }

    /// Builds up to `colliders` more of the static world; true when only `finish` is left.
    pub fn step(&mut self, colliders: u32) -> Result<bool, JsError> {
        self.build.step(colliders as usize).map_err(js_error)
    }

    /// The built zone; throws as its constructor would.
    pub fn finish(self) -> Result<LocalZone, JsError> {
        Ok(LocalZone {
            host: self.build.finish().map_err(js_error)?,
            scenario_player: None,
        })
    }
}

/// The local zone host as seen from JavaScript. Errors surface as exceptions
/// only for malformed input or misuse (unknown player, sequence 0); a stale
/// sequence is a normal `false` result.
#[wasm_bindgen]
pub struct LocalZone {
    host: LocalZoneHost,
    scenario_player: Option<u32>,
}

#[wasm_bindgen]
impl LocalZone {
    /// A fresh zone at tick 0, hosting zone 1 with the hosted content revision.
    #[wasm_bindgen(constructor)]
    pub fn new() -> Result<LocalZone, JsError> {
        Ok(Self {
            host: LocalZoneHost::new().map_err(js_error)?,
            scenario_player: None,
        })
    }

    /// A fresh world like [`LocalZone::new`] whose rolls also derive from `world_seed`
    /// (#1111), which the page draws for each new world; its checkpoints keep it.
    #[wasm_bindgen(js_name = withWorldSeed)]
    pub fn with_world_seed(world_seed: u64) -> Result<LocalZone, JsError> {
        Ok(Self {
            host: LocalZoneHost::with_world_seed(world_seed).map_err(js_error)?,
            scenario_player: None,
        })
    }

    /// The content revision a fresh zone hosts, without building one and its physics (#855).
    #[wasm_bindgen(js_name = hostedContentRevision)]
    #[must_use]
    pub fn hosted_content_revision() -> u64 {
        host::hosted_content().revision()
    }

    /// The hosted content's costly base parts and compiled definitions, for another instance of
    /// this build (#855).
    #[wasm_bindgen(js_name = hostedContentSeed)]
    #[must_use]
    pub fn hosted_content_seed() -> Vec<i32> {
        host::hosted_content_seed()
    }

    /// Seeds the hosted content's base parts and compiled definitions from
    /// [`LocalZone::hosted_content_seed`] of this same build, before anything built them; false
    /// when it came too late or does not fit (#855).
    #[wasm_bindgen(js_name = seedHostedContent)]
    #[must_use]
    pub fn seed_hosted_content(seed: &[i32]) -> bool {
        host::seed_hosted_content(seed)
    }

    /// Prepares the next part of the hosted content's collision (#855, #1919): the terrain's
    /// heightfields first, then about `budget` triangles of its meshes and rocks, so the local
    /// zone joined later admits them rather than preparing them on the way into the world.
    /// Returns whether everything is prepared; call again until it is.
    #[wasm_bindgen(js_name = prepareHostedPhysicsStep)]
    pub fn prepare_hosted_physics_step(budget: u32) -> Result<bool, JsError> {
        HOSTED_PREWARM.with(|prewarm| {
            prewarm
                .borrow_mut()
                .step(&host::hosted_content(), budget as usize)
                .map_err(|error| JsError::new(&error.to_string()))
        })
    }

    /// The saved world of [`LocalZone::checkpoint`], resumed at its tick
    /// without players; throws for bytes of another version or content.
    #[wasm_bindgen(js_name = fromCheckpoint)]
    pub fn from_checkpoint(bytes: &[u8]) -> Result<LocalZone, JsError> {
        Ok(Self {
            host: LocalZoneHost::from_world_checkpoint(bytes).map_err(js_error)?,
            scenario_player: None,
        })
    }

    /// A fresh world in the named review scenario (#371), `seed` mixed into
    /// its RNG; throws for an unknown name. Its ephemeral character is
    /// already in: [`LocalZone::scenario_player`]. Nothing is stored.
    #[wasm_bindgen(js_name = forScenario)]
    pub fn for_scenario(name: &str, seed: u64) -> Result<LocalZone, JsError> {
        let scenario = Scenario::from_name(name)
            .ok_or_else(|| JsError::new(&format!("unknown scenario {name:?}")))?;
        let (host, player) = LocalZoneHost::scenario(scenario, seed).map_err(js_error)?;
        Ok(Self {
            host,
            scenario_player: Some(player),
        })
    }

    /// A fresh Battle Royale practice arena (#550) with a maximum-level ephemeral character of
    /// `class` and `sex` (as in [`LocalZone::enter`]) wearing `equipment` (six catalog item IDs,
    /// 0 for an empty slot). Throws for an illegal build. The character is
    /// [`LocalZone::scenario_player`]; nothing is stored.
    #[wasm_bindgen(js_name = forPracticeArena)]
    pub fn for_practice_arena(class: u8, sex: u8, equipment: &[u32]) -> Result<LocalZone, JsError> {
        let build = arena_build(class, sex, equipment)?;
        let (host, player) = LocalZoneHost::practice_arena(&build).map_err(js_error)?;
        Ok(Self {
            host,
            scenario_player: Some(player),
        })
    }

    /// A fresh practice arena for a netcode trial (#680): the build of
    /// [`LocalZone::for_practice_arena`] as [`LocalZone::scenario_player`], players may fight, a
    /// sparring partner ([`LocalZone::sparring_partner`]) stands in, and `rewind` turns on the
    /// match's capped hit rewind. Throws for an illegal build; nothing is stored.
    #[wasm_bindgen(js_name = forArenaTrial)]
    pub fn for_arena_trial(
        class: u8,
        sex: u8,
        equipment: &[u32],
        rewind: bool,
    ) -> Result<LocalZone, JsError> {
        let build = arena_build(class, sex, equipment)?;
        let (host, player) = LocalZoneHost::arena_trial(&build, rewind).map_err(js_error)?;
        Ok(Self {
            host,
            scenario_player: Some(player),
        })
    }

    /// The netcode trial's sparring partner (#680), which the page drives; undefined otherwise.
    #[wasm_bindgen(getter, js_name = sparringPartner)]
    pub fn sparring_partner(&self) -> Option<u32> {
        self.host.sparring_partner()
    }

    /// A fresh Action Lab world (#381) with a configured ephemeral character
    /// of `class` at `level` wearing `gear` (`starter`, `standard` or
    /// `none`), `main_hand` replacing its weapon unless 0, and `resource`
    /// (clamped to its maximum) unless undefined. `config`, unless undefined,
    /// is an experimental action graph (#382, `actionLabBaseline()`'s
    /// format) the world runs instead of the production rules. Throws for an
    /// invalid setup or configuration. The character is
    /// [`LocalZone::scenario_player`]; nothing is stored.
    #[wasm_bindgen(js_name = forActionLab)]
    pub fn for_action_lab(
        class: &str,
        level: u8,
        gear: &str,
        #[wasm_bindgen(js_name = mainHand)] main_hand: u32,
        resource: Option<u16>,
        seed: u64,
        config: Option<String>,
        mastery: Option<u8>,
    ) -> Result<LocalZone, JsError> {
        let setup = action_lab::LabSetup::parse(class, level, gear, main_hand, resource)
            .map_err(|error| JsError::new(&error))?
            .with_mastery(mastery.unwrap_or(0));
        let (mut host, player) = LocalZoneHost::action_lab(setup, seed).map_err(js_error)?;
        if let Some(config) = config {
            let graph = lab_experiment::Config::parse(&config)
                .and_then(|config| config.graph())
                .map_err(|error| JsError::new(&error))?;
            host.set_action_graph(graph)
                .map_err(|error| JsError::new(&format!("{error:?}")))?;
        }
        Ok(Self {
            host,
            scenario_player: Some(player),
        })
    }

    /// The player's action graph after the last completed tick, with each
    /// input's arbitration at the next tick, as JSON (#381); undefined for an
    /// unknown player.
    #[wasm_bindgen(js_name = actionInspection)]
    pub fn action_inspection(&self, player: u32) -> Option<String> {
        action_lab::inspection_json(self.host.zone(), player)
    }

    /// The zone's hit geometry for the hitbox debug overlay (#1311): collision bodies, winding
    /// strikes' coverage and creatures' reach, as the hit tests read them.
    #[wasm_bindgen(js_name = hitboxDebug)]
    pub fn hitbox_debug(&self) -> Result<tsify::Ts<hitboxes::HitboxView>, JsError> {
        Ok(hitboxes::view(self.host.zone()).into_ts()?)
    }

    /// The scenario character's player ID; undefined outside a scenario.
    #[wasm_bindgen(getter, js_name = scenarioPlayer)]
    pub fn scenario_player(&self) -> Option<u32> {
        self.scenario_player
    }

    /// The world without its players, to save beside the character records.
    pub fn checkpoint(&self) -> Result<Vec<u8>, JsError> {
        self.host.world_checkpoint().map_err(js_error)
    }

    /// Enters the stored character `character` and returns its player ID.
    /// The page plays zone 1 at `zone_epoch`, which must exceed the epoch of
    /// any earlier page. A never-stored character is created with its class
    /// (0 Warden, 1 Ranger, 2 Arcanist) and sex (0 female, 1 male); a stored
    /// one keeps its own. A never-stored character is created with the optional fixed-point
    /// `physique` (#634), else neutral, or with the whole optional `look` (appearance bytes,
    /// #1371), which takes precedence. Commands start at sequence 1. IDs are never reused.
    pub fn enter(
        &mut self,
        entries: &CharacterEntries,
        character: &str,
        class: u8,
        sex: u8,
        #[wasm_bindgen(js_name = zoneEpoch)] zone_epoch: u64,
        physique: Option<Vec<u16>>,
        look: Option<Vec<u8>>,
    ) -> Result<u32, JsError> {
        let id = character_id(character)?;
        let physique = match physique {
            Some(values) => self::physique(&values)?,
            None => mmorpg_core::Physique::NEUTRAL,
        };
        let look = match look {
            Some(bytes) => appearance(&bytes)?,
            None => mmorpg_core::Appearance::DEFAULT.with_physique(physique),
        };
        let class = PlayerClass::from_code(class)
            .zip(Sex::from_code(sex))
            .map(|(class, sex)| ClassChoice { class, sex })
            .ok_or_else(|| JsError::new("the class choice is invalid"))?;
        let holder = LeaseHolder {
            zone_id: LOCAL_ZONE_ID,
            zone_epoch,
        };
        self.host
            .enter_with_appearance(&mut store(entries), id, class, look, holder)
            .map_err(js_error)
    }

    /// [`migrate_saved_look`] before entering (#1371): a stored character saved before the
    /// durable look takes the page's old save's hair and face once.
    #[wasm_bindgen(js_name = migrateSavedLook)]
    pub fn migrate_saved_look(
        &self,
        entries: &CharacterEntries,
        character: &str,
        look: &[u8],
        #[wasm_bindgen(js_name = zoneEpoch)] zone_epoch: u64,
    ) -> Result<bool, JsError> {
        migrate_saved_look(entries, character, look, zone_epoch)
    }

    /// Commits the player's character; returns the committed revision.
    pub fn save(&mut self, entries: &CharacterEntries, player: u32) -> Result<u64, JsError> {
        self.host
            .save(&mut store(entries), player)
            .map_err(js_error)
    }

    /// Commits and releases the player's character and removes its unit.
    pub fn exit(&mut self, entries: &CharacterEntries, player: u32) -> Result<u64, JsError> {
        self.host
            .exit(&mut store(entries), player)
            .map_err(js_error)
    }

    /// Removes the player's unit. Returns whether it was present.
    pub fn leave(&mut self, player: u32) -> bool {
        self.host.leave(player)
    }

    /// Applies one command-wire-v4 payload. Returns `true` when applied and
    /// `false` when the sequence is stale; throws for malformed bytes.
    pub fn submit(&mut self, player: u32, sequence: u32, command: &[u8]) -> Result<bool, JsError> {
        self.host
            .submit(player, sequence, command)
            .map(|outcome| outcome == SubmitOutcome::Applied)
            .map_err(js_error)
    }

    /// Advances one [`TICK_HZ`](mmorpg_core::TICK_HZ) tick and returns the new tick.
    pub fn tick(&mut self) -> Result<u64, JsError> {
        self.host.tick().map_err(js_error)
    }

    /// The encoded player-visible snapshot addressed to `player`.
    pub fn projection(&self, player: u32) -> Result<Vec<u8>, JsError> {
        self.host.projection(player).map_err(js_error)
    }

    #[wasm_bindgen(js_name = contentRevision)]
    pub fn content_revision(&self) -> u64 {
        self.host.content_revision()
    }

    #[wasm_bindgen(js_name = zoneId)]
    pub fn zone_id(&self) -> u32 {
        self.host.zone_id().get()
    }

    #[wasm_bindgen(js_name = currentTick)]
    pub fn current_tick(&self) -> u64 {
        self.host.current_tick()
    }

    /// The canonical-snapshot digest of the world as 16 hex digits (#382):
    /// a replay that reaches the same digest reproduced the recording.
    #[wasm_bindgen(js_name = canonicalDigest)]
    pub fn canonical_digest(&self) -> Result<String, JsError> {
        lab_experiment::digest(&self.host)
            .map(|digest| format!("{digest:016x}"))
            .map_err(|error| JsError::new(&error))
    }

    /// The combat sandbox's fight (#1783) as JSON: `{format, fight, seed, active, partner}`, the
    /// fight (`mmorpg_local_host::sandbox::Fight`) and the world seed (decimal) build the same
    /// fight again; `active` while a trainee is in the sandbox, `partner` its sparring
    /// partner's player ID.
    #[wasm_bindgen(js_name = sandboxFight)]
    pub fn sandbox_fight(&self) -> String {
        let (fight, seed, active) = self.host.sandbox_fight();
        serde_json::json!({
            "format": sandbox::FIGHT_FORMAT,
            "fight": fight,
            "seed": seed.to_string(),
            "active": active,
            "partner": self.host.sandbox_partner(),
        })
        .to_string()
    }

    /// Sets the sandbox's fight from its JSON; a trainee in the sandbox starts it at once.
    /// Throws for a malformed fight or one the sandbox refuses (an opponent in a wall).
    #[wasm_bindgen(js_name = setSandboxFight)]
    pub fn set_sandbox_fight(&mut self, fight: &str) -> Result<(), JsError> {
        let fight = sandbox::Fight::parse(fight).map_err(|error| JsError::new(&error))?;
        self.host.set_sandbox_fight(fight).map_err(js_error)
    }

    /// The zone's fresh fighters this tick (#1904), in metres: each one's skeleton capsules,
    /// hands, weapon line or lines, shield disc and the lines its limb swept during this tick's
    /// cut. All the page draws a fresh fighter from; undefined outside a fight that plays by
    /// the fresh rules.
    #[wasm_bindgen(js_name = fightSkeletons)]
    pub fn fight_skeletons(&self) -> Result<Option<tsify::Ts<fight::FightSkeletons>>, JsError> {
        Ok(fight::skeletons(self.host.zone())
            .map(|skeletons| skeletons.into_ts())
            .transpose()?)
    }

    /// A fighter's own view of the fresh fighting rules (#1896) as JSON: `{weapon, shield, ranged,
    /// chain, charge, tiers: [{hold, ability, name}], opening, openingTotal, bar: [value, max],
    /// ring, slots: [{ability, name, empowered, empoweredName, cost, cooldown, cooldownTotal,
    /// placed}]}`, ticks and class-bar points; `weapon` is the fight weapon the equipped items
    /// give by its index among `fightWeapons()`, or null for hands that hold none (#1908: no
    /// move begins, and there are no tiers or slots), `shield` whether a shield is carried
    /// beside it, `ring` the placed slot whose ring is held or null, and a tier of a weapon's
    /// own blow has a null `ability`. Undefined outside a fight that plays by them. The local
    /// host reads it from the zone for now; it joins the player projection at the switch.
    #[wasm_bindgen(js_name = fightView)]
    pub fn fight_view(&self, player: u32) -> Option<String> {
        let view = self.host.zone().fight_view(player)?;
        let name = |ability: mmorpg_core::AbilityId| {
            mmorpg_core::ability_by_id(ability).map(|ability| ability.name)
        };
        Some(
            serde_json::json!({
                "weapon": view.arms.weapon.map(mmorpg_core::FightWeapon::index),
                "shield": view.arms.shield,
                "ring": view.ring,
                "ranged": view.ranged,
                "chain": view.chain,
                "charge": view.charge,
                "tiers": view.tiers.iter().map(|&(hold, ability)| serde_json::json!({
                    "hold": hold,
                    // A weapon's own blow names no ability (#1904).
                    "ability": ability.map(mmorpg_core::AbilityId::get),
                    "name": ability.and_then(name),
                })).collect::<Vec<_>>(),
                "opening": view.opening,
                "openingTotal": view.opening_total,
                "bar": view.bar,
                "slots": view.slots.iter().map(|slot| serde_json::json!({
                    "ability": slot.ability.get(),
                    "name": name(slot.ability),
                    "empowered": slot.empowered.map(mmorpg_core::AbilityId::get),
                    "empoweredName": slot.empowered.and_then(name),
                    "cost": slot.cost,
                    "cooldown": slot.cooldown,
                    "cooldownTotal": slot.cooldown_total,
                    "placed": slot.placed,
                })).collect::<Vec<_>>(),
            })
            .to_string(),
        )
    }

    /// The aim a fighting input carries for the centred reticle (#1896): `[yaw, pitch]` (yaw
    /// units) as seen from the fighter, for a camera at `eye` looking toward `toward` (metres).
    /// Undefined outside a fight that plays by the fresh rules.
    #[wasm_bindgen(js_name = fightReticle)]
    pub fn fight_reticle(&self, player: u32, eye: &[f64], toward: &[f64]) -> Option<Vec<i32>> {
        #[allow(clippy::cast_possible_truncation)]
        let units = |point: &[f64]| -> Option<[f32; 3]> {
            match point {
                [x, y, z] => Some([(x * 100.0) as f32, (y * 100.0) as f32, (z * 100.0) as f32]),
                _ => None,
            }
        };
        let aim = self
            .host
            .zone()
            .fight_reticle(player, units(eye)?, units(toward)?)?;
        Some(vec![i32::from(aim.yaw), i32::from(aim.pitch)])
    }

    /// What fighting input `input` (its wire code, `mmorpg_core::FightInput::code`: 0 basic, 1
    /// hold, 4–7 a slot's use, 9–12 a placed slot's press) would aim
    /// at along `yaw` and `pitch` right now, by the zone's own aim rules (#1896), as JSON:
    /// `{unit: {kind, id} | null, ground: [x, y, z] | null, radius}`: the unit a helped aim
    /// picks, and for a placed slot the ground point (units) with its effect's radius.
    /// Undefined outside a fight that plays by the fresh rules, or when the input aims at
    /// nothing in particular.
    #[wasm_bindgen(js_name = fightAim)]
    pub fn fight_aim(&self, player: u32, input: u8, yaw: u16, pitch: i16) -> Option<String> {
        let input = mmorpg_core::FightInput::from_code(input)?;
        let aim = mmorpg_core::FightAim {
            yaw,
            pitch: pitch.clamp(-mmorpg_core::MAX_AIM_PITCH, mmorpg_core::MAX_AIM_PITCH),
        };
        let preview = self.host.zone().fight_aim_preview(player, input, aim)?;
        let ground = preview.ground;
        let unit = preview.unit.map(|unit| {
            let (kind, id) = match unit {
                mmorpg_core::EntityRef::Player(id) => ("player", id),
                mmorpg_core::EntityRef::Creature(id) => ("creature", id.get()),
                mmorpg_core::EntityRef::Npc(id) => ("npc", id.get()),
                mmorpg_core::EntityRef::Minion(id) => ("minion", id.get()),
            };
            serde_json::json!({ "kind": kind, "id": id })
        });
        Some(
            serde_json::json!({
                "unit": unit,
                "ground": ground.map(|(point, _)| point),
                "radius": ground.map_or(0, |(_, radius)| radius),
            })
            .to_string(),
        )
    }

    /// Whether a bot plays the trainee in the sandbox's fight (#1906): the page then submits
    /// [`Self::sandbox_bot_commands`] as the trainee's before each tick and none of the
    /// player's own movement or fighting.
    #[wasm_bindgen(js_name = sandboxBotPlays)]
    #[must_use]
    pub fn sandbox_bot_plays(&self) -> bool {
        self.host.sandbox_bot_plays()
    }

    /// The commands the trainee's bot sends before the coming tick (#1906): each encoded as a
    /// player's command behind one byte of its length, in the order to submit them. Empty when
    /// no bot plays the trainee.
    #[wasm_bindgen(js_name = sandboxBotCommands)]
    #[must_use]
    pub fn sandbox_bot_commands(&mut self) -> Vec<u8> {
        let mut bytes = Vec::new();
        for command in self.host.sandbox_bot_commands() {
            // A command is a few bytes; one that would not fit its length byte is left out.
            if let Ok(length) = u8::try_from(command.len()) {
                bytes.push(length);
                bytes.extend(command);
            }
        }
        bytes
    }

    /// Starts the sandbox's fight again from the same fight and seed (#1783).
    #[wasm_bindgen(js_name = resetSandbox)]
    pub fn reset_sandbox(&mut self) -> Result<(), JsError> {
        self.host.reset_sandbox().map_err(js_error)
    }

    /// The recording of the sandbox fight being fought (#1784) as JSON
    /// (`mmorpg_local_host::sandbox_recording::Recording`); undefined outside the sandbox.
    #[wasm_bindgen(js_name = sandboxRecording)]
    pub fn sandbox_recording(&self) -> Result<Option<String>, JsError> {
        self.host
            .sandbox_recording()
            .map(|recording| serde_json::to_string(&recording))
            .transpose()
            .map_err(|error| JsError::new(&error.to_string()))
    }

    /// The sandbox fight recorded before the current one (#1784) as JSON; undefined without one.
    #[wasm_bindgen(js_name = previousSandboxRecording)]
    pub fn previous_sandbox_recording(&self) -> Result<Option<String>, JsError> {
        self.host
            .previous_sandbox_recording()
            .map(serde_json::to_string)
            .transpose()
            .map_err(|error| JsError::new(&error.to_string()))
    }
}

/// A combat sandbox recording played back (#1784): a private copy of the fight re-simulated
/// from the recording's start, every tick's canonical digest checked, with a restore point
/// every five seconds for seeking back. The page draws its viewer's projection and its hit
/// geometry at the tick it stands at.
#[wasm_bindgen]
pub struct SandboxReplay {
    replay: sandbox_recording::Replay,
    /// The last inspection's geometry (#1785).
    inspected: Option<mmorpg_core::HitboxDebug>,
}

#[wasm_bindgen]
impl SandboxReplay {
    /// Prepares a recording's JSON for playback at its first tick; throws for a malformed one,
    /// or one of another protocol or content. A headless fight lab fight
    /// (`mmorpg-headless-fight`, #1785) is recorded here first, by playing its commands again.
    #[wasm_bindgen(constructor)]
    pub fn new(recording: &str) -> Result<SandboxReplay, JsError> {
        let recording = sandbox_recording::open(recording)
            .and_then(|recording| {
                sandbox_recording::Replay::with_contact_history(
                    recording,
                    mmorpg_presentation::units::effects::MAX_KEPT,
                )
            })
            .map_err(|error| JsError::new(&error))?;
        Ok(Self {
            replay: recording,
            inspected: None,
        })
    }

    /// The recording's viewer: the trainee whose projection playback draws.
    #[wasm_bindgen(getter)]
    pub fn viewer(&self) -> u32 {
        self.replay.recording().viewer
    }

    #[wasm_bindgen(getter, js_name = startTick)]
    pub fn start_tick(&self) -> f64 {
        self.replay.recording().start_tick as f64
    }

    #[wasm_bindgen(getter, js_name = endTick)]
    pub fn end_tick(&self) -> f64 {
        self.replay.recording().end_tick as f64
    }

    /// The tick it stands at.
    #[wasm_bindgen(getter)]
    pub fn tick(&self) -> f64 {
        self.replay.tick() as f64
    }

    /// The last tick it may show: the end, or the tick before a mismatch.
    #[wasm_bindgen(getter)]
    pub fn limit(&self) -> f64 {
        self.replay.limit() as f64
    }

    /// The first tick that did not reproduce the recording, and why, as JSON `{tick, reason}`;
    /// undefined while every tick did.
    pub fn mismatch(&self) -> Option<String> {
        self.replay
            .mismatch()
            .map(|mismatch| serde_json::json!(mismatch).to_string())
    }

    /// The timeline's markers as JSON (`[{tick, kind, source, target, amount, …}]`).
    pub fn markers(&self) -> String {
        serde_json::json!(self.replay.recording().markers).to_string()
    }

    /// The fight it records as JSON `{fight, seed}`, its setup.
    pub fn setup(&self) -> String {
        let recording = self.replay.recording();
        serde_json::json!({ "fight": recording.fight, "seed": recording.seed }).to_string()
    }

    /// The recording itself as JSON: a loaded headless fight's as recorded here (#1785).
    pub fn recording(&self) -> Result<String, JsError> {
        serde_json::to_string(self.replay.recording())
            .map_err(|error| JsError::new(&error.to_string()))
    }

    /// The Action Lab configuration's name this recording was played again under (#1785);
    /// undefined for the rules it was fought by.
    #[wasm_bindgen(getter)]
    pub fn configuration(&self) -> Option<String> {
        self.replay
            .recording()
            .config
            .as_ref()
            .map(|config| config.name.clone())
    }

    /// This recording's fight played again under an Action Lab configuration's JSON (#1785),
    /// as the JSON of a second recording to compare with it; throws for a fight by the fresh
    /// rules or an invalid configuration.
    pub fn rerun(&self, config: &str) -> Result<String, JsError> {
        let config = lab_experiment::Config::parse(config).map_err(|error| JsError::new(&error))?;
        let recording = sandbox_recording::rerun(self.replay.recording(), config)
            .map_err(|error| JsError::new(&error))?;
        serde_json::to_string(&recording).map_err(|error| JsError::new(&error.to_string()))
    }

    /// Moves toward `target`, running at most `budget` ticks; whether it is there.
    pub fn seek(&mut self, target: f64, budget: u32) -> Result<bool, JsError> {
        // Ticks are whole and non-negative; the page passes them as numbers.
        let target = if target.is_finite() && target > 0.0 {
            target as u64
        } else {
            0
        };
        self.replay
            .seek(target, budget)
            .map_err(|error| JsError::new(&error))
    }

    /// The viewer's encoded projection at the tick it stands at.
    pub fn projection(&self, player: u32) -> Result<Vec<u8>, JsError> {
        let snapshot = self
            .replay
            .zone()
            .snapshot_for_player(player)
            .map_err(|error| JsError::new(&error.to_string()))?;
        mmorpg_protocol::pack_snapshot(&snapshot)
            .map(|packed| packed.payload)
            .map_err(|error| JsError::new(&format!("{error:?}")))
    }

    /// Bounded confirmed contacts from verified replay ticks. Reuse the projection event DTO;
    /// these are retained inspection marks, not a second projection or a network message.
    #[wasm_bindgen(js_name = hitContacts)]
    pub fn hit_contacts(&self) -> String {
        let contacts: Vec<_> = self.replay.contacts().map(wire::ZoneEvent::from).collect();
        serde_json::json!(contacts).to_string()
    }

    /// The hit geometry at the tick it stands at, for the hitbox overlay and stick figures.
    #[wasm_bindgen(js_name = hitboxDebug)]
    pub fn hitbox_debug(&self) -> Result<tsify::Ts<hitboxes::HitboxView>, JsError> {
        Ok(hitboxes::view(self.replay.zone()).into_ts()?)
    }

    /// The fresh fighters at the tick it stands at (#1904), as [`LocalZone::fight_skeletons`].
    #[wasm_bindgen(js_name = fightSkeletons)]
    pub fn fight_skeletons(&self) -> Result<Option<tsify::Ts<fight::FightSkeletons>>, JsError> {
        Ok(fight::skeletons(self.replay.zone())
            .map(|skeletons| skeletons.into_ts())
            .transpose()?)
    }

    /// Why the zone decided what it did at `tick` about `units` (JSON `["player:1", …]`, all
    /// for `[]`), #1785: replays to the tick before and runs `tick` with the zone's decision
    /// log on, leaving the replay at `tick`. JSON `{tick, decisions: [{source, target, kind,
    /// title, lines}]}`; [`Self::inspected_geometry`] then holds what to draw.
    pub fn inspect(&mut self, tick: f64, units: &str) -> Result<String, JsError> {
        let units: Vec<String> =
            serde_json::from_str(units).map_err(|error| JsError::new(&error.to_string()))?;
        let tick = if tick.is_finite() && tick > 0.0 {
            tick as u64
        } else {
            0
        };
        let inspection = self
            .replay
            .inspect(tick, &units)
            .map_err(|error| JsError::new(&error))?;
        let json = serde_json::json!({
            "tick": inspection.tick,
            "decisions": inspection.decisions,
        })
        .to_string();
        self.inspected = Some(inspection.geometry);
        Ok(json)
    }

    /// The geometry of the last [`Self::inspect`]: the bodies, slashes and blow balls its
    /// decisions tested, as the hitbox overlay draws them; empty before one.
    #[wasm_bindgen(js_name = inspectedGeometry)]
    pub fn inspected_geometry(&self) -> Result<tsify::Ts<hitboxes::HitboxView>, JsError> {
        Ok(hitboxes::of(&self.inspected.clone().unwrap_or_default()).into_ts()?)
    }

    /// The recording's fight summary as JSON (#1785): time to kill, damage dealt and taken by
    /// source, the trainee's downtime, deaths.
    pub fn summary(&self) -> String {
        serde_json::json!(sandbox_analysis::summary(self.replay.recording())).to_string()
    }

    /// Lines this recording up with `other`'s by ticks from their starts (#1785), as JSON
    /// `{ticks, sameStart, firstDivergence, firstMarkerDivergence, firstCommandDivergence}`.
    pub fn compare(&self, other: &SandboxReplay) -> String {
        serde_json::json!(sandbox_analysis::compare(
            self.replay.recording(),
            other.replay.recording()
        ))
        .to_string()
    }
}

/// The creatures a sandbox fight may spawn (#1783), as JSON `[{id, name, levels: [min, max]}]`.
#[wasm_bindgen(js_name = sandboxTemplates)]
#[must_use]
pub fn sandbox_templates() -> String {
    let templates: Vec<_> = mmorpg_greyhaven::sandbox::opponent_templates()
        .into_iter()
        .map(|(id, name, levels)| serde_json::json!({ "id": id.get(), "name": name, "levels": levels }))
        .collect();
    serde_json::Value::Array(templates).to_string()
}

/// The fight weapons of the fresh rules in index order (#1904): `{weapons: [{name, kind, dual,
/// ranged}]}`. A fighter's view and a skeleton name a weapon by its place here; which one a
/// fighter holds is its equipped items' to say (#1908, `sandboxFightItems()`).
#[wasm_bindgen(js_name = fightWeapons)]
pub fn fight_weapons() -> Result<tsify::Ts<fight::FightWeapons>, JsError> {
    Ok(fight::weapons().into_ts()?)
}

/// The named skills a sandbox bot can fight with (#1906), weakest first, as a JSON array of
/// names: a fight's `bot` and its partner's `skill` name one.
#[wasm_bindgen(js_name = sandboxBotSkills)]
#[must_use]
pub fn sandbox_bot_skills() -> String {
    serde_json::json!(sandbox::bot_skills().collect::<Vec<_>>()).to_string()
}

/// What a sandbox fighter can be armed with under the fresh rules (#1908), as JSON: `{kits:
/// [{name, weapon, mainHand, offHand}], weapons: [{id, name, weapon, bothHands, takesShield}],
/// shields: [{id, name}]}`. `kits` are the ten shortcuts (every fight weapon as its plainest
/// catalog item, the sword with a shield and without; `offHand` 0 is an empty off hand),
/// `weapons` every catalog item that names a fight weapon, `shields` the off-hand items that
/// are shields. A fight's `mainHand` and `offHand` name these items.
#[wasm_bindgen(js_name = sandboxFightItems)]
#[must_use]
pub fn sandbox_fight_items() -> String {
    sandbox::fight_items().to_string()
}

/// The combat sandbox's zone ID (#1783).
#[wasm_bindgen(js_name = sandboxZoneId)]
#[must_use]
pub fn sandbox_zone_id() -> u32 {
    mmorpg_core::sandbox::ZONE_ID.get()
}

/// The production action graph as an editable experiment configuration (#382).
#[wasm_bindgen(js_name = actionLabBaseline)]
#[must_use]
pub fn action_lab_baseline() -> String {
    serde_json::to_string(&lab_experiment::Config::baseline()).unwrap_or_default()
}

/// Validates an experiment configuration: `{identity, baseline, error}` JSON.
#[wasm_bindgen(js_name = actionLabCheck)]
#[must_use]
pub fn action_lab_check(config: &str) -> String {
    lab_experiment::check(config).to_string()
}

/// The rule values that differ between two configurations, as a JSON list of
/// `path: old → new` lines (#383); throws for a malformed configuration.
#[wasm_bindgen(js_name = actionLabChanges)]
pub fn action_lab_changes(from: &str, to: &str) -> Result<String, JsError> {
    let from = lab_experiment::Config::parse(from).map_err(|error| JsError::new(&error))?;
    let to = lab_experiment::Config::parse(to).map_err(|error| JsError::new(&error))?;
    serde_json::to_string(&lab_promotion::changes(&from, &to))
        .map_err(|error| JsError::new(&error.to_string()))
}

/// Replays a recorded lab scenario under a configuration (#382) across a
/// simulated network (#415) and returns the run as JSON; throws for a
/// malformed or stale scenario, configuration or network.
#[wasm_bindgen(js_name = actionLabRun)]
pub fn action_lab_run(scenario: &str, config: &str, network: &str) -> Result<String, JsError> {
    let scenario =
        lab_experiment::ScenarioFile::parse(scenario).map_err(|error| JsError::new(&error))?;
    let config = lab_experiment::Config::parse(config).map_err(|error| JsError::new(&error))?;
    let network = lab_experiment::Network::parse(network).map_err(|error| JsError::new(&error))?;
    let run =
        lab_experiment::run(&scenario, &config, &network).map_err(|error| JsError::new(&error))?;
    serde_json::to_string(&run).map_err(|error| JsError::new(&error.to_string()))
}

/// Replays a recorded lab scenario under configurations `a` and `b` across
/// one simulated network and reports where they diverge, as JSON (#382, #415).
#[wasm_bindgen(js_name = actionLabCompare)]
pub fn action_lab_compare(
    scenario: &str,
    a: &str,
    b: &str,
    network: &str,
) -> Result<String, JsError> {
    let scenario =
        lab_experiment::ScenarioFile::parse(scenario).map_err(|error| JsError::new(&error))?;
    let a = lab_experiment::Config::parse(a).map_err(|error| JsError::new(&error))?;
    let b = lab_experiment::Config::parse(b).map_err(|error| JsError::new(&error))?;
    let network = lab_experiment::Network::parse(network).map_err(|error| JsError::new(&error))?;
    let comparison = lab_experiment::compare(&scenario, &a, &b, &network)
        .map_err(|error| JsError::new(&error))?;
    serde_json::to_string(&comparison).map_err(|error| JsError::new(&error.to_string()))
}

/// Presents zone `zone` from now on (#145): an online session followed a redirect notice into
/// it. Every later scenery, static-scene, kit and unit export describes that zone's content,
/// whose revision this returns. The local zone host is unaffected.
#[wasm_bindgen(js_name = presentZone)]
#[must_use]
pub fn present_zone(zone: u32) -> u64 {
    scenery::present_zone(mmorpg_core::ZoneId::new(zone));
    scenery::hosted_scenery().content_revision
}

/// The versioned scenery export of the presented content revision (#1085).
#[wasm_bindgen]
#[must_use]
pub fn scenery() -> SceneryExport {
    SceneryExport(std::borrow::Cow::Borrowed(scenery::hosted_scenery_export()))
}

/// A scenery export (`mmorpg.scenery`, #1085): its small metadata as JSON and its bulk fields as
/// typed arrays, each read once by the browser's decoder.
#[wasm_bindgen]
pub struct SceneryExport(pub(crate) std::borrow::Cow<'static, scenery::SceneryExport>);

#[wasm_bindgen]
impl SceneryExport {
    /// Every field but the bulk arrays, as JSON ([`scenery::SceneryExport::metadata_json`]).
    #[must_use]
    pub fn metadata(&self) -> String {
        self.0.metadata_json()
    }

    /// The terrain grid's presentation heights in units, row-major (Z outer).
    #[wasm_bindgen(js_name = terrainHeights)]
    #[must_use]
    pub fn terrain_heights(&self) -> Vec<i32> {
        self.0.terrain.heights.clone()
    }

    /// The terrain grid's biome IDs, row-major.
    #[wasm_bindgen(js_name = terrainBiomes)]
    #[must_use]
    pub fn terrain_biomes(&self) -> Vec<u8> {
        self.0.terrain.biomes.clone()
    }

    /// The far ring's heights in units, row-major.
    #[wasm_bindgen(js_name = farTerrainHeights)]
    #[must_use]
    pub fn far_terrain_heights(&self) -> Vec<i32> {
        self.0.far_terrain.heights.clone()
    }

    /// The far ring's biome IDs, row-major.
    #[wasm_bindgen(js_name = farTerrainBiomes)]
    #[must_use]
    pub fn far_terrain_biomes(&self) -> Vec<u8> {
        self.0.far_terrain.biomes.clone()
    }

    /// The prop records, nine numbers each ([`scenery::PropRecord`]).
    #[must_use]
    pub fn props(&self) -> Vec<i32> {
        self.0.prop_records()
    }

    /// The structures, eight numbers each ([`scenery::SceneryExport::structure_records`]).
    #[must_use]
    pub fn structures(&self) -> Vec<i32> {
        self.0.structure_records()
    }
}

/// The versioned JSON content catalog of the hosted content revision:
/// creature templates, NPCs and areas by ID.
#[wasm_bindgen(js_name = catalog)]
pub fn content_catalog() -> String {
    catalog::hosted_catalog_json().to_owned()
}

/// Each raid site's approximate disturbance circle (#530) as `[x, z, radius]` in units, the
/// night raid target first and then each quest defence site (#1019); empty without one.
#[wasm_bindgen(js_name = raidArea)]
#[must_use]
pub fn raid_area() -> Vec<i32> {
    host::hosted_content()
        .raids()
        .iter()
        .flat_map(|site| {
            let ([x, z], radius) = site.area();
            [x, z, radius]
        })
        .collect()
}

/// Each raid site's aftermath aid tasks (#531) as `[site, x, z, npc]` in units, sites in
/// [`raid_area`]'s order (#1019) and each site's tasks in task order: `npc` is the injured guard
/// or, after a defence (#1019), the wounded civilian to tend, or 0 for a breach to mend.
#[wasm_bindgen(js_name = raidAid)]
#[must_use]
pub fn raid_aid() -> Vec<i32> {
    host::hosted_content()
        .raids()
        .iter()
        .enumerate()
        .flat_map(|(index, site)| {
            let site_index = i32::try_from(index).unwrap_or(0);
            site.tasks().into_iter().flat_map(move |task| {
                let npc = match task.kind {
                    mmorpg_core::AidKind::TendGuard(npc) => i32::try_from(npc.get()).unwrap_or(0),
                    mmorpg_core::AidKind::MendBreach => 0,
                };
                [site_index, task.at[0], task.at[1], npc]
            })
        })
        .collect()
}

/// The hosted zone's ore veins (#917) as `[x, z]` centres in units, in wire order.
#[wasm_bindgen(js_name = gatherNodes)]
#[must_use]
pub fn gather_nodes() -> Vec<i32> {
    host::hosted_content()
        .gather_nodes()
        .iter()
        .flat_map(|node| node.at)
        .collect()
}

/// For each ore vein (#917) in wire order, the `gather` kit's placement index of its full and
/// of its spent look, as `[full, spent]` pairs.
#[wasm_bindgen(js_name = veinSlots)]
#[must_use]
pub fn vein_slots() -> Vec<u32> {
    mmorpg_presentation::world_dressing::vein_slots(scenery::hosted_scenery())
        .into_iter()
        .flatten()
        .filter_map(|index| u32::try_from(index).ok())
        .collect()
}

/// The night raid target's forewarning spots (#532) in units: the tracks' `[x, z]`, the lookout
/// guard's NPC ID, then each brace spot's `[x, z]`; empty without a raid target.
#[wasm_bindgen(js_name = raidPrep)]
#[must_use]
pub fn raid_prep() -> Vec<i32> {
    host::hosted_content()
        .raid()
        .map(|site| {
            let mut spots = vec![
                site.tracks[0],
                site.tracks[1],
                i32::try_from(site.lookout.get()).unwrap_or(0),
            ];
            spots.extend(site.braces.iter().flatten());
            spots
        })
        .unwrap_or_default()
}

/// The authored action graph as JSON (#380, #381): actions by region, edges
/// with windows in ms and ticks, recovery modifiers and compatibility rules.
#[wasm_bindgen(js_name = actionGraph)]
#[must_use]
pub fn action_graph() -> String {
    action_lab::graph_json()
}

/// The Action Lab's setup choices as JSON: `{maxLevel, mainHand: [{id, name}]}`.
#[wasm_bindgen(js_name = actionLabOptions)]
#[must_use]
pub fn action_lab_options() -> String {
    serde_json::json!({
        "maxLevel": mmorpg_core::MAX_PLAYER_LEVEL,
        "mainHand": action_lab::main_hand_items(),
    })
    .to_string()
}

/// The area the Action Lab starts in.
#[wasm_bindgen(js_name = actionLabArea)]
#[must_use]
pub fn action_lab_area() -> Option<u32> {
    let ([x, z], _) = action_lab::LAB_LOCATION;
    area_at(x, z)
}

/// The ID of the named core area containing `(x, z)` in units, if any.
#[wasm_bindgen(js_name = areaAt)]
pub fn area_at(x: i32, z: i32) -> Option<u32> {
    scenery::hosted_areas()
        .area_at(x, z)
        .map(|area| area.id().get())
}

/// The area a review scenario (#371) starts in, so the page can load its art
/// first; undefined for an unknown name or a start outside every area.
#[wasm_bindgen(js_name = scenarioArea)]
pub fn scenario_area(name: &str) -> Option<u32> {
    let ([x, z], _) = Scenario::from_name(name)?.location();
    area_at(x, z)
}

/// Presentation relief at `(x, z)` in units; clients raise units by it.
#[wasm_bindgen(js_name = reliefAt)]
pub fn relief_at(x: i32, z: i32) -> i32 {
    scenery::relief_at(x, z)
}

/// The drawn terrain surface at `(x, z)` in units: the physical ground plus the relief, where
/// the ambient animals stand.
#[wasm_bindgen(js_name = surfaceAt)]
pub fn surface_at(x: i32, z: i32) -> i32 {
    scenery::hosted_scenery().surface_at(x, z)
}

/// The JSON layout of the shared static world both clients draw (#184).
#[wasm_bindgen(js_name = staticScene)]
pub fn static_scene() -> String {
    static_scene::layout().to_owned()
}

/// [`static_scene()`] as UTF-8 bytes, for [`seed_static_scene`] in another instance of this module
/// (#855): the worker transfers them and the page copies them in, with no 20 MB string to decode
/// and encode again.
#[wasm_bindgen(js_name = staticSceneLayout)]
#[must_use]
pub fn static_scene_layout() -> Vec<u8> {
    static_scene::layout().as_bytes().to_vec()
}

/// Reserves the heap the world-build worker's derivation peaks at, once, before it starts
/// (#855; [`static_scene::reserve_derivation_heap`]).
#[wasm_bindgen(js_name = reserveDerivationHeap)]
pub fn reserve_derivation_heap() {
    static_scene::reserve_derivation_heap();
}

/// Positions, normals and optional colours of every static-scene geometry.
#[wasm_bindgen(js_name = staticSceneVertices)]
pub fn static_scene_vertices() -> Vec<f32> {
    static_scene::vertices().to_vec()
}

#[wasm_bindgen(js_name = staticSceneIndices)]
pub fn static_scene_indices() -> Vec<u32> {
    static_scene::indices().to_vec()
}

/// Column-major model matrices of every static-scene draw, 16 floats each.
#[wasm_bindgen(js_name = staticSceneModels)]
pub fn static_scene_models() -> Vec<f32> {
    static_scene::models().to_vec()
}

/// One piece of realizing the static scene seeded from the world-build worker (#1919): its
/// skeleton decoded, then its terrain tiles a few dozen at a time. True once nothing is left, so
/// the next read of the scene finds it built; the page calls it once per task until then.
#[wasm_bindgen(js_name = advanceStaticScene)]
#[must_use]
pub fn advance_static_scene() -> bool {
    static_scene::advance_seeded()
}

/// Animated-part model matrices at a cosmetic clock, 16 floats per part.
#[wasm_bindgen(js_name = staticSceneMotion)]
pub fn static_scene_motion(seconds: f64, animate: bool) -> Vec<f32> {
    static_scene::motion(seconds, animate)
}

/// Per animated part 1 (drawn) or 0 (a cave roof cut away over the viewer's feet, metres;
/// `viewer` is empty without one; or a kit's procedural fallback while the client draws that
/// kit: the Outpost kit buildings, #420, or the market square's settlement props, #421).
#[wasm_bindgen(js_name = staticSceneShown)]
pub fn static_scene_shown(viewer: &[f64], outpost_kit: bool, settlement_props: bool) -> Vec<u8> {
    static_scene::shown(
        viewer,
        mmorpg_presentation::Kits {
            outpost: outpost_kit,
            settlement_props,
            // Nature and climbing fallbacks are whole static groups (#49, #621), which the browser
            // hides itself.
            nature: false,
            limestone: false,
            climbing: false,
            crag: false,
            dressed: &[],
        },
    )
}

/// Presentation-only cave adaptation at the projected viewer position, shared with native.
#[wasm_bindgen(js_name = staticSceneInterior)]
pub fn static_scene_interior(viewer: &[f64]) -> f32 {
    if !scenery::presented_greyhaven() {
        return 0.;
    }
    mmorpg_presentation::lights::cave_interior(viewer.try_into().ok())
}

/// The scenery's campfire and lamp lights at a cosmetic clock, eight floats each (#600).
#[wasm_bindgen(js_name = staticScenePointLights)]
pub fn static_scene_point_lights(seconds: f64, animate: bool) -> Vec<f32> {
    static_scene::point_lights(seconds, animate)
}

/// Rendered terrain height in metres at `(x, z)` metres.
/// A fresh stream of the hosted zone's terrain tiles (#526) for one renderer.
#[wasm_bindgen(js_name = terrainStream)]
#[must_use]
pub fn terrain_stream() -> static_scene::TerrainStream {
    static_scene::TerrainStream::new(false)
}

/// The presented scenery's derived terrain grids as bytes, for the browser's derived-data cache
/// (#526).
#[wasm_bindgen(js_name = terrainGridCache)]
#[must_use]
pub fn terrain_grid_cache() -> Vec<u8> {
    scenery::terrain_grid_cache()
}

/// Builds the presented zone's presentation scenery one step per call (#855): Greyhaven's base
/// scatter, its hosted content, then its layout, so the page yields between them instead of
/// building it in one task on first use. True once it is built.
#[wasm_bindgen(js_name = advanceHostedScenery)]
#[must_use]
pub fn advance_hosted_scenery() -> bool {
    scenery::advance_hosted_scenery()
}

/// Reuses terrain grids from an earlier [`terrain_grid_cache`]: false (nothing seeded) when the
/// bytes are damaged or from another content revision, so the grids are derived as usual.
#[wasm_bindgen(js_name = seedTerrainGrids)]
#[must_use]
pub fn seed_terrain_grids(bytes: &[u8]) -> bool {
    scenery::seed_terrain_grids(bytes)
}

/// The hosted static scene without its geometry (`StaticScene::skeleton`, #855), for
/// [`seed_static_scene`] in another instance of this module.
#[wasm_bindgen(js_name = staticSceneSkeleton)]
#[must_use]
pub fn static_scene_skeleton() -> Vec<u8> {
    static_scene::skeleton()
}

/// Reuses the static scene another instance of this module derived (#855): its
/// [`static_scene_skeleton`], its [`static_scene_layout`] and its buffers, so this instance
/// builds only the terrain tiles. False, nothing seeded, for another content revision's, a
/// layout that is not UTF-8, or once the scene was built.
#[wasm_bindgen(js_name = seedStaticScene)]
#[must_use]
pub fn seed_static_scene(
    skeleton: Vec<u8>,
    layout: Vec<u8>,
    vertices: Vec<f32>,
    indices: Vec<u32>,
    models: Vec<f32>,
) -> bool {
    String::from_utf8(layout)
        .is_ok_and(|layout| static_scene::seed(skeleton, (layout, vertices, indices, models)))
}

/// The hosted static scene's prefix (`StaticScene::prefix`), which [`seed_terrain_far_levels`]
/// checks.
#[wasm_bindgen(js_name = staticScenePrefix)]
#[must_use]
pub fn static_scene_prefix() -> String {
    static_scene::prefix()
}

/// Every terrain tile's far level of the hosted scene (#855), packed as [`static_scene::TerrainStream`]'s `far`
/// packs one, in tile order, for [`seed_terrain_far_levels`] in another instance of this module.
#[wasm_bindgen(js_name = terrainFarLevels)]
#[must_use]
pub fn terrain_far_levels() -> Vec<f32> {
    static_scene::far_levels()
}

/// Reuses the far levels another instance of this module derived (#855) for the scene with
/// `prefix` ([`static_scene_prefix`]), so this instance's terrain streams hand them out instead
/// of building them. False, nothing seeded, for truncated levels or once seeded; another scene's
/// are ignored.
#[wasm_bindgen(js_name = seedTerrainFarLevels)]
#[must_use]
pub fn seed_terrain_far_levels(prefix: String, levels: Vec<f32>) -> bool {
    static_scene::seed_far_levels(prefix, levels)
}

/// The hosted grass's per-sample turf (#855), for [`seed_grass`] in another
/// instance of this module; derives the grass now.
#[wasm_bindgen(js_name = grassSeed)]
#[must_use]
pub fn grass_seed() -> Vec<u8> {
    static_scene::grass_seed()
}

/// Reuses the grass another instance of this module derived (#855), so this instance only
/// places its blocked ground on first use. False, nothing seeded, once a seed was given.
#[wasm_bindgen(js_name = seedGrass)]
#[must_use]
pub fn seed_grass(seed: Vec<u8>) -> bool {
    static_scene::seed_grass(seed)
}

/// A fresh stream of the hosted zone's static groups (#526) for one renderer.
#[wasm_bindgen(js_name = groupStream)]
#[must_use]
pub fn group_stream() -> static_scene::GroupStream {
    static_scene::GroupStream::new(false)
}

#[wasm_bindgen(js_name = surfaceY)]
pub fn surface_y(x: f64, z: f64) -> f64 {
    static_scene::surface_y(x, z)
}

/// Greyhaven's grass species (#1760, `mmorpg_presentation::grass::SPECIES`) as JSON, an array
/// of three-lighting's `GrassSpeciesParams` in coverage order.
#[wasm_bindgen(js_name = grassSpecies)]
#[must_use]
pub fn grass_species() -> String {
    serde_json::to_string(&mmorpg_presentation::grass::SPECIES).expect("species are plain data")
}

/// A fresh stream of the hosted zone's grass field tiles (#1760) for one renderer.
#[wasm_bindgen(js_name = grassStream)]
#[must_use]
pub fn grass_stream() -> static_scene::GrassStream {
    static_scene::GrassStream::default()
}

/// The rest (idle) clip of an imported unit model, which the page measures it in.
#[wasm_bindgen(js_name = importedRestClip)]
pub fn imported_rest_clip(kind: &str) -> Option<String> {
    mmorpg_presentation::units::imported::Kind::from_name(kind)
        .map(|kind| kind.clips().idle.to_owned())
}

/// One session's decoded projections (#1009); see [`projections`]. Every projection the page
/// receives is ingested here once: the page gets a view whose unchanged sheets are left out,
/// and the unit presenter reads the decoded projection by id. Every command the session sends
/// goes through [`ProjectionStore::acknowledge`], which echoes the sheet revisions held (#544).
#[wasm_bindgen]
#[derive(Default)]
pub struct ProjectionStore(projections::ProjectionStore);

#[wasm_bindgen]
impl ProjectionStore {
    #[wasm_bindgen(constructor)]
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Ingests a received projection payload strictly; a malformed one changes nothing.
    pub fn ingest(
        &mut self,
        payload: &[u8],
    ) -> Result<tsify::Ts<wire::IngestedProjection>, JsError> {
        let ingested = self
            .0
            .ingest(payload)
            .map_err(|error| JsError::new(&error))?;
        self.view(ingested)
    }

    /// Ingests a complete snapshot, the local host's expected entry (`entryProjection`), which
    /// the picker presents to warm the entry's figures (#1812).
    ///
    /// # Errors
    ///
    /// When the bytes are not a complete snapshot.
    #[wasm_bindgen(js_name = ingestComplete)]
    pub fn ingest_complete(
        &mut self,
        payload: &[u8],
    ) -> Result<tsify::Ts<wire::IngestedProjection>, JsError> {
        let ingested = self
            .0
            .ingest_complete(payload)
            .map_err(|error| JsError::new(&error))?;
        self.view(ingested)
    }

    /// Ingests the local zone's projection for `player` without its bytes crossing to the page.
    #[wasm_bindgen(js_name = ingestLocal)]
    pub fn ingest_local(
        &mut self,
        zone: &LocalZone,
        player: u32,
    ) -> Result<tsify::Ts<wire::IngestedProjection>, JsError> {
        let payload = zone.host.projection(player).map_err(js_error)?;
        let ingested = self
            .0
            .ingest_local(&payload)
            .map_err(|error| JsError::new(&error))?;
        self.view(ingested)
    }

    /// The page's view of `ingested` and its packed units (#1084), its decoded projection
    /// remembered by the view's `frame`: the client rules the page hands the view to read the
    /// decoded projection instead of deserialising the view, once per rule and tick (#1257).
    fn view(
        &self,
        ingested: projections::Ingested,
    ) -> Result<tsify::Ts<wire::IngestedProjection>, JsError> {
        if let Some(decoded) = self.0.get(ingested.id) {
            client_model::remember_view(ingested.id, decoded);
        }
        Ok(wire::IngestedProjection::from(ingested).into_ts()?)
    }

    /// Consumes a private practice input before it gets a host command sequence.
    #[wasm_bindgen(js_name = practiceCommand)]
    pub fn practice_command(&mut self, payload: &[u8]) -> Result<bool, JsError> {
        self.0
            .practice_command(payload)
            .map_err(|error| JsError::new(&error))
    }

    #[wasm_bindgen(js_name = resetPractice)]
    pub fn reset_practice(&mut self) {
        self.0.reset_practice();
    }

    /// Encoded command bytes wrapped with the sheet revisions held.
    #[must_use]
    pub fn acknowledge(&self, command: &[u8]) -> Vec<u8> {
        mmorpg_protocol::encode_acknowledged_command(self.0.revisions(), command)
    }

    /// The decoded projection `id` as one complete encoded projection, for the WebGPU world
    /// (`mmorpg-webgpu`, #1382), which is another module and so cannot read this store;
    /// `undefined` once the store no longer retains it.
    pub fn encoded(&self, id: u32) -> Result<Option<Vec<u8>>, JsError> {
        self.0
            .get(id)
            .map(|snapshot| mmorpg_protocol::encode_complete_snapshot(&snapshot))
            .transpose()
            .map_err(|error| JsError::new(&error.to_string()))
    }

    /// The store's work so far: `[projections, decodes, boundary bytes, sheet views]`.
    #[must_use]
    pub fn work(&self) -> Vec<f64> {
        let work = self.0.work();
        #[allow(clippy::cast_precision_loss)]
        [
            work.projections,
            work.decodes,
            work.boundary_bytes,
            work.sheet_views,
        ]
        .map(|count| count as f64)
        .to_vec()
    }
}

/// The shared unit presentation of one joined player (#184): push received projections,
/// then ask for each frame's unit draws; see [`units`].
#[wasm_bindgen]
pub struct UnitPresenter(units::Units);

#[wasm_bindgen]
impl UnitPresenter {
    #[wasm_bindgen(constructor)]
    pub fn new(player: u32) -> Self {
        Self(units::Units::new(player))
    }

    /// The same character presenter on the flat Battle Royale presentation.
    #[wasm_bindgen(js_name = forArena)]
    pub fn for_arena(player: u32) -> Self {
        Self(units::Units::with_content(
            player,
            arena_presentation::content(),
            arena_presentation::shared_scenery(),
        ))
    }

    #[wasm_bindgen(js_name = modelReady)]
    pub fn model_ready(&mut self, kind: &str, clips: &str) -> Result<(), JsError> {
        self.0
            .model_ready(kind, clips)
            .map_err(|error| JsError::new(&error))
    }

    /// An imported model's `humanoid-clips` descriptor JSON (#500): its traversal clips' speeds,
    /// ledge heights and authored root paths.
    #[wasm_bindgen(js_name = modelMotions)]
    pub fn model_motions(&mut self, kind: &str, descriptor: &str) -> Result<(), JsError> {
        self.0
            .model_motions(kind, descriptor)
            .map_err(|error| JsError::new(&error))
    }

    /// The art the newest projection's units need that has not loaded (#1821): model kinds
    /// and `residents`, comma-separated; empty once everything shown is drawable.
    #[wasm_bindgen(js_name = unloadedArt)]
    #[must_use]
    pub fn unloaded_art(&self) -> String {
        self.0.unloaded_art()
    }

    /// The residents' appearance presets loaded (#418): named residents become Rangers.
    #[wasm_bindgen(js_name = residentsReady)]
    pub fn residents_ready(&mut self) {
        self.0.residents_ready();
    }

    /// Tunes the imported models' layered blend (the Action Lab, #384): crossfade seconds for
    /// the legs and the upper body, and the weights of a leg overlay and an upper-body action.
    /// Values are clamped to 0–1; presentation only.
    #[wasm_bindgen(js_name = setBlend)]
    pub fn set_blend(
        &mut self,
        lower_seconds: f32,
        upper_seconds: f32,
        lower_weight: f32,
        upper_weight: f32,
    ) {
        self.0
            .set_blend(mmorpg_presentation::units::imported::Blend {
                lower_seconds,
                upper_seconds,
                lower_weight,
                upper_weight,
            });
    }

    /// Whether the page draws the `strike-effects` and `spell-effects` bundles (#894): each
    /// frame's `effects` then lists what to play, and their primitive stand-ins are not drawn.
    #[wasm_bindgen(js_name = setEffectKits)]
    pub fn set_effect_kits(&mut self, drawn: bool) {
        self.0.set_effect_kits(drawn);
    }

    /// The platforms (ids) the page's kit draws instead of their procedural pillar, the
    /// fortress kit's lifts (#591): each frame's `platforms` says where each stands.
    #[wasm_bindgen(js_name = setKitPlatforms)]
    pub fn set_kit_platforms(&mut self, platforms: &[u32]) {
        self.0.set_kit_platforms(platforms);
    }

    /// Where each caster's spell starts (#612): `[kind, id, x, y, z]` per unit in metres, its
    /// imported `channel` point as the page posed it; the next frames' beams start there.
    #[wasm_bindgen(js_name = setChannelOrigins)]
    pub fn set_channel_origins(&mut self, origins: &[f64]) -> Result<(), JsError> {
        self.0
            .set_channel_origins(origins)
            .map_err(|error| JsError::new(&error))
    }

    /// The livestock among the last frame's units (#1019): per sheep 16 column-major model floats,
    /// the clip index into `ambientAnimalClips` and the clip time, drawn with
    /// [`livestock_species`]'s art. Without `animate` (reduced motion) each holds still.
    #[wasm_bindgen(js_name = livestockFrame)]
    #[must_use]
    pub fn livestock_frame(&self, seconds: f64, animate: bool) -> Vec<f32> {
        self.0.livestock_frame(seconds, animate)
    }

    /// Shows or hides the development body overlay (#39): each unit's authoritative collision
    /// body drawn translucent over its model. Presentation only.
    #[wasm_bindgen(js_name = setBodyOverlay)]
    pub fn set_body_overlay(&mut self, shown: bool) {
        self.0.set_body_overlay(shown);
    }

    #[wasm_bindgen(js_name = setTrainingGeometry)]
    pub fn set_training_geometry(&mut self, shown: bool) {
        self.0.set_training_geometry(shown);
    }

    /// Keeps every landed sword blow's contact on its target (#1817): the combat sandbox's marks.
    #[wasm_bindgen(js_name = setHitMarks)]
    pub fn set_hit_marks(&mut self, kept: bool) {
        self.0.set_hit_marks(kept);
    }

    /// Sets only retained debug marks from a verified replay's existing event DTOs.
    #[wasm_bindgen(js_name = replaceHitMarks)]
    pub fn replace_hit_marks(&mut self, history: &str) -> Result<(), JsError> {
        let events: Vec<wire::ZoneEvent> =
            serde_json::from_str(history).map_err(|error| JsError::new(&error.to_string()))?;
        let contacts: Vec<_> = events
            .into_iter()
            .filter(|event| matches!(event, wire::ZoneEvent::StrikeContact { .. }))
            .map(Into::into)
            .collect();
        self.0.replace_hit_marks(&contacts);
        Ok(())
    }

    /// The graphics preset's level-of-detail bias (#1704): a larger one draws the monsters'
    /// coarser levels nearer. Presentation only.
    #[wasm_bindgen(js_name = setLodBias)]
    pub fn set_lod_bias(&mut self, bias: f64) {
        self.0.set_lod_bias(bias);
    }

    /// What the page's windows are open toward this frame (#619). Presentation only.
    #[wasm_bindgen(js_name = setInteraction)]
    pub fn set_interaction(&mut self, loot_window: bool, npc: Option<u32>) {
        self.0.set_interaction(loot_window, npc);
    }

    /// The object the Interact prompt names (#1649), as `interactPrompt`'s `cue`. Presentation only.
    #[wasm_bindgen(js_name = setInteractionCue)]
    pub fn set_interaction_cue(&mut self, words: &[i32]) {
        self.0.set_interaction_cue(words);
    }

    #[wasm_bindgen(js_name = setCombatMarks)]
    pub fn set_combat_marks(&mut self, drawn: bool) {
        self.0.set_combat_marks(drawn);
    }

    /// Observes the session's projection `id` from `store` (#1009), decoded once when it was
    /// ingested; `false`, changing nothing, once the store no longer retains it.
    pub fn push(&mut self, store: &ProjectionStore, id: u32, seconds: f64) -> bool {
        store
            .0
            .get(id)
            .map(|snapshot| self.0.push(snapshot, seconds))
            .is_some()
    }

    /// Presents a real projection and skips any animation already shown locally for it.
    #[wasm_bindgen(js_name = pushAfterPrediction)]
    pub fn push_after_prediction(
        &mut self,
        store: &ProjectionStore,
        id: u32,
        seconds: f64,
        events: &[f64],
    ) {
        if let Some(snapshot) = store.0.get(id) {
            self.0.push_after_prediction(
                snapshot,
                seconds,
                mmorpg_client_model::solo_combat::PresentedCombatEvents::from_components(events),
            );
        }
    }

    /// The provisional display for one local strike.
    #[wasm_bindgen(js_name = predictCombat)]
    pub fn predict_combat(&mut self, values: &[f64], seconds: f64) {
        self.0.predict_combat(
            mmorpg_client_model::solo_combat::CombatOverlay::from_components(values),
            seconds,
        );
    }

    pub fn reset(&mut self) {
        self.0.reset();
    }

    /// The local player pressed or began aiming an attack with `ability` at `seconds`: the
    /// viewer winds up until the zone answers (Atlas 6.6.10). Presentation only.
    pub fn prepare(&mut self, ability: u32, seconds: f64) {
        self.0
            .presenter_mut()
            .prepare(mmorpg_core::AbilityId::new(ability), seconds);
    }

    /// The directed strike being prepared aims at `aim` (#154): its wind-up shows that slash
    /// (#582). Presentation only.
    #[wasm_bindgen(js_name = aimPreparation)]
    pub fn aim_preparation(&mut self, aim: tsify::Ts<wire::StrikeAim>) -> Result<(), JsError> {
        let aim: mmorpg_core::StrikeAim = aim.to_rust()?.into();
        self.0.presenter_mut().aim_preparation(aim);
        Ok(())
    }

    /// The prepared input went to the zone at `seconds`; an unanswered wind-up lets go later.
    #[wasm_bindgen(js_name = preparedSent)]
    pub fn prepared_sent(&mut self, seconds: f64) {
        self.0.presenter_mut().prepared_sent(seconds);
    }

    /// Blur, menus, a retired input or a superseding gesture: the wind-up fades without a swing.
    #[wasm_bindgen(js_name = abandonPreparation)]
    pub fn abandon_preparation(&mut self) {
        self.0.presenter_mut().abandon_preparation();
    }

    /// Sound cues and fades of the projections pushed since the last call (#447), as one number
    /// stream (#1084): `[0, entity, x, y, z]` per cue played (metres), `[1, entity]` per fade.
    #[wasm_bindgen(js_name = takeAudio)]
    pub fn take_audio(&mut self) -> Vec<f64> {
        self.0.take_audio()
    }

    /// The cue kind and key of each cue the last `takeAudio` played, one per line (each ended
    /// by `\n`); the page asks only when that played any.
    #[wasm_bindgen(js_name = takeAudioStrings)]
    pub fn take_audio_strings(&mut self) -> String {
        self.0.take_audio_strings()
    }

    /// Draws the look `look` (bytes from [`appearance_from_save`]) on the viewer while the page
    /// edits it (#1371); `undefined` draws the projected look again.
    ///
    /// # Errors
    ///
    /// For malformed appearance bytes.
    #[wasm_bindgen(js_name = setViewerLook)]
    pub fn set_viewer_look(&mut self, look: Option<Vec<u8>>) -> Result<(), JsError> {
        let look = look.as_deref().map(appearance).transpose()?;
        self.0.set_viewer_look(look);
        Ok(())
    }

    /// Whether the viewer's projected look is the default one (#1371): `undefined` before its
    /// looks sheet arrived. An online page migrates its old browser save only into a default look.
    #[wasm_bindgen(js_name = ownLookIsDefault)]
    #[must_use]
    pub fn own_look_is_default(&self) -> Option<bool> {
        self.0.own_look().map(|look| {
            mmorpg_core::AppearanceView {
                morphs: mmorpg_core::AppearanceView::DEFAULT.morphs,
                ..look
            } == mmorpg_core::AppearanceView::DEFAULT
        })
    }

    /// The confirmed impacts of the projections pushed since the last call (#52, #1058):
    /// `[kind (0 hit, 1 block), unit kind code, unit id]` per struck unit, in event order.
    #[wasm_bindgen(js_name = takeImpacts)]
    pub fn take_impacts(&mut self) -> Vec<u32> {
        self.0.take_impacts()
    }

    /// One frame, laid out in WASM memory (#1057, [`unit_layout`]): the units sampled from the
    /// pushed projections 2 ticks behind the newest, `elapsedTicks` past it (#1058), with the
    /// viewer at `ownBody` (`[x, y, z, facing, vx, vy, vz]`) while the page predicts it. Read it
    /// through [`Self::directory`] and [`Self::memory`], with [`Self::fresh_strings`] when its
    /// header counts new strings.
    pub fn frame(
        &mut self,
        #[wasm_bindgen(js_name = elapsedTicks)] elapsed_ticks: f64,
        #[wasm_bindgen(js_name = ownBody)] own_body: &[f64],
        seconds: f64,
        dt: f64,
        #[wasm_bindgen(js_name = reducedMotion)] reduced_motion: bool,
        #[wasm_bindgen(js_name = barYaw)] bar_yaw: f32,
        choice: u32,
        headwear: &str,
        #[wasm_bindgen(js_name = previewYaw)] preview_yaw: f32,
    ) -> Result<(), JsError> {
        self.0
            .frame(
                elapsed_ticks,
                own_body,
                seconds,
                dt,
                reduced_motion,
                bar_yaw,
                choice,
                headwear,
                preview_yaw,
            )
            .map_err(|error| JsError::new(&error))
    }

    /// Where each unit stands in one frame, sampled like [`Self::frame`] and laid out like it
    /// without draws, imported models, platforms or effects (#1450): the page's frame while the
    /// WebGPU world draws the units.
    #[wasm_bindgen(js_name = standFrame)]
    pub fn stand_frame(
        &mut self,
        #[wasm_bindgen(js_name = elapsedTicks)] elapsed_ticks: f64,
        #[wasm_bindgen(js_name = ownBody)] own_body: &[f64],
        seconds: f64,
        #[wasm_bindgen(js_name = reducedMotion)] reduced_motion: bool,
    ) -> Result<(), JsError> {
        self.0
            .stand(elapsed_ticks, own_body, seconds, reduced_motion)
            .map_err(|error| JsError::new(&error))
    }

    /// A frame of exactly `units` (`[kind, id, x, y, z, facing]` each), a scrubbed recording's,
    /// laid out like [`Self::frame`].
    #[wasm_bindgen(js_name = frameAt)]
    pub fn frame_at(
        &mut self,
        units: &[f64],
        seconds: f64,
        dt: f64,
        #[wasm_bindgen(js_name = reducedMotion)] reduced_motion: bool,
        #[wasm_bindgen(js_name = barYaw)] bar_yaw: f32,
        choice: u32,
        headwear: &str,
        #[wasm_bindgen(js_name = previewYaw)] preview_yaw: f32,
    ) -> Result<(), JsError> {
        self.0
            .frame_at(
                units,
                seconds,
                dt,
                reduced_motion,
                bar_yaw,
                choice,
                headwear,
                preview_yaw,
            )
            .map_err(|error| JsError::new(&error))
    }

    /// The address of the last layout's buffer directory, [`units::Directory`]: pointer,
    /// capacity and length of its words, numbers, models, vertices and indices.
    pub fn directory(&self) -> usize {
        std::ptr::from_ref(self.0.directory()) as usize
    }

    /// The module's memory, which the directory's pointers address.
    pub fn memory(&self) -> JsValue {
        wasm_bindgen::memory()
    }

    /// The last layout's new strings, each followed by a newline, in interning order.
    #[wasm_bindgen(js_name = freshStrings)]
    pub fn fresh_strings(&self) -> String {
        self.0.layout().fresh_strings().to_owned()
    }
}

/// Every walk-in building's presented doors and interior looks (#158, #1286): the inn, Elden's
/// house and the walk-in cottages, shared with the native client. Each per-frame question is one
/// call for all of them, so the page crosses into the module a fixed handful of times a frame
/// whatever the building count; the page picks doors against the drawn leaf meshes.
#[wasm_bindgen]
pub struct WalkInSet(mmorpg_presentation::buildings::WalkInSet);

impl Default for WalkInSet {
    fn default() -> Self {
        Self::new()
    }
}

#[wasm_bindgen]
impl WalkInSet {
    /// Every walk-in building of the hosted scenery.
    #[wasm_bindgen(constructor)]
    #[must_use]
    pub fn new() -> Self {
        Self(mmorpg_presentation::buildings::WalkInSet::all(
            scenery::hosted_scenery(),
        ))
    }

    fn spec(&self, index: usize) -> Option<&mmorpg_presentation::buildings::Spec> {
        self.0
            .buildings()
            .get(index)
            .map(|building| building.spec())
    }

    /// How many walk-in buildings there are.
    #[must_use]
    pub fn count(&self) -> usize {
        self.0.buildings().len()
    }

    /// Building `index`'s bundle directory under `buildings/`.
    #[must_use]
    pub fn bundle(&self, index: usize) -> String {
        self.spec(index)
            .map_or_else(String::new, |spec| spec.bundle.to_owned())
    }

    /// The content door building `index` presents, or 0.
    #[must_use]
    pub fn door(&self, index: usize) -> u32 {
        self.spec(index)
            .and_then(|spec| spec.door)
            .map_or(0, |door| door.get())
    }

    /// Building `index`'s door leaf bundle entry.
    #[wasm_bindgen(js_name = doorEntry)]
    #[must_use]
    pub fn door_entry(&self, index: usize) -> String {
        self.spec(index)
            .and_then(|spec| spec.door_entry())
            .unwrap_or("")
            .to_owned()
    }

    /// Building `index`'s bundle entries to draw, in [`Self::frame`] order.
    #[must_use]
    pub fn entries(&self, index: usize) -> Vec<String> {
        self.spec(index).map_or_else(Vec::new, |spec| {
            spec.entries.iter().map(|&key| key.to_owned()).collect()
        })
    }

    /// The walk-in cottage (#843) building `index` is, by its house collider, or 0.
    #[must_use]
    pub fn cottage(&self, index: usize) -> u32 {
        self.spec(index).and_then(|spec| spec.cottage).unwrap_or(0)
    }

    /// Every building's entries this frame, building by building: per entry 16 column-major
    /// model floats then 1 (shown) or 0 (hidden). `open` lists the open content doors; `viewer`
    /// holds the viewer's feet in metres, or is empty without one.
    pub fn frame(
        &mut self,
        open: &[u32],
        viewer: &[f64],
        dt: f64,
        #[wasm_bindgen(js_name = reducedMotion)] reduced_motion: bool,
    ) -> Vec<f32> {
        let viewer = (viewer.len() == 3).then(|| [viewer[0], viewer[1], viewer[2]]);
        let is_open =
            |door: Option<mmorpg_core::DoorId>| door.is_some_and(|door| open.contains(&door.get()));
        self.0
            .frame(is_open, viewer, dt, reduced_motion)
            .into_iter()
            .flat_map(|(_, part)| {
                part.model
                    .into_iter()
                    .chain([if part.visible { 1. } else { 0. }])
            })
            .collect()
    }

    /// The eye after every building's adaptive indoor boom, metres; the input eye for a malformed
    /// vector.
    pub fn camera(
        &mut self,
        viewer: &[f64],
        eye: &[f64],
        target: &[f64],
        dt: f64,
        reduced: bool,
    ) -> Vec<f64> {
        let (Ok(viewer), Ok(eye), Ok(target)) =
            (viewer.try_into(), eye.try_into(), target.try_into())
        else {
            return eye.to_vec();
        };
        self.0.camera(viewer, eye, target, dt, reduced).to_vec()
    }

    /// The strongest interior look at the viewer's feet (metres).
    pub fn lighting(&self, viewer: &[f64]) -> f32 {
        viewer.try_into().map_or(0., |p| self.0.lighting(p))
    }

    /// The lit buildings' lamps, eight floats each, matching static scene lights: position,
    /// sRGB, lumens and range.
    #[wasm_bindgen(js_name = pointLights)]
    #[must_use]
    pub fn point_lights(&self) -> Vec<f64> {
        self.0
            .lights()
            .flat_map(|light| {
                [
                    light.position[0],
                    light.position[1],
                    light.position[2],
                    f64::from((light.color >> 16) & 255) / 255.,
                    f64::from((light.color >> 8) & 255) / 255.,
                    f64::from(light.color & 255) / 255.,
                    light.lumens,
                    light.range,
                ]
            })
            .collect()
    }

    /// The walk-in cottages (#843), by house collider, whose room feet at `viewer` (metres)
    /// stand in.
    #[wasm_bindgen(js_name = cottagesInside)]
    #[must_use]
    pub fn cottages_inside(&self, viewer: &[f64]) -> Vec<u32> {
        viewer
            .try_into()
            .map_or_else(|_| Vec::new(), |p| self.0.cottages_inside(p).collect())
    }
}

/// A bundle drawn at fixed placements through the shared level selection: `"nature"`, the
/// `greyhaven-nature` trees and bushes (#49), `"climbing"`, the climbing kit's ladders, ropes
/// and ivy (#621), `"crag"`, the crag kit's rock modules (#668), `"gather"`, the ore veins
/// (#917), or any ordinary placed kit of the shared inventory ([`placed_kits`]): the limestone
/// blocks, river stones, meadow, Wolfrun Den, discoveries, Sunken Shrine and any kit registered
/// after them.
pub(crate) fn placed_kit(
    kit: &str,
) -> Result<
    (
        &'static [&'static str],
        &'static [mmorpg_presentation::lod::Placement],
    ),
    JsError,
> {
    use mmorpg_presentation::{climbing, crag, lod::Placement, nature};
    static NATURE: scenery::PerZone<Vec<Placement>> = scenery::PerZone::new();
    static CLIMBING: scenery::PerZone<Vec<Placement>> = scenery::PerZone::new();
    static CRAG: scenery::PerZone<Vec<Placement>> = scenery::PerZone::new();
    static GATHER: scenery::PerZone<Vec<Placement>> = scenery::PerZone::new();
    // Every ordinary placed kit's placements, in inventory order (#683).
    static ORDINARY: scenery::PerZone<Vec<Vec<Placement>>> = scenery::PerZone::new();
    match kit {
        // The placement lists mix bundles, so the nature kit and the inventory's mixed kits
        // take the placements of their own entries from the zone's one derivation (#1010).
        "nature" => Ok((
            &nature::ENTRIES,
            NATURE.get(|_| mixed_placements().of(&nature::ENTRIES)),
        )),
        // The ore veins (#917), in the order [`vein_slots`] indexes.
        "gather" => {
            let entries = &mmorpg_presentation::world_dressing::GATHERABLE_ENTRIES;
            Ok((
                entries,
                GATHER.get(|_| {
                    mmorpg_presentation::world_dressing::kit_placements(
                        scenery::hosted_scenery(),
                        entries,
                    )
                }),
            ))
        }
        "climbing" => Ok((
            &climbing::ENTRIES,
            CLIMBING.get(|_| climbing::placements(scenery::hosted_scenery())),
        )),
        "crag" => Ok((
            &crag::KIT_ENTRIES,
            CRAG.get(|_| crag::placements(scenery::hosted_scenery())),
        )),
        other => {
            // An ordinary placed kit from the shared inventory (#683).
            let kits = mmorpg_presentation::world_dressing::placed_kits();
            let index = kits
                .iter()
                .position(|placed| placed.name == other)
                .ok_or_else(|| JsError::new(&format!("no placed kit {other:?}")))?;
            let placements = ORDINARY.get(|_| {
                kits.iter()
                    .map(|placed| placed.placements(scenery::hosted_scenery(), mixed_placements()))
                    .collect()
            });
            Ok((&kits[index].entries, &placements[index]))
        }
    }
}

/// The hosted zone's ambient life (#1698, `mmorpg_presentation::ambient_life`) for the WebGL 2
/// page, which runs each site's emitter on three-lighting's CPU port of render-engine's: the
/// same sites, choice of the nearest and emitter descriptions as the native and WebGPU world.
#[wasm_bindgen]
pub struct AmbientLife {
    life: mmorpg_presentation::ambient_life::AmbientLife,
    eye: Option<[f32; 3]>,
    near: Vec<u32>,
}

#[wasm_bindgen]
impl AmbientLife {
    /// The sites of the hosted zone: its woods (the nature kit's placements), its still water
    /// and, in Greyhaven, the authored sites.
    #[wasm_bindgen(constructor)]
    pub fn new() -> Result<Self, JsError> {
        let s = scenery::hosted_scenery();
        let metres = |units: i32| units as f32 / mmorpg_core::UNITS_PER_METRE as f32;
        let water: Vec<_> = s
            .water
            .iter()
            .map(|water| {
                (
                    [
                        metres(water.centre[0]),
                        metres(water.surface),
                        metres(water.centre[1]),
                    ],
                    [metres(water.radii[0]), metres(water.radii[1])],
                )
            })
            .collect();
        let mut life =
            mmorpg_presentation::ambient_life::AmbientLife::derive(placed_kit("nature")?.1, &water);
        if s.greyhaven() {
            life = life.with_sites(mmorpg_presentation::ambient_life::greyhaven_sites());
        }
        Ok(Self {
            life,
            eye: None,
            near: Vec::new(),
        })
    }

    /// The sites to run for a camera at `(x, y, z)` metres, nearest first, or `undefined` while
    /// it has moved less than `RESELECT_METRES` since they were last chosen.
    pub fn near(&mut self, x: f32, y: f32, z: f32) -> Option<Vec<u32>> {
        use mmorpg_presentation::ambient_life::RESELECT_METRES;
        if self
            .eye
            .is_some_and(|last| (x - last[0]).hypot(z - last[2]) < RESELECT_METRES)
        {
            return None;
        }
        self.eye = Some([x, y, z]);
        self.life.near([x, y, z], &mut self.near);
        Some(self.near.clone())
    }

    /// Whether site `index`'s kind spawns at zone-clock `hour`.
    pub fn active(&self, index: u32, hour: f32) -> bool {
        self.life
            .sites()
            .get(index as usize)
            .is_some_and(|site| site.kind.active_at(hour))
    }

    /// Site `index`'s emitter at `hour` as three-lighting's `EmitterDescription` JSON, without
    /// its texture: `sprite` names it ([`ambient_life_sprite`]) and `centre` is the emitter's
    /// translation.
    pub fn emitter(&self, index: u32, hour: f32) -> Result<String, JsError> {
        use mmorpg_presentation::ambient_life::{SPRITE_FRAMES, Sprite, emitter};
        let site = self
            .life
            .sites()
            .get(index as usize)
            .ok_or_else(|| JsError::new(&format!("no ambient life site {index}")))?;
        let e = emitter(site, index, hour);
        let uniform = |[min, max]: [[f32; 3]; 2]| serde_json::json!({ "min": min, "max": max });
        Ok(serde_json::json!({
            "centre": site.centre,
            "sprite": e.sprite.name(),
            "flipbook": (e.sprite != Sprite::Soft)
                .then(|| serde_json::json!({ "grid": e.sprite.grid(), "frames": SPRITE_FRAMES })),
            "capacity": e.capacity,
            "spawner": { "count": e.rate, "spawnDuration": 1.0, "period": 1.0, "cycles": 0 },
            "seed": e.seed,
            "init": [
                { "kind": "position", "value": uniform(e.position) },
                { "kind": "velocity", "value": uniform(e.velocity) },
                { "kind": "lifetime", "value": { "min": e.lifetime[0], "max": e.lifetime[1] } },
                { "kind": "age", "value": { "min": e.age[0], "max": e.age[1] } },
                { "kind": "color", "value": { "min": e.color[0], "max": e.color[1] } },
            ],
            "accel": e.accel,
            "sizeOverLife": e.size_over_life,
            "colorOverLife": { "gradient": e.color_over_life, "blend": "multiply" },
            "orient": "cameraPlane",
            "roundness": 0.0,
            "depthFade": e.depth_fade,
            "lighting": e.lit.then(|| serde_json::json!({
                "perceptualRoughness": 1.0, "metallic": 0.0, "reflectance": 0.0,
            })),
            "fog": true,
            "blend": if e.additive { "add" } else { "alpha" },
            "active": e.active,
            "cosmetic": true,
        })
        .to_string())
    }
}

/// The ambient life's sprite `name` (`soft`, `leaf` or `butterfly`): a square sRGB RGBA8 image,
/// its side in pixels first as four little-endian bytes.
#[wasm_bindgen(js_name = ambientLifeSprite)]
pub fn ambient_life_sprite(name: &str) -> Result<Vec<u8>, JsError> {
    use mmorpg_presentation::ambient_life::{Sprite, sprite};
    let kind = Sprite::ALL
        .into_iter()
        .find(|sprite| sprite.name() == name)
        .ok_or_else(|| JsError::new(&format!("no ambient life sprite {name:?}")))?;
    let image = sprite(kind);
    let mut bytes = image.size.to_le_bytes().to_vec();
    bytes.extend(image.rgba);
    Ok(bytes)
}

/// The ordinary placed kits (#683), in inventory order, as JSON: each kit's `name` (for
/// [`kit_entries`], [`kit_keys`], [`kit_models`] and [`KitLods`]), its `bundle` directory under
/// the site root, its `descriptor` attachment, its `label` and, for a kit that replaces a
/// static-scene stand-in (#1011), that fallback's `standIn` name as the static scene's groups
/// name it. The browser registers every one generically.
#[wasm_bindgen(js_name = placedKits)]
#[must_use]
pub fn placed_kits() -> String {
    serde_json::Value::Array(
        mmorpg_presentation::world_dressing::placed_kits()
            .iter()
            .map(|kit| {
                serde_json::json!({
                    "name": kit.name,
                    "bundle": kit.bundle,
                    "descriptor": kit.descriptor,
                    "label": kit.label(),
                    "standIn": kit.stand_in.map(static_scene::fallback_name),
                })
            })
            .collect(),
    )
    .to_string()
}

/// The presented zone's mixed placement inventory, derived once per zone and shared by the
/// nature, limestone, river and meadow kits (#1010).
fn mixed_placements() -> &'static mmorpg_presentation::world_dressing::MixedPlacements {
    static MIXED: scenery::PerZone<mmorpg_presentation::world_dressing::MixedPlacements> =
        scenery::PerZone::new();
    MIXED.get(|_| {
        #[cfg(test)]
        mixed_derivations::count();
        mmorpg_presentation::world_dressing::MixedPlacements::new(scenery::hosted_scenery())
    })
}

/// How often each zone's mixed inventory was derived, for the test that it is derived once.
#[cfg(test)]
mod mixed_derivations {
    use std::sync::atomic::{AtomicUsize, Ordering};

    static DERIVED: crate::scenery::PerZone<AtomicUsize> = crate::scenery::PerZone::new();

    pub(crate) fn count() {
        DERIVED
            .get(|_| AtomicUsize::new(0))
            .fetch_add(1, Ordering::Relaxed);
    }

    pub(crate) fn of_presented_zone() -> usize {
        DERIVED
            .peek()
            .map_or(0, |derived| derived.load(Ordering::Relaxed))
    }
}

/// One placement as the generic kit API serves it: its bundle entry, model and building wear.
#[derive(Clone, Copy, Debug, PartialEq)]
struct KitPart {
    entry: &'static str,
    /// Column-major entry-to-world matrix, metres.
    model: [f32; 16],
    /// The building's wear in [0, 1] (the Outpost kit, #420); 0 for every other kit.
    wear: f32,
    /// The base-colour multiplier of a placed kit's colour variation (#1675); 1 for the others.
    tint: f32,
}

/// A kit's bundle entries and placements for [`kit_entries`], [`kit_keys`], [`kit_models`] and
/// [`kit_wear`] (#1085): every kit [`placed_kit`] knows, `"outpost"`, the Outpost kit buildings
/// (#420, entries `outpost.kit.<part>` with `/<variant>` unless it is `default`), `"settlement"`,
/// the market square's settlement props (#421), and `"ambient"`, Greyhaven's ambient animals
/// (#419) at rest on their first waypoints (their poses come from [`ambient_animal_frame`]).
fn kit_parts(
    kit: &str,
) -> Result<
    (
        &'static [&'static str],
        std::borrow::Cow<'static, [KitPart]>,
    ),
    JsError,
> {
    use std::borrow::Cow;
    type Parts = (Vec<&'static str>, Vec<KitPart>);
    static OUTPOST: scenery::PerZone<Parts> = scenery::PerZone::new();
    static SETTLEMENT: scenery::PerZone<Parts> = scenery::PerZone::new();
    static AMBIENT: scenery::PerZone<Parts> = scenery::PerZone::new();
    let parts = match kit {
        "outpost" => OUTPOST.get(|_| {
            let scenery = scenery::hosted_scenery();
            let parts = mmorpg_presentation::outpost_kit::parts(scenery);
            let parts = parts.iter().map(|part| KitPart {
                entry: part.entry,
                model: part.model,
                wear: part.wear,
                tint: 1.,
            });
            (
                mmorpg_presentation::outpost_kit::entries(scenery),
                parts.collect(),
            )
        }),
        "settlement" => SETTLEMENT.get(|_| {
            let parts = mmorpg_presentation::settlement_props::parts(scenery::hosted_scenery());
            let parts = parts.iter().map(|part| KitPart {
                entry: part.entry,
                model: part.model,
                wear: 0.,
                tint: 1.,
            });
            (
                mmorpg_presentation::settlement_props::entries(),
                parts.collect(),
            )
        }),
        "ambient" => AMBIENT.get(|_| {
            let scenery = scenery::hosted_scenery();
            if !scenery.greyhaven() {
                return (Vec::new(), Vec::new());
            }
            let poses = mmorpg_presentation::ambient::poses(scenery, 0., false);
            let parts: Vec<_> = poses
                .iter()
                .map(|pose| KitPart {
                    entry: pose.key,
                    model: pose.model,
                    wear: 0.,
                    tint: 1.,
                })
                .collect();
            let entries = parts
                .iter()
                .map(|part| part.entry)
                .collect::<std::collections::BTreeSet<_>>();
            (entries.into_iter().collect(), parts)
        }),
        lod => {
            let (entries, placements) = placed_kit(lod)?;
            let parts = placements.iter().map(|placement| KitPart {
                entry: placement.entry,
                model: placement.model,
                wear: 0.,
                tint: placement.tint_factor(),
            });
            return Ok((entries, Cow::Owned(parts.collect())));
        }
    };
    Ok((&parts.0, Cow::Borrowed(&parts.1)))
}

/// The bundle entries `kit` is drawn from ([`kit_parts`]: a placed kit, `"outpost"`,
/// `"settlement"` or `"ambient"`).
///
/// # Errors
///
/// For an unknown kit.
#[wasm_bindgen(js_name = kitEntries)]
pub fn kit_entries(kit: &str) -> Result<Vec<String>, JsError> {
    Ok(kit_parts(kit)?
        .0
        .iter()
        .map(|entry| (*entry).to_owned())
        .collect())
}

/// The entry of each of `kit`'s placements, in [`kit_models`] order.
///
/// # Errors
///
/// For an unknown kit.
#[wasm_bindgen(js_name = kitKeys)]
pub fn kit_keys(kit: &str) -> Result<Vec<String>, JsError> {
    Ok(kit_parts(kit)?
        .1
        .iter()
        .map(|part| part.entry.to_owned())
        .collect())
}

/// 16 column-major model floats per placement of `kit`.
///
/// # Errors
///
/// For an unknown kit.
#[wasm_bindgen(js_name = kitModels)]
pub fn kit_models(kit: &str) -> Result<Vec<f32>, JsError> {
    Ok(kit_parts(kit)?
        .1
        .iter()
        .flat_map(|part| part.model)
        .collect())
}

/// Training creature identities for the Outpost's placed scarecrows. Other
/// settlement placements have identity zero. The order matches `kitModels`.
///
/// # Errors
///
/// If the settlement kit is missing from the shared placement inventory.
#[wasm_bindgen(js_name = settlementTrainingTargets)]
pub fn settlement_training_targets() -> Result<Vec<u32>, JsError> {
    Ok(kit_parts("settlement")?
        .1
        .iter()
        .map(|part| {
            mmorpg_presentation::settlement_props::training_target(part.entry, &part.model)
                .map_or(0, mmorpg_core::CreatureId::get)
        })
        .collect())
}

/// Each placement's building wear in [0, 1], in [`kit_models`] order: the browser blends the
/// Outpost kit's from its wear masks (#420); 0 for every other kit's.
///
/// # Errors
///
/// For an unknown kit.
#[wasm_bindgen(js_name = kitWear)]
pub fn kit_wear(kit: &str) -> Result<Vec<f32>, JsError> {
    Ok(kit_parts(kit)?.1.iter().map(|part| part.wear).collect())
}

/// Each placement's base-colour multiplier, in [`kit_models`] order: a placed kit's colour
/// variation (#1675, `mmorpg_presentation::lod::Placement::tint`); 1 for every other kit's.
///
/// # Errors
///
/// For an unknown kit.
#[wasm_bindgen(js_name = kitTints)]
pub fn kit_tints(kit: &str) -> Result<Vec<f32>, JsError> {
    Ok(kit_parts(kit)?.1.iter().map(|part| part.tint).collect())
}

/// A placed kit's surface detail (#1745) from its bundle's descriptor, as JSON
/// (`mmorpg_presentation::surface_detail::Browser`): per glTF material its `detailNormal`
/// (`key`, `uvScale`, `strength`, `fadeStart`, `fadeEnd`) and `moss` (in Greyhaven's look's
/// colour) as three-lighting's `LitMaterial` takes them, and per entry key its own `uvScale` by
/// material; `undefined` for a
/// kit without a `surfaceDetail` block.
///
/// # Errors
///
/// For a malformed descriptor.
#[wasm_bindgen(js_name = kitSurfaceDetail)]
pub fn kit_surface_detail(descriptor: &str) -> Result<Option<String>, JsError> {
    use mmorpg_presentation::surface_detail::KitSurfaceDetail;
    let detail =
        KitSurfaceDetail::from_descriptor(descriptor).map_err(|error| JsError::new(&error))?;
    // Moss in Greyhaven's look (#1745), as natively.
    detail
        .map(|detail| detail.in_look(mmorpg_presentation::look::Look::greyhaven()))
        .map(|detail| serde_json::to_string(&detail.browser()))
        .transpose()
        .map_err(|error| JsError::new(&error.to_string()))
}

/// A placed kit's layered surface (#732) from its bundle's descriptor, as JSON: the mask
/// attribute, the pieces' material, the library entry and its layers, and the blend's numbers
/// at Greyhaven's weathering (`mmorpg_presentation::surface`); `undefined` for a baked kit.
///
/// # Errors
///
/// For a malformed descriptor.
#[wasm_bindgen(js_name = kitSurface)]
pub fn kit_surface(descriptor: &str) -> Result<Option<String>, JsError> {
    use mmorpg_presentation::surface::{
        CAVITY_COLOUR, GREYHAVEN_WEATHERING, LayeredSurface, MOSS_COVER, MOSS_RAMP,
    };
    let Some(surface) =
        LayeredSurface::from_descriptor(descriptor).map_err(|error| JsError::new(&error))?
    else {
        return Ok(None);
    };
    let thresholds = surface.thresholds(GREYHAVEN_WEATHERING);
    Ok(Some(
        serde_json::json!({
            "maskAttribute": surface.mask_attribute,
            "material": surface.material,
            "library": surface.library,
            "layers": surface.layers,
            "weathering": GREYHAVEN_WEATHERING,
            "moss": thresholds.moss,
            "cavity": thresholds.cavity,
            "mossRamp": MOSS_RAMP,
            "mossCover": MOSS_COVER,
            "cavityColour": CAVITY_COLOUR,
        })
        .to_string(),
    ))
}

/// A placed kit's levels of detail (#49, #621), from its bundle's descriptor, for the
/// placements [`kit_keys`] lists: the same selection and cross-fade the native client runs.
#[wasm_bindgen]
pub struct KitLods(mmorpg_presentation::lod::Lods);

#[wasm_bindgen]
impl KitLods {
    #[wasm_bindgen(constructor)]
    pub fn new(kit: &str, descriptor: &str) -> Result<Self, JsError> {
        let placements = placed_kit(kit)?.1;
        // The shared parse: every kit's levels, with the nature trees' own switch points.
        // The crag kit's descriptor lists its outcrops apart and a macro texture, which is not
        // placed (#668, #683).
        let entries = if kit == "crag" {
            mmorpg_presentation::crag::descriptor_lods(descriptor)
        } else {
            mmorpg_presentation::nature::descriptor_lods(descriptor)
        }
        .map_err(|error| JsError::new(&format!("{kit}: {error}")))?;
        Ok(Self(mmorpg_presentation::lod::Lods::new(
            entries,
            placements
                .iter()
                .map(mmorpg_presentation::lod::Placement::placed),
        )))
    }

    /// Hides placement `index`, or shows it again (#917: a vein's full or spent look).
    #[wasm_bindgen(js_name = setHidden)]
    pub fn set_hidden(&mut self, index: usize, hidden: bool) {
        self.0.set_hidden(index, hidden);
    }

    /// The direction sunlight travels (3 floats, downwards) while the sun casts shadows, or
    /// empty (#1038): placements outside the view whose shadow may fall inside stay drawn, so
    /// the sun cascades can cast them (`mmorpg_presentation::lod::Lods::set_sun`).
    #[wasm_bindgen(js_name = setSun)]
    pub fn set_sun(&mut self, direction: &[f64]) {
        self.0.set_sun(<[f64; 3]>::try_from(direction).ok());
    }

    /// Each entry's variants from the finest level to the coarsest, as `entry/variant`.
    pub fn variants(&self, entry: &str) -> Vec<String> {
        self.0
            .entries()
            .iter()
            .find(|lods| lods.entry == entry)
            .map(|lods| {
                lods.levels
                    .iter()
                    .map(|(variant, _)| format!("{entry}/{variant}"))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Advances the selection for a camera at `(x, y, z)` metres with vertical field of view
    /// `fov_y` radians and column-major `clip_from_world` (16 floats, or empty), `seconds` after
    /// the previous update: per drawn level its placement, level and fade, three floats each
    /// (see `mmorpg_presentation::nature::Shown`), or `undefined` when that is unchanged since
    /// the previous update (the camera rests and nothing fades).
    #[allow(clippy::too_many_arguments)]
    pub fn update(
        &mut self,
        x: f64,
        y: f64,
        z: f64,
        fov_y: f64,
        clip_from_world: &[f32],
        seconds: f64,
        bias: f64,
        fade: bool,
    ) -> Option<Vec<f32>> {
        let frustum = <[f32; 16]>::try_from(clip_from_world).ok();
        self.0
            .update([x, y, z], fov_y, seconds, bias, fade, frustum);
        self.0.changed().then(|| shown_floats(self.0.shown()))
    }
}

/// Per drawn level its placement, level and fade, three floats each.
pub(crate) fn shown_floats(shown: &[mmorpg_presentation::lod::Shown]) -> Vec<f32> {
    shown
        .iter()
        .flat_map(|shown| {
            #[allow(clippy::cast_precision_loss)]
            [shown.placement as f32, shown.level as f32, shown.fade]
        })
        .collect()
}

/// The farm animal entry the zone's livestock (#1019) is drawn with: the farm sheep.
#[wasm_bindgen(js_name = livestockSpecies)]
#[must_use]
pub fn livestock_species() -> String {
    mmorpg_presentation::livestock::SHEEP.to_owned()
}

/// The ambient animals' clip names, indexed by each pose's clip float.
#[wasm_bindgen(js_name = ambientAnimalClips)]
#[must_use]
pub fn ambient_animal_clips() -> Vec<String> {
    mmorpg_presentation::ambient::CLIPS
        .into_iter()
        .map(str::to_owned)
        .collect()
}

/// Per ambient animal (`kitKeys("ambient")` order) at `seconds`: 16 column-major model floats, the clip index and the clip
/// time. Without `animate` (reduced motion) each holds still.
#[wasm_bindgen(js_name = ambientAnimalFrame)]
#[must_use]
pub fn ambient_animal_frame(seconds: f64, animate: bool) -> Vec<f32> {
    if !scenery::hosted_scenery().greyhaven() {
        return Vec::new();
    }
    mmorpg_presentation::ambient::poses(scenery::hosted_scenery(), seconds, animate)
        .iter()
        .flat_map(|pose| {
            #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
            let tail = [pose.clip as f32, pose.time as f32];
            pose.model.into_iter().chain(tail)
        })
        .collect()
}

fn js_error(error: host::LocalZoneError) -> JsError {
    JsError::new(&error.to_string())
}

/// A practice arena build of `class` and `sex` wearing `equipment` (six item IDs, 0 empty).
fn arena_build(
    class: u8,
    sex: u8,
    equipment: &[u32],
) -> Result<mmorpg_core::EphemeralCharacterBuild, JsError> {
    let class = PlayerClass::from_code(class)
        .zip(Sex::from_code(sex))
        .map(|(class, sex)| ClassChoice { class, sex })
        .ok_or_else(|| JsError::new("the class choice is invalid"))?;
    let slots: [u32; mmorpg_core::EQUIPMENT_SLOTS] = equipment
        .try_into()
        .map_err(|_| JsError::new("an arena build has one item per equipment slot"))?;
    mmorpg_core::EphemeralCharacterBuild::new(
        class,
        slots.map(|id| (id != 0).then(|| mmorpg_core::ItemId::new(id))),
    )
    .map_err(|error| JsError::new(&error.to_string()))
}

/// Predicted own movement: `mmorpg-client-model`'s reconciliation over the zone's movement rules.
#[wasm_bindgen]
pub struct MovementPrediction {
    inner: mmorpg_client_model::prediction::PredictedMovement,
}

#[wasm_bindgen]
impl MovementPrediction {
    #[wasm_bindgen(constructor)]
    pub fn new() -> Result<MovementPrediction, JsError> {
        Self::over(
            host::ARENA_ZONE_ID,
            arena_presentation::trial_content(false),
        )
    }

    /// A prediction over the fortress a hosted match runs: the same bodies, lifts and movement
    /// rules whether or not the match rewinds hits.
    #[wasm_bindgen(js_name = forHostedArena)]
    pub fn for_hosted_arena() -> Result<MovementPrediction, JsError> {
        Self::over(host::ARENA_ZONE_ID, arena_presentation::fortress())
    }

    /// A prediction over the same zone content the ordinary host runs.
    #[wasm_bindgen(js_name = forZone)]
    pub fn for_zone(zone_id: u32, baseline: Option<bool>) -> Result<MovementPrediction, JsError> {
        let zone_id = mmorpg_core::ZoneId::new(zone_id);
        let content = mmorpg_greyhaven::content_for_zone(zone_id);
        let mut model = Self::over(zone_id, content.clone())?;
        if baseline != Some(true) {
            model.inner.enable_solo_combat(&content);
        }
        Ok(model)
    }

    fn over(
        zone_id: mmorpg_core::ZoneId,
        content: std::sync::Arc<mmorpg_core::ZoneContent>,
    ) -> Result<MovementPrediction, JsError> {
        Ok(Self {
            inner: mmorpg_client_model::prediction::PredictedMovement::new(zone_id, content)
                .map_err(|error| JsError::new(&error.to_string()))?,
        })
    }

    /// The page sent `command` (plain or observed wire bytes) under `sequence`.
    pub fn sent(&mut self, sequence: u32, command: &[u8]) -> Result<(), JsError> {
        let (command, _) = mmorpg_protocol::decode_observed_command(command)
            .map_err(|error| JsError::new(&error.to_string()))?;
        self.inner
            .sent(sequence, command)
            .map_err(|error| JsError::new(&error.to_string()))
    }

    /// One local tick.
    pub fn step(&mut self) -> Result<(), JsError> {
        self.inner
            .step()
            .map_err(|error| JsError::new(&error.to_string()))
    }

    /// Every projection's tick and acknowledged sequence, in order.
    pub fn acknowledge(&mut self, tick: u64, acknowledged: u32) {
        self.inner.acknowledge(tick, acknowledged);
    }

    /// Restarts from the newest projection's own body (centre in units, velocity in whole
    /// units per tick) and replays what was sent since.
    #[allow(clippy::too_many_arguments)]
    pub fn reconcile(
        &mut self,
        tick: u64,
        x: i32,
        y: i32,
        z: i32,
        vx: i32,
        vy: i32,
        vz: i32,
        facing: u16,
    ) -> Result<(), JsError> {
        self.inner
            .reconcile(
                tick,
                [x, y, z],
                [vx, vy, vz].map(|axis| axis * mmorpg_core::physics::SUBUNITS_PER_UNIT),
                facing,
                mmorpg_core::Footing::STILL,
            )
            .map(|_| ())
            .map_err(|error| JsError::new(&error.to_string()))
    }

    /// Restarts from the decoded projection `id`'s own body and the viewer's footing (#1763)
    /// and replays what was sent since; nothing when the store lacks it.
    #[wasm_bindgen(js_name = reconcileProjection)]
    pub fn reconcile_projection(
        &mut self,
        store: &ProjectionStore,
        id: u32,
    ) -> Result<(), JsError> {
        let Some(snapshot) = store.0.get(id) else {
            return Ok(());
        };
        self.inner
            .reconcile_snapshot(&snapshot)
            .map_err(|error| JsError::new(&error.to_string()))
    }

    /// Observes an already-decoded projection and returns the ordinals of matched visual events.
    #[wasm_bindgen(js_name = observeCombat)]
    pub fn observe_combat(&mut self, store: &ProjectionStore, id: u32) -> Vec<f64> {
        store.0.get(id).map_or_else(Vec::new, |snapshot| {
            self.inner.observe_combat(&snapshot).components()
        })
    }

    /// The current short-lived combat visuals, in presentation-only components.
    #[wasm_bindgen(js_name = combatOverlay)]
    pub fn combat_overlay(&self) -> Vec<f64> {
        self.inner.combat_overlay().components()
    }

    /// The predicted centre in units, facing, and 1 while the prediction holds the body off the
    /// ground (#1527), else 0: `[x, y, z, facing, airborne]`.
    pub fn position(&self) -> Vec<f32> {
        self.inner
            .position()
            .map_or_else(Vec::new, |([x, y, z], facing)| {
                let airborne = if self.inner.airborne() { 1. } else { 0. };
                vec![x, y, z, f32::from(facing), airborne]
            })
    }
}

/// The walk-in cottages' roof parts among the Outpost kit placements (`kitKeys("outpost")`):
/// per part, its placement index then its cottage's house collider, flat (#843).
#[wasm_bindgen(js_name = cottageRoofs)]
#[must_use]
pub fn cottage_roofs() -> Vec<u32> {
    mmorpg_presentation::outpost_kit::cottage_roofs(scenery::hosted_scenery())
        .into_iter()
        .flat_map(|(index, house)| [u32::try_from(index).unwrap_or(u32::MAX), house])
        .collect()
}

#[cfg(test)]
mod placed_kit_tests {
    use super::*;

    /// The Outpost kit, the settlement props and the ambient animals (#1085) serve the generic kit
    /// API what their bespoke exports served: the same entries, placements, models and wear, and
    /// each animal rests on its first waypoint.
    #[test]
    fn folded_kits_serve_their_former_exports() {
        mmorpg_greyhaven::install();
        use mmorpg_presentation::{ambient, outpost_kit, settlement_props};
        let scenery = scenery::hosted_scenery();
        let outpost = outpost_kit::parts(scenery);
        assert_eq!(
            kit_parts("outpost").unwrap().0,
            outpost_kit::entries(scenery)
        );
        assert_eq!(
            kit_parts("outpost")
                .unwrap()
                .1
                .iter()
                .map(|part| (part.entry, part.model, part.wear))
                .collect::<Vec<_>>(),
            outpost
                .iter()
                .map(|part| (part.entry, part.model, part.wear))
                .collect::<Vec<_>>()
        );
        let settlement = settlement_props::parts(scenery);
        assert_eq!(
            kit_parts("settlement").unwrap().0,
            settlement_props::entries()
        );
        assert_eq!(
            kit_parts("settlement")
                .unwrap()
                .1
                .iter()
                .map(|part| (part.entry, part.model))
                .collect::<Vec<_>>(),
            settlement
                .iter()
                .map(|part| (part.entry, part.model))
                .collect::<Vec<_>>()
        );
        let (entries, animals) = kit_parts("ambient").unwrap();
        assert_eq!(
            animals.iter().map(|part| part.entry).collect::<Vec<_>>(),
            ambient::entries()
        );
        assert!(entries.is_sorted() && animals.iter().all(|part| entries.contains(&part.entry)));
        let anchors: Vec<_> = animals
            .iter()
            .map(|part| {
                [part.model[12], part.model[14]].map(|metres| (f64::from(metres) * 100.).round())
            })
            .collect();
        let expected: Vec<_> = ambient::anchors()
            .into_iter()
            .map(|anchor| anchor.map(f64::from))
            .collect();
        assert_eq!(anchors, expected);
    }

    /// The nature kit and the inventory's limestone, river and meadow kits share one derivation
    /// of the presented zone's mixed inventory whatever order they are first asked in (#1010),
    /// and each keeps its former placements.
    #[test]
    fn mixed_kits_share_one_derivation_per_zone() {
        mmorpg_greyhaven::install();
        use mmorpg_presentation::{nature, river, terrain_patch::MEADOW_ENTRIES, world_dressing};
        let kits = ["river", "nature", "meadow", "limestone"];
        for kit in kits.iter().chain(kits.iter().rev()) {
            placed_kit(kit).unwrap();
        }
        assert_eq!(mixed_derivations::of_presented_zone(), 1);
        let scenery = scenery::hosted_scenery();
        let mut all = nature::placements(scenery);
        all.extend(river::placements(scenery));
        // The meadow's grass cards are the grass field now (#1760).
        all.extend(
            world_dressing::ground_details(scenery, &MEADOW_ENTRIES)
                .into_iter()
                .filter(|card| !mmorpg_presentation::grass::GRASS_CARDS.contains(&card.entry)),
        );
        all.extend(world_dressing::ground_details(scenery, &river::ENTRIES));
        for kit in kits {
            let (entries, placements) = placed_kit(kit).unwrap();
            let before: Vec<_> = all
                .iter()
                .filter(|placement| entries.contains(&placement.entry))
                .copied()
                .collect();
            assert_eq!(placements, &before[..], "{kit}");
        }
        assert_eq!(mixed_derivations::of_presented_zone(), 1);
    }
}

/// The dev feel panel's model (#1763, `mmorpg_client_model::feel_panel`): every movement and
/// combat feel knob, edited in the tuning files' own text and applied live to this module's
/// local zones, prediction and presentation.
#[wasm_bindgen]
pub struct FeelPanel(mmorpg_client_model::feel_panel::FeelPanel);

#[wasm_bindgen]
impl FeelPanel {
    /// The panel over the feel files the game runs.
    #[wasm_bindgen(constructor)]
    #[must_use]
    #[allow(clippy::new_without_default)]
    pub fn new() -> FeelPanel {
        Self(mmorpg_client_model::feel_panel::FeelPanel::default())
    }

    /// Every knob as JSON `[{id, group, label, unit, min, max, step, authoritative, value}]`.
    #[must_use]
    pub fn knobs(&self) -> String {
        let knobs: Vec<_> = mmorpg_client_model::feel_panel::KNOBS
            .iter()
            .map(|knob| {
                serde_json::json!({
                    "id": knob.id,
                    "group": knob.group,
                    "label": knob.label,
                    "unit": knob.unit,
                    "min": knob.min,
                    "max": knob.max,
                    "step": knob.step,
                    "authoritative": knob.authoritative,
                    "value": self.0.value(knob),
                })
            })
            .collect();
        serde_json::Value::Array(knobs).to_string()
    }

    /// Sets knob `id` (snapped into its bounds) and plays the feel live; the error the loaders
    /// found, or an empty string.
    #[must_use]
    pub fn set(&mut self, id: &str, value: f64) -> String {
        self.0.set(id, value).err().unwrap_or_default()
    }

    /// Back to the saved files.
    pub fn revert(&mut self) {
        self.0.revert();
    }

    /// Whether the panel differs from the saved files.
    #[must_use]
    pub fn edited(&self) -> bool {
        self.0.edited()
    }

    /// The tuning files a save writes, as JSON `{"feel/movement.json": text, "feel/combat.json": text}`.
    #[must_use]
    pub fn texts(&self) -> String {
        use mmorpg_client_model::feel_panel::FeelFile;
        let (movement, combat) = self.0.texts();
        serde_json::json!({
            FeelFile::Movement.path(): movement,
            FeelFile::Combat.path(): combat,
        })
        .to_string()
    }

    /// The texts were written as the tuning files.
    pub fn saved(&mut self) {
        self.0.saved();
    }
}
