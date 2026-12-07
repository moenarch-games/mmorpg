//! The native HUD's arrangement and its editor (#1650, Atlas 5.2.i1650).
//!
//! Each HUD panel stays an `egui::Area` laid out by egui's own containers; this module only
//! decides where the area goes and at what scale. It reads the shared preference definition
//! (`mmorpg_client_model::hud_layout`): a panel at its default anchor keeps the native default
//! placement, a moved one goes to its saved anchor and offset, and [`hud_layout::place`] keeps it
//! inside the window. A panel's scale is an egui layer transform, which scales input with it.
//!
//! **Edit HUD** (game menu) shows a labelled handle over every panel, placeholders for the
//! target frame and party, and a toolbar with visibility, scale, opacity, Save, Cancel and Reset
//! HUD to defaults. Edits apply to a draft until saved; the world keeps running, and while the
//! editor is open the interface owns pointer and keyboard (`GameUi::windows_open`), so a drag
//! never turns the camera, moves the character or attacks.
use super::theme;
use egui::{Align2, Color32, Pos2, Rect, RichText, Sense, Stroke, Vec2, emath::TSTransform};
use mmorpg_client_model::hud_layout::{
    self, Anchor, EFFECTIVE_SCALE, HudLayout, HudWidget, INTERFACE_SCALE, MIN_HANDLE, NUDGE,
    NUDGE_FAST, OPACITY, PANEL_SCALE, Placement, SCALE_STEP,
};

/// The area id of `widget`'s panel.
#[must_use]
pub fn area_id(widget: HudWidget) -> egui::Id {
    egui::Id::unique(("hud", widget.id()))
}

/// The saved arrangement, the editor's draft while it is open, and where each panel was drawn.
pub struct HudArrangement {
    saved: HudLayout,
    editor: Option<Editor>,
    /// Each panel's on-screen rectangle when last drawn, for the editor's handles.
    rects: [Option<Rect>; 7],
}

struct Editor {
    draft: HudLayout,
    selected: HudWidget,
}

impl HudArrangement {
    #[must_use]
    pub fn new(saved: HudLayout) -> Self {
        Self {
            saved,
            editor: None,
            rects: [None; 7],
        }
    }

    /// The arrangement the preferences now hold; an open editor keeps its draft.
    pub fn set_saved(&mut self, layout: HudLayout) {
        self.saved = layout;
    }

    /// The arrangement drawn this frame: the editor's draft while it is open.
    #[must_use]
    pub fn layout(&self) -> &HudLayout {
        self.editor
            .as_ref()
            .map_or(&self.saved, |editor| &editor.draft)
    }

    #[must_use]
    pub fn editing(&self) -> bool {
        self.editor.is_some()
    }

    /// Opens Edit HUD over the saved arrangement.
    pub fn begin_edit(&mut self) {
        self.editor = Some(Editor {
            draft: self.saved.clone(),
            selected: HudWidget::PlayerFrame,
        });
    }

    /// Closes Edit HUD, discarding the draft; returns whether it was open.
    pub fn cancel(&mut self) -> bool {
        self.editor.take().is_some()
    }

    /// Where `widget` was last drawn.
    #[must_use]
    pub fn rect(&self, widget: HudWidget) -> Option<Rect> {
        self.rects[widget as usize]
    }

    /// Whether `widget` shows this frame; a hidden panel loses its edit handle.
    pub fn shown(&mut self, widget: HudWidget) -> bool {
        let shown = self.layout().shown(widget);
        if !shown {
            self.rects[widget as usize] = None;
        }
        shown
    }

    /// Forgets where `widget` was drawn: it is absent this frame (no target, no party).
    pub fn absent(&mut self, widget: HudWidget) {
        self.rects[widget as usize] = None;
    }

