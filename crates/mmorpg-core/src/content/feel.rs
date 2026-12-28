//! Movement feel as content (#1763): `content/feel/movement.json`, one tuning file of the loop
//! (#1591). The walk's ramps and speeds, the jump's forgiveness and the dodge roll's windows are
//! authoritative ([`sim_movement::Feel`], read by every zone and by the movement predictor, and
//! part of the content revision); the drawn body's turn and the camera's follow are presentation
//! only and stay out of the revision.

use std::sync::{LazyLock, PoisonError, RwLock};

use serde::Deserialize;

use crate::CombatFeel;
use crate::content::sources::{self, File, Sources, shape};

const SOURCE: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../content/feel/movement.json"
));

const PATH: &str = "feel/movement.json";

/// The shoulder camera's follow (presentation only), time constants in seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraFeel {
    /// How long the view's pivot takes to close most (1 − 1/e) of a horizontal gap to the body.
    pub follow_seconds: f64,
    /// The same for height: a slower vertical follow softens the rise of a jump or a step.
    pub vertical_follow_seconds: f64,
    /// The farthest the pivot trails the body, in metres; a larger gap (a teleport) snaps.
    pub max_lag_metres: f64,
}

impl CameraFeel {
    /// A rigid camera: the pivot is always on the body (before #1763).
    pub const RIGID: Self = Self {
        follow_seconds: 0.,
        vertical_follow_seconds: 0.,
        max_lag_metres: 0.,
    };
}

/// Every movement-feel value of the tuning file.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MovementFeel {
    /// The authoritative walk, jump and roll feel.
    pub walk: sim_movement::Feel,
    /// How long a drawn body takes to close most of a turn of its facing (presentation only).
    pub body_turn_seconds: f64,
    pub camera: CameraFeel,
}

impl MovementFeel {
    /// The feel before #1763: instant walk, no forgiveness, a snapped body and a rigid camera.
    pub const INSTANT: Self = Self {
        walk: sim_movement::Feel::INSTANT,
        body_turn_seconds: 0.,
        camera: CameraFeel::RIGID,
    };
}

#[derive(Deserialize)]
#[cfg_attr(feature = "schemas", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct Source {
    version: u32,
    #[serde(default, rename = "note")]
    _note: sources::Note,
    walk: Walk,
    roll: Roll,
    turn: Turn,
    camera: Camera,
}

/// The walk and jump (authoritative).
#[derive(Deserialize)]
#[cfg_attr(feature = "schemas", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct Walk {
    #[serde(default, rename = "note")]
    _note: sources::Note,
    /// Backpedalling speed, percent of the 6.3 m/s run (10–100).
    backpedal_percent: u8,
    /// Pure strafing speed, percent of the run (10–100).
    strafe_percent: u8,
    /// Ground: rest to the run speed (0–1000 ms).
    accelerate_ms: u32,
    /// Ground: the run speed to rest, and the braking of a reversal (0–1000 ms).
    stop_ms: u32,
    /// Air: a run speed's worth of change in any direction (0–1000 ms).
    air_accelerate_ms: u32,
    /// How long after walking off an edge a jump still fires (0–983 ms).
    coyote_ms: u32,
    /// How long a jump pressed too early waits to fire (0–983 ms).
    jump_buffer_ms: u32,
}

/// The dodge roll's windows (authoritative); the roll lasts 600 ms.
#[derive(Deserialize)]
#[cfg_attr(feature = "schemas", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct Roll {
    #[serde(default, rename = "note")]
    _note: sources::Note,
    /// `[from, to)` into the roll through which hostile damage misses; equal for none.
    invulnerable_ms: [u32; 2],
    /// From this far into the roll a jump press ends it and jumps; 600 for never.
    cancel_ms: u32,
}

/// The drawn body's turn (presentation only).
#[derive(Deserialize)]
#[cfg_attr(feature = "schemas", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct Turn {
    #[serde(default, rename = "note")]
    _note: sources::Note,
    /// Time constant of the drawn body catching up with its facing (0–500 ms).
    body_ms: u32,
}

