//! World-space interface: nameplates and NPC quest `!`/`?` markers above the
//! presented units, and floating combat text over the units it concerns. Which
//! texts a projection raises is the shared client rule
//! ([`mmorpg_client_model::combat_text`], #1234); this module only draws them.
//! Purely cosmetic: events are lossy, and everything shown already appears in
//! the frames and logs.
use egui::{Align2, Color32, FontId, Pos2};
use mmorpg_client_model::combat_text::{COMBAT_TEXT_MS, CombatTextFeed, MAX_FLOATING_TEXTS};
pub use mmorpg_client_model::combat_text::{CombatText, CombatTextKind};
use mmorpg_client_model::theme::{self, GameColors, Rgba};
use mmorpg_core::{EntityKind, EntityRef, QuestMarker, QuestSheet, ZoneSnapshot};
// std's on native targets; in a browser the page's clock (#1291).
use std::{collections::VecDeque, time::Duration};
use web_time::Instant;

/// How long a floating text lives.
pub const COMBAT_TEXT_LIFETIME: Duration = Duration::from_millis(COMBAT_TEXT_MS);

/// Where a unit's labels hang, above its presented head, in world metres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UnitLabel {
    pub entity: EntityRef,
    pub anchor: [f32; 3],
}

/// A world point's place on screen in egui points, or `None` behind the eye.
pub type Project<'a> = &'a dyn Fn([f32; 3]) -> Option<Pos2>;

/// A floating text's colour (the shared theme's `game.combat_text`) and size.
fn text_style(kind: CombatTextKind) -> (Color32, f32) {
    let size = match kind {
        CombatTextKind::Critical => 28.0,
        CombatTextKind::Periodic | CombatTextKind::Absorb | CombatTextKind::Miss => 17.0,
        CombatTextKind::Interrupt => 19.0,
        CombatTextKind::Block => 18.0,
        CombatTextKind::Cleave => 22.0,
        CombatTextKind::Flank => 24.0,
        CombatTextKind::Damage
        | CombatTextKind::Taken
        | CombatTextKind::Heal
        | CombatTextKind::GuardBreak
        | CombatTextKind::Mastery => 20.0,
    };
    (color(game().combat_text(kind)), size)
}

/// The in-game HUD palette of the shared theme (`content/ui/theme.json`, #1590).
pub fn game() -> &'static GameColors {
    &theme::shared().game
}

/// A theme colour for egui. This module also builds for the browser's WebGPU world, which has no
/// `ui::theme`.
pub fn color(rgba: Rgba) -> Color32 {
    let [r, g, b, a] = rgba.0;
    Color32::from_rgba_unmultiplied(r, g, b, a)
}

/// Floating combat texts alive now.
#[derive(Default)]
pub struct FloatingTexts {
    feed: CombatTextFeed,
    entries: VecDeque<(CombatText, Instant, usize)>,
    lane: usize,
}

impl FloatingTexts {
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Takes each newer projection's texts once.
    pub fn observe(&mut self, snapshot: &ZoneSnapshot, now: Instant) {
        for text in self.feed.observe(snapshot) {
            self.lane = self.lane.wrapping_add(1);
            self.entries.push_back((text, now, self.lane % 5));
        }
        while self.entries.len() > MAX_FLOATING_TEXTS {
            self.entries.pop_front();
        }
    }

    /// Texts still alive at `now`.
    pub fn alive(&mut self, now: Instant) -> impl Iterator<Item = &(CombatText, Instant, usize)> {
        self.entries
            .retain(|(_, born, _)| now.saturating_duration_since(*born) < COMBAT_TEXT_LIFETIME);
        self.entries.iter()
    }
}

/// Nameplate colour by disposition, as the target frame.
pub fn plate_color(kind: EntityKind, hostile: bool) -> Color32 {
    color(game().disposition(kind, hostile))
}

/// Labels this far from the eye are not drawn.
const LABEL_RANGE_METRES: f32 = 60.0;