    /// `widget`'s area for this frame (check [`Self::shown`] first). `fallback` is the native
    /// default placement (as `egui::Area::anchor` takes it), used until the player moves it.
    pub fn area(
        &mut self,
        ctx: &egui::Context,
        widget: HudWidget,
        fallback: (Align2, Vec2),
    ) -> egui::Area {
        let layout = self.layout();
        let placement = *layout.placement(widget);
        let scale = layout.effective_scale(widget);
        let id = area_id(widget);
        let screen = ctx.content_rect();
        // The area's size when last drawn, in its own (unscaled) coordinates.
        let local = ctx.memory(|memory| memory.area_rect(id));
        let size = local.map_or(Vec2::ZERO, |rect| rect.size() * scale);
        let (anchor, offset) = match placement.anchor.fraction() {
            Some(fraction) => (fraction, placement.offset),
            None => (
                [fallback.0.x().to_factor(), fallback.0.y().to_factor()],
                [fallback.1.x, fallback.1.y],
            ),
        };
        let corner = hud_layout::place(
            anchor,
            offset,
            [size.x, size.y],
            [screen.width(), screen.height()],
        );
        let corner = screen.min + Vec2::new(corner[0], corner[1]);
        self.rects[widget as usize] = local.map(|_| Rect::from_min_size(corner, size));
        ctx.set_transform_layer(
            egui::LayerId::new(egui::Order::Middle, id),
            TSTransform::from_scaling(scale),
        );
        egui::Area::new(id)
            .order(egui::Order::Middle)
            .fixed_pos(Pos2::new(corner.x / scale, corner.y / scale))
            .constrain(false)
    }

    /// The shared panel frame with the arrangement's background opacity.
    #[must_use]
    pub fn frame(&self) -> egui::Frame {
        let theme = theme::shared();
        let opacity = self.layout().panel_opacity;
        super::panel_frame().fill(theme::color(theme.color.panel).gamma_multiply(opacity))
    }

    /// A contextual panel's labelled stand-in while Edit HUD is open and its context (a target,
    /// a party) is absent, so it can be arranged without manufacturing one.
    pub fn placeholder(
        &mut self,
        ctx: &egui::Context,
        widget: HudWidget,
        fallback: (Align2, Vec2),
        size: Vec2,
    ) {
        if !self.editing() || !self.shown(widget) {
            self.absent(widget);
            return;
        }
        let frame = self.frame();
        self.area(ctx, widget, fallback).show(ctx, |ui| {
            frame.show(ui, |ui| {
                ui.set_min_size(size);
                ui.weak(format!("{} (shown in context)", widget.label()));
            });
        });
    }

