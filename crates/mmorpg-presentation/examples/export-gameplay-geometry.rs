//! The authoritative gameplay geometry and animation context of a review subject, as one
//! self-describing JSON file for asset review (#1434, Production Studio #1431): what the game
//! simulates (movement collider, hurt volume, the strike's reach, height band and slash) and how
//! both clients present it (clip, clip time, blend layers, carried items' sockets, camera) at
//! sampled ticks of a real zone, beside one static prop's collision. Schema:
//! `docs/GAMEPLAY_GEOMETRY_EXPORT.md`.
//!
//! ```sh
//! cargo run -p mmorpg-presentation --example export-gameplay-geometry -- \
//!     [--class ranger] [--sex male|female] [--bundles web/public/characters] [--out DIR] [--check]
//! ```
//!
//! Read-only and offline: it runs `mmorpg-core`'s zone in this process on a flat review stage
//! (no zone host), reads its state through the same views the hit tests and the debug overlay
//! use ([`ZoneSimulation::hitbox_debug`], `sim-foundation`'s capsule), and feeds the player's
//! projections to the shared [`UnitPresenter`] both clients draw with. It invents no shape: a
//! layer the game does not have is listed under `missing` instead. With `--out` it writes
//! `gameplay-geometry.json` and `gameplay-geometry.json.sha256` (the bytes' SHA-256, the export
//! hash a review binds); `--check` exports twice and fails unless the bytes are identical.
#[path = "export-gameplay-geometry/catalogue.rs"]
mod catalogue;

use std::collections::BTreeSet;

use std::f64::consts::TAU;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use strum::VariantArray;

use mmorpg_client_model::camera::{
    MAX_DISTANCE_METRES, MIN_DISTANCE_METRES, OrbitCamera, PIVOT_HEIGHT_METRES,
    RESTING_PITCH_RADIANS, SHOULDER_OFFSET_METRES,
};
use mmorpg_core::ability::ids;
use mmorpg_core::hurt::{self, BodyPlan, HurtPose};
use mmorpg_core::{
    Aura, ClassChoice, EntityRef, EphemeralCharacterBuild, EquipmentSlot, FamilyMelee, GreatWeapon,
    PLAYER_HALF_EXTENTS_UNITS, PlayerClass, Sex, SpawnGrid, StaticCollider, StaticMesh,
    StrikeVariant, TICK_HZ, UNITS_PER_METRE, WeaponFamily, WeaponLook, ZoneAreas, ZoneCommand,
    ZoneContent, ZoneDefinition, ZoneId, ZoneSimulation, ZoneSnapshot, item_find, item_template,
    physics, strike_geometry, trace,
};
use mmorpg_greyhaven::greyhaven_vale::settlement_props;
use mmorpg_presentation::units::imported::{
    self, Figure, Kind, Loadout, Outfit, melee_clips, placements,
};
use mmorpg_presentation::units::traversal::Motions;
use mmorpg_presentation::units::{FrameInput, SampledUnit, UnitPresenter, Viewer};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

/// The export's `format`.
pub const FORMAT: &str = "mmorpg-gameplay-geometry";
/// Bumped only when a reader must change: a field's meaning, unit or frame (ADR 0006's merge-safe
/// identities cover the game's own revisions, not this file's schema).
pub const SCHEMA_VERSION: u32 = 2;
/// The review subject's player id on the stage.
const SUBJECT: u32 = 1;
/// The player who casts the walk's snare on the subject.
const CASTER: u32 = 2;
/// The static prop placed beside the subject: one of asset-tooling's `settlement.props`, whose
/// collision the one generator wrote into core's committed collision file.
const PROP_ASSET: &str = "settlement.props.barrel";
const PROP_ID: u32 = 2;
/// The prop's feet on the stage, units: 3 m to the subject's right, clear of its run along +Z.
const PROP_ORIGIN: [i32; 3] = [-300, 0, 150];
const PROP_YAW: u16 = 8_192;
/// The core collision file the prop's parts come from, relative to the workspace.
const PROP_COLLISION_FILE: &str = "crates/mmorpg-greyhaven/content/collision/settlement-props.json";
/// Ticks each locomotion state holds before it is sampled, and the samples it takes.
const SETTLE_TICKS: u64 = 30;
const STATE_SAMPLES: [u64; 3] = [10, 20, 30];
/// A jump's samples run this many ticks from the press: the flight and the landing (#1604).
const JUMP_SAMPLE_TICKS: u64 = 60;
/// Ticks sampled after the strike's contact, while it recovers.
const RECOVERY_SAMPLES: u64 = 6;

/// What to export.
#[derive(Clone, Debug)]
pub struct Options {
    pub class: PlayerClass,
    pub sex: Sex,
    /// The fetched character bundles (`web/public/characters`): sockets and clips come from the
    /// figure's bundle when present, otherwise they are listed as missing.
    pub bundles: PathBuf,
    /// The game revision (git commit) the export was made from, when known.
    pub game_revision: Option<String>,
}

fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// `value` to six decimals: metres to the micrometre, radians to the microradian, stable across
/// the platforms' last-bit differences.
fn r6(value: f64) -> f64 {
    let rounded = (value * 1e6).round() / 1e6;
    if rounded == 0. { 0. } else { rounded }
}

fn r6v<const N: usize>(values: [f64; N]) -> [f64; N] {
    values.map(r6)
}

fn yaw_radians(yaw: u16) -> f64 {
    f64::from(yaw) / 65_536. * TAU
}

fn metres(units: f64) -> f64 {
    units / f64::from(UNITS_PER_METRE)
}

/// The review stage: 200 m of flat ground with gravity and the prop, nothing else (no creature
/// or NPC that could disturb the subject).
fn stage() -> Result<Arc<ZoneContent>, String> {
    let definition = ZoneDefinition::with_spawn_grid(
        mmorpg_core::STANDARD_GRAVITY,
        SpawnGrid {
            origin: [0, 0],
            columns: 4,
            spacing: 100,
        },
        vec![StaticCollider {
            id: 1,
            position: [0, -50, 0],
            half_extents: [10_000, 50, 10_000],
        }],
    )
    .and_then(|definition| definition.with_static_meshes(vec![placed_prop()?]))
    .map_err(|error| format!("the review stage is invalid: {error}"))?;
    ZoneContent::new(
        definition,
        ZoneAreas::default(),
        vec![],
        vec![],
        vec![],
        [0, -3_000],
    )
    // Binds the ability catalog, so the subject may choose its class.
    .and_then(|content| content.with_creature_abilities(vec![]))
    // A player may snare another: the walk's slowed movement.
    .map(|content| content.with_player_combat(mmorpg_core::PlayerCombatPolicy::FreeForAll))
    .map(Arc::new)
    .map_err(|error| format!("the review stage is invalid: {error}"))
}

