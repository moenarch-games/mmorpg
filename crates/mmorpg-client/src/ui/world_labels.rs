//! World-space interface: nameplates (name, level and a slim health bar, #1651) and NPC quest
//! `!`/`?` markers above the presented units, and floating combat text over the units it
//! concerns. Which units carry a plate and where a crowd's plates go
//! ([`mmorpg_client_model::nameplates`]) and which texts a projection raises
//! ([`mmorpg_client_model::combat_text`], #1234) are shared client rules; this module only draws
//! them.
//! Purely cosmetic: events are lossy, and everything shown already appears in
//! the frames and logs.
use egui::{Align2, Color32, FontId, Pos2};
use mmorpg_client_model::combat_text::{COMBAT_TEXT_MS, CombatTextFeed, MAX_FLOATING_TEXTS};
pub use mmorpg_client_model::combat_text::{CombatText, CombatTextKind};
use mmorpg_client_model::nameplates::{self, NameplateOptions};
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

/// What the nameplates read besides the projection: the stored options, the motion preference
/// and the selection's locally predicted health, shown until the zone answers.
#[derive(Clone, Copy, Debug, Default)]
pub struct PlateInput {
    pub options: NameplateOptions,
    pub reduced_motion: bool,
    pub provisional: Option<(EntityRef, f32)>,
}

/// How long lost health lingers as a shrinking trail behind the fill.
const TRAIL_SECONDS: f32 = 0.45;

/// Text with a one-pixel dark outline: legible over bright sky and grass and dark interiors
/// alike, without a block behind it.
pub fn outlined(
    painter: &egui::Painter,
    at: Pos2,
    galley: &std::sync::Arc<egui::Galley>,
    alpha: f32,
) {
    outlined_by(painter, at, galley, alpha, 1.0);
}

fn outlined_by(
    painter: &egui::Painter,
    at: Pos2,
    galley: &std::sync::Arc<egui::Galley>,
    alpha: f32,
    width: f32,
) {
    let shadow = color(game().nameplate.shadow).gamma_multiply(alpha);
    for offset in [
        [-1.0, 0.0],
        [1.0, 0.0],
        [0.0, -1.0],
        [0.0, 1.0],
        [1.0, 1.0],
        [-0.7, -0.7],
        [0.7, -0.7],
        [-0.7, 0.7],
    ] {
        painter.galley_with_override_text_color(
            at + egui::vec2(offset[0], offset[1]) * width,
            galley.clone(),
            shadow,
        );
    }
    painter.galley(at, galley.clone(), Color32::WHITE);
}

/// The shared bar shape of the slim nameplate bars and the larger unit frame bars (#1651): a dark
/// rounded backing with a one-pixel edge, the trail of health just lost and the current fill,
/// both from the left.
pub fn bar_shape(
    painter: &egui::Painter,
    rect: egui::Rect,
    fill: f32,
    trail: Option<f32>,
    fill_color: Color32,
    edge: Color32,
    alpha: f32,
) {
    let plate = &game().nameplate;
    let radius = (rect.height() * 0.5).min(3.0);
    painter.rect_filled(rect, radius, color(plate.backing).gamma_multiply(alpha));
    let inner = rect.shrink(1.0);
    let share = |value: f32| {
        egui::Rect::from_min_size(
            inner.min,
            egui::vec2(inner.width() * value.clamp(0.0, 1.0), inner.height()),
        )
    };
    if let Some(trail) = trail.filter(|trail| *trail > fill) {
        painter.rect_filled(
            share(trail),
            radius - 1.0,
            color(plate.trail).gamma_multiply(alpha),
        );
    }
    if fill > 0.0 {
        painter.rect_filled(share(fill), radius - 1.0, fill_color.gamma_multiply(alpha));
        // A faint top light gives the fill a little depth.
        let top = share(fill);
        painter.rect_filled(
            egui::Rect::from_min_size(top.min, egui::vec2(top.width(), top.height() * 0.4)),
            radius - 1.0,
            Color32::from_white_alpha(26).gamma_multiply(alpha),
        );
    }
    painter.rect_stroke(
        rect,
        radius,
        egui::Stroke::new(1.0, edge.gamma_multiply(alpha)),
        egui::StrokeKind::Inside,
    );
}