    /// Draws Edit HUD's handles and toolbar; returns the draft when the player saves it.
    pub fn show_editor(&mut self, ctx: &egui::Context) -> Option<HudLayout> {
        let rects = self.rects;
        let editor = self.editor.as_mut()?;
        let screen = ctx.content_rect();
        let viewport = [screen.width(), screen.height()];
        let theme = theme::shared();
        // Handles: drag a panel, or click to select it for the keyboard and the toolbar.
        for widget in HudWidget::ALL {
            let Some(rect) = rects[widget as usize] else {
                continue;
            };
            let selected = editor.selected == widget;
            let size = rect.size().max(Vec2::from(MIN_HANDLE));
            egui::Area::new(egui::Id::unique(("hud-handle", widget.id())))
                .order(egui::Order::Foreground)
                .fixed_pos(rect.min)
                .constrain(false)
                .show(ctx, |ui| {
                    let (area, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
                    let gold = theme::color(theme.color.gold_bright);
                    ui.painter().rect(
                        area,
                        4.0,
                        Color32::from_black_alpha(if selected { 60 } else { 30 }),
                        Stroke::new(if selected { 3.0 } else { 1.5 }, gold),
                        egui::StrokeKind::Inside,
                    );
                    ui.painter().text(
                        area.min + Vec2::splat(6.0),
                        Align2::LEFT_TOP,
                        widget.label(),
                        egui::FontId::proportional(theme.text.body),
                        gold,
                    );
                    let response = response
                        .on_hover_cursor(egui::CursorIcon::Grab)
                        .on_hover_text(format!("Drag to move {}", widget.label()));
                    if response.clicked() || response.drag_started() {
                        editor.selected = widget;
                    }
                    if response.dragged() {
                        let corner = rect.min - screen.min + response.drag_delta();
                        move_to(
                            editor.draft.placement_mut(widget),
                            corner,
                            rect.size(),
                            viewport,
                        );
                    }
                });
        }
        // Keyboard: arrows nudge the selected panel (Shift for 10 px), + and − scale it,
        // Escape cancels. A focused toolbar control keeps its own keys.
        let typing = ctx.memory(|memory| memory.focused().is_some());
        let (step, keys) = ctx.input(|input| {
            let step = if input.modifiers.shift {
                NUDGE_FAST
            } else {
                NUDGE
            };
            let pressed = |key| input.key_pressed(key);
            let keys = [
                pressed(egui::Key::ArrowLeft),
                pressed(egui::Key::ArrowRight),
                pressed(egui::Key::ArrowUp),
                pressed(egui::Key::ArrowDown),
                pressed(egui::Key::Plus) || pressed(egui::Key::Equals),
                pressed(egui::Key::Minus),
                pressed(egui::Key::Escape),
            ];
            (step, keys)
        });
        let [left, right, up, down, grow, shrink, escape] = keys;
        if escape {
            self.editor = None;
            return None;
        }
        if !typing {
            let delta = Vec2::new(
                f32::from(u8::from(right)) - f32::from(u8::from(left)),
                f32::from(u8::from(down)) - f32::from(u8::from(up)),
            ) * step;
            if delta != Vec2::ZERO
                && let Some(rect) = rects[editor.selected as usize]
            {
                let corner = rect.min - screen.min + delta;
                move_to(
                    editor.draft.placement_mut(editor.selected),
                    corner,
                    rect.size(),
                    viewport,
                );
            }
            let scale_step = f32::from(u8::from(grow)) - f32::from(u8::from(shrink));
            if scale_step != 0.0 {
                let placement = editor.draft.placement_mut(editor.selected);
                placement.scale = PANEL_SCALE.clamp(placement.scale + scale_step * SCALE_STEP, 1.0);
            }
        }
        let choice = toolbar(ctx, editor)?;
        let saved = matches!(choice, Toolbar::Save).then(|| editor.draft.clone().sanitized());
        self.editor = None;
        saved
    }
}

/// Puts a panel of on-screen `size` with its top left at `corner` (window coordinates), anchored
/// to the screen third it now lies in. Its scale stays; the stored offset is at that scale.
fn move_to(placement: &mut Placement, corner: Vec2, size: Vec2, viewport: [f32; 2]) {
    let (anchor, offset) = hud_layout::anchor_for([corner.x, corner.y], [size.x, size.y], viewport);
    placement.anchor = anchor;
    placement.offset = offset;
}

enum Toolbar {
    Save,
    Cancel,
}

/// Edit HUD's toolbar: the panels with their visibility, the selected panel's scale, the
/// interface scale and panel opacity, then Save, Cancel and Reset HUD to defaults.
fn toolbar(ctx: &egui::Context, editor: &mut Editor) -> Option<Toolbar> {
    let theme = theme::shared();
    let mut choice = None;
    egui::Window::new("Edit HUD")
        .order(egui::Order::Tooltip)
        .collapsible(false)
        .resizable(false)
        .default_pos(ctx.content_rect().center() - Vec2::new(170.0, 220.0))
        .show(ctx, |ui| {
            ui.set_width(320.0);
            ui.small("Drag a panel, or select it and use the arrow keys (Shift: 10 px, + and −: scale). Escape cancels.");
            ui.add_space(theme.space.sm);
            egui::Grid::new("hud-panels").num_columns(2).show(ui, |ui| {
                for widget in HudWidget::ALL {
                    if ui
                        .selectable_label(editor.selected == widget, widget.label())
                        .clicked()
                    {
                        editor.selected = widget;
                    }
                    if widget.optional() {
                        ui.checkbox(&mut editor.draft.placement_mut(widget).visible, "Shown");
                    } else {
                        ui.weak("Always shown");
                    }
                    ui.end_row();
                }
            });
            ui.separator();
            let selected = editor.selected;
            ui.label(RichText::new(selected.label()).strong());
            let placement = editor.draft.placement_mut(selected);
            ui.add(
                egui::Slider::new(&mut placement.scale, PANEL_SCALE.min..=PANEL_SCALE.max)
                    .step_by(f64::from(SCALE_STEP))
                    .text("Panel scale"),
            );
            ui.horizontal(|ui| {
                ui.weak(match placement.anchor {
                    Anchor::Default => "Default placement".to_owned(),
                    anchor => format!(
                        "{} {:+.0}, {:+.0}",
                        anchor.id().replace('_', " "),
                        placement.offset[0],
                        placement.offset[1]
                    ),
                });
                if ui.small_button("Default placement").clicked() {
                    *placement = Placement {
                        visible: placement.visible,
                        ..Placement::default()
                    };
                }
            });
            ui.separator();
            ui.add(
                egui::Slider::new(
                    &mut editor.draft.ui_scale,
                    INTERFACE_SCALE.min..=INTERFACE_SCALE.max,
                )
                .step_by(f64::from(SCALE_STEP))
                .text("Interface scale"),
            );
            ui.add(
                egui::Slider::new(&mut editor.draft.panel_opacity, OPACITY.min..=OPACITY.max)
                    .step_by(0.05)
                    .text("Panel opacity"),
            );
            ui.small(format!(
                "Panels draw at {:.2}× to {:.2}×.",
                EFFECTIVE_SCALE.min, EFFECTIVE_SCALE.max
            ));
            ui.add_space(theme.space.sm);
            ui.horizontal(|ui| {
                if theme::primary_button(ui, "Save", true).clicked() {
                    choice = Some(Toolbar::Save);
                }
                if ui.button("Cancel").clicked() {
                    choice = Some(Toolbar::Cancel);
                }
                if ui.button("Reset HUD to defaults").clicked() {
                    editor.draft = HudLayout::default();
                }
            });
        });
    choice
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(ctx: &egui::Context, size: Vec2, mut draw: impl FnMut(&egui::Context)) {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
            ..Default::default()
        };
        let mut output = ctx.run_pass(input, &mut draw);
        output.textures_delta.clear();
    }