fn placed_prop() -> Result<StaticMesh, mmorpg_core::ZoneError> {
    settlement_props::placed(PROP_ASSET, PROP_ID, PROP_ORIGIN, PROP_YAW)
        .ok_or_else(|| mmorpg_core::ZoneError::new("the prop has no solid part"))
}

/// One figure bundle's descriptors the presentation reads, with their bytes' hashes.
struct Bundle {
    dir: String,
    release: Option<String>,
    sockets: Value,
    clips: Value,
    files: Vec<Value>,
}

/// The build of the kit in `directory` that its pin names, `<release>-v<N>`: a figure, the garment
/// library and the equipment are fetched into the release's name with dots.
fn release(directory: &str) -> Option<String> {
    let pin = format!("assets/kits/{}.pin.json", directory.replace('.', "-"));
    let pin: Value = serde_json::from_slice(&std::fs::read(workspace().join(pin)).ok()?).ok()?;
    let url = pin
        .get("tarUrl")
        .or_else(|| pin.get("filesUrl"))?
        .as_str()?;
    url.rsplit('/').nth(1).map(str::to_owned)
}

/// The figure's fetched bundle, or why it is missing.
fn bundle(options: &Options, figure: Figure) -> Result<Bundle, String> {
    let character = figure.character();
    let dir = options.bundles.join(character);
    let read = |suffix: &str| -> Result<(String, Vec<u8>), String> {
        let name = format!("{character}.default.{suffix}");
        std::fs::read(dir.join(&name))
            .map(|bytes| (name, bytes))
            .map_err(|error| format!("{}: {error}", dir.join(suffix).display()))
    };
    let digests = std::fs::read_to_string(dir.join(".sha256sums")).unwrap_or_default();
    let mut files = Vec::new();
    let mut parsed = |suffix: &str| -> Result<Value, String> {
        let (name, bytes) = read(suffix)?;
        let sha256 = sha256_hex(&bytes);
        let published = digests
            .lines()
            .filter_map(|line| line.split_once("  "))
            .find(|(_, file)| *file == name)
            .map(|(digest, _)| digest.to_owned());
        if published.as_deref().is_some_and(|digest| digest != sha256) {
            return Err(format!("{name}'s bytes do not match the kit's .sha256sums"));
        }
        files.push(json!({
            "path": format!("{character}/{name}"),
            "sha256": sha256,
            "matchesBundleDigest": published.is_some(),
        }));
        serde_json::from_slice(&bytes).map_err(|error| format!("{name}: {error}"))
    };
    let sockets = parsed("humanoid-sockets.json")?;
    let clips = parsed("humanoid-clips.json")?;
    Ok(Bundle {
        dir: character.to_owned(),
        release: release(character),
        sockets,
        clips,
        files,
    })
}

/// The subject's zone, presenter and what it has recorded so far.
struct Run {
    zone: ZoneSimulation,
    presenter: UnitPresenter,
    sequence: u32,
    samples: Vec<Value>,
    checks: Vec<String>,
    /// Whether the presenter drew the subject's imported model (the bundle was read).
    presented: bool,
    /// How the presenter drew the subject on the latest tick: it draws every tick, as a client
    /// at 60 frames a second, so its clocks run as they would.
    drawn: Value,
}

impl Run {
    fn command(&mut self, command: ZoneCommand) -> Result<(), String> {
        self.sequence += 1;
        self.zone
            .apply_command(SUBJECT, self.sequence, command)
            .map_err(|error| format!("the zone refused a command: {error}"))
    }

    fn tick(&mut self) -> Result<ZoneSnapshot, String> {
        self.zone
            .advance_tick()
            .map_err(|error| format!("the zone failed a tick: {error}"))?;
        let projection = self
            .zone
            .snapshot_for_player(SUBJECT)
            .map_err(|error| format!("no projection: {error}"))?;
        #[allow(clippy::cast_precision_loss)]
        let seconds = projection.tick as f64 / f64::from(TICK_HZ);
        self.presenter.push(&projection, seconds);
        self.drawn = self.present(&projection)?;
        Ok(projection)
    }

    /// Advances `ticks`, recording the listed ticks (counted from 1) as `state` samples.
    fn hold(&mut self, state: &str, ticks: u64, sampled: &[u64]) -> Result<(), String> {
        for step in 1..=ticks {
            let projection = self.tick()?;
            if sampled.contains(&step) {
                self.sample(state, &projection, None)?;
            }
        }
        Ok(())
    }

