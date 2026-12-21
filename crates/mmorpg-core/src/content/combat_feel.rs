//! Combat feel as content (#1764): `content/feel/combat.json`, one tuning file of the loop
//! (#1591). The ability queue window and the basic strike's forgiveness are authoritative
//! ([`CombatRules`], read by every authored zone and the prediction that runs its rules, and part
//! of the content revision); the hit-stop, the hit feedback and the hit sounds' weights are
//! presentation only ([`CombatFeel`]) and stay out of the revision.

use std::sync::{LazyLock, PoisonError, RwLock};

use serde::Deserialize;

use crate::content::sources::{self, File, Sources, shape};

const SOURCE: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../content/feel/combat.json"
));

const PATH: &str = "feel/combat.json";

/// A full turn in yaw units.
const TURN: u32 = 65_536;

/// The longest queue window, in milliseconds: a second, so a held press never outlives a long
/// global cooldown's last moment by much.
pub const MAX_QUEUE_WINDOW_MS: u32 = 1_000;
/// The widest aim magnetism, in degrees.
pub const MAX_MAGNETISM_DEGREES: u32 = 30;
/// The longest reach tolerance, in centimetres (units).
pub const MAX_REACH_TOLERANCE_CM: u32 = 30;

/// The authoritative combat feel a zone plays by (#1764): its ability queue window and its basic
/// strikes' forgiveness. Content built in code keeps [`Self::NONE`] unless it names one.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub struct CombatRules {
    /// An ability pressed while the global cooldown or the player's own cast has at most this
    /// many ticks left waits among the pending intents and resolves the first tick it may,
    /// instead of being refused. 0 refuses it.
    pub queue_window_ticks: u16,
    /// A basic strike's blade that misses a body turns toward it by at most this many yaw units
    /// (65 536 a turn) and traces again: a small, deterministic aim magnetism.
    pub magnetism_yaw: u16,
    /// A basic strike's blade passes this much closer (units, centimetres) to the hurt volumes
    /// than its traced thickness: the reach tolerance.
    pub reach_tolerance_units: u16,
}

impl CombatRules {
    /// No queue and no forgiveness: before #1764.
    pub const NONE: Self = Self {
        queue_window_ticks: 0,
        magnetism_yaw: 0,
        reach_tolerance_units: 0,
    };

    /// Whether every value lies within the file's bounds.
    #[must_use]
    pub const fn is_valid(self) -> bool {
        self.queue_window_ticks as u32 * 1_000 / crate::TICK_HZ as u32 <= MAX_QUEUE_WINDOW_MS
            && self.magnetism_yaw as u32 * 360 / TURN <= MAX_MAGNETISM_DEGREES
            && self.reach_tolerance_units as u32 <= MAX_REACH_TOLERANCE_CM
    }
}

/// The hit feedback of the heaviest blow (presentation only), seconds and metres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HitFeedback {
    /// How long the struck body's impact flash lasts.
    pub flash_seconds: f64,
    /// The viewer's camera kick.
    pub kick_metres: f64,
    /// The struck body's recoil, away from the attacker.
    pub recoil_metres: f64,
    /// How long kick and recoil take to settle after the hit-stop.
    pub settle_seconds: f64,
}

/// Every combat-feel value of the tuning file.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CombatFeel {
    /// The authoritative queue window and melee forgiveness.
    pub rules: CombatRules,
    /// The hit-stop of the lightest and the heaviest weapon, in seconds (presentation only).
    pub hit_stop_seconds: [f32; 2],
    pub feedback: HitFeedback,
    /// The hit sound of a heavy and a light weapon against the bundle's, in decibels.
    pub heavy_gain_db: f32,
    pub light_gain_db: f32,
}

#[derive(Deserialize)]
#[cfg_attr(feature = "schemas", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct Source {
    version: u32,
    #[serde(default, rename = "note")]
    _note: sources::Note,
    queue: Queue,
    melee: Melee,
    hit_stop: HitStop,
    feedback: Feedback,
    sound: Sound,
}