/// The shoulder camera's follow (presentation only).
#[derive(Deserialize)]
#[cfg_attr(feature = "schemas", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct Camera {
    #[serde(default, rename = "note")]
    _note: sources::Note,
    /// Time constant of the horizontal follow (0–500 ms).
    follow_ms: u32,
    /// Time constant of the vertical follow (0–500 ms).
    vertical_follow_ms: u32,
    /// The farthest the view trails the body (0–2 m).
    max_lag_m: f64,
}

/// `ms` in whole ticks, rounded to nearest; `None` past `max_ms`.
fn ticks(ms: u32, max_ms: u32) -> Option<u16> {
    (ms <= max_ms).then(|| {
        let ticks = (u64::from(ms) * u64::from(crate::TICK_HZ) + 500) / 1000;
        u16::try_from(ticks).unwrap_or(u16::MAX)
    })
}

fn seconds(ms: u32, max_ms: u32, name: &str) -> Result<f64, String> {
    if ms > max_ms {
        return Err(format!("{name} {ms} is over {max_ms} ms"));
    }
    Ok(f64::from(ms) / 1000.)
}

/// Parses a movement-feel file's text, as the loop and the feel panel check an edit.
///
/// # Errors
/// Why the text is no movement feel.
pub fn parse_movement_feel(text: &str) -> Result<MovementFeel, String> {
    let source: Source = serde_json::from_str(text).map_err(|error| error.to_string())?;
    if source.version != 1 {
        return Err(format!("unknown version {}", source.version));
    }
    let Walk {
        backpedal_percent,
        strafe_percent,
        accelerate_ms,
        stop_ms,
        air_accelerate_ms,
        coyote_ms,
        jump_buffer_ms,
        ..
    } = source.walk;
    let window = |ms: u32, name: &str, max: u32| {
        ticks(ms, max).ok_or_else(|| format!("walk.{name} {ms} is over {max} ms"))
    };
    let short = |ms: u32, name: &str| {
        window(ms, name, 983).map(|ticks| u8::try_from(ticks).unwrap_or(u8::MAX))
    };
    let roll_ms = u32::from(sim_movement::roll::ROLL_TICKS) * 1000 / u32::from(crate::TICK_HZ);
    let roll_tick = |ms: u32, name: &str| {
        ticks(ms, roll_ms).ok_or_else(|| format!("roll.{name} {ms} is past the {roll_ms} ms roll"))
    };
    let [from, to] = source.roll.invulnerable_ms;
    let walk = sim_movement::Feel {
        backpedal_percent,
        strafe_percent,
        accelerate_ticks: window(accelerate_ms, "accelerate_ms", 1000)?,
        stop_ticks: window(stop_ms, "stop_ms", 1000)?,
        air_accelerate_ticks: window(air_accelerate_ms, "air_accelerate_ms", 1000)?,
        coyote_ticks: short(coyote_ms, "coyote_ms")?,
        jump_buffer_ticks: short(jump_buffer_ms, "jump_buffer_ms")?,
        roll_invulnerable_ticks: [
            roll_tick(from, "invulnerable_ms")?,
            roll_tick(to, "invulnerable_ms")?,
        ],
        roll_cancel_ticks: roll_tick(source.roll.cancel_ms, "cancel_ms")?,
    };
    if !walk.is_valid() {
        return Err(
            "walk speeds are 10–100 % of the run and roll.invulnerable_ms runs forward".to_owned(),
        );
    }
    let max_lag_metres = source.camera.max_lag_m;
    if !(0. ..=2.).contains(&max_lag_metres) {
        return Err(format!(
            "camera.max_lag_m {max_lag_metres} is outside 0–2 m"
        ));
    }
    Ok(MovementFeel {
        walk,
        body_turn_seconds: seconds(source.turn.body_ms, 500, "turn.body_ms")?,
        camera: CameraFeel {
            follow_seconds: seconds(source.camera.follow_ms, 500, "camera.follow_ms")?,
            vertical_follow_seconds: seconds(
                source.camera.vertical_follow_ms,
                500,
                "camera.vertical_follow_ms",
            )?,
            max_lag_metres,
        },
    })
}

