import { TrainingPanel } from "./world/training-panel";
import { FreshFight } from "./world/fresh-fight";
import { SandboxPanel } from "./world/sandbox-panel";
import { FeelPanelView } from "./world/feel-panel";
import { SandboxTimeline } from "./world/sandbox-timeline";
import type { SandboxFightItems, SandboxTemplate } from "./world/sandbox";
import { resetCharacterConfirmation, resetCharacterLabel, type FightWeapon } from "./generated/mmorpg-wasm/mmorpg_wasm.js";
import stagePieces from "../../content/ui/character-stage.json";
import { onlineCharacterId } from "./world/online-character-identity";
import { enableFrameProfile, profileBegin, profileEnd, profiling } from "./world/frame-profile";
import { GpuFrameTimer, RenderScaleController, effectiveScale } from "./world/render-scale";
import type * as THREE from "three";
import type { GreyhavenLighting } from "./world/lighting";
import { completeProjection, ProjectionDecoder, standInView, type ProjectionView, type ZoneSnapshot } from "./replication";
import type { GpuWorld } from "./world/gpu-world";
import {
  type ThreeSceneRenderer,
  type Matrix4Values,
  type RendererSceneNode,
} from "@moritzbrantner/three-d-renderer";
import { createEntryController, type EntryController } from "./character-entry";
import { browserStorage, cameFrom, errorMessage, requireElement } from "./page-shell";
import "./styles.css";
import { StageLoader, loadFailureText } from "./stage-loader";
import { frameDeltaSeconds } from "./demo-clock";
import { markStartup, startupMarks } from "./startup-marks";
import { loadGraph, type ProgramInfo } from "./load-graph/load-graph";
import { LoadOverlay, saveLoadReport } from "./load-graph/load-overlay";
import type { LocalWorld } from "./world/local-world";
import { LocalCharacters, VisitStorage } from "./world/local-characters";
import { startGpu } from "./world/gpu-start";
import { nextTask } from "./world/paced-links";
import { actionLabOptions, createScenarioWorld, importedRestClip, labExperiments, loadLocalWorld, prewarmLocalZone, presentZone, stopWorldBuildWorker, whenFarDerived, whenGrassDerived, whenSceneDerived } from "./world/wasm-runtime";
import { startZones, usePickerBindings } from "./world/character-picker";
import { chosenStartZone, DEFAULT_ZONE, pageAddress, type StartZone } from "./world/start-zone";
import { WorldSound } from "./world/world-sound";
import { ActionLabPanel, labQuery } from "./world/action-lab";
import { ExperimentPanel } from "./world/lab-experiment-panel";
import { LabLibrary } from "./world/lab-experiment";
import "./action-lab.css";
import { scenarioChoice, type ScenarioChoice, type ScenarioSource } from "./world/scenario-source";
import { webTransportConnector } from "./session/webtransport";
import { onlineChoice, type ZoneServer } from "./world/online-config";
import { AccountSignIn } from "./session/account-signin";
import { OnlineZoneSource } from "./world/online-zone-source";
import { BattleRoyaleEntry, matchStatus } from "./world/battle-royale/entry";
import { ControlsHelp, type ControlsPlace } from "./hud/controls-help";
import { ModeTabs, labelGameMenu, pageTitle } from "./front-end";
import { HudArrangement } from "./hud/hud-editor";
import { publishTopbarEdge } from "./hud/topbar-edge";
import { createArenaWorld, createPracticeWorld } from "./world/battle-royale/world";
import "./world/battle-royale/style.css";
import { WorldSession, type SessionTarget } from "./world/active-session";
import type { LinkState, WorldSource, ZoneWorld } from "./world/world-source";
import { EntryReadiness } from "./entry-readiness";
import { GraphicsSession } from "./graphics-session";
import type { WorldView } from "./world/world-view";
import type { GameAction } from "./input/game-controls";
import { createWorldInput } from "./input/world-input";
import type { Profile } from "@moritzbrantner/input-bindings";
import type { ViewerLook } from "./world/unit-presenter";
import { isGraphicsQuality, Preferences, RENDER_RESOLUTION_PIXEL_RATIO, type ClientPreferences, type GraphicsQuality, type RenderScale } from "./settings/preferences";
import { loadWasm, wasm } from "./wasm";
import { SettingsPanel } from "./settings/settings-panel";
import { defaultBindingProfile, loadBindingProfile, saveBindingProfile } from "./settings/binding-profiles";
import "./character-selection-layout.css";
import "./character-creation.css";
import "./class-hud.css";
import "./settings/settings.css";
import "./touch-controls.css";
import "./hud/hud-editor.css";
import { installAssetCache } from "./asset-cache/register";

// Keep downloaded game bytes for return visits on the built Pages site only (#410).
if (import.meta.env.PROD) { void installAssetCache(import.meta.env.BASE_URL); }

// The opening splash (index.html, content/ui/logo.json) plays on its own in CSS; a click, tap or
// key skips it, and it leaves the page once faded. It waited for this script, however long that took to download.
const splash = document.querySelector<HTMLElement>("#splash");
if (splash) {
  const painted = performance.getEntriesByName("first-contentful-paint")[0]?.startTime ?? 0;
  const hold = window.matchMedia("(prefers-reduced-motion: reduce)").matches ? 900 : Number.parseFloat(splash.style.getPropertyValue("--hold")) || 0;
  splash.style.setProperty("--wait", `${Math.max(0, hold - (performance.now() - painted))}ms`);
  splash.dataset.started = "true";
  const skip = () => { splash.dataset.skipped = "true"; };
  for (const type of ["pointerdown", "keydown"] as const) {
    window.addEventListener(type, skip, { once: true, capture: true });
  }
  splash.addEventListener("animationend", (event) => {
    if (event.target !== splash) { return; }
    splash.remove();
    for (const type of ["pointerdown", "keydown"] as const) { window.removeEventListener(type, skip, { capture: true }); }
  });
}

const canvas = requireElement<HTMLCanvasElement>("#world");
// The load graph (#1810): every same-origin fetch from the start, and its overlay.
loadGraph.observeResources();
const loadOverlay = new LoadOverlay(requireElement<HTMLElement>("#load-overlay"));
const characterSelect = requireElement<HTMLElement>("#character-select");
const enterWorldButton = requireElement<HTMLButtonElement>("#enter-world");
const enterWorldLabel = requireElement<HTMLElement>("#enter-world-label");
const enterWorldNote = requireElement<HTMLElement>("#enter-world-note");
const onlineToggle = requireElement<HTMLElement>("#online-toggle");
const playOnlineInput = requireElement<HTMLInputElement>("#play-online");
const onlineServerLabel = requireElement<HTMLElement>("#online-server");
const selectionNote = requireElement<HTMLElement>("#selection-note");
const worldMode = requireElement<HTMLElement>("#world-mode");
const connectionStatus = requireElement<HTMLElement>("#connection-status");
const stageLoader = new StageLoader(updateEntryButton);
const previewPending = requireElement<HTMLElement>("#preview-pending");
const previewSurface = requireElement<HTMLElement>("#preview-surface");
const returnButton = requireElement<HTMLButtonElement>("#return-to-characters");
const gameMenu = requireElement<HTMLDialogElement>("#game-menu");
const gameMenuEntries = requireElement<HTMLElement>("#game-menu-entries");
const resetCharacterButton = requireElement<HTMLButtonElement>("#game-menu-reset");
const resetConfirmation = requireElement<HTMLElement>("#reset-character");
const controlsButton = requireElement<HTMLButtonElement>("#game-menu-controls");
const controlsList = requireElement<HTMLElement>("#controls-help");
const controlsHelp = new ControlsHelp(() => boundProfile, browserStorage());
// The way back to the page of this site that opened the game, such as Battle Royale's start page.
const previousPage = cameFrom(document.referrer, new URL(location.href), import.meta.env.BASE_URL);
if (previousPage) {
  for (const link of document.querySelectorAll<HTMLAnchorElement>(".way-back")) {
    link.href = previousPage;
    link.hidden = false;
  }
}
// The HUD that shows for the whole session. A panel that shows only on demand (the party invite, Captain Thorn's loot)
// stays its owner's, which may already have read the session's first projection (#1863).
const worldUi = [...document.querySelectorAll<HTMLElement>("[data-world-ui]")];

// A transparent canvas: the CSS sky shows through behind the world. Everything is lit and drawn through
// render-engine's three.js lighting (#600), which multisamples its own HDR pass.
let presentation: typeof import("./world/page-presentation");
let lighting: GreyhavenLighting;
let camera: THREE.PerspectiveCamera;
let previewCamera: THREE.PerspectiveCamera;
let worldView: WorldView;
let graphics: GraphicsSession | undefined;
function selectionGpu(): GpuWorld | null {
  return graphics?.selectionGpu ?? null;
}
/** The three renderer the last frame drew with, for `?debug`'s live resource counts (#1005). */
let drawTarget: THREE.WebGLRenderer | null = null;
let renderer: ThreeSceneRenderer;
let enableWebGl: () => void;

/** The entry button's note while the stage shows a failure in full. */
let failureNote = "The game did not load.";
function webGlFailure(): void {
  failureNote = "WebGL is unavailable in this browser.";
  stageLoader.fail("This browser could not start WebGL, so the game cannot draw. Turn on hardware acceleration "
    + "(graphics acceleration) in the browser settings, or restart the browser, then reload.", true);
}

let lastTime = performance.now();
/**
 * Whether the stage revealed the selected figure, or gave up on it (#1331): the world loads after it, and Enter World
 * is enabled only once it has.
 */
let figureSettled = false;
let settleFigureShown: () => void = () => {};
const figureShown = new Promise<void>((resolve) => { settleFigureShown = resolve; });
function settleFigure(): void {
  figureSettled = true;
  settleFigureShown();
  updateEntryButton();
}
// The world: the shared Rust zone simulation, hosted locally through WASM, or a
// zone host reached over WebTransport when the page is configured for one
// (`?server=…&certHash=…`). Both share the WASM module's scenery, and
// presentation reads only decoded player-scoped projections from a source.
const online = onlineChoice(window.location.search, {
  server: import.meta.env.VITE_ZONE_SERVER,
  certificateHash: import.meta.env.VITE_ZONE_CERT_HASH,
});
/** The start zone this page's local world is in (`?start=`, #2117); null until the module that knows the zones loaded. */
let pageZone: StartZone | null = null;
// Prepared entries can supply scenery and art before the player joins a source.
let localEntry: Extract<SessionTarget, { kind: "local" }> | null = null;
let onlineEntry: Extract<SessionTarget, { kind: "online" }> | null = null;
let arenaRoute: Extract<SessionTarget, { kind: "arena" | "practice" }> | null = null;
let worldLoadError: string | null = null;
// A review scenario (#371, `?scenario=<name>&seed=<n>`) skips selection and enters a fresh,
// unsaved local world in that situation; F9 or Reset scenario restarts it from the same seed.
let scenario: ScenarioChoice | null = null;
let scenarioEntry: Extract<SessionTarget, { kind: "scenario" }> | null = null;
let scenarioAutoEntered = false;
try {
  scenario = scenarioChoice(window.location.search);
} catch (error) {
  worldLoadError = errorMessage(error);
}
const scenarioReset = requireElement<HTMLButtonElement>("#scenario-reset");
// The Action Lab (#381, `?scenario=action-lab&class=…`): a scenario with a configured character,
// pause/step/scrub and the inspector dock.
const actionLabRoot = requireElement<HTMLElement>("#action-lab");
let actionLab: ActionLabPanel | null = null;
let labExperimentPanel: ExperimentPanel | null = null;
let arenaError: string | null = null;
const arenaStatus = requireElement<HTMLElement>("#battle-royale-status");
const arenaResult = requireElement<HTMLElement>("#battle-royale-result");
const arenaProgress = requireElement<HTMLElement>("#battle-royale-progress");
const arenaNext = requireElement<HTMLButtonElement>("#battle-royale-next");
const activityChoice = requireElement<HTMLSelectElement>("#activity-choice");
const session = new WorldSession({
  start: startEntry,
  initializeView: initializeEntryView,
  prepare: prepareWorld,
  showWorld,
  leaveView: () => worldView.leave(),
  resumeView,
  showSelection,
  changed: updateEntryButton,
});
const entry: EntryController = createEntryController({
  arena: () => arenaEntry,
  online: () => chosenServer() !== null,
  practice: () => arenaRoute?.kind === "practice",
  scenario: () => scenarioEntry ? { name: scenarioEntry.choice.name, area: scenarioEntry.area } : scenario,
  localWorld: () => localEntry?.world ?? null,
  locked: () => session.state.phase !== "selection",
  someoneEntered: () => session.joined !== null,
  view: () => worldView,
  gpu: selectionGpu,
  changed: updateEntryButton,
  layoutPreview,
});
const arenaEntry = new BattleRoyaleEntry(
  activityChoice,
  {
    classes: requireElement<HTMLElement>("#arena-classes"),
    loadout: requireElement<HTMLElement>("#battle-royale-setup"),
    route: requireElement<HTMLElement>("#arena-route"),
  },
  entry.roster,
  refreshArenaWorld,
);
const modeTabs = new ModeTabs(
  requireElement<HTMLElement>("#mode-tabs"),
  activityChoice,
  requireElement<HTMLElement>("#selection-title"),
  requireElement<HTMLElement>("#selection-tagline"),
);

