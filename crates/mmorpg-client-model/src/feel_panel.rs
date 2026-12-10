//! The dev feel panel's model (#1763), shared by both clients: every knob of the movement feel
//! (`content/feel/movement.json`) and the combat feel (`content/feel/combat.json`, #1764), edited
//! in the files' own text so a saved preset keeps their notes and layout. Each change is checked
//! by the zone's own loaders ([`mmorpg_core::parse_movement_feel`],
//! [`mmorpg_core::parse_combat_feel`]) and applied live ([`mmorpg_core::set_live_feel`]): the
//! presentation reads it at once, and the client's own local zones and its predictor retune to
//! its authoritative part at the same tick boundary ([`mmorpg_core::live_tuning`]). The panel
//! decides nothing else; the clients draw it, and save its texts through the tuning loop (#1591).

/// Which tuning file a knob lives in.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FeelFile {
    Movement,
    Combat,
}

impl FeelFile {
    /// The file's path under `content/`.
    #[must_use]
    pub const fn path(self) -> &'static str {
        match self {
            Self::Movement => "feel/movement.json",
            Self::Combat => "feel/combat.json",
        }
    }
}

/// One knob: where its number sits in its file, its bounds and how it steps.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Knob {
    /// `section.key`, `[index]` appended for an array's entry.
    pub id: &'static str,
    pub file: FeelFile,
    /// The panel's group heading.
    pub group: &'static str,
    pub label: &'static str,
    pub unit: &'static str,
    section: &'static str,
    key: &'static str,
    index: Option<usize>,
    pub min: f64,
    pub max: f64,
    /// One click's change; milliseconds step by whole 60 Hz ticks.
    pub step: f64,
    /// Written without a fraction.
    integer: bool,
    /// The zone reads it (part of the content revision); otherwise presentation only.
    pub authoritative: bool,
}

const TICK_MS: f64 = 1_000. / 60.;

const fn knob(
    id: &'static str,
    file: FeelFile,
    group: &'static str,
    label: &'static str,
    unit: &'static str,
    (section, key, index): (&'static str, &'static str, Option<usize>),
    [min, max, step]: [f64; 3],
    authoritative: bool,
) -> Knob {
    Knob {
        id,
        file,
        group,
        label,
        unit,
        section,
        key,
        index,
        min,
        max,
        step,
        integer: step >= 1. || step == TICK_MS,
        authoritative,
    }
}

use FeelFile::{Combat, Movement};