/// Paints nameplates, quest markers and floating combat text behind every
/// interface window.
pub fn paint(
    ctx: &egui::Context,
    snapshot: &ZoneSnapshot,
    labels: &[UnitLabel],
    project: Project<'_>,
    eye: [f32; 3],
    names: &dyn Fn(EntityRef) -> String,
    quests: Option<&QuestSheet>,
    texts: &mut FloatingTexts,
    now: Instant,
) {
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Background,
        egui::Id::unique("world-labels"),
    ));
    let viewer = EntityRef::Player(snapshot.viewer_id);
    let anchor_of = |entity| labels.iter().find(|l| l.entity == entity);
    for label in labels {
        if label.entity == viewer {
            continue;
        }
        let Some(record) = snapshot
            .entities
            .iter()
            .find(|e| e.entity() == label.entity)
        else {
            continue;
        };
        if record.flags.dead {
            continue;
        }
        let distance = label
            .anchor
            .iter()
            .zip(eye)
            .map(|(a, e)| (a - e) * (a - e))
            .sum::<f32>()
            .sqrt();
        if distance > LABEL_RANGE_METRES {
            continue;
        }
        let Some(at) = project(label.anchor) else {
            continue;
        };
        let fade = (1.0 - (distance - LABEL_RANGE_METRES * 0.7) / (LABEL_RANGE_METRES * 0.3))
            .clamp(0.0, 1.0);
        let alpha = |c: Color32| c.gamma_multiply(fade);
        let targeted = snapshot.viewer.target == Some(label.entity);
        let name = names(label.entity);
        let color = plate_color(record.kind, record.flags.hostile);
        let size = if targeted { 15.0 } else { 13.0 };
        // A dark offset copy keeps the name legible over bright sky and grass.
        painter.text(
            at + egui::vec2(1.0, 1.0),
            Align2::CENTER_BOTTOM,
            &name,
            FontId::proportional(size),
            alpha(Color32::from_black_alpha(200)),
        );
        let rect = painter.text(
            at,
            Align2::CENTER_BOTTOM,
            &name,
            FontId::proportional(size),
            alpha(color),
        );
        let marker = match label.entity {
            EntityRef::Npc(npc) => quests
                .and_then(|sheet| sheet.markers.iter().find(|m| m.npc == npc))
                .map(|m| m.marker),
            _ => None,
        };
        if let Some(marker) = marker {
            let (glyph, color) = match marker {
                QuestMarker::Available => ("!", Color32::from_rgb(255, 210, 0)),
                QuestMarker::Complete => ("?", Color32::from_rgb(255, 210, 0)),
                QuestMarker::InProgress => ("?", Color32::from_gray(170)),
            };
            let top = Pos2::new(at.x, rect.top() - 2.0);
            painter.text(
                top + egui::vec2(2.0, 2.0),
                Align2::CENTER_BOTTOM,
                glyph,
                FontId::proportional(34.0),
                alpha(Color32::from_black_alpha(220)),
            );
            painter.text(
                top,
                Align2::CENTER_BOTTOM,
                glyph,
                FontId::proportional(34.0),
                alpha(color),
            );
        }
    }
    for (text, born, lane) in texts.alive(now) {
        let Some(at) = anchor_of(text.anchor).and_then(|l| project(l.anchor)) else {
            continue;
        };
        let age =
            now.saturating_duration_since(*born).as_secs_f32() / COMBAT_TEXT_LIFETIME.as_secs_f32();
        let (color, size) = text_style(text.kind);
        let drift = (*lane as f32 - 2.0) * 16.0;
        let at = at + egui::vec2(drift, -22.0 - age * 48.0);
        let fade = (1.0 - (age - 0.6).max(0.0) / 0.4).clamp(0.0, 1.0);
        painter.text(
            at + egui::vec2(1.5, 1.5),
            Align2::CENTER_BOTTOM,
            &text.text,
            FontId::proportional(size),
            Color32::from_black_alpha(220).gamma_multiply(fade),
        );
        painter.text(
            at,
            Align2::CENTER_BOTTOM,
            &text.text,
            FontId::proportional(size),
            color.gamma_multiply(fade),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mmorpg_core::{CreatureId, ZoneEvent, ZoneId, ZoneSimulation, greyhaven_vale};

    #[test]
    fn a_projection_floats_its_texts_once_for_their_lifetime() {
        let content = greyhaven_vale::content();
        let mut zone = ZoneSimulation::with_content(ZoneId::new(1), content).unwrap();
        zone.add_player(1).unwrap();
        zone.advance_tick().unwrap();
        let mut snapshot = zone.snapshot_for_player(1).unwrap();
        let wolf = EntityRef::Creature(CreatureId::new(1));
        let you = EntityRef::Player(1);
        snapshot.events = vec![
            ZoneEvent::DamageDealt {
                source: you,
                target: wolf,
                amount: 12,
                critical: true,
            },
            ZoneEvent::DamageTaken {
                source: wolf,
                target: you,
                amount: 4,
                critical: false,
            },
        ];
        let mut floating = FloatingTexts::default();
        let now = Instant::now();
        floating.observe(&snapshot, now);
        floating.observe(&snapshot, now);
        let anchors: Vec<_> = floating.alive(now).map(|(text, ..)| text.anchor).collect();
        assert_eq!(anchors, [wolf, you], "a tick is taken once, over its units");
        assert_eq!(floating.alive(now + COMBAT_TEXT_LIFETIME).count(), 0);
    }
}