/** The page's layout and controls for the chosen mode, also before any world has loaded. */
function showActivity(): void {
  const mode = arenaEntry.selected ? "battle-royale" : "world";
  document.body.dataset.activity = mode;
  document.title = pageTitle(mode, null);
  onlineToggle.hidden = arenaEntry.selected || online.kind !== "online";
  updateEntryButton();
}

function refreshArenaWorld(): void {
  if (session.state.phase !== "selection") { return; }
  if (!localEntry) {
    showActivity();
    return;
  }
  arenaRoute = null;
  arenaError = null;
  session.clearFailure();
  try {
    if (arenaEntry.selected && arenaEntry.practice) {
      const base = entry.selectedCharacter();
      const practice = createPracticeWorld(() => ({ character: arenaEntry.character(base), equipment: arenaEntry.equipment() }), arenaEntry.netcodeTrial());
      arenaRoute = { kind: "practice", ...practice };
    } else if (arenaEntry.selected) {
      const server = arenaEntry.server();
      if (server) {
        const arena = createArenaWorld(server, () => arenaEntry.equipment(), arenaEntry.hostedBaselineDiagnostic());
        arenaRoute = { kind: "arena", server, ...arena };
      }
    }
  } catch (error) { arenaError = errorMessage(error); }
  const selected = displayWorld();
  if (selected && !graphics?.carries(selected)) {
    void ensureWorldView().then(view => {
      if (session.state.phase !== "selection" || displayWorld() !== selected) return;
      enableWebGl();
      canvas.classList.remove("world--over-gpu");
      view.load(selected);
      updateEntryButton();
    }, (error: unknown) => {
      if (session.state.phase !== "selection" || displayWorld() !== selected) return;
      arenaError = errorMessage(error);
      updateEntryButton();
    });
  } else if (selected) { worldView?.load(selected); }
  entry.syncPhysiqueAvailability();
  entry.refresh();
  showActivity();
}

arenaNext.addEventListener("click", () => {
  returnToCharacters();
  arenaEntry.nextMatch();
});

function showArenaMatch(target: SessionTarget): void {
  if (target.kind !== "arena") { return; }
  const { source } = target;
  const match = source.match;
  const viewerId = source.latestProjection()?.viewerId;
  arenaStatus.hidden = !match || viewerId === undefined;
  if (!match || viewerId === undefined) { return; }
  const status = matchStatus(match, viewerId);
  const diagnostic = [!source.predicted ? "baseline movement" : null, source.hitRewind ? "hit rewind" : null].filter(Boolean);
  const detail = diagnostic.length ? `${status.detail} · Diagnostic: ${diagnostic.join(" · ")}` : status.detail;
  if (arenaResult.textContent !== status.result) { arenaResult.textContent = status.result; }
  if (arenaProgress.textContent !== detail) { arenaProgress.textContent = detail; }
  arenaNext.hidden = !status.canConfigure;
  if (match.zone.viewer.dead) {
    requireElement<HTMLElement>("#unit-status").textContent = "Eliminated from this match.";
  }
}


let worldSound: Promise<void> | undefined;
function startWorldSound(): void {
  worldSound ??= WorldSound.open(wasm.soundManifest).then(sound => { if (sound) worldView.attachSound(sound); });
}
const worldElements = {
  canvas,
  sky: requireElement<HTMLElement>("#sky"),
  worldMap: requireElement<HTMLElement>("#world-map"),
  minimap: {
    root: requireElement<HTMLElement>("#minimap"),
    canvas: requireElement<HTMLCanvasElement>("#minimap-canvas"),
    zoomIn: requireElement<HTMLButtonElement>("#minimap-zoom-in"),
    zoomOut: requireElement<HTMLButtonElement>("#minimap-zoom-out"),
    northUp: requireElement<HTMLButtonElement>("#minimap-north-up"),
  },
  overlay: requireElement<HTMLElement>("#debug-overlay"),
  areaName: requireElement<HTMLElement>("#area-name"),
  unitStatus: requireElement<HTMLElement>("#unit-status"),
  combatFeedback: requireElement<HTMLElement>("#combat-feedback"),
  classHud: requireElement<HTMLElement>("#class-hud"),
  experienceBar: requireElement<HTMLProgressElement>("#experience-bar"),
  experienceStatus: requireElement<HTMLElement>("#experience-status"),
  progressionFeedback: requireElement<HTMLElement>("#progression-feedback"),
  loot: {
    panel: requireElement<HTMLElement>("#loot-panel"),
    toggle: requireElement<HTMLButtonElement>("#loot-toggle"),
    close: requireElement<HTMLButtonElement>("#loot-close"),
    title: requireElement<HTMLElement>("#loot-title"),
    rewards: requireElement<HTMLElement>("#loot-rewards"),
    claim: requireElement<HTMLButtonElement>("#loot-claim"),
    feedback: requireElement<HTMLElement>("#loot-feedback"),
    copper: requireElement<HTMLElement>("#copper-status"),
  },
  waystone: {
    panel: requireElement<HTMLElement>("#waystone-panel"),
    title: requireElement<HTMLElement>("#waystone-title"),
    destinations: requireElement<HTMLElement>("#waystone-destinations"),
    status: requireElement<HTMLElement>("#waystone-status"),
  },
  bags: {
    panel: requireElement<HTMLElement>("#bags-panel"),
    toggle: requireElement<HTMLButtonElement>("#bags-toggle"),
    close: requireElement<HTMLButtonElement>("#bags-close"),
    slots: requireElement<HTMLElement>("#bag-slots"),
    quantity: requireElement<HTMLInputElement>("#bag-quantity"),
    selection: requireElement<HTMLElement>("#bag-selection"),
    status: requireElement<HTMLElement>("#bag-status"),
    feedback: requireElement<HTMLElement>("#bag-feedback"),
    equip: requireElement<HTMLButtonElement>("#bag-equip"),
  },
  character: {
    panel: requireElement<HTMLElement>("#character-panel"),
    toggle: requireElement<HTMLButtonElement>("#character-toggle"),
    close: requireElement<HTMLButtonElement>("#character-close"),
    status: requireElement<HTMLElement>("#character-status"),
    slots: requireElement<HTMLElement>("#equipment-slots"),
    stats: requireElement<HTMLElement>("#character-stats"),
    feedback: requireElement<HTMLElement>("#character-feedback"),
  },
  vendor: {
    panel: requireElement<HTMLElement>("#vendor-panel"),
    toggle: requireElement<HTMLButtonElement>("#vendor-toggle"),
    close: requireElement<HTMLButtonElement>("#vendor-close"),
    title: requireElement<HTMLElement>("#vendor-title"),
    status: requireElement<HTMLElement>("#vendor-status"),
    offers: requireElement<HTMLElement>("#vendor-offers"),
    sales: requireElement<HTMLElement>("#vendor-sales"),
    feedback: requireElement<HTMLElement>("#vendor-feedback"),
  },
  quests: {
    dialog: requireElement<HTMLElement>("#quest-dialog"),
    dialogToggle: requireElement<HTMLButtonElement>("#quest-dialog-toggle"),
    dialogClose: requireElement<HTMLButtonElement>("#quest-dialog-close"),
    dialogTitle: requireElement<HTMLElement>("#quest-dialog-title"),
    dialogStatus: requireElement<HTMLElement>("#quest-dialog-status"),
    dialogQuests: requireElement<HTMLElement>("#quest-dialog-quests"),
    dialogFeedback: requireElement<HTMLElement>("#quest-dialog-feedback"),
    log: requireElement<HTMLElement>("#quest-log"),
    logToggle: requireElement<HTMLButtonElement>("#quest-log-toggle"),
    logClose: requireElement<HTMLButtonElement>("#quest-log-close"),
    logQuests: requireElement<HTMLElement>("#quest-log-quests"),
    logFeedback: requireElement<HTMLElement>("#quest-log-feedback"),
    tracker: requireElement<HTMLElement>("#objective"),
    notice: requireElement<HTMLElement>("#quest-notice"),
    markers: requireElement<HTMLElement>("#quest-markers"),
  },
  nameplates: requireElement<HTMLElement>("#nameplates"),
  depthsLoot: {
    panel: requireElement<HTMLElement>("#depths-loot-panel"),
    list: requireElement<HTMLElement>("#depths-loot-list"),
  },
  party: {
    frame: requireElement<HTMLElement>("#party-frame"),
    list: requireElement<HTMLElement>("#party-list"),
    leave: requireElement<HTMLButtonElement>("#party-leave"),
    prompt: requireElement<HTMLElement>("#party-invite"),
    promptText: requireElement<HTMLElement>("#party-invite-text"),
    accept: requireElement<HTMLButtonElement>("#party-accept"),
    decline: requireElement<HTMLButtonElement>("#party-decline"),
    targetInvite: requireElement<HTMLButtonElement>("#party-invite-target"),
  },
  chat: {
    frame: requireElement<HTMLElement>("#chat"),
    log: requireElement<HTMLElement>("#chat-log"),
    form: requireElement<HTMLFormElement>("#chat-form"),
    input: requireElement<HTMLInputElement>("#chat-input"),
  },
};