/// Every knob, in the panel's order.
#[rustfmt::skip]
pub const KNOBS: &[Knob] = &[
    knob("walk.accelerate_ms", Movement, "Walk", "Start ramp", "ms", ("walk", "accelerate_ms", None), [0., 1_000., TICK_MS], true),
    knob("walk.stop_ms", Movement, "Walk", "Stop ramp", "ms", ("walk", "stop_ms", None), [0., 1_000., TICK_MS], true),
    knob("walk.backpedal_percent", Movement, "Walk", "Backpedal speed", "%", ("walk", "backpedal_percent", None), [10., 100., 1.], true),
    knob("walk.strafe_percent", Movement, "Walk", "Strafe speed", "%", ("walk", "strafe_percent", None), [10., 100., 1.], true),
    knob("walk.air_accelerate_ms", Movement, "Walk", "Air control", "ms", ("walk", "air_accelerate_ms", None), [0., 1_000., TICK_MS], true),
    knob("walk.coyote_ms", Movement, "Walk", "Coyote time", "ms", ("walk", "coyote_ms", None), [0., 983., TICK_MS], true),
    knob("walk.jump_buffer_ms", Movement, "Walk", "Jump buffer", "ms", ("walk", "jump_buffer_ms", None), [0., 983., TICK_MS], true),
    knob("roll.invulnerable_ms[0]", Movement, "Dodge roll", "Invulnerable from", "ms", ("roll", "invulnerable_ms", Some(0)), [0., 600., TICK_MS], true),
    knob("roll.invulnerable_ms[1]", Movement, "Dodge roll", "Invulnerable to", "ms", ("roll", "invulnerable_ms", Some(1)), [0., 600., TICK_MS], true),
    knob("roll.cancel_ms", Movement, "Dodge roll", "Jump cancels from", "ms", ("roll", "cancel_ms", None), [0., 600., TICK_MS], true),
    knob("turn.body_ms", Movement, "Body and camera", "Body turn", "ms", ("turn", "body_ms", None), [0., 500., 10.], false),
    knob("camera.follow_ms", Movement, "Body and camera", "Camera follow", "ms", ("camera", "follow_ms", None), [0., 500., 10.], false),
    knob("camera.vertical_follow_ms", Movement, "Body and camera", "Camera height follow", "ms", ("camera", "vertical_follow_ms", None), [0., 500., 10.], false),
    knob("camera.max_lag_m", Movement, "Body and camera", "Camera max lag", "m", ("camera", "max_lag_m", None), [0., 2., 0.05], false),
    knob("queue.window_ms", Combat, "Combat", "Queue window", "ms", ("queue", "window_ms", None), [0., 1_000., TICK_MS], true),
    knob("melee.magnetism_degrees", Combat, "Combat", "Melee magnetism", "°", ("melee", "magnetism_degrees", None), [0., 30., 1.], true),
    knob("melee.reach_tolerance_cm", Combat, "Combat", "Reach tolerance", "cm", ("melee", "reach_tolerance_cm", None), [0., 30., 1.], true),
    knob("hit_stop.frames[0]", Combat, "Hit feel", "Hit-stop, lightest", "frames", ("hit_stop", "frames", Some(0)), [0., 10., 1.], false),
    knob("hit_stop.frames[1]", Combat, "Hit feel", "Hit-stop, heaviest", "frames", ("hit_stop", "frames", Some(1)), [0., 10., 1.], false),
    knob("feedback.flash_ms", Combat, "Hit feel", "Flash", "ms", ("feedback", "flash_ms", None), [50., 1_000., 10.], false),
    knob("feedback.kick_cm", Combat, "Hit feel", "Camera kick", "cm", ("feedback", "kick_cm", None), [0., 20., 1.], false),
    knob("feedback.recoil_cm", Combat, "Hit feel", "Recoil", "cm", ("feedback", "recoil_cm", None), [0., 40., 1.], false),
    knob("feedback.settle_ms", Combat, "Hit feel", "Settle", "ms", ("feedback", "settle_ms", None), [0., 500., 10.], false),
    knob("sound.heavy_gain_db", Combat, "Hit feel", "Heavy hit gain", "dB", ("sound", "heavy_gain_db", None), [0., 12., 0.5], false),
    knob("sound.light_gain_db", Combat, "Hit feel", "Light hit gain", "dB", ("sound", "light_gain_db", None), [-12., 0., 0.5], false),
];

impl Knob {
    /// `value` within the bounds, on the knob's grid: whole ticks for milliseconds that the
    /// zone rounds to ticks, whole steps otherwise.
    #[must_use]
    pub fn snapped(&self, value: f64) -> f64 {
        let value = value.clamp(self.min, self.max);
        let snapped = if self.step == TICK_MS {
            ((value / TICK_MS).round() * TICK_MS).round()
        } else {
            (value / self.step).round() * self.step
        };
        snapped.clamp(self.min, self.max)
    }

    /// The span of the knob's number in `text`.
    fn span(&self, text: &str) -> Option<(usize, usize)> {
        let section = text.find(&format!("\"{}\":", self.section))?;
        let key = section + text[section..].find(&format!("\"{}\":", self.key))?;
        let mut at = key + self.key.len() + 3;
        let bytes = text.as_bytes();
        let skip = |at: &mut usize| {
            while bytes.get(*at).is_some_and(u8::is_ascii_whitespace) {
                *at += 1;
            }
        };
        skip(&mut at);
        if let Some(index) = self.index {
            if bytes.get(at) != Some(&b'[') {
                return None;
            }
            at += 1;
            for _ in 0..index {
                at += text[at..].find(',')? + 1;
            }
            skip(&mut at);
        }
        let end = at
            + text[at..]
                .find(|c: char| !(c.is_ascii_digit() || matches!(c, '-' | '+' | '.' | 'e' | 'E')))
                .unwrap_or(text.len() - at);
        (end > at).then_some((at, end))
    }