/// The file the loader reads (#1591).
pub(crate) fn files() -> Vec<File> {
    vec![File::new(PATH, "movement-feel", SOURCE, shape::<Source>)]
}

/// The movement feel of `sources`.
pub(crate) fn load(sources: Sources) -> Result<MovementFeel, String> {
    parse_movement_feel(sources.text(PATH, SOURCE)).map_err(|error| format!("{PATH}: {error}"))
}

#[cfg(feature = "schemas")]
pub(crate) fn schemas() -> Vec<(&'static str, schemars::Schema)> {
    vec![("movement-feel", schemars::schema_for!(Source))]
}

static FEEL: LazyLock<MovementFeel> =
    LazyLock::new(|| load(sources::active()).expect("committed movement feel is valid"));

/// The dev feel panel's live movement and combat feel (#1763), over the files' while set.
static LIVE: RwLock<Option<(MovementFeel, CombatFeel)>> = RwLock::new(None);

/// The movement feel every zone, predictor and client starts from: the tuning file's, or while
/// a dev feel panel tunes it live ([`set_live`]), the panel's. A zone keeps the feel its content
/// was built with until it is retuned ([`crate::ZoneSimulation::retune`]).
#[must_use]
pub fn movement() -> MovementFeel {
    live().map_or(*FEEL, |(movement, _)| movement)
}

/// The movement and combat feel a dev feel panel set, if any.
#[must_use]
pub fn live() -> Option<(MovementFeel, CombatFeel)> {
    *LIVE.read().unwrap_or_else(PoisonError::into_inner)
}

/// A dev feel panel's live movement and combat feel (#1763), `None` to go back to the files'. Network
/// hosts never set it: it is for a client's own local zones (the browser's local host and sandbox).
pub fn set_live(feel: Option<(MovementFeel, CombatFeel)>) {
    *LIVE.write().unwrap_or_else(PoisonError::into_inner) = feel;
}

/// The tuning file's text: the compiled-in file, or the tuning loop's installed edit (#1591).
#[must_use]
pub fn source() -> &'static str {
    sources::active().text(PATH, SOURCE)
}

/// A fingerprint of an authoritative feel for the content revision: an edit to the tuning file
/// changes every zone's revision; the presentation's turn and camera do not.
pub(crate) fn fingerprint(walk: sim_movement::Feel) -> [u64; 4] {
    let [from, to] = walk.roll_invulnerable_ticks;
    [
        u64::from(walk.backpedal_percent) << 8 | u64::from(walk.strafe_percent),
        u64::from(walk.accelerate_ticks) << 32
            | u64::from(walk.stop_ticks) << 16
            | u64::from(walk.air_accelerate_ticks),
        u64::from(walk.coyote_ticks) << 8 | u64::from(walk.jump_buffer_ticks),
        u64::from(from) << 32 | u64::from(to) << 16 | u64::from(walk.roll_cancel_ticks),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_committed_feel_loads_and_rejects_what_cannot_hold() {
        let feel = movement();
        assert!(feel.walk.is_valid());
        assert!(feel.walk.accelerate_ticks > 0, "{feel:?}");
        let late = SOURCE.replacen("\"cancel_ms\": 433", "\"cancel_ms\": 700", 1);
        assert!(
            parse_movement_feel(&late)
                .unwrap_err()
                .contains("cancel_ms")
        );
        let slow = SOURCE.replacen("\"strafe_percent\": 90", "\"strafe_percent\": 5", 1);
        assert!(parse_movement_feel(&slow).is_err());
    }
}
