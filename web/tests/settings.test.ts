import { describe, expect, test } from "bun:test";
import { contextStack, GAME_ACTION_REGISTRY, GameControls, type ControlScreen, type GameAction } from "../src/input/game-controls";
import { bindingProfileKey, loadBindingProfile, saveBindingProfile } from "../src/settings/binding-profiles";
import { Preferences, SETTING, SETTINGS_DEFINITIONS } from "../src/settings/preferences";
import { SettingsPanel, type SettingsPanelElements } from "../src/settings/settings-panel";

class MemoryStorage {
  readonly items = new Map<string, string>();
  getItem(key: string): string | null {
    return this.items.get(key) ?? null;
  }
  setItem(key: string, value: string): void {
    this.items.set(key, value);
  }
}

class FakeTarget {
  readonly #listeners = new Map<string, Set<(event: unknown) => void>>();
  addEventListener(type: string, listener: (event: unknown) => void): void {
    const listeners = this.#listeners.get(type) ?? new Set();
    listeners.add(listener);
    this.#listeners.set(type, listeners);
  }
  removeEventListener(type: string, listener: (event: unknown) => void): void {
    this.#listeners.get(type)?.delete(listener);
  }
  emit(type: string, event: unknown): void {
    for (const listener of this.#listeners.get(type) ?? []) {
      listener(event);
    }
  }
}

function keyEvent(code: string, modifiers: Partial<Record<"ctrlKey" | "shiftKey" | "altKey" | "metaKey", boolean>> = {}) {
  const event = {
    key: code, code, ctrlKey: false, altKey: false, shiftKey: false, metaKey: false, repeat: false,
    ...modifiers,
    defaultPrevented: false,
    preventDefault() { event.defaultPrevented = true; },
  };
  return event;
}

function harness(screen: () => ControlScreen) {
  const actions: GameAction[] = [];
  const window = new FakeTarget();
  const controls = new GameControls({ screen, onAction: (action) => actions.push(action) });
  controls.attach({ window, document: new FakeTarget(), getGamepads: () => [], frameScheduler: { requestFrame: () => 1, cancelFrame() {} } });
  return { controls, actions, window };
}

describe("browser key ownership (Atlas 6.4.2)", () => {
  test("mapped gameplay keys suppress cancelable browser defaults; unmapped and modified keys do not", () => {
    const app = harness(() => ({ phase: "world", panelOpen: false }));
    const prevented = (code: string, modifiers = {}) => {
      const event = keyEvent(code, modifiers);
      app.window.emit("keydown", event);
      app.window.emit("keyup", keyEvent(code, modifiers));
      return event.defaultPrevented;
    };
    expect(["Space", "ArrowUp", "ArrowDown", "F3"].map((code) => prevented(code))).toEqual([true, true, true, true]);
    // Tab targets nothing since #1318, so it stays the browser's focus navigation.
    expect(prevented("Tab")).toBe(false);
    // Shift+Tab focus navigation and browser shortcuts such as Ctrl+F or Ctrl+W stay the browser's.
    expect(prevented("Tab", { shiftKey: true })).toBe(false);
    expect(prevented("KeyF", { ctrlKey: true })).toBe(false);
    expect(prevented("KeyW", { ctrlKey: true })).toBe(false);
  });

  test("the Settings modal blocks every game key and opening it releases held movement", () => {
    let settingsOpen = false;
    const app = harness(() => ({ phase: "world", panelOpen: false, settingsOpen }));
    app.window.emit("keydown", keyEvent("KeyW"));
    expect(app.controls.heldIntent().forward).toBe(1);
    settingsOpen = true;
    app.controls.retire("settingsOpened");
    expect(app.controls.heldIntent().steering).toBe(false);
    const space = keyEvent("Space");
    app.window.emit("keydown", space);
    expect(space.defaultPrevented).toBe(false);
    expect(app.actions).toEqual(["move.forward"]);
    expect(contextStack({ phase: "selection", creating: false, settingsOpen: true }).at(-1)).toEqual({ id: "settings", blocksLower: true });
  });
});

test("all game actions have useful categories in the bindings editor", () => {
  for (const action of GAME_ACTION_REGISTRY.actions) {
    expect(action.categoryPath?.length).toBeGreaterThan(0);
    expect(action.categoryPath).not.toContain("Other");
  }
});