    fn panel(
        ctx: &egui::Context,
        hud: &mut HudArrangement,
        widget: HudWidget,
        fallback: (Align2, Vec2),
    ) {
        if hud.shown(widget) {
            hud.area(ctx, widget, fallback).show(ctx, |ui| {
                ui.allocate_space(Vec2::new(200.0, 100.0));
            });
        }
    }

    /// A moved and scaled panel follows its anchor and stays inside a window that shrinks; a
    /// default one keeps the native placement (#1650).
    #[test]
    fn panels_follow_their_anchor_and_stay_inside_a_shrinking_window() {
        let ctx = egui::Context::default();
        let mut layout = HudLayout::default();
        *layout.placement_mut(HudWidget::Minimap) = Placement {
            anchor: Anchor::BottomRight,
            offset: [-20.0, -20.0],
            scale: 1.5,
            visible: true,
        };
        let mut hud = HudArrangement::new(layout);
        let fallback = (Align2::LEFT_TOP, Vec2::new(12.0, 12.0));
        for size in [Vec2::new(1280.0, 720.0), Vec2::new(1280.0, 720.0)] {
            frame(&ctx, size, |ctx| {
                panel(ctx, &mut hud, HudWidget::Minimap, fallback);
                panel(ctx, &mut hud, HudWidget::PlayerFrame, fallback);
            });
        }
        let minimap = hud.rect(HudWidget::Minimap).unwrap();
        assert_eq!(minimap.max, Pos2::new(1260.0, 700.0));
        assert_eq!(minimap.size(), Vec2::new(300.0, 150.0));
        assert_eq!(
            hud.rect(HudWidget::PlayerFrame).unwrap().min,
            Pos2::new(12.0, 12.0)
        );
        let mut at = |size| {
            for _ in 0..2 {
                frame(&ctx, size, |ctx| {
                    panel(ctx, &mut hud, HudWidget::Minimap, fallback)
                });
            }
            hud.rect(HudWidget::Minimap).unwrap()
        };
        assert_eq!(at(Vec2::new(400.0, 300.0)).max, Pos2::new(380.0, 280.0));
        // Narrower than the panel: its left edge stays on screen.
        assert_eq!(at(Vec2::new(250.0, 400.0)).min, Pos2::new(0.0, 230.0));
    }

    /// Edit HUD edits a draft: Cancel restores the saved arrangement, a hidden panel is not drawn.
    #[test]
    fn the_editor_edits_a_draft_until_saved() {
        let mut hud = HudArrangement::new(HudLayout::default());
        hud.begin_edit();
        hud.editor
            .as_mut()
            .unwrap()
            .draft
            .placement_mut(HudWidget::Chat)
            .visible = false;
        assert!(!hud.shown(HudWidget::Chat));
        assert!(hud.cancel());
        assert!(hud.layout().shown(HudWidget::Chat));
        assert!(!hud.editing());
    }
}
