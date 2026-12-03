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
import { entityKey } from "../entity-ref";
import { ingestedProjection, viewerIndex, type StrikeHeight, type ProjectionView, type UnitRecords } from "../replication";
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
  type HeldIntent,
  type Vec3,
} from "./orbit-camera";
import { SceneryFrame, buildSceneryScene, type DrawnKits, type SceneryScene } from "./scenery-nodes";
import { markStartup } from "../startup-marks";
import { EntryPrebuild, STATIC_PARTS, type DerivedParts, type EntryPreview, type PrebuildWork } from "./entry-prebuild";
import { FrameStages, PanelGate, RootRegistry, emptyFrameWork, fixedRootEntry, rootEntry, type FrameWork } from "./frame-stages";
import type { GreyhavenLighting } from "./lighting";
import type { GpuWorld, GpuWorldState } from "./gpu-world";
import { ImpactEffects } from "./impact-effects";
import { HitboxOverlay } from "./hitbox-overlay";
import type { HitboxView } from "../generated/mmorpg-wasm/mmorpg_wasm.js";
import { KitEffects } from "./kit-effects";
import { RaidSmoke } from "./raid-smoke";
import { type RaidSiteSpots, raidSiteAt } from "./raid-aid";
import type { RaidPrepSpots } from "./raid-prep";
import { RaidSigns } from "./raid-signs";
import { WalkInBuildings } from "./walk-in-buildings";
import { ZoneLifecycle } from "./zone-lifecycle";
import { KitModules, OUTPOST_BUNDLE, SETTLEMENT_BUNDLE, type KitPlacement } from "./kit-modules";
import { useBundleKtx2Loader } from "./static-bundle";
import { BatchedScenery } from "./static-batches";
import { CompositionKit } from "./composition-kit";
import { Ground } from "./ground";
import { Grass } from "./grass";
import { PlacedKit, type PlacedKitSource } from "./placed-kit";
import { AmbientAnimals } from "./ambient-animals";
import { Livestock } from "./livestock";
import { ArtPrefetch } from "./art-prefetch";
import { isOutpostArea, kitNearArea, kitNearPoint, shelteredOutpost } from "./crater-streaming";
import { SkyLayer } from "./sky";
import { SharedUnits, type AnimationBlend, type ImportedModelKind, type Loadout, type ViewerAnimation, type ViewerLook } from "./unit-presenter";

import { BagsPanel, type BagsElements } from "./units/bags-panel";
import { CharacterPane, type CharacterElements } from "./units/character-pane";
import type { GraphicsPreferences, WorldDetail } from "../settings/preferences";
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
import { WorldInteraction, type Intent } from "./world-interaction";
import { WorldPicking } from "./units/world-picking";
import { carriedItems, QuaterniusUnits, type FaceFeature, type Hair, type Headwear } from "./units/quaternius-units";
import type { ContentCatalog } from "./catalog";
import type { Area } from "./scenery";
import type { WorldSource, ZoneWorld } from "./world-source";
import type { AudioPreferences, WorldSound } from "./world-sound";
import { profileFacts, profilePhase, profiling } from "./frame-profile";

/**
 * The in-world presentation: static scenery, animated units, the orbit
 * camera and its input, the CSS sky, the minimap and the F3 overlay. It reads
 * decoded player-scoped projections from the world source and sends intent
 * through the movement outbox; it owns no gameplay rules.
 */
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
  depthsLoot: DepthsLootElements;
  party: PartyElements;
  chat: ChatElements;
  /** Action bar, unit frames, cast bars and combat text. */
  classHud: HTMLElement;
};

/** Outside every named area the HUD names the zone itself. */
const ZONE_NAME = "Greyhaven Vale";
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

type Box = { min: Vec3; max: Vec3 };

/** Structure collider boxes in metres, for choosing an unobstructed first view. */
function occluders(world: ZoneWorld): Box[] {
  const { props, unitsPerMetre } = world.scenery.scenery;
  const margin = 0.4;
  return props.flatMap((prop) => {
    const collider = prop.collider;
    if (!collider) {
      return [];
    }
    const [cx, cy, cz] = collider.center.map((value) => value / unitsPerMetre) as Vec3;
    const [hx, hy, hz] = collider.halfExtents.map((value) => value / unitsPerMetre) as Vec3;
    return [{ min: [cx - hx - margin, cy - hy, cz - hz - margin], max: [cx + hx + margin, cy + hy + margin, cz + hz + margin] }];
  });
}

/** Whether the sight line from `target` to `eye` passes through a box (sampled). */
function obstructed(boxes: readonly Box[], target: Vec3, eye: Vec3): boolean {
  for (const t of [0.35, 0.6, 0.8, 1]) {
    const point = [0, 1, 2].map((axis) => target[axis]! + (eye[axis]! - target[axis]!) * t) as Vec3;
    if (boxes.some((box) => point.every((value, axis) => value >= box.min[axis]! && value <= box.max[axis]!))) {
      return true;
    }
  }
  return false;
}

/** `padGuard` is the lane a pad holding the guard trigger aims, or `null` (#156); `rolls` counts dodge-roll presses (#516) like `jumps`. */
export type WorldInput = { held: HeldIntent; jumps: number; rolls?: number; padGuard?: StrikeHeight | null };

const NO_DRESSED = new Uint32Array();

/** Areas within this distance of the player (60 m) have their art fetched ahead of arrival. */
const STREAM_RADIUS_UNITS = 6_000;

/** The viewer's feet XZ in a projection. */
function entitiesSelf(projection: ProjectionView): [number, number] | null {
  const self = viewerIndex(projection);
  return self >= 0 ? [projection.units.x(self), projection.units.z(self)] : null;
}

type Bounds = { minXz: readonly [number, number]; maxXz: readonly [number, number] };
type AreaBounds = Bounds & { id: number };

/** Squared XZ gap between two boxes (0 when they touch or overlap). */
function boxGapSquared(a: Bounds, b: Bounds): number {
  const dx = Math.max(a.minXz[0] - b.maxXz[0], 0, b.minXz[0] - a.maxXz[0]);
  const dz = Math.max(a.minXz[1] - b.maxXz[1], 0, b.minXz[1] - a.maxXz[1]);
  return dx * dx + dz * dz;
}

/**
 * Greyhaven's art in pieces (#240): the Ranger, each creature model and the inn load once on
 * first need. A region needs the Ranger, its creatures' models and, for the area the inn stands
 * in, the inn. A failed piece settles too; units awaiting that piece stay hidden. Selection
 * orders the loads by intent (#412, `ArtPrefetch`).
 */
class RegionArt {
  readonly #world: ZoneWorld;
  readonly #innArea: number | null;
  /** The areas the Outpost kit buildings (#420) stand in. */
  readonly #outpostAreas: Set<number>;
  /** The areas the market square's settlement props (#421) stand in. */
  readonly #settlementAreas: Set<number>;
  /** The areas the ambient animals (#419) pace in. */
  readonly #ambientAreas: Set<number>;
  readonly #prefetch: ArtPrefetch;