let initializingView: Promise<WorldView> | undefined;
function ensureWorldView(): Promise<WorldView> {
  return initializingView ??= initializeView();
}
async function initializeView(): Promise<WorldView> {
  [presentation] = await Promise.all([import("./world/page-presentation"), loadWasm((fraction) => stageLoader.downloading(fraction))]);
  const display = presentation.pageRenderer(canvas, target => { drawTarget = target; }, webGlFailure);
  lighting = display.lighting;
  renderer = display.renderer;
  enableWebGl = display.start;
  const planes = wasm.cameraRules();
  camera = new presentation.three.PerspectiveCamera(50, 1, planes.nearPlaneMetres, planes.farPlaneMetres);
  previewCamera = new presentation.three.PerspectiveCamera(48, 1, 0.1, 80);
  worldView = new presentation.WorldView(renderer, camera, lighting, worldElements);
  worldView.interaction.onPointerLockLost = openGameMenu;
  worldView.interaction.onWheelAction = input.wheelAction;
  worldView.onArtProgress = updateEntryButton;
  graphics?.attachView(worldView);
  if (new URLSearchParams(location.search).has("debug")) {
    Object.assign(Reflect.get(window, "__valeDebug"), worldView.debugApi());
  }
  if (appliedPreferences) applyPreferences(appliedPreferences);
  bindProfile(boundProfile);
  resize();
  return worldView;
}
/**
 * The HUD's arrangement and Edit HUD (#1650): saved as ordinary `hud.*` User preferences, so
 * Settings' reset, export and import cover it too.
 */
const hudArrangement = new HudArrangement({
  save: (layout) => {
    if (!loadedPreferences) { return "Settings are still loading."; }
    try {
      loadedPreferences.applyMany(wasm.hudLayoutSettings(layout));
    } catch (error) {
      return `The HUD layout was not saved: ${errorMessage(error)}`;
    }
    return loadedPreferences.problem;
  },
  onEditingChange: (editing) => {
    // Opening or closing Edit HUD never leaves movement, a drag or an action held.
    input.retire(editing ? "hudEditOpened" : "hudEditClosed");
    worldView?.interaction.cancelPointer();
    if (!editing) { canvas.focus({ preventScroll: true }); }
  },
});
/** Whether the Settings modal is open: it blocks game keys and pauses only the local zone (#41 Q8). */
let settingsOpen = false;
/** The fresh fighting rules' controls (#1897), made with the first world frame, once the camera exists. */
let freshFight: FreshFight | null = null;
const input = createWorldInput({
  fight: () => freshFight,
  current: () => session.active?.world ?? null,
  view: () => worldView,
  // Edit HUD (#1650) owns the keyboard and pointer like Settings; the world keeps running.
  modal: () => settingsOpen || gameMenu.open || hudArrangement.editing,
  selection: () => {
    const { phase } = session.state;
    return phase === "joining" || phase === "preparing"
      ? { creating: true, nameKeyboard: false, padPanel: false }
      : entry.screen();
  },
  selectionAction: (action: GameAction) => {
    if (action === "ui.enterWorld") {
      void enterWorld();
    } else if (session.state.phase === "joining" || session.state.phase === "preparing") {
      if (action === "ui.cancelCreation" || action === "ui.creationBack") { session.cancel(); }
    } else if (session.state.phase === "selection") {
      entry.action(action);
    }
  },
  openMenu: openGameMenu,
  showControls: () => {
    openGameMenu();
    if (gameMenu.open) { showControlsHelp(); }
  },
  leave: returnToCharacters,
  reset: resetScenario,
});
// Client preferences live in the shared settings session; the client only applies them.
/** The preferences last applied, for `?debug`'s graphics probe (#1383). */
let appliedPreferences: ClientPreferences | null = null;
function applyPreferences(preferences: ClientPreferences): void {
  appliedPreferences = preferences;
  hudArrangement.setValues(preferences.hud);
  if (worldView) {
    camera.fov = preferences.fieldOfViewDegrees;
    camera.updateProjectionMatrix();
    worldView.interaction.setLookSensitivity(preferences.lookSensitivity);
    worldView.interaction.setLookInversion(preferences.invertVerticalLook);
    worldView.interaction.setHoldCamera(preferences.holdCamera);
    worldView.interaction.setAimStyle(preferences.aimStyle);
    worldView.interaction.setWheels(preferences.wheels);
    worldView.setMotionPreference(preferences.reduceMotion);
    worldView.setNameplates(preferences.nameplates.mode, preferences.nameplates.scale);
    worldView.setAudioPreferences(preferences.audio);
    worldView.setWorldDetail(preferences.worldDetail);
    worldView.setGraphicsQuality(preferences);
  } else {
    selectionGpu()?.setGraphicsQuality(preferences);
  }
  selectionGpu()?.setReducedMotion(preferences.reduceMotion === "reduce" || preferences.reduceMotion === "system" && matchMedia("(prefers-reduced-motion: reduce)").matches);
  if (maxPixelRatio !== preferences.maxPixelRatio || renderScale !== preferences.renderScale) {
    if (preferences.renderScale === "auto" && renderScale !== "auto") autoScale.reset();
    maxPixelRatio = preferences.maxPixelRatio;
    renderScale = preferences.renderScale;
    resize();
  }
  if (preferences.reduceMotion === "system") {
    delete document.documentElement.dataset.motion;
  } else {
    document.documentElement.dataset.motion = preferences.reduceMotion;
  }
}
const preferences = Preferences.open(browserStorage());
let loadedPreferences: Preferences | null = null;
preferences.then((loaded) => {
  loadedPreferences = loaded;
  loaded.subscribe(applyPreferences);
}, (error: unknown) => console.error(error));

/**
 * The graphics preset `auto` stands for on this device (#1383): the shared rule (`mmorpg_presentation::quality`) over
 * the GPU the WebGL context names. `?quality=low|medium|high` replaces the suggestion for this page only, so review
 * and profiling runs draw one preset on any renderer; a preset the player chose still wins over either.
 */
function suggestedQuality(): GraphicsQuality {
  const forced = new URLSearchParams(window.location.search).get("quality");
  if (isGraphicsQuality(forced)) return forced;
  // The renderer made the canvas's context at startup; asking again returns it.
  const gl = drawTarget?.getContext() ?? (worldView && !selectionGpu() ? canvas.getContext("webgl2") : null);
  if (!gl) return "medium";
  const debug = gl.getExtension("WEBGL_debug_renderer_info");
  const name = String(gl.getParameter(debug ? debug.UNMASKED_RENDERER_WEBGL : gl.RENDERER) ?? "");
  const suggested = wasm.suggestGraphicsQuality(name);
  return isGraphicsQuality(suggested) ? suggested : "medium";
}
function applySuggestedQuality(): void {
  void preferences.then((loaded) => loaded.setSuggestedQuality(suggestedQuality()))
    .catch((error: unknown) => console.error(error));
}

// Each character's bindings are its own input-bindings profile, swapped in when the selection changes.
let boundCharacterId: string | null = null;
let boundProfile = defaultBindingProfile("");
function syncBindingProfile(): void {
  const characterId = entry.roster.selected();
  if (characterId === boundCharacterId) {
    return;
  }
  boundCharacterId = characterId;
  const storage = browserStorage();
  const loaded = storage ? loadBindingProfile(storage, characterId) : { profile: defaultBindingProfile(characterId), problem: null };
  if (loaded.problem) {
    console.warn(`Key bindings for ${characterId}: ${loaded.problem}`);
  }
  bindProfile(loaded.profile);
}

/** Runs `profile` and shows its working directed-strike binding on the Heroic Strike slot. */
function bindProfile(profile: Profile): void {
  boundProfile = profile;
  input.bind(profile);
}

const settingsPanel = new SettingsPanel({
  dialog: requireElement<HTMLDialogElement>("#settings-dialog"),
  close: requireElement<HTMLButtonElement>("#settings-close"),
  categories: requireElement<HTMLElement>("#settings-categories"),
  categorySelect: requireElement<HTMLSelectElement>("#settings-category-select"),
  search: requireElement<HTMLInputElement>("#settings-search"),
  resetCategory: requireElement<HTMLButtonElement>("#settings-reset-category"),
  content: requireElement<HTMLElement>("#settings-content"),
  status: requireElement<HTMLElement>("#settings-status"),
  resetAll: requireElement<HTMLButtonElement>("#settings-reset-all"),
  exportUser: requireElement<HTMLButtonElement>("#settings-export-user"),
  importUser: requireElement<HTMLInputElement>("#settings-import-user"),
}, {
  preferences,
  bindings: () => {
    syncBindingProfile();
    const characterId = entry.roster.selected();
    return {
      characterName: entry.selectedCharacter().name,
      profile: boundProfile,
      save: (profile) => {
        const storage = browserStorage();
        if (!storage) {
          return "Browser storage is unavailable; the binding change was not saved.";
        }
        try {
          saveBindingProfile(storage, characterId, profile);
        } catch (error) {
          return `The binding change was not saved: ${errorMessage(error)}`;
        }
        // Only a durably saved profile becomes the running mapping.
        if (characterId === boundCharacterId) {
          bindProfile(profile);
        }
        return null;
      },
    };
  },
  onOpenChange: (open) => {
    settingsOpen = open;
    // Opening or closing Settings never leaves movement, a drag or an action held.
    input.retire(open ? "settingsOpened" : "settingsClosed");
    worldView?.interaction.cancelPointer();
    lastTime = performance.now();
  },
});
for (const button of [requireElement<HTMLButtonElement>("#world-settings"), requireElement<HTMLButtonElement>("#selection-settings")]) {
  button.addEventListener("click", (event) => {
    // A mouse-opened Settings returns focus to the world so game keys keep working afterwards.
    settingsPanel.show(session.active !== null && event.detail > 0 ? canvas : undefined);
  });
}

// Debug-only camera and public-source hooks for deterministic acceptance; `?debug` enables them.
if (new URLSearchParams(window.location.search).has("debug")) {
  Object.assign(window, { __valeDebug: { worldSource: () => (currentTarget()?.world ?? chosenTarget()?.world)?.source ?? null,
    // The complete projection a page view stands for, and the page view of a complete fixture projection (#1084).
    complete: (view: ProjectionView | ZoneSnapshot | null) => (view ? completeProjection(view) : null),
    pageView: (snapshot: ZoneSnapshot) => standInView(snapshot),
    projectionReplay: () => new ProjectionDecoder(),
    // Which backend draws, why, and the WebGPU world's counters (#1382); `loseGraphicsDevice` loses its device.
    graphics: () => graphics?.report(),
    loseGraphicsDevice: () => graphics?.loseDevice(),
    // The art files the WebGPU world read so far, as site paths (#1470); null without one.
    graphicsFilesRead: () => graphics?.filesRead(),
    loadingReport: () => ({ ...loading, marks: startupMarks(), startArea: entry.startArea(), art: artProgress(entry.startArea()), allArt: artProgress(null), prebuild: worldView?.prebuildReport(),
      // The load graph's whole export (#1810): plan, node states, findings and what the first world frame waited for.
      loadGraph: loadGraph.exportReport() }),
    // The selection stage's figure and whether the selected look (its body, garments and hair) still loads (#1459).
    selectionStage: () => ({ ...(selectionGpu() ? previewStatus : worldView?.selectionPreviewStatus(entry.preview.look(true))), lookLoading: selectionGpu() ? !previewStatus.outfit : worldView?.selectionLookLoading() }),
    // Zone presentation lifecycle (#1005): live three resource counts.
    rendererMemory: () => (drawTarget ? { ...drawTarget.info.memory, programs: drawTarget.info.programs?.length ?? 0, retainedBundles: presentation.retainedBundleCount() } : null),
  } });
}
// The load graph overlay (#1810): shown with `?loading`; F2 toggles it and Shift+F2 saves its JSON export in any build.
if (new URLSearchParams(window.location.search).has("loading")) { loadOverlay.toggle(); }
window.addEventListener("keydown", (event) => {
  if (event.key !== "F2" || event.repeat) return;
  event.preventDefault();
  if (event.shiftKey) { saveLoadReport(); } else { loadOverlay.toggle(); }
});
// The hitbox debug overlay (#1311): on with `?hitboxes`; F10 toggles it under `?hitboxes` or `?debug`. It draws the
// page-hosted zone's own hit geometry, so an online world shows none.
const hitboxParams = new URLSearchParams(window.location.search);
let hitboxesOn = hitboxParams.has("hitboxes");
if (hitboxesOn || hitboxParams.has("debug")) {
  window.addEventListener("keydown", (event) => {
    if (event.key !== "F10" || event.repeat) return;
    event.preventDefault();
    hitboxesOn = !hitboxesOn;
    if (!hitboxesOn) worldView?.showHitboxes(null, [0, 0, 0], performance.now());
  });
}

