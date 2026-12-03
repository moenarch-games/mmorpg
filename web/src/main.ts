import { TrainingPanel } from "./world/training-panel";
import stagePieces from "../../content/ui/character-stage.json";
import { hasAccountCharacter, selectAccountCharacter } from "./world/account-character";
import { onlineCharacterId, hasOnlineCharacterId } from "./world/online-character-identity";
import { enableFrameProfile, profileBegin, profileEnd, profiling } from "./world/frame-profile";
import { GpuFrameTimer, RenderScaleController, effectiveScale } from "./world/render-scale";
import type * as THREE from "three";
import type { GreyhavenLighting } from "./world/lighting";
import { completeProjection, standInView, type ProjectionView, type ZoneSnapshot } from "./replication";
import type { GpuWorld } from "./world/gpu-world";
import {
  type ThreeSceneRenderer,
  type Matrix4Values,
  type RendererSceneNode,
} from "@moritzbrantner/three-d-renderer";
import {
  DEFAULT_CHARACTER_APPEARANCE,
  defaultAppearanceForClass,
  equipmentForAppearance,
  hatOption,
  FACIAL_HAIR_OPTIONS,
  HAIR_COLOR_OPTIONS,
  HAIR_OPTIONS,
  HAT_OPTIONS,
  isFacialHairColor,
  isFacialHairStyle,
  isHairColor,
  isHairStyle,
  isHatStyle,
  loadCharacter,
  saveCharacter,
  type CharacterAppearance,
} from "./character-customization";
import { FaceDetailEditor } from "./face-detail-editor";
import {
  MAX_CHARACTER_SLOTS,
  PREVIEW_CHARACTER,
  createCharacterPreview,
  draftCharacterPreview,
  enterPreviewWorld,
  initialEntryState,
  isCharacterClassId,
  isCharacterSex,
  type CharacterCreationDraft,
  type CharacterPreview,
  type CharacterSex,
  type EntryState,
} from "./character-selection";
import { NameKeyboard, NameKeyboardView, type NameKeyResult } from "./name-keyboard";
import "./styles.css";
import { frameDeltaSeconds } from "./demo-clock";
import { markStartup, startupMarks } from "./startup-marks";
import { installCharacterTurntable } from "./character-turntable";
import {
  characterRosterStorageKey,
  hasRetainedCharacterSaves,
  loadCreatedCharacters,
  mergeStoredRoster,
  saveCreatedCharacters,
} from "./character-roster";
import type { LocalWorld } from "./world/local-world";
import { LocalCharacters, VisitStorage } from "./world/local-characters";
import { actionLabDefinitions, createScenarioWorld, entryPreview, entryProjection, importedRestClip, labExperiments, loadLocalWorld, prewarmLocalZone, presentZone, soundManifest, whenFarDerived, whenGrassDerived, whenSceneDerived } from "./world/wasm-runtime";
import { appearanceFromSave, creatorModel, type CreatorModel, committedArea, committedLevel, committedPhysique, customizeAppearance, customizePhysique, physiqueModel, usePickerBindings } from "./world/character-picker";
import { loadPendingPhysique, neutralPhysique, PhysiqueEditor, physiqueLook, savePendingPhysique, type PhysiqueModel } from "./physique";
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
import { ModeTabs, labelGameMenu } from "./front-end";
import { createArenaWorld, createPracticeWorld, type ArenaWorld, type PracticeWorld } from "./world/battle-royale/world";
import type { NetcodeTrialSource } from "./world/battle-royale/netcode-trial";
import "./world/battle-royale/style.css";
import { classChoiceCodes, type LinkState, type ZoneWorld } from "./world/world-source";
import { GraphicsSession } from "./graphics-session";
import type { WorldView } from "./world/world-view";
import type { EntryPreview } from "./world/entry-prebuild";
import type { FaceFeature } from "./world/units/quaternius-units";
import { nextTabTarget } from "./world/units/targeting";
import { GAME_ACTIONS, GameControls, type GameAction, type HeldAction, type HoldPhase, type ReleasedAction } from "./input/game-controls";
import { actionBindingLabels } from "./input/binding-labels";
import type { Profile } from "@moritzbrantner/input-bindings";
import { cancelCast, minionCommand, useAbilitySlot, type MinionAction } from "./world/units/abilities";
import { padGuardLane } from "./world/units/shield-guard";
import type { ViewerLook } from "./world/unit-presenter";
import { isGraphicsQuality, Preferences, RENDER_RESOLUTION_PIXEL_RATIO, type ClientPreferences, type GraphicsQuality, type RenderScale } from "./settings/preferences";
import { loadWasm, wasm } from "./wasm";
import { SettingsPanel } from "./settings/settings-panel";
import { defaultBindingProfile, loadBindingProfile, saveBindingProfile } from "./settings/binding-profiles";
import { TouchControls, trackInputMode } from "./input/touch-controls";
import { mergeHeld } from "./input/touch-layout";
import "./character-selection-layout.css";
import "./character-creation.css";
import "./class-hud.css";
import "./settings/settings.css";
import "./touch-controls.css";
import { installAssetCache } from "./asset-cache/register";

// Keep downloaded game bytes for return visits on the built Pages site only (#410).
if (import.meta.env.PROD) { void installAssetCache(import.meta.env.BASE_URL); }

function requireElement<T extends Element>(selector: string): T {
  const element = document.querySelector<T>(selector);
  if (!element) {
    throw new Error(`Tech demo shell is missing ${selector}`);
  }
  return element;
}

