import actions from "../../../content/settings/input-actions.json";
import catalog from "../../../content/settings/catalog.json";
import qualityTable from "../../../content/settings/graphics-quality.json";
import type {
  BrowserSettingsSession,
  PresentationEntry,
  SettingDefinition,
  SettingState,
  SettingValue,
} from "@moritzbrantner/settings-browser";

/**
 * MMORPG's browser settings catalog over the shared `settings` foundation. The session owns
 * validation, overrides, reset and the portable `User` snapshot; the client only applies the
 * effective values (camera, look, motion, audio, render resolution). Every entry is a real client capability; nothing here
 * reaches zone authority. Key bindings are not settings values: `input-bindings` owns them.
 */
export const SETTING = {
  fieldOfView: "camera.field_of_view",
  lookSensitivity: "controls.look_sensitivity",
  invertVerticalLook: "controls.invert_vertical_look",
  holdCamera: "controls.hold_camera",
  aimStyle: "controls.aim_style",
  wheels: "controls.wheels",
  wheelUsage: "controls.wheel_usage",
  reduceMotion: "accessibility.reduce_motion",
  masterVolume: "audio.master_volume",
  effectsVolume: "audio.effects_volume",
  uiVolume: "audio.ui_volume",
  muted: "audio.muted",
  graphicsQuality: "graphics.quality",
  renderResolution: "graphics.render_resolution",
  worldDetail: "graphics.world_detail",
  renderScale: "graphics.render_scale",
  antiAliasing: "graphics.anti_aliasing",
  nameplates: "hud.nameplates",
  nameplateScale: "hud.nameplate_scale",
} as const;

/** The graphics presets (#1383), lowest first; `graphics.quality` is one of them or `auto`. */
export const GRAPHICS_QUALITIES = ["low", "medium", "high"] as const;
export type GraphicsQuality = (typeof GRAPHICS_QUALITIES)[number];

/**
 * What a preset draws (`content/settings/graphics-quality.json`, which the native client reads through
 * `mmorpg_presentation::quality`): three-lighting's shadow profile, the world detail and render scale it gives when the
 * player leaves those to it, the placed scenery's level-of-detail bias and the ground textures' anisotropy. Its ambient
 * particles are the ambient life on WebGL 2 (#1698; campfire smoke and mist only in the WebGPU world, which applies the
 * whole preset itself); ambient occlusion and bloom are render-engine's, so WebGL 2 draws neither (three-lighting's
 * `ambientOcclusionSupport` and `bloomSupport` say so).
 */
export type QualityPreset = {
  shadows: GraphicsQuality;
  worldDetail: GraphicsQuality;
  /** The grass field's view (#1760): three-lighting's and render-engine's `GrassView` of the same name. On WebGL 2 the field draws the view of the preset `worldDetail` names. */
  grass: GraphicsQuality;
  lodBias: number;
  ambientParticles: boolean;
  ambientOcclusion: "off" | "low" | "medium" | "high";
  bloom: boolean;
  /** render-engine's light shafts through the ground mist (#1713); WebGL 2 draws the mist's glow without them. */
  lightShafts: "off" | "half" | "full";
  /** Foliage wind, backlit leaves, alpha-to-coverage edges and Greyhaven's colour grade (#1705), on both renderers. */
  foliageWind: boolean;
  backlitLeaves: boolean;
  alphaToCoverage: boolean;
  colorGrading: boolean;
  renderScale: number;
  textureAnisotropy: number;
};
export const QUALITY_PRESETS: Readonly<Record<GraphicsQuality, QualityPreset>> = qualityTable.presets as Record<GraphicsQuality, QualityPreset>;

export function isGraphicsQuality(value: unknown): value is GraphicsQuality {
  return (GRAPHICS_QUALITIES as readonly unknown[]).includes(value);
}

export const MOTION_CHOICES = ["system", "reduce", "full"] as const;
export type MotionPreference = (typeof MOTION_CHOICES)[number];
export type HoldCamera = "locked" | "free";
export type AimStyle = "hold" | "armed";
/** Keep each formerly bound direction empty when its action is retired. */
function migrateWheel(json: string): string {
  const saved = JSON.parse(json);
  let changed = false;
  for (const key of WHEEL_SECTOR_SETTINGS) {
    const entry = saved?.overrides?.[key];
    if (entry?.type === "choice" && (actions.retiredBindings.includes(entry.value) || actions.retiredSectors.includes(entry.value))) {
      entry.value = "none";
      changed = true;
    }
  }
  return changed ? JSON.stringify(saved) : json;
}