test("the binding editor starts loading at initialization, before the Controls menu is opened", () => {
  const names = ["dialog", "close", "categories", "categorySelect", "search", "resetCategory", "content", "status", "resetAll", "exportUser", "importUser"];
  const elements = Object.fromEntries(names.map((name) => [name, { addEventListener() {}, disabled: false }])) as unknown as SettingsPanelElements;
  let editorLoads = 0;
  let characterReads = 0;
  new SettingsPanel(elements, {
    preferences: new Promise<Preferences>(() => {}),
    bindings: () => { characterReads += 1; throw new Error("The profile is only needed when the editor mounts"); },
    onOpenChange() {},
    loadBindingsEditor: () => {
      editorLoads += 1;
      return Promise.resolve({ mountBindingsEditor: () => () => {} });
    },
  });
  expect(editorLoads).toBe(1);
  expect(characterReads).toBe(0);
});

describe("per-character binding profiles (#41 Q21)", () => {
  test("a rebinding saved for one character applies to it alone and survives a reload", () => {
    const storage = new MemoryStorage();
    const jumpOnJ = {
      id: "character:a",
      patches: [{ op: "replace" as const, bindingId: "move.jump.0", binding: { id: "move.jump.0", action: "move.jump", sequence: [{ key: { kind: "physical" as const, value: "KeyJ" } }], when: { op: "context" as const, id: "gameplay" } } }],
    };
    saveBindingProfile(storage, "a", jumpOnJ);
    const saved = JSON.parse(storage.getItem(bindingProfileKey("a"))!);
    saved.patches.push({ op: "remove", actionId: "minions.attack", bindingId: "minions.attack.0" });
    storage.setItem(bindingProfileKey("a"), JSON.stringify(saved));
    const reloaded = loadBindingProfile(storage, "a");
    expect(reloaded.problem).toBeNull();
    expect(loadBindingProfile(storage, "b")).toEqual({ profile: { id: "character:b", patches: [] }, problem: null });

    const app = harness(() => ({ phase: "world", panelOpen: false }));
    app.controls.setProfile(reloaded.profile);
    app.window.emit("keydown", keyEvent("KeyJ"));
    app.window.emit("keydown", keyEvent("Space"));
    expect(app.actions).toEqual(["move.jump"]);
  });

  test("an unreadable profile fails closed to the defaults with a reason", () => {
    const storage = new MemoryStorage();
    storage.setItem(bindingProfileKey("a"), "{not json");
    const loaded = loadBindingProfile(storage, "a");
    expect(loaded.profile.patches).toEqual([]);
    expect(loaded.problem).toContain("using defaults");
  });
});

const DEFAULT_AUDIO = { masterVolume: 80, effectsVolume: 100, uiVolume: 100, muted: false };
/** The HUD layout's stored values (#1650): every `hud.*` setting at its catalogue default. */
const DEFAULT_HUD = Object.fromEntries(SETTINGS_DEFINITIONS.filter((definition) => definition.id.startsWith("hud.")).map((definition) => [definition.id, definition.default]));
/** Every unit's overhead nameplate at its theme size (`hud.nameplates`, `hud.nameplate_scale`, #1651). */
const DEFAULT_NAMEPLATES = { mode: "all", scale: 1 };
/** `auto` on a device suggested `medium` (the default until the suggestion is known, #1383). */
const DEFAULT_GRAPHICS = {
  graphicsQuality: "medium", graphicsQualityAuto: true, quality: { shadows: "medium", lodBias: 1.5, textureAnisotropy: 4, ambientParticles: true, foliageWind: true, backlitLeaves: false, alphaToCoverage: true, colorGrading: true },
  worldDetail: "medium", renderScale: 1, temporalAntiAliasing: false,
} as const;
const DEFAULT_WHEELS = {
  enabled: false,
  countUsage: false,
  sectors: ["ability.slot1", "ability.slot2", "ability.slot3", "ability.slot4", "move.roll", "emote.wave", "ui.talk", "emote.cheer"],
};