    /// The subject's authoritative and presented state at the projection's tick.
    fn sample(
        &mut self,
        state: &str,
        projection: &ZoneSnapshot,
        strike: Option<&Value>,
    ) -> Result<(), String> {
        let canonical = self
            .zone
            .snapshot()
            .map_err(|error| format!("no canonical snapshot: {error}"))?;
        let player = canonical
            .players
            .iter()
            .find(|player| player.player_id == SUBJECT)
            .ok_or("the subject left the stage")?;
        let debug = self.zone.hitbox_debug();
        let body = debug
            .bodies
            .iter()
            .find(|body| body.entity == EntityRef::Player(SUBJECT))
            .ok_or("the subject has no collision body")?;
        let half = physics::Vec3i::new(body.half[0], body.half[1], body.half[2]);
        // The capsule the posture trims (#1605): its top lowered, its legs tucked, narrowed in
        // wolf form (#1692).
        let [bottom, top, side] = body.trim.map(|units| u16::try_from(units).unwrap_or(0));
        let (half_segment, radius) = physics::Trim { bottom, top, side }.capsule(half);
        let [bottom, top] = [bottom, top].map(i32::from);
        let collider_centre = if (bottom - top) % 2 == 0 {
            json!([
                body.centre[0],
                body.centre[1] + (bottom - top) / 2,
                body.centre[2]
            ])
        } else {
            json!([
                body.centre[0],
                r6(f64::from(body.centre[1]) + f64::from(bottom - top) / 2.),
                body.centre[2]
            ])
        };
        let feet = [
            body.centre[0],
            body.centre[1] - body.half[1],
            body.centre[2],
        ];
        let velocity = player
            .velocity
            .map(|axis| f64::from(axis) * f64::from(TICK_HZ));
        let speed = metres(velocity[0].hypot(velocity[2]));
        if body.half != PLAYER_HALF_EXTENTS_UNITS {
            self.checks.push(format!(
                "tick {}: the body's box {:?} is not the player's {PLAYER_HALF_EXTENTS_UNITS:?}",
                projection.tick, body.half
            ));
        }
        let live_strike = debug
            .strikes
            .iter()
            .find(|area| area.player == SUBJECT)
            .map(|area| {
                if area.feet != feet {
                    self.checks.push(format!(
                        "tick {}: the strike's apex {:?} is not the body's feet {feet:?}",
                        projection.tick, area.feet
                    ));
                }
                json!({
                    "family": format!("{:?}", area.family),
                    "variant": format!("{:?}", area.variant),
                    "apexFeetUnits": area.feet,
                    "facingYaw": area.facing,
                    "facingRadians": r6(yaw_radians(area.facing)),
                    "reachUnits": area.reach,
                    "halfWidthYaw": area.half_width,
                    "halfWidthRadians": r6(yaw_radians(area.half_width)),
                    "bandUnits": area.band,
                    "ticksToContact": area.contact,
                    "contactTick": projection.tick + u64::from(area.contact),
                    "slash": {
                        "radiusUnits": area.slash.radius,
                        "segmentsUnits": area.slash.segments,
                        "segmentsPerSecond": trace::FRAMES_PER_SECOND,
                        "contactSegment": trace::CONTACT_FRAME,
                        "sweptSegments": area.swept,
                    },
                })
            });
        let presentation = self.drawn.clone();
        let centre_metres =
            [body.centre[0], body.centre[1], body.centre[2]].map(|axis| metres(f64::from(axis)));
        let mut camera = OrbitCamera::default();
        camera.look_along(yaw_radians(player.facing));
        let view = camera.view(centre_metres);
        let index = self
            .samples
            .iter()
            .filter(|sample| sample["state"] == state)
            .count();
        #[allow(clippy::cast_precision_loss)]
        let seconds = projection.tick as f64 / f64::from(TICK_HZ);
        self.samples.push(json!({
            "id": format!("{state}-{index:02}"),
            "state": state,
            "tick": projection.tick,
            "seconds": r6(seconds),
            "simulation": {
                "layer": "simulation",
                "centreUnits": body.centre,
                "exactCentreUnits": player.position.map(|axis| r6(f64::from(axis))),
                "feetUnits": feet,
                "facingYaw": player.facing,
                "facingRadians": r6(yaw_radians(player.facing)),
                "velocityUnitsPerSecond": r6v(velocity),
                "horizontalSpeedMetresPerSecond": r6(speed),
                "weaponDrawn": player.combat.weapon_drawn,
                "movementCollider": {
                    "shape": "capsule",
                    "axis": "+Y",
                    "centreUnits": collider_centre,
                    "halfSegmentUnits": r6(f64::from(half_segment)),
                    "radiusUnits": r6(f64::from(radius)),
                    "trimUnits": body.trim,
                },
                "hurtVolume": {
                    "shape": "capsules",
                    "bodyPlan": "humanoid",
                    "volumes": body
                        .volumes
                        .iter()
                        .map(|volume| json!({
                            "part": volume.part.name(),
                            "endsUnits": volume.ends,
                            "radiusUnits": volume.radius,
                        }))
                        .collect::<Vec<_>>(),
                },
                "strike": live_strike.or_else(|| strike.cloned()),
            },
            "presentation": presentation,
            "camera": {
                "eyeMetres": r6v(view.eye),
                "targetMetres": r6v(view.target),
            },
        }));
        Ok(())
    }

    /// How the shared presenter draws the subject at this projection: its root, clips and the
    /// sockets its items ride; `None` when the presenter has no imported model for it.
    fn present(&mut self, projection: &ZoneSnapshot) -> Result<Value, String> {
        let Some(body) = self
            .zone
            .hitbox_debug()
            .bodies
            .into_iter()
            .find(|body| body.entity == EntityRef::Player(SUBJECT))
        else {
            return Ok(Value::Null);
        };
        let feet = [
            body.centre[0],
            body.centre[1] - body.half[1],
            body.centre[2],
        ];
        let units: Vec<_> = projection
            .entities
            .iter()
            .map(|record| SampledUnit {
                record: record.clone(),
                centre: self.presenter.rendered(record.position),
                #[allow(clippy::cast_possible_truncation)]
                yaw: yaw_radians(record.facing) as f32,
            })
            .collect();
        #[allow(clippy::cast_precision_loss)]
        let seconds = projection.tick as f64 / f64::from(TICK_HZ);
        let frame = self.presenter.frame(&FrameInput {
            snapshot: projection,
            units: &units,
            viewer: Viewer::default(),
            seconds,
            dt: 1. / f64::from(TICK_HZ),
            reduced_motion: false,
        });
        let Some(unit) = frame
            .imported
            .iter()
            .find(|unit| unit.entity == EntityRef::Player(SUBJECT))
        else {
            return Ok(Value::Null);
        };
        self.presented = true;
        let feet_metres = feet.map(|axis| metres(f64::from(axis)));
        let drift = (0..3)
            .map(|axis| (unit.root.p[axis] - feet_metres[axis]).abs())
            .fold(0., f64::max);
        if drift > 0.011 {
            self.checks.push(format!(
                "tick {}: the drawn feet {:?} stray {drift} m from the simulated {feet_metres:?}",
                projection.tick, unit.root.p
            ));
        }
        let animation = &unit.animation;
        let attachments: Vec<_> = placements(unit.loadout, animation.carry, unit.bow.is_some())
            .map(|placement| {
                json!({
                    "item": placement.item,
                    "dressedSocket": placement.socket,
                    "place": format!("{:?}", placement.place),
                })
            })
            .collect();
        Ok(json!({
            "layer": "presentation",
            "model": unit.id,
            "rootFeetMetres": r6v(unit.root.p),
            "rootRotation": r6v(unit.root.q),
            "heightMetres": r6(unit.height),
            "lower": { "clip": animation.lower.0, "time": r6(f64::from(animation.lower.1)) },
            "upper": { "clip": animation.upper.0, "time": r6(f64::from(animation.upper.1)) },
            "layers": animation.layers.iter().map(|layer| json!({
                "clip": layer.clip,
                "time": r6(f64::from(layer.time)),
                "weight": r6(f64::from(layer.weight)),
                "mask": format!("{:?}", layer.mask),
            })).collect::<Vec<_>>(),
            "upperBodyAimRadians": r6(unit.aim),
            "loadout": unit.loadout.map(Loadout::name),
            "bowShot": unit.bow.map(|shot| json!({"clip": shot.clip, "time": r6(f64::from(shot.time))})),
            "carriedAwayFromDressedSocket": attachments,
        }))
    }
}

/// The subject's per-variant strike rules from `sim-combat`'s family row and the weapon's look.
fn strike_rules(family: WeaponFamily, look: Option<WeaponLook>) -> Value {
    let row = FamilyMelee::of(family);
    let variants = [
        (StrikeVariant::First, row.chain[0]),
        (StrikeVariant::Second, row.chain[1]),
        (StrikeVariant::Finisher, row.chain[2]),
        (StrikeVariant::Running, row.running),
        (StrikeVariant::Jumping, row.jumping),
    ];
    json!({
        "family": format!("{family:?}"),
        "bandUnits": row.band,
        "runningLungeUnits": row.lunge_units,
        "variants": variants.iter().map(|&(variant, profile)| {
            let (sweep, trace) = strike_geometry(family, variant, look);
            json!({
                "variant": format!("{variant:?}"),
                "contactTicks": profile.contact_ticks,
                "intervalTicks": profile.interval_ticks,
                "reachUnits": profile.reach_units,
                "halfWidthYaw": profile.half_width,
                "bladeSweep": {
                    "tipUnits": sweep.tip_units,
                    "halfArcDegrees": sweep.half_arc_degrees,
                    "lowUnits": sweep.low_units,
                    "highUnits": sweep.high_units,
                },
                "trace": {
                    "pivotUnits": trace.pivot,
                    "focusUnits": trace.focus,
                    "radiusUnits": trace.radius,
                    "segmentsPerSecond": trace::FRAMES_PER_SECOND,
                    "contactSegment": trace::CONTACT_FRAME,
                    "segmentsUnits": trace.segments,
                },
                "clips": melee_clips(family, variant),
            })
        }).collect::<Vec<_>>(),
    })
}

