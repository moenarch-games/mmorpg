//! The native load graph overlay (#1810): F2 toggles it (or `MMORPG_LOAD_OVERLAY=1`), Shift+F2
//! writes the JSON export. The browser's `?loading` overlay shows the same summary: per tier the
//! nodes coloured by state with their totals, the pending loads, the unplanned loads the plan
//! claims to cover, what the first world frame waited for, and a timeline of the longest loads.

use mmorpg_presentation::load_graph::{NodeState, Summary, Tier};

const CELL: f32 = 4.;
const WIDTH: f32 = 380.;

fn state_colour(letter: char) -> egui::Color32 {
    match letter {
        'q' => egui::Color32::from_rgb(0x7a, 0x74, 0xb8),
        'f' => egui::Color32::from_rgb(0xe0, 0xa4, 0x3a),
        'd' => egui::Color32::from_rgb(0x5a, 0xa0, 0xd8),
        'u' => egui::Color32::from_rgb(0x7f, 0xd6, 0xc4),
        'w' => egui::Color32::from_rgb(0x62, 0xcf, 0x6c),
        'x' => egui::Color32::from_rgb(0xe2, 0x53, 0x4b),
        _ => egui::Color32::from_rgb(0x36, 0x40, 0x4b),
    }
}

fn tier_colour(tier: Option<Tier>) -> egui::Color32 {
    match tier {
        Some(Tier::Picker) => egui::Color32::from_rgb(0xf2, 0xc1, 0x4e),
        Some(Tier::Entry) => egui::Color32::from_rgb(0x62, 0xcf, 0x6c),
        Some(Tier::Spawn) => egui::Color32::from_rgb(0x5a, 0xa0, 0xd8),
        Some(Tier::Neighbours) => egui::Color32::from_rgb(0xa5, 0x8a, 0xe0),
        Some(Tier::Rest) => egui::Color32::from_rgb(0x8c, 0x97, 0xa3),
        None => egui::Color32::from_rgb(0xe2, 0x53, 0x4b),
    }
}

fn megabytes(bytes: u64) -> String {
    // Shown rounded; exactness beyond a decimal is noise here.
    #[allow(clippy::cast_precision_loss)]
    let bytes = bytes as f64;
    if bytes >= 1_048_576. {
        format!("{:.1} MB", bytes / 1_048_576.)
    } else {
        format!("{:.0} kB", bytes / 1024.)
    }
}

/// One cell per node, coloured by state.
fn grid(ui: &mut egui::Ui, states: &str) {
    // A cell count per row from the width in cells.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let columns = (WIDTH / CELL) as usize;
    let rows = states.chars().count().div_ceil(columns).max(1);
    #[allow(clippy::cast_precision_loss)]
    let (rect, _) =
        ui.allocate_exact_size(egui::vec2(WIDTH, rows as f32 * CELL), egui::Sense::hover());
    let painter = ui.painter_at(rect);
    for (index, letter) in states.chars().enumerate() {
        #[allow(clippy::cast_precision_loss)]
        let at = rect.min
            + egui::vec2(
                (index % columns) as f32 * CELL,
                (index / columns) as f32 * CELL,
            );
        painter.rect_filled(
            egui::Rect::from_min_size(at, egui::vec2(CELL - 1., CELL - 1.)),
            0.,
            state_colour(letter),
        );
    }
}