/** The fixed wheel's eight sector settings (#653), north first and clockwise. */
export const WHEEL_SECTOR_SETTINGS = [1, 2, 3, 4, 5, 6, 7, 8].map((sector) => `controls.wheel_sector_${sector}`);
/** Radial wheels (#653): on, the opt-in local usage counters, and the fixed wheel's action ids. */
export type WheelPreferences = { enabled: boolean; countUsage: boolean; sectors: string[] };

/**
 * The most canvas pixels drawn per CSS pixel for each render-resolution choice. GPU time scales with the pixel count:
 * Greyhaven at 2560×1440 on a 2× display measured 27 ms a frame at 2× and 17 ms at 1.5× (RTX 3060 Ti).
 */
export const RENDER_RESOLUTION_PIXEL_RATIO = { performance: 1, balanced: 1.5, sharp: 2 } as const;
export type RenderResolution = keyof typeof RENDER_RESOLUTION_PIXEL_RATIO;

/**
 * The render-scale choices (#1107): the 3D scene's share of the canvas resolution, or `auto`, dynamic resolution
 * between 50 % and 100 % from the GPU's frame time.
 */
export const RENDER_SCALE_CHOICES = { scale_auto: "auto", scale_100: 1, scale_85: 0.85, scale_75: 0.75, scale_50: 0.5 } as const;
/** A fixed share (a choice, or the graphics preset's) or `auto`. */
export type RenderScale = "auto" | number;

/** How much ground detail the world draws round the camera: the grass view of the preset it names (#1760); `low` also leaves out the ambient creatures and lamp light. The setting's `preset` follows the graphics quality. */
export const WORLD_DETAIL_CHOICES = GRAPHICS_QUALITIES;
export type WorldDetail = GraphicsQuality;

if (catalog.schema_version !== 1) throw new Error("Unsupported MMORPG settings catalog");
const browserEntries = catalog.entries.filter((entry) => entry.target === "shared" || entry.target === "browser");

// The checked-in catalog is shared with native's settings-core adapter. The
// foundation validates definitions when opening a session; this assertion only
// bridges JSON's widened string types to its public discriminated unions.
export const SETTINGS_DEFINITIONS = browserEntries.map((entry) => entry.definition) as readonly SettingDefinition[];
export const SETTINGS_PRESENTATION = browserEntries.map((entry) => entry.presentation) as readonly PresentationEntry[];

/** English strings for the catalog's localization keys. */
export const SETTINGS_TEXT: Readonly<Record<string, string>> = catalog.text;

/** Consumer category order and platform filtering share the canonical manifest. */
export function settingCategories(presentation: readonly PresentationEntry[]): string[] {
  const applicable = new Set(presentation.map((entry) => entry.metadata.category_key));
  return [...catalog.categories].sort((left, right) => left.order - right.order || (left.key < right.key ? -1 : left.key > right.key ? 1 : 0))
    .filter((category) => applicable.has(category.key)).map((category) => category.key);
}

/** The effective values the client applies. */
export type ClientPreferences = {
  fieldOfViewDegrees: number;
  lookSensitivity: number;
  invertVerticalLook: boolean;
  /** The camera while a strike or guard hold owns the mouse (#636): locked still, or free to turn. */
  holdCamera: HoldCamera;
  /** How a manual aim (#649) throws: hold and release, or arm and left-click. */
  aimStyle: AimStyle;
  wheels: WheelPreferences;
  reduceMotion: MotionPreference;
  /** Most canvas pixels per CSS pixel (`RENDER_RESOLUTION_PIXEL_RATIO`). */
  maxPixelRatio: number;
  /** The graphics preset in effect (#1383): the chosen one, or the device's suggestion under `auto`. */
  graphicsQuality: GraphicsQuality;
  /** Whether `graphicsQuality` is the device's suggestion (`graphics.quality` is `auto`). */
  graphicsQualityAuto: boolean;
  /** The preset's renderer side: shadow profile, level-of-detail bias, ground texture anisotropy, ambient particles and the foliage look and grade (#1705). */
  quality: Pick<QualityPreset, "shadows" | "lodBias" | "textureAnisotropy" | "ambientParticles" | "foliageWind" | "backlitLeaves" | "alphaToCoverage" | "colorGrading">;
  /** Ground detail (`graphics.world_detail`, else the preset's): the grass field's reach and density (the named preset's `grass` view). */
  worldDetail: WorldDetail;
  /** The 3D scene's share of the canvas resolution, or dynamic (`graphics.render_scale`, #1107, else the preset's). */
  renderScale: RenderScale;
  /** Temporal anti-aliasing instead of 4× MSAA (`graphics.anti_aliasing`, #1791): the WebGPU world's; WebGL 2 keeps MSAA. */
  temporalAntiAliasing: boolean;
  /** Volume percentages and mute for the game-audio mixer (#447). */
  audio: { masterVolume: number; effectsVolume: number; uiVolume: number; muted: boolean };
  /** The HUD layout's stored values (`hud.*`, #1650), which `hud/hud-layout.ts` reads. */
  hud: Readonly<Record<string, SettingValue>>;
  /** Which overhead nameplates show and their size (`hud.nameplates`, `hud.nameplate_scale`, #1651). */
  nameplates: { mode: NameplateMode; scale: number };
};