// Opt-in per-frame phase timings for scripts/profile-browser.py (#546).
if (new URLSearchParams(window.location.search).has("profile")) {
  Object.assign(window, { __valeProfile: enableFrameProfile() });
}

const selectionStageNodes: RendererSceneNode[] = stagePieces.map(piece => {
  const size = piece.size as [number, number, number];
  const geometry = piece.kind === "box" ? { kind: "box" as const, size }
    : piece.kind === "sphere" ? { kind: "sphere" as const, radius: size[0] }
    : { kind: "cylinder" as const, radius: size[0], height: size[1] };
  return { id: piece.id, geometry, color: piece.color as `#${string}`, transform: { translation: piece.position as [number, number, number] } };
});

/** The zone host Enter World joins, when online play is chosen. */
function chosenServer(): ZoneServer | null {
  if (arenaEntry.selected) { return arenaRoute?.kind === "arena" ? arenaRoute.server : null; }
  return online.kind === "online" && playOnlineInput.checked ? online.server : null;
}

/** The start zone whose page the selected local character needs, when this page hosts another (#2117). */
function otherStartZone(): StartZone | null {
  if (!localEntry || scenario || arenaEntry.selected || online.kind === "invalid" || chosenServer()) { return null; }
  return entry.elsewhere();
}

function chosenTarget(): SessionTarget | null {
  if (scenario) { return scenarioEntry; }
  if (arenaEntry.selected) { return arenaRoute; }
  if (online.kind === "invalid") { return null; }
  if (chosenServer()) { return onlineEntry; }
  // Another start zone's character never enters this page's world, whose zone would move it here.
  return otherStartZone() ? null : localEntry;
}

function currentTarget(): SessionTarget | null {
  const state = session.state;
  return state.phase === "selection" ? null : state.target;
}

/** The renderer can also draw the unjoined selection's scenery before its route is ready. */
function displayWorld(): ZoneWorld | null {
  return currentTarget()?.world ?? chosenTarget()?.world ?? localEntry?.world ?? null;
}

/** Whether the selected figure has settled on the stage, which Enter World waits for (#1331); scenarios skip selection. */
function figureReady(): boolean {
  return (figureSettled && stageLoader.state !== "failed") || scenario !== null;
}

function entryNote(): string {
  const state = session.state;
  if (stageLoader.state === "failed") { return failureNote; }
  if (!figureReady() && !worldLoadError && online.kind !== "invalid") { return stageLoader.note; }
  if (state.phase === "preparing") { return "Preparing the world…"; }
  if (state.phase === "selection" && state.failure) { return state.failure; }
  if (arenaEntry.selected) {
    if (!localEntry) { return worldLoadError ?? "Loading the arena…"; }
    if (arenaError) { return arenaError; }
    if (arenaRoute?.kind === "practice") {
      return state.phase === "joining" ? "Entering the practice arena…" : "Practice against training targets in this browser";
    }
    if (!arenaRoute) { return "Enter a match server to play with friends."; }
    if (state.phase === "joining") { return "Joining Battle Royale…"; }
    return `Join Battle Royale at ${arenaRoute.server.label}`;
  }
  if (scenario && !scenarioEntry) { return worldLoadError ?? `Loading review scenario ${scenario.name}…`; }
  const server = chosenServer();
  if (online.kind === "invalid") { return `Online play is misconfigured: ${online.message}`; }
  if (!localEntry) {
    return worldLoadError ? `The zone simulation could not load: ${worldLoadError}` : "Loading the zone simulation…";
  }
  const other = otherStartZone();
  if (other) { return `${entry.selectedCharacter().name} is in ${other.title}. The page opens it first.`; }
  const { loaded, total } = artProgress(entry.startArea());
  if (!entryArtReady()) { return `Loading ${pageZone?.title}… ${loaded} of ${total} pieces`; }
  if (state.phase === "selection" && worldHeld) { return "Preparing the world… You can customize your character meanwhile."; }
  const { name } = entry.selectedCharacter();
  if (state.phase === "joining") { return server ? `Connecting to ${server.label}…` : `Joining with ${name}…`; }
  const place = entry.continuationLabel().place;
  const start = server ? `Join ${server.label} with ${name}` : `Start ${name}${place ? ` in ${place}` : ""}`;
  return artReady() ? start : `${start} · art loading ${loaded} of ${total}`;
}

/** Holds Enter World until the world behind the character screen is prepared (#1964). */
const entryReadiness = new EntryReadiness(updateEntryButton);
/** Whether that alone holds it now. */
let worldHeld = false;

/**
 * Whether the page has prepared all it can of `target`'s world while selection shows: the worker's scenery, and for a
 * local character, whose entry is known, its first view.
 */
function worldPrepared(target: SessionTarget): boolean {
  // Arenas need none of the Vale; a review scenario enters by itself.
  if (target.kind !== "local" && target.kind !== "online") { return true; }
  const gpu = selectionGpu();
  if (!sceneDerived || (!gpu && !(farDerived && grassDerived))) { return false; }
  if (target.kind !== "local" || !entry.selectedEntry()) { return true; }
  return gpu ? gpu.warmSettled() : worldView.prebuildReport().prepared;
}

function updateEntryButton(): void {
  const { phase } = session.state;
  const ready = artReady();
  // Only once `enterWorld` would go ahead: since the entry tier holds the spawn's kits (#1811),
  // the start area's pieces can finish first, and entering then returns at once, so a one-shot
  // auto-entry left the scenario at the picker.
  if (scenarioEntry && !scenarioAutoEntered && phase === "selection" && ready && figureReady() && entryArtReady()) {
    scenarioAutoEntered = true;
    void enterWorld();
    return;
  }
  const target = chosenTarget();
  const server = chosenServer();
  if (ready) { markStartup("art-settled"); }
  const loaded = target !== null && phase === "selection" && figureReady() && entryTierReady(target);
  worldHeld = loaded && !entryReadiness.ready(worldPrepared(target));
  const other = phase === "selection" ? otherStartZone() : null;
  enterWorldButton.disabled = other === null && (!loaded || worldHeld);
  // The local zone's terrain physics, so joining it does not prepare that on the way in (#855).
  if (loaded && target.kind === "local") { prewarmLocalZone(); }
  if (loaded && !worldHeld) { markStartup("enter-enabled"); }
  if (selectionGpu() && phase === "selection") { graphics?.entryReady(); }
  prebuildEntry();
  let label = "Enter World";
  if (arenaEntry.selected) { label = arenaEntry.practice ? "Start practice" : "Join Battle Royale"; }
  if (other) { label = `Open ${other.title}`; }
  if (phase === "joining" || phase === "preparing") { label = "Entering…"; }
  enterWorldLabel.textContent = label;
  enterWorldNote.textContent = entryNote();
  playOnlineInput.disabled = phase !== "selection";
  arenaEntry.setLocked(phase !== "selection");
  modeTabs.sync();
  if (arenaEntry.selected && arenaEntry.practice) {
    selectionNote.textContent = "Practice runs in this browser, without a server. Come back here to change your loadout.";
  } else if (arenaEntry.selected) {
    selectionNote.textContent = "Hosted PvP. Choose a build before joining; change it after elimination or between matches.";
  } else {
    selectionNote.textContent = server
      ? `Online: the zone host at ${server.label} runs this world for every page that joins it. Hosts with character storage save your character progress.`
      : "Single-player demo: the shared Rust zone simulation runs in this browser. Character progress and the world are saved in this browser.";
  }
}

/** Whether the world-build worker's static scene has reached the page (#855), so the prebuild can start. */
let sceneDerived = false;
/** Whether the worker's terrain far levels, packed after the scene, have reached the page (#855), for the ground part. */
let farDerived = false;
/** Whether the worker's grass, derived after the scene, has reached the page (#855), so the prebuild can finish. */
let grassDerived = false;
/**
 * Prebuilds the chosen world's entry while selection shows (#855, owner decision 2026-11-23): its static scene as soon
 * as the worker derived it, the view at the selected local character's expected entry, and that view's programs and
 * textures once the entry art is in. Online, arena and scenario entries build only the static scene: where they start
 * is not known here. Nothing joins.
 */
function prebuildEntry(): void {
  const target = chosenTarget();
  if (!target || !sceneDerived || session.state.phase !== "selection") { return; }
  // On WebGPU the character screen needs no world view: it is made once the worker has handed over its last part, while
  // the WebGPU world still waits for its files.
  if (selectionGpu() && !worldView) {
    if (!initializingView && grassDerived) { void openViewAhead(); }
    return;
  }
  // The selected character's expected entry, whose figures the prebuild warms (#1812).
  worldView?.setExpectedEntry(target.kind === "local" ? entry.expectedEntry() : null);
  worldView?.prebuild(target.world, target.kind === "local" ? entry.selectedEntry() : null, entryArtReady(), { far: farDerived, grass: grassDerived });
}

/**
 * Makes the world view behind a WebGPU character screen (#1919), a step per task, so Enter World finds the static
 * scene's data and the minimap built. An entry meanwhile goes on from what is there, and reports a failure.
 */
async function openViewAhead(): Promise<void> {
  try {
    await ensureWorldView();
    await nextTask();
    const target = chosenTarget();
    if (!target || session.state.phase !== "selection") { return; }
    worldView.load(target.world);
    await nextTask();
    prebuildEntry();
  } catch (error) {
    console.warn("The world view could not be made ahead; Enter World makes it.", error);
  }
}

/** A zone host world over WebTransport, drawn with the scenery the page loaded. */
function createOnlineEntry(local: LocalWorld, server: ZoneServer): Extract<SessionTarget, { kind: "online" }> {
  const account = AccountSignIn.forWorld(server, import.meta.env, location.origin);
  const baselineCombat = new URLSearchParams(location.search).get("combat") === "baseline";
  const world: ZoneWorld = {
    ...local,
    source: new OnlineZoneSource({
      account,
      route: server.route,
      // Projections must come from the content revision this scenery shows.
      contentRevision: local.scenery.scenery.contentRevision,
      connector: webTransportConnector(server.certificateHash),
      resolveCharacterId: (id) => navigator.locks.request("mmorpg-online-character-ids", () => onlineCharacterId(window.localStorage, id)),
      enterZone: (zoneId) => presentWorldZone(world, zoneId),
      createPrediction: (zoneId) => wasm.MovementPrediction.forZone(zoneId, baselineCombat),
      soloCombat: !baselineCombat,
    }),
  };
  return { kind: "online", world, account, server };
}

/** The scenery revision belongs to its world, even after switching to another prepared route. */
const zoneInView = new WeakMap<ZoneWorld, number>();
/** The zone the module presents: the page's start zone (#2117), then whatever a world was last shown in. */
let presentedZone: number | null = null;