describe("client preferences over the shared settings session", () => {
  test("a changed field of view persists, reloads and resets", async () => {
    const storage = new MemoryStorage();
    const first = await Preferences.open(storage);
    expect(first.values()).toEqual({ fieldOfViewDegrees: 50, lookSensitivity: 1, invertVerticalLook: false, holdCamera: "locked", aimStyle: "hold", wheels: DEFAULT_WHEELS, reduceMotion: "system", maxPixelRatio: 1.5, ...DEFAULT_GRAPHICS, audio: DEFAULT_AUDIO, hud: DEFAULT_HUD, nameplates: DEFAULT_NAMEPLATES });
    first.set(SETTING.fieldOfView, { type: "integer", value: 70 });
    first.set(SETTING.reduceMotion, { type: "choice", value: "reduce" });
    first.set(SETTING.renderResolution, { type: "choice", value: "sharp" });
    expect(() => first.set(SETTING.fieldOfView, { type: "integer", value: 400 })).toThrow();

    const second = await Preferences.open(storage);
    expect(second.problem).toBeNull();
    expect(second.values()).toEqual({ fieldOfViewDegrees: 70, lookSensitivity: 1, invertVerticalLook: false, holdCamera: "locked", aimStyle: "hold", wheels: DEFAULT_WHEELS, reduceMotion: "reduce", maxPixelRatio: 2, ...DEFAULT_GRAPHICS, audio: DEFAULT_AUDIO, hud: DEFAULT_HUD, nameplates: DEFAULT_NAMEPLATES });
    second.resetAll();
    expect((await Preferences.open(storage)).values().fieldOfViewDegrees).toBe(50);
  });
});

describe("graphics quality presets (#1383)", () => {
  test("auto follows the device's suggestion; world detail and render scale follow the preset until set", async () => {
    const storage = new MemoryStorage();
    const preferences = await Preferences.open(storage);
    const published: string[] = [];
    preferences.subscribe((values) => published.push(`${values.graphicsQuality}/${values.worldDetail}/${values.renderScale}`));
    preferences.setSuggestedQuality("low");
    expect(preferences.values()).toMatchObject({
      graphicsQuality: "low", graphicsQualityAuto: true, worldDetail: "low", renderScale: 0.75,
      quality: { shadows: "low", lodBias: 2, textureAnisotropy: 1, ambientParticles: false, foliageWind: true, backlitLeaves: false, alphaToCoverage: false, colorGrading: true },
    });
    // Nothing about the suggestion is stored.
    expect(storage.getItem("mmorpg.settings.user.v1")).toBeNull();

    preferences.set(SETTING.graphicsQuality, { type: "choice", value: "high" });
    preferences.set(SETTING.worldDetail, { type: "choice", value: "medium" });
    expect(preferences.values()).toMatchObject({
      graphicsQuality: "high", graphicsQualityAuto: false, worldDetail: "medium", renderScale: 1,
      quality: { shadows: "high", lodBias: 1, textureAnisotropy: 8, ambientParticles: true, foliageWind: true, backlitLeaves: true, alphaToCoverage: true, colorGrading: true },
    });
    expect(published).toEqual(["medium/medium/1", "low/low/0.75", "high/high/1", "high/medium/1"]);

    // The choice persists and wins over another device's suggestion; resetting the override follows the preset again.
    const reloaded = await Preferences.open(storage);
    reloaded.setSuggestedQuality("low");
    expect(reloaded.values()).toMatchObject({ graphicsQuality: "high", worldDetail: "medium" });
    reloaded.reset(SETTING.worldDetail);
    expect(reloaded.values().worldDetail).toBe("high");
    reloaded.set(SETTING.renderScale, { type: "choice", value: "scale_auto" });
    expect((await Preferences.open(storage)).values()).toMatchObject({ graphicsQuality: "high", worldDetail: "high", renderScale: "auto" });
  });

  test("temporal anti-aliasing is the player's choice, 4× MSAA until chosen (#1791)", async () => {
    const storage = new MemoryStorage();
    const preferences = await Preferences.open(storage);
    expect(preferences.values().temporalAntiAliasing).toBe(false);
    preferences.set(SETTING.antiAliasing, { type: "choice", value: "taa" });
    expect((await Preferences.open(storage)).values().temporalAntiAliasing).toBe(true);
  });

  test("the browser reads the same preset table as the native client", async () => {
    const { QUALITY_PRESETS } = await import("../src/settings/preferences");
    const table = (await import("../../content/settings/graphics-quality.json")).default;
    expect(QUALITY_PRESETS).toEqual(table.presets as typeof QUALITY_PRESETS);
    expect(Object.keys(QUALITY_PRESETS)).toEqual(["low", "medium", "high"]);
  });
});