export const NAMEPLATE_MODES = ["all", "relevant", "selected"] as const;
export type NameplateMode = (typeof NAMEPLATE_MODES)[number];

function nameplateMode(value: SettingValue | undefined): NameplateMode {
  return value?.type === "choice" && (NAMEPLATE_MODES as readonly string[]).includes(value.value) ? value.value as NameplateMode : "all";
}

/** What the renderers take of the graphics settings (#1383). */
export type GraphicsPreferences = Pick<ClientPreferences, "graphicsQuality" | "quality" | "worldDetail" | "renderScale" | "temporalAntiAliasing">;

export type PreferenceStorage = Pick<Storage, "getItem" | "setItem">;

const USER_SNAPSHOT_KEY = "mmorpg.settings.user.v1";

function numberValue(value: SettingValue | undefined, fallback: number): number {
  return value && (value.type === "integer" || value.type === "number") ? value.value : fallback;
}

function isMotionPreference(value: unknown): value is MotionPreference {
  return (MOTION_CHOICES as readonly unknown[]).includes(value);
}

function isRenderResolution(value: unknown): value is RenderResolution {
  return typeof value === "string" && Object.hasOwn(RENDER_RESOLUTION_PIXEL_RATIO, value);
}

/**
 * The effective values. `suggested` stands for `graphics.quality`'s `auto` (#1383): the device's suggestion
 * (`wasm.suggestGraphicsQuality`), `medium` until it is known.
 */
export function clientPreferences(values: Readonly<Record<string, SettingValue>>, suggested: GraphicsQuality = "medium"): ClientPreferences {
  const quality = values[SETTING.graphicsQuality];
  const chosen = quality?.type === "choice" && isGraphicsQuality(quality.value) ? quality.value : null;
  const graphicsQuality = chosen ?? suggested;
  const preset = QUALITY_PRESETS[graphicsQuality];
  const motion = values[SETTING.reduceMotion];
  const inverted = values[SETTING.invertVerticalLook];
  const holdCamera = values[SETTING.holdCamera];
  const aimStyle = values[SETTING.aimStyle];
  const muted = values[SETTING.muted];
  const resolution = values[SETTING.renderResolution];
  const detail = values[SETTING.worldDetail];
  const scale = values[SETTING.renderScale];
  return {
    fieldOfViewDegrees: numberValue(values[SETTING.fieldOfView], 50),
    lookSensitivity: numberValue(values[SETTING.lookSensitivity], 1),
    invertVerticalLook: inverted?.type === "bool" && inverted.value === true,
    holdCamera: holdCamera?.type === "choice" && holdCamera.value === "free" ? "free" : "locked",
    aimStyle: aimStyle?.type === "choice" && aimStyle.value === "armed" ? "armed" : "hold",
    wheels: {
      enabled: values[SETTING.wheels]?.type === "bool" && values[SETTING.wheels]?.value === true,
      countUsage: values[SETTING.wheelUsage]?.type === "bool" && values[SETTING.wheelUsage]?.value === true,
      sectors: WHEEL_SECTOR_SETTINGS.map((id) => {
        const value = values[id];
        return value?.type === "choice" ? value.value : "none";
      }),
    },
    reduceMotion: motion?.type === "choice" && isMotionPreference(motion.value) ? motion.value : "system",
    maxPixelRatio: RENDER_RESOLUTION_PIXEL_RATIO[resolution?.type === "choice" && isRenderResolution(resolution.value) ? resolution.value : "balanced"],
    graphicsQuality,
    graphicsQualityAuto: chosen === null,
    quality: {
      shadows: preset.shadows, lodBias: preset.lodBias, textureAnisotropy: preset.textureAnisotropy, ambientParticles: preset.ambientParticles,
      foliageWind: preset.foliageWind, backlitLeaves: preset.backlitLeaves, alphaToCoverage: preset.alphaToCoverage, colorGrading: preset.colorGrading,
    },
    // `preset` (the default) and `scale_preset` follow the graphics quality; another choice overrides it.
    worldDetail: detail?.type === "choice" && isGraphicsQuality(detail.value) ? detail.value : preset.worldDetail,
    renderScale: scale?.type === "choice" && Object.hasOwn(RENDER_SCALE_CHOICES, scale.value)
      ? RENDER_SCALE_CHOICES[scale.value as keyof typeof RENDER_SCALE_CHOICES]
      : preset.renderScale,
    temporalAntiAliasing: values[SETTING.antiAliasing]?.type === "choice" && values[SETTING.antiAliasing]?.value === "taa",
    audio: {
      masterVolume: numberValue(values[SETTING.masterVolume], 80),
      effectsVolume: numberValue(values[SETTING.effectsVolume], 100),
      uiVolume: numberValue(values[SETTING.uiVolume], 100),
      muted: muted?.type === "bool" && muted.value === true,
    },
    hud: Object.fromEntries(Object.entries(values).filter(([id]) => id.startsWith("hud."))),
    nameplates: {
      mode: nameplateMode(values[SETTING.nameplates]),
      scale: Math.min(1.5, Math.max(0.75, numberValue(values[SETTING.nameplateScale], 1))),
    },
  };
}