/// Paints nameplates, quest markers and floating combat text behind every
/// interface window.
#[allow(clippy::too_many_arguments)]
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
    input: PlateInput,
) {
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Background,
        egui::Id::unique("world-labels"),
    ));
    let anchor_of = |entity| labels.iter().find(|l| l.entity == entity);
    let marker_of = |entity| match entity {
        EntityRef::Npc(npc) => quests
            .and_then(|sheet| sheet.markers.iter().find(|m| m.npc == npc))
            .map(|m| m.marker),
        _ => None,
    };
    // The shared rules: which units carry a plate, how loud, and where a crowd's plates go.
    let mut views = Vec::new();
    let mut candidates = Vec::new();
    let mut points = Vec::new();
    for label in labels {
        let Some(record) = snapshot
            .entities
            .iter()
            .find(|e| e.entity() == label.entity)
        else {
            continue;
        };
        let distance = label
            .anchor
            .iter()
            .zip(eye)
            .map(|(a, e)| (a - e) * (a - e))
            .sum::<f32>()
            .sqrt();
        let Some(at) = project(label.anchor) else {
            continue;
        };
        let marker = marker_of(label.entity);
        if marker.is_some() && !record.flags.dead && distance <= nameplates::RANGE_METRES {
            // Quest markers show whatever the plate setting, over the plate when it has one.
            points.push((label.entity, at, distance));
        }
        let Some(view) = nameplates::plate(
            snapshot,
            record,
            &names(label.entity),
            marker.is_some(),
            input.options,
        ) else {
            continue;
        };
        let scale = input.options.scale * nameplates::distance_scale(distance);
        let size = nameplates::plate_size(&view, scale);
        candidates.push(nameplates::Candidate {
            x: at.x,
            y: at.y,
            distance,
            emphasis: view.emphasis,
            width: size.width,
            height: size.height,
        });
        views.push((view, size));
    }
    let screen = ctx.content_rect();
    let (placed, _) = nameplates::arrange(&candidates, [screen.width(), screen.height()]);
    let plate = &game().nameplate;
    let mut tops: Vec<(EntityRef, Pos2, f32)> = Vec::with_capacity(placed.len());
    for spot in &placed {
        let (view, size) = &views[spot.index];
        let alpha = spot.alpha
            * if view.emphasis == nameplates::Emphasis::Quiet {
                0.82
            } else {
                1.0
            };
        let bottom = Pos2::new(spot.x, spot.y);
        // The bar, when it shows, sits at the bottom; the name line above it.
        let mut name_bottom = bottom.y;
        if let Some(health) = view.health {
            let shown = input
                .provisional
                .filter(|(entity, _)| *entity == view.entity)
                .map_or(f32::from(health), |(_, hp)| hp);
            let bar = egui::Rect::from_center_size(
                Pos2::new(bottom.x, bottom.y - size.bar_height / 2.0),
                egui::vec2(size.bar_width, size.bar_height),
            );
            let trail = (!input.reduced_motion).then(|| {
                ctx.animate_value_with_time(
                    egui::Id::unique(("nameplate-trail", view.entity)),
                    shown,
                    TRAIL_SECONDS,
                ) / 100.0
            });
            let edge = if view.selected() {
                color(plate.edge_selected)
            } else {
                color(plate.edge)
            };
            bar_shape(
                &painter,
                bar,
                shown / 100.0,
                trail,
                color(view.tone.health_color()),
                edge,
                alpha,
            );
            name_bottom = bar.top() - size.gap;
        }
        let name = painter.layout_no_wrap(
            view.name.clone(),
            FontId::proportional(size.name),
            color(view.name_color()).gamma_multiply(alpha),
        );
        let level = view.level.map(|level| {
            painter.layout_no_wrap(
                level.to_string(),
                FontId::proportional(size.level),
                color(plate.level).gamma_multiply(alpha),
            )
        });
        let space = size.name * 0.3;
        let line_width = name.size().x + level.as_ref().map_or(0.0, |level| level.size().x + space);
        let left = bottom.x - line_width / 2.0;
        let name_top = name_bottom - name.size().y;
        if let Some(level) = &level {
            // The level sits on the name's baseline, smaller and muted.
            let at = Pos2::new(left, name_bottom - level.size().y - size.name * 0.06);
            outlined(&painter, at, level, alpha);
        }
        let name_left = left + level.as_ref().map_or(0.0, |level| level.size().x + space);
        outlined(&painter, Pos2::new(name_left, name_top), &name, alpha);
        tops.push((view.entity, Pos2::new(bottom.x, name_top), alpha));
    }
    // Quest markers over their NPC's plate, or its anchor when it shows none.
    for (entity, at, distance) in points {
        let Some(marker) = marker_of(entity) else {
            continue;
        };
        let (top, alpha) = tops.iter().find(|(plated, ..)| *plated == entity).map_or(
            (at, nameplates::distance_alpha(distance)),
            |(_, top, alpha)| (*top, *alpha),
        );
        let (glyph, tint) = match marker {
            QuestMarker::Available => ("!", plate.quest),
            QuestMarker::Complete => ("?", plate.quest),
            QuestMarker::InProgress => ("?", plate.quest_in_progress),
        };
        // The plate kept room for it; a quest NPC without a plate hangs it at its anchor.
        let size = theme::shared().nameplate.marker
            * input.options.scale
            * nameplates::distance_scale(distance);
        let galley = painter.layout_no_wrap(
            glyph.to_owned(),
            FontId::proportional(size),
            color(tint).gamma_multiply(alpha),
        );
        let at = Pos2::new(top.x - galley.size().x / 2.0, top.y - galley.size().y);
        outlined_by(&painter, at, &galley, alpha, 2.0);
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
    use mmorpg_core::{CreatureId, ZoneEvent, ZoneId, ZoneSimulation};
    use mmorpg_greyhaven::greyhaven_vale;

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