test("look inversion persists through the shared catalog and reverses only vertical orbit", async () => {
  const { OrbitCamera } = await import("../src/world/orbit-camera");
  const storage = new MemoryStorage();
  const preferences = await Preferences.open(storage);
  preferences.set(SETTING.invertVerticalLook, { type: "bool", value: true });
  expect((await Preferences.open(storage)).values().invertVerticalLook).toBe(true);
  const normal = new OrbitCamera();
  const inverted = new OrbitCamera();
  inverted.setLookInversion(true);
  normal.orbit(8, 5);
  inverted.orbit(8, -5);
  expect(inverted.view([0, 0, 0])).toEqual(normal.view([0, 0, 0]));
});

test("User profile preview is isolated and confirmed import replaces destination-only overrides", async () => {
  const storage = new MemoryStorage();
  const destination = await Preferences.open(storage);
  destination.set(SETTING.fieldOfView, { type: "integer", value: 65 });
  const source = await Preferences.open(new MemoryStorage());
  source.set(SETTING.lookSensitivity, { type: "number", value: 2 });
  const preview = await destination.previewUserImport(source.exportUserProfile());
  expect(preview.changes.some((change) => change.id === SETTING.fieldOfView && change.operation === "Reset to default")).toBe(true);
  expect(destination.values().fieldOfViewDegrees).toBe(65);
  expect((await Preferences.open(storage)).values().fieldOfViewDegrees).toBe(65);
  destination.confirmUserImport(preview);
  expect(destination.values().fieldOfViewDegrees).toBe(50);
  expect((await Preferences.open(storage)).values().lookSensitivity).toBe(2);
});

test("cancelled imports, invalid documents and failed durable writes do not change live preferences", async () => {
  const storage = new MemoryStorage();
  const destination = await Preferences.open(storage);
  const source = await Preferences.open(new MemoryStorage());
  source.set(SETTING.fieldOfView, { type: "integer", value: 70 });
  const cancelled = await destination.previewUserImport(source.exportUserProfile());
  destination.cancelUserImport();
  expect(() => destination.confirmUserImport(cancelled)).toThrow();
  expect(destination.values().fieldOfViewDegrees).toBe(50);
  await expect(destination.previewUserImport("broken")).rejects.toThrow();
  const failing = await Preferences.open({ getItem: () => null, setItem: () => { throw new Error("storage unavailable"); } });
  const pending = await failing.previewUserImport(source.exportUserProfile());
  expect(() => failing.confirmUserImport(pending)).toThrow("storage unavailable");
  expect(failing.values().fieldOfViewDegrees).toBe(50);
});

test("retired wheel choices leave gaps without moving adjacent actions", async () => {
  const { default: earlier } = await import("../../fixtures/settings/earlier-wheel.json");
  const preferences = await Preferences.open(new MemoryStorage());
  preferences.confirmUserImport(await preferences.previewUserImport(JSON.stringify(earlier)));
  expect(preferences.values().wheels.sectors.slice(0, 4)).toEqual(["none", "ui.talk", "none", "none"]);
});

test("the shared portable profile round-trips across clients and dormant entries survive resets", async () => {
  const { default: portable } = await import("../../fixtures/settings/user-profile-v2.json");
  const preferences = await Preferences.open(new MemoryStorage());
  const preview = await preferences.previewUserImport(JSON.stringify(portable));
  expect(preview.diagnostics.length).toBeGreaterThan(0);
  preferences.confirmUserImport(preview);
  expect(JSON.parse(preferences.exportUserProfile())).toEqual(portable);
  preferences.resetAll();
  expect(JSON.parse(preferences.exportUserProfile()).overrides).toEqual({ "other_platform.preference": portable.overrides["other_platform.preference"] });
});

test("a confirmed import with unchanged effective preferences does not reconfigure the client", async () => {
  const preferences = await Preferences.open(new MemoryStorage());
  let applied = 0;
  preferences.subscribe(() => { applied += 1; });
  const preview = await preferences.previewUserImport(preferences.exportUserProfile());
  preferences.confirmUserImport(preview);
  expect(applied).toBe(1);
});