function followLocalZone(target: SessionTarget): void {
  if (target.kind !== "local" && target.kind !== "scenario") { return; }
  const world = target.world;
  const zone = world.source.latestProjection()?.zoneId;
  if (zone !== undefined) { presentWorldZone(world, zone); }
}

function presentWorldZone(world: ZoneWorld, zoneId: number): bigint {
  const pageZoneId = pageZone?.zone ?? DEFAULT_ZONE;
  const inView = zoneInView.get(world) ?? pageZoneId;
  // The page's worlds share the module's presentation, so another world may have taken it elsewhere meanwhile.
  if (inView !== zoneId || (presentedZone ?? pageZoneId) !== zoneId) {
    const name = startZones().find((zone) => zone.zone === zoneId)?.title ?? world.name;
    Object.assign(world, presentZone(zoneId), { name });
    presentedZone = zoneId;
    zoneInView.set(world, zoneId);
    worldView?.load(world);
    if (session.joined?.world === world) { worldView.enter(input.sample(), null); }
  }
  return world.scenery.scenery.contentRevision;
}

function showLinkState(state: LinkState): void {
  const text = state === "reconnecting" ? "Reconnecting…" : state === "travelling" ? "Travelling…" : "";
  if (connectionStatus.textContent !== text) {
    connectionStatus.textContent = text;
  }
}

/** The framed height around the figure standing at y 0.1, and its centre. */
const PREVIEW_SPAN = 3.05;
const PREVIEW_CENTRE_Y = 1.5;
/** The face close-up (#411): the head of the PREVIEW_HEIGHT figure. */
const CLOSE_UP_SPAN = 0.75;
const CLOSE_UP_CENTRE_Y = 2.55;
/** The close-up amount the WebGL preview camera was last laid out for; a framing ease lays it out each frame. */
let laidOutCloseUp = -1;

function layoutPreview() {
  if (!previewCamera || session.joined) return;
  const width = Math.max(canvas.clientWidth, 1);
  const height = Math.max(canvas.clientHeight, 1);
  const rect = previewSurface.getBoundingClientRect();
  // The figure (PREVIEW_HEIGHT plus headroom for hats) fills most of the preview's height (#362 owner
  // review); narrow layouts are bounded by the width instead.
  const displayHeight = Math.max(1, Math.min(rect.height * 0.9, rect.width * 1.9));
  // The framing eases from the whole figure (0) toward the face (1) through the hair's portrait (#1528).
  const closeUp = entry.preview.closeUp();
  laidOutCloseUp = closeUp;
  const mix = (whole: number, face: number) => whole + (face - whole) * closeUp;
  const span = mix(PREVIEW_SPAN, CLOSE_UP_SPAN);
  const centreY = mix(PREVIEW_CENTRE_Y, CLOSE_UP_CENTRE_Y);
  const distance = span * height / (2 * Math.tan(presentation.three.MathUtils.degToRad(24)) * displayHeight);
  previewCamera.position.set(4.5, mix(1.25, 0), 7.1).normalize().multiplyScalar(distance).add(new presentation.three.Vector3(-1.2, centreY, 0));
  previewCamera.lookAt(-1.2, centreY, 0);
  previewCamera.setViewOffset(width, height, width / 2 - (rect.left + rect.width / 2), height / 2 - (rect.top + rect.height / 2), width, height);
  previewCamera.updateMatrixWorld(true);
}

/** The render-resolution setting's cap on canvas pixels per CSS pixel; its default until preferences load. */
let maxPixelRatio: number = RENDER_RESOLUTION_PIXEL_RATIO.balanced;
/** The render-scale setting (#1107) and Auto's dynamic resolution, timed by the GPU where it can be. */
let renderScale: RenderScale = 1;
const autoScale = new RenderScaleController();
/** Times frames on the drawing renderer's own context, once it has drawn (`drawTarget`), as the profiler does. */
let gpuTimer: GpuFrameTimer | null | undefined;
function gpuFrameTimer(): GpuFrameTimer | null {
  if (gpuTimer === undefined && drawTarget) {
    const gl = drawTarget.getContext();
    gpuTimer = gl instanceof WebGL2RenderingContext ? new GpuFrameTimer(gl) : null;
  }
  return gpuTimer ?? null;
}

function resize() {
  const width = Math.max(canvas.clientWidth, 1);
  const height = Math.max(canvas.clientHeight, 1);
  if (!camera) return;
  camera.aspect = width / height;
  camera.updateProjectionMatrix();
  // The scene draws at its render scale of the canvas; the DOM HUD over it stays at full resolution.
  const scale = effectiveScale(renderScale, autoScale);
  renderer.setSize(width, height, Math.min(window.devicePixelRatio, maxPixelRatio) * scale);
  layoutPreview();
}

/** Auto render scale (#1107): one frame's GPU time, or its pacing without a GPU timer, steps the scale. */
function sampleAutoScale(frameMilliseconds: number): void {
  const timer = gpuFrameTimer();
  const samples = timer?.supported ? timer.take() : [frameMilliseconds];
  for (const sample of samples) {
    if (autoScale.sample(sample) !== null) resize();
  }
}
if (new URLSearchParams(window.location.search).has("debug")) {
  Object.assign(window, {
    // The graphics preset in effect and what the lighting resolved it to on this context (#1383).
    __graphicsQuality: () => ({
      quality: appliedPreferences?.graphicsQuality ?? null, auto: appliedPreferences?.graphicsQualityAuto ?? null,
      preset: appliedPreferences?.quality ?? null, worldDetail: appliedPreferences?.worldDetail ?? null, renderScale,
      scale: effectiveScale(renderScale, autoScale), shadows: lighting?.quality,
      renderer: drawTarget ? String(drawTarget.getContext().getParameter(drawTarget.getContext().getExtension("WEBGL_debug_renderer_info")?.UNMASKED_RENDERER_WEBGL ?? drawTarget.getContext().RENDERER)) : null,
    }),
  });
}

/** The turntable's real humanoid (#362) faces the preview camera at zero turn. */
const PREVIEW_FACING = Math.atan2(4.5, 7.1) + Math.PI;
const PREVIEW_HEIGHT = 2.7;
const previewStart = performance.now();

let backendDecided = false;
let previewStatus: { model: "loading" | "ready" | "failed"; outfit: boolean } = { model: "loading", outfit: false };
function renderSelection() {
  // The load graph's phase and plan follow the selection (#1810): the selected look's entries and its spawn area.
  // Not between Enter World and the first world frame: selection still draws while the world prepares.
  if (loading.entry === null || loading.playableMs !== null) { loadGraph.phase(entry.screen().creating ? "creator" : "picker"); }
  if (worldView && localEntry) { loadGraph.select(worldView.selectionLookEntries(entry.preview.look(true)), entry.startArea()); }
  if (!backendDecided || (!selectionGpu() && !worldView)) return;
  const gpu = selectionGpu();
  if (gpu) {
    if (!entry.preview.ready) return;
    gpu.canvas.hidden = false;
    canvas.classList.add("world--over-gpu");
    const look = entry.preview.look(true);
    const rect = previewSurface.getBoundingClientRect();
    const height = Math.max(1, canvas.clientHeight);
    const fill = Math.max(1, Math.min(rect.height * 0.9, rect.width * 1.9));
    const closeUp = entry.preview.closeUp();
    const mix = (whole: number, face: number) => whole + (face - whole) * closeUp;
    const distance = mix(2.03, 0.51) * height / (2 * Math.tan(Math.PI * 24 / 180) * fill);
    const x = (rect.left + rect.width / 2 - canvas.clientWidth / 2) / height * 2 * distance * Math.tan(Math.PI * 24 / 180);
    const y = mix(0.91, 1.57) + (rect.top + rect.height / 2 - height / 2) / height * 2 * distance * Math.tan(Math.PI * 24 / 180);
    const key = JSON.stringify([look, x, y, distance, entry.preview.turntable.yaw]);
    gpu.preview(key, () => {
      const { choice, appearance } = entry.preview.gpuFigure();
      const angle = Math.atan2(4.5, 7.1);
      const tx = x * Math.cos(angle);
      const tz = -x * Math.sin(angle);
      return [choice.classId, choice.sex, appearance ?? new Uint8Array(), look.headwear ?? undefined,
        angle + entry.preview.turntable.yaw, 48, tx - distance * Math.sin(angle), y + mix(0.15, 0) * distance, tz - distance * Math.cos(angle), tx, y, tz];
    });
    const ready = gpu.previewReady();
    previewStatus = { model: ready ? "ready" : gpu.bundleProgress.unavailable ? "failed" : "loading", outfit: ready };
    entry.preview.syncControls(look);
    showLookPending(!ready);
    revealStage(look);
    return;
  }
  // A framing change eases over a few frames (#1528): lay the camera out again while it moves.
  if (entry.preview.closeUp() !== laidOutCloseUp) layoutPreview();
  const camera = {
    viewMatrix: [...previewCamera.matrixWorldInverse.elements] as Matrix4Values,
    projectionMatrix: presentation.webGpuProjection(previewCamera),
  };
  const look = entry.preview.look(true);
  // The selection stage stands in the mid-afternoon sun, without fog or lamps, before the preview prepares its first
  // frame's programs for that light (#855).
  lighting.apply({ hour: 15, sky: false, interior: 0, fog: false, viewer: null, pointLights: null });
  const drawable = worldView.selectionPreview(look, [-1.2, 0.1, 0], PREVIEW_FACING + entry.preview.turntable.yaw, PREVIEW_HEIGHT,
    (performance.now() - previewStart) / 1000, camera, selectionStageNodes);
  entry.preview.syncControls(look);
  if (drawable) {
    // Hidden, the prebuilt entry view's nodes and batches stay with the renderer instead of being evicted (#855).
    const kept = worldView.selectionKept();
    if (kept !== keptView) {
      keptView = kept;
      selectionNodes = kept ? [...selectionStageNodes, ...kept.nodes] : selectionStageNodes;
    }
    renderer.render({ camera, nodes: selectionNodes, ...(kept ? { instanceBatches: kept.instanceBatches } : {}) });
  }
  showLookPending(worldView.selectionLookLoading());
  revealStage(look);
  // The prebuild also waits on the lighting and the turntable's own prepare, which no page event announces (#855).
  if (performance.now() - prebuildAskedAt > 500) {
    prebuildAskedAt = performance.now();
    prebuildEntry();
  }
}

/** When the selection frame last asked the prebuild to go on. */
let prebuildAskedAt = 0;
/** The prebuilt view the selection frame keeps (`selectionKept`), and the stage's nodes with its nodes. */
let keptView: ReturnType<WorldView["selectionKept"]> = null;
let selectionNodes: RendererSceneNode[] = selectionStageNodes;

/** When the real character first became drawable, while its class outfit may still be loading. */
let stageModelReadyAt: number | null = null;
/** An outfit that has not arrived by then pops in after the reveal rather than holding the veil. */
const OUTFIT_GRACE_MS = 1500;

/** Since when the shown figure's new part has been loading, if it is. */
let lookPendingSince: number | null = null;
/**
 * Says so while a new part of the shown look still loads after the figure first showed (#1528), without hiding the
 * figure; a part that arrives within a few frames shows no notice.
 */
function showLookPending(loading: boolean): void {
  const now = performance.now();
  lookPendingSince = loading && stageLoader.state === "revealed" ? lookPendingSince ?? now : null;
  const shown = lookPendingSince !== null && now - lookPendingSince > 200;
  if (previewPending.hidden === shown) previewPending.hidden = !shown;
}

