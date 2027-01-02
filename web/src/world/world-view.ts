import { presentedCombat } from "./own-body-prediction";
import { loadGraph } from "../load-graph/load-graph";
import * as THREE from "three";
import type {
  Matrix4Values,
  RendererCamera,
  RendererEnvironment,
  RendererInstanceBatch,
  RendererSceneNode,
  RendererWorkObservations,
  ThreeSceneRenderer,
} from "@moritzbrantner/three-d-renderer";
import { entityKey, type EntityRef } from "../entity-ref";
import { ProjectionDecoder, ingestedProjection, viewerIndex, type ProjectionView, type UnitRecords } from "../replication";
import { DebugOverlay, FrameRate } from "./debug-overlay";
import { ENVIRONMENT, environmentAt } from "./environment";
import { wasm } from "../wasm";
import { Minimap, type MinimapElements, type MinimapUnit } from "./minimap";
import { panelViews, type MinimapDotClass } from "./units/panel-views";
import { MinimapPresenter } from "./minimap-presenter";
import { Exploration, minimapExploration } from "./exploration";
import type { MapSelf, WorldMap } from "./world-map";
import { MovementOutbox } from "./movement-outbox";
import {
  IDLE_INTENT,
  OrbitCamera,
  clearSightLine,
  type CameraView,
  type Vec3,
} from "./orbit-camera";
import type { SceneryFrame, SceneryScene } from "./scenery-nodes";
import { markStartup } from "../startup-marks";
import { GRASS_TILES_PER_ROUND, type DerivedParts, type EntryPreview } from "./entry-prebuild";
import { FrameStages, PanelGate, RootRegistry, emptyFrameWork, fixedRootEntry, rootEntry } from "./frame-stages";
import type { GreyhavenLighting } from "./lighting";
import { PREPARE_STEP_MS } from "./paced-links";
import type { PacedLinkWork } from "./paced-links";
import type { GpuWorld, GpuWorldState } from "./gpu-world";
import { HitboxOverlay } from "./hitbox-overlay";
import { StickFigures } from "./stick-figures";
import { earlierFightCommand } from "./fresh-fight";
import { FreshFighters } from "./fresh-fighters";
import type { HitboxView, ModelMotions } from "../generated/mmorpg-wasm/mmorpg_wasm.js";
import { KitEffects } from "./kit-effects";
import { SpellEffects } from "./spell-effects";
import { KitPieces } from "./kit-pieces";
import { presentationAssets } from "./presentation-assets";
import { RaidSmoke } from "./raid-smoke";
import { AmbientLife } from "./ambient-life";
import { WeatherEffects } from "./weather";
import { type RaidSiteSpots, raidSiteAt } from "./raid-aid";
import { importedRestClip } from "./wasm-runtime";
import type { RaidPrepSpots } from "./raid-prep";
import { RaidSigns } from "./raid-signs";
import { useBundleKtx2Loader } from "./static-bundle";
import { setFoliageLook, setPlantFoliage } from "./instanced-levels";
import { SkyLayer } from "./sky";
import { SharedUnits, type AnimationBlend, type ImportedModelKind, type ImportedRequest, type Loadout, type ViewerAnimation, type ViewerLook } from "./unit-presenter";

import { BagsPanel, type BagsElements } from "./units/bags-panel";
import { CharacterPane, type CharacterElements } from "./units/character-pane";
import type { GraphicsPreferences, NameplateMode, WorldDetail } from "../settings/preferences";
import { ClassHud } from "./units/class-hud";
import { CombatHud } from "./units/combat-hud";
import { LootPanel, type LootElements } from "./units/loot-panel";
import { WaystonePanel, type WaystoneElements } from "./units/waystone-panel";
import { VendorPanel, type VendorElements } from "./units/vendor-panel";
import { QuestPanel, type MarkerPoint, type QuestElements } from "./units/quest-panel";
import type { PartyRequestInput } from "../generated/mmorpg-wasm/mmorpg_wasm.js";
import { ChatFrame, type ChatElements } from "./units/chat-frame";
import { DepthsLootPanel, type DepthsLootElements } from "./units/depths-loot-panel";
import { PartyFrame, type PartyElements } from "./units/party-frame";
import { nearestAnimal, projectedUnit, type ProjectedUnit } from "./units/projected-units";
import { ProgressionHud } from "./units/progression-hud";
import { WorldViewLifecycle } from "./world-view-lifecycle";
import { WorldInteraction, type Intent, type WorldInput } from "./world-interaction";
import type { InteractPrompt } from "../generated/mmorpg-wasm/mmorpg_wasm.js";
import { WorldPicking } from "./units/world-picking";
import { carriedItems, QuaterniusUnits, type FaceFeature, type Hair, type Headwear } from "./units/quaternius-units";
import { interpolated, type WorldSource, type ZoneWorld } from "./world-source";
import { topDownHeight } from "./sandbox-playback";
import type { AudioPreferences, WorldSound } from "./world-sound";
import { profileFacts, profilePhase, profiling } from "./frame-profile";
import { NameplateLayer } from "./units/nameplates";

/** No Interact cue (#1649): nothing to ring. */
const NO_CUE: readonly number[] = [];

/**
 * A played-back sandbox fight's free camera (#1784): orbit the viewer (`follow`) or `unit`, hold a `detached` point the
 * movement keys fly, or look `top-down` on `unit` (or the viewer).
 */
export type ReviewCamera = { mode: "follow" | "unit" | "detached" | "top-down"; unit: EntityRef | null };

export type WorldViewElements = {
  canvas: HTMLCanvasElement;
  sky: HTMLElement;
  minimap: MinimapElements;
  /** The world map's host (M). */
  worldMap: HTMLElement;
  overlay: HTMLElement;
  areaName: HTMLElement;
  /** The viewer's health and target line. */
  unitStatus: HTMLElement;
  /** The latest combat feedback line. */
  combatFeedback: HTMLElement;
  experienceBar: HTMLProgressElement;
  experienceStatus: HTMLElement;
  progressionFeedback: HTMLElement;
  bags: BagsElements;
  character: CharacterElements;
  loot: LootElements;
  waystone: WaystoneElements;
  vendor: VendorElements;
  quests: QuestElements;
  /** The overhead nameplates' layer (#1651). */
  nameplates: HTMLElement;
  depthsLoot: DepthsLootElements;
  party: PartyElements;
  chat: ChatElements;
  /** Action bar, unit frames, cast bars and combat text. */
  classHud: HTMLElement;
};

/** Outside every named area the HUD names the zone itself. */
const ZONE_NAME = "Greyhaven Vale";
/** The time a world frame spends making new unit figures before the rest wait for later frames (#1919). */
const UNIT_CREATE_BUDGET_MS = 8;
/**
 * The time a prebuild slice spends making the expected entry's hidden figures (#1919), at least one: all of them in one
 * slice took half a second.
 */
const WARM_FIGURE_BUDGET_MS = 25;
/** How the warm figures dress the viewer (`QuaterniusUnits.update`'s viewer). */
type WarmViewer = Parameters<QuaterniusUnits["update"]>[1];
/**
 * The selection turntable's class weapons, as the shared presenter's `Loadout::of_class`; the
 * Rogue's follows `imported::ROGUE_LOADOUT` (two daggers, #603).
 */
const CLASS_LOADOUTS: Readonly<Record<NonNullable<ViewerLook["classId"]>, Loadout>> = {
  warden: "sword-and-shield", ranger: "bow-and-quiver", arcanist: "staff.crystal-and-tome", necromancer: "staff.bone",
  rogue: "dagger.twin", cleric: "mace.flanged", druid: "staff.gnarled",
};
/** Quest markers float this far above an NPC's feet (metres). */
const MARKER_HEIGHT_METRES = 2.3;

/** Debug-only camera poses for screenshots; they never touch the simulation. */
export const DEBUG_VIEWPOINTS: Readonly<Record<string, { eye: Vec3; target: Vec3 }>> = {
  hub: { eye: [5, 8.5, 31], target: [-14, 3, 4] },
  grass: { eye: [-23, 16, 29], target: [-23, 0, 11] },
  relief: { eye: [20, 8, 39], target: [0, 0, 18] },
  woods: { eye: [-41, 18, 16], target: [-69, 14, 0] },
  // The Redbrand quarry from its western approach, through the gateway (#1195).
  hollow: { eye: [-52, 28, -100], target: [0, 14, -113] },
  farm: { eye: [46, 12, 16], target: [72, 3, 40] },
  // Stillwater moved west in #644; keep this pose matched to native ground shots/profiling.
  lake: { eye: [-56, 33, -39], target: [-87, 11, -53] },
  vale: { eye: [0, 70, 95], target: [0, 0, -10] },
};

/** A debug map view of one XZ rectangle in metres (`mmorpg-world-studio capture`). */
type PlanView = { minX: number; minZ: number; maxX: number; maxZ: number; groundOnly?: boolean };
/** Above every terrain height and structure, and well inside the plan's depth range. */
const PLAN_EYE_HEIGHT_METRES = 200;
const PLAN_DEPTH_METRES = 400;
/** Reported to the level-of-detail selection in a map view, so it always picks the finest level. */
const PLAN_DETAIL_FOV_DEGREES = 0.5;

/** Straight down over the middle of `plan`: three's `lookAt` puts +X right and +Z down the image. */
function planPose(plan: PlanView): { eye: Vec3; target: Vec3 } {
  const x = (plan.minX + plan.maxX) / 2;
  const z = (plan.minZ + plan.maxZ) / 2;
  return { eye: [x, PLAN_EYE_HEIGHT_METRES, z], target: [x, 0, z] };
}

/** Replaces the camera's projection with an orthographic one exactly covering `plan`. */
function applyPlanProjection(camera: THREE.PerspectiveCamera, plan: PlanView): void {
  const halfWidth = (plan.maxX - plan.minX) / 2;
  const halfHeight = (plan.maxZ - plan.minZ) / 2;
  camera.fov = PLAN_DETAIL_FOV_DEGREES;
  camera.projectionMatrix.makeOrthographic(-halfWidth, halfWidth, halfHeight, -halfHeight, 1, PLAN_DEPTH_METRES);
  camera.projectionMatrixInverse.copy(camera.projectionMatrix).invert();
}

export function webGpuProjection(source: THREE.PerspectiveCamera): Matrix4Values {
  const gl = source.projectionMatrix.elements;
  const gpu = [...gl];
  for (const index of [2, 6, 10, 14]) {
    const z = gl[index];
    const w = gl[index + 1];
    if (z === undefined || w === undefined) {
      throw new Error("Incomplete projection matrix");
    }
    gpu[index] = (z + w) / 2;
  }
  return gpu as Matrix4Values;
}

const NO_DRESSED = new Uint32Array();

/** The viewer's feet XZ in a projection. */
function entitiesSelf(projection: ProjectionView): [number, number] | null {
  const self = viewerIndex(projection);
  return self >= 0 ? [projection.units.x(self), projection.units.z(self)] : null;
}

/** The viewer's presented unit this frame: the camera's focus and its feet, metres. */
type FrameSelf = { focus: Vec3; x: number; feetY: number; z: number; facing: number };

/** One world frame's shared state (#1060): one object reused every frame; each stage fills what later stages read. */
class WorldFrame {
  combatOverlay: Float64Array | undefined;
  stopped = false;
  world!: ZoneWorld;
  input!: WorldInput;
  look!: ViewerLook;
  deltaSeconds = 0;
  now = 0;
  scene!: SceneryScene;
  sceneryFrame!: SceneryFrame;
  received: readonly ProjectionView[] = [];
  connected = false;
  projection!: ProjectionView;
  /** The zone tick whose hour lights the frame. */
  tick = 0n;
  animate = false;
  presented!: ReturnType<SharedUnits["frame"]>;
  ownBody: Float64Array | null = null;
  /** Each presented unit's feet by entity key; cleared and refilled every frame. */
  readonly anchors = new Map<string, { x: number; feetY: number; z: number }>();
  others: MinimapUnit[] = [];
  self!: FrameSelf;
  unitNodes: readonly RendererSceneNode[] = [];
  effectNodes: readonly RendererSceneNode[] = [];
  view!: CameraView;
  sceneFrame!: ReturnType<SceneryFrame["nodes"]>;
  nodes: RendererSceneNode[] = [];
  batchedNodes = 0;
  camera!: RendererCamera;
  environment!: RendererEnvironment;
  dayFraction = 0;
}

const NO_NODES: readonly RendererSceneNode[] = [];
const NO_KICK = [0, 0, 0] as const;
/** How fast a played-back fight's detached camera flies under the movement keys, in metres a second (#1784). */
const DETACHED_SPEED = 6;
/** What the page's scenery stage lists while the WebGPU world draws (#1382): nothing. */
const NO_SCENE_FRAME: ReturnType<SceneryFrame["nodes"]> = { nodes: [], instanceBatches: [], visibleBatches: 0, shown: new Uint8Array() };
/** `weatherAt`'s numbers under a clear sky. */
const NO_WEATHER = new Float32Array();
/** How long the WebGPU world may take to upload an entered zone before entry fails: a minute. */
const GPU_UPLOAD_TIMEOUT_MS = 60_000;
function appendAll<T>(into: T[], from: readonly T[]): void {
  for (let index = 0; index < from.length; index += 1) { into.push(from[index]!); }
}

/** The selection turntable's unit id among the presented models. */
const SELECTION_PREVIEW = "selection-preview";

function sameRoots(roots: readonly THREE.Object3D[], submitted: ReadonlySet<THREE.Object3D>): boolean {
  if (roots.length !== submitted.size) { return false; }
  for (const root of roots) {
    if (!submitted.has(root)) { return false; }
  }
  return true;
}

/** A loaded model as every presenter is told of it: its kind, clip lengths and motion data. */
type ReadyModel = [ImportedModelKind, [string, number][], ModelMotions | null];

/**
 * The in-world presentation: static scenery, animated units, the orbit
 * camera and its input, the CSS sky, the minimap and the F3 overlay. It reads
 * decoded player-scoped projections from the world source and sends intent
 * through the movement outbox; it owns no gameplay rules.
 */
