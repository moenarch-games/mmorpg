//! The browser's thin wrappers over `mmorpg_client_model::hud_layout` (#1650): the arrangeable
//! HUD panels, reading and storing a layout through the shared settings values, and the one
//! placement rule, so the browser and the native client agree on identities, limits and where a
//! saved panel goes. The browser lays out each panel's contents with CSS itself.
use mmorpg_client_model::hud_layout::{
    self as model, Anchor, EFFECTIVE_SCALE, HudLayout, HudValue, HudWidget, INTERFACE_SCALE,
    MAX_OFFSET, MIN_HANDLE, NUDGE, NUDGE_FAST, OPACITY, PANEL_SCALE, SCALE_STEP,
};
use serde::Serialize;
use std::collections::BTreeMap;
use wasm_bindgen::prelude::{JsError, JsValue, wasm_bindgen};

#[wasm_bindgen(typescript_custom_section)]
const HUD_LAYOUT_TYPES: &str = r#"
/** An arrangeable HUD panel's stable identity (#1650). */
export type HudWidgetId = "player_frame" | "target_frame" | "party" | "action_bar" | "quest_tracker" | "chat" | "minimap";
/** A panel's anchor: the client's default placement, or one of nine screen points. */
export type HudAnchor = "default" | "top_left" | "top" | "top_right" | "left" | "center" | "right" | "bottom_left" | "bottom" | "bottom_right";
export type HudWidgetInfo = { id: HudWidgetId; label: string; optional: boolean; contextual: boolean };
export type HudPlacement = { anchor: HudAnchor; offset: [number, number]; scale: number; visible: boolean };
/** Placements in `hudWidgets()` order. */
export type HudLayout = { uiScale: number; panelOpacity: number; widgets: HudPlacement[] };
export type HudLimits = {
  panelScale: [number, number]; interfaceScale: [number, number]; effectiveScale: [number, number];
  opacity: [number, number]; maxOffset: number; nudge: number; nudgeFast: number; scaleStep: number;
  minHandle: [number, number];
};
/** A HUD setting and its value, or `null` where the value is the default (reset it). */
export type HudSetting = { id: string; value: { type: "bool"; value: boolean } | { type: "integer"; value: number } | { type: "number"; value: number } | { type: "choice"; value: string } | null };
"#;

#[derive(Serialize)]
struct WidgetInfo {
    id: HudWidget,
    label: &'static str,
    optional: bool,
    contextual: bool,
}

/// The arrangeable HUD panels, in the editor's order.
#[wasm_bindgen(js_name = hudWidgets, unchecked_return_type = "HudWidgetInfo[]")]
pub fn hud_widgets() -> Result<JsValue, JsError> {
    let widgets: Vec<WidgetInfo> = HudWidget::ALL
        .into_iter()
        .map(|widget| WidgetInfo {
            id: widget,
            label: widget.label(),
            optional: widget.optional(),
            contextual: widget.contextual(),
        })
        .collect();
    crate::client_model::to_js(&widgets)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Limits {
    panel_scale: [f32; 2],
    interface_scale: [f32; 2],
    effective_scale: [f32; 2],
    opacity: [f32; 2],
    max_offset: i32,
    nudge: f32,
    nudge_fast: f32,
    scale_step: f32,
    min_handle: [f32; 2],
}

/// The readable limits and editor steps.
#[wasm_bindgen(js_name = hudLimits, unchecked_return_type = "HudLimits")]
pub fn hud_limits() -> Result<JsValue, JsError> {
    let pair = |limits: model::Limits| [limits.min, limits.max];
    crate::client_model::to_js(&Limits {
        panel_scale: pair(PANEL_SCALE),
        interface_scale: pair(INTERFACE_SCALE),
        effective_scale: pair(EFFECTIVE_SCALE),
        opacity: pair(OPACITY),
        max_offset: MAX_OFFSET,
        nudge: NUDGE,
        nudge_fast: NUDGE_FAST,
        scale_step: SCALE_STEP,
        min_handle: MIN_HANDLE,
    })
}

/// The layout the effective settings values describe (`settings-browser`'s
/// `effectiveValues()`); other settings are ignored.
#[wasm_bindgen(js_name = hudLayout, unchecked_return_type = "HudLayout")]
pub fn hud_layout(
    #[wasm_bindgen(unchecked_param_type = "Record<string, unknown>")] values: JsValue,
) -> Result<JsValue, JsError> {
    let values: BTreeMap<String, serde_json::Value> = serde_wasm_bindgen::from_value(values)?;
    let layout = HudLayout::from_settings(|id| {
        serde_json::from_value::<HudValue>(values.get(id)?.clone()).ok()
    });
    crate::client_model::to_js(&layout)
}

#[derive(Serialize)]
struct Setting {
    id: String,
    value: Option<HudValue>,
}

/// The settings that store `layout`, limits applied: set each value, reset each `null`.
#[wasm_bindgen(js_name = hudLayoutSettings, unchecked_return_type = "HudSetting[]")]
pub fn hud_layout_settings(
    #[wasm_bindgen(unchecked_param_type = "HudLayout")] layout: JsValue,
) -> Result<JsValue, JsError> {
    let layout: HudLayout = serde_wasm_bindgen::from_value(layout)?;
    let settings: Vec<Setting> = layout
        .to_settings()
        .into_iter()
        .map(|(id, value)| Setting { id, value })
        .collect();
    crate::client_model::to_js(&settings)
}

/// A panel's top left in a viewport (CSS pixels): its anchor point at the screen's plus the
/// offset, clamped inside. `anchor` must not be `default`.
#[wasm_bindgen(js_name = hudPlace)]
pub fn hud_place(
    #[wasm_bindgen(unchecked_param_type = "HudAnchor")] anchor: JsValue,
    offset_x: f32,
    offset_y: f32,
    width: f32,
    height: f32,
    viewport_width: f32,
    viewport_height: f32,
) -> Result<Vec<f32>, JsError> {
    let anchor: Anchor = serde_wasm_bindgen::from_value(anchor)?;
    let fraction = anchor
        .fraction()
        .ok_or_else(|| JsError::new("the default anchor has no fixed point"))?;
    Ok(model::place(
        fraction,
        [offset_x, offset_y],
        [width, height],
        [viewport_width, viewport_height],
    )
    .to_vec())
}

/// `corner` moved the least that keeps a panel of the given size inside the viewport.
#[wasm_bindgen(js_name = hudClamp)]
pub fn hud_clamp(
    left: f32,
    top: f32,
    width: f32,
    height: f32,
    viewport_width: f32,
    viewport_height: f32,
) -> Vec<f32> {
    model::clamp_to_viewport(
        [left, top],
        [width, height],
        [viewport_width, viewport_height],
    )
    .to_vec()
}

#[derive(Serialize)]
struct Anchored {
    anchor: Anchor,
    offset: [f32; 2],
}

/// The anchor and offset that keep a panel with its top left at (`left`, `top`) where it is.
#[wasm_bindgen(js_name = hudAnchorFor, unchecked_return_type = "{ anchor: HudAnchor; offset: [number, number] }")]
pub fn hud_anchor_for(
    left: f32,
    top: f32,
    width: f32,
    height: f32,
    viewport_width: f32,
    viewport_height: f32,
) -> Result<JsValue, JsError> {
    let (anchor, offset) = model::anchor_for(
        [left, top],
        [width, height],
        [viewport_width, viewport_height],
    );
    crate::client_model::to_js(&Anchored { anchor, offset })
}