/// The bundle descriptors' frames and units, checked against the game's: metres, +Y up,
/// right-handed, facing +Z, and unit socket rotations.
fn check_bundle(bundle: &Bundle, checks: &mut Vec<String>) {
    let sockets = &bundle.sockets;
    if sockets["unit"] != "meter" || sockets["axes"] != "right-handed-y-up" {
        checks.push(format!(
            "{}'s sockets are in {} {}, not metres right-handed +Y up",
            bundle.dir, sockets["unit"], sockets["axes"]
        ));
    }
    let clips = &bundle.clips;
    if clips["units"] != "m" || clips["up"] != "+Y" || clips["facing"] != "+Z" {
        checks.push(format!(
            "{}'s clips are not in metres, +Y up, facing +Z",
            bundle.dir
        ));
    }
    for socket in sockets["sockets"].as_array().into_iter().flatten() {
        let rotation: Vec<f64> = socket["rotation"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_f64)
            .collect();
        let norm = rotation.iter().map(|q| q * q).sum::<f64>().sqrt();
        if rotation.len() != 4 || (norm - 1.).abs() > 1e-3 {
            checks.push(format!(
                "{} socket {} has no unit rotation ({rotation:?})",
                bundle.dir, socket["id"]
            ));
        }
        let translation = socket["translation"].as_array().map_or(0, Vec::len);
        if translation != 3 {
            checks.push(format!(
                "{} socket {} has no translation",
                bundle.dir, socket["id"]
            ));
        }
    }
}