  constructor(world: ZoneWorld, models: QuaterniusUnits, inn: WalkInBuildings, outpost: KitModules, settlement: KitModules, ambient: AmbientAnimals, onProgress: () => void) {
    this.#world = world;
    const innProp = world.scenery.scenery.props.find((prop) => prop.kind === "inn");
    this.#innArea = innProp ? world.scenery.areaAt(innProp.position[0], innProp.position[2])?.id ?? null : null;
    const unit = world.scenery.scenery.unitsPerMetre;
    const areas = (placements: readonly KitPlacement[]) => new Set(placements.flatMap(({ matrix }) => {
      const area = world.scenery.areaAt(matrix[12]! * unit, matrix[14]! * unit);
      return area ? [area.id] : [];
    }));
    this.#outpostAreas = areas(world.scenery.outpost.placements);
    this.#settlementAreas = areas(world.scenery.settlement.placements);
    this.#ambientAreas = new Set(world.scenery.ambient.anchors.flatMap(([x, z]) => {
      const area = world.scenery.areaAt(x, z);
      return area ? [area.id] : [];
    }));
    // Bundle glTF files share textures; three's file cache serves a repeat from memory instead
    // of downloading it again, and is emptied whenever no piece is loading.
    THREE.Cache.enabled = true;
    this.#prefetch = new ArtPrefetch(
      (piece) => (piece === "inn" ? inn.load() : piece === "outpost" ? outpost.load() : piece === "settlement" ? settlement.load()
        : piece === "ambient" ? ambient.load() : piece === "residents" ? models.preloadResidents() : models.preloadWorld(piece as ImportedModelKind)),
      (idle) => {
        if (idle) { THREE.Cache.clear(); }
        onProgress();
      },
    );
  }

  /** The pieces area `id` needs (every piece for `null`). */
  #pieces(id: number | null): string[] {
    if (id === null) {
      return ["Ranger", "Wolf", "Rat", "Boar", "Bear", "Spider", "Lurker", "Lynx", "Adder", "Bat", "Crayfish", "Stag", "Badger", "Ram", "Toad", "residents", "inn", "outpost", "settlement", "ambient"];
    }
    return [
      "Ranger",
      ...this.#world.scenery.regionModels(id),
      ...(id === this.#innArea ? ["inn"] : []),
      ...(this.#outpostAreas.has(id) ? ["outpost"] : []),
      ...(this.#settlementAreas.has(id) ? ["settlement"] : []),
      ...(this.#ambientAreas.has(id) ? ["ambient"] : []),
    ];
  }

  /** Starts area `id`'s pieces now (every area's for `null`). */
  fetch(id: number | null): void {
    this.#prefetch.request(this.#pieces(id));
  }

  /**
   * Selection's plan (#412): area `entry`'s pieces now; once they settled, `others` (other
   * characters' saved areas, most likely first), then the areas within streaming reach of `entry`.
   * A later plan replaces the queued remainder. While the selected look's `selection` part loads (#1459), nothing
   * starts (`figure`) or nothing past the inn (`dress`).
   */
  plan(entry: number, others: readonly number[], selection: "figure" | "dress" | null): void {
    const areas = this.#world.scenery.scenery.areas;
    const home = areas.find((area) => area.id === entry);
    // The Outpost's rim screens the other regions from the village floor. Fetch only the
    // currently selected location during selection; the exit approach warms its neighbours.
    const near = home && !isOutpostArea(home) ? areas.filter((area) => area.id !== entry && boxGapSquared(area, home) <= STREAM_RADIUS_UNITS ** 2) : [];
    // First paint the real character on the selection stage. Greyhaven art may be much larger;
    // starting it in parallel used to compete with the avatar on a cold browser visit.
    // So does a character selected after another one showed (#1459): its figure and worn items before the inn.
    if (selection === "figure" || !this.#prefetch.settled("Ranger")) {
      this.#prefetch.plan({ foreground: this.#prefetch.settled("Ranger") ? [] : ["Ranger"], background: [] });
      return;
    }
    // Then the inn, which alone holds Enter World (#855): the area's other pieces would share its downloads and decodes.
    if (entry === this.#innArea && !this.#prefetch.settled("inn")) {
      this.#prefetch.plan({ foreground: ["inn"], background: [] });
      return;
    }
    // The rest waits for the body, garments and hair piece dressing the selected look too (#1459), so they do not queue
    // behind the area art in the downloads and texture decoder.
    if (selection) {
      this.#prefetch.plan({ foreground: [], background: [] });
      return;
    }
    this.#prefetch.plan({
      foreground: this.#pieces(entry),
      background: (isOutpostArea(home) ? [] : [...others, ...near.map((area) => area.id)]).flatMap((id) => this.#pieces(id)),
    });
  }

  progress(id: number | null): { loaded: number; total: number } {
    const pieces = this.#pieces(id);
    return { loaded: pieces.filter((piece) => this.#prefetch.settled(piece)).length, total: pieces.length };
  }

  /**
   * Whether area `id` can be entered: only the inn blocks entry, and only in its own area (#395).
   * Unit art streams independently. Entry also waits for the joined viewer in prepare().
   */
  entryReady(id: number): boolean {
    return id !== this.#innArea || this.#prefetch.settled("inn");
  }

  /** Fetches the area at `at` and every area within the streaming radius of it. */
  approach(at: [number, number] | null, areas: readonly AreaBounds[]): void {
    if (!at) { return; }
    const sheltered = shelteredOutpost(at, this.#world.scenery.scenery.areas);
    if (sheltered) {
      this.fetch(sheltered.id);
      return;
    }
    for (const area of areas) {
      if (boxGapSquared(area, { minXz: at, maxXz: at }) <= STREAM_RADIUS_UNITS ** 2) {
        this.fetch(area.id);
      }
    }
  }
}

/** The viewer's presented unit this frame: the camera's focus and its feet, metres. */
type FrameSelf = { focus: Vec3; x: number; feetY: number; z: number; facing: number };

/** One world frame's shared state (#1060): one object reused every frame; each stage fills what later stages read. */
class WorldFrame {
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
  units!: SharedUnits;
  presented!: ReturnType<SharedUnits["frame"]>;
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

/** Panels each received projection reaches, and panels the latest projection redraws when it changes. */
const RECEIVED_PANELS = 9;
const LATEST_PANELS = 3;
const NO_NODES: readonly RendererSceneNode[] = [];
const NO_KICK = [0, 0, 0] as const;
/** What the page's scenery stage lists while the WebGPU world draws (#1382): nothing. */
const NO_SCENE_FRAME: ReturnType<SceneryFrame["nodes"]> = { nodes: [], instanceBatches: [], visibleBatches: 0, shown: new Uint8Array() };
/** How long the WebGPU world may take to upload an entered zone before entry fails: a minute. */
const GPU_UPLOAD_TIMEOUT_MS = 60_000;
/** The static scene's ground part (`#buildStaticPart`), which waits for the terrain's far levels (#855). */
const GROUND_PART = STATIC_PARTS - 2;
/** The static scene's last part, the grass, which waits for the grass's seed (#855). */
const GRASS_PART = STATIC_PARTS - 1;

function appendAll<T>(into: T[], from: readonly T[]): void {
  for (let index = 0; index < from.length; index += 1) { into.push(from[index]!); }
}

function sameRoots(roots: readonly THREE.Object3D[], submitted: ReadonlySet<THREE.Object3D>): boolean {
  if (roots.length !== submitted.size) { return false; }
  for (const root of roots) {
    if (!submitted.has(root)) { return false; }
  }
  return true;
}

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
  /** The walk-in inn and Elden's house (#158), drawn from their asset-tooling bundles once loaded. */
  #inn: WalkInBuildings | null = null;
  /** The Outpost kit buildings (#420), drawn from asset-tooling's Outpost kit once loaded; their blockouts until then. */
  #outpost: KitModules | null = null;
  #fortifications: KitModules | null = null;
  /** The market square's settlement props (#421), drawn from asset-tooling's bundle once loaded; their boxes until then. */
  #settlement: KitModules | null = null;
  /** The Battle Royale fortress (#591), drawn from asset-tooling's fortress kit once loaded; its graybox until then. */
  #fortress: CompositionKit | null = null;
  /** Greyhaven's cosmetic cat, dog and rodent (#419), drawn once their bundle loads. */
  #ambient: AmbientAnimals | null = null;
  /** The zone's simulated livestock (#1019), drawn as farm sheep from the presenter's livestock frame. */
  #livestock: Livestock | null = null;
  /** Greyhaven's trees, rocks and bushes (#49), drawn from asset-tooling's bundle once loaded; the procedural ones until then. */
  #nature: PlacedKit | null = null;
  #climbing: PlacedKit | null = null;
  #crag: PlacedKit | null = null;
  #gather: PlacedKit | null = null;
  /** The ore veins (#917): centre in units and their full and spent `gather` placements. */
  #veins: readonly { x: number; z: number; full: number; spent: number }[] = [];
  /** Every ordinary placed kit of the shared inventory (#683), drawn alike: no field or branch per kit. */
  #kits: readonly PlacedKit[] = [];
  /** Bundles are fetched only once some authored placement is near the selected area/player. */
  #placedKits: { kit: PlacedKit; source: PlacedKitSource; requested: boolean }[] = [];
  #pendingKitArea: Area | null = null;
  #avatarPrepared = false;
  /** The look the selection screen last named (#979), whose loading the selection screen's background art waits for (#1459). */
  #selectionLook: ViewerLook | null = null;
  /** The body and class the selection turntable last posed (#1459). */
  #previewWho = "";
  #ground: Ground | null = null;
  #grass: Grass | null = null;
  #worldDetail: WorldDetail = "medium";
  /** The graphics preset's level-of-detail bias (#1383) for the trees, rocks and building kits; never the climbing grips or gathering nodes, which are gameplay cues. */
  #lodBias = 1;
  #textureAnisotropy = 1;
  /** The last graphics settings, which a WebGPU world handed over later takes too. */
  #graphics: GraphicsPreferences | null = null;
  /** The roots last submitted to the renderer. */
  #submittedRoots = new Set<THREE.Object3D>();
  #regions: RegionArt | null = null;
  #onArtProgress: (() => void) | null = null;
  /** Authored hit/block bursts (#52) on zone-confirmed events; one permanent imported root. */
  readonly #impacts = new ImpactEffects();
  /** The hitbox debug overlay (#1311), drawn only under `?hitboxes`. */
  readonly #hitboxes = new HitboxOverlay();
  /** The strike and spell effect bundles (#894), drawn where the shared presenter places them. */
  readonly #kitEffects = new KitEffects();
  /** Smoke over a raided barn (#530); one permanent imported root. */
  readonly #raidSmoke = new RaidSmoke();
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
  /** Models loaded so far with their clip lengths, replayed into each new presenter. */
  readonly #loadedModels: [ImportedModelKind, [string, number][], string | null][] = [];
  /** The shared unit presenter (#184) of the current viewer. */
  #units: { viewerId: number; units: SharedUnits; pushed: ProjectionView | null; residents: boolean; kitPlatforms: boolean; effectKits: boolean } | null = null;
  /** Combat sounds (#447), once the bundle loaded; silent until then. */
  #sound: WorldSound | null = null;
  #audioPreferences: AudioPreferences | null = null;
  /** Camera heading of the last frame; health bars face it. */
  #barYaw = 0;
  #lastCamera: RendererCamera | null = null;
  readonly #combatHud: CombatHud;
  readonly #progressionHud: ProgressionHud;
  readonly #classHud: ClassHud;
  readonly #weaponMode: HTMLButtonElement;
  readonly #bags: BagsPanel;
  readonly #character: CharacterPane;
  readonly #loot: LootPanel;
  readonly #waystone: WaystonePanel;
  readonly #vendor: VendorPanel;
  readonly #quests: QuestPanel;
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
  /** The presented zone's resource owner (#1005), retired when the next zone loads. */
  #zone = new ZoneLifecycle();
  #scene: SceneryScene | null = null;
  readonly #lighting: GreyhavenLighting;
  #catalog: ContentCatalog | null = null;
  #zoneName = ZONE_NAME;
  #arena = false;
  /** The unit nodes of the last frame, for debug readouts. */
  #lastUnitNodes: readonly RendererSceneNode[] = [];
  #lastEffectNodes: readonly RendererSceneNode[] = [];
  /** The projected units of the last frame, for debug readouts. */
  #lastProjectedUnits: readonly ProjectedUnit[] = [];
  #sceneryFrame: SceneryFrame | null = null;
  /** The static scene's draw groups, batched per material (#615); the frame's nodes only show and hide them. */
  #sceneryBatches: BatchedScenery | null = null;
  #presentationFingerprint: string | null = null;
  #reliefAt: ((x: number, z: number) => number) | null = null;
  readonly #minimap: MinimapPresenter;
  /** The exploration map (#983) both maps draw, from the viewer's discovered areas and quest sheet. */
  readonly #exploration = new Exploration();
  readonly #worldMapHost: HTMLElement;
  /** The world map, loaded with the Maps library on the first M so the game starts without it. */
  #worldMap: WorldMap | null = null;
  #worldMapLoading = false;
  /** The world `load` last readied, so re-selecting it (`refreshArenaWorld`) rebuilds nothing. */
  #loadedScenery: ZoneWorld["scenery"] | null = null;
  #loadedArena = false;
  /** The world `load` last readied, whose static scene and entry view `prebuild` prepares. */
  #loadedWorld: ZoneWorld | null = null;
  /** How many of the static scene's parts (`STATIC_PARTS`) are built for the loaded world. */
  #staticParts = 0;
  /** The loaded scene's rest transforms, read by the static scene's first part for its second (#855). */
  #restModels: Float32Array | null = null;
  /**
   * Which of the worker's later answers have reached the page's module (#855): the prebuild stops before the ground
   * until the terrain's far levels did, and before the grass until its seed did.
   */
  #derived: DerivedParts = { far: false, grass: false };
  /** Static scene builds a world frame had to run itself: none once the selection screen prebuilt it (#855). */
  #frameStaticBuilds = 0;
  /** The selection screen's prebuild of the entry view (#855). */
  readonly #prebuild: EntryPrebuild<EntryPreview>;
  /** The prebuild's placeholder frame: the entry view without units. */
  readonly #prebuildFrame = new WorldFrame();
  /** Hidden copies of the selection stage's nodes, kept through a prebuild's prepare so it evicts none of them. */
  #selectionStage: RendererSceneNode[] = [];
  /** Moves whenever the render-root list was rebuilt outside a world frame, so a prebuilt view prepares again. */
  #rootsVersion = 0;
  /** The prebuilt view's renderer nodes and instance batches, hidden, which the turntable's frames keep (#855). */
  #selectionKeep: { nodes: RendererSceneNode[]; instanceBatches: RendererInstanceBatch[] } | null = null;
  #buildMs = 0;
  #orbit = new OrbitCamera();
  readonly interaction: WorldInteraction;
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
  #areas: ZoneWorld["scenery"]["scenery"]["areas"] = [];
  #lastWork: RendererWorkObservations | null = null;
  /** While `prepare` runs its frame: the renderer's pending preparations. */
  #preparing: { pending: Promise<unknown>[]; signal?: AbortSignal } | null = null;
  /**
   * The WebGPU world (#1382), when the page started that backend: it draws the worlds it carries (Greyhaven) in place of
   * the three.js scene. Null on WebGL 2 and after it failed for good.
   */
  #gpu: GpuWorld | null = null;
  /** The loaded world is drawn by `#gpu`: none of its three.js art is fetched, built or drawn. */
  #gpuDrawn = false;
  /** What `#gpu` did on the last world frame; `empty` outside a world it draws. */
  #gpuState: GpuWorldState = "empty";
  /** The viewer is in a world `#gpu` draws: the page's canvas is see-through over the WebGPU canvas. */
  #gpuShown = false;
  /** The viewer's headwear as last handed to `#gpu`; null before the first world frame and after a restart. */
  #gpuHeadwear: Headwear | null = null;
  /** Called when the WebGPU world's state changes while it draws the entered world (lost, recovered, failed). */
  onGpuState: ((state: GpuWorldState) => void) | null = null;
  /** The selection turntable's first frame (#855): `pending` while the renderer prepares its programs and textures. */
  #previewPrepared: "no" | "pending" | "ready" = "no";
  /** The turntable's roots changed while its first frame was prepared, so the next frame submits them again. */
  #previewStale = false;
  #occluders: Box[] = [];
  /** The viewer's projected unit as last drawn, for debug readouts. */
  #lastSelf: { x: number; z: number; facing: number } | null = null;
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
    // The quest dialog and log share the bag panes' places on screen, so they replace them.
    this.#quests = new QuestPanel(elements.quests, (command) => this.queueIntent(() => command), () => {
      this.#loot.close(false);
      this.#vendor.close(false);
      this.#bags.close();
      this.#character.close(false);
    });
    // Leaving the chat field hands the keyboard back to the world.
    this.#depthsLoot = new DepthsLootPanel(elements.depthsLoot, (command) => this.queueIntent(() => command));
    this.#party = new PartyFrame(elements.party, (request) => this.#sendParty(request));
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
      get catalog() { return view.#catalog; },
      get arena() { return view.#arena; },
      get panelOpen() { return view.panelOpen; },
      get reliefAt() { return view.#reliefAt; },
      get units() { return view.#units?.units; },
      get seconds() { return view.#seconds; },
      requireFreeHands: () => this.#requireFreeHands(),
      pick: (event, centred) => this.#pickAt(event, centred),
      queue: (intent, onSent) => this.queueIntent(intent, onSent),
    });
    this.#outbox = new MovementOutbox(this.interaction.movement({ held: IDLE_INTENT, jumps: 0 }));
    // The render roots in drawing order; `load`, `#buildStatic`, the detail level and a map view mark the registry dirty
    // when an owner is replaced or a condition below changes.
    const outpostReady = () => (this.#outpost?.drawn ?? false) && (this.#fortifications?.drawn ?? false);
    this.#rootRegistry.register([
      fixedRootEntry("world", () => this.#sceneryBatches),
      rootEntry("inhabitant", () => this.#models),
      rootEntry("world", () => this.#inn),
      // This combined Outpost kit replaces one shared fallback only when both bundles draw.
      rootEntry("world", () => this.#outpost, outpostReady),
      rootEntry("world", () => this.#fortifications, outpostReady),
      rootEntry("world", () => this.#settlement),
      rootEntry("world", () => this.#fortress),
      rootEntry("inhabitant", () => this.#ambient, () => this.#worldDetail !== "low"),
      rootEntry("inhabitant", () => this.#livestock),
      rootEntry("world", () => this.#nature),
      rootEntry("world", () => this.#climbing),
      rootEntry("world", () => this.#crag),
      rootEntry("world", () => this.#gather),
      {
        role: "world",
        revision: () => {
          let revision = 0;
          for (const kit of this.#kits) { revision += kit.rootsRevision + 1; }
          return revision;
        },
        collect: (into) => { for (const kit of this.#kits) { kit.collectRoots(into); } },
      },
      fixedRootEntry("ground", () => this.#ground),
      fixedRootEntry("world", () => this.#grass, () => !this.#plan),
      fixedRootEntry("world", () => this.#impacts),
      fixedRootEntry("world", () => this.#kitEffects),
      fixedRootEntry("world", () => this.#raidSmoke),
      fixedRootEntry("world", () => this.#raidSigns),
      fixedRootEntry("world", () => this.#hitboxes),
    ]);
    this.#prebuild = new EntryPrebuild<EntryPreview>({
      staticBuilt: () => this.#staticParts >= STATIC_PARTS,
      staticPartReady: () => this.#staticParts === GROUND_PART ? this.#derived.far
        : this.#staticParts === GRASS_PART ? this.#derived.grass : true,
      buildStaticPart: () => { if (this.#loadedWorld) { this.#buildStaticPart(this.#loadedWorld); } },
      compose: (entry) => this.#composeEntry(entry),
      prepareKey: () => this.#entryPrepareKey(),
      prepare: (entry) => this.#prepareEntry(entry),
    });
  }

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
    this.#gpuDrawn = false;
    // `load` returns early for the world it already loaded: forget it, so the next `load` decides again who draws it.
    this.#loadedScenery = null;
  }

  /** Whether the loaded world is drawn on WebGPU. */
  get #selectionGpu(): GpuWorld | null {
    if (this.#loadedScenery && !this.#gpuDrawn) return null;
    return this.#gpu;
  }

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

  /** Applies the Settings volume and mute preferences. */
  /**
   * The hitbox debug overlay (#1311): draws the local zone's hit geometry round `viewer` (metres), or hides it for
   * `null`.
   */
  showHitboxes(view: HitboxView | null, viewer: readonly number[], now: number): void {
    if (view) {
      this.#hitboxes.update(view, viewer, now);
    } else {
      this.#hitboxes.hide();
    }
  }

  /** The world detail setting (`graphics.world_detail`): how far and how thick the grass grows, if at all. */
  setWorldDetail(detail: WorldDetail): void {
    this.#worldDetail = detail;
    this.#grass?.setDetail(detail);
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
    this.#lodBias = quality.lodBias;
    this.#textureAnisotropy = quality.textureAnisotropy;
    this.#ground?.setAnisotropy(quality.textureAnisotropy);
    this.#graphics = preferences;
    this.#gpu?.setGraphicsQuality(preferences);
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
    if (!this.#loadedScenery) { this.#restClip = restClip; }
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
  load(world: ZoneWorld): void {
    const arena = world.arena ?? false;
    if (this.#loadedScenery === world.scenery && this.#loadedArena === arena) {
      return; // Re-selecting the same world (`refreshArenaWorld`) must not rebuild it.
    }
    // The previous zone's presentation releases everything it owns, once (#1005); its loads still in flight attach
    // nothing. Retained bundle resources stay, so a revisit reuses them.
    this.#zone.retire();
    const zone = this.#zone = new ZoneLifecycle();
    this.#units?.units.dispose();
    this.#loadedScenery = world.scenery;
    this.#loadedArena = arena;
    this.#loadedWorld = world;
    // WebGPU draws the worlds it carries (#1382): their three.js art is neither fetched nor built below. A zone it does
    // not carry (the Depths, the arena) takes the page's canvas back.
    if (this.#gpuDrawn) { this.#gpu?.leave(); }
    this.#showGpu(false);
    this.#gpuDrawn = !arena && (this.#gpu?.carries(world.scenery.scenery.contentRevision) ?? false);
    if (!this.#gpuDrawn) this.#gpu?.hidePreview();
    this.#rootRegistry.markDirty();
    this.#staticParts = 0;
    this.#restModels = null;
    this.#prebuild.reset();
    this.#avatarPrepared = false;
    this.#pendingKitArea = null;
    this.#picking.reset();
    this.interaction.resetPicking();
    const started = performance.now();
    this.#catalog = world.catalog;
    this.#zoneName = world.name ?? ZONE_NAME;
    this.#arena = world.arena ?? false;
    this.#bags.load(world.catalog);
    this.#character.load(world.catalog);
    this.#loot.load(world.catalog);
    this.#vendor.load(world.catalog);
    this.#quests.load(world.catalog, world.scenery.raidPrep?.lookout ?? null);
    const scenery = world.scenery.scenery;
    this.#areas = scenery.areas;
    this.#presentationFingerprint = scenery.presentationFingerprint;
    this.#reliefAt = world.scenery.reliefAt;
    this.#scene = null;
    this.#sceneryFrame = null;
    this.#ground = null;
    this.#grass = null;
    this.#sceneryBatches = null;
    this.#minimap.reset();
    this.#nature = zone.own(new PlacedKit(world.scenery.nature));
    this.#climbing = zone.own(new PlacedKit(world.scenery.climbing));
    this.#crag = zone.own(new PlacedKit(world.scenery.crag));
    this.#gather = zone.own(new PlacedKit(world.scenery.gather));
    this.#veins = world.scenery.veins;
    this.#showVeins([]);
    this.#kits = world.scenery.kits.map((source) => zone.own(new PlacedKit(source)));
    this.#placedKits = [
      { kit: this.#nature, source: world.scenery.nature, requested: false },
      { kit: this.#climbing, source: world.scenery.climbing, requested: false },
      { kit: this.#crag, source: world.scenery.crag, requested: false },
      { kit: this.#gather, source: world.scenery.gather, requested: false },
      ...this.#kits.map((kit, index) => ({ kit, source: world.scenery.kits[index]!, requested: false })),
    ];
    this.#restClip = (kind) => world.scenery.importedRestClip(kind);
    this.#figureKnown = true;
    this.#inn = zone.own(new WalkInBuildings(world.scenery.buildings.set()));
    const fortEntry = (key: string) => key.startsWith("greyhaven.fort.");
    this.#outpost = zone.own(new KitModules(OUTPOST_BUNDLE, "Outpost kit", world.scenery.outpost.entries.filter((key) => !fortEntry(key)), world.scenery.outpost.placements.filter(({ key }) => !fortEntry(key)), { wear: true }));
    this.#fortifications = zone.own(new KitModules(`${import.meta.env.BASE_URL}authored/greyhaven-fort/`, "Greyhaven fortifications", world.scenery.outpost.entries.filter(fortEntry), world.scenery.outpost.placements.filter(({ key }) => fortEntry(key))));
    this.#settlement = zone.own(new KitModules(SETTLEMENT_BUNDLE, "settlement props", world.scenery.settlement.entries, world.scenery.settlement.placements));
    // The arena's fortress kit (#591) loads at once: the whole fortress is in view from the courtyard.
    this.#fortress = world.scenery.fortress ? zone.own(new CompositionKit(world.scenery.fortress)) : null;
    // Greyhaven's art streams in region by region (#240): the selection screen fetches the
    // starting area's pieces, and play fetches each area the player approaches.
    this.#ambient = zone.own(new AmbientAnimals(world.scenery.ambient));
    this.#livestock = zone.own(new Livestock(world.scenery.livestock));
    this.#regions = this.#gpuDrawn ? null : new RegionArt(world, this.#models, this.#inn, this.#outpost, this.#settlement, this.#ambient, () => this.#onArtProgress?.());
    this.#raidSites = world.scenery.raidSites;
    this.#raidPrep = world.scenery.raidPrep;
    this.#raidRoof = null;
    this.#units = null;
    this.#occluders = occluders(world);
    this.#buildMs = performance.now() - started;
    // The selected character's imported model owns the first network/decoder work, then the entry area's inn, which
    // Enter World waits for (#855). Once both settled (including a failed load), background kits can prepare while the
    // player selects a character or moves through creation. No world entry waits for them.
    const prewarmed = world.scenery;
    const fortress = this.#fortress;
    // The selected look leads (#979); the kits wait for the world's Rangers as they waited for the whole Ranger before.
    if (this.#gpuDrawn) return;
    void this.#models.preloadWorld("Ranger").then(() => {
      if (this.#loadedScenery !== prewarmed || this.#loadedArena !== arena) { return; }
      this.#avatarPrepared = true;
      if (this.#gpuDrawn) { return; }
      this.#loadSelectionKits();
      void fortress?.load();
    });
  }

  /**
   * The selected area's placed kits and the fortifications, once the player figure and the selected area's entry art
   * have settled (#855): started earlier, their downloads and decodes delay the inn Enter World waits for.
   */
  #loadSelectionKits(): void {
    const area = this.#pendingKitArea;
    if (this.#gpuDrawn || !this.#avatarPrepared || !area || !(this.#regions?.entryReady(area.id) ?? false) || this.#selectionLoading() !== null) { return; }
    this.#loadKitsForArea(area);
    void this.#fortifications?.load();
  }

  /**
   * Prebuilds `world`'s entry while the selection screen shows (#855, owner decision 2026-11-23), one idle slice at a
   * time so the turntable and keys stay smooth: the static scene part by part, then the view at `entry` (the selected
   * character's expected entry; null builds only the static scene) composed as its first frame would compose it without
   * units, and once `prepare` allows it (the entry art is in) that view's programs and textures through the lighting's
   * passes. Enter World then joins into the built scene, and its `prepare` adds what the joined projection changes: the
   * units. A different character or slot composes and prepares again; the static scene stays. Cheap to call again with
   * the same arguments; nothing joins. The static scene starts once the worker's scene reached the page, stops before
   * its ground until `derived.far` says the terrain's far levels did too, and before its grass until `derived.grass` says
   * the grass's seed did; ask again then.
   */
  prebuild(world: ZoneWorld, entry: EntryPreview | null, prepare: boolean, derived: DerivedParts): void {
    if (world.scenery !== this.#loadedScenery || !this.#loadedWorld) { return; }
    this.#derived = derived;
    // On WebGPU only the scene's data is built (`#buildStaticPart`); there is no three.js entry view to compose.
    if (this.#gpuDrawn) {
      this.#prebuild.request(null, null, false);
      return;
    }
    // The selected look leads the decoder (#1459): the prebuild's kits and textures wait until it has loaded.
    if (this.#selectionLoading() !== null) {
      this.#prebuild.pause();
      return;
    }
    const key = entry && `${entry.feet.join(",")}|${entry.facing}|${wasm.zoneSkyHour(entry.tick, this.#animate)}`;
    // The turntable's first frame prepares its own programs first; a prebuild prepare meanwhile would swap the scene.
    this.#prebuild.request(entry, key, prepare && this.#previewPrepared !== "pending");
  }

  /**
   * What the turntable's frames draw besides the selection stage, hidden (#855): the prebuilt entry view's renderer
   * nodes and instance batches, so a selection frame evicts nothing Enter World would build and upload again. Null
   * before a prebuild prepared a view.
   */
  selectionKept(): { nodes: readonly RendererSceneNode[]; instanceBatches: readonly RendererInstanceBatch[] } | null {
    return this.#selectionKeep;
  }

  /** The prebuild's deterministic work, whether it settled, and static builds a world frame still ran (#855). */
  prebuildReport(): PrebuildWork & { settled: boolean; prepared: boolean; frameStaticBuilds: number; keptNodes: number; keptBatches: number } {
    return {
      ...this.#prebuild.work, settled: this.#prebuild.settled, prepared: this.#prebuild.prepared, frameStaticBuilds: this.#frameStaticBuilds,
      keptNodes: this.#selectionKeep?.nodes.length ?? 0, keptBatches: this.#selectionKeep?.instanceBatches.length ?? 0,
    };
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
      this.#lookFirst(orbit, self.focus, self.facing, scene.surfaceY);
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
    const world = this.#loadedWorld;
    const scene = this.#scene;
    const sceneryFrame = this.#sceneryFrame;
    if (!world || !scene || !sceneryFrame) { return null; }
    const frame = this.#entryFrame(world, scene, sceneryFrame, entry);
    const lastCamera = this.#lastCamera;
    this.#loadKitsNearPoint([entry.feet[0], entry.feet[2]]);
    this.#sceneryStage(frame);
    // `enter` redraws the roots with the last drawn camera; the placeholder's must not count as drawn.
    this.#lastCamera = lastCamera;
    return frame;
  }

  /** One prebuild compose round at `entry`: static groups, ground tiles and grass stream in; true once none did. */
  #composeEntry(entry: EntryPreview): boolean {
    const before = this.#streamed();
    if (!this.#composeEntryFrame(entry)) { return true; }
    return this.#streamed() === before;
  }

  /** How much of the static scene has streamed in around the eye: resident groups, near ground tiles and grass cells. */
  #streamed(): string {
    return `${this.#sceneryBatches?.observe().resident ?? 0}|${this.#ground?.observe().resident ?? 0}|${this.#grass?.observe().cells ?? 0}`;
  }

  /** What a prebuild prepare covers besides its entry: whether the lighting has loaded, and the render roots. */
  #entryPrepareKey(): string {
    if (this.#rootRegistry.refresh()) {
      this.#rootsStale = true;
      this.#rootsVersion += 1;
    }
    return `${this.#lighting.ready}|${this.#rootsVersion}`;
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
    this.#selectionKeep = {
      nodes: frame.nodes.map((node) => ({ ...node, visible: false })),
      instanceBatches: frame.sceneFrame.instanceBatches.map((batch) => ({ ...batch, visible: false })),
    };
    appendAll(frame.nodes, this.#selectionStage);
    const pending: Promise<unknown>[] = [];
    this.#preparing = { pending };
    try {
      this.#renderStage(frame);
    } finally {
      this.#preparing = null;
    }
    // The prepare put the world's roots in the renderer's scene; the turntable submits its own again before it draws.
    this.#previewStale = true;
    await Promise.all(pending);
    markStartup("prebuild-prepared");
  }

  /** Prepare only the authored kits around the selected area, including the Outpost cliff rim. */
  #loadKitsForArea(area: Area): void {
    const units = this.#loadedScenery?.scenery.unitsPerMetre;
    if (!units) { return; }
    for (const entry of this.#placedKits) {
      if (!entry.requested && kitNearArea(entry.source, area, units, 5_000)) {
        entry.requested = true;
        void entry.kit.load();
      }
    }
  }

  /** The ordinary placed kit of the shared inventory (#683) called `name`, if the zone has it. */
  #inventoryKit(name: string): PlacedKit | null {
    return this.#placedKits.find(({ source }) => source.bundle && source.kit === name)?.kit ?? null;
  }

  /** Whether an inventory kit that replaces stand-in `name` draws (#1011): the static scene then hides that fallback. */
  #standInDrawn(name: keyof DrawnKits): boolean {
    return this.#placedKits.some(({ kit, source }) => source.standIn === name && kit.drawn);
  }

  /** The terrain already screens distant placed kits; stream new categories on approach. */
  #loadKitsNearPoint(at: readonly [number, number]): void {
    if (!this.#avatarPrepared || shelteredOutpost(at, this.#areas)) { return; }
    const units = this.#loadedScenery?.scenery.unitsPerMetre;
    if (!units) { return; }
    for (const entry of this.#placedKits) {
      if (!entry.requested && kitNearPoint(entry.source, at, units, STREAM_RADIUS_UNITS)) {
        entry.requested = true;
        void entry.kit.load();
      }
    }
  }

  /**
   * Decodes the static scene and places its always-resident parts (#526): far terrain, animated parts and the batches
   * the groups stream into. Nothing far is decoded or uploaded here; [`BatchedScenery`] streams groups from the first frame.
   */
  #buildStatic(world: ZoneWorld): void {
    while (this.#staticParts < STATIC_PARTS) { this.#buildStaticPart(world); }
  }

  /**
   * Builds the loaded world's static scene up to its ground (#855): Enter World clicked before the prebuild finished
   * builds these while the worker still packs the terrain's far levels.
   */
  buildStaticBeforeGround(world: ZoneWorld): void {
    this.#buildStaticBefore(world, GROUND_PART);
  }

  /**
   * Builds the loaded world's static scene up to its grass (#855): Enter World clicked before the prebuild finished
   * builds these while the worker still derives the grass, which the world's prepare then adds.
   */
  buildStaticBeforeGrass(world: ZoneWorld): void {
    this.#buildStaticBefore(world, GRASS_PART);
  }

  #buildStaticBefore(world: ZoneWorld, part: number): void {
    if (world.scenery !== this.#loadedScenery || !this.#loadedWorld) { return; }
    while (this.#staticParts < part) { this.#buildStaticPart(world); }
  }

  /**
   * Builds the static scene's next part (`STATIC_PARTS` in all): the page's module realizing its seeded scene (its
   * terrain tiles, on the first read of the rest transforms), the decoded scene, the batches its groups stream into, the
   * ground (its far levels as the worker packed them, once seeded), the grass. The selection screen's prebuild builds one
   * per idle slice (#855).
   */
  #buildStaticPart(world: ZoneWorld): void {
    const part = this.#staticParts;
    this.#staticParts += 1;
    const content = world.scenery.staticScene;
    if (part === 0) {
      this.#restModels = content.staticSceneMotion(0, false);
    } else if (part === 1) {
      const scene = buildSceneryScene(world.scenery.scenery, content, this.#restModels ?? undefined);
      this.#restModels = null;
      this.#scene = scene;
      this.#sceneryFrame = new SceneryFrame(scene);
      // WebGPU draws the world (#1382): the page keeps the scene's data (surfaces, rooms, areas) for the camera and the
      // interface, and builds none of its three.js batches, ground or grass.
      if (this.#gpuDrawn) {
        this.#staticParts = STATIC_PARTS;
        markStartup("static-built");
      }
    } else if (part === 2) {
      this.#sceneryBatches = this.#zone.own(new BatchedScenery(this.#scene!, content.groupStream()));
      this.#rootRegistry.markDirty();
    } else if (part === GROUND_PART) {
      this.#ground = this.#zone.own(new Ground(content.terrainStream(), this.#scene!.surfaces, this.#scene!.cutaways));
      this.#ground.setAnisotropy(this.#textureAnisotropy);
      void this.#ground.load(this.#models.ktx2Loader);
    } else if (part === GRASS_PART) {
      this.#grass = content.grassCell && content.grassCellMetres
        ? new Grass({
          cell: (column, row) => content.grassCell!(column, row), cellMetres: content.grassCellMetres(),
          ...(content.grassFarCell && content.grassFarCellMetres
            ? { farCell: (column: number, row: number) => content.grassFarCell!(column, row), farCellMetres: content.grassFarCellMetres() }
            : {}),
        }, this.#worldDetail)
        : null;
      if (this.#grass) { this.#zone.own(this.#grass); }
      markStartup("static-built");
    }
  }

  /** The directed-strike action's working binding labels, for the Heroic Strike slot hint. */
  setDirectedBinding(labels: readonly string[]): void {
    this.#classHud.setDirectedBinding(labels);
  }

  /** World metres to viewport pixels using the camera shared by both graphics backends. */
  trainingScreenPoint(point: number[]): readonly [number, number] | null {
    const p = new THREE.Vector3(point[0], point[1], point[2]).project(this.#camera);
    if (p.z < -1 || p.z > 1) { return null; }
    const rect = this.#elements.canvas.getBoundingClientRect();
    return [rect.left + (p.x + 1) * rect.width / 2, rect.top + (1 - p.y) * rect.height / 2];
  }

  /** Starts a session: fresh camera, intent and animation state. */
  enter(input: WorldInput, projection: ProjectionView | null): void {
    // Whatever the selection screen prebuilt stays (#855); nothing more is built for it in the world.
    this.#prebuild.pause();
    this.#selectionKeep = null;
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
  async prepare(world: ZoneWorld, input: WorldInput, look: ViewerLook, now: number, signal: AbortSignal): Promise<void> {
    const projection = world.source.latestProjection();
    const viewer = projection ? viewerIndex(projection) : -1;
    if (!projection || viewer < 0) { throw new Error("The projection is missing the viewer's own unit."); }
    const kind = projection.units.has(viewer, "shapeshifted") ? "Wolf" : "Ranger";
    if (!this.#gpuDrawn && !await this.#models.preload(kind)) {
      throw new Error(`The viewer's ${kind} model could not load. Check the bundle files (scripts/fetch-bundles.sh).`);
    }
    const deadline = performance.now() + 30_000;
    while (true) {
      signal.throwIfAborted();
      const pending: Promise<unknown>[] = [];
      this.#preparing = { pending, signal };
      try {
        this.frame(world, input, look, 0, now);
      } finally {
        this.#preparing = null;
      }
      await Promise.all(pending);
      signal.throwIfAborted();
      if (this.#gpuDrawn || this.#models.has(`unit-player-${projection.viewerId}`)) { return; }
      if (performance.now() >= deadline || (kind === "Ranger" && this.#models.playerStatus(look.sex) === "failed")) {
        throw new Error("The viewer's figure could not be drawn. Check the character bundle files (scripts/fetch-bundles.sh).");
      }
      await new Promise<void>((resolve) => setTimeout(resolve, 50));
      now = performance.now();
    }
  }

  /**
   * Starts behind the character, or turned in eighth turns until the sight
   * line clears every structure. The camera itself never collides; this only
   * frames the first view of a session, deterministically.
   */
  #lookFirst(orbit: OrbitCamera, focus: Vec3, facing: number, groundAt: (x: number, z: number) => number): void {
    for (const step of [0, 2, -2, 1, -1, 3, -3, 4]) {
      orbit.lookAlong(facing + (step * Math.PI) / 4);
      const view = orbit.view(focus, groundAt);
      if (!obstructed(this.#occluders, view.target, view.eye)) {
        return;
      }
    }
    orbit.lookAlong(facing);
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

  leave(): void {
    this.interaction.cancelPointer();
    if (this.#gpuDrawn) { this.#gpu?.leave(); }
    this.#showGpu(false);
    this.interaction.resetControls(null);
    this.#impacts.clear();
    this.#raidSmoke.clear();
    this.#raidSigns.clear();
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
  }

  /**
   * The selection turntable (#362): the real Ranger in its idle clip standing at `feet`, dressed as
   * the viewer would enter (class loadout, headwear, hair), through the same imported-model path as
   * the world. No world is needed (#1331: the figure shows before any world loads). Absent before `prefetchPlayer`
   * named the figure, while the model loads or after it failed; the page then keeps its stage veiled (see
   * `selectionPreviewStatus`). Entering the world drops it like any unit
   * no longer projected. Its first frame is prepared with the `stage` nodes (#855: the programs compile in parallel
   * instead of stalling the page for seconds on its first draw). False while that runs: the caller then draws nothing,
   * which would evict what is being prepared.
   */
  selectionPreview(look: ViewerLook, feet: [number, number, number], yaw: number, height: number, seconds: number,
    camera: RendererCamera, stage: RendererSceneNode[]): boolean {
    if (this.#selectionStage.length !== stage.length) { this.#selectionStage = stage.map((node) => ({ ...node, visible: false })); }
    // The first frame waits for the figure so its prepare covers it (#855). Later, a look still loading is posed too
    // (#1459): the unit presenter then drops the previous character, and the stage's roots replace whatever a
    // prebuild prepare left in the renderer, instead of the preview camera drawing the world.
    const ready = this.#figureKnown && this.#selectPlayer(look);
    if (!this.#figureKnown || (!ready && this.#previewPrepared === "no")) { return true; }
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
      id: "selection-preview", kind: "Ranger", entity: { kind: "player", id: 0 }, feet, yaw, pitch: 0, heightMetres: height,
      clip, time, lower: [clip, time], layers: [{ clip, time, weight: 1, mask: "all" }], tint: null,
      loadout: look.classId ? CLASS_LOADOUTS[look.classId] : null, resident: null, figure: null, variety: null,
      outfit: look.classId ? { preset: `class.${look.classId}`, replaced: [], drops: [] } : null, headwear: true, swing: null, chains: null,
      placements: carriedItems(look.classId ? CLASS_LOADOUTS[look.classId] : null, false), bowDraw: 0, channel: null,
    }], viewer);
    const { roots, changed } = this.#models.roots();
    if (this.#previewPrepared === "no") {
      this.#previewPrepared = "pending";
      void this.#renderer.prepare({ camera, nodes: stage }, { roots }).catch((error: unknown) => {
        console.warn("Preparing the selection preview failed; it draws unprepared.", error);
      }).finally(() => { this.#previewPrepared = "ready"; });
      return false;
    }
    if (this.#previewPrepared === "pending") {
      this.#previewStale ||= changed;
      return false;
    }
    if (changed || this.#previewStale) {
      this.#previewStale = false;
      this.#renderer.renderImportedRoots({ camera, roots });
    }
    return true;
  }

  /**
   * How far the selection turntable's real character is: the Ranger `loading`, `failed` for good, or
   * `ready`, with whether the class outfit `look` wears can be drawn yet (it pops in otherwise).
   */
  selectionPreviewStatus(look: ViewerLook): { model: "loading" | "ready" | "failed"; outfit: boolean } {
    if (!this.#figureKnown) { return { model: "loading", outfit: false }; }
    const status = this.#models.playerStatus(look.sex);
    // Ready once drawn: not while its first frame is still being prepared.
    const model = status === "ready" && this.#previewPrepared !== "ready" ? "loading" : status;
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

  /** Talks to the selected or nearest quest giver: the NPC dialog. */
  toggleQuestDialog(): void {
    if (!this.#requireFreeHands()) { return; }
    this.#quests.toggleDialog();
  }

  /** Draws each ore vein full, or spent when the projection lists it (#917). */
  #showVeins(spent: readonly number[]): void {
    this.#veins.forEach((vein, index) => {
      const isSpent = spent.includes(index);
      this.#gather?.setHidden(vein.full, isSpent);
      this.#gather?.setHidden(vein.spent, !isSpent);
    });
  }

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

  /** Opens or closes the world map (M). */
  toggleWorldMap(): void {
    if (this.#worldMap) {
      this.#worldMap.toggle();
      return;
    }
    if (this.#worldMapLoading) return;
    this.#worldMapLoading = true;
    const self = (): MapSelf | null => this.#lastSelf && { x: this.#lastSelf.x, z: this.#lastSelf.z, yaw: this.#lastSelf.facing };
    void import("./world-map").then(({ WorldMap }) => {
      this.#worldMap = new WorldMap(this.#worldMapHost, self, () => (this.#arena ? null : this.#exploration.map));
      this.#worldMap.open();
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

  /** Deterministic work since the last call (the `world-frame` budget, #1060); the counters restart from zero. */
  takeFrameWork(): FrameWork {
    const work = { ...this.#frameWork };
    Object.assign(this.#frameWork, emptyFrameWork());
    return work;
  }

  /** Input: the static scene once, then queued intents, the guard lane and movement out to the source. */
  #inputStage(frame: WorldFrame): void {
    const { world, input, now } = frame;
    if (this.#staticParts < STATIC_PARTS) {
      // Built here only when entry came before the selection screen's prebuild finished (#855).
      this.#frameStaticBuilds += 1;
      this.#buildStatic(world);
    }
    const scene = this.#scene;
    const sceneryFrame = this.#sceneryFrame;
    if (!scene || !sceneryFrame) {
      throw new Error("The world view has no scenery loaded.");
    }
    frame.scene = scene;
    frame.sceneryFrame = sceneryFrame;
    const { source } = world;
    this.#partySource = source;
    const latest = source.latestProjection();
    for (const { intent, onSent } of this.#intents.splice(0)) {
      const command = latest ? intent(latest) : null;
      if (command) {
        // Send first: an optional call would skip evaluating its argument when there is no callback.
        const sequence = source.sendCommand(command);
        onSent?.(sequence);
      }
    }
    this.interaction.updateGuard(input.padGuard ?? null);
    for (const command of this.#outbox.update(this.interaction.movement(input), now, latest?.viewer.dead ?? false)) {
      source.sendCommand(command);
    }
    profilePhase("input");
  }

  /** Replication: the source advances, received projections fan out to the panels, and the latest one steers input. */
  #replicationStage(frame: WorldFrame): void {
    const { source, catalog } = frame.world;
    const receivedProjections = source.advance(this.#holdWorld ? 0 : frame.deltaSeconds);
    frame.received = receivedProjections;
    profilePhase("simulation");
    const connected = source.linkState() === "connected";
    frame.connected = connected;
    if (connected !== this.#lastLinkConnected) {
      this.#resetUnits();
      this.#lastLinkConnected = connected;
    }
    for (const received of receivedProjections) {
      this.#bags.update(received);
      this.#character.update(received);
      this.#loot.update(received);
      this.#waystone.update(received);
      this.#vendor.update(received);
      this.#quests.update(received);
      this.#chat.update(received);
      this.#party.update(received);
      this.#depthsLoot.update(received);
      this.#frameWork.panelRenders += RECEIVED_PANELS;
    }
    const projection = source.latestProjection();
    if (!projection) {
      throw new Error("The world source has no projection for the joined player.");
    }
    frame.projection = projection;
    frame.tick = projection.tick;
    this.#lastProjection = projection;
    this.#showVeins(projection.depletedVeins);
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
      for (const [kind, clips, descriptor] of this.#loadedModels) { units.modelReady(kind, clips, descriptor); }
      if (this.#blend) { units.setBlend(this.#blend); }
      if (this.#bodyOverlay) { units.setBodyOverlay(true); }
      this.#units = { viewerId: projection.viewerId, units, pushed: null, residents: false, kitPlatforms: false, effectKits: false };
    }
    const units = this.#units.units;
    frame.units = units;
    if (!this.#units.kitPlatforms && this.#fortress?.drawn) {
      // The fortress kit's lifts (#591) replace the presenter's pillars once drawn.
      this.#units.kitPlatforms = true;
      units.setKitPlatforms(this.#fortress.platforms);
    }
    // The strike and spell effect bundles (#894) replace the presenter's primitive shots, beams and flashes once loaded.
    if (!this.#gpuDrawn) { void this.#kitEffects.load(); }
    if (!this.#units.effectKits && this.#kitEffects.loaded) {
      this.#units.effectKits = true;
      units.setEffectKits(true);
    }
    const at = entitiesSelf(projection);
    // On WebGPU the whole world is resident (#1382): no region art streams in around the viewer.
    if (!this.#gpuDrawn) {
      this.#regions?.approach(at, scenery.scenery.areas);
      if (at) { this.#loadKitsNearPoint(at); }
    }
    for (const [kind, clips, descriptor] of this.#models.drainLoaded()) {
      this.#loadedModels.push([kind, clips, descriptor]);
      units.modelReady(kind, clips, descriptor);
    }
    if (!this.#units.residents && this.#models.residentsLoaded()) {
      this.#units.residents = true;
      units.residentsReady();
    }
    for (const received of frame.received) {
      this.#classHud.receive(received, now);
      if (frame.connected) { this.#pushProjection(units, received); }
    }
    // The join projection (and a paused source's) reaches the presenter without an advance.
    if (this.#units.pushed !== projection) { this.#pushProjection(units, projection); }
    // The pushed projections' sound cues (#447); taken even while silent so none play late.
    const sounds = units.takeAudio();
    this.#sound?.apply(sounds);
    this.#orbit.update(deltaSeconds, !animate);
    profilePhase("projection");
    const { unitsPerMetre } = scenery.scenery;
    const shown = source.shown();
    // On WebGPU the world poses the units (#1382): the page's presenter lays out only where they stand (#1450).
    if (this.#gpuDrawn) {
      this.#gpu?.setInteraction(this.#loot.open, this.#quests.dialogNpc ?? this.#vendor.npc ?? null);
    } else {
      units.setInteraction(this.#loot.open, this.#quests.dialogNpc ?? this.#vendor.npc);
    }
    const presented = units.frame(shown, projection, { seconds: this.#seconds, dt: deltaSeconds, reducedMotion: !animate, barYaw: this.#barYaw, look, standOnly: this.#gpuDrawn });
    frame.presented = presented;
    // Lise's stray and flock (#1019) are farm sheep, not figures: the presenter poses them from the same sample.
    if (!this.#gpuDrawn) { this.#livestock?.update(units.livestock(this.#seconds, animate)); }
    frame.effectNodes = presented.effectNodes;
    this.#fortress?.place(presented.platforms);
    if (!this.#gpuDrawn) { this.#kitEffects.update(presented.effects); }
    const viewerModel = presented.imported.find((unit) => unit.entity.kind === "player" && unit.entity.id === projection.viewerId);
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
        this.#showArea(scenery.areaAt(records.x(record), records.z(record))?.name ?? this.#zoneName);
      } else {
        others.push(this.#minimapUnit(records, record, unitsPerMetre, dots));
      }
    }
    frame.others = others;
    this.#lastProjectedUnits = projected;
    if (this.#gpuDrawn) {
      // The WebGPU world poses, dresses and strikes its own figures from the same projections (#1382); the page keeps
      // the shared presenter only for where units stand (camera, markers, minimap) and for sound. Its impact cues are
      // taken so none are kept for later.
      units.takeImpacts();
      frame.unitNodes = NO_NODES;
    } else {
      this.#drawUnits(frame, units, presented);
    }
    profilePhase("units");
    if (!self) {
      throw new Error("The projection is missing the viewer's own unit.");
    }
    frame.self = self;
  }

  /** The three.js figures, impact sprites and raid smoke of the presented units (the WebGL 2 client's; #1382). */
  #drawUnits(frame: WorldFrame, units: SharedUnits, presented: ReturnType<SharedUnits["frame"]>): void {
    const { world, projection, now, look, animate } = frame;
    const { scenery } = world;
    // The posed casters' spell origins: the next frames' beams leave the staff's head from there (#612).
    units.setChannelOrigins(this.#models.update(presented.imported, { headwear: viewerHeadwear(look), hair: viewerHair(look), face: look.face ?? {}, physique: look.physique ?? null, detail: look.detail ?? null, sex: look.sex }));
    const intensity = animate ? "strong" : "subtle";
    this.#impacts.preload(intensity);
    for (const cue of units.takeImpacts()) {
      const unit = units.unitOf(cue.target);
      if (unit) { this.#impacts.spawn(cue.family, intensity, [unit.feet[0], unit.centreY, unit.feet[2]], now); }
    }
    this.#impacts.update(now);
    const roof = this.#roofOf(projection.raid ? (this.#raidSite(projection.units.count > 0 ? projection.units.position(0) : null)?.area ?? null) : null, scenery.scenery);
    this.#raidSmoke.update(projection.raid, roof?.top ?? null, roof?.span ?? [0, 0], now);
    frame.unitNodes = this.#plan ? NO_NODES : this.#models.visibleNodes(presented.nodes);
  }

  /** Camera: the orbit follows the viewer (or a focused opponent), rooms adapt the boom, and the listener follows the eye. */
  #cameraStage(frame: WorldFrame): void {
    const { self, projection, deltaSeconds, now, animate, scene, presented } = frame;
    const { unitsPerMetre } = frame.world.scenery.scenery;
    // A manual aim (#649) hands the camera to the mouse; it turns back to the kept focus after.
    const mode = this.interaction.cameraMode;
    const opponent = mode.kind === "focused" && !this.interaction.aiming
      ? frame.anchors.get(entityKey(mode.target)) : undefined;
    this.#orbit.track(self.focus, opponent ? [opponent.x, opponent.feetY + 1, opponent.z] : null, deltaSeconds);
    this.#lastSelf = { x: self.x, z: self.z, facing: self.facing };
    this.#inn?.update(projection.doors, [self.x, self.feetY, self.z], deltaSeconds, !animate);
    // A walk-in cottage's roof lifts away while the viewer is inside it (#843).
    this.#outpost?.hideCottages(this.#inn?.cottagesInside([self.x, self.feetY, self.z]) ?? new Set());
    this.#raidSigns.update(projection.raid, this.#raidPrep, scene.surfaceY, unitsPerMetre);
    if (this.#framePending) {
      this.#framePending = false;
      this.#lookFirst(this.#orbit, self.focus, self.facing, scene.surfaceY);
    }
    const orbit = this.#orbit.view(self.focus, scene.surfaceY);
    // The arena and authored indoor rooms use an adaptive boom, retaining normal orbit controls.
    const indoor = this.#inn?.camera(orbit, [self.x, self.feetY, self.z], deltaSeconds, !animate) ?? orbit;
    const view = this.#plan ? planPose(this.#plan) : this.#flyTo ?? (this.#arena ? clearSightLine(indoor, this.#occluders) : indoor);
    frame.view = view;
    // A blow the viewer struck or took kicks the camera a moment (#900); zero under reduced motion.
    const kick = this.#plan || this.#flyTo ? NO_KICK : presented.kick;
    this.#camera.position.set(view.eye[0] + kick[0], view.eye[1] + kick[1], view.eye[2] + kick[2]);
    this.#camera.lookAt(view.target[0] + kick[0], view.target[1] + kick[1], view.target[2] + kick[2]);
    this.#camera.updateMatrixWorld(true);
    if (this.#plan) { applyPlanProjection(this.#camera, this.#plan); }
    // Ambient creatures and the settlement props' node clips (#891: mill wheels, sails, signs, vanes and scarecrows)
    // sample by the posed camera's view and distance (#1095). Low world detail draws no ambient creatures.
    if (this.#worldDetail !== "low") { this.#ambient?.update(this.#camera, this.#seconds, animate); }
    this.#settlement?.update(this.#camera, this.#seconds, animate);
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
    const outpostReady = (this.#outpost?.drawn ?? false) && (this.#fortifications?.drawn ?? false);
    const kits = { outpost: outpostReady, settlementProps: this.#settlement?.drawn ?? false, nature: this.#nature?.drawn ?? false, limestone: this.#standInDrawn("limestone"), climbing: this.#climbing?.drawn ?? false, crag: this.#crag?.drawn ?? false, fortress: this.#fortress?.drawn ?? false };
    const batches = this.#sceneryBatches;
    if (batches) { batches.stream(view.eye, { ...kits, dressed: this.#fortress?.drawn ? world.scenery.dressedProps?.() ?? NO_DRESSED : NO_DRESSED }); }
    const sceneFrame = frame.sceneryFrame.nodes(view.eye, { seconds: this.#seconds, animate, viewer: [self.x, self.feetY, self.z], kits, resident: batches ? (group) => batches.resident(group) : () => true });
    frame.sceneFrame = sceneFrame;
    // A map view's eye is high only to clear the terrain: its ground streams as if standing on it.
    this.#ground?.update(this.#plan ? [view.eye[0], 0, view.eye[2]] : view.eye, sceneFrame.shown);
    if (!this.#plan) { this.#grass?.update(view.eye, [self.x, self.feetY, self.z], this.#seconds, animate); }
    // The sun cascades cast only what the kits draw: they keep off-screen casters whose shadow reaches the view (#1038).
    const sun = this.#lighting.sunShadowDirection;
    this.#nature?.update(this.#camera, deltaSeconds, animate, sun, this.#lodBias);
    this.#climbing?.update(this.#camera, deltaSeconds, animate, sun);
    this.#crag?.update(this.#camera, deltaSeconds, animate, sun, this.#lodBias);
    this.#gather?.update(this.#camera, deltaSeconds, animate, sun);
    for (const kit of this.#kits) { kit.update(this.#camera, deltaSeconds, animate, sun, this.#lodBias); }
    this.#fortress?.update(this.#camera, deltaSeconds, animate, this.#lodBias);
    this.#lastSceneryNodes = sceneFrame.nodes;
    this.#barYaw = Math.atan2(view.target[0] - view.eye[0], view.target[2] - view.eye[2]);
    // The batches draw the static groups and animated parts; the renderer only the water.
    this.#sceneryBatches?.show(sceneFrame.nodes);
    const rendered = this.#sceneryBatches?.undrawn(sceneFrame.nodes) ?? sceneFrame.nodes;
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
    const environment = environmentAt(ENVIRONMENT, dayFraction);
    frame.environment = environment;
    this.#lastEnvironment = environment;
    // The native client's lights at the same hour (#600): sun or moon, sky light, fog and the scenery's lamps.
    this.#lighting.apply({
      hour,
      sky: true,
      interior: Math.max(this.#scene?.interior([self.x, self.feetY, self.z]) ?? 0, this.#inn?.interior([self.x, self.feetY, self.z]) ?? 0),
      fog: !this.#plan,
      viewer: this.#arena ? null : [self.x, self.z],
      // Low world detail lights no lamps or fires: each local light is shaded on every lit pixel near it.
      pointLights: this.#worldDetail === "low" ? null : this.#inn?.pointLights(this.#scene?.pointLights(this.#seconds, animate) ?? new Float32Array()) ?? this.#scene?.pointLights(this.#seconds, animate) ?? null,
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
    const { view, tick, animate } = frame;
    frame.sceneFrame = NO_SCENE_FRAME;
    frame.nodes = [];
    frame.batchedNodes = 0;
    this.#barYaw = Math.atan2(view.target[0] - view.eye[0], view.target[2] - view.eye[2]);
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
    if (this.#preparing) {
      this.#preparing.pending.push(this.#gpuUploaded(gpu, eye, target, this.#preparing.signal));
      frame.stopped = true;
      return;
    }
    this.#showGpu(true);
    // A world that refused a projection stays failed until the page restarts or replaces it.
    if (this.#gpuState !== "failed") { this.#setGpuState(gpu.frame(eye, target, this.#perspectiveFov)); }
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

  /** Render: the root registry (rebuilt only on a change) and the frame go to the renderer. */
  #renderStage(frame: WorldFrame): void {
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
    const { background: _background, ...withoutBackground } = environment;
    const rendererFrame = { camera, nodes, instanceBatches: this.#plan?.groundOnly ? [] : sceneFrame.instanceBatches, environment: withoutBackground };
    if (this.#preparing) {
      // `prepare` (#547): the first world frame's programs and textures, without drawing it.
      this.#preparing.pending.push(this.#renderer.prepare(rendererFrame, { roots: roots.slice() }));
      // The prepare submitted these roots: the first drawn frame need not submit them again, which draws a whole extra
      // frame (#855). A selection frame drawn since detaches them, which the next world frame notices.
      this.#submittedRoots = new Set(roots);
      this.#rootsStale = false;
      frame.stopped = true;
      return;
    }
    // Submitting roots adds them to the renderer's scene, and anything later added under a submitted root is drawn without
    // it; `renderImportedRoots` also draws a whole frame, so it runs only when the set of roots changes, not each time a
    // streamed cell, tile or group joins one (a doubled frame every few metres of walking).
    const detached = !this.#impacts.root.parent || !this.#kitEffects.root.parent || !this.#raidSmoke.root.parent || !this.#raidSigns.root.parent;
    if (detached || (this.#rootsStale && !sameRoots(roots, this.#submittedRoots))) {
      this.#renderer.renderImportedRoots({ camera, roots: roots.slice() });
      this.#submittedRoots = new Set(roots);
    }
    this.#rootsStale = false;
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
    this.#classHud.update(projection, catalog, now);
    this.#weaponMode.textContent = projection.viewer.weaponDrawn
      ? "Combat · Sheathe weapon [H]"
      : "Exploration · Draw weapon [H]";
    this.#weaponMode.dataset.mode = projection.viewer.weaponDrawn ? "combat" : "exploration";
    this.#weaponMode.disabled = projection.viewer.dead;
    this.#progressionHud.update(projection, now);
    this.#minimap.update(scenery.scenery, { x: self.x, z: self.z });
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
    this.#frameWork.panelRenders += LATEST_PANELS;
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
      units.push(ingested, this.#seconds);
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

  /** Screen anchors above every projected NPC, from the camera this frame drew with. */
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
    // Every other living player is selectable: a foe to attack or a friend to heal and shield (#303).
    const viewerId = this.#lastProjection?.viewerId;
    const selectablePlayers = new Set<number>();
    const units = this.#lastProjection?.units;
    for (let index = 0; units && index < units.count; index += 1) {
      if (units.kind(index) === "player" && units.id(index) !== viewerId && !units.has(index, "dead")) { selectablePlayers.add(units.id(index)); }
    }
    return this.#gpuDrawn ? this.#gpuPick(event, centred, rect, selectablePlayers) : this.#picking.pick(point, this.#camera, this.#lastSceneryNodes, this.#lastUnitNodes, this.#lastInstanceBatches, this.#models.pickables(), [...(this.#inn?.pickables() ?? []), ...[this.#outpost, this.#fortifications, this.#settlement].flatMap((kit) => kit?.pickables() ?? [])], selectablePlayers, { width: rect.width, height: rect.height, pointerType: event.pointerType });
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
    this.#pendingKitArea = this.#areas.find((area) => area.id === entry) ?? null;
    // The WebGPU world's art is its bundle files, fetched whole from the page's start (#1382).
    if (this.#gpuDrawn) { return; }
    this.#regions?.plan(entry, others, this.#selectionLoading());
    this.#loadSelectionKits();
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
    return this.#regions?.progress(id) ?? { loaded: 0, total: 0 };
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
    return this.#regions?.entryReady(id) ?? false;
  }

  /** Called whenever another art piece settles. */
  set onArtProgress(callback: (() => void) | null) {
    this.#onArtProgress = callback;
  }

  /** Debug-only hooks for screenshots and measurements; the simulation never sees them. */
  debugApi() {
    return {
      /** The staged frame's work since the last call (#1060): stage calls, panel redraws and root-list rebuilds. */
      takeFrameWork: () => this.takeFrameWork(),
      /** The garment library's cache work and the dressed characters' draws (#1332). */
      garments: () => this.#models.garmentWork(),
      setPresentationTime: (seconds: number | null) => {
        if (seconds !== null && !Number.isFinite(seconds)) {
          throw new Error("Presentation time must be finite");
        }
        this.#presentationTime = seconds;
      },
      presentationFrame: () => ({
        environment: this.#lastEnvironment,
        effectNodes: structuredClone(this.#lastEffectNodes),
        work: this.#lastWork,
        vertexColoredNodes: this.#lastSceneryNodes.filter((node) => node.geometry.kind === "mesh" && node.geometry.colors?.length).length,
        emissiveNodes: this.#lastSceneryNodes.filter((node) => node.emissive !== undefined).length,
      }),
      viewpoints: Object.keys(DEBUG_VIEWPOINTS),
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
      /** Stops (or resumes) advancing the world source, so captures at several poses see one zone state (#753). */
      holdWorld: (hold: boolean) => {
        this.#holdWorld = hold;
      },
      follow: () => {
        this.#flyTo = null;
      },
      controls: () => ({ mode: this.interaction.cameraMode, pointer: this.interaction.pointerOwner, heading: this.#orbit.heading }),
      /** Named areas with their bounds in simulation units, for tools that walk the regions. */
      areas: () => structuredClone(this.#areas),
      /** Starts every area's art, which otherwise streams in around the character. */
      fetchAllArt: () => this.#regions?.fetch(null),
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
        if (!this.#reliefAt) {
          throw new Error("Scenery is not loaded");
        }
        return this.#reliefAt(x, z);
      },
      /** Node IDs the last frame drew for one unit, e.g. `unit-creature-108`. */
      /** Includes `<identity>-model` while the unit is drawn by its imported Quaternius model. */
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
      inn: () => this.#inn?.observe("greyhaven.inn") ?? null,
      /** Elden's private home (#158), likewise. */
      marshalHouse: () => this.#inn?.observe("greyhaven.marshal-house") ?? null,
      /** The Outpost kit buildings (#420): whether their modules loaded and which are placed. */
      outpost: () => this.#outpost?.observe() ?? null,
      fortifications: () => this.#fortifications?.observe() ?? null,
      /** The Battle Royale fortress kit (#591): whether it is drawn, its entries, pieces and drawn levels. */
      fortress: () => this.#fortress?.observe() ?? null,
      /** The market square's settlement props (#421): whether they loaded and which are placed. */
      settlement: () => this.#settlement?.observe() ?? null,
      /** Greyhaven's trees, rocks and bushes (#49): whether the bundle loaded, and how many instances each entry level draws. */
      nature: () => this.#nature?.observe() ?? null,
      /** Greyhaven's ladders, ropes and ivy (#621): whether the climbing kit loaded, and how many instances each part level draws. */
      climbing: () => this.#climbing?.observe() ?? null,
      /** Greyhaven's highland crags (#668): whether the crag kit loaded, and how many instances each module level draws. */
      crag: () => this.#crag?.observe() ?? null,
      /** The limestone blocks Greyhaven's rocks are drawn as (asset-tooling#536), likewise. */
      limestone: () => this.#inventoryKit("limestone")?.observe() ?? null,
      /** The stones along Greyhaven's watercourses (asset-tooling#538), likewise. */
      river: () => this.#inventoryKit("river")?.observe() ?? null,
      /** Any ordinary placed kit of the shared inventory (#683) by name, likewise. */
      placedKit: (name: string) => this.#inventoryKit(name)?.observe() ?? null,
      ground: () => this.#ground?.observe() ?? null,
      /** The grass field (#832): resident cells, clumps and triangles drawn last frame, or null without one. */
      grass: () => this.#grass?.observe() ?? null,
      /** The walk-in cottages (#843) the viewer stands in, and how many Outpost kit parts are cottage roofs. */
      cottages: (feet: [number, number, number]) => ({ inside: [...(this.#inn?.cottagesInside(feet) ?? [])], roofs: this.#outpost?.cottageRoofCount() ?? 0 }),
      /** Applies a world detail level as the setting would. */
      setWorldDetail: (detail: WorldDetail) => this.setWorldDetail(detail),
      /** The static groups (#526): how many exist, are resident, and of the merged ones are in their batches. */
      staticStream: () => this.#sceneryBatches?.observe() ?? null,
      /** The ambient animals (#419): whether they loaded, and each one's entry, clip and feet. */
      ambient: () => this.#ambient?.observe() ?? null,
      /** The strike and spell effect bundles (#894): whether they loaded, their entries and the effects last shown. */
      kitEffects: () => this.#kitEffects.observe(),
      /** The units of the last projection (kind, id, creature family, position in metres). */
      projectedUnits: () => this.#lastProjectedUnits,
      /** The projected animal (wolf, boar, vermin) nearest to a point in metres, or null. */
      nearestAnimal: (x: number, z: number) => nearestAnimal(this.#lastProjectedUnits, x, z),
      stats: () => ({
        presentationFingerprint: this.#presentationFingerprint,
        buildMs: Number(this.#buildMs.toFixed(1)),
        scene: this.#scene?.stats ?? null,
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