export type UserPreferenceChange = {
  readonly id: string;
  readonly before: SettingValue;
  readonly after: SettingValue;
  readonly operation: "Add override" | "Change override" | "Reset to default";
  readonly applyMode: SettingDefinition["apply_mode"];
};
export type UserImportPreview = {
  readonly changes: readonly UserPreferenceChange[];
  readonly diagnostics: readonly string[];
};

/**
 * The settings session plus its local `User` snapshot (#41 Q4: local storage, no account sync).
 * Every change is persisted after it commits; a storage failure is reported, never hidden.
 */
export class Preferences {
  readonly #session: BrowserSettingsSession;
  readonly #storage: PreferenceStorage | null;
  readonly #listeners = new Set<(preferences: ClientPreferences) => void>();
  #pendingImport: { preview: UserImportPreview; candidate: BrowserSettingsSession; baseline: string } | null = null;
  #importGeneration = 0;
  #lastPublished: ClientPreferences | null = null;
  /** The device's graphics preset, which `graphics.quality`'s `auto` stands for (#1383). */
  #suggested: GraphicsQuality = "medium";
  /** Why the stored snapshot was not loaded, or the last save failed. */
  problem: string | null = null;

  private constructor(session: BrowserSettingsSession, storage: PreferenceStorage | null) {
    this.#session = session;
    this.#storage = storage;
  }

  static async open(storage: PreferenceStorage | null): Promise<Preferences> {
    const { createSettingsSession } = await import("@moritzbrantner/settings-browser");
    const preferences = new Preferences(await createSettingsSession(SETTINGS_DEFINITIONS, SETTINGS_PRESENTATION), storage);
    preferences.#load();
    return preferences;
  }

