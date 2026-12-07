//! The unit frames' words (#1231): the target frame's heading and state, the held shield guard
//! and the experience line. Both clients drew these on their own and had drifted; each reads
//! only the received projection.
use mmorpg_core::{EntitySnapshot, GuardView, StrikeHeight, TICK_HZ, ViewerState};

/// What the authoritative held guard is doing.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GuardState {
    /// The zone blocks blows in the held lane.
    Protecting,
    /// Held but not set: airborne or stunned.
    Suspended,
    /// Recovering from a guard break.
    Broken,
}

/// How the HUD shows the viewer's held shield guard (#156).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GuardDisplay {
    pub lane: StrikeHeight,
    pub state: GuardState,
    /// `Guarding high`, `Guard low (not set)` or `Guard broken 1.5 s`.
    pub label: String,
}

/// A lane's word.
#[must_use]
pub const fn lane_name(lane: StrikeHeight) -> &'static str {
    match lane {
        StrikeHeight::High => "high",
        StrikeHeight::Middle => "middle",
        StrikeHeight::Low => "low",
    }
}

/// The held guard's display, or `None` while no lane is held.
#[must_use]
pub fn guard_display(guard: GuardView) -> Option<GuardDisplay> {
    let lane = guard.raised?;
    let (state, label) = if guard.broken > 0 {
        let seconds = f32::from(guard.broken) / f32::from(TICK_HZ);
        (GuardState::Broken, format!("Guard broken {seconds:.1} s"))
    } else if guard.protecting {
        (
            GuardState::Protecting,
            format!("Guarding {}", lane_name(lane)),
        )
    } else {
        (
            GuardState::Suspended,
            format!("Guard {} (not set)", lane_name(lane)),
        )
    };
    Some(GuardDisplay { lane, state, label })
}

/// The experience line: `Level 3 · 120 / 400 XP`, or `Level 20 · Maximum level`.
#[must_use]
pub fn experience_text(viewer: &ViewerState) -> String {
    if viewer.experience_to_next_level == 0 {
        format!("Level {} · Maximum level", viewer.level)
    } else {
        format!(
            "Level {} · {} / {} XP",
            viewer.level, viewer.experience, viewer.experience_to_next_level
        )
    }
}

/// The experience bar's fill, 0–1; full at the maximum level.
#[must_use]
pub fn experience_fill(viewer: &ViewerState) -> f32 {
    if viewer.experience_to_next_level == 0 {
        1.0
    } else {
        (viewer.experience as f32 / viewer.experience_to_next_level as f32).clamp(0.0, 1.0)
    }
}

pub(crate) fn capitalised(name: &str) -> String {
    let mut chars = name.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

/// The target frame's heading for a target called `name`: `Grey wolf · level 3`, with
/// ` · tapped` when another player claimed it; just the name while `unit` is out of sight.
#[must_use]
pub fn target_title(name: &str, unit: Option<&EntitySnapshot>) -> String {
    let name = capitalised(name);
    match unit {
        Some(unit) if unit.flags.tapped_by_other => {
            format!("{name} · level {} · tapped", unit.level)
        }
        Some(unit) => format!("{name} · level {}", unit.level),
        None => name,
    }
}

/// What the target frame says instead of a health bar: `Out of sight` or `Dead`; `None` while
/// the target is alive in sight and its bar shows.
#[must_use]
pub fn target_status(unit: Option<&EntitySnapshot>) -> Option<&'static str> {
    match unit {
        None => Some("Out of sight"),
        Some(unit) if unit.flags.dead => Some("Dead"),
        Some(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::snapshot;
    use mmorpg_core::{EntityFlags, EntityKind};

    #[test]
    fn the_guard_shows_its_lane_and_whether_it_protects() {
        let guard = |raised, protecting, broken| GuardView {
            raised,
            protecting,
            broken,
        };
        assert_eq!(guard_display(guard(None, true, 0)), None);
        let shown = guard_display(guard(Some(StrikeHeight::Low), true, 0)).unwrap();
        assert_eq!(
            (shown.state, shown.label.as_str()),
            (GuardState::Protecting, "Guarding low")
        );
        let shown = guard_display(guard(Some(StrikeHeight::High), false, 0)).unwrap();
        assert_eq!(
            (shown.state, shown.label.as_str()),
            (GuardState::Suspended, "Guard high (not set)")
        );
        // A break outranks protection and counts its recovery down.
        let shown = guard_display(guard(Some(StrikeHeight::Middle), true, 90)).unwrap();
        assert_eq!(shown.lane, StrikeHeight::Middle);
        assert_eq!(
            (shown.state, shown.label.as_str()),
            (GuardState::Broken, "Guard broken 1.5 s")
        );
    }

    #[test]
    fn the_experience_line_names_the_cap() {
        let mut viewer = snapshot(1, 1).viewer;
        viewer.level = 3;
        viewer.experience = 120;
        viewer.experience_to_next_level = 400;
        assert_eq!(experience_text(&viewer), "Level 3 · 120 / 400 XP");
        assert!((experience_fill(&viewer) - 0.3).abs() < 1e-6);
        viewer.level = 20;
        viewer.experience_to_next_level = 0;
        assert_eq!(experience_text(&viewer), "Level 20 · Maximum level");
        assert!((experience_fill(&viewer) - 1.0).abs() < f32::EPSILON);
    }

    #[test]
    fn the_target_frame_names_level_claim_and_sight() {
        let mut unit = EntitySnapshot {
            kind: EntityKind::Creature,
            id: 7,
            appearance: 0,
            position: [0; 3],
            velocity: [0; 3],
            facing: 0,
            level: 3,
            health_percent: 100,
            flags: EntityFlags::default(),
        };
        assert_eq!(
            target_title("grey wolf", Some(&unit)),
            "Grey wolf · level 3"
        );
        assert_eq!(target_status(Some(&unit)), None);
        unit.flags.tapped_by_other = true;
        assert_eq!(
            target_title("grey wolf", Some(&unit)),
            "Grey wolf · level 3 · tapped"
        );
        unit.flags.dead = true;
        assert_eq!(target_status(Some(&unit)), Some("Dead"));
        assert_eq!(target_title("ärger", None), "Ärger");
        assert_eq!(target_status(None), Some("Out of sight"));
    }
}