/**
 * The stage stays veiled by a loading animation until the real character can stand on it in its
 * class outfit, so the first thing the player sees is their character, never a stand-in. If the
 * model cannot load, the stage reports the missing bundle and entry stays disabled.
 */
function revealStage(look: ViewerLook): void {
  if (stageLoader.state !== "loading") { return; }
  const status = selectionGpu() ? previewStatus : worldView.selectionPreviewStatus(look);
  if (status.model === "failed") {
    failureNote = "The character model did not load.";
    stageLoader.fail(import.meta.env.DEV
      ? "The character model could not load. Check the character bundle files (scripts/fetch-kits.sh)."
      : "The character model could not load. Check your internet connection, then reload the page.", false);
    settleFigure();
    return;
  }
  if (status.model !== "ready") { return; }
  const now = performance.now();
  stageModelReadyAt ??= now;
  if (!status.outfit && now - stageModelReadyAt < OUTFIT_GRACE_MS) { return; }
  markStartup("character-shown");
  // The load graph (#1810): the selected look stands on the stage; on WebGPU its figure too.
  loadGraph.report("part:viewer", "warmed");
  if (selectionGpu()) { loadGraph.report("part:Ranger", "warmed"); }
  stageLoader.reveal();
  settleFigure();
}

const trainingPanel = new TrainingPanel(document.body, (control) => {
  session.active?.world.source.sendCommand({ kind: "training", control });
}, (shown) => worldView.showTrainingGeometry(shown));
// The dev feel panel (#1763): F6 in a dev build, or with `?feel`, while the page hosts the world itself.
const feelPanel = import.meta.env.DEV || new URLSearchParams(location.search).has("feel")
  ? new FeelPanelView(document.body, () => new wasm.FeelPanel(), import.meta.env.DEV)
  : null;
/** The fight weapons in index order (#1904), read from the rules once. */
let fightWeaponList: readonly FightWeapon[] | null = null;
const fightWeapons = () => (fightWeaponList ??= wasm.fightWeapons().weapons);
/** What a sandbox fighter can be armed with (#1908): the items with a fight weapon, the shields and the shortcut kits, read once. */
let fightItemList: SandboxFightItems | null = null;
const fightItems = () => (fightItemList ??= JSON.parse(wasm.sandboxFightItems()) as SandboxFightItems);
let botSkillList: readonly string[] | null = null;
// The combat sandbox's spawn panel (#1783): shown while the viewer stands in a page-hosted sandbox.
const sandboxPanel = new SandboxPanel(document.body, () => JSON.parse(wasm.sandboxTemplates()) as SandboxTemplate[], (control) => {
  session.active?.world.source.sendCommand({ kind: "training", control });
}, () => sandboxTimeline.close(), {
  items: fightItems,
  // The skills a sandbox bot fights with (#1906), read from the brain once.
  skills: () => (botSkillList ??= JSON.parse(wasm.sandboxBotSkills()) as string[]),
});
// The HUD pieces under the top bar clear it when its toolbar wraps (#1849).
publishTopbarEdge(document);
// Every sandbox fight is recorded and plays back here (#1784): its timeline, speed, steps and free camera.
/** Whether the sandbox analysis overlay drew last frame, so it is hidden once when it ends (#1785). */
let analysisShown = false;
// Without storage (a denied or private browser) fights are not saved (#1852).
const sandboxStorage = browserStorage();
const sandboxTimeline = new SandboxTimeline(document.body, {
  createReplay: (json) => new wasm.SandboxReplay(json),
  setReviewCamera: (camera) => worldView?.setReviewCamera(camera),
  restartUnits: () => worldView?.restartUnits(),
  ...(sandboxStorage ? { storage: sandboxStorage } : {}),
});
function frame(now: number) {
  // Re-arm first: one failed frame must never stop the render loop.
  requestAnimationFrame(frame);
  // The load graph (#1810): programs three compiled since the last frame, and the overlay while shown.
  loadGraph.programs(drawTarget?.info.programs as readonly ProgramInfo[] | undefined, drawTarget?.getContext() as WebGL2RenderingContext | undefined ?? null);
  loadOverlay.update(now);
  const active = session.active;
  if (!active) { trainingPanel.update(null); sandboxPanel.update(null, null, 0, null); sandboxTimeline.update(null, null, 0); }
  // Drawing anything while the world prepares would evict what it compiled and uploaded.
  if (session.state.phase === "preparing" || session.state.phase === "resetting") { return; }
  const deltaSeconds = frameDeltaSeconds(now, lastTime);
  lastTime = now;
  syncBindingProfile();
  if (active) {
    const activeWorld = active.world;
    // Settings pauses the browser-local zone; an online zone keeps running with input blocked.
    const paused = (settingsOpen || gameMenu.open) && active.kind !== "online" && active.kind !== "arena";
    profileBegin(now);
    try {
      followLocalZone(active);
      const programsBefore = loading.playableMs === null ? programCount() : null;
      // Auto render scale times the frame on the GPU, unless the profiler's own pass timers do (they cannot nest).
      const timing = renderScale === "auto" && !profiling();
      if (timing) gpuFrameTimer()?.begin();
      worldView.showCombatGeometry(sandboxTimeline.combatGeometry);
      worldView.frame(activeWorld, input.sample(), entry.preview.look(), paused ? 0 : deltaSeconds, now);
      trainingPanel.update(activeWorld.source.latestProjection());
      if (gameMenu.open) { showResetCooldown(); }
      const projection = activeWorld.source.latestProjection();
      // The fresh rules' controls and bar (#1897), while the live fight plays by them: never during a playback.
      freshFight ??= new FreshFight({
        canvas, camera, dock: requireElement<HTMLElement>(".action-bar-wrap"),
        send: (command) => worldView.queueIntent(() => command),
        blocked: () => settingsOpen || gameMenu.open || hudArrangement.editing || worldView.panelOpen || worldView.interaction.wheelOpen,
        weapons: fightWeapons,
        placementPreview: (yaw, pitch) => {
          const source: WorldSource | undefined = session.active?.world.source;
          return source?.placementPreview?.(yaw, pitch);
        },
        // The number keys equip a shortcut kit's items through the sandbox panel, which sets the fight (#1908).
        kits: () => fightItems().kits.length,
        arm: (kit) => sandboxPanel.arm(kit),
      });
      freshFight.update(activeWorld.source.sandbox?.() ?? null, sandboxTimeline.playback ? null : projection);
      worldView.setPlacing(freshFight.placing);
      worldView.setAim(freshFight.aim);
      sandboxPanel.update(projection, activeWorld.source.sandbox?.() ?? null, wasm.sandboxZoneId(), activeWorld.catalog);
      sandboxTimeline.update(projection, activeWorld.source, wasm.sandboxZoneId());
      // The hitbox debug overlay (#1311) and the sandbox's stick figures (#1783): the local zone's own hit geometry.
      worldView.setHitMarks(sandboxPanel.hitMarks);
      const sticks = sandboxPanel.stickFigures;
      const view = hitboxesOn || sticks ? activeWorld.source.hitboxDebug?.() ?? null : null;
      // An inspected marker's geometry and a compared recording's ghosts draw with or without `?hitboxes` (#1785).
      const analysis = sandboxTimeline.overlay();
      if (hitboxesOn || analysis) {
        const units = projection?.units;
        const shown = hitboxesOn && view && analysis
          ? { bodies: [...view.bodies, ...analysis.bodies], strikes: [...view.strikes, ...analysis.strikes], bites: [...view.bites, ...analysis.bites] }
          : analysis ?? view;
        worldView?.showHitboxes(shown, units?.count ? [units.x(0) / 100, units.y(0) / 100, units.z(0) / 100] : [0, 0, 0], now);
        analysisShown = analysis !== null;
      } else if (analysisShown) {
        worldView?.showHitboxes(null, [0, 0, 0], now);
        analysisShown = false;
      }
      worldView?.showStickFigures(sticks ? view : null, projection?.viewerId ?? 0);
      if (timing) {
        gpuFrameTimer()?.end();
        sampleAutoScale(deltaSeconds * 1000);
      }
      input.update(worldView);
      showLinkState(activeWorld.source.linkState());
      showArenaMatch(active);
      showScenarioStatus(active);
      updateActionLab(active);
      if (loading.entry !== null && loading.playableMs === null) {
        // The clock after the frame, not its rAF timestamp: that is taken before a main thread busy with entry (#1331).
        loading.playableMs = Math.round(performance.now() - loading.entry);
        loading.firstFramePrograms = programsBefore === null ? null : programCount() - programsBefore;
        markStartup("first-frame");
        loadGraph.firstWorldFrame();
        // The world's own units hold the programs the picker warmed by now; the warm figures go a while later, so units
        // arriving soon after entry find their programs too (#1812).
        setTimeout(() => worldView?.releaseWarmUnits(), 15_000);
        console.info(`Greyhaven playable ${loading.playableMs} ms after Enter World; ${loading.bytesBeforeEntry} bytes fetched before entry.`);
      }
    } catch (error) {
      // Fail closed and visibly: leave the world and say why on the selection screen.
      console.error(error);
      returnToCharacters(`Left the world after an error: ${errorMessage(error)}`);
    } finally {
      profileEnd();
    }
    return;
  }
  entry.samplePadUse();
  renderSelection();
}

/**
 * Progressive loading (#240): what the page fetched before Enter World and how long entry took
 * until the first world frame. Greyhaven's code, scenery and art load during character selection.
 */
const loading: { entry: number | null; bytesBeforeEntry: number; playableMs: number | null; firstFramePrograms: number | null; entryPrograms: number | null } = {
  entry: null, bytesBeforeEntry: 0, playableMs: null, firstFramePrograms: null, entryPrograms: null,
};

/**
 * Programs three has created so far. The first world frame should create none (#855): `prepare` created them through
 * `Lighting.prepare` while selection still showed; `loadingReport().firstFramePrograms` reports how many it did create.
 */
function programCount(): number {
  return drawTarget?.info.programs?.length ?? 0;
}

/** Bytes the page has fetched so far, from resource timing (decoded size where transfer is hidden). */
function fetchedBytes(): number {
  return performance.getEntriesByType("resource").reduce((sum, entry) => {
    const resource = entry as PerformanceResourceTiming;
    return sum + (resource.transferSize || resource.encodedBodySize || 0);
  }, 0);
}

/**
 * Whether all of the starting area's art has settled (loaded or failed to its fallback); fetching
 * it starts here, so it streams while the player is still choosing (#240).
 */
function artProgress(area: number | null) {
  return selectionGpu()?.bundleProgress ?? worldView?.artProgress(area) ?? { loaded: 0, total: 0 };
}
function artReady(): boolean {
  const area = entry.startArea();
  if (worldView && !selectionGpu()) { worldView.prefetchSelection(area, entry.prefetchAreas(area)); }
  const { loaded, total } = artProgress(area);
  return total > 0 && loaded >= total;
}

/**
 * Whether the starting area's entry-blocking art has settled: only the inn, where it stands.
 * The joined viewer waits for their own model during world preparation.
 */
function entryArtReady(): boolean {
  const area = entry.startArea();
  if (worldView && !selectionGpu()) { worldView.prefetchSelection(area, entry.prefetchAreas(area)); }
  const gpu = selectionGpu();
  return gpu ? gpu.bundleProgress.loaded === gpu.bundleProgress.total : worldView?.entryArtReady(area) ?? false;
}