  #load(): void {
    let snapshot: string | null;
    try {
      snapshot = this.#storage?.getItem(USER_SNAPSHOT_KEY) ?? null;
    } catch {
      this.problem = "Saved settings could not be read; using defaults.";
      return;
    }
    if (snapshot === null) {
      return;
    }
    try {
      const diagnostics = this.#session.importScope("user", migrateWheel(snapshot));
      if (diagnostics.length > 0) {
        console.warn("Settings snapshot diagnostics", diagnostics);
      }
    } catch (error) {
      this.problem = `Saved settings are invalid and were ignored: ${error instanceof Error ? error.message : String(error)}`;
    }
  }

  values(): ClientPreferences {
    return clientPreferences(this.#session.effectiveValues(), this.#suggested);
  }

  /** The device's graphics preset for `auto` (#1383); nothing is stored, and a chosen preset keeps winning. */
  setSuggestedQuality(quality: GraphicsQuality): void {
    if (quality === this.#suggested) return;
    this.#suggested = quality;
    this.#notify();
  }

  get suggestedQuality(): GraphicsQuality {
    return this.#suggested;
  }

  states(): SettingState[] {
    return this.#session.settingStates();
  }

  presentation(): PresentationEntry[] {
    return this.#session.presentation();
  }

  definition(id: string): SettingDefinition | undefined {
    return SETTINGS_DEFINITIONS.find((definition) => definition.id === id);
  }

  /** Commits one value (validated by the session); throws on an invalid value. */
  set(id: string, value: SettingValue): void {
    this.#session.set(id, value);
    this.#committed();
  }

  reset(id: string): void {
    this.#session.reset(id);
    this.#committed();
  }

  resetMany(ids: readonly string[]): void {
    this.#session.resetMany(ids);
    this.#committed();
  }

  /**
   * Commits several values at once (Edit HUD's Save, #1650): each `null` resets its setting.
   * The changes are staged and applied together, so an invalid one changes nothing; one save,
   * one notification.
   */
  applyMany(changes: readonly { id: string; value: SettingValue | null }[]): void {
    try {
      const resets = changes.filter(({ value }) => value === null).map(({ id }) => id);
      if (resets.length > 0) this.#session.stageResetMany(resets);
      for (const { id, value } of changes) {
        if (value) this.#session.stageSet(id, value);
      }
      this.#session.applyStaged();
    } catch (error) {
      this.#session.cancelStaged();
      throw error;
    }
    this.#committed();
  }

  resetAll(): void {
    this.#session.resetAll();
    this.#committed();
  }

  exportUserProfile(): string {
    return this.#session.exportScope("user");
  }

  /** Parse/migrate in an isolated canonical session; live and stored values stay unchanged. */
  async previewUserImport(json: string): Promise<UserImportPreview> {
    this.cancelUserImport();
    const generation = this.#importGeneration;
    const baseline = this.exportUserProfile();
    const { createSettingsSession } = await import("@moritzbrantner/settings-browser");
    const candidate = await createSettingsSession(SETTINGS_DEFINITIONS, SETTINGS_PRESENTATION);
    try {
      const diagnostics = candidate.importScope("user", migrateWheel(json));
      if (generation !== this.#importGeneration || this.exportUserProfile() !== baseline) {
        throw new Error("Preferences changed or import was cancelled; preview the file again.");
      }
      const before = new Map(this.states().map((state) => [state.id, state]));
      const changes: UserPreferenceChange[] = candidate.settingStates().flatMap((after) => {
        const definition = this.definition(after.id);
        const previous = before.get(after.id);
        if (definition?.scope !== "user" || !previous ||
          (JSON.stringify(previous.value) === JSON.stringify(after.value) && previous.overridden === after.overridden)) return [];
        return [{ id: after.id, before: previous.value, after: after.value,
          operation: !after.overridden ? "Reset to default" : previous.overridden ? "Change override" : "Add override",
          applyMode: definition.apply_mode }];
      });
      const preview: UserImportPreview = { changes, diagnostics };
      this.#pendingImport = { preview, candidate, baseline };
      return preview;
    } catch (error) {
      candidate.dispose();
      throw error;
    }
  }

  /** Persist once before replacing live User; Device, bindings and other scopes stay intact. */
  confirmUserImport(preview: UserImportPreview): void {
    const pending = this.#pendingImport;
    if (!pending || pending.preview !== preview || pending.baseline !== this.exportUserProfile()) {
      throw new Error("User preferences changed; preview the import again.");
    }
    if (!this.#storage) throw new Error("User preferences cannot be saved on this device.");
    const snapshot = pending.candidate.exportScope("user");
    this.#storage.setItem(USER_SNAPSHOT_KEY, snapshot);
    this.#session.importScope("user", snapshot);
    this.cancelUserImport();
    this.problem = null;
    this.#notify();
  }

  cancelUserImport(): void {
    this.#importGeneration += 1;
    this.#pendingImport?.candidate.dispose();
    this.#pendingImport = null;
  }

  /** Calls `listener` now and after every committed change. */
  subscribe(listener: (preferences: ClientPreferences) => void): () => void {
    this.#listeners.add(listener);
    const values = this.values();
    this.#lastPublished = values;
    listener(values);
    return () => this.#listeners.delete(listener);
  }

  #committed(): void {
    try {
      this.#storage?.setItem(USER_SNAPSHOT_KEY, this.#session.exportScope("user"));
      this.problem = null;
    } catch (error) {
      this.problem = `Settings apply now but could not be saved: ${error instanceof Error ? error.message : String(error)}`;
    }
    this.#notify();
  }

  #notify(): void {
    const values = this.values();
    if (this.#lastPublished && JSON.stringify(this.#lastPublished) === JSON.stringify(values)) return;
    this.#lastPublished = values;
    for (const listener of this.#listeners) {
      listener(values);
    }
  }
}