export class WorldView {
  readonly #renderer: ThreeSceneRenderer;
  readonly #camera: THREE.PerspectiveCamera;
  readonly #elements: WorldViewElements;
  readonly #reducedMotion: MediaQueryList;
  /** The player's motion preference; `system` follows `prefers-reduced-motion`. */
  #motion: "system" | "reduce" | "full" = "system";
  readonly #overlay: DebugOverlay;
  readonly #frameRate = new FrameRate();
  readonly #sky: SkyLayer;
  /** Imported unit models (Atlas 6.3.6/6.3.7), skinned once loaded; the shared presenter picks their clips. */
  readonly #models = new QuaterniusUnits((kind) => this.#restClip(kind));
  /** The look the selection screen last named (#979), whose loading the selection screen's background art waits for (#1459). */
  #selectionLook: ViewerLook | null = null;
  /** The body and class the selection turntable last posed (#1459). */
  #previewWho = "";
  #worldDetail: WorldDetail = "medium";
  /** The graphics preset's level-of-detail bias (#1383) for the trees, rocks and building kits; never the climbing grips or gathering nodes, which are gameplay cues. */
  #lodBias = 1;
  #textureAnisotropy = 1;
  /** The last graphics settings, which a WebGPU world handed over later takes too. */
  #graphics: GraphicsPreferences | null = null;
  /** The roots last submitted to the renderer. */
  #submittedRoots = new Set<THREE.Object3D>();
  /** Roots joining after the first world frame whose kit materials compiled (#1758), and those still compiling. */
  readonly #rootsCompiled = new WeakSet<THREE.Object3D>();
  readonly #rootsCompiling = new WeakSet<THREE.Object3D>();
  /** A root the running selection prebuild prepare leaves out: the turntable's figure (`#prepareEntry`). */
  #prepareWithout: THREE.Object3D | null = null;
  /** Roots the running selection prebuild prepare compiles besides the world's: the warm figures (#1812). */
  #prepareAlso: readonly THREE.Object3D[] = [];
  /**
   * A prebuild compose round is running: the static groups, the near ground and the grass fill a few at a time in rounds
   * of their own, since all three in one blocked the page for over 200 ms (#1919). A world frame fills them all at once.
   */
  #fillInTurn = false;
  /** The entry the selected character would make (`expectedEntry`), whose units the picker warms (#1812). */
  #expectedEntry: { key: string; projection(): Promise<Uint8Array> } | null = null;
  /**
   * The warm figures of the expected entry, what they were made for, the units they present and whether every one is
   * made (#1919: one prebuild slice each).
   */
  #warmUnits: { key: string; units: readonly ImportedRequest[]; viewer: WarmViewer; done: boolean } | null = null;
  /**
   * The expected entry's projection and its entry's key, made by the world-build worker (#1919); null bytes while it is
   * on its way, or after it failed.
   */
  #warmProjection: { key: string; bytes: Uint8Array | null; failed: boolean } | null = null;
  /** Authored hit/block bursts (#52) on zone-confirmed events; one permanent imported root. */
  readonly #spells = new SpellEffects();
  /** Where the viewer's held placed spell points and its radius, zone units. */
  #placing: Int32Array | null = null;
  #aim: readonly [number, number] | null = null;
  /** The hitbox debug overlay (#1311), drawn only under `?hitboxes`. */
  readonly #hitboxes = new HitboxOverlay();
  #combatGeometry = false;
  readonly #sticks = new StickFigures();
  #stickFigures = false;
  /** The same simulation sample drives the dressed body, carried items and debug view. */
  readonly #fightPlayers = new Map<number, wasm.FightParts>();
  readonly #fightFoes = new Map<number, wasm.FoeSkeleton>();
  readonly #fighters = new FreshFighters(() => wasm.fightWeapons().weapons, (key) => this.#models.equipment(key));
  /** The imported models the last frame posed (#1839): stick figures draw their carried items. */
  #imported: readonly ImportedRequest[] = [];
  #hitMarks = false;
  /** A played-back sandbox fight's free camera (#1784) and the point a detached one holds. */
  #review: (ReviewCamera & { point: Vec3 | null }) | null = null;
  /** The strike and spell effect bundles (#894), drawn where the shared presenter places them. */
  readonly #kitEffects = new KitEffects();
  /** The moving pieces of the workings kit: traps, breakables, what mages raise. */
  readonly #kitPieces = new KitPieces();
  /** Smoke over a raided barn (#530); one permanent imported root. */
  readonly #raidSmoke = new RaidSmoke();
  /** Fireflies, butterflies, dust and leaves near the camera (#1698), the WebGL 2 page's; the WebGPU world draws its own. */
  readonly #ambientLife = new AmbientLife();
  /** The zone's rain, storms, fog and closed sky (#1306), the WebGL 2 page's; the WebGPU world draws its own. */
  readonly #weather = new WeatherEffects();
  /** Review only (#1306): the weather drawn instead of the zone's, such as `rain.heavy` or `clear`. */
  #reviewWeather: string | null = null;
  /** Review only (#1698): the sun glow and ambient life are drawn. */
  #renderEffects = true;
  /** Review only (#1705): phase 1's foliage and grade hidden for before shots. */
  #foliageEffects = true;
  readonly #raidSigns = new RaidSigns();
  /** The latest projection's minimap dot classes by entity key (#1280). */
  #dots: { projection: ProjectionView | null; classes: ReadonlyMap<string, MinimapDotClass> } = { projection: null, classes: new Map() };
  /** The raided barn's roof centre and smoke span in metres, by objective (#530). */
  #raidRoof: { key: string; top: [number, number, number]; span: [number, number] } | null = null;
  /** The raid sites (#530, #1019): disturbance circles and aftermath aid task spots (#531), from the scenery. */
  #raidSites: readonly RaidSiteSpots[] = [];
  /** The night raid target's forewarning spots (#532), from the scenery. */
  #raidPrep: RaidPrepSpots | null = null;
  #restClip: (kind: ImportedModelKind) => string = () => { throw new Error("No world is loaded."); };
  /** Whether the player figure's rest clips are known (`prefetchPlayer` or a loaded world), so the stage can draw it (#1331). */
  #figureKnown = false;
  /** The selection stage's programs were prepared ahead of its figure (`#emptyStage`). */
  #stagePrepared = false;
  /** Models loaded so far with their clip lengths and motion data, replayed into each new presenter. */
  readonly #loadedModels: ReadyModel[] = [];
  /** The shared unit presenter (#184) of the current viewer. */
  #units: { viewerId: number; units: SharedUnits; pushed: ProjectionView | null; replayMarks: ProjectionView | null; residents: boolean; kitPlatforms: boolean; effectKits: boolean; workings: boolean } | null = null;
  /** Combat sounds (#447), once the bundle loaded; silent until then. */
  #sound: WorldSound | null = null;
  #audioPreferences: AudioPreferences | null = null;
  #lastCamera: RendererCamera | null = null;
  readonly #combatHud: CombatHud;
  readonly #progressionHud: ProgressionHud;
  readonly #classHud: ClassHud;
  readonly #weaponMode: HTMLButtonElement;
  /** The Interact prompt (#1649): "E — Talk to Hilda" above the action dock. */
  readonly #interactPrompt: HTMLParagraphElement;
  /** The working labels of the Interact (`ui.talk`) and weapon toggle bindings, for the prompt (#1649). */
  #interactKeys: { talk: readonly string[]; sheathe: readonly string[] } = { talk: [], sheathe: [] };
  readonly #bags: BagsPanel;
  readonly #character: CharacterPane;
  readonly #loot: LootPanel;
  readonly #waystone: WaystonePanel;
  readonly #vendor: VendorPanel;
  readonly #quests: QuestPanel;
  readonly #nameplates: NameplateLayer;
  readonly #platePoint = new THREE.Vector3();
  readonly #chat: ChatFrame;
  readonly #depthsLoot: DepthsLootPanel;
  readonly #party: PartyFrame;
  #partySource: WorldSource | null = null;
  readonly #intents: { intent: Intent; onSent: ((sequence: number | null) => void) | undefined }[] = [];
  #lastLinkConnected = true;
  #presentationTime: number | null = null;
  /** Debug only (#753): the world source is not advanced, so reference captures see one zone state. */
  #holdWorld = false;
  #lastEnvironment: RendererEnvironment | null = null;
  #lastInstanceBatches: RendererInstanceBatch[] = [];
  readonly #picking = new WorldPicking();
  #lastSceneryNodes: readonly RendererSceneNode[] = [];
  readonly #lighting: GreyhavenLighting;
  /** The unit nodes of the last frame, for debug readouts. */
  #lastUnitNodes: readonly RendererSceneNode[] = [];
  #lastEffectNodes: readonly RendererSceneNode[] = [];
  /** The projected units of the last frame, for debug readouts. */
  #lastProjectedUnits: readonly ProjectedUnit[] = [];
  readonly #minimap: MinimapPresenter;
  /** The exploration map (#983) both maps draw, from the viewer's discovered areas and quest sheet. */
  readonly #exploration = new Exploration();
  readonly #worldMapHost: HTMLElement;
  /** The world map, loaded with the Maps library on the first M so the game starts without it. */
  #worldMap: WorldMap | null = null;
  #worldMapLoading = false;
  /** The prebuild's placeholder frame: the entry view without units. */
  readonly #prebuildFrame = new WorldFrame();
  /** Moves whenever the render-root list was rebuilt outside a world frame, so a prebuilt view prepares again. */
  #rootsVersion = 0;
  #orbit = new OrbitCamera();
  readonly interaction: WorldInteraction;
  readonly #lifecycle: WorldViewLifecycle;
  #outbox: MovementOutbox;
  #shownArea: string | null = null;
  #seconds = 0;
  #viewerClip: string | null = null;
  #viewerAnimation: ViewerAnimation | null = null;
  /** The Action Lab's blend, or null for the presenter's default. */
  #blend: AnimationBlend | null = null;
  /** The development body overlay (#39). */
  #bodyOverlay = false;
  #flyTo: { eye: Vec3; target: Vec3 } | null = null;
  /** The debug map view, or null for the ordinary perspective camera. */
  #plan: PlanView | null = null;
  /** The world roots the map view hid, shown again as soon as it stops hiding them. */
  readonly #planHidden = new Set<THREE.Object3D>();
  /** The perspective camera's field of view, restored on leaving the map view. */
  readonly #perspectiveFov: number;
  #lastWork: RendererWorkObservations | null = null;
  /**
   * The WebGPU world (#1382), when the page started that backend: it draws the worlds it carries (Greyhaven) in place of
   * the three.js scene. Null on WebGL 2 and after it failed for good.
   */
  #gpu: GpuWorld | null = null;
  /** What `#gpu` did on the last world frame; `empty` outside a world it draws. */
  #gpuState: GpuWorldState = "empty";
  /** The viewer is in a world `#gpu` draws: the page's canvas is see-through over the WebGPU canvas. */
  #gpuShown = false;
  /** The viewer's headwear as last handed to `#gpu`; null before the first world frame and after a restart. */
  #gpuHeadwear: Headwear | null = null;
  /** Called when the WebGPU world's state changes while it draws the entered world (lost, recovered, failed). */
  onGpuState: ((state: GpuWorldState) => void) | null = null;
  /** The viewer's projected unit as last drawn, for debug readouts. */
  #lastSelf: { zone: number; x: number; z: number; facing: number } | null = null;
  /** The projection the last frame drew, for debug readouts. */
  #lastProjection: ProjectionView | null = null;
  /** The first frame of a session picks a heading whose view is not inside a building. */
  #framePending = false;
  /** The staged frame (#1060): its work counters, render-root registry, panel gate and reused context. */
  readonly #frameWork = emptyFrameWork();
  readonly #rootRegistry = new RootRegistry(this.#frameWork);
  /** The registry rebuilt since its roots were last compared with the submitted set. */
  #rootsStale = true;
  readonly #panelGate = new PanelGate<ProjectionView>();
  readonly #frame = new WorldFrame();
  readonly #stages = new FrameStages<WorldFrame>([
    { stage: "input", update: (frame) => this.#inputStage(frame) },
    { stage: "replication", update: (frame) => this.#replicationStage(frame) },
    { stage: "units", update: (frame) => this.#unitStage(frame) },
    { stage: "camera", update: (frame) => this.#cameraStage(frame) },
    { stage: "scenery", update: (frame) => this.#sceneryStage(frame) },
    { stage: "render", update: (frame) => this.#renderStage(frame) },
    { stage: "hud", update: (frame) => this.#hudStage(frame) },
    { stage: "panels", update: (frame) => this.#panelStage(frame) },
  ], this.#frameWork);

  constructor(renderer: ThreeSceneRenderer, camera: THREE.PerspectiveCamera, lighting: GreyhavenLighting, elements: WorldViewElements) {
    this.#renderer = renderer;
    this.#lighting = lighting;
    // The page's plants (#1705): kits built from now on draw their trees, bushes and meadow cards as foliage.
    setPlantFoliage((key, height) => wasm.plantFoliage(key, height));
    this.#models.configureRenderer(renderer);
    // Every asset-tooling bundle may ship KTX2 textures (asset-tooling#511); they share this transcoder.
    useBundleKtx2Loader(this.#models.ktx2Loader);
    this.#camera = camera;
    this.#perspectiveFov = camera.fov;
    this.#elements = elements;
    this.#minimap = new MinimapPresenter(new Minimap(elements.minimap), ENVIRONMENT);
    this.#worldMapHost = elements.worldMap;
    this.#reducedMotion = window.matchMedia("(prefers-reduced-motion: reduce)");
    this.#overlay = new DebugOverlay(elements.overlay);
    this.#sky = new SkyLayer(elements.sky, ENVIRONMENT);
    this.#combatHud = new CombatHud(elements.unitStatus, elements.combatFeedback);
    this.#classHud = new ClassHud(elements.classHud, {
      // A click on the bar has no release to wait for: it fires at once, power shots too (#607).
      onUse: (slot) => this.interaction.useSlot(slot),
    });
    this.#weaponMode = document.createElement("button");
    this.#weaponMode.type = "button";
    this.#weaponMode.className = "weapon-mode";
    this.#weaponMode.textContent = "Exploration · Draw weapon [H]";
    this.#weaponMode.addEventListener("click", () => this.interaction.toggleWeapon());
    // Above the action bar, in the dock's flow: the toolbar's corner holds Loot and Bags (#1079).
    (elements.classHud.querySelector(".action-dock") ?? elements.classHud).prepend(this.#weaponMode);
    this.#interactPrompt = document.createElement("p");
    this.#interactPrompt.className = "interact-prompt";
    this.#interactPrompt.setAttribute("aria-live", "polite");
    this.#interactPrompt.hidden = true;
    (elements.classHud.querySelector(".action-dock") ?? elements.classHud).prepend(this.#interactPrompt);
    this.#progressionHud = new ProgressionHud(elements.experienceBar, elements.experienceStatus, elements.progressionFeedback);
    this.#bags = new BagsPanel(elements.bags, (command, onSent) => this.queueIntent(() => command, onSent));
    // The pane and the vendor share the bags' received sheet: one revision covers bag and equipment.
    this.#character = new CharacterPane(elements.character, this.#bags.state, (command, onSent) => this.queueIntent(() => command, onSent));
    this.#waystone = new WaystonePanel(elements.waystone, (command) => this.queueIntent(() => command));
    this.#loot = new LootPanel(elements.loot, (intent) => this.queueIntent(intent), () => {
      this.#bags.close();
      this.#character.close(false);
      this.#vendor.close(false);
      this.#closeQuests();
    });
    this.#vendor = new VendorPanel(elements.vendor, this.#bags.state, (command, onSent) => this.queueIntent(() => command, onSent), () => {
      this.#loot.close(false);
      this.#character.close(false);
      this.#bags.close();
      this.#closeQuests();
    });
    this.#nameplates = new NameplateLayer(elements.nameplates);
    // The quest dialog and log share the bag panes' places on screen, so they replace them.
    this.#quests = new QuestPanel(elements.quests, (command) => this.queueIntent(() => command), () => {
      this.#loot.close(false);
      this.#vendor.close(false);
      this.#bags.close();
      this.#character.close(false);
    });
    this.#depthsLoot = new DepthsLootPanel(elements.depthsLoot, (command) => this.queueIntent(() => command));
    this.#party = new PartyFrame(elements.party, (request) => this.#sendParty(request));
    // Leaving the chat field hands the keyboard back to the world.
    this.#chat = new ChatFrame(elements.chat, (command) => this.queueIntent(() => command), () => elements.canvas.focus(), (parsed) => {
      const request = this.#party.request(parsed);
      if (typeof request === "string") {
        this.#chat.note(request);
      } else {
        this.#sendParty(request);
      }
    });
    elements.bags.toggle.addEventListener("click", () => {
      this.#loot.close(false);
      this.#vendor.close(false);
      this.#closeQuests();
    });
    elements.character.toggle.addEventListener("click", () => {
      this.#loot.close(false);
      this.#vendor.close(false);
      this.#closeQuests();
    });
    const view = this;
    this.interaction = new WorldInteraction({
      canvas: elements.canvas, camera, classHud: this.#classHud, loot: this.#loot, vendor: this.#vendor,
      quests: this.#quests, chat: this.#chat,
      get orbit() { return view.#orbit; },
      get projection() { return view.#lastProjection; },
      get catalog() { return view.#zone?.world.catalog ?? null; },
      get arena() { return view.#arena; },
      get panelOpen() { return view.panelOpen; },
      get reliefAt() { return view.#zone?.scenery.reliefAt ?? null; },
      get units() { return view.#units?.units; },
      get seconds() { return view.#seconds; },
      requireFreeHands: () => this.#requireFreeHands(),
      pick: (event, centred) => this.#pickAt(event, centred),
      queue: (intent, onSent) => this.queueIntent(intent, onSent),
    });
    this.#outbox = new MovementOutbox(this.interaction.movement({ held: IDLE_INTENT, jumps: 0 }));
    this.#lifecycle = new WorldViewLifecycle(this.#models, {
      settings: () => ({ detail: this.#worldDetail, anisotropy: this.#textureAnisotropy }),
      rootsChanged: () => this.#rootRegistry.markDirty(),
      chooseBackend: (world) => this.#chooseBackend(world),
      loadPanelsAndModels: (world) => this.#loadPanelsAndModels(world),
      attach: (input, projection) => this.#attach(input, projection),
      detach: () => this.#detach(),
      selectionLoading: () => this.#selectionLoading(),
      animate: () => this.#animate,
      composeEntry: (entry) => this.#composeEntry(entry),
      warmEntry: () => this.#warmEntry(),
      entryPrepareKey: () => this.#entryPrepareKey(),
      prepareEntry: (entry) => this.#prepareEntry(entry),
      frame: (world, input, look, now) => this.frame(world, input, look, 0, now),
      freshFighter: (player) => this.#fighters.players.has(player),
    });
    // The render roots in drawing order; `load`, `#buildStatic`, the detail level and a map view mark the registry dirty
    // when an owner is replaced or a condition below changes.
    const outpostReady = () => (this.#zone?.outpost.drawn ?? false) && (this.#zone?.fortifications.drawn ?? false);
    this.#rootRegistry.register([
      fixedRootEntry("world", () => this.#zone?.sceneryBatches ?? null),
      // Stick-figure mode (#1783) draws the units instead of their models.
      rootEntry("inhabitant", () => this.#models, () => !this.#stickFigures),
      rootEntry("world", () => this.#zone?.inn ?? null),
      // This combined Outpost kit replaces one shared fallback only when both bundles draw.
      rootEntry("world", () => this.#zone?.outpost ?? null, outpostReady),
      rootEntry("world", () => this.#zone?.fortifications ?? null, outpostReady),
      rootEntry("world", () => this.#zone?.settlement ?? null),
      rootEntry("world", () => this.#zone?.fortress ?? null),
      rootEntry("inhabitant", () => this.#zone?.ambient ?? null, () => this.#worldDetail !== "low"),
      rootEntry("inhabitant", () => this.#zone?.livestock ?? null),
      rootEntry("world", () => this.#zone?.nature ?? null),
      rootEntry("world", () => this.#zone?.climbing ?? null),
      rootEntry("world", () => this.#zone?.crag ?? null),
      rootEntry("world", () => this.#zone?.gather ?? null),
      {
        role: "world",
        revision: () => {
          let revision = 0;
          for (const kit of this.#zone?.kits ?? []) { revision += kit.rootsRevision + 1; }
          return revision;
        },
        collect: (into) => { for (const kit of this.#zone?.kits ?? []) { kit.collectRoots(into); } },
      },
      fixedRootEntry("ground", () => this.#zone?.ground ?? null),
      fixedRootEntry("world", () => this.#zone?.grass ?? null, () => !this.#plan),
      fixedRootEntry("world", () => this.#spells),
      fixedRootEntry("world", () => this.#kitEffects),
      fixedRootEntry("world", () => this.#kitPieces),
      fixedRootEntry("world", () => this.#raidSmoke),
      fixedRootEntry("world", () => this.#ambientLife),
      fixedRootEntry("world", () => this.#weather),
      fixedRootEntry("world", () => this.#raidSigns),
      fixedRootEntry("world", () => this.#hitboxes),
      fixedRootEntry("world", () => this.#sticks),
      fixedRootEntry("world", () => this.#fighters),
    ]);
  }

  get #zone() { return this.#lifecycle.zone; }
  get #arena(): boolean { return this.#zone?.arena ?? false; }
  get #gpuDrawn(): boolean { return this.#lifecycle.loaded && (this.#zone?.gpuDrawn ?? false); }

  get #animate(): boolean {
    return this.#motion === "system" ? !this.#reducedMotion.matches : this.#motion === "full";
  }

  /** Applies the Settings motion preference (presentation only). */
  setMotionPreference(motion: "system" | "reduce" | "full"): void {
    this.#motion = motion;
  }

  /**
   * Hands over the WebGPU world the page started (#1382), or takes it away (`null`) once it failed for good. Worlds
   * loaded from then on that it carries are drawn by it; `load` the current world again to apply the change to it.
   * Call it outside a world.
   */
  setGpuWorld(gpu: GpuWorld | null): void {
    this.#showGpu(false);
    this.#gpu = gpu;
    if (gpu && this.#graphics) { gpu.setGraphicsQuality(this.#graphics); }
    // `load` returns early for the world it already loaded: forget it, so the next `load` decides again who draws it.
    this.#lifecycle.invalidateBackend();
  }

  get #selectionGpu(): GpuWorld | null {
    if (this.#lifecycle.loaded && !this.#gpuDrawn) return null;
    return this.#gpu;
  }

  /** Whether the loaded world is drawn on WebGPU. */
  get gpuDrawn(): boolean {
    return this.#gpuDrawn;
  }

  /** The WebGPU world was restarted after it failed: the next world frame hands it the latest projection again. */
  retryGpu(): void {
    this.#gpuState = "empty";
    this.#gpuHeadwear = null;
    if (this.#gpu && this.#gpuShown) { this.#gpu.canvas.hidden = false; }
  }

  /** Shows the WebGPU canvas under a see-through page canvas (which keeps the pointer), or the page canvas alone. */
  #showGpu(shown: boolean): void {
    if (this.#gpuShown === shown) { return; }
    this.#gpuShown = shown;
    this.#elements.canvas.classList.toggle("world--over-gpu", shown);
    if (this.#gpu) { this.#gpu.canvas.hidden = !shown; }
    if (!shown) { this.#gpuState = "empty"; }
  }

  /** Plays the shared presenter's sound cues through `sound` from the next projection on. */
  attachSound(sound: WorldSound): void {
    this.#sound = sound;
    if (this.#audioPreferences) { sound.setPreferences(this.#audioPreferences); }
  }

  showCombatGeometry(enabled: boolean): void {
    if (this.#combatGeometry && !enabled) this.#hitboxes.hide();
    this.#combatGeometry = enabled;
  }

  /**
   * The hitbox debug overlay (#1311): draws the local zone's hit geometry round `viewer` (metres), or hides it for
   * `null`.
   */
  showHitboxes(view: HitboxView | null, viewer: readonly number[], now: number): void {
    if (view) {
      this.#hitboxes.update(view, viewer, now, id => this.#models.rootOf(`unit-npc-${id}`));
    } else {
      this.#hitboxes.hide();
    }
  }

  /**
   * Stick-figure mode (#1783): draws every unit of `view` as the volumes the zone hits, and no unit models, or the
   * models again for `null`. `viewer` is the viewing player's ID.
   */
  showStickFigures(view: HitboxView | null, viewer: number): void {
    if (this.#stickFigures !== (view !== null)) {
      this.#stickFigures = view !== null;
      this.#rootRegistry.markDirty();
    }
    if (view) {
      // Each player's items as its full model carries them this frame (#1839): the same request, pose and placements.
      const imported = this.#imported;
      this.#sticks.update(view, viewer, (player) => {
        const request = imported.find((unit) => unit.entity.kind === "player" && unit.entity.id === player);
        return request ? this.#models.carried(request.id) : null;
      }, this.#fighters.players, this.#fighters.creatures);
    } else {
      this.#sticks.hide();
    }
  }

  /**
   * The free camera of a played-back sandbox fight (#1784), or the ordinary one for `null`: it orbits the viewer
   * (`follow`) or any `unit`, stays `detached` where it was (the movement keys fly it, which the paused live world
   * ignores), or looks straight down on its subject (`top-down`). Mouse orbit and zoom keep working in every mode.
   */
  setReviewCamera(camera: ReviewCamera | null): void {
    const point = camera?.mode === "detached" ? this.#review?.point ?? null : null;
    this.#review = camera ? { ...camera, point } : null;
  }

  /** Drops every unit's history and state (#1784): playback starts or ends, so the next projection is a new world. */
  restartUnits(): void {
    this.#resetUnits();
  }

  /** The world detail setting (`graphics.world_detail`): how far and how thick the grass grows, if at all. */
  setWorldDetail(detail: WorldDetail): void {
    this.#worldDetail = detail;
    this.#zone?.grass?.setDetail(detail);
    this.#rootRegistry.markDirty();
  }

  /**
   * The graphics preset's renderer side (#1383): the sun shadows' profile, the placed scenery's level-of-detail bias
   * (coarser levels nearer the camera, never a placement hidden) and the ground textures' anisotropy. The WebGPU world
   * (#1382) takes the preset, world detail and render scale and applies them as the desktop does. Visual only.
   */
  setGraphicsQuality(preferences: GraphicsPreferences): void {
    const { quality } = preferences;
    this.#lighting.setQuality(quality.shadows);
    this.#lighting.setFoliage(quality.foliageWind, quality.colorGrading);
    this.#graphics = preferences;
    this.#applyFoliageLook();
    this.#lodBias = quality.lodBias;
    this.#units?.units.setLodBias(quality.lodBias);
    this.#textureAnisotropy = quality.textureAnisotropy;
    this.#zone?.ground?.setAnisotropy(quality.textureAnisotropy);
    this.#gpu?.setGraphicsQuality(preferences);
  }

  /** The preset's backlit leaves and alpha-to-coverage edges on the WebGL 2 page's plants (#1705), unless a review hides them. */
  #applyFoliageLook(): void {
    const quality = this.#graphics?.quality;
    const shown = this.#foliageEffects;
    setFoliageLook({
      backlight: shown && (quality?.backlitLeaves ?? true),
      coverage: shown && (quality?.alphaToCoverage ?? true),
      keep: shown,
    });
  }

  setAudioPreferences(preferences: AudioPreferences): void {
    this.#audioPreferences = preferences;
    this.#sound?.setPreferences(preferences);
  }

  /**
   * Starts loading the player figure before any world is loaded (#855): the page calls this as soon as the module
   * can name the figure's rest clip, so the download runs beside the world build.
   */
  prefetchPlayer(restClip: (kind: ImportedModelKind) => string, look?: ViewerLook): void {
    if (!this.#lifecycle.loaded) { this.#restClip = restClip; }
    this.#figureKnown = true;
    // The selected figure and its look lead the download (#979).
    if (this.#selectionGpu) return;
    if (look) { this.#selectPlayer(look); }
    void this.#models.preload("Ranger");
  }

  /** Names `look` the player look the Ranger loads first (#979), starting its figure once the Ranger has started. */
  selectPlayer(look: ViewerLook): void {
    this.#selectionLook = look;
    if (this.#selectionGpu) return;
    this.#models.selectPlayer(look.sex, look.classId ? CLASS_LOADOUTS[look.classId] : null, viewerHeadwear(look), viewerHair(look));
  }

  /** Names `look` the player look the Ranger loads first (#979); true once it can be drawn. */
  #selectPlayer(look: ViewerLook): boolean {
    this.#selectionLook = look;
    return this.#models.playerLookReady(look.sex, look.classId ? CLASS_LOADOUTS[look.classId] : null, viewerHeadwear(look), viewerHair(look));
  }

  /**
   * Whether the selected character's look still loads (#1459): its figure, worn items, body, garments and hair piece.
   * Meanwhile the selection screen's background art (the entry area's pieces and kits, the entry prebuild) waits, so a
   * character selected after another one showed is not queued behind that art in the downloads and texture decoder;
   * only the inn Enter World needs starts once the stage can show the figure.
   */
  selectionLookLoading(): boolean {
    if (this.#selectionGpu) return !this.#selectionGpu.previewReady();
    return this.#selectionLoading() !== null;
  }

  /** The entries the selected look `look` loads, for the load plan's picker tier (#1810). */
  selectionLookEntries(look: ViewerLook): string[] {
    if (!this.#figureKnown) { return []; }
    return this.#models.playerLookEntries(look.sex, look.classId ?? null, look.classId ? CLASS_LOADOUTS[look.classId] : null,
      viewerHeadwear(look), viewerHair(look));
  }

  /** What of the selected look still loads (`QuaterniusUnits.playerLookLoad`), null once it all has. */
  #selectionLoading(): "figure" | "dress" | null {
    const look = this.#selectionLook;
    if (!this.#figureKnown || look === null) { return null; }
    return this.#models.playerLookLoad(look.sex, look.classId ?? null, look.classId ? CLASS_LOADOUTS[look.classId] : null,
      viewerHeadwear(look), viewerHair(look));
  }

  /**
   * Readies the loaded world's panels and region art. Its static scene (#526) is built part by part in idle time while
   * the selection screen shows (`prebuild`), or by the first frame if entry comes first.
   */
  load(world: ZoneWorld): void { this.#lifecycle.load(world); }

  #chooseBackend(world: ZoneWorld): boolean {
    // WebGPU draws the worlds it carries. The Depths and arena take the page's canvas back.
    if (this.#gpuDrawn) { this.#gpu?.leave(); }
    this.#showGpu(false);
    const drawn = !world.arena && (this.#gpu?.carries(world.scenery.scenery.contentRevision) ?? false);
    if (!drawn) { this.#gpu?.hidePreview(); }
    return drawn;
  }

  #loadPanelsAndModels(world: ZoneWorld): void {
    this.#units?.units.dispose();
    this.#rootRegistry.markDirty();
    this.#picking.reset();
    this.interaction.resetPicking();
    this.#bags.load(world.catalog);
    this.#character.load(world.catalog);
    this.#loot.load(world.catalog);
    this.#vendor.load(world.catalog);
    this.#quests.load(world.catalog, world.scenery.raidPrep?.lookout ?? null);
    this.#minimap.reset();
    this.#restClip = importedRestClip;
    this.#figureKnown = true;
    this.#raidSites = world.scenery.raidSites;
    this.#raidPrep = world.scenery.raidPrep;
    this.#raidRoof = null;
    this.#units = null;
  }

  prebuild(world: ZoneWorld, entry: EntryPreview | null, prepare: boolean, derived: DerivedParts): void {
    // The turntable's first frame prepares its own programs first; a prebuild would swap its scene.
    this.#lifecycle.prebuild(world, entry, prepare && this.#lifecycle.previewReadiness !== "pending", derived);
    // Its warm steps make the minimap with WebGL 2 (`#warmFigures`); on WebGPU there are none.
    if (this.#gpuDrawn) { this.#minimap.prepare(world.scenery.scenery); }
  }

  selectionKept(): ReturnType<WorldViewLifecycle["selectionKept"]> { return this.#lifecycle.selectionKept(); }
  prebuildReport(): ReturnType<WorldViewLifecycle["prebuildReport"]> & { pacedLinks: PacedLinkWork | null } {
    return { ...this.#lifecycle.prebuildReport(), pacedLinks: this.#lighting.pacedLinkWork };
  }

  /**
   * The placeholder frame of the view at `entry` (#855): the camera a session's first frame picks behind the character
   * standing there, and no units.
   */
  #entryFrame(world: ZoneWorld, scene: SceneryScene, sceneryFrame: SceneryFrame, entry: EntryPreview): WorldFrame {
    const { unitsPerMetre } = world.scenery.scenery;
    const [x, feetY, z] = entry.feet.map((value) => value / unitsPerMetre) as [number, number, number];
    const self: FrameSelf = { focus: [x, entry.centreY / unitsPerMetre, z], x, feetY, z, facing: entry.facing };
    const orbit = new OrbitCamera();
    let view: CameraView;
    try {
      this.#zone?.lookFirst(orbit, self.focus, self.facing, scene.surfaceY);
      view = orbit.view(self.focus, scene.surfaceY);
    } finally {
      orbit.dispose();
    }
    this.#camera.position.set(...view.eye);
    this.#camera.lookAt(...view.target);
    this.#camera.updateMatrixWorld(true);
    const frame = this.#prebuildFrame;
    frame.world = world;
    frame.scene = scene;
    frame.sceneryFrame = sceneryFrame;
    frame.deltaSeconds = 0;
    frame.animate = this.#animate;
    frame.tick = entry.tick;
    frame.self = self;
    frame.view = view;
    frame.unitNodes = NO_NODES;
    frame.effectNodes = NO_NODES;
    return frame;
  }

  /** Runs the scenery stage over the placeholder frame at `entry`, leaving the page's last drawn camera as it was. */
  #composeEntryFrame(entry: EntryPreview): WorldFrame | null {
    const world = this.#zone?.world;
    const built = this.#zone?.builtScene;
    if (!world || !built) { return null; }
    const frame = this.#entryFrame(world, built.scene, built.sceneryFrame, entry);
    const lastCamera = this.#lastCamera;
    this.#zone?.loadKitsNearPoint([entry.feet[0], entry.feet[2]]);
    this.#sceneryStage(frame);
    // `enter` redraws the roots with the last drawn camera; the placeholder's must not count as drawn.
    this.#lastCamera = lastCamera;
    return frame;
  }

  /**
   * One prebuild compose round at `entry`: static groups, then ground tiles, then grass stream in, a few of one kind a
   * round (`#fillInTurn`); true once none did and the rest of the scenery stage ran.
   */
  #composeEntry(entry: EntryPreview): boolean {
    const before = this.#streamed();
    this.#fillInTurn = true;
    try {
      if (!this.#composeEntryFrame(entry)) { return true; }
    } finally {
      this.#fillInTurn = false;
    }
    return this.#streamed() === before;
  }

  /** How much of the static scene has streamed in around the eye: resident groups, near ground tiles and grass tiles. */
  #streamed(): string {
    return `${this.#zone?.sceneryBatches?.observe().resident ?? 0}|${this.#zone?.ground?.observe().resident ?? 0}|${this.#zone?.grass?.observe().resident ?? 0}`;
  }

  /**
   * What a prebuild prepare covers besides its entry: whether the lighting has loaded, the render roots, and the
   * expected entry's units with the unit models loaded so far (#1812): a model arriving warms its figures too.
   */
  #entryPrepareKey(): string {
    if (this.#rootRegistry.refresh()) {
      this.#rootsStale = true;
      this.#rootsVersion += 1;
    }
    return `${this.#lighting.ready}|${this.#rootsVersion}|${this.#warmUnitsKey()}`;
  }

  /** The entry the selected character would make, whose units the picker warms (#1812); null for none. */
  setExpectedEntry(expected: { key: string; projection(): Promise<Uint8Array> } | null): void {
    this.#expectedEntry = this.#gpuDrawn ? null : expected;
  }

  /** The warm figures' programs are alive in the world's own units now: the world's first frame was drawn (#1812). */
  releaseWarmUnits(): void {
    this.#models.releaseWarm();
    this.#warmUnits = null;
  }

  /** Keeps the models loaded since the last call and returns them. A descriptor is parsed here, once for every presenter (#1919). */
  #keepLoadedModels(): ReadyModel[] {
    const loaded = this.#models.drainLoaded().map(([kind, clips, descriptor]): ReadyModel =>
      [kind, clips, descriptor === null ? null : new wasm.ModelMotions(descriptor)]);
    this.#loadedModels.push(...loaded);
    return loaded;
  }

  #warmUnitsKey(): string {
    this.#keepLoadedModels();
    return `${this.#expectedEntry?.key ?? ""}|${this.#loadedModels.length}|${this.#models.residentsLoaded()}`;
  }

  /** The warm figures made so far (`#warmUnitStep`), for the prebuild prepare to compile. */
  #warmUnitRoots(): readonly THREE.Object3D[] {
    return this.#warmUnits && !this.#gpuDrawn ? this.#models.warmRoots() : [];
  }

  /**
   * One step of the figures of the expected entry's projection (what the selected character sees on joining, the same
   * throwaway projection the WebGPU world warms with, #1455), created hidden through the world's own unit path so the
   * prebuild prepare compiles their skinned programs in the world's passes while the picker shows (#1812). They stay
   * until the world's first frame keeps those programs alive.
   * The first step presents the projection's units; each later one makes figures for `WARM_FIGURE_BUDGET_MS` (#1919: all
   * of them in one task took half a second). True once every figure whose art has loaded is made.
   */
  #warmUnitStep(world: ZoneWorld, bytes: Uint8Array, look: ViewerLook): boolean {
    const key = this.#warmUnitsKey();
    const warm = this.#warmUnits;
    if (warm?.key === key) {
      if (warm.done) { return true; }
      warm.done = this.#models.warmStep(warm.units, warm.viewer, WARM_FIGURE_BUDGET_MS);
      if (warm.done) { loadGraph.report("derived:unit-warm", "warmed"); }
      return warm.done;
    }
    this.#models.releaseWarm();
    this.#warmUnits = null;
    const projection = new ProjectionDecoder().decodeComplete(bytes);
    const ingested = ingestedProjection(projection);
    if (!ingested) { return true; }
    const units = new SharedUnits(world.scenery.unitPresenter(projection.viewerId));
    try {
      for (const model of this.#loadedModels) { units.modelReady(...model); }
      if (this.#models.residentsLoaded()) { units.residentsReady(); }
      units.push(ingested, 0, presentedCombat(projection));
      const presented = units.frame(interpolated(0), projection, { seconds: 0, dt: 0, reducedMotion: true, look });
      const viewer: WarmViewer = {
        headwear: viewerHeadwear(look), hair: viewerHair(look), face: look.face ?? {}, physique: look.physique ?? null, detail: look.detail ?? null, sex: look.sex,
      };
      this.#warmUnits = { key, units: presented.imported, viewer, done: false };
      return false;
    } finally {
      units.dispose();
    }
  }

  /**
   * One prebuild slice of what the entry's prepare compiles besides the world (#1919): asking the world-build worker for
   * the expected entry's projection (a read-only copy of its world, about 350 ms in Wasm), then its figures in steps
   * (`#warmUnitStep`). Together with the prepare in one slice they blocked the picker for 1.5 s. "waiting" while the
   * projection is on its way; the prebuild resumes when it arrives. The moving pieces load here too: first loaded by the
   * world's first frame, they arrived after the prepare, and a later frame linked their programs and uploaded 15 MB of
   * their textures. True once the figures and the pieces are at hand.
   */
  #warmEntry(): boolean | "waiting" {
    const pieces = this.#warmPieces();
    const figures = this.#warmFigures();
    return figures === true && !pieces ? "waiting" : figures;
  }

  /** Starts loading the kit of moving pieces; true once it loaded or failed (`KitPieces.load`), or none is drawn. */
  #warmPieces(): boolean {
    if (!this.#zone || this.#gpuDrawn || this.#kitPieces.settled) { return true; }
    void this.#kitPieces.load(wasm.pieceKeys).then(() => this.#lifecycle.resumePrebuild());
    return false;
  }

  #warmFigures(): boolean | "waiting" {
    const expected = this.#expectedEntry;
    const world = this.#zone?.world;
    const look = this.#selectionLook;
    if (world) { this.#minimap.prepare(world.scenery.scenery); }
    if (!expected || !world || !look || this.#gpuDrawn) { return true; }
    let asked = this.#warmProjection;
    if (asked?.key !== expected.key) {
      const request = { key: expected.key, bytes: null as Uint8Array | null, failed: false };
      this.#warmProjection = asked = request;
      void expected.projection().then((bytes) => { request.bytes = bytes; }, (error: unknown) => {
        request.failed = true;
        console.warn("The entry's projection could not be made; Enter World compiles its figures' programs.", error);
      }).finally(() => {
        if (this.#warmProjection === request) { this.#lifecycle.resumePrebuild(); }
      });
    }
    if (asked.failed) { return true; }
    if (!asked.bytes) { return "waiting"; }
    try {
      return this.#warmUnitStep(world, asked.bytes, look);
    } catch (error) {
      console.warn("Warming the entry's figures failed; Enter World compiles their programs.", error);
      return true;
    }
  }

  /**
   * Prepares the placeholder frame at `entry` like Enter World's `prepare` (#547): its programs through the lighting's
   * passes, with the lighting the first frame will have, and its textures, drawing nothing.
   */
  async #prepareEntry(entry: EntryPreview): Promise<void> {
    const frame = this.#composeEntryFrame(entry);
    if (!frame) { return; }
    // The renderer evicts whatever a frame leaves out. The prepare keeps the selection stage's nodes, hidden, and the
    // turntable's frames keep the prepared view's nodes and instance batches, hidden, until Enter World draws them.
    this.#lifecycle.keepEntry({
      nodes: frame.nodes.map((node) => ({ ...node, visible: false })),
      instanceBatches: frame.sceneFrame.instanceBatches.map((batch) => ({ ...batch, visible: false })),
    });
    appendAll(frame.nodes, this.#lifecycle.selectionStage);
    // Not the turntable's figure (#855): compiled under the world's lights its shared materials took the world's program
    // variants, three deleted the stage's, and the next turntable frame linked those again on the main thread (40–360 ms a
    // prepare). Enter World presents the player as a new unit, whose programs its own prepare links.
    this.#prepareWithout = this.#models.rootOf(SELECTION_PREVIEW);
    // The expected entry's figures (#1812), hidden, compile with the world's roots; a failure leaves them to the entry.
    try {
      this.#prepareAlso = this.#warmUnitRoots();
    } catch (error) {
      console.warn("Warming the entry's figures failed; Enter World compiles their programs.", error);
      this.#prepareAlso = [];
    }
    let pending: Promise<void>;
    markStartup("prebuild-prepare");
    try {
      // Its programs are issued a few per frame (#855): created at once, the GPU process translated and linked them in one
      // ~350 ms block, and the turntable's frames waited behind it. Enter World issues the rest at once.
      pending = this.#lighting.pacedPrepare(() => this.#lifecycle.prepareDraw(() => this.#renderStage(frame)));
    } finally {
      this.#prepareWithout = null;
      this.#prepareAlso = [];
    }
    // The prepare put the world's roots in the renderer's scene; the turntable submits its own again before it draws.
    this.#lifecycle.selectionRootsReplaced();
    await pending;
    markStartup("prebuild-prepared");
  }

  buildStaticBeforeGround(world: ZoneWorld): Promise<void> { return this.#lifecycle.buildStaticBeforeGround(world); }
  buildStaticBeforeGrass(world: ZoneWorld): Promise<void> { return this.#lifecycle.buildStaticBeforeGrass(world); }

  /** The directed-strike action's working binding labels, for the Heroic Strike slot hint. */
  setDirectedBinding(labels: readonly string[]): void {
    this.#classHud.setDirectedBinding(labels);
  }

  /** The working labels of the Interact and weapon toggle bindings (#1649), which the Interact prompt names. */
  setInteractBindings(talk: readonly string[], sheathe: readonly string[]): void {
    if (talk === this.#interactKeys.talk && sheathe === this.#interactKeys.sheathe) { return; }
    this.#interactKeys = { talk, sheathe };
  }

  /**
   * The Interact prompt (#1649) for the active input: the keyboard label, or none on touch, whose button names the
   * action. Hidden while a dialogue or trade is open, or the viewer is dead.
   */
  #currentPrompt(projection: ProjectionView): InteractPrompt | null {
    if (projection.viewer.dead || this.#quests.dialogNpc != null || this.#vendor.npc != null) { return null; }
    const touch = document.documentElement.dataset.input === "touch";
    const key = (labels: readonly string[]) => touch ? undefined : labels.find((label) => !label.startsWith("Pad "));
    return this.interaction.prompt(key(this.#interactKeys.talk), key(this.#interactKeys.sheathe));
  }

  #trainingGeometry = false;

  showTrainingGeometry(shown: boolean): void {
    this.#trainingGeometry = shown;
    this.#units?.units.setTrainingGeometry(shown);
    this.#gpu?.setTrainingGeometry(shown);
  }

  /** Starts a session: fresh camera, intent and animation state. */
  enter(input: WorldInput, projection: ProjectionView | null): void { this.#lifecycle.enter(input, projection); }

  #attach(input: WorldInput, projection: ProjectionView | null): void {
    // The WebGPU world starts empty; its canvas shows with the first world frame, not under the selection screen.
    if (this.#gpuDrawn && this.#gpu) {
      this.#gpu.leave();
      this.#gpu.setReducedMotion(!this.#animate);
    }
    this.#showGpu(false);
    this.interaction.interruptGesture();
    this.#orbit.dispose();
    this.#orbit = new OrbitCamera();
    this.interaction.resetControls(projection);
    this.#outbox.reset(this.interaction.movement(input));
    this.#resetUnits();
    this.#clearModels();
    this.#intents.length = 0;
    this.#combatHud.reset();
    this.#progressionHud.reset();
    this.#classHud.reset();
    this.#bags.reset(projection);
    this.#character.reset(projection);
    this.#loot.reset(projection);
    this.#vendor.reset(projection);
    this.#quests.reset(projection);
    this.#exploration.reset();
    this.#chat.reset();
    this.#party.reset();
    this.#depthsLoot.reset();
    this.#shownArea = null;
    this.#flyTo = null;
    this.#framePending = true;
    this.#lastSelf = null;
    this.#worldMap?.close();
    this.#lastProjection = null;
    this.#lastSceneryNodes = [];
    this.#lastInstanceBatches = [];
    this.#lastEnvironment = null;
    this.#lastWork = null;
    this.#presentationTime = null;
    this.#lastUnitNodes = [];
    this.#lastEffectNodes = [];
    this.#frameRate.reset();
    // The CSS sky stays hidden until the first world frame's HUD stage says the atmosphere cannot draw the sky (#855):
    // shown here, its drifting clouds were repainted behind the selection screen for the whole entry.
  }

  /**
   * Runs the entered world's first frame without drawing it and resolves once the renderer has
   * compiled its programs and uploaded its textures (#547), so the first drawn world frame does
   * not stall for most of a second. Call it after `enter` and draw nothing else until it resolves.
   */
  prepare(world: ZoneWorld, input: WorldInput, look: ViewerLook, now: number, signal: AbortSignal): Promise<void> {
    // Its programs, and a selection prebuild's still held, are issued at Enter World's pace (#1919): all at once, the
    // lighting's link-status polls waited on the main thread for every one of them.
    return this.#lighting.pacedEntry(() => this.#lifecycle.prepare(world, input, look, now, signal));
  }

  /** Drops every imported unit model and takes them out of the shared renderer scene. */
  #clearModels(): void {
    this.#models.clear();
    if (this.#lastCamera && this.#rootRegistry.refresh()) {
      const roots = this.#rootRegistry.roots;
      this.#renderer.renderImportedRoots({ camera: this.#lastCamera, roots: roots.slice() });
      this.#submittedRoots = new Set(roots);
      this.#rootsStale = false;
    }
  }

  leave(): void { this.#lifecycle.leave(); }

  #detach(): void {
    this.interaction.cancelPointer();
    if (this.#gpuDrawn) { this.#gpu?.leave(); }
    this.#showGpu(false);
    this.interaction.resetControls(null);
    this.#spells.clear();
    this.#raidSmoke.clear();
    this.#ambientLife.clear();
    this.#weather.clear();
    this.#raidSigns.clear();
    this.#fighters.update(null, 0, 0, 0);
    this.#clearModels();
    this.#lastSceneryNodes = [];
    this.#lastInstanceBatches = [];
    this.#lastEnvironment = null;
    this.#lastWork = null;
    this.#presentationTime = null;
    this.#lastUnitNodes = [];
    this.#lastEffectNodes = [];
    this.#classHud.reset();
    this.#resetUnits();
    this.#bags.reset();
    this.#character.reset();
    this.#loot.reset();
    this.#vendor.reset();
    this.#quests.reset();
    this.#chat.reset();
    this.#party.reset();
    this.#depthsLoot.reset();
    this.#panelGate.reset();
    this.#sky.show(false);
    this.#overlay.hide();
    this.#worldMap?.close();
  }

  /**
   * The selection turntable (#362): the real Ranger in its idle clip standing at `feet`, dressed as
   * the viewer would enter (class loadout, headwear, hair), through the same imported-model path as
   * the world. No world is needed (#1331: the figure shows before any world loads). Absent before `prefetchPlayer`
   * named the figure, while the model loads or after it failed; the page then keeps its stage veiled (see
   * `selectionPreviewStatus`, `#emptyStage`). Entering the world drops it like any unit
   * no longer projected. Its first frame is prepared with the `stage` nodes (#855: the programs compile in parallel
   * instead of stalling the page for seconds on its first draw). False while that runs, or the veiled stage waits for its
   * figure: the caller then draws nothing,
   * which would evict what is being prepared.
   */
  selectionPreview(look: ViewerLook, feet: [number, number, number], yaw: number, height: number, seconds: number,
    camera: RendererCamera, stage: RendererSceneNode[]): boolean {
    this.#lifecycle.rememberSelectionStage(stage);
    // The first frame waits for the figure so its prepare covers it (#855). Later, a look still loading is posed too
    // (#1459): the unit presenter then drops the previous character, and the stage's roots replace whatever a
    // prebuild prepare left in the renderer, instead of the preview camera drawing the world.
    const ready = this.#figureKnown && this.#selectPlayer(look);
    if (!this.#figureKnown || (!ready && this.#lifecycle.previewReadiness === "new")) { return this.#emptyStage(look, camera, stage); }
    const viewer = { headwear: viewerHeadwear(look), hair: viewerHair(look), face: look.face ?? {}, physique: look.physique ?? null, detail: look.detail ?? null, sex: look.sex };
    // A look still loading keeps the previous one on the stage (#979), but not another body or class's (#1459).
    const who = `${look.sex}|${look.classId ?? ""}`;
    if (who !== this.#previewWho) {
      this.#previewWho = who;
      if (!ready) { this.#models.update([], viewer); }
    }
    const clip = this.#restClip("Ranger");
    const length = this.#models.clipLength("Ranger", clip) ?? 1;
    // Reduced motion holds the idle pose.
    const time = this.#animate ? seconds % length : 0;
    this.#models.update([{
      id: SELECTION_PREVIEW, kind: "Ranger", entity: { kind: "player", id: 0 }, feet, yaw, pitch: 0, heightMetres: height,
      clip, time, lower: [clip, time], layers: [{ clip, time, weight: 1, mask: "all" }], tint: null,
      loadout: look.classId ? CLASS_LOADOUTS[look.classId] : null, resident: null, figure: null, wearer: null, variety: null,
      outfit: look.classId ? { preset: `class.${look.classId}`, replaced: [], drops: [] } : null, headwear: true, swing: null, chains: null,
      placements: carriedItems(look.classId ? CLASS_LOADOUTS[look.classId] : null, false), bowDraw: 0, channel: null,
    }], viewer);
    const { roots, changed } = this.#models.roots();
    if (this.#lifecycle.previewReadiness === "new") {
      this.#lifecycle.preparingPreview(this.#renderer.prepare({ camera, nodes: stage }, { roots }));
      return false;
    }
    const draw = this.#lifecycle.previewFrame(changed);
    if (draw === "wait") { return false; }
    if (draw === "prepare" || draw === "restore") {
      // A prebuild prepare left the world's roots and environment (three's fog and lights) in the renderer. Drawn under
      // them, the figure's shadow and lit materials took fogged program variants, linked on the main thread behind the
      // prepare's queued links (200–500 ms, #855). The stage's own prepare puts its roots and environment back and finds
      // its programs linked, drawing nothing; the selection frame then draws as before. It keeps the prebuilt view.
      const kept = this.#lifecycle.selectionKept();
      const frame = kept ? { camera, nodes: [...stage, ...kept.nodes], instanceBatches: kept.instanceBatches } : { camera, nodes: stage };
      const prepared = this.#renderer.prepare(frame, { roots });
      // A late outfit or a different character can need new programs. Drawing
      // immediately would wait on all those links inside one animation frame.
      if (draw === "prepare") {
        this.#lifecycle.preparingPreview(prepared);
        return false;
      }
      void prepared.catch((error: unknown) => {
        console.warn("Restoring the selection preview failed; it draws unprepared.", error);
      });
    }
    return true;
  }

  /**
   * Whether to draw the stage before its figure (#1919). The page veils it until then, so its programs are only prepared:
   * drawn, they linked inside that hidden first frame (215 ms). Until the lighting loaded a draw just clears, and starts
   * the renderer; a figure that failed for good leaves the stage to be drawn without one.
   */
  #emptyStage(look: ViewerLook, camera: RendererCamera, stage: RendererSceneNode[]): boolean {
    if (!this.#lighting.ready || (this.#figureKnown && this.#models.playerStatus(look.sex) === "failed")) { return true; }
    if (!this.#stagePrepared) {
      this.#stagePrepared = true;
      void this.#renderer.prepare({ camera, nodes: stage }, { roots: [] }).catch((error: unknown) => {
        console.warn("Preparing the selection stage failed; the preview's own prepare covers it.", error);
      });
    }
    return false;
  }

  /**
   * How far the selection turntable's real character is: the Ranger `loading`, `failed` for good, or
   * `ready`, with whether the class outfit `look` wears can be drawn yet (it pops in otherwise).
   */
  selectionPreviewStatus(look: ViewerLook): { model: "loading" | "ready" | "failed"; outfit: boolean } {
    if (!this.#figureKnown) { return { model: "loading", outfit: false }; }
    const status = this.#models.playerStatus(look.sex);
    // Ready once drawn: not while its first frame is still being prepared.
    const model = status === "ready" && this.#lifecycle.previewReadiness !== "ready" ? "loading" : status;
    return { model, outfit: model === "ready" && (!look.classId || this.#models.playerOutfitReady(`class.${look.classId}`, look.sex)) };
  }

  /** The face features the loaded Ranger offers (#411): undefined while loading, null if it has none. */
  appearanceOptions(sex: "male" | "female") {
    return this.#models.appearanceOptions(sex);
  }

  physiqueControls(sex: "male" | "female"): readonly string[] {
    return this.#models.physiqueControls(sex);
  }

  faceFeatures(sex: "male" | "female" = "male"): readonly FaceFeature[] | null | undefined {
    return this.#models.faceFeatures(sex);
  }

  /** Sends a party request; a refusal or a world without a party service becomes a chat note. */
  #sendParty(request: PartyRequestInput): void {
    const send = this.#partySource?.sendParty?.bind(this.#partySource);
    if (!send) {
      this.#chat.note("Parties need other players online.");
      return;
    }
    send(request).then((refusal: string | null) => {
      if (refusal) { this.#chat.note(refusal); }
    }, (error: unknown) => {
      this.#chat.note(`Party request failed: ${error instanceof Error ? error.message : String(error)}`);
    });
  }

  /** Queues an intent for the next frame; the zone decides what happens. */
  queueIntent(intent: Intent, onSent?: (sequence: number | null) => void): void {
    this.#intents.push({ intent, onSent });
  }

  get weaponDrawn(): boolean {
    return this.#lastProjection?.viewer.weaponDrawn ?? false;
  }

  /**
   * The viewer's projected combat bar selects the input rules, including before a model has loaded.
   */
  /** Where the viewer's held placed spell points (`FreshFight.placing`); its ring is drawn on the ground. */
  setPlacing(placing: Int32Array | null): void { this.#placing = placing; }
  /** Where the viewer's reticle points while they fight (`FreshFight.aim`); it goes out with the movement. */
  setAim(aim: readonly [number, number] | null): void { this.#aim = aim; }

  get freshFight(): boolean {
    return this.#lastProjection?.viewer.fight != null;
  }

  /** Ticks until Reset Character may be used again (#1588): 0 when ready or before a projection. */
  get resetCooldown(): number {
    return this.#lastProjection?.viewer.resetCooldown ?? 0;
  }

  #requireFreeHands(): boolean {
    if (!this.weaponDrawn) { return true; }
    this.#chat.note("Sheathe your weapon to interact (H).");
    return false;
  }

  toggleBags(): void {
    this.#loot.close(false);
    this.#vendor.close(false);
    this.#closeQuests();
    this.#bags.toggle();
  }

  toggleCharacter(): void {
    this.#loot.close(false);
    this.#vendor.close(false);
    this.#closeQuests();
    this.#character.toggle();
  }

  #closeQuests(): void {
    this.#quests.closeDialog(false);
    this.#quests.closeLog(false);
  }

  toggleVendor(): void {
    if (!this.#requireFreeHands()) { return; }
    this.#vendor.toggle();
  }

  closeVendor(): boolean { return this.#vendor.close(); }

  toggleQuestLog(): void {
    this.#quests.toggleLog();
  }

  /** The imported clip the shared presenter chose for the viewer last frame, or null before its model loads (#381). */
  get viewerClip(): string | null {
    return this.#viewerClip;
  }

  /** The viewer's layered animation last frame (#384): each region's target clip and the posed layers, or null before its model loads. */
  get viewerAnimation(): ViewerAnimation | null {
    return this.#viewerAnimation;
  }

  /** Tunes the imported models' layered blend (the Action Lab, #384); kept for every later presenter. Presentation only. */
  setAnimationBlend(blend: AnimationBlend): void {
    this.#blend = blend;
    this.#units?.units.setBlend(blend);
  }

  /** Whether the development body overlay (#39) is shown. */
  get bodyOverlay(): boolean {
    return this.#bodyOverlay;
  }

  /** Keeps every landed sword blow's contact on its target (#1817), as the combat sandbox reads a fight. */
  setHitMarks(kept: boolean): void {
    if (this.#hitMarks === kept) { return; }
    this.#hitMarks = kept;
    if (this.#units) {
      this.#units.units.setHitMarks(kept);
      this.#units.replayMarks = null;
    }
  }

  /** Shows or hides each unit's authoritative body over its model (#39); kept for every later presenter. */
  setBodyOverlay(shown: boolean): void {
    this.#bodyOverlay = shown;
    this.#units?.units.setBodyOverlay(shown);
  }

  /** The hotbar as the touch face buttons mirror it. */
  get hotbarKey(): string {
    return this.#classHud.slotKey;
  }

  hotbarFaces(): { name: string; source: HTMLButtonElement }[] {
    return this.#classHud.slotFaces();
  }

  closeQuestDialog(): boolean { return this.#quests.closeDialog(); }

  closeQuestLog(): boolean { return this.#quests.closeLog(); }

  /** Focuses the chat field; typing there releases held movement. */
  openChat(): void {
    this.interaction.releasePointerLock();
    this.#chat.open();
  }

  closeLoot(): boolean { return this.#loot.close(); }

  closeBags(): boolean { return this.#bags.close(); }

  closeCharacter(): boolean { return this.#character.close(); }
  /** The quests `character` pinned to the HUD tracker in `world` (#1648), before entering it. */
  selectTrackedQuests(world: string, character: string): void { this.#quests.tracked.select(world, character); }

  /** Opens or closes the world map (M). */
  toggleWorldMap(): void {
    if (this.#worldMap) {
      this.#worldMap.toggle();
      return;
    }
    if (this.#worldMapLoading) return;
    const attachment = this.#lifecycle.attachmentSignal;
    if (!attachment || attachment.aborted) { return; }
    this.#worldMapLoading = true;
    const self = (): MapSelf | null => this.#lastSelf && { zone: this.#lastSelf.zone, x: this.#lastSelf.x, z: this.#lastSelf.z, yaw: this.#lastSelf.facing };
    void import("./world-map").then(({ WorldMap }) => {
      this.#worldMap = new WorldMap(this.#worldMapHost, self, () => (this.#arena ? null : this.#exploration.map));
      if (!attachment.aborted) { this.#worldMap.open(); }
    }).finally(() => { this.#worldMapLoading = false; });
  }

  closeWorldMap(): boolean {
    const open = this.#worldMap?.isOpen ?? false;
    this.#worldMap?.close();
    return open;
  }

  /** Whether bags, the character pane, loot, the vendor or the world map are open: a non-blocking overlay over gameplay controls. */
  get panelOpen(): boolean {
    return this.#bags.open || this.#character.open || this.#loot.open || this.#vendor.open
      || this.#quests.dialogOpen || this.#quests.logOpen || (this.#worldMap?.isOpen ?? false);
  }

  toggleOverlay(): void {
    this.#overlay.toggle();
  }

  #showArea(name: string): void {
    if (name === this.#shownArea) {
      return;
    }
    this.#shownArea = name;
    this.#elements.areaName.textContent = name;
  }

  /**
   * One frame: intent out, ticks, projection in, scene drawn. Throws when the projection lacks the viewer. The frame runs
   * as ordered stages over one reused context (#1060, `WORLD_FRAME_STAGES`).
   */
  frame(world: ZoneWorld, input: WorldInput, look: ViewerLook, deltaSeconds: number, now: number): void {
    const frame = this.#frame;
    frame.world = world;
    frame.input = input;
    frame.look = look;
    frame.deltaSeconds = deltaSeconds;
    frame.now = now;
    this.#stages.run(frame);
  }

  /** Input: the static scene once, then queued intents, the guard lane and movement out to the source. */
  #inputStage(frame: WorldFrame): void {
    const { world, input, now } = frame;
    const scene = this.#lifecycle.sceneForFrame();
    frame.scene = scene.scene;
    frame.sceneryFrame = scene.sceneryFrame;
    const { source } = world;
    this.#partySource = source;
    const latest = source.latestProjection();
    // The one switch (#1904): a viewer who fights by the fresh rules sends none of the earlier rules' fighting commands,
    // whichever key, button, touch control or panel queued one. The zone would refuse each; its fighter owns the fight.
    const fresh = this.freshFight;
    for (const { intent, onSent } of this.#intents.splice(0)) {
      const command = latest ? intent(latest) : null;
      if (command && fresh && earlierFightCommand(command, latest)) {
        onSent?.(null);
      } else if (command) {
        // Send first: an optional call would skip evaluating its argument when there is no callback.
        const sequence = source.sendCommand(command);
        onSent?.(sequence);
      }
    }
    this.interaction.updateGuard(input.padGuard ?? null);
    for (const command of this.#outbox.update({ ...this.interaction.movement(input), aim: this.#aim }, now, latest?.viewer.dead ?? false)) {
      source.sendCommand(command);
    }
    profilePhase("input");
  }

  /** Replication: the source advances, received projections fan out to the panels, and the latest one steers input. */
  #replicationStage(frame: WorldFrame): void {
    const { source, catalog } = frame.world;
    const receivedProjections = source.advance(this.#holdWorld ? 0 : frame.deltaSeconds);
    // A frame handed more projections than the rules can still read (a stepped or paused source catching up) reads
    // only the newest: the older views are gone, and reading one left the world with an error (#1852).
    const readable = wasm.retainedProjections();
    frame.received = receivedProjections.length > readable ? receivedProjections.slice(-readable) : receivedProjections;
    profilePhase("simulation");
    const connected = source.linkState() === "connected";
    frame.connected = connected;
    if (connected !== this.#lastLinkConnected) {
      this.#resetUnits();
      this.#lastLinkConnected = connected;
    }
    for (const received of frame.received) {
      this.#bags.update(received);
      this.#character.update(received);
      this.#loot.update(received);
      this.#waystone.update(received);
      this.#vendor.update(received);
      this.#quests.update(received);
      this.#chat.update(received);
      this.#party.update(received);
      this.#depthsLoot.update(received);
    }
    const projection = source.latestProjection();
    if (!projection) {
      throw new Error("The world source has no projection for the joined player.");
    }
    frame.projection = projection;
    frame.tick = projection.tick;
    this.#lastProjection = projection;
    this.#zone?.showVeins(projection.depletedVeins);
    this.interaction.observe(projection, catalog);
  }

  /** Units: the shared unit presenter samples the projections, and imported models, impacts and sound follow it. */
  #unitStage(frame: WorldFrame): void {
    const { world, projection, deltaSeconds, now, look } = frame;
    const { source, scenery, catalog } = world;
    const animate = this.#animate;
    frame.animate = animate;
    this.#seconds += deltaSeconds;
    if (this.#units?.viewerId !== projection.viewerId) {
      this.#units?.units.dispose();
      const units = new SharedUnits(world.scenery.unitPresenter(projection.viewerId));
      for (const model of this.#loadedModels) { units.modelReady(...model); }
      if (this.#blend) { units.setBlend(this.#blend); }
      if (this.#bodyOverlay) { units.setBodyOverlay(true); }
      if (this.#hitMarks) { units.setHitMarks(true); }
      if (this.#trainingGeometry) { units.setTrainingGeometry(true); }
      units.setLodBias(this.#lodBias);
      this.#units = { viewerId: projection.viewerId, units, pushed: null, replayMarks: null, residents: false, kitPlatforms: false, effectKits: false, workings: false };
    }
    const units = this.#units.units;
    const combat = source.combatOverlay?.();
    frame.combatOverlay = combat;
    if (!this.#units.kitPlatforms && this.#zone?.fortress?.drawn) {
      // The fortress kit's lifts (#591) replace the presenter's pillars once drawn.
      this.#units.kitPlatforms = true;
      units.setKitPlatforms(this.#zone.fortress.platforms);
    }
    if (!this.#gpuDrawn) { void this.#kitEffects.load(); }
    if (!this.#units.effectKits && this.#kitEffects.loaded) {
      this.#units.effectKits = true;
      units.setEffectKits(true);
    }
    // The workings kit's moving pieces replace the presenter's plain boxes once loaded.
    if (!this.#gpuDrawn) { void this.#kitPieces.load(wasm.pieceKeys); }
    if (!this.#units.workings && this.#kitPieces.loaded) {
      this.#units.workings = true;
      units.setWorkings(true);
    }
    const at = entitiesSelf(projection);
    // On WebGPU the whole world is resident (#1382): no region art streams in around the viewer.
    this.#zone?.approach(at);
    for (const model of this.#keepLoadedModels()) { units.modelReady(...model); }
    if (!this.#units.residents && this.#models.residentsLoaded()) {
      this.#units.residents = true;
      units.residentsReady();
    }
    for (const received of frame.received) {
      this.#classHud.receive(received, now);
      this.#combatHud.receive(received, now);
      if (frame.connected) { this.#pushProjection(units, received); }
    }
    const pushed = this.#units.pushed;
    // The join projection (and a paused source's) reaches the presenter without an advance.
    if (this.#units.pushed !== projection) { this.#pushProjection(units, projection); }
    // A replay can seek past any number of contact events. Replace only its retained marks
    // from the verified tick's prefix, once per projection or after toggling the marks.
    const playback = source.playback?.();
    if (!this.#gpuDrawn && this.#hitMarks && playback && this.#units.replayMarks !== projection) {
      units.replaceHitMarks(playback.hitContacts());
      this.#units.replayMarks = projection;
    }
    // A unit whose art no area named (a sandbox spawn) fetches it where it stands (#1821).
    if (this.#units.pushed !== pushed || frame.received.length > 0) {
      const wanted = units.unloadedArt();
      if (wanted.length > 0) { this.#zone?.requestUnitArt(wanted); }
    }
    if (combat) {
      units.predictCombat(combat, this.#seconds);
      if (this.#gpuDrawn) { this.#gpu?.predictCombat(combat); }
    }
    // The pushed projections' sound cues (#447); taken even while silent so none play late.
    const sounds = units.takeAudio();
    this.#sound?.apply(sounds);
    this.#orbit.update(deltaSeconds, !animate);
    profilePhase("projection");
    const { unitsPerMetre } = scenery.scenery;
    const shown = source.shown();
    frame.ownBody = shown.kind === "interpolated" ? shown.ownBody : null;
    // On WebGPU the world poses the units (#1382): the page's presenter lays out only where they stand (#1450).
    // The Interact prompt's cue (#1649) rings the one object it names; told only on a change.
    const cue = this.#currentPrompt(projection)?.cue ?? NO_CUE;
    if (this.#gpuDrawn) {
      this.#gpu?.setInteraction(this.#loot.open, this.#quests.dialogNpc ?? this.#vendor.npc ?? null);
      this.#gpu?.setInteractionCue(cue);
      this.#gpu?.setPlacing(this.#placing);
    } else {
      units.setInteraction(this.#loot.open, this.#quests.dialogNpc ?? this.#vendor.npc);
      units.setInteractionCue(cue);
      units.setPlacing(this.#placing);
    }
    const presented = units.frame(shown, projection, { seconds: this.#seconds, dt: deltaSeconds, reducedMotion: !animate, look, standOnly: this.#gpuDrawn });
    frame.presented = presented;
    // Only the isolated sandbox needs full sweep geometry for debugging and playback.
    // Even a page-hosted world must stay within its viewer's interest set.
    const sandbox = projection.zoneId === wasm.sandboxZoneId();
    const skeletons = this.#gpuDrawn && !this.#combatGeometry ? undefined
      : (sandbox ? source.fightSkeletons?.() : null)
        ?? (projection.viewer.fight ? wasm.projectedFightSkeletons(projection) : undefined);
    const fighters = skeletons?.fighters ?? null;
    const foes = skeletons?.foes ?? null;
    if (this.#combatGeometry) this.#hitboxes.combat(fighters, foes);
    this.#fightPlayers.clear();
    this.#fightFoes.clear();
    for (const fighter of fighters ?? []) this.#fightPlayers.set(fighter.player, fighter.parts);
    for (const foe of foes ?? []) this.#fightFoes.set(foe.creature, foe);
    // Lise's stray and flock (#1019) are farm sheep, not figures: the presenter poses them from the same sample.
    if (!this.#gpuDrawn) { this.#zone?.livestock.update(units.livestock(this.#seconds, animate)); }
    frame.effectNodes = presented.effectNodes;
    this.#zone?.fortress?.place(presented.platforms);
    if (!this.#gpuDrawn) {
      this.#kitEffects.update(presented.effects);
      this.#kitPieces.update(presented.pieces);
      this.#zone?.settlement.lean(presented.leans);
    }
    const viewerModel = this.#fightPlayers.has(projection.viewerId) ? undefined : presented.imported.find((unit) => unit.entity.kind === "player" && unit.entity.id === projection.viewerId);
    this.#viewerClip = viewerModel?.clip ?? null;
    this.#viewerAnimation = viewerModel ? { upper: [viewerModel.clip, viewerModel.time], lower: viewerModel.lower, layers: viewerModel.layers } : null;
    const projected: ProjectedUnit[] = [];
    const others: MinimapUnit[] = [];
    const dots = this.#minimapDots(projection);
    const anchors = frame.anchors;
    anchors.clear();
    let self: FrameSelf | null = null;
    const records = presented.records;
    for (const unit of presented.units) {
      const record = unit.record;
      if (record < 0) { continue; }
      const placement = { x: unit.feet[0], feetY: unit.feet[1], z: unit.feet[2], yawRadians: unit.yaw };
      anchors.set(entityKey(unit.entity), placement);
      projected.push(projectedUnit(records, record, placement, catalog));
      if (records.is(record, "player", projection.viewerId)) {
        self = { focus: [unit.feet[0], unit.centreY, unit.feet[2]], x: unit.feet[0], feetY: unit.feet[1], z: unit.feet[2], facing: unit.yaw };
        this.#showArea(scenery.areaAt(records.x(record), records.z(record))?.name ?? world.name ?? ZONE_NAME);
      } else {
        others.push(this.#minimapUnit(records, record, unitsPerMetre, dots));
      }
    }
    frame.others = others;
    this.#lastProjectedUnits = projected;
    if (this.#gpuDrawn) {
      // The WebGPU world poses, dresses and strikes its own figures from the same projections (#1382); the page keeps
      // the shared presenter only for where units stand (camera, markers, minimap) and for sound.
      frame.unitNodes = NO_NODES;
      this.#imported = [];
    } else {
      this.#drawUnits(frame, units, presented);
    }
    this.#fighters.update(fighters, projection.viewerId, Number(projection.tick), this.#seconds, foes,
      this.#stickFigures || this.#gpuDrawn ? null : this.#models.fitted, this.#models.freeHands);
    profilePhase("units");
    if (!self) {
      throw new Error("The projection is missing the viewer's own unit.");
    }
    frame.self = self;
    // Enter World making its figures in steps (#580): the rest of the frame waits until they exist.
    if (this.#lifecycle.preparation?.only === "figures") { frame.stopped = true; }
  }

  /** Keep each humanoid's identity and wardrobe. FreshFighters alone carries its items.
   * Only fit a wolf to a sampled zone pose. Earlier recordings retain their capsule body. */
  #unitArt(imported: readonly ImportedRequest[]): readonly ImportedRequest[] {
    if (!this.#fightPlayers.size && !this.#fightFoes.size) return imported;
    const result: ImportedRequest[] = [];
    for (const unit of imported) {
      const { kind, id } = unit.entity;
      const player = kind === "player" ? this.#fightPlayers.get(id) : undefined;
      const foe = kind === "creature" ? this.#fightFoes.get(id) : undefined;
      const lines = player?.capsules ?? foe?.capsules;
      if (!lines) {
        result.push(unit);
      } else if (!this.#stickFigures && unit.kind === "Ranger" && lines.length === 10) {
        const body = { ...unit, fightLines: lines, loadout: null, channel: null, placements: [] };
        if (player?.atRest && unit.layers.length) {
          const free = unit.layers.some(layer => /^(Climb|Ladder|Rope|Mantle|Emote)_/.test(layer.clip));
          result.push({ ...body, fightClip: free ? "free" : "gripped" });
        } else {
          result.push({ ...body, ...(player?.turns ? { fightTurns: player.turns } : {}), layers: [], clip: "", time: 0 });
        }
      } else if (!this.#stickFigures && unit.kind === "Wolf" && foe?.pose) {
        const { clip, time, feet, forward, height } = foe.pose;
        result.push({ ...unit, wolfLines: lines, clip, time, feet, heightMetres: height, pitch: 0,
          yaw: Math.atan2(forward[0], forward[1]), layers: [{ clip, time, weight: 1, mask: "all" }] });
      }
    }
    return result;
  }

  /** The three.js figures, spell effects and raid smoke of the presented units (the WebGL 2 client's; #1382). */
  #drawUnits(frame: WorldFrame, units: SharedUnits, presented: ReturnType<SharedUnits["frame"]>): void {
    const { world, projection, now, look } = frame;
    const { scenery } = world;
    // The posed casters' spell origins: the next frames' beams leave the staff's head from there (#612).
    this.#imported = this.#unitArt(presented.imported);
    units.setChannelOrigins(this.#models.update(this.#imported, { headwear: viewerHeadwear(look), hair: viewerHair(look), face: look.face ?? {}, physique: look.physique ?? null, detail: look.detail ?? null, sex: look.sex },
      // Enter World's prepare makes every figure in steps of its own, so their programs compile before the first frame (#580); a
      // world frame makes new ones within a budget (#1919).
      this.#lifecycle.preparation ? PREPARE_STEP_MS : UNIT_CREATE_BUDGET_MS));
    this.#spells.update(units.takeSpells(), frame.deltaSeconds);
    const roof = this.#roofOf(projection.raid ? (this.#raidSite(projection.units.count > 0 ? projection.units.position(0) : null)?.area ?? null) : null, scenery.scenery);
    this.#raidSmoke.update(projection.raid, roof?.top ?? null, roof?.span ?? [0, 0], now);
    frame.unitNodes = this.#plan ? NO_NODES : presented.nodes;
  }

  /** Camera: the orbit follows the viewer, rooms adapt the boom, and the listener follows the eye. */
  #cameraStage(frame: WorldFrame): void {
    const { self, projection, deltaSeconds, animate, scene, presented } = frame;
    const { unitsPerMetre } = frame.world.scenery.scenery;
    const review = this.#review;
    if (review) {
      this.#reviewCamera(frame, review);
      return;
    }
    this.#orbit.track(self.focus, deltaSeconds);
    this.#lastSelf = { zone: projection.zoneId, x: self.x, z: self.z, facing: self.facing };
    this.#zone?.inn.update(projection.doors, [self.x, self.feetY, self.z], deltaSeconds, !animate);
    // A walk-in cottage's roof lifts away while the viewer is inside it (#843).
    this.#zone?.outpost.hideCottages(this.#zone?.inn.cottagesInside([self.x, self.feetY, self.z]) ?? new Set());
    this.#raidSigns.update(projection.raid, this.#raidPrep, scene.surfaceY, unitsPerMetre);
    if (this.#framePending) {
      this.#framePending = false;
      this.#zone?.lookFirst(this.#orbit, self.focus, self.facing, scene.surfaceY);
    }
    const orbit = this.#orbit.view(self.focus, scene.surfaceY);
    // The arena and authored indoor rooms use an adaptive boom, retaining normal orbit controls.
    const indoor = this.#zone?.inn.camera(orbit, [self.x, self.feetY, self.z], deltaSeconds, !animate) ?? orbit;
    const view = this.#plan ? planPose(this.#plan) : this.#flyTo ?? (this.#arena ? clearSightLine(indoor, this.#zone?.occluders ?? []) : indoor);
    // A blow the viewer struck or took kicks the camera a moment (#900); zero under reduced motion.
    this.#poseCamera(frame, view, this.#plan || this.#flyTo ? NO_KICK : presented.kick);
  }

  /**
   * A played-back sandbox fight's free camera (#1784): the orbit about the chosen unit, a detached point the movement
   * keys fly, or straight down on the subject; no boom, kick or room adapts it.
   */
  #reviewCamera(frame: WorldFrame, review: ReviewCamera & { point: Vec3 | null }): void {
    const { self, deltaSeconds, scene } = frame;
    const anchor = review.unit ? frame.anchors.get(entityKey(review.unit)) : undefined;
    const subject: Vec3 = anchor && review.mode !== "follow" ? [anchor.x, anchor.feetY + 1, anchor.z] : self.focus;
    let focus = subject;
    if (review.mode === "detached") {
      const point = review.point ??= [...subject];
      const { forward, strafe } = frame.input.held;
      if (forward !== 0 || strafe !== 0) {
        const view = this.#orbit.view(point);
        const along = [view.target[0] - view.eye[0], view.target[2] - view.eye[2]];
        const length = Math.hypot(along[0]!, along[1]!) || 1;
        const [dx, dz] = [along[0]! / length, along[1]! / length];
        const step = DETACHED_SPEED * deltaSeconds;
        point[0] += (dx * forward - dz * strafe) * step;
        point[2] += (dz * forward + dx * strafe) * step;
      }
      focus = point;
    }
    this.#orbit.track(focus, deltaSeconds);
    const view = review.mode === "top-down"
      ? { eye: [focus[0], focus[1] + topDownHeight(this.#orbit.distance), focus[2] + 0.01] as Vec3, target: focus }
      : this.#orbit.view(focus, scene.surfaceY);
    this.#poseCamera(frame, view, NO_KICK);
  }

  /** Places the camera at `view` (shaken by `kick`) and updates what follows the posed camera: ambience, overlays, the listener. */
  #poseCamera(frame: WorldFrame, view: CameraView, kick: readonly [number, number, number]): void {
    const { projection, deltaSeconds, now, animate } = frame;
    const { unitsPerMetre } = frame.world.scenery.scenery;
    frame.view = view;
    this.#camera.position.set(view.eye[0] + kick[0], view.eye[1] + kick[1], view.eye[2] + kick[2]);
    this.#camera.lookAt(view.target[0] + kick[0], view.target[1] + kick[1], view.target[2] + kick[2]);
    this.#camera.updateMatrixWorld(true);
    if (this.#plan) { applyPlanProjection(this.#camera, this.#plan); }
    // Ambient creatures and the settlement props' node clips (#891: mill wheels, sails, signs, vanes and scarecrows)
    // sample by the posed camera's view and distance (#1095). Low world detail draws no ambient creatures.
    if (this.#worldDetail !== "low") { this.#zone?.ambient.update(this.#camera, this.#seconds, animate); }
    this.#zone?.settlement.update(this.#camera, this.#seconds, animate);
    this.interaction.positionOverlays(projection, unitsPerMetre, deltaSeconds, now);
    if (this.#sound) {
      const right = new THREE.Vector3().setFromMatrixColumn(this.#camera.matrixWorld, 0);
      this.#sound.listen(view.eye, [right.x, right.y, right.z]);
      this.#sound.pump();
    }
  }

  /** Scenery: static groups, ground, grass and kits stream around the eye, and the hour lights the scene. */
  #sceneryStage(frame: WorldFrame): void {
    if (this.#gpuDrawn) {
      this.#gpuSceneryStage(frame);
      return;
    }
    const { world, view, self, deltaSeconds, animate, tick } = frame;
    const outpostReady = (this.#zone?.outpost.drawn ?? false) && (this.#zone?.fortifications.drawn ?? false);
    const kits = { outpost: outpostReady, settlementProps: this.#zone?.settlement.drawn ?? false, nature: this.#zone?.nature.drawn ?? false, limestone: this.#zone?.standInDrawn("limestone") ?? false, climbing: this.#zone?.climbing.drawn ?? false, crag: this.#zone?.crag.drawn ?? false, workings: this.#zone?.standInDrawn("workings") ?? false, fortress: this.#zone?.fortress?.drawn ?? false };
    const batches = this.#zone?.sceneryBatches;
    // While the prebuild fills in turn, a round that filled one kind ends there: the next rounds do the rest (#1919).
    const streamed = this.#fillInTurn ? this.#streamed() : null;
    const filled = () => streamed !== null && streamed !== this.#streamed();
    if (batches) {
      const shown = { ...kits, dressed: this.#zone?.fortress?.drawn ? world.scenery.dressedProps?.() ?? NO_DRESSED : NO_DRESSED };
      // A few groups a call, most of them in about a millisecond: a round places groups for as long as its step lasts.
      const began = performance.now();
      let before: string | null;
      do {
        before = streamed === null ? null : this.#streamed();
        batches.stream(view.eye, shown);
      } while (before !== null && before !== this.#streamed() && performance.now() - began < PREPARE_STEP_MS);
      if (filled()) { return; }
    }
    const sceneFrame = frame.sceneryFrame.nodes(view.eye, { seconds: this.#seconds, animate, viewer: [self.x, self.feetY, self.z], kits, resident: batches ? (group) => batches.resident(group) : () => true });
    frame.sceneFrame = sceneFrame;
    // A map view's eye is high only to clear the terrain: its ground streams as if standing on it.
    const ground = this.#zone?.ground;
    if (ground) {
      ground.update(this.#plan ? [view.eye[0], 0, view.eye[2]] : view.eye, sceneFrame.shown, this.#fillInTurn ? PREPARE_STEP_MS : undefined);
      if (filled()) { return; }
    }
    if (!this.#plan) {
      this.#zone?.grass?.update(this.#camera, this.#elements.canvas.height, this.#fillInTurn ? GRASS_TILES_PER_ROUND : undefined);
      if (filled()) { return; }
    }
    // The sun cascades cast only what the kits draw: they keep off-screen casters whose shadow reaches the view (#1038).
    const sun = this.#lighting.sunShadowDirection;
    this.#zone?.nature.update(this.#camera, deltaSeconds, animate, sun, this.#lodBias);
    this.#zone?.climbing.update(this.#camera, deltaSeconds, animate, sun);
    this.#zone?.crag.update(this.#camera, deltaSeconds, animate, sun, this.#lodBias);
    this.#zone?.gather.update(this.#camera, deltaSeconds, animate, sun);
    for (const kit of this.#zone?.kits ?? []) { kit.update(this.#camera, deltaSeconds, animate, sun, this.#lodBias); }
    this.#zone?.fortress?.update(this.#camera, deltaSeconds, animate, this.#lodBias);
    // Dressed figures at their body's level of detail for this view (#1735), in the camera and the reflections alike.
    this.#models.levelFigures(this.#camera, this.#lodBias);
    this.#lastSceneryNodes = sceneFrame.nodes;
    // The batches draw the static groups and animated parts; the renderer only the water.
    this.#zone?.sceneryBatches?.show(sceneFrame.nodes);
    const rendered = this.#zone?.sceneryBatches?.undrawn(sceneFrame.nodes) ?? sceneFrame.nodes;
    frame.batchedNodes = sceneFrame.nodes.length - rendered.length;
    const nodes: RendererSceneNode[] = [];
    if (!this.#plan?.groundOnly) { appendAll(nodes, rendered); }
    appendAll(nodes, frame.unitNodes);
    this.#lastEffectNodes = frame.effectNodes;
    appendAll(nodes, this.#lastEffectNodes);
    frame.nodes = nodes;
    this.#lastUnitNodes = frame.unitNodes;
    const camera: RendererCamera = {
      viewMatrix: [...this.#camera.matrixWorldInverse.elements] as Matrix4Values,
      projectionMatrix: webGpuProjection(this.#camera),
    };
    frame.camera = camera;
    // The sky follows the zone's clock (#158); a debug presentation time overrides it.
    // Reduced motion steps the sky once per zone hour instead of drifting continuously (the shared `clock`).
    const hour = this.#presentationTime === null ? wasm.zoneSkyHour(tick, animate) : wasm.pagesHour(this.#presentationTime, true);
    const dayFraction = wasm.dayFraction(hour);
    frame.dayFraction = dayFraction;
    // The ambient life at the preset's ambient particles, thinned by its cosmetic budget (#1698).
    const life = (this.#graphics?.quality.ambientParticles ?? true) && animate && !this.#plan && this.#renderEffects;
    this.#ambientLife.update(view.eye, hour, deltaSeconds, life, this.#lighting.quality?.settings.cosmeticParticles ?? 1);
    const environment = environmentAt(ENVIRONMENT, dayFraction);
    frame.environment = environment;
    this.#lastEnvironment = environment;
    // The native client's lights at the same hour (#600): sun or moon, sky light, fog and the scenery's lamps.
    const interior = Math.max(this.#zone?.scene?.interior([self.x, self.feetY, self.z]) ?? 0, this.#zone?.inn.interior([self.x, self.feetY, self.z]) ?? 0);
    // The zone's weather by its clock (#1306); a map view stays clear, and reduced motion lets nothing fall.
    const moment = this.#plan ? NO_WEATHER : wasm.weatherAt(tick, this.#seconds, animate, this.#reviewWeather ?? undefined);
    this.#weather.update(animate && !this.#plan ? { weather: moment, hour, eye: view.eye, target: view.target, interior, seconds: this.#seconds } : null,
      deltaSeconds, this.#lighting.quality?.settings.cosmeticParticles ?? 1);
    this.#lighting.apply({
      hour,
      sky: true,
      interior,
      weather: { moment, sky: this.#weather.sky },
      fog: !this.#plan,
      viewer: this.#arena ? null : [self.x, self.z],
      // Low world detail lights no lamps or fires: each local light is shaded on every lit pixel near it.
      pointLights: this.#worldDetail === "low" ? null : this.#spells.lights(this.#zone?.inn.pointLights(this.#zone?.scene?.pointLights(this.#seconds, animate) ?? new Float32Array()) ?? this.#zone?.scene?.pointLights(this.#seconds, animate) ?? new Float32Array()),
      // Water ripples move with the presentation clock; reduced motion holds them still (#1342).
      seconds: animate ? this.#seconds : 0,
    });
    this.#lastInstanceBatches = sceneFrame.instanceBatches;
    this.#lastCamera = camera;
    profilePhase("scene");
  }

  /**
   * Scenery on WebGPU (#1382): the world streams, lights and draws its own from the projections' tick, so the page
   * keeps only what its interface reads: the frame's camera and hour, and empty draw lists.
   */
  #gpuSceneryStage(frame: WorldFrame): void {
    const { tick, animate } = frame;
    frame.sceneFrame = NO_SCENE_FRAME;
    frame.nodes = [];
    frame.batchedNodes = 0;
    const camera: RendererCamera = {
      viewMatrix: [...this.#camera.matrixWorldInverse.elements] as Matrix4Values,
      projectionMatrix: webGpuProjection(this.#camera),
    };
    frame.camera = camera;
    this.#lastCamera = camera;
    const hour = this.#presentationTime === null ? wasm.zoneSkyHour(tick, animate) : wasm.pagesHour(this.#presentationTime, true);
    frame.dayFraction = wasm.dayFraction(hour);
    frame.environment = environmentAt(ENVIRONMENT, frame.dayFraction);
    this.#lastEnvironment = frame.environment;
    profilePhase("scene");
  }

  /**
   * Render on WebGPU (#1382): the page's camera goes to the world, which draws on its own canvas at the next animation
   * frame, and the world says what its last one did. `prepare` waits here until the world's scene is uploaded.
   */
  #gpuRenderStage(frame: WorldFrame): void {
    const gpu = this.#gpu;
    if (!gpu) { return; }
    const { view, presented } = frame;
    // The camera stage's kick: a blow the viewer struck or took moves the eye and its target together.
    const kick = this.#plan || this.#flyTo ? NO_KICK : presented.kick;
    const eye: Vec3 = [view.eye[0] + kick[0], view.eye[1] + kick[1], view.eye[2] + kick[2]];
    const target: Vec3 = [view.target[0] + kick[0], view.target[1] + kick[1], view.target[2] + kick[2]];
    // The latest projection, should the unit stage not have handed it over (a restarted world, a paused source).
    this.#pushToGpu(frame.projection);
    const headwear = viewerHeadwear(frame.look);
    if (headwear !== this.#gpuHeadwear) {
      this.#gpuHeadwear = headwear;
      gpu.setHeadwear(headwear);
    }
    if (this.#lifecycle.preparation) {
      this.#lifecycle.preparation.pending.push(this.#gpuUploaded(gpu, eye, target, this.#lifecycle.preparation.signal));
      frame.stopped = true;
      return;
    }
    this.#showGpu(true);
    // A world that refused a projection stays failed until the page restarts or replaces it.
    if (this.#gpuState !== "failed") { this.#setGpuState(gpu.frame(eye, target, this.#perspectiveFov, frame.ownBody)); }
    profilePhase("render");
  }

  /** Resolves once the WebGPU world draws the entered zone from `eye`; rejects when it failed or took too long. */
  #gpuUploaded(gpu: GpuWorld, eye: Vec3, target: Vec3, signal?: AbortSignal): Promise<void> {
    const started = performance.now();
    return new Promise((resolve, reject) => {
      const poll = (): void => {
        if (signal?.aborted) { reject(signal.reason); return; }
        const state = this.#gpuState === "failed" ? "failed" : gpu.frame(eye, target, this.#perspectiveFov);
        if (state === "drawing") {
          this.#setGpuState(state);
          resolve();
        } else if (state === "failed") {
          this.#setGpuState(state);
          reject(new Error("The WebGPU world could not draw this zone."));
        } else if (performance.now() - started > GPU_UPLOAD_TIMEOUT_MS) {
          reject(new Error("The WebGPU world took too long to upload this zone."));
        } else {
          requestAnimationFrame(poll);
        }
      };
      requestAnimationFrame(poll);
    });
  }

  /**
   * `roots` ready to draw (#1758): those already submitted, and those whose kit materials compiled. A root joining after
   * the world's first frame (a kit streamed in, a figure arriving) first compiles its meshes' programs through
   * `Lighting.prepareMaterials`, which links them in parallel off the frame, and joins the drawn roots once they linked,
   * so no frame stalls compiling them.
   */
  #preparedRoots(roots: readonly THREE.Object3D[]): THREE.Object3D[] {
    const joining = roots.filter((root) => !this.#submittedRoots.has(root) && !this.#rootsCompiled.has(root) && !this.#rootsCompiling.has(root));
    if (joining.length > 0) {
      for (const root of joining) { this.#rootsCompiling.add(root); }
      void this.#lighting.prepareRoots(joining, this.#camera)
        .catch((error: unknown) => console.warn("Preparing a joining root's programs failed.", error))
        .finally(() => {
          for (const root of joining) {
            this.#rootsCompiling.delete(root);
            this.#rootsCompiled.add(root);
          }
          this.#rootsStale = true;
        });
    }
    return roots.filter((root) => this.#submittedRoots.has(root) || this.#rootsCompiled.has(root));
  }

  /** Render: the root registry (rebuilt only on a change) and the frame go to the renderer. */
  #renderStage(frame: WorldFrame): void {
    // Enter World running the HUD once behind the selection (#1919): nothing drawn or prepared for it.
    if (this.#lifecycle.preparation?.only === "hud") { return; }
    if (this.#gpuDrawn) {
      this.#gpuRenderStage(frame);
      return;
    }
    const { camera, nodes, sceneFrame, environment } = frame;
    if (this.#rootRegistry.refresh()) {
      this.#rootsStale = true;
      // A map shows the world without its inhabitants; a ground map only the terrain. The registry rebuilds when a map
      // view starts, changes or ends, and whenever a root joins.
      if (this.#plan) { this.#hideForPlan(this.#plan); }
    }
    const roots = this.#rootRegistry.roots;
    // No scene background: `Lighting` clears its own frame, and three would clear to the background again in each of its
    // passes, wiping the sky (#600). The environment's fog still fogs the unlit sprites.
    const rendererFrame = { camera, nodes, instanceBatches: this.#plan?.groundOnly ? [] : sceneFrame.instanceBatches, environment };
    if (this.#lifecycle.preparation) {
      // `prepare` (#547): the first world frame's programs and textures, without drawing it.
      const without = this.#prepareWithout;
      const prepared = without ? roots.filter((root) => root !== without) : roots.slice();
      const compiled = this.#prepareAlso.length > 0 ? [...prepared, ...this.#prepareAlso] : prepared;
      this.#lifecycle.preparation.pending.push(this.#renderer.prepare(rendererFrame, { roots: compiled }));
      // The prepare submitted these roots: the first drawn frame need not submit them again, which draws a whole extra
      // frame (#855). A selection frame drawn since detaches them, which the next world frame notices.
      this.#submittedRoots = new Set(prepared);
      this.#rootsStale = false;
      frame.stopped = true;
      return;
    }
    // Submitting roots adds them to the renderer's scene, and anything later added under a submitted root is drawn without
    // it; `renderImportedRoots` also draws a whole frame, so it runs only when the set of roots changes, not each time a
    // streamed cell, tile or group joins one (a doubled frame every few metres of walking).
    const detached = !this.#spells.root.parent || !this.#kitEffects.root.parent || !this.#kitPieces.root.parent || !this.#raidSmoke.root.parent || !this.#ambientLife.root.parent || !this.#weather.root.parent || !this.#raidSigns.root.parent;
    if (detached || this.#rootsStale) {
      const ready = this.#preparedRoots(roots);
      if (detached || !sameRoots(ready, this.#submittedRoots)) {
        this.#renderer.renderImportedRoots({ camera, roots: ready });
        this.#submittedRoots = new Set(ready);
      }
      // A root still compiling joins once it linked.
      this.#rootsStale = ready.length !== roots.length;
    }
    const work = this.#renderer.render(rendererFrame);
    this.#lastWork = work;
    profilePhase("render");
    if (profiling()) {
      profileFacts({
        ticks: frame.received.length, viewer: [frame.self.x, frame.self.z], heading: this.#orbit.heading, nodes: nodes.length, instanceBatches: sceneFrame.instanceBatches.length,
        created: { objects: work.objectCreateCount, geometries: work.geometryCreateCount, materials: work.materialCreateCount, instanceUploads: work.instanceUploadCount },
      });
    }
  }

  /** HUD: combat, class and progression bars, quest markers, the sky fallback, the minimap and the overlay. */
  #hudStage(frame: WorldFrame): void {
    const { projection, now, self, view } = frame;
    const { scenery, catalog } = frame.world;
    this.#combatHud.update(projection, now);
    this.#classHud.update(projection, catalog, now, frame.combatOverlay);
    this.#weaponMode.textContent = projection.viewer.weaponDrawn
      ? "Combat · Sheathe weapon [H]"
      : "Exploration · Draw weapon [H]";
    this.#weaponMode.dataset.mode = projection.viewer.weaponDrawn ? "combat" : "exploration";
    this.#weaponMode.disabled = projection.viewer.dead;
    const prompt = this.#currentPrompt(projection);
    const line = prompt?.line ?? "";
    if (this.#interactPrompt.textContent !== line) { this.#interactPrompt.textContent = line; }
    if (this.#interactPrompt.hidden !== (prompt === null)) { this.#interactPrompt.hidden = prompt === null; }
    const blocked = prompt?.blocked ? "true" : "false";
    if (this.#interactPrompt.dataset.blocked !== blocked) { this.#interactPrompt.dataset.blocked = blocked; }
    this.#progressionHud.update(projection, now);
    this.#minimap.update(scenery.scenery, { x: self.x, z: self.z });
    this.#placeNameplates(frame);
    this.#quests.placeMarkers(this.#markerPoints(frame.anchors, projection));
    // The atmosphere draws the sky (#600); the CSS sky remains only where the browser cannot draw it.
    const cssSky = !this.#gpuDrawn && !this.#lighting.drawsSky;
    if (this.#elements.sky.hidden === cssSky) { this.#sky.show(cssSky); }
    if (cssSky) { this.#sky.update(this.#horizon(view.eye, view.target), frame.dayFraction); }
    // A night raid's approximate disturbance area while its assault runs (#530), as `minimap::disturbance` places it.
    const disturbance = panelViews(projection).disturbance;
    // Discovered landmarks and approximate quest areas (#983); the arena has neither.
    const exploration = this.#arena ? null : minimapExploration(this.#exploration.update(projection), self);
    this.#minimap.draw({ x: self.x, z: self.z }, this.#orbit.heading, self.facing, frame.others, disturbance, exploration);
    this.#frameRate.sample(now);
    this.#overlay.update({
      fps: this.#frameRate.fps,
      frameMs: this.#frameRate.frameMs,
      nodes: frame.nodes.length + frame.batchedNodes + frame.sceneFrame.instanceBatches.length,
      staticNodes: frame.scene.stats.staticNodes,
      visibleStaticNodes: frame.sceneFrame.visibleBatches,
      staticVertices: frame.scene.stats.staticVertices,
      units: frame.presented.units.length,
      work: this.#lastWork,
    }, now);
  }

  /**
   * Panels: bags, the character pane and loot redraw from the latest projection only when it or the shared bag state
   * changed (#1060); every received projection already reached all panels in the replication stage.
   */
  #panelStage(frame: WorldFrame): void {
    const { projection } = frame;
    if (!this.#panelGate.changed(projection, this.#bags.state.changes)) { return; }
    this.#bags.update(projection);
    this.#character.update(projection);
    this.#loot.update(projection);
  }

  /** Hides a map view's inhabitants (and on a ground map everything but the ground), and shows what it no longer hides. */
  #hideForPlan(plan: PlanView): void {
    const roots = this.#rootRegistry.roots;
    for (let index = 0; index < roots.length; index += 1) {
      const root = roots[index]!;
      const role = this.#rootRegistry.role(index);
      if (role === "inhabitant" || (plan.groundOnly && role !== "ground")) {
        root.visible = false;
        this.#planHidden.add(root);
      } else if (this.#planHidden.delete(root)) {
        root.visible = true;
      }
    }
  }

  /** Drops every per-unit and visual state; the next frame pushes the latest projection again. */
  #resetUnits(): void {
    this.#nameplates.clear();
    if (this.#units) {
      this.#units.units.reset();
      this.#units.units.takeAudio();
      this.#units.pushed = null;
    }
    if (this.#gpuDrawn) { this.#gpu?.reset(); }
    this.#sound?.reset();
  }

  #pushProjection(units: SharedUnits, projection: ProjectionView): void {
    const ingested = ingestedProjection(projection);
    if (ingested && this.#units) {
      units.setCombatMarks(!this.#gpuDrawn);
      units.push(ingested, this.#seconds, presentedCombat(projection));
      this.#units.pushed = projection;
      if (this.#gpuDrawn) { this.#pushToGpu(projection); }
    }
  }

  /**
   * Hands `projection` to the WebGPU world (#1382). One it refuses (content it does not carry) ends its drawing of
   * this world: the page hears `failed` and offers the retry or WebGL 2.
   */
  #pushToGpu(projection: ProjectionView): void {
    if (!this.#gpu || this.#gpuState === "failed") { return; }
    try {
      this.#gpu.push(projection);
    } catch (error) {
      console.error("The WebGPU world refused a projection.", error);
      this.#setGpuState("failed");
    }
  }

  #setGpuState(state: GpuWorldState): void {
    if (state === this.#gpuState) { return; }
    this.#gpuState = state;
    this.onGpuState?.(state);
  }

  /** What the WebGPU world did on the last world frame; `empty` on WebGL 2 and outside a world it draws. */
  get gpuState(): GpuWorldState {
    return this.#gpuState;
  }

  /** Which overhead nameplates show and their size (`hud.nameplates`, `hud.nameplate_scale`, #1651). */
  setNameplates(mode: NameplateMode, scale: number): void {
    this.#nameplates.setOptions(mode, scale);
  }

  /**
   * The overhead nameplates over this frame's units (#1651), from the camera this frame drew with: the shared rules
   * pick and arrange them, the layer moves its pooled plates. A map view hides them with the units.
   */
  #placeNameplates(frame: WorldFrame): void {
    if (this.#plan) {
      this.#nameplates.clear();
      return;
    }
    const { projection, view } = frame;
    const canvas = this.#elements.canvas;
    const width = canvas.clientWidth;
    const height = canvas.clientHeight;
    const point = this.#platePoint;
    const camera = this.#camera;
    const project = (at: readonly [number, number, number]) => {
      point.set(at[0], at[1], at[2]).project(camera);
      return point.z > -1 && point.z < 1 ? { x: ((point.x + 1) / 2) * width, y: ((1 - point.y) / 2) * height } : null;
    };
    // The selection's locally predicted health, as the target frame shows it until the zone answers.
    const combat = frame.combatOverlay;
    const target = projection.viewer.target;
    const health = combat?.[8] ?? -1;
    const provisional = target?.kind === "creature" && target.id === combat?.[6] && health >= 0
      ? { key: `creature:${target.id}`, health } : undefined;
    this.#nameplates.setReducedMotion(!this.#animate);
    this.#nameplates.update(projection, this.#quests.markedNpcs(), frame.presented.units, project, view.eye, { width, height }, provisional);
  }

  /** Screen anchors above every projected NPC, from the camera this frame drew with; over its nameplate when it has one. */
  #markerPoints(anchors: ReadonlyMap<string, { x: number; feetY: number; z: number }>, projection: ProjectionView): MarkerPoint[] {
    const canvas = this.#elements.canvas;
    const width = canvas.clientWidth;
    const height = canvas.clientHeight;
    const point = new THREE.Vector3();
    const units = projection.units;
    const points: MarkerPoint[] = [];
    for (let index = 0; index < units.count; index += 1) {
      if (units.kind(index) !== "npc") {
        continue;
      }
      const npc = units.id(index);
      const plated = this.#nameplates.markerPoints.get(npc);
      if (plated) {
        points.push({ npc, x: plated.x, y: plated.y, onScreen: true });
        continue;
      }
      const anchor = anchors.get(entityKey({ kind: "npc", id: npc }));
      if (!anchor) {
        continue;
      }
      point.set(anchor.x, anchor.feetY + MARKER_HEIGHT_METRES, anchor.z).project(this.#camera);
      const onScreen = point.z > -1 && point.z < 1 && Math.abs(point.x) <= 1.05 && Math.abs(point.y) <= 1.05;
      points.push({ npc, x: ((point.x + 1) / 2) * width, y: ((1 - point.y) / 2) * height, onScreen });
    }
    return points;
  }

  /** The raid site a player whose position is `at` (units) sees (#1019): the nearest; the night raid target without one. */
  #raidSite(at: readonly number[] | null | undefined): RaidSiteSpots | null {
    return at ? raidSiteAt(this.#raidSites, at[0]!, at[2]!) : (this.#raidSites[0] ?? null);
  }

  /** The roof of the barn nearest the raid target's area (units), from the scenery's props. */
  #roofOf(objective: { x: number; z: number } | null, scenery: ZoneWorld["scenery"]["scenery"]): { top: [number, number, number]; span: [number, number] } | null {
    if (!objective) {
      return null;
    }
    const key = `${objective.x},${objective.z}`;
    if (this.#raidRoof?.key !== key) {
      const barn = scenery.props
        .filter((prop) => prop.kind === "barn")
        .sort((a, b) => Math.hypot(a.position[0] - objective.x, a.position[2] - objective.z) - Math.hypot(b.position[0] - objective.x, b.position[2] - objective.z))[0];
      if (!barn) {
        return null;
      }
      const unit = scenery.unitsPerMetre;
      this.#raidRoof = {
        key,
        top: [barn.position[0] / unit, (barn.position[1] + 2 * barn.halfExtents[1]) / unit, barn.position[2] / unit],
        span: [(1.4 * barn.halfExtents[0]) / unit, (1.4 * barn.halfExtents[2]) / unit],
      };
    }
    return this.#raidRoof;
  }

  #minimapUnit(units: UnitRecords, index: number, unitsPerMetre: number, dots: ReadonlyMap<string, MinimapDotClass>): MinimapUnit {
    const dot = dots.get(entityKey({ kind: units.kind(index), id: units.id(index) })) ?? (units.has(index, "dead") ? "dead" : "neutral");
    return { x: units.x(index) / unitsPerMetre, z: units.z(index) / unitsPerMetre, dot };
  }

  /** Each projected unit's minimap dot class (`mmorpg-client-model`'s `minimap::dot_class`, #1280), once per projection. */
  #minimapDots(projection: ProjectionView): ReadonlyMap<string, MinimapDotClass> {
    if (this.#dots.projection !== projection) {
      this.#dots = { projection, classes: new Map(panelViews(projection).minimapDots.map(({ entity, class: dot }) => [entityKey(entity), dot])) };
    }
    return this.#dots.classes;
  }

  /** The horizon's height on screen as a fraction from the top, for the CSS sky. */
  #horizon(eye: Vec3, target: Vec3): number {
    const dx = target[0] - eye[0];
    const dz = target[2] - eye[2];
    const length = Math.hypot(dx, dz) || 1;
    const far = new THREE.Vector3(eye[0] + (dx / length) * 5_000, eye[1], eye[2] + (dz / length) * 5_000);
    far.project(this.#camera);
    return (1 - far.y) / 2;
  }

  /** Adapts the last renderer frame to the interaction's pick. */
  #pickAt(event: PointerEvent, centred: boolean): ReturnType<WorldPicking["pick"]> {
    const rect = this.#elements.canvas.getBoundingClientRect();
    const point = new THREE.Vector2(
      centred ? 0 : ((event.clientX - rect.left) / rect.width) * 2 - 1,
      centred ? 0 : 1 - ((event.clientY - rect.top) / rect.height) * 2,
    );
    // A free click on an enemy recaptures look just like a click on the ground.
    const viewerId = this.#lastProjection?.viewerId;
    const selectablePlayers = new Set<number>();
    const units = this.#lastProjection?.units;
    for (let index = 0; units && index < units.count; index += 1) {
      if (units.kind(index) === "player" && units.id(index) !== viewerId && !units.has(index, "dead")) { selectablePlayers.add(units.id(index)); }
    }
    const picked = this.#gpuDrawn ? this.#gpuPick(event, centred, rect, selectablePlayers) : this.#picking.pick(point, this.#camera, this.#lastSceneryNodes, this.#lastUnitNodes, this.#lastInstanceBatches, this.#models.pickables(), [...(this.#zone?.inn.pickables() ?? []), ...[this.#zone?.outpost, this.#zone?.fortifications, this.#zone?.settlement].flatMap((kit) => kit?.pickables() ?? [])], selectablePlayers, { width: rect.width, height: rect.height, pointerType: event.pointerType });
    if (picked && picked.kind !== "door" && this.freshFight
      && earlierFightCommand({ kind: "select-target", target: picked }, this.#lastProjection)) { return null; }
    return picked;
  }

  /**
   * What the WebGPU world's last frame shows under the pointer (#1382), by the native client's picking; the viewer's own
   * figure and dead players are not selectable, as on WebGL 2.
   */
  #gpuPick(event: PointerEvent, centred: boolean, rect: DOMRect, selectablePlayers: ReadonlySet<number>): ReturnType<WorldPicking["pick"]> {
    const picked = this.#gpu?.pick(centred ? rect.left + rect.width / 2 : event.clientX, centred ? rect.top + rect.height / 2 : event.clientY) ?? null;
    return picked?.kind === "player" && !selectablePlayers.has(picked.id) ? null : picked;
  }

  /**
   * Prefetches by selection intent (#412): area `entry`'s art now; then, one piece at a time,
   * `others` (other characters' saved areas) and `entry`'s neighbours.
   */
  prefetchSelection(entry: number, others: readonly number[]): void {
    this.#zone?.prefetchSelection(entry, others, this.#selectionLoading());
  }

  /**
   * How many of area `id`'s art pieces have settled (loaded or failed) out of how many. On WebGPU: the presentation's
   * bundle files, whatever the area.
   */
  artProgress(id: number | null): { loaded: number; total: number } {
    if (this.#gpuDrawn && this.#gpu) {
      const { loaded, total } = this.#gpu.bundleProgress;
      return { loaded, total };
    }
    return this.#zone?.artProgress(id) ?? { loaded: 0, total: 0 };
  }

  /**
   * Whether area `id`'s entry-blocking art (its inn, if any) has settled; false before the world loads. On WebGPU:
   * whether every bundle file was handed over, since its scene is built whole.
   */
  entryArtReady(id: number): boolean {
    if (this.#gpuDrawn && this.#gpu) {
      const { loaded, total, failed } = this.#gpu.bundleProgress;
      return loaded === total && !failed;
    }
    return this.#zone?.entryArtReady(id) ?? false;
  }

  /** Called whenever another art piece settles. */
  set onArtProgress(callback: (() => void) | null) {
    this.#lifecycle.onArtProgress = callback;
  }

  /** Debug-only hooks for screenshots and measurements; the simulation never sees them. */
  debugApi() {
    return {
      /** The garment library's cache work and the dressed characters' draws (#1332). */
      garments: () => this.#models.garmentWork(),
      setPresentationTime: (seconds: number | null) => {
        if (seconds !== null && !Number.isFinite(seconds)) {
          throw new Error("Presentation time must be finite");
        }
        this.#presentationTime = seconds;
        // The WebGPU world draws its own sky: the same hour, for review shots on either renderer (#1530).
        this.#gpu?.setReviewHour(seconds === null ? null : wasm.pagesHour(seconds, true));
      },
      presentationFrame: () => ({
        environment: this.#lastEnvironment,
        effectNodes: structuredClone(this.#lastEffectNodes),
        work: this.#lastWork,
        vertexColoredNodes: this.#lastSceneryNodes.filter((node) => node.geometry.kind === "mesh" && node.geometry.colors?.length).length,
        emissiveNodes: this.#lastSceneryNodes.filter((node) => node.emissive !== undefined).length,
      }),
      trainingGeometryDrawn: () => this.#gpuDrawn
        ? this.#gpu?.report().trainingGeometry === true
        : this.#lastEffectNodes.some(({ id }) => id === "fx-training-guides"),
      flyTo: (name: string) => {
        const viewpoint = DEBUG_VIEWPOINTS[name];
        if (!viewpoint) {
          throw new Error(`Unknown viewpoint ${name}.`);
        }
        this.#flyTo = viewpoint;
      },
      flyToPose: (eye: Vec3, target: Vec3) => {
        this.#flyTo = { eye, target };
      },
      /** Review only (#1530): hides or shows the water effects (render-engine#229) on either renderer. */
      setWaterEffects: (shown: boolean) => {
        this.#lighting.setWaterEffects(shown);
        this.#gpu?.setWaterEffects(shown);
      },
      /**
       * Review only (#1698): hides or shows the fog's sun glow and the ambient life on either renderer, and on WebGPU
       * the ambient occlusion and bloom (WebGL 2 has neither).
       */
      setRenderEffects: (shown: boolean) => {
        this.#renderEffects = shown;
        this.#lighting.setSunGlow(shown);
        this.#gpu?.setRenderEffects(shown);
      },
      /** Review only (#1306): draws this weather at full strength (`rain.light`, `rain.heavy`, `storm`, `fog`, `leaves`, `clear`) on either renderer; null follows the zone. */
      setWeather: (name: string | null) => {
        this.#reviewWeather = name;
        this.#gpu?.setReviewWeather(name);
      },
      /** Review only (#1705): hides or shows the foliage wind and colour grade on either renderer, and on WebGPU the backlit leaves, alpha-to-coverage and kept back faces. */
      setFoliageEffects: (shown: boolean) => {
        this.#foliageEffects = shown;
        this.#applyFoliageLook();
        this.#lighting.setFoliageEffects(shown);
        this.#gpu?.setFoliageEffects(shown);
      },
      /** Stops (or resumes) advancing the world source, so captures at several poses see one zone state (#753). */
      holdWorld: (hold: boolean) => {
        this.#holdWorld = hold;
      },
      follow: () => {
        this.#flyTo = null;
      },
      controls: () => ({ mode: { kind: "free-look" }, pointer: this.interaction.pointerOwner, heading: this.#orbit.heading }),
      /**
       * Turns the follow camera to a heading in radians, as a mouse drag would (#1852): with no lock on a target
       * (#1320) an aimed ability leaves along the camera's heading.
       */
      lookAlong: (heading: number) => {
        this.#orbit.lookAlong(heading);
      },
      /** Named areas with their bounds in simulation units, for tools that walk the regions. */
      areas: () => structuredClone(this.#zone?.scenery.scenery.areas ?? []),
      /** Starts every area's art and every placed kit, which otherwise stream in around the character. */
      fetchAllArt: () => this.#zone?.fetchAllArt(),
      /** An orthographic map of the world alone (no units or fog) over an XZ rectangle in metres; `null` leaves it. */
      planView: (plan: PlanView | null) => {
        this.#plan = plan;
        this.#rootRegistry.markDirty();
        if (!plan) {
          this.#camera.fov = this.#perspectiveFov;
          this.#camera.updateProjectionMatrix();
          for (const root of this.#planHidden) { root.visible = true; }
          this.#planHidden.clear();
        }
      },
      reliefAt: (x: number, z: number) => {
        const reliefAt = this.#zone?.scenery.reliefAt;
        if (!reliefAt) { throw new Error("Scenery is not loaded"); }
        return reliefAt(x, z);
      },
      /** Node IDs the last frame drew for one unit, e.g. `unit-creature-108`: includes `<identity>-model` while the unit is drawn by its imported Quaternius model. */
      unitNodeIds: (identity: string) => [
        ...this.#lastUnitNodes.filter((node) => node.id.startsWith(`${identity}-`)).map((node) => node.id),
        ...(this.#models.has(identity) ? [`${identity}-model`] : []),
      ],
      /** The imported model's actual clip, clip time, root and bone world positions, or null. */
      unitModelPose: (identity: string) => this.#models.pose(identity),
      /** The viewer's layered clips last frame (#384), including a local wind-up (Atlas 6.6.10), or null. */
      viewerAnimation: () => structuredClone(this.#viewerAnimation),
      /** Copies of actual submitted geometry transforms, never a simulation control. */
      unitNodes: (identity: string) => structuredClone(this.#lastUnitNodes.filter((node) => node.id.startsWith(`${identity}-`))),
      /** The walk-in inn (#158): whether its bundle loaded and which entries the last frame showed. */
      inn: () => this.#zone?.inn.observe(presentationAssets().innBundle) ?? null,
      /** The Outpost kit buildings (#420): whether their modules loaded and which are placed. */
      outpost: () => this.#zone?.outpost.observe() ?? null,
      /** The Battle Royale fortress kit (#591): whether it is drawn, its entries, pieces and drawn levels. */
      fortress: () => this.#zone?.fortress?.observe() ?? null,
      /** Greyhaven's trees, rocks and bushes (#49): whether the bundle loaded, and how many instances each entry level draws. */
      nature: () => this.#zone?.nature.observe() ?? null,
      /** Greyhaven's ladders, ropes and ivy (#621): whether the climbing kit loaded, and how many instances each part level draws. */
      climbing: () => this.#zone?.climbing.observe() ?? null,
      ground: () => this.#zone?.ground?.observe() ?? null,
      /** The grass field (#1760): its tiles, squares in view and blades drawn last frame, or null without one. */
      grass: () => this.#zone?.grass?.observe() ?? null,
      /** The ambient animals (#419): whether they loaded, and each one's entry, clip and feet. */
      ambient: () => this.#zone?.ambient.observe() ?? null,
      /** The strike and spell effect bundles (#894): whether they loaded, their entries and the effects last shown. */
      kitEffects: () => this.#kitEffects.observe(),
      spellEffects: () => this.#spells.observe(),
      kitPieces: () => this.#kitPieces.observe(),
      /** The units of the last projection (kind, id, creature family, position in metres). */
      projectedUnits: () => this.#lastProjectedUnits,
      /** The projected animal (wolf, boar, vermin) nearest to a point in metres, or null. */
      nearestAnimal: (x: number, z: number) => nearestAnimal(this.#lastProjectedUnits, x, z),
      stats: () => ({
        presentationFingerprint: this.#zone?.scenery.scenery.presentationFingerprint ?? null,
        buildMs: Number((this.#zone?.buildMs ?? 0).toFixed(1)),
        scene: this.#zone?.scene?.stats ?? null,
        frame: this.#overlay.latest,
        self: this.#lastSelf,
      }),
      /** The decoded projection the last frame drew: its tick, viewer and entities in units. */
      projection: () => {
        const projection = this.#lastProjection;
        return projection && {
          tick: Number(projection.tick),
          viewerId: projection.viewerId,
          entities: Array.from({ length: projection.units.count }, (_, index) => ({
            kind: projection.units.kind(index), id: projection.units.id(index), position: projection.units.position(index), facing: projection.units.facing(index),
          })),
        };
      },
    };
  }
}

/** The viewer's chosen headwear for the imported Ranger (#374); no choice is no hat. */
function viewerHeadwear(look: ViewerLook): Headwear {
  const style = look.headwear;
  return style === "class" || style === "wayfarer-hood" || style === "ranger-cap" || style === "ironcrest-helm" ? style : "none";
}

/** The viewer's hair (#376) and facial hair (#1373); a look without a choice keeps the starter hair, clean-shaven. */
function viewerHair(look: ViewerLook): Hair {
  const facial = look.facialHair && look.facialHair !== "clean-shaven" ? look.facialHair : null;
  const facialColor = look.facialHairColor && look.facialHairColor !== "hair" ? look.facialHairColor : undefined;
  return { style: look.hair ?? "parted", color: look.hairColor ?? "brown", facial, ...(facialColor ? { facialColor } : {}) };
}