/**
 * Whether `target`'s entry tier is ready (#1811): Greyhaven's (`entryArtReady`) for a world in the Vale; nothing for a
 * Battle Royale match or practice, which enters its own arena and needs none of the Vale's art (#1852).
 */
function entryTierReady(target: SessionTarget | null): boolean {
  if (target?.kind === "arena" || target?.kind === "practice") { return true; }
  return entryArtReady();
}

/**
 * Resolves after the browser painted a frame, so a status set just before it shows before long synchronous work; at
 * most 100 ms later in a hidden tab, which paints no frames.
 */
function nextPaint(): Promise<void> {
  return new Promise((resolve) => {
    requestAnimationFrame(() => setTimeout(resolve, 0));
    setTimeout(resolve, 100);
  });
}

/** Joins the selected route. Admission failures leave selection visible and can be retried. */
async function enterWorld(): Promise<void> {
  const other = otherStartZone();
  if (other && !entry.screen().creating && session.state.phase === "selection") {
    location.assign(pageAddress(location.href, other, entry.roster.selected()));
    return;
  }
  const target = chosenTarget();
  if (!target || entry.screen().creating || session.state.phase !== "selection" || !figureReady() || !entryTierReady(target)) { return; }
  if (worldHeld) { return; }
  await session.enter(target, entry.joinCharacter(target.kind));
}

function startEntry(): void {
  // The disabled Enter button and other selection controls can own Escape while focused.
  canvas.focus({ preventScroll: true });
  markStartup("entry-click");
  loadGraph.phase("entering");
  loading.entry = performance.now();
  loading.bytesBeforeEntry = fetchedBytes();
  loading.playableMs = null;
  loading.firstFramePrograms = null;
  loading.entryPrograms = null;
}

async function initializeEntryView(target: SessionTarget, signal: AbortSignal): Promise<void> {
  if (!worldView) { await ensureWorldView(); }
  signal.throwIfAborted();
  startWorldSound();
  if (target.kind === "local") {
    // The local world plays the page's start zone, even after an online session went elsewhere (#145).
    presentWorldZone(target.world, target.world.zone);
  }
  worldView.load(target.world);
}

async function prepareWorld(target: SessionTarget, signal: AbortSignal): Promise<void> {
  markStartup("joined");
  // The world-build worker answers no more entry projections (#1919). It ends, and its heap goes, once it has derived
  // what this entry waits for below (#1964).
  stopWorldBuildWorker();
  showLinkState("connected");
  entry.preview.turntable.cancel();
  input.retire("enteredWorld");
  const { world } = target;
  // The quests this character pinned to the tracker in this world (#1648).
  worldView.selectTrackedQuests("server" in target ? `${target.kind}/${target.server.label}` : target.kind, entry.roster.selected());
  worldView.enter(input.sample(), world.source.latestProjection());
  // Leave the selection screen visible while compiling and uploading the first world frame (#547, #1331).
  await nextPaint();
  await whenSceneDerived();
  signal.throwIfAborted();
  await worldView.buildStaticBeforeGround(world);
  signal.throwIfAborted();
  // WebGPU skips the three.js ground and grass, but the worker still seeds both for fallback (#1450).
  if (!worldView.gpuDrawn) {
    await whenFarDerived();
    signal.throwIfAborted();
    await worldView.buildStaticBeforeGrass(world);
    signal.throwIfAborted();
    await whenGrassDerived();
    signal.throwIfAborted();
  }
  const programsBefore = programCount();
  await worldView.prepare(world, input.sample(), entry.preview.look(), performance.now(), signal);
  signal.throwIfAborted();
  // What the selection prebuild left for the joined projection: ideally the units' programs (#855).
  loading.entryPrograms = programCount() - programsBefore;
  markStartup("world-prepared");
}

function showWorld(target: SessionTarget): void {
  switch (target.kind) {
    case "scenario":
      worldMode.textContent = `Review scenario ${target.choice.name} · seed ${target.choice.seed} · content rev ${target.world.scenery.scenery.contentRevision} · nothing is saved`;
      break;
    case "practice":
      worldMode.textContent = "Battle Royale practice · this browser · nothing is saved";
      break;
    case "arena":
      worldMode.textContent = `Battle Royale · ${target.server.label}`;
      break;
    case "online":
      worldMode.textContent = `Greyhaven Vale · online · ${target.server.label}`;
      break;
    case "local": {
      const notice = target.world.source.worldNotice;
      worldMode.textContent = `${pageZone?.title} · local zone host${notice ? ` · ${notice}` : ""}`;
      break;
    }
  }
  characterSelect.hidden = true;
  for (const element of worldUi) { element.hidden = false; }
  hudArrangement.enable();
  const practice = target.kind === "practice";
  const review = target.kind === "scenario";
  scenarioReset.hidden = !review && !practice;
  scenarioReset.textContent = practice ? "Reset practice (F9)" : "Reset scenario (F9)";
  returnButton.textContent = practice ? "Change build" : "Characters";
  input.setMenu({
    reset: review ? "Reset scenario" : practice ? "Reset practice" : null,
    leave: practice ? "Change build" : "Characters",
    inventory: target.kind !== "arena" && !practice,
  });
  const labOpen = review && actionLab !== null;
  actionLabRoot.hidden = !labOpen;
  document.body.classList.toggle("action-lab-open", labOpen);
  document.title = pageTitle("world", target.kind === "local" || target.kind === "online" ? "world" : target.kind);
  // A review scenario is a tool's view of the world, not a player's first steps.
  if (!review) { controlsHelp.showCard(controlsPlace(target), target.world.source.latestProjection()?.viewer.fight != null); }
  lastTime = performance.now();
  canvas.focus();
}

/** Which list of controls applies in `target`. */
function controlsPlace(target: SessionTarget): ControlsPlace {
  return target.kind === "arena" || target.kind === "practice" ? target.kind : "world";
}

function resetScenario(): void {
  void session.restart();
}

function resumeView(target: SessionTarget): void {
  worldView.enter(input.sample(), target.world.source.latestProjection());
  lastTime = performance.now();
  canvas.focus();
}

/** Syncs the Action Lab dock to the tick the arena shows. */
function updateActionLab(target: SessionTarget): void {
  if (!actionLab || target.kind !== "scenario") { return; }
  const { source } = target;
  const shown = source.shownFrame();
  const viewer = (shown?.snapshot ?? source.latestProjection())?.viewer;
  if (!viewer) { return; }
  labExperimentPanel?.update();
  actionLab.update(source.frames, shown, source.paused, {
    level: viewer.level, health: viewer.health, maxHealth: viewer.maxHealth,
    resource: viewer.resource ? `${viewer.resource.value} / ${viewer.resource.max} ${viewer.resource.kind}` : null,
    clip: worldView.viewerClip,
    animation: worldView.viewerAnimation,
  });
}

/** Builds the lab dock once its world loaded. */
function mountActionLab(loaded: LocalWorld, choice: ScenarioChoice, source: ScenarioSource): void {
  const setup = choice.lab;
  if (!setup) { return; }
  actionLab = new ActionLabPanel(actionLabRoot, labExperiments.kit(setup, null), actionLabOptions(), loaded.catalog, setup, {
    togglePause: () => source.setPaused(!source.paused),
    step: () => source.step(),
    scrub: (tick) => source.scrubTo(tick === null ? null : BigInt(tick)),
    apply: (next) => { window.location.search = labQuery(next, choice.seed); },
    blend: (blend) => worldView.setAnimationBlend(blend),
  });
  // Experiments (#382): recorded scenarios replayed and compared under experimental rules.
  labExperimentPanel = new ExperimentPanel(labExperiments, new LabLibrary(browserStorage()), setup, choice.seed, {
    recording: () => source.recording(),
    recordingStatus: () => source.recordingStatus(),
    replaying: () => source.replaying,
    playLive: async (next, config) => {
      source.setZoneFactory(labExperiments.zoneFactory(next, choice.seed, config));
      actionLab?.setKit(labExperiments.kit(next, config));
      await session.restart();
    },
    replay: async (scenario, config, pauseAt) => {
      source.setZoneFactory(labExperiments.zoneFactory(scenario.setup, BigInt(scenario.seed), config));
      actionLab?.setKit(labExperiments.kit(scenario.setup, config));
      await session.restart(() => source.replay(scenario.commands, pauseAt));
    },
    takeOver: () => source.stopReplay(),
  });
  actionLab.addSection("Experiments", labExperimentPanel.root);
  new ResizeObserver(() => {
    document.body.style.setProperty("--lab-width", `${actionLabRoot.offsetWidth}px`);
  }).observe(actionLabRoot);
}

/** A dead scenario character is offered the reset instead of the long run back. */
function showScenarioStatus(target: SessionTarget): void {
  if ((target.kind === "scenario" || target.kind === "practice") && target.source.latestProjection()?.viewer.dead) {
    requireElement<HTMLElement>("#unit-status").textContent = `You died. Press F9 or ${scenarioReset.textContent?.replace(" (F9)", "")} to fight again.`;
  }
}

function returnToCharacters(failure: string | null = null): void {
  session.leave(failure);
  if (scenario && !failure) { window.location.search = ""; }
}

function showSelection(): void {
  if (gameMenu.open) { gameMenu.close(); }
  entry.preview.turntable.cancel();
  arenaStatus.hidden = true;
  actionLabRoot.hidden = true;
  document.body.classList.remove("action-lab-open");
  showLinkState("connected");
  input.retire("leftWorld");
  input.resetTouch();
  characterSelect.hidden = false;
  document.title = pageTitle(arenaEntry.selected ? "battle-royale" : "world", null);
  controlsHelp.hideCard();
  hudArrangement.cancelEdit();
  for (const element of worldUi) { element.hidden = true; }
  entry.afterLeave();
  lastTime = performance.now();
}

entry.start();
showActivity();

enterWorldButton.addEventListener("click", () => void enterWorld());
/**
 * The game menu (#636, Atlas 5.2.i636-3): Escape opens it when no panel is open, and so does the
 * browser taking Pointer Lock away. It ends any held gesture without firing and holds Resume,
 * Settings and the return to characters.
 */
function openGameMenu(): void {
  const active = session.active;
  if (!active || gameMenu.open || settingsOpen) {
    return;
  }
  input.retire("gameMenuOpened");
  worldView?.interaction.cancelPointer();
  labelGameMenu(active.kind === "arena" || active.kind === "practice" ? "battle-royale" : "world", {
    resume: requireElement<HTMLButtonElement>("#game-menu-resume"),
    settings: requireElement<HTMLButtonElement>("#game-menu-settings"),
    "edit-hud": requireElement<HTMLButtonElement>("#game-menu-edit-hud"),
    "reset-character": resetCharacterButton,
    leave: returnButton,
  });
  controlsHelp.drawMenu(controlsPlace(active), worldView.freshFight);
  showResetCooldown();
  showGameMenuEntries();
  gameMenu.showModal();
  requireElement<HTMLButtonElement>("#game-menu-resume").focus();
}

/** Reset Character's cooldown (#1588) on its menu entry, kept current while the menu is open. */
function showResetCooldown(): void {
  if (resetCharacterButton.hidden) { return; }
  const label = resetCharacterLabel(worldView.resetCooldown);
  if (resetCharacterButton.textContent !== label) { resetCharacterButton.textContent = label; }
}

/** The game menu's entries; Reset Character's confirmation (#1525) or the controls take their place. */
function showGameMenuEntries(): void {
  gameMenuEntries.hidden = false;
  resetConfirmation.hidden = true;
  controlsList.hidden = true;
  gameMenu.setAttribute("aria-labelledby", "game-menu-title");
}

