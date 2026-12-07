import { expect, test } from "bun:test";
import { defaultLayout, hudWidgets, layoutFromValues, layoutSettings, moveTo, panelPosition, placementOf, shown, withPlacement } from "../src/hud/hud-layout";
import { Preferences, SETTINGS_DEFINITIONS } from "../src/settings/preferences";
import { wasm } from "../src/wasm";

// The layout rules are `mmorpg-client-model`'s (#1650) and tested there; these cover the
// browser's boundary to them: the catalogue, saving through the settings session, placement.

class MemoryStorage {
  readonly items = new Map<string, string>();
  getItem(key: string): string | null { return this.items.get(key) ?? null; }
  setItem(key: string, value: string): void { this.items.set(key, value); }
}

test("the catalogue holds a user setting for every shared HUD field", () => {
  // The nameplate options (#1651) sit beside the layout in the HUD category.
  const nameplates = new Set(["hud.nameplates", "hud.nameplate_scale"]);
  const ids = new Set(SETTINGS_DEFINITIONS.filter((definition) => definition.id.startsWith("hud.") && !nameplates.has(definition.id))
    .map((definition) => definition.id));
  expect(SETTINGS_DEFINITIONS.filter((definition) => nameplates.has(definition.id)).length).toBe(2);
  expect(new Set(layoutSettings(defaultLayout()).map((setting) => setting.id))).toEqual(ids);
  expect(SETTINGS_DEFINITIONS.filter((definition) => ids.has(definition.id)).every((definition) => definition.scope === "user")).toBe(true);
  expect(hudWidgets().map((widget) => widget.id)).toEqual(["player_frame", "target_frame", "party", "action_bar", "quest_tracker", "chat", "minimap"]);
});

test("a saved layout persists as User preferences, reloads and resets to no overrides", async () => {
  const storage = new MemoryStorage();
  const preferences = await Preferences.open(storage);
  expect(layoutFromValues(preferences.values().hud)).toEqual(defaultLayout());
  let layout = { ...defaultLayout(), uiScale: 1.25, panelOpacity: 0.5 };
  layout = withPlacement(layout, "chat", { ...placementOf(layout, "chat"), visible: false });
  layout = withPlacement(layout, "minimap", { anchor: "bottom_right", offset: [-30, -200], scale: 1.25, visible: true });
  preferences.applyMany(layoutSettings(layout));
  const reloaded = await Preferences.open(storage);
  const restored = layoutFromValues(reloaded.values().hud);
  expect(restored).toEqual(layout);
  expect(shown(restored, hudWidgets()[5])).toBe(false);
  // Profile export carries the layout like any other User preference.
  expect(reloaded.exportUserProfile()).toContain("hud.minimap.anchor");

  reloaded.applyMany(layoutSettings(defaultLayout()));
  expect(reloaded.states().filter((state) => state.id.startsWith("hud.") && state.overridden)).toEqual([]);
  // A value outside its limits is clamped before it is stored.
  expect(layoutFromValues({ "hud.ui_scale": { type: "number", value: 9 } }).uiScale).toBe(1.5);
});

test("a default panel keeps its stylesheet place; a moved one follows its anchor inside the window", () => {
  const layout = defaultLayout();
  const viewport = { width: 1280, height: 720 };
  const size = { width: 200, height: 100 };
  expect(panelPosition(placementOf(layout, "chat"), 1, { left: 40, top: 500 }, size, viewport)).toBeNull();
  // Scaled at its default place, it is kept inside the window.
  expect(panelPosition(placementOf(layout, "chat"), 1.5, { left: 1100, top: 650 }, size, viewport)).toEqual({ left: 980, top: 570, width: 300, height: 150 });
  const moved = moveTo(placementOf(layout, "minimap"), 1060, 600, size, viewport);
  expect(moved).toMatchObject({ anchor: "bottom_right", offset: [-20, -20] });
  expect(panelPosition(moved, 1, { left: 0, top: 0 }, size, { width: 1920, height: 1080 })).toEqual({ left: 1700, top: 960, width: 200, height: 100 });
  expect(panelPosition(moved, 1, { left: 0, top: 0 }, size, { width: 150, height: 90 })).toMatchObject({ left: 0, top: 0 });
});

test("the game menu offers Edit HUD in both modes", () => {
  for (const mode of ["world", "battle-royale"] as const) {
    expect(wasm.gameMenu(mode).map((entry) => entry.action)).toContain("edit-hud");
  }
});
