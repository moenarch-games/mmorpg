/**
 * The browser's side of the shared HUD layout preference definition (#1650, Atlas 5.2.i1650):
 * which panels move, where a saved one goes and how a layout is stored. Identities, limits and
 * the placement rule are `mmorpg-client-model`'s, through `mmorpg-wasm`, so the native client
 * agrees; the values are ordinary `hud.*` User settings in the shared catalogue. The DOM side is
 * `hud-editor.ts`; CSS lays out each panel's contents.
 */
import type { SettingValue } from "@moritzbrantner/settings-browser";
import { wasm } from "../wasm";
import type { HudAnchor, HudLayout, HudPlacement, HudWidgetId, HudWidgetInfo } from "../generated/mmorpg-wasm/mmorpg_wasm.js";

export type { HudLayout, HudPlacement, HudWidgetId, HudWidgetInfo };

/**
 * Each panel's outer container in `index.html`. Its contents keep their CSS Grid/Flexbox
 * layout; only the container is placed.
 */
export const HUD_PANEL_SELECTORS: Readonly<Record<HudWidgetId, string>> = {
  player_frame: ".class-hud .player-frame",
  target_frame: ".class-hud .target-frame",
  party: "#party-frame",
  action_bar: ".class-hud .action-dock",
  quest_tracker: "section.hud",
  chat: "#chat",
  minimap: "#minimap",
};

/** The `hud.*` values among effective settings values: what a layout is read from. */
export function hudSettingValues(values: Readonly<Record<string, SettingValue>>): Record<string, SettingValue> {
  return Object.fromEntries(Object.entries(values).filter(([id]) => id.startsWith("hud.")));
}

/** The layout stored settings describe, every value within its limits. */
export function layoutFromValues(values: Readonly<Record<string, SettingValue>>): HudLayout {
  return wasm.hudLayout(hudSettingValues(values));
}

/** The arrangeable panels, in the editor's order (`HudLayout.widgets` follows it). */
export function hudWidgets(): HudWidgetInfo[] {
  return wasm.hudWidgets();
}

/** What `HudLayout` keeps for `id`. */
export function placementOf(layout: HudLayout, id: HudWidgetId): HudPlacement {
  const index = hudWidgets().findIndex((widget) => widget.id === id);
  const placement = layout.widgets[index];
  if (!placement) { throw new Error(`No HUD placement for ${id}`); }
  return placement;
}

/** Whether `id` shows: a panel that is not optional always does. */
export function shown(layout: HudLayout, widget: HudWidgetInfo): boolean {
  return !widget.optional || placementOf(layout, widget.id).visible;
}

/** The scale a panel draws at: its own times the interface scale, within the readable limits. */
export function effectiveScale(layout: HudLayout, id: HudWidgetId): number {
  const [min, max] = wasm.hudLimits().effectiveScale;
  return Math.min(max, Math.max(min, layout.uiScale * placementOf(layout, id).scale));
}

export type Box = { left: number; top: number; width: number; height: number };

/**
 * Where a panel's outer container goes, in CSS pixels, or `null` to leave it to the stylesheet:
 * a panel at its default anchor and scale keeps the responsive CSS placement. `natural` is where
 * the stylesheet puts it, `size` its unscaled layout size.
 */
export function panelPosition(placement: HudPlacement, scale: number, natural: { left: number; top: number }, size: { width: number; height: number }, viewport: { width: number; height: number }): Box | null {
  if (placement.anchor === "default" && scale === 1) { return null; }
  const width = size.width * scale;
  const height = size.height * scale;
  const corner = placement.anchor === "default"
    ? wasm.hudClamp(natural.left, natural.top, width, height, viewport.width, viewport.height)
    : wasm.hudPlace(placement.anchor, placement.offset[0], placement.offset[1], width, height, viewport.width, viewport.height);
  return { left: corner[0] ?? 0, top: corner[1] ?? 0, width, height };
}

/** `placement` moved so the panel's top left is at (`left`, `top`), anchored to its screen third. */
export function moveTo(placement: HudPlacement, left: number, top: number, size: { width: number; height: number }, viewport: { width: number; height: number }): HudPlacement {
  const anchored: { anchor: HudAnchor; offset: [number, number] } = wasm.hudAnchorFor(left, top, size.width, size.height, viewport.width, viewport.height);
  return { ...placement, anchor: anchored.anchor, offset: anchored.offset };
}

/** A layout with `id`'s placement replaced. */
export function withPlacement(layout: HudLayout, id: HudWidgetId, placement: HudPlacement): HudLayout {
  const index = hudWidgets().findIndex((widget) => widget.id === id);
  return { ...layout, widgets: layout.widgets.map((current, at) => at === index ? placement : current) };
}

/** The shipped HUD: every panel at its default place and scale. */
export function defaultLayout(): HudLayout {
  return layoutFromValues({});
}

/** What saving a layout changes in the settings: set each value, reset each default. */
export type HudSettingChange = { id: string; value: SettingValue | null };

export function layoutSettings(layout: HudLayout): HudSettingChange[] {
  return wasm.hudLayoutSettings(layout);
}