// The opening splash (index.html, content/ui/logo.json) plays on its own in CSS; a click, tap or
// key skips it, and it leaves the page once faded.
const splash = document.querySelector<HTMLElement>("#splash");
if (splash) {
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
const saveStatus = requireElement<HTMLElement>("#save-status");
const equipmentList = requireElement<HTMLElement>("#equipment-list");
const characterName = requireElement<HTMLElement>("#character-name");
const characterSubtitle = requireElement<HTMLElement>("#character-subtitle");
const continuationCopy = requireElement<HTMLElement>("#continuation-copy");
const appearanceSummary = requireElement<HTMLElement>("#appearance-summary");
const equipmentSummary = requireElement<HTMLElement>("#equipment-summary");
// The selection sections (#362) open and close independently; toggling changes nothing else.
for (const toggle of document.querySelectorAll<HTMLButtonElement>(".section-toggle")) {
  const panel = requireElement<HTMLElement>(`#${toggle.getAttribute("aria-controls")}`);
  toggle.addEventListener("click", () => {
    const expanded = toggle.getAttribute("aria-expanded") !== "true";
    toggle.setAttribute("aria-expanded", String(expanded));
    panel.hidden = !expanded;
  });
}
const characterLocation = requireElement<HTMLElement>("#character-location");
const stageLoader = requireElement<HTMLElement>("#character-stage-loader");
const stageLoaderText = requireElement<HTMLElement>("#character-stage-loader-text");
const previewSurface = requireElement<HTMLElement>("#preview-surface");
const returnButton = requireElement<HTMLButtonElement>("#return-to-characters");
const gameMenu = requireElement<HTMLDialogElement>("#game-menu");
const rosterPanel = requireElement<HTMLElement>("#roster-panel");
const rosterContainer = requireElement<HTMLElement>("#character-roster");
const rosterStatus = requireElement<HTMLElement>("#roster-status");
const createCharacterButton = requireElement<HTMLButtonElement>("#create-character");
const creationPanel = requireElement<HTMLElement>("#character-creation");
const creationForm = requireElement<HTMLFormElement>("#character-creation-form");
const creationName = requireElement<HTMLInputElement>("#new-character-name");
const creationStatus = requireElement<HTMLElement>("#character-creation-status");
const creationTitle = requireElement<HTMLElement>("#character-creation-title");
const creationProgress = requireElement<HTMLElement>("#creation-progress");
const creationReview = requireElement<HTMLElement>("#creation-review");
const creationBack = requireElement<HTMLButtonElement>("#creation-back");
const creationNext = requireElement<HTMLButtonElement>("#creation-next");
const creationAppearanceSlot = requireElement<HTMLElement>("#creation-appearance-slot");
const nameKeyboardPanel = requireElement<HTMLElement>("#name-keyboard-panel");
const creationDiscard = requireElement<HTMLElement>("#creation-discard");
const creationDiscardConfirm = requireElement<HTMLButtonElement>("#creation-discard-confirm");
const creationDiscardStay = requireElement<HTMLButtonElement>("#creation-discard-stay");
const creationSteps = [...document.querySelectorAll<HTMLElement>("[data-creation-step]")];
const cancelCreationButtons = [
  requireElement<HTMLButtonElement>("#cancel-character-creation"),
  requireElement<HTMLButtonElement>("#cancel-character-creation-secondary"),
];
const selectionActions = requireElement<HTMLElement>("#selection-actions");
const classInputs = [...document.querySelectorAll<HTMLInputElement>('input[name="characterClass"]')];
const sexInputs = [...document.querySelectorAll<HTMLInputElement>('input[name="characterSex"]')];
const hatButtons = [...document.querySelectorAll<HTMLButtonElement>("[data-hat-style]")];
/** One editor button per option, appended to `container` (#1373): a labelled style or a colour swatch. */
function optionButtons<T extends { id: string; name: string; swatch?: string }>(container: string, className: string, data: string,
  options: readonly T[], label: (option: T) => string): HTMLButtonElement[] {
  const buttons = options.map((option) => {
    const button = document.createElement("button");
    button.type = "button";
    button.className = className;
    button.dataset[data] = option.id;
    button.setAttribute("aria-pressed", "false");
    if (option.swatch) {
      button.style.setProperty("--swatch", option.swatch);
      button.title = option.name;
      button.setAttribute("aria-label", label(option));
    } else {
      button.textContent = option.name;
    }
    return button;
  });
  requireElement<HTMLElement>(container).replaceChildren(...buttons);
  return buttons;
}
const hairButtons = optionButtons("#hair-options", "hair-option", "hairStyle", HAIR_OPTIONS, (option) => option.name);
const hairColorButtons = optionButtons("#hair-colors", "hair-color", "hairColor", HAIR_COLOR_OPTIONS, (option) => `${option.name} hair`);
const facialHairButtons = optionButtons("#facial-hair-options", "hair-option", "facialHair", FACIAL_HAIR_OPTIONS, (option) => option.name);
const facialHairColorButtons = optionButtons("#facial-hair-colors", "hair-color", "facialHairColor",
  [{ id: "hair", name: "As hair", swatch: "transparent" }, ...HAIR_COLOR_OPTIONS], (option) => `${option.name} brows and beard`);
facialHairColorButtons[0]!.classList.add("hair-color--follows");
/** Where each face feature's select goes: its creator group's slot (#1374). */
const faceSlots: Readonly<Record<string, HTMLElement>> = Object.fromEntries(
  [...document.querySelectorAll<HTMLElement>("[data-face-slot]")].map((slot) => [slot.dataset.faceSlot ?? "", slot]));
/**
 * The creator's shared layout (#1374, `creator::layout`): read once the WASM module has loaded, so until then every
 * face control and feature sits with the face.
 */
let creatorLayout: CreatorModel | null = null;
/**
 * The look the editor opened with for the shown character or draft (#1374): every change is kept as it is made (Atlas
 * 6.4.i1331), and Undo changes puts this one back, so trying a preset or a random look is always reversible.
 */
let openedLook: { appearance: CharacterAppearance; physique: number[] | null } | null = null;
/** The body options the Appearance buttons were last marked for. */
let offeredOptions = "";
function creatorGroupOf(kind: "features" | "controlGroups", key: string): string {
  try {
    creatorLayout ??= creatorModel();
  } catch {
    return "face";
  }
  return creatorLayout[kind][key] ?? "face";
}
const faceStatus = requireElement<HTMLElement>("#face-status");
const faceCloseUpButton = requireElement<HTMLButtonElement>("#face-close-up");
/** The bundle's face features once the Ranger loaded (#411); undefined until then. */
let faceFeatures: readonly FaceFeature[] | null | undefined;
let faceSelects: { feature: FaceFeature; select: HTMLSelectElement }[] = [];
/** Frames the preview on the head so eyes, nose and mouth read (#411). */
let previewCloseUp = false;
/**
 * The face detail editor (#1372): a drag previews on the picker figure, a settled change is kept like every other
 * appearance choice; a preset also picks its face feature options.
 */
const faceDetailEditor = new FaceDetailEditor(Object.fromEntries(
  [...document.querySelectorAll<HTMLElement>("[data-detail-slot]")].map((slot) => [slot.dataset.detailSlot ?? "", slot])),
  (group) => creatorGroupOf("controlGroups", group), {
  preview: (detail) => { characterAppearance = { ...characterAppearance, detail }; },
  commit: (detail, change, features) => applyAppearance({
    ...characterAppearance, detail, ...(features ? { face: { ...features } } : {}),
  }, change),
});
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

function webGlFailure(): void {
  stageLoader.dataset.state = "failed";
  stageLoader.setAttribute("aria-busy", "false");
  stageLoaderText.textContent = "This browser could not start WebGL, so the game cannot draw. Turn on hardware acceleration "
    + "(graphics acceleration) in the browser settings, or restart the browser, then reload.";
  enterWorldButton.disabled = true;
  enterWorldNote.textContent = "WebGL is unavailable in this browser.";
}

let lastTime = performance.now();
/** While Enter World prepares the first world frame (#547): no frame draws. */
let preparingWorld = false;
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
let rosterStorageHealthy = true;
let characters: CharacterPreview[] = [PREVIEW_CHARACTER, ...loadCreatedRoster()];
let entryState: EntryState = initialEntryState(PREVIEW_CHARACTER);
let creationDraft: CharacterCreationDraft | null = null;
let creationStep = 0;
let characterAppearance: CharacterAppearance = savedAppearance(PREVIEW_CHARACTER) ?? { ...DEFAULT_CHARACTER_APPEARANCE };
// Each character's look this visit, which stays when browser storage cannot keep it.
const appearanceByCharacterId = new Map<string, CharacterAppearance>();
const turntable = installCharacterTurntable(previewSurface, {
  left: requireElement<HTMLButtonElement>("#rotate-left"),
  right: requireElement<HTMLButtonElement>("#rotate-right"),
  reset: requireElement<HTMLButtonElement>("#reset-rotation"),
}, () => entryState.phase === "character-selection");

// The world: the shared Rust zone simulation, hosted locally through WASM, or a
// zone host reached over WebTransport when the page is configured for one
// (`?server=…&certHash=…`). Both share the WASM module's scenery, and
// presentation reads only decoded player-scoped projections from a source.
const online = onlineChoice(window.location.search, {
  server: import.meta.env.VITE_ZONE_SERVER,
  certificateHash: import.meta.env.VITE_ZONE_CERT_HASH,
});
let world: LocalWorld | null = null;
/** This browser's character storage, available once the picker bindings load. */
let localCharacters: LocalCharacters | null = null;
let onlineWorld: ZoneWorld | null = null;
/** The world the player is in; null on the selection screen. */
let activeWorld: ZoneWorld | null = null;
let worldLoadError: string | null = null;
/** Why the last entry failed or the world was left after an error; cleared by the next entry. */
let worldFailure: string | null = null;
/** The world a join is in flight for; selection stays put until it settles. */
let joining: ZoneWorld | null = null;
let jumps = 0;
let rolls = 0;
let arenaWorld: ArenaWorld | null = null;
// The Battle Royale practice arena (#550): local, unsaved, reset with F9 or Reset like a scenario.
let practiceWorld: PracticeWorld | null = null;
// A review scenario (#371, `?scenario=<name>&seed=<n>`) skips selection and enters a fresh,
// unsaved local world in that situation; F9 or Reset scenario restarts it from the same seed.
let scenario: ScenarioChoice | null = null;
let scenarioWorld: { world: ZoneWorld; source: ScenarioSource; area: number | null } | null = null;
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
let arenaServer: ZoneServer | null = null;
let arenaError: string | null = null;
const arenaStatus = requireElement<HTMLElement>("#battle-royale-status");
const arenaResult = requireElement<HTMLElement>("#battle-royale-result");
const arenaProgress = requireElement<HTMLElement>("#battle-royale-progress");
const arenaNext = requireElement<HTMLButtonElement>("#battle-royale-next");
const activityChoice = requireElement<HTMLSelectElement>("#activity-choice");
const arenaEntry = new BattleRoyaleEntry(
  activityChoice,
  {
    classes: requireElement<HTMLElement>("#arena-classes"),
    loadout: requireElement<HTMLElement>("#battle-royale-setup"),
    route: requireElement<HTMLElement>("#arena-route"),
  },
  { characters: () => characters, selected: selectedCharacterId, choose: selectCharacter },
  refreshArenaWorld,
);
const modeTabs = new ModeTabs(
  requireElement<HTMLElement>("#mode-tabs"),
  activityChoice,
  requireElement<HTMLElement>("#selection-title"),
  requireElement<HTMLElement>("#selection-tagline"),
);

function refreshArenaWorld(): void {
  if (!world || joining || entryState.phase === "world") { return; }
  arenaWorld = null;
  practiceWorld = null;
  arenaServer = null;
  arenaError = null;
  worldFailure = null;
  document.body.dataset.activity = arenaEntry.selected ? "battle-royale" : "world";
  try {
    if (arenaEntry.selected && arenaEntry.practice) {
      const base = selectedCharacter();
      practiceWorld = createPracticeWorld(world, () => ({ character: arenaEntry.character(base), equipment: arenaEntry.equipment() }), arenaEntry.netcodeTrial());
    } else if (arenaEntry.selected) {
      arenaServer = arenaEntry.server();
      if (arenaServer) { arenaWorld = createArenaWorld(world, arenaServer, () => arenaEntry.equipment(), arenaEntry.hostedPrediction()); }
    }
  } catch (error) { arenaError = errorMessage(error); }
  const selected = practiceWorld?.world ?? arenaWorld?.world ?? world;
  if (selected && !graphics?.carries(selected)) {
    void ensureWorldView().then(view => {
      if (selected !== (practiceWorld?.world ?? arenaWorld?.world ?? world)) return;
      enableWebGl();
      canvas.classList.remove("world--over-gpu");
      view.load(selected);
      updateEntryButton();
    });
  } else if (selected) { worldView?.load(selected); }
  syncPhysiqueAvailability();
  onlineToggle.hidden = arenaEntry.selected || online.kind !== "online";
  refreshSelectionPresentation();
  updateEntryButton();
}

arenaNext.addEventListener("click", () => {
  returnToCharacters();
  arenaEntry.nextMatch();
});

function showArenaMatch(): void {
  const match = arenaWorld?.source.match;
  const viewerId = arenaWorld?.source.latestProjection()?.viewerId;
  const showing = Boolean(match && viewerId !== undefined && activeWorld === arenaWorld?.world);
  arenaStatus.hidden = !showing;
  if (!showing || !match || viewerId === undefined) { return; }
  const status = matchStatus(match, viewerId);
  // The netcode trial (#680): this client's movement option and the match's hit rewind.
  const source = arenaWorld!.source;
  const detail = `${status.detail} · ${source.predicted ? "predicted movement" : "interpolated movement"}` +
    ` · ${source.hitRewind ? "hit rewind" : "no hit rewind"}`;
  if (arenaResult.textContent !== status.result) { arenaResult.textContent = status.result; }
  if (arenaProgress.textContent !== detail) { arenaProgress.textContent = detail; }
  arenaNext.hidden = !status.canConfigure;
  if (match.zone.viewer.dead) {
    requireElement<HTMLElement>("#unit-status").textContent = "Eliminated from this match.";
  }
}


function loadCreatedRoster(): CharacterPreview[] {
  try {
    return loadCreatedCharacters(window.localStorage);
  } catch {
    rosterStorageHealthy = false;
    return [];
  }
}

/** The committed level of a played local character, else the roster's level. */
function displayLevel(character: CharacterPreview): number {
  if (arenaEntry.selected) { return character.level; }
  if (!localCharacters) {
    return character.level;
  }
  try {
    return committedLevel(localCharacters, character.id) ?? character.level;
  } catch {
    return character.level;
  }
}

function selectedCharacterId(): string {
  return entryState.phase === "character-selection" ? entryState.selectedCharacterId : entryState.characterId;
}

function selectedCharacter(): CharacterPreview {
  const id = selectedCharacterId();
  const character = characters.find((candidate) => candidate.id === id);
  if (!character) {
    throw new Error(`Selected character ${id} is missing from the local roster.`);
  }
  return character;
}

function previewCharacter(): CharacterPreview {
  return creationDraft ? draftCharacterPreview(creationDraft) : arenaEntry.preview(selectedCharacter());
}

function defaultAppearanceForCharacter(character: CharacterPreview): CharacterAppearance {
  return character.id === PREVIEW_CHARACTER.id
    ? { ...DEFAULT_CHARACTER_APPEARANCE }
    : defaultAppearanceForClass(character.classId);
}

function rememberAppearance(): void {
  appearanceByCharacterId.set(selectedCharacterId(), { ...characterAppearance });
}

function restoreAppearance(character: CharacterPreview): void {
  characterAppearance = { ...(appearanceByCharacterId.get(character.id) ?? savedAppearance(character) ?? defaultAppearanceForCharacter(character)) };
}

/** The character's local appearance save, if one is readable. */
function savedAppearance(character: CharacterPreview): CharacterAppearance | null {
  try {
    return loadCharacter(localStorage, character.id)?.appearance ?? null;
  } catch {
    return null;
  }
}

// Physique (#634, #1370): the cosmetic morphs, built once the WASM module is loaded; the layout is mmorpg-core's.
let physique: { model: PhysiqueModel; editor: PhysiqueEditor } | null = null;

function installPhysiqueEditor(): void {
  const model = physiqueModel();
  const editor = new PhysiqueEditor(requireElement<HTMLElement>("#physique-editor"), {
    model,
    confirm: confirmPhysique,
    // The jaw sliders shape the face: they sit in the creator's Face group (#1374).
    faceRoot: requireElement<HTMLElement>("#physique-face"),
  });
  physique = { model, editor };
  syncCreatorTabs();
  loadPhysique();
  openLook();
}

/** Saves confirmed sliders: into the stored character's record, else kept until its first entry creates it. */
async function confirmPhysique(values: readonly number[]): Promise<string> {
  if (creationDraft) {
    return "Kept for the new character; Create saves it.";
  }
  if (!localCharacters) {
    throw new Error("the local world is not loaded");
  }
  const id = selectedCharacter().id;
  if (await customizePhysique(localCharacters, id, values)) {
    return "Saved in the character record.";
  }
  const storage = browserStorage();
  if (!storage) {
    throw new Error("browser storage is unavailable");
  }
  savePendingPhysique(storage, id, values);
  return "Saved; the first entry creates the character with it.";
}

/** The confirmed physique of a never-stored character, which its first entry is created with. */
function pendingPhysique(characterId: string): number[] | null {
  const storage = browserStorage();
  return physique && storage ? loadPendingPhysique(storage, physique.model, characterId) : null;
}

/** Shows the selected character's saved physique (record, else pending, else neutral) and whether it can be saved. */
function loadPhysique(): void {
  if (!physique) { return; }
  const { model, editor } = physique;
  syncPhysiqueAvailability();
  if (creationDraft) {
    editor.load(neutralPhysique(model), "A new character starts neutral.");
    return;
  }
  const id = selectedCharacter().id;
  try {
    const committed = localCharacters ? committedPhysique(localCharacters, id) : null;
    if (committed) {
      editor.load(committed, "Saved in the character record.");
      return;
    }
  } catch (error) {
    editor.load(neutralPhysique(model), `The saved physique could not be read: ${errorMessage(error)}`);
    return;
  }
  const pending = pendingPhysique(id);
  editor.load(pending ?? neutralPhysique(model), pending ? "Saved; the first entry creates the character with it." : "Neutral physique: never customized.");
}

function syncPhysiqueAvailability(): void {
  physique?.editor.setUnavailable(chosenServer() || arenaEntry.selected
    ? "Physique is saved with local characters; online and Battle Royale play do not carry it yet."
    : null);
}

function startWorldSound(): void {
  void WorldSound.open(soundManifest).then(sound => { if (sound) worldView.attachSound(sound); });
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
  [presentation] = await Promise.all([import("./world/page-presentation"), loadWasm()]);
  const display = presentation.pageRenderer(canvas, target => { drawTarget = target; }, webGlFailure);
  lighting = display.lighting;
  renderer = display.renderer;
  enableWebGl = display.start;
  camera = new presentation.three.PerspectiveCamera(50, 1, 0.2, 1_400);
  previewCamera = new presentation.three.PerspectiveCamera(48, 1, 0.1, 80);
  worldView = new presentation.WorldView(renderer, camera, lighting, worldElements);
  worldView.onPointerLockLost = openGameMenu;
  worldView.onWheelAction = runWheelAction;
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
/** Whether the Settings modal is open: it blocks game keys and pauses only the local zone (#41 Q8). */
let settingsOpen = false;
const controls = new GameControls({
  screen: () =>
    entryState.phase === "world"
      // The game menu is modal like Settings: it blocks game keys and retires held ones (#636).
      ? { phase: "world", panelOpen: worldView.panelOpen, weaponDrawn: Boolean(activeWorld?.source.latestProjection()?.viewer.weaponDrawn), casting: Boolean(activeWorld?.source.latestProjection()?.viewer.cast), settingsOpen: settingsOpen || gameMenu.open }
      // A pending join is modal like creation: Escape cancels it.
      : { phase: "selection", creating: creationDraft !== null || joining !== null, nameKeyboard: nameKeyboardShown(), padPanel: padPanel !== null, settingsOpen },
  onAction: (action) => runAction(action),
  onHold: (action, phase) => runHold(action, phase),
  onRelease: (action, phase) => runRelease(action, phase),
});
// Touch (#434): the same semantic actions from a thumbstick, face-button chords and context buttons.
trackInputMode(document.documentElement, window);
const chatFrame = requireElement<HTMLElement>("#chat");
const touchControls = new TouchControls(requireElement<HTMLElement>("#touch-controls"), {
  onAction: (action) => {
    if (entryState.phase === "world" && !settingsOpen) {
      runAction(action);
    }
  },
  // A lifted face reports its slot's release like the key-up (#485); under Settings it is retired.
  onRelease: (action, phase) => runRelease(action, settingsOpen ? "cancel" : phase),
  onInteract: () => worldView.touchInteract(),
  onSettings: () => requireElement<HTMLButtonElement>("#world-settings").click(),
  onReset: () => void resetScenario(),
  // On phones chat is collapsed to this button; it shows while its field has focus.
  onChat: () => {
    chatFrame.dataset.touchOpen = "true";
    worldView.openChat();
  },
  context: () => worldView.touchContext(),
  facesKey: () => worldView.hotbarKey,
  faces: () => worldView.hotbarFaces(),
});
chatFrame.addEventListener("focusout", () => {
  delete chatFrame.dataset.touchOpen;
});

function browserStorage(): Storage | null {
  try {
    return window.localStorage;
  } catch {
    return null;
  }
}

// Client preferences live in the shared settings session; the client only applies them.
/** The preferences last applied, for `?debug`'s graphics probe (#1383). */
let appliedPreferences: ClientPreferences | null = null;
function applyPreferences(preferences: ClientPreferences): void {
  appliedPreferences = preferences;
  if (worldView) {
    camera.fov = preferences.fieldOfViewDegrees;
    camera.updateProjectionMatrix();
    worldView.setLookSensitivity(preferences.lookSensitivity);
    worldView.setLookInversion(preferences.invertVerticalLook);
    worldView.setHoldCamera(preferences.holdCamera);
    worldView.setAimStyle(preferences.aimStyle);
    worldView.setWheels(preferences.wheels);
    worldView.setMotionPreference(preferences.reduceMotion);
    worldView.setAudioPreferences(preferences.audio);
    worldView.setWorldDetail(preferences.worldDetail);
    worldView.setGraphicsQuality(preferences);
  } else {
    selectionGpu()?.setGraphicsQuality(preferences);
  }
  selectionGpu()?.setReducedMotion(preferences.reduceMotion === "reduce" || preferences.reduceMotion === "system" && matchMedia("(prefers-reduced-motion: reduce)").matches);
  document.documentElement.dataset.graphicsQuality = preferences.graphicsQuality;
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
preferences.then((loaded) => loaded.subscribe(applyPreferences), (error: unknown) => console.error(error));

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
  const characterId = selectedCharacterId();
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
  controls.setProfile(profile);
  worldView?.setDirectedBinding(actionBindingLabels("combat.directedStrike", profile));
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
    const characterId = selectedCharacterId();
    return {
      characterId,
      characterName: selectedCharacter().name,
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
    controls.retire(open ? "settingsOpened" : "settingsClosed");
    worldView?.cancelPointer();
    lastTime = performance.now();
  },
});
for (const button of [requireElement<HTMLButtonElement>("#world-settings"), requireElement<HTMLButtonElement>("#selection-settings")]) {
  button.addEventListener("click", (event) => {
    // A mouse-opened Settings returns focus to the world so game keys keep working afterwards.
    settingsPanel.show(entryState.phase === "world" && event.detail > 0 ? canvas : undefined);
  });
}

// Debug-only camera and public-source hooks for deterministic acceptance; `?debug` enables them.
if (new URLSearchParams(window.location.search).has("debug")) {
  Object.assign(window, { __valeDebug: { worldSource: () => (activeWorld ?? chosenWorld())?.source ?? null,
    // The complete projection a page view stands for, and the page view of a complete fixture projection (#1084).
    complete: (view: ProjectionView | ZoneSnapshot | null) => (view ? completeProjection(view) : null),
    pageView: (snapshot: ZoneSnapshot) => standInView(snapshot),
    // Which backend draws, why, and the WebGPU world's counters (#1382); `loseGraphicsDevice` loses its device.
    graphics: () => graphics?.report(),
    loseGraphicsDevice: () => graphics?.loseDevice(),
    // The art files the WebGPU world read so far, as site paths (#1470); null without one.
    graphicsFilesRead: () => graphics?.filesRead(),
    loadingReport: () => ({ ...loading, marks: startupMarks(), startArea: startArea(), art: artProgress(startArea()), allArt: artProgress(null), prebuild: worldView?.prebuildReport() }),
    // The selection stage's figure and whether the selected look (its body, garments and hair) still loads (#1459).
    selectionStage: () => ({ ...(selectionGpu() ? previewStatus : worldView?.selectionPreviewStatus(viewerLook(true))), lookLoading: selectionGpu() ? !previewStatus.outfit : worldView?.selectionLookLoading() }),
    // Zone presentation lifecycle (#1005): live three resource counts, and presenting another zone's scenery (the
    // Depths are 20000) while the local host stays where it is; `null` follows the host's zone again.
    rendererMemory: () => (drawTarget ? { ...drawTarget.info.memory, programs: drawTarget.info.programs?.length ?? 0, retainedBundles: presentation.retainedBundleCount() } : null),
    presentZone: (zoneId: number | null) => {
      debugPresentedZone = zoneId;
      const world = activeWorld ?? chosenWorld();
      if (world && zoneId !== null) { presentWorldZone(world, zoneId); }
      return presentedZone;
    } } });
}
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
  Object.assign(window, { __hitboxes: (on: boolean) => {
    hitboxesOn = on;
    if (!on) worldView?.showHitboxes(null, [0, 0, 0], performance.now());
  } });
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

function renderCharacterDetails(character: CharacterPreview, appearance: CharacterAppearance) {
  characterName.textContent = character.name;
  const sex = character.sex === "male" ? "Male" : "Female";
  characterSubtitle.textContent = `Level ${displayLevel(character)} · ${sex} ${character.race} ${character.className}`;
  const continuation = continuationLabel();
  characterLocation.textContent = continuation.area;
  continuationCopy.textContent = continuation.copy;
  appearanceSummary.textContent = [
    hatOption(appearance.hat).name,
    appearance.hair === "bald" ? "Bald" : `${hairName(appearance.hair)}, ${hairColorName(appearance.hairColor)}`,
    ...(appearance.facialHair === "clean-shaven" ? [] : [FACIAL_HAIR_OPTIONS.find((option) => option.id === appearance.facialHair)?.name ?? appearance.facialHair]),
  ].join(" · ");
  const equipment = equipmentForAppearance(character, appearance);
  equipmentSummary.textContent = equipment.find((item) => item.slot === "Main hand")?.name ?? "";
  equipmentList.replaceChildren(...equipment.map((item) => {
    const article = document.createElement("article");
    article.className = "equipment-item";
    const swatch = document.createElement("span");
    swatch.className = "equipment-swatch";
    swatch.style.setProperty("--equipment-accent", item.accent);
    const copy = document.createElement("span");
    const slot = document.createElement("small");
    slot.textContent = item.slot;
    const name = document.createElement("strong");
    name.textContent = item.name;
    copy.append(slot, name);
    article.append(swatch, copy);
    return article;
  }));
}

const hairName = (style: CharacterAppearance["hair"]) => HAIR_OPTIONS.find((option) => option.id === style)?.name ?? style;
const hairColorName = (color: CharacterAppearance["hairColor"]) => HAIR_COLOR_OPTIONS.find((option) => option.id === color)?.name ?? color;

/** Marks the chosen hat, hairstyle and hair colour in the Appearance pickers. */
function appearanceOptions(sex: CharacterSex) {
  return (physique ? selectionGpu()?.creator(sex)?.options : undefined) ?? worldView?.appearanceOptions(sex);
}

function syncAppearanceButtons(): void {
  const mark = (buttons: HTMLButtonElement[], selectedOf: (button: HTMLButtonElement) => boolean) => {
    for (const button of buttons) {
      const selected = selectedOf(button);
      button.classList.toggle("is-selected", selected);
      button.setAttribute("aria-pressed", String(selected));
    }
  };
  const supported = appearanceOptions(previewCharacter().sex);
  for (const button of hatButtons) {
    button.disabled = !supported?.headwear.some((key) => key === button.dataset.hatStyle);
    button.title = button.disabled ? "Unavailable on this body" : "";
  }
  // The body's fitted styles show (#1373); a saved choice its body lacks stays visible, disabled (#635).
  const offer = (buttons: HTMLButtonElement[], offered: readonly string[] | undefined, chosen: string, id: (button: HTMLButtonElement) => string) => {
    for (const button of buttons) {
      button.disabled = !offered?.includes(id(button));
      button.hidden = offered !== undefined && button.disabled && id(button) !== chosen;
      button.title = button.disabled ? "Unavailable on this body" : "";
    }
  };
  offer(hairButtons, supported?.hair, characterAppearance.hair, (button) => button.dataset.hairStyle ?? "");
  offer(facialHairButtons, supported?.facialHair, characterAppearance.facialHair, (button) => button.dataset.facialHair ?? "");
  mark(hatButtons, (button) => button.dataset.hatStyle === characterAppearance.hat);
  mark(hairButtons, (button) => button.dataset.hairStyle === characterAppearance.hair);
  mark(hairColorButtons, (button) => button.dataset.hairColor === characterAppearance.hairColor);
  mark(facialHairButtons, (button) => button.dataset.facialHair === characterAppearance.facialHair);
  mark(facialHairColorButtons, (button) => button.dataset.facialHairColor === characterAppearance.facialHairColor);
  faceDetailEditor.sync(characterAppearance.detail);
  for (const { feature, select } of faceSelects) {
    select.value = faceOptionId(feature, characterAppearance.face);
  }
}

/** The chosen option of `feature`, or its default when the choice is missing or not offered. */
function faceOptionId(feature: FaceFeature, face: CharacterAppearance["face"]): string {
  const chosen = face[feature.id];
  return feature.options.some((option) => option.id === chosen) ? chosen! : feature.default;
}

/** Builds one select per bundle face feature once the Ranger has loaded (#411). */
function showFaceFeatures(features: readonly FaceFeature[] | null, female = false): void {
  faceFeatures = features;
  faceSelects = (features ?? []).map((feature) => {
    const label = document.createElement("label");
    label.className = "face-option";
    const name = document.createElement("span");
    name.textContent = feature.label;
    const select = document.createElement("select");
    select.dataset.faceFeature = feature.id;
    select.append(...feature.options.map((option) => new Option(option.label, option.id)));
    select.addEventListener("change", () => {
      const option = feature.options.find((candidate) => candidate.id === select.value);
      if (!option) { return; }
      applyAppearance({ ...characterAppearance, face: { ...characterAppearance.face, [feature.id]: option.id } },
        `${feature.label}: ${option.label}`);
    });
    label.append(name, select);
    return { feature, select };
  });
  const identities: HTMLButtonElement[] = [];
  if (female && features) {
    // Deliberate compositions of the actual face keys; independent feature edits remain available.
    const presets = [
      { name: "Refined", face: { face: "face.narrow", eyes: "eyes.narrow", nose: "nose.base", mouth: "mouth.full" } },
      { name: "Bright", face: { face: "face.base", eyes: "eyes.large", nose: "nose.base", mouth: "mouth.full" } },
      { name: "Resolute", face: { face: "face.broad", eyes: "eyes.narrow", nose: "nose.long", mouth: "mouth.base" } },
    ];
    for (const preset of presets) {
      if (!Object.entries(preset.face).every(([key, value]) => features.find((feature) => feature.id === key)?.options.some((option) => option.id === value))) { continue; }
      const button = document.createElement("button");
      button.type = "button";
      button.className = "hair-option";
      button.textContent = preset.name;
      button.addEventListener("click", () => applyAppearance({ ...characterAppearance, face: preset.face }, `${preset.name} face`));
      identities.push(button);
    }
  }
  // The presets take a row of their own above the feature selects (#1331): mixed into the selects' grid they stretched.
  const presets = document.createElement("div");
  presets.className = "face-presets";
  presets.append(...identities);
  // Each select in its creator group (#1374): face shape with the face, eyes with the brows, nose and mouth together.
  const placed: Record<string, HTMLElement[]> = { face: identities.length > 0 ? [presets] : [] };
  for (const { feature, select } of faceSelects) {
    (placed[creatorGroupOf("features", feature.id)] ??= []).push(select.parentElement!);
  }
  for (const [group, slot] of Object.entries(faceSlots)) { slot.replaceChildren(...(placed[group] ?? [])); }
  faceStatus.textContent = features
    ? "Close-up shows eyes, nose and mouth; face shape also reads in the world."
    : "This character model has no face options; the base face is shown.";
  faceCloseUpButton.disabled = !features;
  syncAppearanceButtons();
}

/**
 * Shows `nextAppearance` and keeps it at once (owner decision, Atlas 6.4.i1331): a stored character's look is saved
 * on every change, with no Save button. A draft's look is saved when Create makes the character.
 */
function applyAppearance(nextAppearance: CharacterAppearance, change: string) {
  characterAppearance = { ...nextAppearance };
  characterSelect.dataset.hat = characterAppearance.hat;
  renderCharacterDetails(previewCharacter(), characterAppearance);
  syncAppearanceButtons();
  if (creationDraft) {
    saveStatus.textContent = `${change} · saved when you create the character`;
    return;
  }
  rememberAppearance();
  try {
    saveCharacter(localStorage, selectedCharacter().id, characterAppearance);
    saveStatus.textContent = `Saved · ${change}`;
  } catch {
    saveStatus.textContent = `${change} · browser storage is unavailable, so this look lasts for this visit`;
  }
  // The character record holds the look (#1371): a stored local character takes the edit now; online, the next entry
  // sends it as the session's own edit.
  const look = lookBytes(characterAppearance);
  if (look && localCharacters && !chosenServer() && !arenaEntry.selected) {
    void customizeAppearance(localCharacters, selectedCharacter().id, look).catch((error: unknown) => {
      saveStatus.textContent = `${change} · the character record could not take it: ${errorMessage(error)}`;
    });
  }
}

/**
 * The page's look as appearance bytes (#1371): the saved hairstyle, colour and face with `values` (fixed-point physique),
 * by default the physique the editor last saved. Null before the WASM module loaded or for an unreadable save.
 */
function lookBytes(appearance: CharacterAppearance, values?: readonly number[] | null): Uint8Array | null {
  if (!physique) { return null; }
  try {
    return appearanceFromSave(appearance.hair, appearance.hairColor, appearance.face, values ?? physique.editor.savedValues,
      appearance.facialHair, appearance.facialHairColor, appearance.detail);
  } catch (error) {
    console.warn("The saved look could not be read; the record keeps its own.", error);
    return null;
  }
}

/** The look last sent to a host for a character (#1371), so an online entry sends only an edit made since. */
const LOOK_SENT_PREFIX = "mmorpg.appearance-sent.v1.";
const hexOf = (bytes: Uint8Array) => Array.from(bytes, (byte) => byte.toString(16).padStart(2, "0")).join("");

/** `look` if it changed since it last reached a host for `characterId`, else null. */
function unsentLook(characterId: string, look: Uint8Array | null): Uint8Array | null {
  if (!look) { return null; }
  try {
    return browserStorage()?.getItem(LOOK_SENT_PREFIX + characterId) === hexOf(look) ? null : look;
  } catch {
    return look;
  }
}

function markLookSent(characterId: string, look: Uint8Array): void {
  try { browserStorage()?.setItem(LOOK_SENT_PREFIX + characterId, hexOf(look)); } catch { /* sent again next time */ }
}

function renderRoster(): void {
  const selectedId = selectedCharacterId();
  const buttons = characters.map((character) => {
    const button = document.createElement("button");
    button.className = "roster-character";
    button.type = "button";
    button.dataset.characterId = character.id;
    const selected = character.id === selectedId;
    button.classList.toggle("is-selected", selected);
    button.setAttribute("aria-pressed", String(selected));

    const portrait = document.createElement("span");
    portrait.className = "roster-portrait";
    portrait.textContent = character.name.split(" ").map((part) => part[0] ?? "").join("").slice(0, 2).toUpperCase();
    const copy = document.createElement("span");
    copy.className = "roster-copy";
    const name = document.createElement("strong");
    name.textContent = character.name;
    const detail = document.createElement("small");
    detail.textContent = `${displayLevel(character)} ${character.className} · ${character.sex === "male" ? "Male" : "Female"} · Greyhaven`;
    copy.append(name, detail);
    const check = document.createElement("span");
    check.className = "roster-check";
    check.setAttribute("aria-hidden", "true");
    check.textContent = selected ? "◆" : "";
    button.append(portrait, copy, check);
    button.addEventListener("click", () => selectCharacter(character.id));
    return button;
  });
  rosterContainer.replaceChildren(...buttons);
  arenaEntry.refreshLooks();
  createCharacterButton.disabled = characters.length >= MAX_CHARACTER_SLOTS;
  createCharacterButton.title = createCharacterButton.disabled ? "All character slots are full." : "";
}

/** The zone host "Enter World" joins, when online play is chosen. */
function chosenServer(): ZoneServer | null {
  if (arenaEntry.selected) { return arenaServer; }
  return online.kind === "online" && playOnlineInput.checked ? online.server : null;
}

/** The world "Enter World" joins; null while loading or when online play is misconfigured. */
function chosenWorld(): ZoneWorld | null {
  if (scenario) { return scenarioWorld?.world ?? null; }
  if (arenaEntry.selected) { return practiceWorld?.world ?? arenaWorld?.world ?? null; }
  if (online.kind === "invalid") {
    return null;
  }
  return chosenServer() ? onlineWorld : world;
}

/** Whether the selected figure has settled on the stage, which Enter World waits for (#1331); scenarios skip selection. */
function figureReady(): boolean {
  return (figureSettled && stageLoader.dataset.state !== "failed") || scenario !== null;
}

function entryNote(character: CharacterPreview): string {
  if (stageLoader.dataset.state === "failed") { return stageLoaderText.textContent ?? "The character model could not load."; }
  if (!figureReady() && !worldLoadError && online.kind !== "invalid") { return "Preparing your character…"; }
  if (arenaEntry.selected) {
    if (!world) { return worldLoadError ?? "Loading characters…"; }
    if (arenaError) { return arenaError; }
    if (practiceWorld) { return worldFailure ?? (joining ? "Entering the practice arena…" : "Practice against training targets in this browser"); }
    if (!arenaWorld) { return "Enter a match server to play with friends."; }
    if (joining) { return "Joining Battle Royale…"; }
    return worldFailure ?? `Join Battle Royale at ${arenaServer?.label}`;
  }
  if (scenario && !scenarioWorld) {
    return worldLoadError ?? `Loading review scenario ${scenario.name}…`;
  }
  const server = chosenServer();
  if (online.kind === "invalid") {
    return `Online play is misconfigured: ${online.message}`;
  }
  if (!world) {
    return worldLoadError ? `The zone simulation could not load: ${worldLoadError}` : "Loading the zone simulation…";
  }
  const { loaded, total } = artProgress(startArea());
  if (!entryArtReady()) {
    return `Loading Greyhaven… ${loaded} of ${total} pieces`;
  }
  if (joining) {
    return server ? `Connecting to ${server.label}…` : `Joining with ${character.name}…`;
  }
  // Joined: the world's first frame is being prepared, with the selection screen still showing (#1331).
  if (preparingWorld) { return "Preparing the world…"; }
  if (worldFailure) { return worldFailure; }
  const place = continuationLabel().place;
  const start = server ? `Join ${server.label} with ${character.name}` : `Start ${character.name}${place ? ` in ${place}` : ""}`;
  return artReady() ? start : `${start} · art loading ${loaded} of ${total}`;
}

function updateEntryButton(): void {
  if (scenarioWorld && !scenarioAutoEntered && entryState.phase !== "world" && !joining && artReady()) {
    scenarioAutoEntered = true;
    void enterWorld();
  }
  const server = chosenServer();
  if (artReady()) { markStartup("art-settled"); }
  enterWorldButton.disabled = chosenWorld() === null || joining !== null || preparingWorld || !figureReady() || !entryArtReady();
  if (!enterWorldButton.disabled) {
    markStartup("enter-enabled");
    // The local zone's terrain physics, so joining it does not prepare that on the way in (#855).
    if (world && chosenWorld() === world) { prewarmLocalZone(); }
    // The WebGPU world prepares its zone from here on, too (#1455).

  }
  if (selectionGpu() && !joining && !preparingWorld) { graphics?.entryReady(); }
  prebuildEntry();
  let entryLabel = "Enter World";
  if (arenaEntry.selected) { entryLabel = practiceWorld ? "Start practice" : "Join Battle Royale"; }
  if (joining || preparingWorld) { entryLabel = "Entering…"; }
  enterWorldLabel.textContent = entryLabel;
  enterWorldNote.textContent = entryNote(selectedCharacter());
  playOnlineInput.disabled = joining !== null;
  arenaEntry.setLocked(joining !== null || entryState.phase === "world");
  modeTabs.sync();
  if (practiceWorld) {
    selectionNote.textContent = "Local practice: the shared Rust zone simulation runs in this browser. Change your build here between lives; nothing is saved.";
    return;
  }
  if (arenaEntry.selected) {
    selectionNote.textContent = "Hosted PvP. Choose a build before joining; change it after elimination or between matches.";
    return;
  }
  selectionNote.textContent = server
    ? `Online: the zone host at ${server.label} runs this world for every page that joins it. Hosts with character storage save your character progress.`
    : "Single-player demo: the shared Rust zone simulation runs in this browser. Character progress and the world are saved in this browser.";
}

/** Whether the world-build worker's static scene has reached the page (#855), so the prebuild can start. */
let sceneDerived = false;
/** Whether the worker's terrain far levels, packed after the scene, have reached the page (#855), for the ground part. */
let farDerived = false;
/** Whether the worker's grass, derived after the scene, has reached the page (#855), so the prebuild can finish. */
let grassDerived = false;
/** Where each local character is expected to enter, read once per visit to the selection screen (#855). */
const entryPreviews = new Map<string, EntryPreview>();
/**
 * Each local character's committed area, read once per visit like its entry: the prebuild asks for the start area
 * twice a second while the selection screen idles, which must not read storage each time (#1137).
 */
const committedAreas = new Map<string, number | null>();

/** `committedArea` through `committedAreas`; a read that throws is not kept. */
function storedArea(characters: LocalCharacters, characterId: string): number | null {
  if (!committedAreas.has(characterId)) {
    committedAreas.set(characterId, committedArea(characters, characterId));
  }
  return committedAreas.get(characterId) ?? null;
}

/**
 * Prebuilds the chosen world's entry while selection shows (#855, owner decision 2026-11-23): its static scene as soon
 * as the worker derived it, the view at the selected local character's expected entry, and that view's programs and
 * textures once the entry art is in. Online, arena and scenario entries build only the static scene: where they start
 * is not known here. Nothing joins.
 */
function prebuildEntry(): void {
  const target = chosenWorld();
  if (!target || !sceneDerived || entryState.phase === "world" || joining || preparingWorld) { return; }
  worldView?.prebuild(target, target === world ? selectedEntry() : null, entryArtReady(), { far: farDerived, grass: grassDerived });
}

/** The selected local character's expected entry (`entryPreview`), or null when it cannot be known. */
function selectedEntry(): EntryPreview | null {
  if (!localCharacters || creationDraft || scenarioWorld) { return null; }
  const id = selectedCharacter().id;
  let entry = entryPreviews.get(id);
  if (!entry) {
    try {
      entry = entryPreview(localCharacters, id);
    } catch (error) {
      console.info("The selected character's entry is not known; only the static scene is prebuilt.", error);
      return null;
    }
    entryPreviews.set(id, entry);
  }
  return entry;
}

let onlineAccount: AccountSignIn | null = null;

/** A zone host world over WebTransport, drawn with the scenery the page loaded. */
function createOnlineWorld(local: LocalWorld, server: ZoneServer): ZoneWorld {
  onlineAccount = AccountSignIn.forWorld(server, import.meta.env, location.origin);
  const online: ZoneWorld = {
    ...local,
    source: new OnlineZoneSource({
      account: onlineAccount,
      route: server.route,
      // Projections must come from the content revision this scenery shows.
      contentRevision: local.scenery.scenery.contentRevision,
      connector: webTransportConnector(server.certificateHash),
      resolveCharacterId: (id) => navigator.locks.request("mmorpg-online-character-ids", () => onlineCharacterId(window.localStorage, id)),
      // The route's zone on entry, and another zone's after a redirect notice (#145).
      enterZone: (zoneId) => presentWorldZone(online, zoneId),
    }),
  };
  return online;
}

/** The zone the view draws: Greyhaven Vale (1) unless an online session went elsewhere (#145). */
let presentedZone = 1;
/** A zone `?debug`'s `presentZone` shows regardless of the local host's (#1005), or null. */
let debugPresentedZone: number | null = null;

/**
 * A local or scenario character that crossed into the Redbrand Depths or back (#404): the local
 * host changes zone in place, so present the zone its projections now carry. Online sessions
 * follow a redirect instead and arenas have no local zone change.
 */
function followLocalZone(): void {
  if (debugPresentedZone !== null || !activeWorld || activeWorld === onlineWorld || arenaWorld?.world === activeWorld || practiceWorld?.world === activeWorld) {
    return;
  }
  const zone = activeWorld.source.latestProjection()?.zoneId;
  if (zone !== undefined && zone !== presentedZone) {
    presentWorldZone(activeWorld, zone);
  }
}

/**
 * Draws zone `zoneId`'s scenery in `target` and returns its content revision. The page's
 * worlds share the WASM presentation, so this reloads the view whenever the zone changes.
 */
function presentWorldZone(target: ZoneWorld, zoneId: number): bigint {
  if (zoneId === presentedZone) {
    return target.scenery.scenery.contentRevision;
  }
  target.scenery = presentZone(zoneId);
  presentedZone = zoneId;
  worldView?.load(target);
  if (activeWorld === target) {
    worldView.enter(worldInput(), null);
  }
  return target.scenery.scenery.contentRevision;
}

function showLinkState(state: LinkState): void {
  const text = state === "reconnecting" ? "Reconnecting…" : state === "travelling" ? "Travelling…" : "";
  if (connectionStatus.textContent !== text) {
    connectionStatus.textContent = text;
  }
}

function refreshSelectionPresentation(): void {
  const character = previewCharacter();
  if (stageLoader.dataset.state === "failed" && characterSelect.dataset.sex !== character.sex) {
    stageLoader.dataset.state = "loading";
    stageLoaderText.textContent = "Preparing your character…";
  }
  characterSelect.dataset.hat = characterAppearance.hat;
  characterSelect.dataset.sex = character.sex;
  characterSelect.dataset.characterClass = character.classId;
  renderCharacterDetails(character, characterAppearance);
  syncAppearanceButtons();
  // A new selection's figure and look load first (#979), even before the world has.
  const look = prefetchLook();
  if (look) { worldView?.selectPlayer(look); }
  saveStatus.textContent = creationDraft ? "Create saves the new character's look." : "Changes save as you make them.";
}

function selectCharacter(characterId: string): void {
  // A joined world still preparing (#1331) has left selection: its roster no longer chooses.
  if (creationDraft || joining || entryState.phase === "world") {
    return;
  }
  const character = characters.find((candidate) => candidate.id === characterId);
  if (!character || character.id === selectedCharacterId()) {
    return;
  }
  rememberAppearance();
  entryState = initialEntryState(character);
  restoreAppearance(character);
  refreshSelectionPresentation();
  loadPhysique();
  openLook();
  renderRoster();
  updateEntryButton();
  layoutPreview();
}

const appearanceSection = requireElement<HTMLElement>('section[aria-label="Appearance"]');
const equipmentSection = requireElement<HTMLElement>('section[aria-label="Equipment and loadout"]');
const appearanceToggle = requireElement<HTMLButtonElement>("#appearance-toggle");
const appearancePanel = requireElement<HTMLElement>("#appearance-panel");
const equipmentToggle = requireElement<HTMLButtonElement>("#equipment-toggle");
const equipmentPanel = requireElement<HTMLElement>("#equipment-panel");
let previousAppearanceExpanded = false;

const CREATION_STAGES = [
  { title: "Choose your class", progress: "Step 1 of 3 · Choose your calling" },
  { title: "Shape your character", progress: "Step 2 of 3 · Make them yours" },
  { title: "Begin your story", progress: "Step 3 of 3 · Name your hero" },
] as const;

function showCreationStep(step: number): void {
  creationStep = Math.max(0, Math.min(step, CREATION_STAGES.length - 1));
  const stage = CREATION_STAGES[creationStep]!;
  creationTitle.textContent = stage.title;
  creationProgress.textContent = stage.progress;
  for (const element of creationSteps) {
    element.hidden = element.dataset.creationStep !== String(creationStep);
  }
  // An invisible required name field must not block progress through earlier steps.
  creationName.disabled = creationStep !== 2;
  creationBack.hidden = creationStep === 0;
  creationNext.textContent = creationStep === 2 ? "Create character" : "Continue";
  creationNext.type = creationStep === 2 ? "submit" : "button";
  if (creationStep === 2 && creationDraft) {
    const character = draftCharacterPreview(creationDraft);
    creationReview.textContent = `${character.className} · ${character.sex === "male" ? "Male" : "Female"} · Ready for Greyhaven Outpost`;
  }
  creationStatus.textContent = "";
  syncNameKeyboard();
}

/** The choices the current creation step offers: the class, then the sex; the name step has none. */
function creationChoices(): HTMLInputElement[] {
  return creationStep === 0 ? classInputs : creationStep === 1 ? sexInputs : [];
}

/** Focuses the current step's own control, so Enter, the pad and Tab carry on from there (#1331). */
function focusCreationStep(): void {
  if (creationStep === 2) { creationName.focus(); return; }
  creationChoices().find((input) => input.checked)?.focus();
}

function advanceCreation(): void {
  if (!creationDraft || creationStep === CREATION_STAGES.length - 1) { return; }
  showCreationStep(creationStep + 1);
  focusCreationStep();
}

function retreatCreation(): void {
  if (!creationDraft || creationStep === 0) { return; }
  showCreationStep(creationStep - 1);
  focusCreationStep();
}

/** The pad's d-pad on a creation step: the next or previous class or sex, wrapping (#1331). */
function stepCreationChoice(delta: number): void {
  const choices = creationChoices();
  if (!creationDraft || choices.length === 0) { return; }
  const current = Math.max(0, choices.findIndex((input) => input.checked));
  const next = choices[(current + delta + choices.length) % choices.length]!;
  next.checked = true;
  next.focus();
  syncCreationDraft();
}

/** The pad's d-pad on the roster: the next or previous character, wrapping (#1331). */
function stepCharacter(delta: number): void {
  if (creationDraft || joining || characters.length < 2) { return; }
  const current = Math.max(0, characters.findIndex((character) => character.id === selectedCharacterId()));
  const next = characters[(current + delta + characters.length) % characters.length]!;
  selectCharacter(next.id);
  rosterContainer.querySelector<HTMLButtonElement>(`[data-character-id="${next.id}"]`)?.focus();
}

// The on-screen name keyboard (#1331, owner decision 2026-11-29): shown on the name step while a gamepad is in use.
const nameKeyboard = new NameKeyboard();
const nameKeyboardView = new NameKeyboardView(requireElement<HTMLElement>("#name-keyboard"), nameKeyboard, (row, column) => {
  nameKeyboard.point(row, column);
  pressNameKey();
});
/** Whether the pad was used last on the selection screen: a pad press sets it, a physical key press clears it. */
let padInUse = false;

function nameKeyboardShown(): boolean {
  return creationDraft !== null && creationStep === 2 && padInUse && !discardAsked;
}

function syncNameKeyboard(): void {
  const shown = nameKeyboardShown();
  if (shown && nameKeyboardPanel.hidden) { nameKeyboard.reset(creationName.value); }
  nameKeyboardPanel.hidden = !shown;
  if (shown) { nameKeyboardView.render(); }
}

/** Notes a pad in use on the selection screen once any of its buttons or sticks moves (sampled each frame). */
function samplePadUse(): void {
  if (padInUse || !creationDraft || typeof navigator.getGamepads !== "function") { return; }
  for (const pad of navigator.getGamepads()) {
    if (pad && (pad.buttons.some((button) => button.pressed) || pad.axes.some((axis) => Math.abs(axis) > 0.5))) {
      padInUse = true;
      syncNameKeyboard();
      return;
    }
  }
}

/** Applies a key the on-screen keyboard pressed to the name field: a refusal says why, Done creates. */
function applyNameKey(result: NameKeyResult): void {
  if (result.text !== creationName.value) {
    creationName.value = result.text;
    syncCreationDraft();
  }
  creationStatus.textContent = result.refused ?? "";
  nameKeyboardView.render();
  if (result.done) { finishCharacterCreation(); }
}

function pressNameKey(): void {
  applyNameKey(nameKeyboard.press(creationName.value));
}

/** B on the name keyboard: deletes the last character, or goes back a step once the name is empty. */
function deleteNameKey(): void {
  if (creationName.value === "") {
    retreatCreation();
    return;
  }
  applyNameKey(nameKeyboard.delete(creationName.value));
}

/** The side section a pad opened and walks (#1331): Appearance or Equipment, opened with X or Y; null otherwise. */
let padPanel: { toggle: HTMLButtonElement; panel: HTMLElement } | null = null;

/** The section's enabled, shown controls in page order: what the pad's d-pad walks. */
function padPanelControls(panel: HTMLElement): HTMLElement[] {
  return [...panel.querySelectorAll<HTMLElement>("button, select, input")]
    .filter((control) => !(control as HTMLButtonElement).disabled && control.getClientRects().length > 0);
}

function focusPadControl(control: HTMLElement): void {
  control.focus({ preventScroll: true });
  control.scrollIntoView({ block: "nearest" });
}

/** X or Y: opens the section and puts the pad on its first control; again on the open section, closes it. */
function togglePadPanel(toggle: HTMLButtonElement, panel: HTMLElement): void {
  if (padPanel?.panel === panel) { closePadPanel(); return; }
  if (toggle.getAttribute("aria-expanded") !== "true") { toggle.click(); }
  padPanel = { toggle, panel };
  characterSelect.classList.add("pad-panel");
  focusPadControl(padPanelControls(panel)[0] ?? toggle);
}

/** B: leaves the section; outside creation it collapses again, as the pad found it. */
function closePadPanel(): void {
  const open = padPanel;
  padPanel = null;
  characterSelect.classList.remove("pad-panel");
  if (!open) { return; }
  if (creationDraft) { focusCreationStep(); return; }
  if (open.toggle.getAttribute("aria-expanded") === "true") { open.toggle.click(); }
  open.toggle.focus({ preventScroll: true });
}

/** Up or down: the section's previous or next control, wrapping. */
function stepPadControl(delta: number): void {
  if (!padPanel) { return; }
  const controls = padPanelControls(padPanel.panel);
  if (controls.length === 0) { return; }
  const at = controls.indexOf(document.activeElement as HTMLElement);
  focusPadControl(controls[at < 0 ? 0 : (at + delta + controls.length) % controls.length]!);
}

/** Left or right: a select's previous or next option, a slider's step down or up; on a button, the neighbour. */
function adjustPadControl(delta: number): void {
  const control = document.activeElement;
  if (control instanceof HTMLSelectElement && padPanel?.panel.contains(control)) {
    const count = control.options.length;
    if (count === 0) { return; }
    control.selectedIndex = (control.selectedIndex + delta + count) % count;
    control.dispatchEvent(new Event("change", { bubbles: true }));
    return;
  }
  if (control instanceof HTMLInputElement && control.type === "range" && padPanel?.panel.contains(control)) {
    if (delta > 0) { control.stepUp(); } else { control.stepDown(); }
    control.dispatchEvent(new Event("input", { bubbles: true }));
    control.dispatchEvent(new Event("change", { bubbles: true }));
    return;
  }
  stepPadControl(delta);
}

function pressPadControl(): void {
  const control = document.activeElement;
  if (control instanceof HTMLButtonElement && padPanel?.panel.contains(control)) { control.click(); }
}

/** Whether B on the first creation step asked to discard the draft (#1331): A confirms, B stays. */
let discardAsked = false;

function askDiscard(ask: boolean): void {
  if (!creationDraft) { ask = false; }
  discardAsked = ask;
  creationDiscard.hidden = !ask;
  syncNameKeyboard();
  if (ask) { creationDiscardConfirm.focus(); } else if (creationDraft) { focusCreationStep(); }
}

/**
 * Headwear or hair a draft's new body cannot draw becomes the first choice it can (#1331): a new character has made
 * no choice the body could keep. Saved characters keep theirs, shown disabled (#635).
 */
function fitDraftAppearance(sex: CharacterSex): void {
  const supported = appearanceOptions(sex);
  if (!supported) { return; }
  const can = (list: readonly string[], id: string) => list.some((key) => key === id);
  const hat = can(supported.headwear, characterAppearance.hat)
    ? characterAppearance.hat : HAT_OPTIONS.find((option) => can(supported.headwear, option.id))?.id;
  const hair = can(supported.hair, characterAppearance.hair)
    ? characterAppearance.hair : HAIR_OPTIONS.find((option) => can(supported.hair, option.id))?.id;
  const facialHair = can(supported.facialHair, characterAppearance.facialHair) ? characterAppearance.facialHair : "clean-shaven";
  characterAppearance = { ...characterAppearance, ...(hat ? { hat } : {}), ...(hair ? { hair } : {}), facialHair };
}

function setCreationMode(active: boolean): void {
  creationPanel.hidden = !active;
  discardAsked = false;
  creationDiscard.hidden = true;
  nameKeyboardPanel.hidden = true;
  padPanel = null;
  characterSelect.classList.remove("pad-panel");
  rosterPanel.hidden = active;
  selectionActions.hidden = active;
  // The one Appearance section (#411) joins the Create form while drafting; its per-character
  // saves stay with the roster, since Create itself saves the drafted look.
  if (active) {
    previousAppearanceExpanded = appearanceToggle.getAttribute("aria-expanded") === "true";
    creationAppearanceSlot.append(appearanceSection);
    appearanceToggle.setAttribute("aria-expanded", "true");
    appearancePanel.hidden = false;
  } else {
    equipmentSection.before(appearanceSection);
    appearanceToggle.setAttribute("aria-expanded", String(previousAppearanceExpanded));
    appearancePanel.hidden = !previousAppearanceExpanded;
  }
}

function syncCreationDraft(): void {
  if (!creationDraft) {
    return;
  }
  const classId = classInputs.find((input) => input.checked)?.value;
  const sex = sexInputs.find((input) => input.checked)?.value;
  if (!isCharacterClassId(classId) || !isCharacterSex(sex)) {
    return;
  }
  const classChanged = creationDraft.classId !== classId;
  const sexChanged = creationDraft.sex !== sex;
  creationDraft = { name: creationName.value, classId, sex };
  if (classChanged) {
    characterAppearance = { ...defaultAppearanceForClass(classId), face: characterAppearance.face };
  }
  if (classChanged || sexChanged) { fitDraftAppearance(sex); }
  refreshSelectionPresentation();
}

function openCharacterCreation(): void {
  if (joining || entryState.phase === "world") {
    return;
  }
  if (characters.length >= MAX_CHARACTER_SLOTS) {
    rosterStatus.textContent = `All ${MAX_CHARACTER_SLOTS} character slots are full.`;
    return;
  }
  rememberAppearance();
  creationDraft = { name: "", classId: "warden", sex: "male" };
  characterAppearance = defaultAppearanceForClass("warden");
  creationForm.reset();
  creationName.value = "";
  creationStatus.textContent = "";
  setCreationMode(true);
  showCreationStep(0);
  refreshSelectionPresentation();
  loadPhysique();
  openLook();
  turntable.cancel();
  layoutPreview();
  classInputs.find((input) => input.checked)?.focus();
}

function cancelCharacterCreation(): void {
  if (!creationDraft) {
    return;
  }
  creationDraft = null;
  setCreationMode(false);
  restoreAppearance(selectedCharacter());
  refreshSelectionPresentation();
  loadPhysique();
  openLook();
  renderRoster();
  updateEntryButton();
  layoutPreview();
  createCharacterButton.focus();
}

function persistCreatedRoster(): boolean {
  if (!rosterStorageHealthy) {
    return false;
  }
  try {
    saveCreatedCharacters(window.localStorage, characters.filter((character) => character.id.startsWith("local-")));
    return true;
  } catch {
    rosterStorageHealthy = false;
    return false;
  }
}

// Storage events are ignored while a draft is open, so another tab may have
// appended characters since this tab last read the roster. Merge the stored
// roster before allocating an ID so this write cannot drop or reuse theirs.
function reconcileStoredRoster(): void {
  if (!rosterStorageHealthy) {
    return;
  }
  let stored: CharacterPreview[];
  try {
    stored = loadCreatedCharacters(window.localStorage);
  } catch {
    rosterStorageHealthy = false;
    return;
  }
  characters = mergeStoredRoster(characters, stored);
}

function finishCharacterCreation(): void {
  if (!creationDraft) {
    return;
  }
  syncCreationDraft();
  if (!creationDraft) {
    return;
  }
  try {
    reconcileStoredRoster();
    const character = createCharacterPreview(
      creationDraft,
      characters,
      (id) => hasRetainedCharacterSaves(window.localStorage, id) || hasOnlineCharacterId(window.localStorage, id) || hasAccountCharacter(window.localStorage, id),
    );
    characters = [...characters, character];
    const persisted = persistCreatedRoster();
    creationDraft = null;
    setCreationMode(false);
    entryState = initialEntryState(character);
    // The drafted appearance becomes the new character's own, saved with it (#411).
    appearanceByCharacterId.set(character.id, { ...characterAppearance });
    try {
      saveCharacter(localStorage, character.id, characterAppearance);
    } catch {
      // Browser storage unavailable: the appearance lasts for this session.
    }
    // The drafted physique too (#634): kept until the first entry creates the record with it.
    const draftedPhysique = physique?.editor.values;
    const storage = browserStorage();
    if (draftedPhysique && storage) {
      try { savePendingPhysique(storage, character.id, draftedPhysique); } catch { /* lasts for this session */ }
    }
    restoreAppearance(character);
    refreshSelectionPresentation();
    loadPhysique();
    openLook();
    renderRoster();
    updateEntryButton();
    rosterStatus.textContent = persisted
      ? `${character.name} created locally.`
      : `${character.name} created for this session only; browser roster storage is unavailable.`;
    layoutPreview();
    rosterContainer.querySelector<HTMLButtonElement>(`[data-character-id="${character.id}"]`)?.focus();
  } catch (error) {
    creationStatus.textContent = error instanceof Error ? error.message : "Character could not be created.";
    creationName.focus();
  }
}

/** The framed height around the figure standing at y 0.1, and its centre. */
const PREVIEW_SPAN = 3.05;
const PREVIEW_CENTRE_Y = 1.5;
/** The face close-up (#411): the head of the PREVIEW_HEIGHT figure. */
const CLOSE_UP_SPAN = 0.75;
const CLOSE_UP_CENTRE_Y = 2.55;

function layoutPreview() {
  if (!previewCamera || entryState.phase !== "character-selection") return;
  const width = Math.max(canvas.clientWidth, 1);
  const height = Math.max(canvas.clientHeight, 1);
  const rect = previewSurface.getBoundingClientRect();
  // The figure (PREVIEW_HEIGHT plus headroom for hats) fills most of the preview's height (#362 owner
  // review); narrow layouts are bounded by the width instead.
  const displayHeight = Math.max(1, Math.min(rect.height * 0.9, rect.width * 1.9));
  const span = previewCloseUp ? CLOSE_UP_SPAN : PREVIEW_SPAN;
  const centreY = previewCloseUp ? CLOSE_UP_CENTRE_Y : PREVIEW_CENTRE_Y;
  const distance = span * height / (2 * Math.tan(presentation.three.MathUtils.degToRad(24)) * displayHeight);
  previewCamera.position.set(4.5, previewCloseUp ? 0 : 1.25, 7.1).normalize().multiplyScalar(distance).add(new presentation.three.Vector3(-1.2, centreY, 0));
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
    autoScaleSamples.push(sample);
    if (autoScaleSamples.length > 120) autoScaleSamples.shift();
    if (autoScale.sample(sample) !== null) resize();
  }
}
/** The latest samples Auto read, for `?debug` review (#1107). */
const autoScaleSamples: number[] = [];
if (new URLSearchParams(window.location.search).has("debug")) {
  Object.assign(window, {
    __renderScale: () => ({ setting: renderScale, scale: autoScale.scale, timed: gpuTimer?.supported ?? false, timer: gpuTimer?.state, samples: [...autoScaleSamples] }),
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
  if (!backendDecided || (!selectionGpu() && !worldView)) return;
  const gpu = selectionGpu();
  if (gpu) {
    if (!physique) return;
    gpu.canvas.hidden = false;
    canvas.classList.add("world--over-gpu");
    const look = viewerLook(true);
    const rect = previewSurface.getBoundingClientRect();
    const height = Math.max(1, canvas.clientHeight);
    const fill = Math.max(1, Math.min(rect.height * 0.9, rect.width * 1.9));
    const distance = (previewCloseUp ? 0.51 : 2.03) * height / (2 * Math.tan(Math.PI * 24 / 180) * fill);
    const x = (rect.left + rect.width / 2 - canvas.clientWidth / 2) / height * 2 * distance * Math.tan(Math.PI * 24 / 180);
    const y = (previewCloseUp ? 1.57 : 0.91) + (rect.top + rect.height / 2 - height / 2) / height * 2 * distance * Math.tan(Math.PI * 24 / 180);
    const key = JSON.stringify([look, x, y, distance, turntable.yaw]);
    gpu.preview(key, () => {
      const choice = classChoiceCodes(previewCharacter());
      const angle = Math.atan2(4.5, 7.1);
      const tx = x * Math.cos(angle);
      const tz = -x * Math.sin(angle);
      return [choice.classId, choice.sex, lookBytes(characterAppearance, physique?.editor.values) ?? new Uint8Array(), look.headwear ?? undefined,
        angle + turntable.yaw, 48, tx - distance * Math.sin(angle), y + (previewCloseUp ? 0 : 0.15 * distance), tz - distance * Math.cos(angle), tx, y, tz];
    });
    const ready = gpu.previewReady();
    previewStatus = { model: ready ? "ready" : gpu.bundleProgress.unavailable ? "failed" : "loading", outfit: ready };
    syncPreviewControls(look);
    revealStage(look);
    return;
  }
  const camera = {
    viewMatrix: [...previewCamera.matrixWorldInverse.elements] as Matrix4Values,
    projectionMatrix: presentation.webGpuProjection(previewCamera),
  };
  const look = viewerLook(true);
  // The selection stage stands in the mid-afternoon sun, without fog or lamps, before the preview prepares its first
  // frame's programs for that light (#855).
  lighting.apply({ hour: 15, sky: false, interior: 0, fog: false, viewer: null, pointLights: null });
  const drawable = worldView.selectionPreview(look, [-1.2, 0.1, 0], PREVIEW_FACING + turntable.yaw, PREVIEW_HEIGHT,
    (performance.now() - previewStart) / 1000, camera, selectionStageNodes);
  syncPreviewControls(look);
  if (drawable) {
    // Hidden, the prebuilt entry view's nodes and batches stay with the renderer instead of being evicted (#855).
    const kept = worldView.selectionKept();
    if (kept !== keptView) {
      keptView = kept;
      selectionNodes = kept ? [...selectionStageNodes, ...kept.nodes] : selectionStageNodes;
    }
    renderer.render({ camera, nodes: selectionNodes, ...(kept ? { instanceBatches: kept.instanceBatches } : {}) });
  }
  revealStage(look);
  // The prebuild also waits on the lighting and the turntable's own prepare, which no page event announces (#855).
  if (performance.now() - prebuildAskedAt > 500) {
    prebuildAskedAt = performance.now();
    prebuildEntry();
  }
}

function syncPreviewControls(look: ViewerLook): void {
  physique?.editor.setCapabilities(selectionGpu()?.creator(look.sex)?.controls ?? worldView?.physiqueControls(look.sex) ?? [], look.sex === "female", appearanceOptions(look.sex)?.knight ?? false);
  const features = selectionGpu()?.creator(look.sex)?.features ?? worldView?.faceFeatures(look.sex);
  if (faceFeatures !== features && features !== undefined) { showFaceFeatures(features, look.sex === "female"); }
  faceDetailEditor.show(appearanceOptions(look.sex)?.face, characterAppearance.detail);
  syncCreatorActions();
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

/**
 * The stage stays veiled by a loading animation until the real character can stand on it in its
 * class outfit, so the first thing the player sees is their character, never a stand-in. If the
 * model cannot load, the stage reports the missing bundle and entry stays disabled.
 */
function revealStage(look: ViewerLook): void {
  if (stageLoader.dataset.state !== "loading") { return; }
  const status = selectionGpu() ? previewStatus : worldView.selectionPreviewStatus(look);
  if (status.model === "failed") {
    stageLoader.dataset.state = "failed";
    stageLoaderText.textContent = "The character model could not load. Check the character bundle files (scripts/fetch-bundles.sh).";
    settleFigure();
    return;
  }
  if (status.model !== "ready") { return; }
  const now = performance.now();
  stageModelReadyAt ??= now;
  if (!status.outfit && now - stageModelReadyAt < OUTFIT_GRACE_MS) { return; }
  markStartup("character-shown");
  stageLoader.dataset.state = "revealed";
  stageLoader.setAttribute("aria-busy", "false");
  stageLoaderText.textContent = "Character ready";
  // The veil fades out (CSS); hide it once faded so it never takes a pointer.
  window.setTimeout(() => { stageLoader.hidden = true; }, 600);
  settleFigure();
}

/**
 * The viewer's own look for the shared unit presenter: class, sex, headwear, hair, face and
 * physique. The picker preview draws the physique being edited, the world the saved one, and only
 * in local play: online and Battle Royale play do not carry physique yet (#634, #635).
 */
function viewerLook(preview = false): ViewerLook {
  const character = previewCharacter();
  const local = physique !== null && !chosenServer() && !arenaEntry.selected;
  const values = local ? (preview ? physique!.editor.values : physique!.editor.savedValues) : null;
  return {
    // The face close-up shows the head bare (#1374); the chosen headwear is kept.
    classId: character.classId, sex: character.sex,
    headwear: characterAppearance.hat === "none" || (preview && previewCloseUp) ? null : characterAppearance.hat,
    hair: characterAppearance.hair, hairColor: characterAppearance.hairColor, face: characterAppearance.face,
    facialHair: characterAppearance.facialHair, facialHairColor: characterAppearance.facialHairColor, detail: characterAppearance.detail,
    ...(values ? { physique: physiqueLook(physique!.model, values) } : {}),
  };
}

function worldInput() {
  const pads = typeof navigator.getGamepads === "function" ? navigator.getGamepads() : [];
  return { held: mergeHeld(controls.heldIntent(), touchControls.heldIntent()), jumps, rolls, padGuard: padGuardLane(pads) };
}

function errorMessage(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

const trainingPanel = new TrainingPanel(document.body, (control) => {
  activeWorld?.source.sendCommand({ kind: "training", control });
});
const trainingPoint = (point: number[]) => worldView.trainingScreenPoint(point);
let lastWeaponDrawn: boolean | null = null;
function frame(now: number) {
  // Re-arm first: one failed frame must never stop the render loop.
  requestAnimationFrame(frame);
  if (entryState.phase !== "world") { trainingPanel.update(null, trainingPoint); }
  // Drawing anything while the world prepares would evict what it compiled and uploaded.
  if (preparingWorld) { return; }
  const deltaSeconds = frameDeltaSeconds(now, lastTime);
  lastTime = now;
  syncBindingProfile();
  if (entryState.phase === "world" && activeWorld) {
    // Settings pauses the browser-local zone; an online zone keeps running with input blocked.
    const paused = (settingsOpen || gameMenu.open) && activeWorld !== onlineWorld && activeWorld !== arenaWorld?.world;
    profileBegin(now);
    try {
      followLocalZone();
      const programsBefore = loading.playableMs === null ? programCount() : null;
      // Auto render scale times the frame on the GPU, unless the profiler's own pass timers do (they cannot nest).
      const timing = renderScale === "auto" && !profiling();
      if (timing) gpuFrameTimer()?.begin();
      worldView.frame(activeWorld, worldInput(), viewerLook(), paused ? 0 : deltaSeconds, now);
      trainingPanel.update(activeWorld.source.latestProjection(), trainingPoint);
      // The hitbox debug overlay (#1311): the local zone's own hit geometry round the viewer.
      if (hitboxesOn) {
        const view = activeWorld.source.hitboxDebug?.() ?? null;
        const units = activeWorld.source.latestProjection()?.units;
        worldView?.showHitboxes(view, units?.count ? [units.x(0) / 100, units.y(0) / 100, units.z(0) / 100] : [0, 0, 0], now);
      }
      if (timing) {
        gpuFrameTimer()?.end();
        sampleAutoScale(deltaSeconds * 1000);
      }
      if (lastWeaponDrawn !== null && lastWeaponDrawn !== worldView.weaponDrawn) {
        controls.retire("weaponModeChanged");
        touchControls.reset();
      }
      lastWeaponDrawn = worldView.weaponDrawn;
      touchControls.update();
      showLinkState(activeWorld.source.linkState());
      showArenaMatch();
      showScenarioStatus();
      updateActionLab();
      if (loading.entry !== null && loading.playableMs === null) {
        // The clock after the frame, not its rAF timestamp: that is taken before a main thread busy with entry (#1331).
        loading.playableMs = Math.round(performance.now() - loading.entry);
        loading.firstFramePrograms = programsBefore === null ? null : programCount() - programsBefore;
        markStartup("first-frame");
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
  samplePadUse();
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

/** Greyhaven Outpost, where new characters start. */
const OUTPOST_AREA = 1;

/**
 * The read-only continuation label (#362): the selected local character's committed area, the
 * outpost for a first entry, or neutral copy where the page cannot know it (online, before load).
 * It never chooses where Enter World spawns.
 */
function continuationLabel(): { area: string; copy: string; place?: string } {
  const neutral = { area: "Your last location", copy: "Continue where you left off" };
  if (practiceWorld) { return { area: "Battle Royale practice", copy: "Training targets, nothing saved" }; }
  if (arenaEntry.selected) { return { area: "Battle Royale", copy: "Join a hosted match" }; }
  if (scenario) { return { area: `Review scenario ${scenario.name}`, copy: "A fresh, unsaved world" }; }
  if (chosenServer() || !world || !localCharacters) { return neutral; }
  let committed: number | null = null;
  try {
    committed = creationDraft ? null : storedArea(localCharacters, selectedCharacter().id);
  } catch {
    return neutral;
  }
  const area = world.catalog.areas.get(committed ?? OUTPOST_AREA);
  if (!area) { return neutral; }
  // `place`: the area Enter World's note names, the same one this label shows (#1331).
  return committed === null ? { area, copy: "Begin your journey", place: area } : { area, copy: "Continue where you left off", place: area };
}

/** The area the selected character enters in: its committed location's, else the outpost. */
function startArea(): number {
  if (scenarioWorld) {
    return scenarioWorld.area ?? OUTPOST_AREA;
  }
  if (!localCharacters || creationDraft) {
    return OUTPOST_AREA;
  }
  try {
    return storedArea(localCharacters, selectedCharacter().id) ?? OUTPOST_AREA;
  } catch {
    return OUTPOST_AREA;
  }
}

/**
 * Orders art loading by selection intent (#412): the selected character and its entry area first,
 * then the other roster characters' saved areas and the entry area's neighbours in the background.
 */
function prefetchSelection(area: number): void {
  if (!worldView || selectionGpu()) return;
  const others: number[] = [];
  if (localCharacters && !scenarioWorld) {
    for (const character of characters) {
      if (!creationDraft && character.id === selectedCharacterId()) { continue; }
      try {
        others.push(storedArea(localCharacters, character.id) ?? OUTPOST_AREA);
      } catch {
        // An unreadable save enters at the outpost, which is already planned.
      }
    }
  }
  worldView?.prefetchSelection(area, [...new Set(others)].filter((id) => id !== area));
}

/**
 * Whether all of the starting area's art has settled (loaded or failed to its fallback); fetching
 * it starts here, so it streams while the player is still choosing (#240).
 */
function artProgress(area: number | null) {
  return selectionGpu()?.bundleProgress ?? worldView?.artProgress(area) ?? { loaded: 0, total: 0 };
}
function artReady(): boolean {
  const area = startArea();
  prefetchSelection(area);
  const { loaded, total } = artProgress(area);
  return total > 0 && loaded >= total;
}

/**
 * Whether the starting area's entry-blocking art has settled: only the inn, where it stands.
 * The joined viewer waits for their own model during world preparation.
 */
function entryArtReady(): boolean {
  const area = startArea();
  prefetchSelection(area);
  const gpu = selectionGpu();
  return gpu ? gpu.bundleProgress.loaded === gpu.bundleProgress.total : worldView?.entryArtReady(area) ?? false;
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

/** Joins the chosen world, then switches the page to it. Never rejects: failures are shown on the selection screen. */
async function enterWorld(): Promise<void> {
  const target = chosenWorld();
  if (creationDraft || !target || entryState.phase === "world" || joining || !figureReady() || !entryArtReady()) {
    return;
  }
  markStartup("entry-click");
  loading.entry = performance.now();
  loading.bytesBeforeEntry = fetchedBytes();
  loading.playableMs = null;
  loading.firstFramePrograms = null;
  loading.entryPrograms = null;
  joining = target;
  updateEntryButton();
  if (target === onlineWorld && onlineAccount) {
    try {
      await onlineAccount.prepare();
      if (joining !== target) return;
    } catch (error) {
      joining = null;
      worldFailure = errorMessage(error);
      updateEntryButton();
      return;
    }
  }
  if (!worldView) {
    try {
      const view = await ensureWorldView();
      if (joining !== target) return;
      view.load(target);
      startWorldSound();
    } catch (error) {
      joining = null;
      worldFailure = `Could not prepare the world: ${errorMessage(error)}`;
      updateEntryButton();
      return;
    }
  }
  const server = chosenServer();
  if (target === world) {
    // The local world plays Greyhaven Vale, even after an online session went elsewhere (#145).
    presentWorldZone(target, 1);
  }
  const next = enterPreviewWorld(entryState, selectedCharacter());
  // Join before switching the page: a refused join leaves the source unjoined, so
  // the page stays on selection, says why, and entry can be retried.
  joining = target;
  worldFailure = null;
  updateEntryButton();
  try {
    const character = selectedCharacter();
    const entryCharacter = arenaEntry.selected ? arenaEntry.character(character) : character;
    // A never-stored local character is created with its confirmed physique (#634).
    const pending = target === world ? pendingPhysique(entryCharacter.id) : null;
    // The look (#1371): locally it creates a new character and migrates an old save once; online it goes out only when
    // edited since it last reached a host. Battle Royale keeps its own entry.
    const savedLook = arenaEntry.selected ? null : savedAppearance(character);
    const saved = savedLook ? lookBytes(savedLook, pending) : null;
    const accountChoice = target === onlineWorld && server && onlineAccount
      ? await selectAccountCharacter(onlineAccount, server, entryCharacter) : null;
    const look = accountChoice
      ? (accountChoice.accountCharacter === null ? saved : null)
      : (server ? unsentLook(entryCharacter.id, saved) : saved);
    await target.source.join({ ...(entryCharacter.name ? { name: entryCharacter.name } : {}), id: entryCharacter.id, classId: entryCharacter.classId, sex: entryCharacter.sex, ...accountChoice, ...(pending ? { physique: pending } : {}), ...(look ? { look } : {}) });
    if (server && !accountChoice && look) { markLookSent(entryCharacter.id, look); }
    markStartup("joined");
  } catch (error) {
    console.error(error);
    worldFailure = `Could not enter the world: ${errorMessage(error)}`;
    return;
  } finally {
    joining = null;
    updateEntryButton();
  }
  activeWorld = target;
  const worldNotice = world && target === world ? world.source.worldNotice : null;
  if (scenario) {
    worldMode.textContent = `Review scenario ${scenario.name} · seed ${scenario.seed} · content rev ${world?.scenery.scenery.contentRevision} · nothing is saved`;
  } else if (practiceWorld) {
    worldMode.textContent = "Battle Royale practice · this browser · nothing is saved";
  } else if (arenaEntry.selected) {
    worldMode.textContent = `Battle Royale · ${server?.label}`;
  } else if (server) {
    worldMode.textContent = `Greyhaven Vale · online · ${server.label}`;
  } else {
    worldMode.textContent = `Greyhaven Vale · local zone host${worldNotice ? ` · ${worldNotice}` : ""}`;
  }
  showLinkState("connected");
  turntable.cancel();
  entryState = next;
  arenaEntry.setLocked(true);
  controls.retire("enteredWorld");
  worldView.enter(worldInput(), target.source.latestProjection());
  // Compile the first world frame's shaders and upload its textures while selection still
  // shows (#547); the canvas keeps its last selection frame meanwhile.
  preparingWorld = true;
  // Enter World keeps saying it is entering until the world shows, and gets a frame to say so before the page builds
  // and compiles (#1331): the join alone used to be the only feedback, then the button read Enter World again.
  updateEntryButton();
  await nextPaint();
  try {
    // A click before the worker derived the static scene waits for it rather than building it on the page (#855), and
    // builds what the prebuild left of it while the worker still packs the far levels and derives the grass; the ground
    // waits for the far levels.
    await whenSceneDerived();
    worldView.buildStaticBeforeGround(target);
    // A world drawn on WebGPU builds none of the three.js ground and grass the far levels and grass seed are for (#1450);
    // the worker still seeds them, should the page fall back to WebGL 2 later.
    if (!worldView.gpuDrawn) {
      await whenFarDerived();
      worldView.buildStaticBeforeGrass(target);
      await whenGrassDerived();
    }
    const programsBefore = programCount();
    await worldView.prepare(target, worldInput(), viewerLook(), performance.now());
    // What the selection screen's prebuild left for the joined projection: the units' programs, ideally (#855).
    loading.entryPrograms = programCount() - programsBefore;
    markStartup("world-prepared");
  } catch (error) {
    returnToCharacters(`Could not prepare the world: ${errorMessage(error)}`);
    return;
  } finally {
    preparingWorld = false;
  }
  characterSelect.hidden = true;
  for (const element of worldUi) {
    element.hidden = false;
  }
  scenarioReset.hidden = !scenario && !practiceWorld;
  scenarioReset.textContent = practiceWorld ? "Reset practice (F9)" : "Reset scenario (F9)";
  // The practice build changes on the setup screen between lives (#551).
  returnButton.textContent = practiceWorld ? "Change build" : "Characters";
  touchControls.setMenu({
    reset: scenario ? "Reset scenario" : practiceWorld ? "Reset practice" : null,
    leave: practiceWorld ? "Change build" : "Characters",
    inventory: !arenaEntry.selected,
  });
  actionLabRoot.hidden = actionLab === null;
  document.body.classList.toggle("action-lab-open", actionLab !== null);
  lastTime = performance.now();
  canvas.focus();
}

/** Restarts the review scenario from its seed: a fresh zone, character and encounter. */
async function resetScenario(): Promise<void> {
  await restartScenario((source) => source.reset());
}

/** Restarts the scenario world through `restart` (a reset, or an Action Lab replay) and re-enters the view. */
async function restartScenario(restart: (source: ScenarioSource | NetcodeTrialSource) => Promise<number>): Promise<void> {
  const restartable = resettableWorld();
  if (!restartable || entryState.phase !== "world") {
    return;
  }
  worldView.leave();
  await restart(restartable.source);
  worldView.enter(worldInput(), restartable.source.latestProjection());
  lastTime = performance.now();
  canvas.focus();
}

/** Syncs the Action Lab dock to the tick the arena shows. */
function updateActionLab(): void {
  if (!actionLab || !scenarioWorld || activeWorld !== scenarioWorld.world) { return; }
  const source = scenarioWorld.source;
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
  const { graph, options } = actionLabDefinitions();
  actionLab = new ActionLabPanel(actionLabRoot, graph, options, loaded.catalog, setup, {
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
      await restartScenario((target) => target.reset());
    },
    replay: async (scenario, config, pauseAt) => {
      source.setZoneFactory(labExperiments.zoneFactory(scenario.setup, BigInt(scenario.seed), config));
      await restartScenario(() => source.replay(scenario.commands, pauseAt));
    },
    takeOver: () => source.stopReplay(),
  });
  actionLab.addSection("Experiments", labExperimentPanel.root);
  new ResizeObserver(() => {
    document.body.style.setProperty("--lab-width", `${actionLabRoot.offsetWidth}px`);
  }).observe(actionLabRoot);
}

/** The entered world a reset restarts fresh: a review scenario or the practice arena. */
function resettableWorld(): { world: ZoneWorld; source: ScenarioSource | NetcodeTrialSource } | null {
  const candidate = scenarioWorld ?? practiceWorld;
  return candidate && activeWorld === candidate.world ? candidate : null;
}

/** A dead scenario character is offered the reset instead of the long run back. */
function showScenarioStatus(): void {
  if (activeWorld && resettableWorld() && activeWorld.source.latestProjection()?.viewer.dead) {
    requireElement<HTMLElement>("#unit-status").textContent = `You died. Press F9 or ${scenarioReset.textContent?.replace(" (F9)", "")} to fight again.`;
  }
}

/** Back to selection; `failure` says why when the world was left after an error. */
function returnToCharacters(failure: string | null = null) {
  if (gameMenu.open) { gameMenu.close(); }
  if (scenario && !failure) {
    // Leaving a review scenario is leaving review: the ordinary page has no scenario.
    window.location.search = "";
    return;
  }
  turntable.cancel();
  const character = selectedCharacter();
  try {
    // Leaving removes the unit (a zone host after its reconnect grace); the next entry spawns a new one.
    activeWorld?.source.leave();
  } catch (error) {
    console.error(error);
    failure ??= `Could not leave the world cleanly: ${errorMessage(error)}`;
  }
  activeWorld = null;
  // The world moved on while it was played: where each character enters is read again (#855).
  entryPreviews.clear();
  committedAreas.clear();
  arenaStatus.hidden = true;
  arenaEntry.setLocked(false);
  showLinkState("connected");
  worldFailure = failure;
  entryState = initialEntryState(character);
  controls.retire("leftWorld");
  touchControls.reset();
  worldView.leave();
  characterSelect.hidden = false;
  for (const element of worldUi) {
    element.hidden = true;
  }
  setCreationMode(false);
  creationDraft = null;
  refreshSelectionPresentation();
  loadPhysique();
  openLook();
  renderRoster();
  updateEntryButton();
  lastTime = performance.now();
  characterSelect.scrollTop = 0;
  layoutPreview();
  previewSurface.focus({ preventScroll: true });
}

refreshSelectionPresentation();
renderRoster();
updateEntryButton();
if (!rosterStorageHealthy) {
  rosterStatus.textContent = "Saved local roster could not be read; new characters will remain in this session only.";
}

for (const button of hatButtons) {
  button.addEventListener("click", () => {
    const style = button.dataset.hatStyle;
    if (!isHatStyle(style)) {
      return;
    }
    applyAppearance({ ...characterAppearance, hat: style }, hatOption(style).name);
  });
}
for (const button of hairButtons) {
  button.addEventListener("click", () => {
    const hair = button.dataset.hairStyle;
    if (isHairStyle(hair)) { applyAppearance({ ...characterAppearance, hair }, `${button.textContent} hair`); }
  });
}
for (const button of hairColorButtons) {
  button.addEventListener("click", () => {
    const hairColor = button.dataset.hairColor;
    if (isHairColor(hairColor)) { applyAppearance({ ...characterAppearance, hairColor }, `${button.title} hair`); }
  });
}
for (const button of facialHairButtons) {
  button.addEventListener("click", () => {
    const facialHair = button.dataset.facialHair;
    if (isFacialHairStyle(facialHair)) { applyAppearance({ ...characterAppearance, facialHair }, button.textContent ?? facialHair); }
  });
}
for (const button of facialHairColorButtons) {
  button.addEventListener("click", () => {
    const facialHairColor = button.dataset.facialHairColor;
    if (isFacialHairColor(facialHairColor)) { applyAppearance({ ...characterAppearance, facialHairColor }, `${button.title} brows and beard`); }
  });
}
faceCloseUpButton.addEventListener("click", () => {
  previewCloseUp = !previewCloseUp;
  faceCloseUpButton.setAttribute("aria-pressed", String(previewCloseUp));
  layoutPreview();
});

// The creator's groups (#1374): one tab per group of the shared layout, each with its hint and framing.
const creatorTabs = [...document.querySelectorAll<HTMLButtonElement>("[data-creator-tab]")];
const creatorPanels = [...document.querySelectorAll<HTMLElement>("[data-creator-group]")];
const creatorHint = requireElement<HTMLElement>("#creator-hint");
const creatorRandom = requireElement<HTMLButtonElement>("#creator-random");
const creatorUndo = requireElement<HTMLButtonElement>("#creator-undo");
let creatorGroup = "body";

/** Opens creator group `group`: its tab, its controls and its framing (the face groups close up on the head). */
function showCreatorGroup(group: string): void {
  creatorGroup = group;
  for (const tab of creatorTabs) {
    const selected = tab.dataset.creatorTab === group;
    tab.classList.toggle("is-selected", selected);
    tab.setAttribute("aria-selected", String(selected));
  }
  for (const panel of creatorPanels) { panel.hidden = panel.dataset.creatorGroup !== group; }
  const card = creatorLayout?.groups.find((entry) => entry.id === group);
  if (!card) { return; }
  creatorHint.textContent = card.hint;
  const closeUp = card.framing === "face";
  if (closeUp !== previewCloseUp) {
    previewCloseUp = closeUp;
    faceCloseUpButton.setAttribute("aria-pressed", String(closeUp));
    layoutPreview();
  }
}

/** Takes the tabs' labels from the shared layout once the WASM module has loaded. */
function syncCreatorTabs(): void {
  try {
    creatorLayout ??= creatorModel();
  } catch {
    return;
  }
  for (const tab of creatorTabs) {
    const card = creatorLayout.groups.find((entry) => entry.id === tab.dataset.creatorTab);
    if (card) { tab.textContent = card.label; }
  }
  showCreatorGroup(creatorGroup);
}
for (const tab of creatorTabs) {
  tab.addEventListener("click", () => showCreatorGroup(tab.dataset.creatorTab ?? "body"));
}

function openLook(): void {
  openedLook = { appearance: { ...characterAppearance }, physique: physique?.editor.savedValues ?? null };
}

/** Randomize needs the loaded body's options; Undo changes a look that differs from the opened one. */
function syncCreatorActions(): void {
  const options = appearanceOptions(previewCharacter().sex);
  creatorRandom.disabled = !options?.random;
  // The body's own options arrive after its Ranger figure's: mark what it offers once they do.
  const offered = JSON.stringify([previewCharacter().sex, options?.hair, options?.facialHair, options?.headwear]);
  if (offered !== offeredOptions) {
    offeredOptions = offered;
    syncAppearanceButtons();
  }
  const values = physique?.editor.values;
  creatorUndo.disabled = !openedLook || (JSON.stringify(openedLook.appearance) === JSON.stringify(characterAppearance)
    && (!openedLook.physique || !values || openedLook.physique.every((value, index) => value === values[index])));
}
creatorRandom.addEventListener("click", () => {
  const random = appearanceOptions(previewCharacter().sex)?.random;
  if (!random) { return; }
  // The shared random look, only what this body offers; the viewer's headwear stays.
  const look = random(Math.floor(Math.random() * 0x1_0000_0000));
  applyAppearance({
    ...characterAppearance,
    hair: look.hair as CharacterAppearance["hair"],
    hairColor: look.hairColor as CharacterAppearance["hairColor"],
    face: look.face,
    facialHair: look.facialHair as CharacterAppearance["facialHair"],
    facialHairColor: look.facialHairColor as CharacterAppearance["facialHairColor"],
    detail: look.detail,
  }, "Random look");
  physique?.editor.commit(look.physique);
});
creatorUndo.addEventListener("click", () => {
  if (!openedLook) { return; }
  applyAppearance({ ...openedLook.appearance }, "Undo changes");
  if (openedLook.physique) { physique?.editor.commit(openedLook.physique); }
});
enterWorldButton.addEventListener("click", () => void enterWorld());
/**
 * The game menu (#636, Atlas 5.2.i636-3): Escape opens it when no panel is open, and so does the
 * browser taking Pointer Lock away. It ends any held gesture without firing and holds Resume,
 * Settings and the return to characters.
 */
function openGameMenu(): void {
  if (entryState.phase !== "world" || gameMenu.open || settingsOpen) {
    return;
  }
  controls.retire("gameMenuOpened");
  worldView?.cancelPointer();
  labelGameMenu(arenaEntry.selected ? "battle-royale" : "world", {
    resume: requireElement<HTMLButtonElement>("#game-menu-resume"),
    settings: requireElement<HTMLButtonElement>("#game-menu-settings"),
    leave: returnButton,
  });
  gameMenu.showModal();
  requireElement<HTMLButtonElement>("#game-menu-resume").focus();
}

gameMenu.addEventListener("close", () => {
  controls.retire("gameMenuClosed");
  lastTime = performance.now();
});
requireElement<HTMLButtonElement>("#game-menu-toggle").addEventListener("click", openGameMenu);
requireElement<HTMLButtonElement>("#game-menu-resume").addEventListener("click", () => {
  gameMenu.close();
  canvas.focus({ preventScroll: true });
  // The browser may refuse a lock right after its Escape; the next world click retries.
  worldView.recapture();
});
requireElement<HTMLButtonElement>("#game-menu-settings").addEventListener("click", () => {
  gameMenu.close();
  requireElement<HTMLButtonElement>("#world-settings").click();
});
returnButton.addEventListener("click", () => {
  gameMenu.close();
  returnToCharacters();
});
scenarioReset.addEventListener("click", () => void resetScenario());
window.addEventListener("keydown", (event) => {
  if (resettableWorld() && event.key === "F9" && !event.repeat) {
    event.preventDefault();
    void resetScenario();
  }
  const labSource = actionLab && scenarioWorld && activeWorld === scenarioWorld.world ? scenarioWorld.source : null;
  if (labSource && (event.key === "F7" || event.key === "F8") && !event.repeat) {
    event.preventDefault();
    if (event.key === "F7") { labSource.setPaused(!labSource.paused); } else { labSource.step(); }
  }
  // Dev builds: F4 draws every unit's authoritative body over its model (#39).
  if (import.meta.env.DEV && event.key === "F4" && !event.repeat) {
    event.preventDefault();
    worldView.setBodyOverlay(!worldView.bodyOverlay);
  }
});
createCharacterButton.addEventListener("click", openCharacterCreation);
for (const button of cancelCreationButtons) {
  button.addEventListener("click", cancelCharacterCreation);
}
creationName.addEventListener("input", syncCreationDraft);
creationBack.addEventListener("click", retreatCreation);
creationDiscardConfirm.addEventListener("click", cancelCharacterCreation);
creationDiscardStay.addEventListener("click", () => askDiscard(false));
// A physical key press hands the name back to the keyboard: the on-screen one hides until the pad is used again.
window.addEventListener("keydown", () => {
  if (!padInUse) { return; }
  padInUse = false;
  syncNameKeyboard();
}, { capture: true });
creationNext.addEventListener("click", advanceCreation);
for (const input of [...classInputs, ...sexInputs]) {
  input.addEventListener("change", syncCreationDraft);
  // A radio never submits its form: Enter on a class or sex continues, as it does on the name (#1331).
  input.addEventListener("keydown", (event) => {
    if (event.key !== "Enter" || event.repeat || event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) { return; }
    event.preventDefault();
    advanceCreation();
  });
}
creationForm.addEventListener("submit", (event) => {
  event.preventDefault();
  if (creationStep < CREATION_STAGES.length - 1) { advanceCreation(); }
  else { finishCharacterCreation(); }
});
// Free look uses Pointer Lock after clicking the world; focus releases it for the UI.
canvas.addEventListener("pointerdown", (event) => {
  if (entryState.phase !== "world") {
    return;
  }
  canvas.focus();
  worldView.pointerDown(event);
});
canvas.addEventListener("pointermove", (event) => worldView?.pointerMove(event));
for (const name of ["pointerup", "pointercancel", "lostpointercapture"] as const) {
  canvas.addEventListener(name, (event) => worldView?.pointerEnd(event));
}
document.addEventListener("pointerlockchange", () => worldView?.pointerLockChanged());
canvas.addEventListener("contextmenu", (event) => {
  if (entryState.phase === "world") {
    event.preventDefault();
  }
});
canvas.addEventListener("wheel", (event) => {
  if (entryState.phase !== "world") {
    return;
  }
  event.preventDefault();
  worldView.wheel(event);
}, { passive: false });

// One input path: keyboard and gamepad resolve to semantic actions through input-bindings.
// Movement is sampled from held actions each frame; one-shot actions are intents the zone decides.
function runAction(action: GameAction): void {
  if (arenaEntry.selected && (action === "ui.toggleBags" || action === "ui.toggleVendor" || action === "ui.toggleWorldMap" ||
    action === "ui.toggleQuestLog" || action === "ui.talk" || action === "player.releaseSpirit")) {
    return;
  }
  switch (action) {
    case "move.forward":
    case "move.back":
    case "move.strafeLeft":
    case "move.strafeRight":
    case "move.descend":
      return;
    case "move.jump":
      // The outbox sends one Jump per counted press; the zone decides whether it lifts off.
      jumps += 1;
      return;
    case "move.roll":
      // Likewise one Roll per counted press (#516); the zone decides whether the roll starts.
      rolls += 1;
      return;
    case "target.next":
      worldView.queueIntent((projection) => {
        const target = nextTabTarget(projection);
        return target ? { kind: "select-target", target } : null;
      });
      return;
    case "combat.toggleWeapon":
      worldView.toggleWeapon();
      return;
    case "combat.swing":
      worldView.swing();
      return;
    case "ability.slot1":
    case "ability.slot2":
    case "ability.slot3":
    case "ability.slot4":
    case "ability.slot5":
    case "ability.slot6":
    case "ability.slot7":
    case "ability.slot8":
    case "ability.slot9":
    case "ability.slot10":
    case "ability.slot11":
    case "ability.slot12":
    case "ability.slot13":
    case "ability.slot14":
    case "ability.slot15":
    case "ability.slot16":
    case "ability.slot17":
    case "ability.slot18":
    case "ability.slot19":
    case "ability.slot20": {
      worldView.pressSlot(Number(action.slice("ability.slot".length)));
      return;
    }
    case "combat.cancelCast":
      worldView.queueIntent(cancelCast);
      return;
    case "minions.attack":
    case "minions.defend":
    case "minions.follow":
    case "minions.retreat": {
      const order = action.slice("minions.".length) as MinionAction;
      worldView.queueIntent((projection) => minionCommand(order, projection));
      return;
    }
    case "player.releaseSpirit":
      worldView.queueIntent((projection) => (projection.viewer.dead ? { kind: "release-spirit" } : null));
      return;
    case "ui.toggleBags":
      worldView.toggleBags();
      return;
    case "ui.toggleCharacter":
      worldView.toggleCharacter();
      return;
    case "ui.toggleVendor":
      worldView.toggleVendor();
      return;
    case "ui.talk":
      worldView.interact();
      return;
    case "ui.toggleWorldMap":
      worldView.toggleWorldMap();
      return;
    case "ui.toggleQuestLog":
      worldView.toggleQuestLog();
      return;
    case "ui.openChat":
      worldView.openChat();
      return;
    case "ui.closePanel":
      if (!worldView.closeWorldMap() && !worldView.closeLoot() && !worldView.closeVendor() && !worldView.closeQuestDialog()
        && !worldView.closeQuestLog() && !worldView.closeCharacter()) {
        worldView.closeBags();
      }
      return;
    case "ui.gameMenu":
      openGameMenu();
      return;
    case "ui.leaveWorld":
      // The touch menu's direct route; the keyboard reaches it through the game menu (#636).
      returnToCharacters();
      return;
    case "ui.toggleDebug":
      worldView.toggleOverlay();
      return;
    case "ui.enterWorld":
      void enterWorld();
      return;
    case "ui.cancelCreation":
      if (joining) {
        // Cancelling rejects the pending join, which says so under Enter World.
        joining.source.leave();
      } else {
        cancelCharacterCreation();
      }
      return;
    case "ui.previousCharacter":
    case "ui.nextCharacter":
      stepCharacter(action === "ui.nextCharacter" ? 1 : -1);
      return;
    case "ui.previousOption":
    case "ui.nextOption":
      if (!discardAsked) { stepCreationChoice(action === "ui.nextOption" ? 1 : -1); }
      return;
    case "ui.creationContinue":
      if (discardAsked) { cancelCharacterCreation(); return; }
      if (creationStep < CREATION_STAGES.length - 1) { advanceCreation(); } else { finishCharacterCreation(); }
      return;
    case "ui.creationBack":
      if (joining) {
        joining.source.leave();
      } else if (discardAsked) {
        askDiscard(false);
      } else if (creationStep > 0) {
        retreatCreation();
      } else {
        // B on the first step asks before discarding the draft (#1331); Escape still cancels outright.
        askDiscard(true);
      }
      return;
    case "ui.keyUp":
    case "ui.keyDown":
    case "ui.keyLeft":
    case "ui.keyRight":
      nameKeyboard.move(action === "ui.keyLeft" ? -1 : action === "ui.keyRight" ? 1 : 0, action === "ui.keyUp" ? -1 : action === "ui.keyDown" ? 1 : 0);
      nameKeyboardView.render();
      return;
    case "ui.keyPress":
      pressNameKey();
      return;
    case "ui.keyDelete":
      deleteNameKey();
      return;
    case "ui.toggleAppearance":
    case "ui.creationAppearance":
      togglePadPanel(appearanceToggle, appearancePanel);
      return;
    case "ui.toggleEquipment":
      togglePadPanel(equipmentToggle, equipmentPanel);
      return;
    case "ui.panelPrevious":
    case "ui.panelNext":
      stepPadControl(action === "ui.panelNext" ? 1 : -1);
      return;
    case "ui.panelLess":
    case "ui.panelMore":
      adjustPadControl(action === "ui.panelMore" ? 1 : -1);
      return;
    case "ui.panelPress":
      pressPadControl();
      return;
    case "ui.panelClose":
      closePadPanel();
      return;
    case "ui.keyDone":
      finishCharacterCreation();
      return;
  }
}
/**
 * A pressed ability slot's release (#414): the zone reads it only for an experimental graph's
 * hold-to-charge and chord triggers. Every retirement (blur, Settings, a panel, profile or screen
 * change) is sent as retired, so a held charge never acts on it.
 */
function runRelease(action: ReleasedAction, phase: Exclude<HoldPhase, "press">): void {
  if (entryState.phase !== "world") {
    return;
  }
  const slot = Number(action.slice("ability.slot".length));
  // A held power shot fires on its deliberate release, ahead of the release report (#607).
  worldView?.releaseSlot(slot, phase === "cancel");
  const catalog = world?.catalog;
  worldView.queueIntent((projection) => {
    const use = catalog ? useAbilitySlot(slot, projection, catalog) : null;
    return use?.kind === "use-ability" ? { kind: "release-ability", ability: use.ability, retired: phase === "cancel" } : null;
  });
}
/**
 * Held gestures. The shield guard (#156) is raised while its key is held and lowered by release or
 * any retirement. The held directed Heroic Strike (#154): press starts aiming, a deliberate release in the open
 * world sends one strike, and every retirement (blur, Settings, profile or screen change) or an
 * open panel cancels it without a strike.
 */
function runHold(action: HeldAction, phase: HoldPhase): void {
  switch (action) {
    case "combat.directedStrike":
      if (entryState.phase !== "world" || settingsOpen || worldView.panelOpen || phase === "cancel") {
        worldView?.cancelDirectedStrike();
      } else if (phase === "press") {
        worldView.beginDirectedStrike();
      } else {
        worldView.releaseDirectedStrike();
      }
      return;
    case "combat.guard":
      // Release and every retirement lower the guard; only a press in the open world raises it.
      if (phase === "press" && entryState.phase === "world" && !settingsOpen && !worldView.panelOpen) {
        worldView.beginGuard();
      } else {
        worldView?.endGuard();
      }
      return;
    case "wheel.fixed":
    case "wheel.context": {
      // Radial wheels (#653): a press in the open world opens one; a release flicks, keeps a tapped
      // wheel open, or cancels; every retirement cancels without an action.
      const open = entryState.phase === "world" && !settingsOpen && !worldView.panelOpen;
      if (phase === "press") {
        if (open) { worldView.pressWheel(action === "wheel.fixed" ? "fixed" : "context"); }
      } else {
        worldView?.releaseWheel(phase === "cancel" || !open);
      }
      return;
    }
  }
}

/**
 * A wheel's chosen action (#653), by the semantic id its own key has: it runs exactly as that key
 * would (a slot is used at once, as an action-bar click), and the zone validates the command.
 */
function runWheelAction(id: string): void {
  if (id === "target.clear") {
    worldView.queueIntent(() => ({ kind: "select-target", target: null }));
  } else if (id.startsWith("emote.")) {
    const emote = id.slice("emote.".length) as "wave" | "bow" | "cheer" | "laugh" | "point";
    worldView.queueIntent(() => ({ kind: "emote", emote }));
  } else if (id.startsWith("ability.slot")) {
    worldView.useSlot(Number(id.slice("ability.slot".length)));
  } else if ((GAME_ACTIONS as readonly string[]).includes(id)) {
    runAction(id as GameAction);
  }
}
controls.attach({ window, document });
// A mouse click leaves focus on a HUD or panel button (or a panel moves it to its close button),
// which would then own Space, Tab and Enter: Space re-pressed the button instead of jumping.
// After a mouse click in the world, focus on a button returns to the world; text fields (chat,
// quantities) keep it, and keyboard activation (detail 0) keeps normal keyboard navigation.
document.addEventListener("click", (event) => {
  if (entryState.phase !== "world" || event.detail === 0 || settingsPanel.open) {
    return;
  }
  const active = document.activeElement;
  if (active instanceof Element && active.closest("button, summary, a") && !active.closest("dialog")) {
    canvas.focus({ preventScroll: true });
  }
});
window.addEventListener("blur", () => {
  worldView?.cancelPointer();
  touchControls.reset();
});
document.addEventListener("visibilitychange", () => {
  if (document.hidden) {
    worldView?.cancelPointer();
    touchControls.reset();
  }
});
window.addEventListener("resize", resize);
window.addEventListener("storage", (event) => {
  if (event.key !== characterRosterStorageKey() || !rosterStorageHealthy || creationDraft) {
    return;
  }
  try {
    const currentId = selectedCharacterId();
    const created = loadCreatedCharacters(window.localStorage);
    const next = [PREVIEW_CHARACTER, ...created];
    if (!next.some((character) => character.id === currentId)) {
      return;
    }
    characters = next;
    renderRoster();
  } catch {
    rosterStorageHealthy = false;
    rosterStatus.textContent = "Saved local roster became invalid; current in-memory characters were retained.";
  }
});
characterSelect.addEventListener("scroll", layoutPreview, { passive: true });
new ResizeObserver(layoutPreview).observe(previewSurface);

resize();
requestAnimationFrame(frame);
if (online.kind === "online") {
  onlineToggle.hidden = false;
  playOnlineInput.checked = online.preferred;
  onlineServerLabel.textContent = online.server.label;
}
playOnlineInput.addEventListener("change", () => {
  worldFailure = null;
  syncPhysiqueAvailability();
  updateEntryButton();
});
window.addEventListener("pagehide", () => {
  // Commit the local character before the page goes; its lease stays until a newer tab supersedes it.
  if (world && activeWorld === world) {
    try {
      world.source.persist();
    } catch (error) {
      console.error(error);
    }
  }
});
/** The selected character's look, so its figure and items lead the download (#979); none if it cannot be read yet. */
function prefetchLook(): ViewerLook | undefined {
  try {
    return viewerLook(true);
  } catch (error) {
    console.info("The selected look is not known yet; the default figure loads first.", error);
    return undefined;
  }
}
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
  localCharacters = characters;
  installPhysiqueEditor();
  renderRoster();
  worldView?.prefetchPlayer(importedRestClip, prefetchLook());
  backendDecided = true;
  // The WebGPU module can render and edit the stored look while the world module is still unloaded.
  if (picker) { await figureFirst; }
  return loadLocalWorld(characters, figureFirst, (nature, content) => selectionGpu()?.seedWorldData(nature, content));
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
    if (physique) view.prefetchPlayer(importedRestClip, prefetchLook());
    return view;
  },
  webgl2Only: scenario !== null,
  current: () => ({ world: activeWorld ?? practiceWorld?.world ?? arenaWorld?.world ?? world, entered: activeWorld !== null }),
  expectedEntry: () => {
    const characters = localCharacters;
    if (!world || chosenWorld() !== world || !characters || !selectedEntry()) { return null; }
    const character = selectedCharacter();
    const choice = classChoiceCodes(character);
    const saved = savedAppearance(character);
    const pending = pendingPhysique(character.id);
    const key = JSON.stringify([character.id, choice, characterAppearance.hat, saved, pending]);
    return { key, headwear: characterAppearance.hat, projection: () => entryProjection(characters, character.id, choice.classId, choice.sex,
      saved ? lookBytes(saved, pending) ?? undefined : undefined, pending ? Uint16Array.from(pending) : undefined) };
  },
  input: worldInput,
  changed: updateEntryButton,
}, window.location.search);
void graphics.started.then(async () => {
  if (!selectionGpu()) { await ensureWorldView(); enableWebGl(); }
  else if (appliedPreferences) applyPreferences(appliedPreferences);
  applySuggestedQuality();
  return loadPageWorld();
}).then((loaded) => {
  worldView?.load(loaded);

  // Combat sounds (#447) load beside the world; until then, and without them, play is silent.
  if (worldView) startWorldSound();
  markStartup("view-loaded");
  world = loaded;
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
  refreshSelectionPresentation();
  renderRoster();
  markStartup("picker-ready");
  onlineWorld = online.kind === "online" ? createOnlineWorld(loaded, online.server) : null;
  arenaEntry.ready(loaded.catalog);
  modeTabs.ready();
  refreshArenaWorld();
  if (scenario) {
    try {
      scenarioWorld = createScenarioWorld(loaded, scenario);
      mountActionLab(loaded, scenario, scenarioWorld.source);
    } catch (error) {
      worldLoadError = `Review scenario ${scenario.name}: ${errorMessage(error)}`;
    }
    updateEntryButton();
  }
}, (error: unknown) => {
  worldLoadError = errorMessage(error);
  updateEntryButton();
});