function showControlsHelp(): void {
  controlsHelp.hideCard();
  gameMenuEntries.hidden = true;
  controlsList.hidden = false;
  gameMenu.setAttribute("aria-labelledby", "controls-help-title");
  requireElement<HTMLButtonElement>("#controls-help-back").focus();
}

/**
 * Reset Character (#1525, Atlas 5.2.12.i1525): the menu explains what the reset does and asks before
 * it sends the one command. It works however locked movement and actions are, since it is the
 * zone that returns the character to its release spot through the ordinary respawn, or refuses
 * it in combat with the usual feedback.
 */
function confirmResetCharacter(): void {
  const prompt = resetCharacterConfirmation();
  requireElement<HTMLElement>("#reset-character-title").textContent = prompt.title;
  requireElement<HTMLElement>("#reset-character-body").textContent = prompt.body;
  requireElement<HTMLButtonElement>("#reset-character-cancel").textContent = prompt.cancel;
  requireElement<HTMLButtonElement>("#reset-character-confirm").textContent = prompt.confirm;
  gameMenuEntries.hidden = true;
  resetConfirmation.hidden = false;
  gameMenu.setAttribute("aria-labelledby", "reset-character-title");
  requireElement<HTMLButtonElement>("#reset-character-cancel").focus();
}

gameMenu.addEventListener("close", () => {
  showGameMenuEntries();
  input.retire("gameMenuClosed");
  lastTime = performance.now();
});
requireElement<HTMLButtonElement>("#game-menu-toggle").addEventListener("click", openGameMenu);
requireElement<HTMLButtonElement>("#game-menu-resume").addEventListener("click", () => {
  gameMenu.close();
  canvas.focus({ preventScroll: true });
  // The browser may refuse a lock right after its Escape; the next world click retries.
  worldView.interaction.recapture();
});
controlsButton.addEventListener("click", showControlsHelp);
requireElement<HTMLButtonElement>("#controls-help-back").addEventListener("click", () => {
  showGameMenuEntries();
  controlsButton.focus();
});
resetCharacterButton.addEventListener("click", confirmResetCharacter);
requireElement<HTMLButtonElement>("#reset-character-cancel").addEventListener("click", () => {
  showGameMenuEntries();
  resetCharacterButton.focus();
});
requireElement<HTMLButtonElement>("#reset-character-confirm").addEventListener("click", () => {
  worldView.queueIntent(() => ({ kind: "reset-character" }));
  gameMenu.close();
  canvas.focus({ preventScroll: true });
  worldView.interaction.recapture();
});
// Edit HUD (#1650): its Reset HUD to defaults stays reachable here however many panels are hidden.
requireElement<HTMLButtonElement>("#game-menu-edit-hud").addEventListener("click", () => {
  gameMenu.close();
  hudArrangement.beginEdit();
});
requireElement<HTMLButtonElement>("#game-menu-settings").addEventListener("click", () => {
  gameMenu.close();
  requireElement<HTMLButtonElement>("#world-settings").click();
});
returnButton.addEventListener("click", () => {
  gameMenu.close();
  returnToCharacters();
});
scenarioReset.addEventListener("click", resetScenario);
window.addEventListener("keydown", (event) => {
  const active = session.active;
  if ((active?.kind === "scenario" || active?.kind === "practice") && event.key === "F9" && !event.repeat) {
    event.preventDefault();
    resetScenario();
  }
  const labSource = actionLab && active?.kind === "scenario" ? active.source : null;
  if (labSource && (event.key === "F7" || event.key === "F8") && !event.repeat) {
    event.preventDefault();
    if (event.key === "F7") { labSource.setPaused(!labSource.paused); } else { labSource.step(); }
  }
  // The feel panel (#1763) tunes only a world this page hosts: a remote zone keeps its own feel.
  if (feelPanel && event.key === "F6" && !event.repeat) {
    event.preventDefault();
    if (feelPanel.open || active?.kind === "local" || active?.kind === "scenario") { feelPanel.toggle(); }
  }
  // Dev builds: F4 draws every unit's authoritative body over its model (#39).
  if (import.meta.env.DEV && worldView && event.key === "F4" && !event.repeat) {
    event.preventDefault();
    worldView.setBodyOverlay(!worldView.bodyOverlay);
  }
});
// Free look uses Pointer Lock after clicking the world; focus releases it for the UI.
canvas.addEventListener("pointerdown", (event) => {
  if (session.active === null) {
    return;
  }
  canvas.focus();
  worldView.interaction.pointerDown(event);
});
canvas.addEventListener("pointermove", (event) => worldView?.interaction.pointerMove(event));
for (const name of ["pointerup", "pointercancel", "lostpointercapture"] as const) {
  canvas.addEventListener(name, (event) => worldView?.interaction.pointerEnd(event));
}
document.addEventListener("pointerlockchange", () => worldView?.interaction.pointerLockChanged());
canvas.addEventListener("contextmenu", (event) => {
  if (session.active !== null) {
    event.preventDefault();
  }
});
canvas.addEventListener("wheel", (event) => {
  if (session.active === null) {
    return;
  }
  event.preventDefault();
  worldView.interaction.wheel(event);
}, { passive: false });

// A mouse click leaves focus on a HUD or panel button (or a panel moves it to its close button),
// which would then own Space, Tab and Enter: Space re-pressed the button instead of jumping.
// After a mouse click in the world, focus on a button returns to the world; text fields (chat,
// quantities) keep it, and keyboard activation (detail 0) keeps normal keyboard navigation.
document.addEventListener("click", (event) => {
  if (session.active === null || event.detail === 0 || settingsPanel.open) {
    return;
  }
  const active = document.activeElement;
  if (active instanceof Element && active.closest("button, summary, a") && !active.closest("dialog")) {
    canvas.focus({ preventScroll: true });
  }
});
window.addEventListener("blur", () => {
  worldView?.interaction.cancelPointer();
  input.resetTouch();
});
document.addEventListener("visibilitychange", () => {
  if (document.hidden) {
    worldView?.interaction.cancelPointer();
    input.resetTouch();
  }
});
window.addEventListener("resize", resize);
resize();
requestAnimationFrame(frame);
if (online.kind === "online") {
  onlineToggle.hidden = false;
  playOnlineInput.checked = online.preferred;
  onlineServerLabel.textContent = online.server.label;
}
playOnlineInput.addEventListener("change", () => {
  session.clearFailure();
  entry.syncPhysiqueAvailability();
  entry.refresh();
  updateEntryButton();
});
window.addEventListener("pagehide", () => {
  // Commit the local character before the page goes; its lease stays until a newer tab supersedes it.
  const target = session.joined;
  if (target?.kind === "local") {
    try {
      target.world.source.persist();
    } catch (error) {
      console.error(error);
    }
  }
});
/**
 * At most this long after the page starts, the world builds even if the figure has not shown (#1331), so a figure that
 * never settles cannot keep the world from loading.
 */
const FIGURE_FIRST_LIMIT_MS = 20_000;

async function loadPageWorld(): Promise<LocalWorld> {
  // Without browser storage the characters still follow the record and lease rules, for this visit only.
  const characters = new LocalCharacters(browserStorage() ?? new VisitStorage(), navigator.locks);
  // The selected figure loads and shows first (#1331, owner decision): the page builds the world, and every world
  // and area download starts, only once the stage has revealed it. A review scenario skips selection and does not wait.
  const figureFirst = scenario
    ? Promise.resolve()
    : Promise.race([figureShown, new Promise((resolve) => { window.setTimeout(resolve, FIGURE_FIRST_LIMIT_MS); })]);
  const picker = selectionGpu()?.pickerBindings;
  if (picker) { usePickerBindings(picker); }
  const zones = startZones();
  // Review scenarios are situations of Greyhaven.
  pageZone = chosenStartZone(zones, scenario ? "" : location.search);
  entry.bindPicker(characters, zones, pageZone);
  worldView?.prefetchPlayer(importedRestClip, entry.preview.prefetchLook());
  backendDecided = true;
  // The WebGPU module can render and edit the stored look while the world module is still unloaded.
  if (picker) { await figureFirst; }
  return loadLocalWorld(pageZone, online.kind === "online", characters, figureFirst, async (nature, content) => { await selectionGpu()?.seedWorldData(nature, content); });
}
// Which backend draws the world (#1382): decided before the first world loads, so its art is fetched for that backend.
// A review scenario or the Action Lab scrubs and inspects with the three.js client's tools, so it stays on WebGL 2.
graphics = new GraphicsSession({
  canvas,
  base: import.meta.env.BASE_URL,
  view: () => worldView,
  ensureView: async () => {
    const view = await ensureWorldView();
    enableWebGl();
    applySuggestedQuality();
    view.setGpuWorld(null);
    if (entry.preview.ready) view.prefetchPlayer(importedRestClip, entry.preview.prefetchLook());
    return view;
  },
  webgl2Only: scenario !== null,
  current: () => ({ world: displayWorld(), entered: session.joined !== null }),
  expectedEntry: () => chosenTarget()?.kind === "local" ? entry.expectedEntry() : null,
  input: input.sample,
  changed: updateEntryButton,
}, window.location.search);
void graphics.started.then(async () => {
  loadGraph.setClient(selectionGpu() ? "webgpu" : "webgl2");
  if (!selectionGpu()) {
    // The page's code downloads while the GPU process starts and makes the context (`startGpu`, #1919).
    await Promise.all([ensureWorldView(), startGpu(canvas)]);
    await nextTask();
    enableWebGl();
    await nextTask();
  }
  else if (appliedPreferences) applyPreferences(appliedPreferences);
  applySuggestedQuality();
  return loadPageWorld();
}).then((loaded) => {
  worldView?.load(loaded);

  // Combat sounds (#447) load beside the world; until then, and without them, play is silent.
  if (worldView) startWorldSound();
  markStartup("view-loaded");
  // The scenery is built: the load graph plans its areas from now on (#1810).
  loadGraph.attachZone();
  localEntry = { kind: "local", world: loaded };
  // The prebuild starts once the worker's static scene reached the page (#855), builds the ground once its far levels
  // did, and finishes once its grass did.
  void whenSceneDerived().then(() => {
    sceneDerived = true;
    markStartup("static-derived");
    prebuildEntry();
  });
  void whenFarDerived().then(() => {
    farDerived = true;
    prebuildEntry();
  });
  void whenGrassDerived().then(() => {
    grassDerived = true;
    prebuildEntry();
  });
  entry.refresh();
  entry.renderRoster();
  markStartup("picker-ready");
  onlineEntry = online.kind === "online" ? createOnlineEntry(loaded, online.server) : null;
  arenaEntry.ready(loaded.catalog);
  modeTabs.ready();
  refreshArenaWorld();
  if (scenario) {
    try {
      scenarioEntry = { kind: "scenario", choice: scenario, ...createScenarioWorld(loaded, scenario) };
      mountActionLab(loaded, scenario, scenarioEntry.source);
    } catch (error) {
      worldLoadError = `Review scenario ${scenario.name}: ${errorMessage(error)}`;
    }
    updateEntryButton();
  }
}, (error: unknown) => {
  console.error("The game could not load.", error);
  worldLoadError = errorMessage(error);
  // A renderer that could not start has already said so.
  if (stageLoader.state !== "failed") { stageLoader.fail(loadFailureText(error), true); }
  updateEntryButton();
});