    fn format(&self, value: f64) -> String {
        if self.integer {
            #[allow(clippy::cast_possible_truncation)]
            let whole = value.round() as i64;
            whole.to_string()
        } else {
            let text = format!("{:.2}", value);
            let text = text.trim_end_matches('0');
            if text.ends_with('.') {
                format!("{text}0")
            } else {
                text.to_owned()
            }
        }
    }
}

/// The panel's two file texts, the saved ones they started from, and the last check's error.
#[derive(Clone, Debug)]
pub struct FeelPanel {
    movement: String,
    combat: String,
    saved: (String, String),
}

impl Default for FeelPanel {
    /// The panel over the files the game runs (the tuning loop's installed edit, if any).
    fn default() -> Self {
        let (movement, combat) = mmorpg_core::feel_sources();
        Self::from_texts(movement, combat)
    }
}

impl FeelPanel {
    /// A panel over these file texts, which count as saved.
    #[must_use]
    pub fn from_texts(movement: &str, combat: &str) -> Self {
        Self {
            movement: movement.to_owned(),
            combat: combat.to_owned(),
            saved: (movement.to_owned(), combat.to_owned()),
        }
    }

    /// The knob with `id`.
    #[must_use]
    pub fn knob(id: &str) -> Option<&'static Knob> {
        KNOBS.iter().find(|knob| knob.id == id)
    }

    fn text(&self, file: FeelFile) -> &str {
        match file {
            FeelFile::Movement => &self.movement,
            FeelFile::Combat => &self.combat,
        }
    }

    /// `knob`'s value in the panel's text.
    #[must_use]
    pub fn value(&self, knob: &Knob) -> Option<f64> {
        let text = self.text(knob.file);
        let (from, to) = knob.span(text)?;
        text[from..to].parse().ok()
    }

    /// Sets `id` to `value` (snapped into its bounds) and applies the feel live.
    ///
    /// # Errors
    /// An unknown knob, or what the loaders refuse (a roll window running backwards, a hit-stop
    /// falling from light to heavy): the panel then keeps its previous text and feel.
    pub fn set(&mut self, id: &str, value: f64) -> Result<(), String> {
        let (next, movement, combat) = self.edited_with(id, value)?;
        mmorpg_core::set_live_feel(Some(movement), Some(combat));
        *self = next;
        Ok(())
    }

    /// The panel with `id` set to `value`, and the feel it parses to.
    fn edited_with(
        &self,
        id: &str,
        value: f64,
    ) -> Result<(Self, mmorpg_core::MovementFeel, mmorpg_core::CombatFeel), String> {
        let knob = Self::knob(id).ok_or_else(|| format!("no feel knob {id}"))?;
        let text = self.text(knob.file);
        let (from, to) = knob
            .span(text)
            .ok_or_else(|| format!("{} has no {id}", knob.file.path()))?;
        let mut edited = text.to_owned();
        edited.replace_range(from..to, &knob.format(knob.snapped(value)));
        let mut next = self.clone();
        match knob.file {
            FeelFile::Movement => next.movement = edited,
            FeelFile::Combat => next.combat = edited,
        }
        let (movement, combat) = next.parsed()?;
        Ok((next, movement, combat))
    }

    /// Moves `id` one step up (`steps` > 0) or down, as a panel's buttons do.
    ///
    /// # Errors
    /// As [`Self::set`].
    pub fn step(&mut self, id: &str, steps: i32) -> Result<(), String> {
        let knob = Self::knob(id).ok_or_else(|| format!("no feel knob {id}"))?;
        let value = self.value(knob).unwrap_or(knob.min);
        self.set(id, value + f64::from(steps) * knob.step)
    }

    /// Checks both texts with the zone's loaders and makes them the live feel.
    ///
    /// # Errors
    /// What the loaders refuse; the live feel stays as it was.
    pub fn apply(&self) -> Result<(), String> {
        let (movement, combat) = self.parsed()?;
        mmorpg_core::set_live_feel(Some(movement), Some(combat));
        Ok(())
    }

    fn parsed(&self) -> Result<(mmorpg_core::MovementFeel, mmorpg_core::CombatFeel), String> {
        let movement = mmorpg_core::parse_movement_feel(&self.movement)
            .map_err(|error| format!("{}: {error}", FeelFile::Movement.path()))?;
        let combat = mmorpg_core::parse_combat_feel(&self.combat)
            .map_err(|error| format!("{}: {error}", FeelFile::Combat.path()))?;
        Ok((movement, combat))
    }

    /// Back to the saved files: their feel plays again.
    pub fn revert(&mut self) {
        self.movement.clone_from(&self.saved.0);
        self.combat.clone_from(&self.saved.1);
        // The saved texts loaded before, or were saved from a panel that checked them.
        let _ = self.apply();
    }

    /// The texts a "save as preset" writes: `(movement.json, combat.json)`.
    #[must_use]
    pub fn texts(&self) -> (&str, &str) {
        (&self.movement, &self.combat)
    }

    /// Whether the panel differs from the saved files.
    #[must_use]
    pub fn edited(&self) -> bool {
        self.movement != self.saved.0 || self.combat != self.saved.1
    }

    /// The texts were written as the tuning files.
    pub fn saved(&mut self) {
        self.saved = (self.movement.clone(), self.combat.clone());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn panel() -> FeelPanel {
        let (movement, combat) = mmorpg_core::feel_sources();
        FeelPanel::from_texts(movement, combat)
    }

    #[test]
    fn every_knob_reads_its_number_from_the_committed_files() {
        let panel = panel();
        for knob in KNOBS {
            let value = panel
                .value(knob)
                .unwrap_or_else(|| panic!("{} has no value", knob.id));
            assert!(
                (knob.min..=knob.max).contains(&value),
                "{}: {value}",
                knob.id
            );
        }
    }

    #[test]
    fn a_change_edits_only_its_number_and_the_loaders_check_it() {
        // The live feel is process-wide, so this test edits without applying.
        let edit = |panel: &FeelPanel, id: &str, value: f64| panel.edited_with(id, value);
        let (panel, _, _) = edit(&panel(), "walk.accelerate_ms", 160.).unwrap();
        let (panel, _, _) = edit(&panel, "roll.invulnerable_ms[1]", 300.).unwrap();
        let (panel, movement, _) = edit(&panel, "camera.max_lag_m", 0.83).unwrap();
        let (text, _) = panel.texts();
        assert!(text.contains("\"accelerate_ms\": 167,"), "{text}");
        assert!(text.contains("\"invulnerable_ms\": [67, 300]"), "{text}");
        assert!(text.contains("\"max_lag_m\": 0.85"), "{text}");
        let (saved, _) = mmorpg_core::feel_sources();
        assert_eq!(text.lines().count(), saved.lines().count());
        assert!(panel.edited());
        assert_eq!(movement.walk.accelerate_ticks, 10);
        assert_eq!(movement.walk.roll_invulnerable_ticks, [4, 18]);
        assert!((movement.camera.max_lag_metres - 0.85).abs() < 1e-9);

        // What the loaders refuse names why; the panel keeps its text.
        let error = edit(&panel, "hit_stop.frames[0]", 9.).unwrap_err();
        assert!(error.contains("rising"), "{error}");
        let (stepped, _, combat) = edit(&panel, "hit_stop.frames[1]", 5.).unwrap();
        let frames = FeelPanel::knob("hit_stop.frames[1]").unwrap();
        assert_eq!(stepped.value(frames), Some(5.));
        assert!((combat.hit_stop_seconds[1] - 5. / 60.).abs() < 1e-6);
        // Out of bounds snaps in.
        let (clamped, _, _) = edit(&panel, "walk.backpedal_percent", 140.).unwrap();
        let backpedal = FeelPanel::knob("walk.backpedal_percent").unwrap();
        assert_eq!(clamped.value(backpedal), Some(100.));
    }
}