/// The ability queue window (authoritative).
#[derive(Deserialize)]
#[cfg_attr(feature = "schemas", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct Queue {
    #[serde(default, rename = "note")]
    _note: sources::Note,
    /// How close to the end of the global cooldown or a cast a press waits (0–1000 ms).
    window_ms: u32,
}

/// The basic strike's forgiveness (authoritative).
#[derive(Deserialize)]
#[cfg_attr(feature = "schemas", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct Melee {
    #[serde(default, rename = "note")]
    _note: sources::Note,
    /// The farthest a missing blade turns toward a body (0–30°).
    magnetism_degrees: u32,
    /// How much closer than its thickness the blade reaches (0–30 cm).
    reach_tolerance_cm: u32,
}

/// The hit-stop (presentation only).
#[derive(Deserialize)]
#[cfg_attr(feature = "schemas", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct HitStop {
    #[serde(default, rename = "note")]
    _note: sources::Note,
    /// 60 Hz frames the lightest and the heaviest weapon's blow holds (0–10, rising).
    frames: [u32; 2],
}

/// The hit feedback (presentation only).
#[derive(Deserialize)]
#[cfg_attr(feature = "schemas", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct Feedback {
    #[serde(default, rename = "note")]
    _note: sources::Note,
    /// The impact flash's length (50–1000 ms).
    flash_ms: u32,
    /// The heaviest blow's camera kick (0–20 cm).
    kick_cm: u32,
    /// The heaviest blow's recoil of the struck body (0–40 cm).
    recoil_cm: u32,
    /// Kick and recoil settling after the hit-stop (0–500 ms).
    settle_ms: u32,
}

/// The hit sounds' weights (presentation only).
#[derive(Deserialize)]
#[cfg_attr(feature = "schemas", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct Sound {
    #[serde(default, rename = "note")]
    _note: sources::Note,
    /// A heavy weapon's hit against the bundle's (0–12 dB).
    heavy_gain_db: f32,
    /// A light weapon's hit against the bundle's (−12–0 dB).
    light_gain_db: f32,
}

fn within(value: u32, [low, high]: [u32; 2], name: &str, unit: &str) -> Result<u32, String> {
    if (low..=high).contains(&value) {
        Ok(value)
    } else {
        Err(format!("{name} {value} is outside {low}–{high} {unit}"))
    }
}

fn parse(text: &str) -> Result<CombatFeel, String> {
    let source: Source = serde_json::from_str(text).map_err(|error| error.to_string())?;
    if source.version != 1 {
        return Err(format!("unknown version {}", source.version));
    }
    let window = within(
        source.queue.window_ms,
        [0, MAX_QUEUE_WINDOW_MS],
        "queue.window_ms",
        "ms",
    )?;
    let degrees = within(
        source.melee.magnetism_degrees,
        [0, MAX_MAGNETISM_DEGREES],
        "melee.magnetism_degrees",
        "°",
    )?;
    let tolerance = within(
        source.melee.reach_tolerance_cm,
        [0, MAX_REACH_TOLERANCE_CM],
        "melee.reach_tolerance_cm",
        "cm",
    )?;
    // Rounded to the nearest tick and yaw unit; every bound keeps them inside u16.
    let rules = CombatRules {
        queue_window_ticks: ((window * u32::from(crate::TICK_HZ) + 500) / 1_000) as u16,
        magnetism_yaw: ((degrees * TURN + 180) / 360) as u16,
        reach_tolerance_units: tolerance as u16,
    };
    let [light, heavy] = source.hit_stop.frames;
    within(light, [0, 10], "hit_stop.frames", "frames")?;
    within(heavy, [light, 10], "hit_stop.frames", "frames (rising)")?;
    let frame = |frames: u32| frames as f32 / 60.;
    let Feedback {
        flash_ms,
        kick_cm,
        recoil_cm,
        settle_ms,
        ..
    } = source.feedback;
    let feedback = HitFeedback {
        flash_seconds: f64::from(within(flash_ms, [50, 1_000], "feedback.flash_ms", "ms")?)
            / 1_000.,
        kick_metres: f64::from(within(kick_cm, [0, 20], "feedback.kick_cm", "cm")?) / 100.,
        recoil_metres: f64::from(within(recoil_cm, [0, 40], "feedback.recoil_cm", "cm")?) / 100.,
        settle_seconds: f64::from(within(settle_ms, [0, 500], "feedback.settle_ms", "ms")?)
            / 1_000.,
    };
    let Sound {
        heavy_gain_db,
        light_gain_db,
        ..
    } = source.sound;
    if !(0. ..=12.).contains(&heavy_gain_db) || !(-12. ..=0.).contains(&light_gain_db) {
        return Err(format!(
            "sound gains {heavy_gain_db} / {light_gain_db} dB are outside 0–12 / −12–0 dB"
        ));
    }
    Ok(CombatFeel {
        rules,
        hit_stop_seconds: [frame(light), frame(heavy)],
        feedback,
        heavy_gain_db,
        light_gain_db,
    })
}