/// The longest loads as bars over time by tier, with the phase changes as lines.
fn timeline(ui: &mut egui::Ui, summary: &Summary) {
    let spans = &summary.timeline;
    #[allow(clippy::cast_precision_loss)]
    let height = spans.len().max(1) as f32 * 5. + 14.;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(WIDTH, height), egui::Sense::hover());
    let painter = ui.painter_at(rect);
    let end = spans
        .iter()
        .map(|span| span.end_ms.unwrap_or(span.start_ms))
        .chain(summary.phases.iter().map(|(_, at)| *at))
        .fold(1., f64::max);
    // Screen coordinates from milliseconds.
    #[allow(clippy::cast_possible_truncation)]
    let x = |ms: f64| rect.min.x + ((ms / end) * f64::from(WIDTH - 2.)) as f32;
    for (row, span) in spans.iter().enumerate() {
        #[allow(clippy::cast_precision_loss)]
        let y = rect.min.y + row as f32 * 5. + 12.;
        let colour = if span.state == NodeState::Failed {
            state_colour('x')
        } else {
            tier_colour(span.tier)
        };
        let from = x(span.start_ms);
        let to = x(span.end_ms.unwrap_or(end)).max(from + 1.);
        painter.rect_filled(
            egui::Rect::from_min_max(egui::pos2(from, y), egui::pos2(to, y + 4.)),
            0.,
            colour,
        );
    }
    for (phase, at) in &summary.phases {
        let at = x(*at);
        painter.vline(
            at,
            rect.y_range(),
            egui::Stroke::new(1., egui::Color32::from_white_alpha(110)),
        );
        painter.text(
            egui::pos2(at + 2., rect.min.y),
            egui::Align2::LEFT_TOP,
            phase.name(),
            egui::FontId::monospace(9.),
            egui::Color32::from_white_alpha(170),
        );
    }
}

/// Shows the overlay for this pass.
pub fn show(ctx: &egui::Context) {
    let summary = crate::load_graph::summary();
    egui::Window::new("Load graph")
        .anchor(egui::Align2::RIGHT_TOP, egui::vec2(-12., 12.))
        .resizable(false)
        .collapsible(true)
        .default_width(WIDTH)
        .show(ctx, |ui| {
            ui.style_mut().override_font_id = Some(egui::FontId::monospace(11.));
            ui.label(format!(
                "{} · {} · Shift+F2 writes {}",
                summary.client,
                summary.phase.name(),
                crate::load_graph::export_path().display()
            ));
            egui::ScrollArea::vertical()
                .max_height(640.)
                .show(ui, |ui| {
                    for tier in &summary.tiers {
                        let span = if tier.span_ms > 0. {
                            format!(" · {:.0} ms", tier.span_ms)
                        } else {
                            String::new()
                        };
                        let state = match tier.completed_in {
                            Some(phase) => format!(" · done in {}", phase.name()),
                            None if tier.active > 0 => format!(" · {} active", tier.active),
                            None => String::new(),
                        };
                        ui.label(format!(
                            "{} {}: {}/{} · {}{span}{state}",
                            tier.tier,
                            tier.name,
                            tier.done,
                            tier.nodes,
                            megabytes(tier.bytes)
                        ));
                        if !tier.states.is_empty() {
                            grid(ui, &tier.states);
                        }
                    }
                    if let Some(first) = &summary.first_frame {
                        let waited = first
                            .enter_ms
                            .map(|enter| {
                                format!(" {:.0} ms after Enter World", first.at_ms - enter)
                            })
                            .unwrap_or_default();
                        ui.strong(format!("First world frame{waited}; blocked by"));
                        for blocker in first.blockers.iter().take(10) {
                            ui.label(format!(
                                "  {} {:.0} ms{}",
                                blocker.id,
                                blocker.ms,
                                if blocker.planned { "" } else { " (unplanned)" }
                            ));
                        }
                        if !first.entry_missing.is_empty() {
                            ui.label(format!(
                                "T0/T1 not done at the first frame: {}",
                                first.entry_missing.len()
                            ));
                        }
                    }
                    for (title, ids) in [
                        ("Pending", &summary.pending),
                        ("Unplanned (findings)", &summary.findings),
                    ] {
                        if ids.is_empty() {
                            continue;
                        }
                        ui.strong(format!("{title}: {}", ids.len()));
                        for id in ids.iter().take(8) {
                            ui.label(format!("  {id}"));
                        }
                    }
                    ui.strong("Timeline (longest loads by tier)");
                    timeline(ui, &summary);
                });
        });
}