/// The export as a JSON value. Fails on a refused command or a failed check.
pub fn export(options: &Options) -> Result<Value, String> {
    let choice = ClassChoice {
        class: options.class,
        sex: options.sex,
    };
    let build = EphemeralCharacterBuild::standard(choice)
        .map_err(|_| "the class's standard gear is invalid".to_owned())?;
    let equipment = build.equipment();
    let content = stage()?;
    let scenery = Arc::new(mmorpg_scenery::Scenery::flat(content.revision()));
    let mut zone = ZoneSimulation::with_content(ZoneId::new(1), Arc::clone(&content))
        .map_err(|error| format!("the stage did not start: {error}"))?;
    zone.add_player(SUBJECT)
        .map_err(|error| format!("the subject did not join: {error}"))?;
    // The snare's caster: a second player 30 m behind the subject, gone before the run.
    zone.add_player(CASTER)
        .and_then(|()| {
            zone.apply_command(
                CASTER,
                1,
                ZoneCommand::ChooseClass {
                    class: PlayerClass::Ranger.code(),
                    sex: 0,
                },
            )
        })
        .map_err(|error| format!("the snare's caster did not join: {error}"))?;
    let mut run = Run {
        zone,
        presenter: UnitPresenter::new(SUBJECT, Arc::clone(&content), scenery),
        sequence: 0,
        samples: Vec::new(),
        checks: Vec::new(),
        presented: false,
        drawn: Value::Null,
    };
    run.command(ZoneCommand::ChooseClass {
        class: options.class.code(),
        sex: u8::from(options.sex == Sex::Male),
    })?;
    run.tick()?;
    // The character creation path's class, in the class's standard gear, at the stage's origin
    // facing +Z, with full health and resource.
    let mut state = run
        .zone
        .snapshot()
        .map_err(|error| format!("no canonical snapshot: {error}"))?;
    let player = state
        .players
        .iter_mut()
        .find(|player| player.player_id == SUBJECT)
        .ok_or("the subject did not join")?;
    player.equipment = equipment;
    player.position = physics::from_units([0, PLAYER_HALF_EXTENTS_UNITS[1], 0]);
    player.velocity = [0.; 3];
    player.facing = 0;
    run.sequence = player.last_sequence;
    if let Some(caster) = state
        .players
        .iter_mut()
        .find(|player| player.player_id == CASTER)
    {
        caster.position = physics::from_units([0, PLAYER_HALF_EXTENTS_UNITS[1], -3_000]);
    }
    run.zone = ZoneSimulation::from_snapshot(state, Arc::clone(&content))
        .map_err(|error| format!("the equipped subject did not restore: {error}"))?;

    let figure = match options.sex {
        Sex::Male => Figure::Male,
        Sex::Female => Figure::Female,
    };
    let mut missing = Vec::new();
    let bundle = match bundle(options, figure) {
        Ok(bundle) => {
            let durations: Vec<(String, f32)> = bundle.clips["clips"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|clip| {
                    #[allow(clippy::cast_possible_truncation)]
                    Some((
                        clip["name"].as_str()?.to_owned(),
                        clip["durationSeconds"].as_f64()? as f32,
                    ))
                })
                .collect();
            run.presenter.model_ready(Kind::Ranger, durations);
            let motions = Motions::parse(&bundle.clips.to_string())?;
            run.presenter.model_motions(Kind::Ranger, motions);
            check_bundle(&bundle, &mut run.checks);
            Some(bundle)
        }
        Err(error) => {
            missing.push(json!({
                "layer": "presentation",
                "what": "the figure's clips, clip times, blend layers and socket frames",
                "why": format!("its bundle is not fetched (scripts/fetch-kits.sh): {error}"),
            }));
            None
        }
    };

    // Idle, walk (the run under a snare: the zone's slowed movement), run, then a basic strike
    // pressed from a stand, sampled every tick from the press through its contact and recovery.
    run.hold("idle", SETTLE_TICKS, &STATE_SAMPLES)?;
    let mut state = run.zone.snapshot().map_err(|error| error.to_string())?;
    // Concussive Shot's snare, as the zone applies it: the zone's own slowed movement, which
    // takes the run below the clients' walk threshold (a player has no walk gait of its own).
    // Its caster has reached the level that teaches it.
    let Some(&mmorpg_core::Ability {
        effect: mmorpg_core::AbilityEffect::Snare { percent, duration },
        level,
        ..
    }) = mmorpg_core::ability::ability_by_id(ids::CONCUSSIVE_SHOT)
    else {
        return Err("Concussive Shot is no snare".to_owned());
    };
    for caster in state
        .players
        .iter_mut()
        .filter(|player| player.player_id == CASTER)
    {
        caster.combat.level = level;
    }
    let player = &mut state.players[0];
    player.combat.abilities.auras.push(Aura {
        ability: ids::CONCUSSIVE_SHOT,
        caster: EntityRef::Player(CASTER),
        remaining: duration,
        amount: percent,
    });
    run.sequence = player.last_sequence;
    run.zone = ZoneSimulation::from_snapshot(state, Arc::clone(&content))
        .map_err(|error| format!("the snared subject did not restore: {error}"))?;
    let forward = ZoneCommand::Move {
        forward: 1,
        strafe: 0,
        facing: 0,
    };
    run.command(forward)?;
    run.hold("walk", SETTLE_TICKS, &STATE_SAMPLES)?;
    let mut state = run.zone.snapshot().map_err(|error| error.to_string())?;
    let player = &mut state.players[0];
    player.combat.abilities.auras.clear();
    run.sequence = player.last_sequence;
    run.zone = ZoneSimulation::from_snapshot(state, Arc::clone(&content))
        .map_err(|error| format!("the subject did not restore: {error}"))?;
    run.zone.remove_player(CASTER);
    run.command(forward)?;
    run.hold("run", SETTLE_TICKS, &STATE_SAMPLES)?;
    run.command(ZoneCommand::Move {
        forward: 0,
        strafe: 0,
        facing: 0,
    })?;
    run.hold("stop", SETTLE_TICKS, &[])?;
    run.command(ZoneCommand::Swing {
        facing: 0,
        aim: None,
    })?;
    let pressed = run.zone.snapshot().map_err(|error| error.to_string())?.tick;
    let mut contact = None;
    let mut last = None;
    for _ in 0..u64::from(u16::MAX) {
        let projection = run.tick()?;
        let winding = run
            .zone
            .hitbox_debug()
            .strikes
            .iter()
            .any(|area| area.player == SUBJECT);
        if winding {
            run.sample("attack", &projection, None)?;
            last = run
                .samples
                .last()
                .map(|sample| sample["simulation"]["strike"].clone());
        } else if contact.is_none() {
            // The tick the pending strike resolved: its contact.
            contact = Some(projection.tick);
            let resolved = last.clone().map(|mut strike| {
                strike["resolved"] = json!(true);
                strike["ticksToContact"] = json!(0);
                strike["slash"]["sweptSegments"] = json!(trace::swept_frames(0));
                strike
            });
            run.sample("attack", &projection, resolved.as_ref())?;
        } else if projection.tick - contact.unwrap_or(0) <= RECOVERY_SAMPLES {
            run.sample("attack", &projection, None)?;
        } else {
            break;
        }
    }
    let contact = contact.ok_or("the strike never reached its contact")?;
    let predicted = last
        .as_ref()
        .and_then(|strike| strike["contactTick"].as_u64());
    if predicted != Some(contact) {
        run.checks.push(format!(
            "the strike resolved at tick {contact}, not at its pending contact {predicted:?}"
        ));
    }
    // A dodge roll sampled every tick and a jump every other (#1604), so a review follows the
    // hurt volumes through them as it does through the strike.
    run.hold("stop", 3 * SETTLE_TICKS, &[])?;
    run.command(ZoneCommand::Roll)?;
    let roll: Vec<u64> =
        (1..=u64::from(mmorpg_core::roll::ROLL_TICKS) + RECOVERY_SAMPLES).collect();
    run.hold("roll", roll.len() as u64, &roll)?;
    run.hold("stop", 3 * SETTLE_TICKS, &[])?;
    run.command(ZoneCommand::Jump)?;
    let jump: Vec<u64> = (1..=JUMP_SAMPLE_TICKS)
        .filter(|tick| tick % 2 == 1)
        .collect();
    run.hold("jump", JUMP_SAMPLE_TICKS, &jump)?;
    if bundle.is_some() && !run.presented {
        run.checks
            .push("the presenter drew no imported model for the subject".to_owned());
    }
    if !run.checks.is_empty() {
        return Err(format!("checks failed:\n{}", run.checks.join("\n")));
    }

    let main_hand = equipment.item(EquipmentSlot::MainHand);
    let family = main_hand
        .and_then(item_template)
        .and_then(|item| item.weapon)
        .unwrap_or(WeaponFamily::Unarmed);
    let named = main_hand.and_then(item_find).and_then(|find| find.named);
    let great = main_hand.and_then(GreatWeapon::of_item);
    let loadout = Loadout::of_class(options.class).holding(
        Some(family),
        named,
        great,
        equipment.item(EquipmentSlot::OffHand).is_some(),
    );
    let attachments = loadout.map_or(&[][..], Loadout::attachments);
    let outfit = Outfit::new(options.class, Some(&equipment));
    let (half_segment, radius) = physics::capsule_dimensions(physics::Vec3i::new(
        PLAYER_HALF_EXTENTS_UNITS[0],
        PLAYER_HALF_EXTENTS_UNITS[1],
        PLAYER_HALF_EXTENTS_UNITS[2],
    ));
    let sockets_used: BTreeSet<&str> = attachments
        .iter()
        .map(|at| at.socket)
        .chain(outfit.replaced())
        .chain([imported::BOW_HAND_SOCKET, imported::BOW_STOWED_SOCKET])
        .collect();
    let presentation_bundle = bundle.as_ref().map(|bundle| {
        let used_clips: BTreeSet<String> = run
            .samples
            .iter()
            .flat_map(|sample| {
                sample["presentation"]["layers"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default()
            })
            .filter_map(|layer| layer["clip"].as_str().map(str::to_owned))
            .collect();
        json!({
            "bundle": bundle.dir,
            "release": bundle.release,
            "files": bundle.files,
            "socketFrame": "each socket's transform in its joint's frame: metres, right-handed +Y up, rotation [x, y, z, w]",
            "sockets": bundle.sockets["sockets"].as_array().into_iter().flatten()
                .filter(|socket| socket["id"].as_str().is_some_and(|id| sockets_used.contains(id)))
                .cloned().collect::<Vec<_>>(),
            "clips": bundle.clips["clips"].as_array().into_iter().flatten()
                .filter(|clip| clip["name"].as_str().is_some_and(|name| used_clips.contains(name)))
                .map(|clip| json!({
                    "name": clip["name"],
                    "durationSeconds": clip["durationSeconds"],
                    "loop": clip["loop"],
                    "contact": clip["contact"],
                    "groundSpeedMetersPerSecond": clip["groundSpeedMetersPerSecond"],
                    "rootMotion": clip["rootMotion"],
                }))
                .collect::<Vec<_>>(),
        })
    });

    let prop = placed_prop().map_err(|error| error.to_string())?;
    let bounds = prop.bounds().map_err(|error| error.to_string())?;
    let collision_bytes = std::fs::read(workspace().join(PROP_COLLISION_FILE))
        .map_err(|error| format!("{PROP_COLLISION_FILE}: {error}"))?;
    let collision: Value = serde_json::from_slice(&collision_bytes)
        .map_err(|error| format!("{PROP_COLLISION_FILE}: {error}"))?;
    if !content.definition().static_meshes().contains(&prop) {
        return Err("the stage does not hold the exported prop".to_owned());
    }

    missing.extend([
        json!({
            "layer": "presentation",
            "what": "posed joint and socket world transforms",
            "why": "the export names each region's clip, time, weight and mask as the shared presenter plays them; joint poses are the bundle's clips evaluated at those times on its skeleton, which this exporter does not skin",
        }),
        json!({
            "layer": "simulation",
            "what": "a walk gait",
            "why": "a player runs (6.3 m/s) or backpedals (3.9 m/s); the walk samples are the run slowed by a 50% snare, the zone's slowed movement, below the clients' 3.2 m/s walk threshold",
        }),
        json!({
            "layer": "presentation",
            "what": "the prop's drawn mesh and presentation fallback",
            "why": "the prop is drawn from its asset-tooling bundle; the clients' fallback boxes while it loads are not exported",
        }),
    ]);

    Ok(json!({
        "format": FORMAT,
        "schemaVersion": SCHEMA_VERSION,
        "game": {
            "id": "mmorpg",
            "revision": options.game_revision,
            "protocolId": format!("{:08x}", mmorpg_protocol::PROTOCOL_ID),
            "contentRevision": format!("{:016x}", mmorpg_greyhaven::greyhaven_vale::content().revision()),
            "stageContentRevision": format!("{:016x}", content.revision()),
            "exporter": "crates/mmorpg-presentation/examples/export-gameplay-geometry.rs",
        },
        "frame": {
            "units": "unit",
            "unitsPerMetre": UNITS_PER_METRE,
            "presentationUnits": "metre",
            "handedness": "right-handed",
            "up": "+Y",
            "forward": "yaw 0 faces +Z; yaw turns toward +X",
            "yawUnitsPerTurn": 65_536,
            "tickHz": TICK_HZ,
            "origin": "the review stage's origin: flat ground at y = 0",
            "assetFrame": "a prop's parts: feet at y = 0, front toward +Z, units",
        },
        "camera": {
            "layer": "presentation",
            "rules": "mmorpg-client-model camera.rs OrbitCamera: behind the facing, pivoting above the body centre, shoulder offset to the right",
            "fieldOfViewDegrees": 50,
            "fieldOfViewSource": "both clients' default (native OrbitCamera, browser main camera); a player's setting may change it",
            "pivotHeightMetres": PIVOT_HEIGHT_METRES,
            "shoulderOffsetMetres": SHOULDER_OFFSET_METRES,
            "startDistanceMetres": OrbitCamera::default().distance(),
            "distanceRangeMetres": [MIN_DISTANCE_METRES, MAX_DISTANCE_METRES],
            "restingPitchRadians": RESTING_PITCH_RADIANS,
        },
        "subjects": [
            {
                "id": format!("humanoid.player.{}.{}.standard", options.class.name().to_lowercase(), match options.sex { Sex::Male => "male", Sex::Female => "female" }),
                "kind": "humanoid",
                "profiles": ["skinned-living-being", "modular-equipment"],
                "class": options.class.name(),
                "sex": format!("{:?}", options.sex),
                "equipment": EquipmentSlot::VARIANTS.iter().filter_map(|&slot| {
                    let item = equipment.item(slot)?;
                    Some(json!({
                        "slot": slot.name(),
                        "itemId": item.get(),
                        "name": item_template(item).map(|template| template.name),
                    }))
                }).collect::<Vec<_>>(),
                "simulation": {
                    "layer": "simulation",
                    "movementCollider": {
                        "shape": "capsule",
                        "axis": "+Y",
                        "halfSegmentUnits": r6(f64::from(half_segment)),
                        "radiusUnits": r6(f64::from(radius)),
                        "centre": "the body centre: the feet plus the box's half height",
                        "posture": "standing; each sample's movementCollider is trimmed by its posture (#1605, sim-movement posture): trimUnits [bottom, top] leave out the legs a rising jump tucks (30) and the top a roll or a low ceiling lowers (60 at most for a roll), centre and half segment following",
                        "source": "sim-foundation physics::capsule_dimensions(PLAYER_HALF_EXTENTS_UNITS), the Physics Engine character body",
                    },
                    "hurtVolume": {
                        "shape": "capsules",
                        "bodyPlan": "humanoid",
                        "parts": hurt::hurt_volumes(BodyPlan::Humanoid, HurtPose::Stand)
                            .iter()
                            .map(|volume| volume.part.name())
                            .collect::<Vec<_>>(),
                        "source": "sim-combat hurt::hurt_volumes and hurt::track_keys: the joint-chain skeleton (#1718), a capsule per segment between two rig joints (trunk, neck, head ball, collarbones, upper arms, forearms, hands, thighs, shins, feet), posed from the humanoid rig's clips per pose, and every 3 ticks of a strike, dodge roll, cast, jump or landing and over the cycle of each idle, walk or run loop from the body the shared presenter draws (#1604, #1645), placed by mmorpg-core's hurt_volume from the zone's pose, track tick and facing; every attack tests them (hitbox_debug, #1539)",
                    },
                    "perBoneHitboxes": true,
                    "strikeRules": strike_rules(family, WeaponLook::of_item(main_hand)),
                    "strikeSemantics": "a basic strike covers a body its slash (the weapon's segment every 1/120 s from 4 ticks before its contact to 2 after, segment contactSegment at the contact, aimed and turned to the facing) passes within radiusUnits of, tested once at its contact tick; while it winds up, sweptSegments counts the segments the blade has passed (the cut tick by tick); reach, halfWidth and band are a basic strike's broad phase, the sector a jumping strike slams and the clients' reach readout",
                },
                "presentation": {
                    "layer": "presentation",
                    "modelKind": "Ranger",
                    "figure": figure.character(),
                    "outfitPreset": outfit.preset(),
                    "armourDropOutfit": imported::DROP_ARMOR_OUTFIT,
                    "replacedArmourSockets": outfit.replaced(),
                    "loadout": loadout.map(Loadout::name),
                    "attachments": attachments.iter().map(|at| json!({
                        "item": at.item,
                        "socket": at.socket,
                    })).collect::<Vec<_>>(),
                    "scale": "the model is scaled to the collision height (heightMetres)",
                    "bundle": presentation_bundle,
                },
                "samples": run.samples,
            },
            {
                "id": format!("prop.{PROP_ASSET}"),
                "kind": "prop",
                "profiles": ["static"],
                "asset": PROP_ASSET,
                "authoredProxy": {
                    "layer": "authored-proxy",
                    "source": "asset-tooling's settlement.props descriptor proxies, written by content/greyhaven/authoring/collision.py",
                    "generator": collision["generator"],
                    "sources": collision["sources"],
                    "file": PROP_COLLISION_FILE,
                    "fileSha256": sha256_hex(&collision_bytes),
                    "frame": "asset frame: feet at y = 0, front toward +Z, units",
                    "parts": settlement_props::parts(PROP_ASSET).iter().map(|part| json!({
                        "name": part.name,
                        "verticesUnits": part.vertices,
                        "triangles": part.triangles,
                    })).collect::<Vec<_>>(),
                },
                "simulation": {
                    "layer": "simulation",
                    "shape": "triangle-mesh",
                    "source": "mmorpg-core greyhaven_vale::settlement_props::placed, inserted as sim-foundation RigidBody::static_mesh",
                    "colliderId": prop.id,
                    "placement": {
                        "originUnits": PROP_ORIGIN,
                        "yaw": PROP_YAW,
                        "yawRadians": r6(yaw_radians(PROP_YAW)),
                    },
                    "positionUnits": prop.position,
                    "verticesUnits": prop.vertices,
                    "triangles": prop.triangles,
                    "bounds": {
                        "centreUnits": bounds.position,
                        "halfExtentsUnits": bounds.half_extents,
                    },
                },
            },
        ],
        "catalogue": catalogue::catalogue(&options.bundles),
        "missing": missing,
        "checks": {
            "passed": [
                "every sampled body box is the player's PLAYER_HALF_EXTENTS_UNITS",
                "every winding strike's apex is the body's feet",
                "the strike resolved at its pending contact tick",
                "the drawn feet stay within 1.1 cm of the simulated feet",
                "bundle descriptors are metres, right-handed +Y up, facing +Z, with unit socket rotations, and match the kit's .sha256sums",
                "the stage holds the exported prop mesh",
            ],
            "pressedTick": pressed,
            "contactTick": contact,
        },
    }))
}

/// The export's bytes: pretty JSON and a final newline.
pub fn export_bytes(options: &Options) -> Result<Vec<u8>, String> {
    let value = export(options)?;
    let mut bytes = serde_json::to_vec_pretty(&value).map_err(|error| error.to_string())?;
    bytes.push(b'\n');
    Ok(bytes)
}

/// The checkout's commit, `-dirty` when it has changes; `MMORPG_GAME_REVISION` overrides it.
fn game_revision() -> Option<String> {
    if let Ok(revision) = std::env::var("MMORPG_GAME_REVISION") {
        return Some(revision);
    }
    let git = |args: &[&str]| {
        std::process::Command::new("git")
            .args(args)
            .current_dir(workspace())
            .output()
            .ok()
            .filter(|output| output.status.success())
            .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
    };
    let commit = git(&["rev-parse", "HEAD"])?;
    let dirty = git(&["status", "--porcelain"]).is_some_and(|status| !status.is_empty());
    Some(if dirty {
        format!("{commit}-dirty")
    } else {
        commit
    })
}

fn main() -> Result<(), String> {
    mmorpg_greyhaven::install();
    let mut options = Options {
        class: PlayerClass::Ranger,
        sex: Sex::Male,
        bundles: workspace().join("web/public/characters"),
        game_revision: game_revision(),
    };
    let (mut out, mut check) = (None, false);
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let mut value = || args.next().ok_or(format!("{arg} needs a value"));
        match arg.as_str() {
            "--class" => {
                let name = value()?;
                options.class = PlayerClass::VARIANTS
                    .iter()
                    .copied()
                    .find(|class| class.name().eq_ignore_ascii_case(&name))
                    .ok_or(format!("no class {name}"))?;
            }
            "--sex" => {
                options.sex = match value()?.as_str() {
                    "male" => Sex::Male,
                    "female" => Sex::Female,
                    other => return Err(format!("no sex {other}")),
                };
            }
            "--bundles" => options.bundles = PathBuf::from(value()?),
            "--out" => out = Some(PathBuf::from(value()?)),
            "--check" => check = true,
            other => return Err(format!("unknown argument {other}")),
        }
    }
    let bytes = export_bytes(&options)?;
    if check && export_bytes(&options)? != bytes {
        return Err("two exports of the same inputs differ".to_owned());
    }
    let hash = sha256_hex(&bytes);
    match out {
        Some(dir) => {
            std::fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
            std::fs::write(dir.join("gameplay-geometry.json"), &bytes)
                .map_err(|error| error.to_string())?;
            std::fs::write(
                dir.join("gameplay-geometry.json.sha256"),
                format!("{hash}  gameplay-geometry.json\n"),
            )
            .map_err(|error| error.to_string())?;
            eprintln!("{hash}  {}", dir.join("gameplay-geometry.json").display());
        }
        None => {
            use std::io::Write;
            std::io::stdout()
                .write_all(&bytes)
                .map_err(|error| error.to_string())?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whether the figure's bundle is fetched; a missing one fails with the fetch hint unless
    /// `MMORPG_ALLOW_MISSING_BUNDLES=1` allows skipping its presentation checks (#1158).
    fn bundle_fetched(options: &Options) -> bool {
        let dir = options.bundles.join(Figure::Male.character());
        if dir.is_dir() {
            return true;
        }
        assert!(
            std::env::var("MMORPG_ALLOW_MISSING_BUNDLES").as_deref() == Ok("1"),
            "{} is missing: run scripts/fetch-kits.sh, or set \
             MMORPG_ALLOW_MISSING_BUNDLES=1 to skip the checks that need it",
            dir.display()
        );
        eprintln!(
            "SKIPPED: the presentation checks ({} is not fetched)",
            dir.display()
        );
        false
    }

    fn samples<'a>(export: &'a Value, state: &str) -> Vec<&'a Value> {
        export["subjects"][0]["samples"]
            .as_array()
            .expect("samples")
            .iter()
            .filter(|sample| sample["state"] == state)
            .collect()
    }

    #[test]
    fn the_export_is_reproducible_and_carries_the_zones_own_shapes_and_timings() {
        mmorpg_greyhaven::install();
        let options = Options {
            class: PlayerClass::Ranger,
            sex: Sex::Male,
            bundles: workspace().join("web/public/characters"),
            game_revision: Some("test".to_owned()),
        };
        let bytes = export_bytes(&options).expect("the export runs");
        assert_eq!(
            export_bytes(&options).expect("the export runs again"),
            bytes,
            "two exports of the same inputs are byte-identical"
        );
        let export: Value = serde_json::from_slice(&bytes).expect("the export is JSON");
        assert_eq!(
            (&export["format"], &export["schemaVersion"]),
            (&json!(FORMAT), &json!(SCHEMA_VERSION))
        );
        assert_eq!(export["frame"]["unitsPerMetre"], UNITS_PER_METRE);
        assert_eq!(export["frame"]["tickHz"], TICK_HZ);

        // The movement capsule is the physics body's; the hurt volumes the hit tests' (#1539).
        let subject = &export["subjects"][0];
        let (half_segment, radius) = physics::capsule_dimensions(physics::Vec3i::new(
            PLAYER_HALF_EXTENTS_UNITS[0],
            PLAYER_HALF_EXTENTS_UNITS[1],
            PLAYER_HALF_EXTENTS_UNITS[2],
        ));
        let collider = &subject["simulation"]["movementCollider"];
        assert_eq!(collider["halfSegmentUnits"], f64::from(half_segment));
        assert_eq!(collider["radiusUnits"], f64::from(radius));
        assert_eq!(subject["simulation"]["hurtVolume"]["shape"], "capsules");
        assert_eq!(subject["simulation"]["perBoneHitboxes"], true);
        for sample in samples(&export, "idle") {
            let volumes = sample["simulation"]["hurtVolume"]["volumes"]
                .as_array()
                .expect("the sample's volumes");
            assert_eq!(
                volumes.len(),
                18,
                "the joint-chain skeleton's segments (#1718)"
            );
        }

        // Idle stands, walk is the snared run under the clients' walk threshold, run is the
        // zone's run speed.
        let run_speed = metres(f64::from(mmorpg_core::RUN_SPEED_UNITS_PER_SECOND));
        for (state, speed) in [("idle", 0.), ("walk", run_speed / 2.), ("run", run_speed)] {
            let sampled = samples(&export, state);
            assert_eq!(sampled.len(), STATE_SAMPLES.len(), "{state} samples");
            for sample in sampled {
                let simulation = &sample["simulation"];
                assert_eq!(
                    simulation["horizontalSpeedMetresPerSecond"], speed,
                    "{state} at tick {}",
                    sample["tick"]
                );
                let [x, y, z] = [0, 1, 2]
                    .map(|axis| simulation["centreUnits"][axis].as_i64().expect("a centre"));
                assert_eq!(
                    simulation["feetUnits"],
                    json!([x, y - i64::from(PLAYER_HALF_EXTENTS_UNITS[1]), z])
                );
                assert_eq!(
                    simulation["movementCollider"]["centreUnits"],
                    json!([x, y, z])
                );
            }
        }
        assert!(run_speed / 2. < imported::RUN_CLIP_SPEED && run_speed > imported::RUN_CLIP_SPEED);

        // The strike: the family row's reach, band and contact, the trace's slash, resolved at
        // its contact tick.
        let family = WeaponFamily::Dagger;
        let row = FamilyMelee::of(family);
        let attack = samples(&export, "attack");
        let winding: Vec<_> = attack
            .iter()
            .filter(|sample| sample["simulation"]["strike"].is_object())
            .collect();
        assert!(!winding.is_empty());
        let contact = export["checks"]["contactTick"].as_u64().expect("a contact");
        let pressed = export["checks"]["pressedTick"].as_u64().expect("a press");
        assert_eq!(contact - pressed, u64::from(row.chain[0].contact_ticks) + 1);
        let (_, trace) = strike_geometry(family, StrikeVariant::First, None);
        for sample in &winding {
            let strike = &sample["simulation"]["strike"];
            assert_eq!(strike["family"], "Dagger");
            assert_eq!(strike["variant"], "First");
            assert_eq!(strike["reachUnits"], row.chain[0].reach_units);
            assert_eq!(strike["bandUnits"], json!(row.band));
            assert_eq!(strike["contactTick"], contact);
            assert_eq!(strike["apexFeetUnits"], sample["simulation"]["feetUnits"]);
            assert_eq!(
                strike["slash"]["segmentsUnits"].as_array().map(Vec::len),
                Some(trace.segments.len())
            );
            // The blade's progress along the cut (#1603): none of it before the approach, two
            // frames a tick, through the contact frame at the contact.
            let to_contact = strike["ticksToContact"].as_u64().expect("ticks to contact");
            assert_eq!(
                strike["slash"]["sweptSegments"],
                json!(trace::swept_frames(
                    u16::try_from(to_contact).expect("short")
                ))
            );
            assert_eq!(strike["slash"]["contactSegment"], trace::CONTACT_FRAME);
        }
        let swept: Vec<_> = winding
            .iter()
            .map(|sample| sample["simulation"]["strike"]["slash"]["sweptSegments"].as_u64())
            .collect();
        assert!(swept.windows(2).all(|pair| pair[0] <= pair[1]), "{swept:?}");
        assert_eq!(swept.first(), Some(&Some(0)));
        assert_eq!(swept.last(), Some(&Some(trace::CONTACT_FRAME as u64 + 1)));
        assert_eq!(winding.last().expect("a strike")["tick"], contact);
        assert!(
            attack
                .iter()
                .filter(|sample| sample["tick"].as_u64() > Some(contact))
                .all(|sample| sample["simulation"]["strike"].is_null())
        );

        // The prop: the committed collision, placed as the zone places it.
        let prop = &export["subjects"][1];
        let placed = placed_prop().expect("the prop");
        assert_eq!(prop["simulation"]["verticesUnits"], json!(placed.vertices));
        assert_eq!(prop["simulation"]["triangles"], json!(placed.triangles));
        assert_eq!(
            prop["authoredProxy"]["parts"][0]["verticesUnits"],
            json!(settlement_props::parts(PROP_ASSET)[0].vertices)
        );

        if !bundle_fetched(&options) {
            return;
        }
        // The shared presenter plays the figure's idle, walk and run, and the strike's clip with
        // its authored contact frame within a frame of the zone's contact.
        let clips = Kind::Ranger.clips();
        for (state, clip) in [("idle", clips.idle), ("walk", clips.walk)] {
            for sample in samples(&export, state) {
                assert_eq!(sample["presentation"]["lower"]["clip"], clip, "{state}");
            }
        }
        let run = samples(&export, "run");
        assert!(
            run.last().expect("run")["presentation"]["lower"]["clip"]
                .as_str()
                .is_some_and(|clip| clip.starts_with("Run_")),
            "{}",
            run.last().expect("run")["presentation"]
        );
        let at_contact = attack
            .iter()
            .find(|sample| sample["tick"] == contact)
            .expect("a contact sample");
        let strike_clip = at_contact["presentation"]["lower"]["clip"].clone();
        assert!(
            melee_clips(family, StrikeVariant::First)
                .contains(&strike_clip.as_str().expect("a clip"))
        );
        let authored = subject["presentation"]["bundle"]["clips"]
            .as_array()
            .expect("clips")
            .iter()
            .find(|clip| clip["name"] == strike_clip)
            .and_then(|clip| clip["contact"]["seconds"].as_f64())
            .expect("the strike clip's contact");
        let shown = at_contact["presentation"]["lower"]["time"]
            .as_f64()
            .expect("a time");
        assert!(
            (shown - authored).abs() <= 1. / f64::from(TICK_HZ) + 1e-4,
            "the clip shows {shown} s at the zone's contact, its contact frame is {authored} s"
        );
        assert!(
            subject["presentation"]["bundle"]["files"]
                .as_array()
                .expect("files")
                .iter()
                .all(|file| file["matchesBundleDigest"] == true)
        );
    }
}