/// The file the loader reads (#1591).
pub(crate) fn files() -> Vec<File> {
    vec![File::new(PATH, "combat-feel", SOURCE, shape::<Source>)]
}

/// The combat feel of `sources`.
pub(crate) fn load(sources: Sources) -> Result<CombatFeel, String> {
    parse(sources.text(PATH, SOURCE)).map_err(|error| format!("{PATH}: {error}"))
}

/// Parses a combat-feel file's text, as the loop and a feel panel check an edit.
///
/// # Errors
/// Why the text is no combat feel.
pub fn parse_combat_feel(text: &str) -> Result<CombatFeel, String> {
    parse(text)
}

#[cfg(feature = "schemas")]
pub(crate) fn schemas() -> Vec<(&'static str, schemars::Schema)> {
    vec![("combat-feel", schemars::schema_for!(Source))]
}

static FEEL: LazyLock<CombatFeel> =
    LazyLock::new(|| load(sources::active()).expect("committed combat feel is valid"));

/// The dev feel panel's live combat feel (#1763), over the file's while set.
static LIVE: RwLock<Option<CombatFeel>> = RwLock::new(None);

/// The combat feel every authored zone and both clients start from: the tuning file's, or while
/// a dev feel panel tunes it live ([`set_live`]), the panel's.
#[must_use]
pub fn combat() -> CombatFeel {
    live().unwrap_or(*FEEL)
}

/// The combat feel a dev feel panel set, if any.
#[must_use]
pub fn live() -> Option<CombatFeel> {
    *LIVE.read().unwrap_or_else(PoisonError::into_inner)
}

/// A dev feel panel's live combat feel (#1763), `None` to go back to the file's. Network hosts
/// never set it.
pub fn set_live(feel: Option<CombatFeel>) {
    *LIVE.write().unwrap_or_else(PoisonError::into_inner) = feel;
}

/// The tuning file's text: the compiled-in file, or the tuning loop's installed edit (#1591).
#[must_use]
pub fn source() -> &'static str {
    sources::active().text(PATH, SOURCE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_committed_feel_loads_and_rejects_what_cannot_hold() {
        let feel = combat();
        assert!(feel.rules.is_valid());
        assert_eq!(feel.rules.queue_window_ticks, 24, "{feel:?}");
        assert_eq!(feel.rules.reach_tolerance_units, 10);
        assert_eq!(feel.rules.magnetism_yaw, 1_820);
        assert!(feel.hit_stop_seconds[0] < feel.hit_stop_seconds[1]);
        let long = SOURCE.replacen("\"window_ms\": 400", "\"window_ms\": 1500", 1);
        assert!(parse(&long).unwrap_err().contains("window_ms"));
        let falling = SOURCE.replacen("\"frames\": [2, 4]", "\"frames\": [4, 2]", 1);
        assert!(parse(&falling).unwrap_err().contains("rising"));
        let wide = SOURCE.replacen("\"magnetism_degrees\": 10", "\"magnetism_degrees\": 45", 1);
        assert!(parse(&wide).is_err());
    }
}
