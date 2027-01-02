import * as THREE from "three";
import type { RendererInstanceBatch, RendererSceneNode } from "@moritzbrantner/three-d-renderer";
import { viewerIndex, type ProjectionView } from "../replication";
import type { WorldDetail } from "../settings/preferences";
import { loadGraph } from "../load-graph/load-graph";
import { markStartup } from "../startup-marks";
import { wasm } from "../wasm";
import { AmbientAnimals } from "./ambient-animals";
import { ArtPrefetch } from "./art-prefetch";
import { CompositionKit } from "./composition-kit";
import { isOutpostArea, kitNearPoint, shelteredOutpost } from "./crater-streaming";
import { EntryPrebuild, STATIC_PARTS, type DerivedParts, type EntryPreview, type PrebuildWork } from "./entry-prebuild";
import type { GrassSpeciesParams } from "@moritzbrantner/three-lighting";
import { Grass } from "./grass";
import { Ground } from "./ground";
import { KitModules, OUTPOST_BUNDLE, SETTLEMENT_BUNDLE } from "./kit-modules";
import { Livestock } from "./livestock";
import type { OrbitCamera, Vec3 } from "./orbit-camera";
import { PlacedKit, type PlacedKitSource } from "./placed-kit";
import type { Area } from "./scenery";
import { BatchedScenery } from "./static-batches";
import { SceneryFrame, buildSceneryScene, readStaticLayout, readStaticScene, type DrawnKits, type SceneryScene, type StaticSceneData } from "./scenery-nodes";
import type { ImportedModelKind, ViewerLook } from "./unit-presenter";
import type { QuaterniusUnits } from "./units/quaternius-units";
import { WalkInBuildings } from "./walk-in-buildings";
import type { ZoneWorld } from "./world-source";
import { ZoneLifecycle } from "./zone-lifecycle";
import type { WorldInput } from "./world-interaction";

/** The static scene's ground part (`#buildStaticPart`), which waits for the terrain's far levels (#855). */
const GROUND_PART = STATIC_PARTS - 2;
/** The ground part places far terrain tiles for this long per call (#1919). */
const GROUND_BUDGET_MS = 25;
/** The static scene's last part, the grass, which waits for the grass's seed (#855). */
const GRASS_PART = STATIC_PARTS - 1;

/** Areas within this distance of the player (60 m) have their art fetched ahead of arrival. */
const STREAM_RADIUS_UNITS = 6_000;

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
  /** Each area's pieces and every piece, from the shared load plan (#1810, `areaPieces`). */
  readonly #areaPieces: ReadonlyMap<number, readonly string[]>;
  readonly #allPieces: readonly string[];
  /** Pieces reported to the load graph as queued. */
  readonly #queuedReported = new Set<string>();
  readonly #prefetch: ArtPrefetch;

  constructor(world: ZoneWorld, models: QuaterniusUnits, inn: WalkInBuildings, outpost: KitModules, settlement: KitModules, ambient: AmbientAnimals, onProgress: () => void) {
    this.#world = world;
    // The figure, each area's creature models and residents, and the inn, Outpost kit (#420), settlement props (#421)
    // and ambient animals (#419) standing in it: the shared load plan's area pieces, in this load order.
    const art = JSON.parse(wasm.areaPieces()) as { pieces: Record<string, string[]>; all: string[]; innArea: number | null };
    this.#innArea = art.innArea;
    this.#areaPieces = new Map(Object.entries(art.pieces).map(([id, pieces]) => [Number(id), pieces]));
    this.#allPieces = art.all;
    // Bundle glTF files share textures; three's file cache serves a repeat from memory instead
    // of downloading it again, and is emptied whenever no piece is loading.
    THREE.Cache.enabled = true;
    const start = (piece: string): Promise<unknown> => (piece === "inn" ? inn.load() : piece === "outpost" ? outpost.load() : piece === "settlement" ? settlement.load()
      : piece === "ambient" ? ambient.load() : piece === "residents" ? models.preloadResidents() : models.preloadWorld(piece as ImportedModelKind));
    this.#prefetch = new ArtPrefetch(
      (piece) => {
        // The load graph (#1810) sees each piece start and settle; a piece that resolved false failed to load.
        loadGraph.report(`part:${piece}`, "fetching");
        return start(piece).then((value) => {
          loadGraph.report(`part:${piece}`, value === false ? "failed" : "warmed");
          return value;
        }, (error: unknown) => {
          loadGraph.report(`part:${piece}`, "failed");
          throw error;
        });
      },
      (idle) => {
        if (idle) { THREE.Cache.clear(); }
        onProgress();
      },
      // The load budgets (#1811): how many background pieces load at a time.
      (JSON.parse(wasm.loadBudgets()) as { backgroundPieces: number }).backgroundPieces,
    );
  }

  /** The pieces area `id` needs (every piece for `null`). */
  #pieces(id: number | null): readonly string[] {
    if (id === null) { return this.#allPieces; }
    return this.#areaPieces.get(id) ?? ["Ranger"];
  }

  /** Reports the background queue's pieces to the load graph once each. */
  #reportQueued(): void {
    for (const piece of this.#prefetch.queued) {
      if (!this.#queuedReported.has(piece)) {
        this.#queuedReported.add(piece);
        loadGraph.report(`part:${piece}`, "queued");
      }
    }
  }

  /** Starts `pieces` (model kinds, `residents`) now, keeping the queued plan (#1821). */
  request(pieces: readonly string[]): void {
    this.#prefetch.request(pieces);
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
    this.#reportQueued();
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

  discardQueue(): void { this.#prefetch.plan({ foreground: [], background: [] }); }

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

/** A placed kit of the zone: whether its load was asked for and has settled. */
type PlacedKitEntry = { kit: PlacedKit; source: PlacedKitSource; requested: boolean; settled: boolean };

/** Starts a placed kit's load, reporting it to the load graph (#1810) as `part:kit:<name>`. */
function loadPlacedKit(entry: PlacedKitEntry, onSettled: () => void): void {
  const id = `part:kit:${entry.source.kit}`;
  loadGraph.report(id, "fetching");
  const settle = (state: "warmed" | "failed") => {
    entry.settled = true;
    loadGraph.report(id, state);
    onSettled();
  };
  void entry.kit.load().then((drawn) => settle(drawn ? "warmed" : "failed"), () => settle("failed"));
}

type SceneSettings = () =>{ detail: WorldDetail; anisotropy: number };
type BuiltScene = { scene: SceneryScene; sceneryFrame: SceneryFrame };

/** A loaded zone's retained scene and streaming art, including while its view is detached. */
class PresentedZone {
  readonly #lifetime = new ZoneLifecycle();
  readonly scenery: ZoneWorld["scenery"];
  readonly arena: boolean;
  readonly occluders: Box[];
  readonly inn: WalkInBuildings;
  readonly outpost: KitModules;
  readonly fortifications: KitModules;
  readonly settlement: KitModules;
  readonly fortress: CompositionKit | null;
  readonly ambient: AmbientAnimals;
  readonly livestock: Livestock;
  readonly nature: PlacedKit;
  readonly climbing: PlacedKit;
  readonly crag: PlacedKit;
  readonly gather: PlacedKit;
  readonly kits: readonly PlacedKit[];
  readonly #placedKits: PlacedKitEntry[];
  /** Each area's entry kits (`#entryKits`), read from the shared plan once. */
  readonly #entryKitsByArea = new Map<number, ReadonlySet<string>>();
  readonly #onProgress: () => void;
  readonly #regions: RegionArt | null;
  readonly buildMs: number;
  #pendingKitArea: Area | null = null;
  #avatarPrepared = false;
  #restModels: Float32Array | null = null;
  /** The scene part's layout and data, each read in a step before it is built. */
  #sceneLayout: StaticSceneData["layout"] | null = null;
  #sceneData: StaticSceneData | null = null;
  /** The ground while its far levels are still being placed. */
  #placing: Ground | null = null;
  #builtScene: BuiltScene | null = null;
  ground: Ground | null = null;
  grass: Grass | null = null;
  sceneryBatches: BatchedScenery | null = null;
  staticParts = 0;

  constructor(
    readonly world: ZoneWorld,
    readonly gpuDrawn: boolean,
    private readonly models: QuaterniusUnits,
    private readonly settings: SceneSettings,
    private readonly rootsChanged: () => void,
    onProgress: () => void,
  ) {
    const started = performance.now();
    this.#onProgress = () => { if (!this.#lifetime.retired) { onProgress(); } };
    this.scenery = world.scenery;
    this.arena = world.arena ?? false;
    this.nature = this.#lifetime.own(new PlacedKit(world.scenery.nature));
    this.climbing = this.#lifetime.own(new PlacedKit(world.scenery.climbing));
    this.crag = this.#lifetime.own(new PlacedKit(world.scenery.crag));
    this.gather = this.#lifetime.own(new PlacedKit(world.scenery.gather));
    this.kits = world.scenery.kits.map((source) => this.#lifetime.own(new PlacedKit(source)));
    this.#placedKits = [
      { kit: this.nature, source: world.scenery.nature, requested: false, settled: false },
      { kit: this.climbing, source: world.scenery.climbing, requested: false, settled: false },
      { kit: this.crag, source: world.scenery.crag, requested: false, settled: false },
      { kit: this.gather, source: world.scenery.gather, requested: false, settled: false },
      ...this.kits.map((kit, index) => ({ kit, source: world.scenery.kits[index]!, requested: false, settled: false })),
    ];
    this.inn = this.#lifetime.own(new WalkInBuildings(world.scenery.buildings.set()));
    const fortEntry = (key: string) => key.startsWith("greyhaven.fort.");
    this.outpost = this.#lifetime.own(new KitModules(OUTPOST_BUNDLE, "Outpost kit", world.scenery.outpost.entries.filter((key) => !fortEntry(key)), world.scenery.outpost.placements.filter(({ key }) => !fortEntry(key)), { wear: true }));
    this.fortifications = this.#lifetime.own(new KitModules(`${import.meta.env.BASE_URL}authored/greyhaven-fort/`, "Greyhaven fortifications", world.scenery.outpost.entries.filter(fortEntry), world.scenery.outpost.placements.filter(({ key }) => fortEntry(key))));
    this.settlement = this.#lifetime.own(new KitModules(SETTLEMENT_BUNDLE, "settlement props", world.scenery.settlement.entries, world.scenery.settlement.placements));
    // The arena's fortress kit (#591) loads at once: the whole fortress is in view from the courtyard.
    this.fortress = world.scenery.fortress ? this.#lifetime.own(new CompositionKit(world.scenery.fortress)) : null;
    // Greyhaven's art streams in region by region (#240): the selection screen fetches the
    // starting area's pieces, and play fetches each area the player approaches.
    this.ambient = this.#lifetime.own(new AmbientAnimals(world.scenery.ambient));
    this.livestock = this.#lifetime.own(new Livestock(world.scenery.livestock));
    this.#regions = gpuDrawn ? null : new RegionArt(world, models, this.inn, this.outpost, this.settlement, this.ambient, this.#onProgress);
    this.showVeins([]);
    this.occluders = occluders(world);
    this.buildMs = performance.now() - started;
  }

  matches(world: ZoneWorld): boolean {
    return this.scenery === world.scenery && this.arena === Boolean(world.arena);
  }

  get builtScene(): BuiltScene | null { return this.#builtScene; }
  get scene(): SceneryScene | null { return this.#builtScene?.scene ?? null; }

  retire(): void {
    this.#lifetime.retire();
    this.#regions?.discardQueue();
  }

  warmAvatar(selectionLoading: () => "figure" | "dress" | null): void {
    if (this.gpuDrawn) { return; }
    void this.models.preloadWorld("Ranger").then(() => {
      if (this.#lifetime.retired) { return; }
      this.#avatarPrepared = true;
      this.#loadSelectionKits(selectionLoading());
      void this.fortress?.load();
    });
  }

  prefetchSelection(entry: number, others: readonly number[], selection: "figure" | "dress" | null): void {
    if (this.gpuDrawn) { return; }
    this.#pendingKitArea = this.scenery.scenery.areas.find((area) => area.id === entry) ?? null;
    this.#regions?.plan(entry, others, selection);
    this.#loadSelectionKits(selection);
  }

  #loadSelectionKits(selection: "figure" | "dress" | null): void {
    const area = this.#pendingKitArea;
    if (!this.#avatarPrepared || !area || !(this.#regions?.entryReady(area.id) ?? false) || selection !== null) { return; }
    this.#loadKitsForArea(area);
    void this.fortifications.load();
  }

  /**
   * Art the shown units need wherever they stand (#1821): model kinds and `residents` no area's
   * spawn list named, such as the combat sandbox's runtime spawns. Each starts once.
   */
  requestUnitArt(pieces: readonly string[]): void {
    this.#regions?.request(pieces);
  }

  approach(at: [number, number] | null): void {
    if (this.gpuDrawn) { return; }
    this.#regions?.approach(at, this.scenery.scenery.areas);
    if (at) { this.loadKitsNearPoint(at); }
  }

  /**
   * Review only: every region's art and every placed kit, wherever the avatar stands (#1598). Resolves once every
   * placed kit has loaded or failed, at most a minute on, so no review pose is shot before its art (#1705).
   */
  fetchAllArt(): Promise<void> {
    this.#regions?.fetch(null);
    const loads = this.#placedKits.map((entry) => {
      entry.requested = true;
      return entry.kit.load();
    });
    const limit = new Promise((done) => setTimeout(done, 60_000));
    return Promise.race([Promise.allSettled(loads), limit]).then(() => undefined);
  }
  artProgress(id: number | null): { loaded: number; total: number } {
    return this.#regions?.progress(id) ?? { loaded: 0, total: 0 };
  }
  /**
   * Whether area `id`'s entry tier (#1811) has settled: its inn (#395) and the placed kits of its surroundings, which the
   * shared plan lists as `T1` (`entryKits`). The rest of the area and its neighbours stream in after Enter World.
   */
  entryArtReady(id: number): boolean {
    if (!(this.#regions?.entryReady(id) ?? false)) { return false; }
    const kits = this.#entryKits(id);
    return this.#placedKits.every((entry) => entry.settled || !kits.has(entry.source.kit));
  }

  /**
   * The placed kits of area `id`'s surroundings (#1811, `entryKits`): the one list the page both requests
   * (`#loadKitsForArea`) and waits for (`entryArtReady`), so entry never waits for a kit nobody asked for (#1972).
   */
  #entryKits(id: number): ReadonlySet<string> {
    let kits = this.#entryKitsByArea.get(id);
    if (!kits) {
      kits = new Set(wasm.entryKits(id));
      this.#entryKitsByArea.set(id, kits);
    }
    return kits;
  }

  buildThrough(part: number): void {
    while (this.staticParts < part) { this.buildStaticPart(); }
  }

  /**
   * Prepare the nature kit, which the shared plan counts with the static world of every area, and only the authored kits
   * around the selected area, including the Outpost cliff rim.
   */
  #loadKitsForArea(area: Area): void {
    const kits = this.#entryKits(area.id);
    for (const entry of this.#placedKits) {
      if (!entry.requested && (entry.kit === this.nature || kits.has(entry.source.kit))) {
        entry.requested = true;
        loadPlacedKit(entry, this.#onProgress);
      }
    }
  }

  /** Whether an inventory kit that replaces stand-in `name` draws (#1011): the static scene then hides that fallback. */
  standInDrawn(name: keyof DrawnKits): boolean {
    return this.#placedKits.some(({ kit, source }) => source.standIn === name && kit.drawn);
  }

  /** The terrain already screens distant placed kits; stream new categories on approach. */
  loadKitsNearPoint(at: readonly [number, number]): void {
    if (!this.#avatarPrepared || shelteredOutpost(at, this.scenery.scenery.areas)) { return; }
    const units = this.scenery.scenery.unitsPerMetre;
    for (const entry of this.#placedKits) {
      if (!entry.requested && kitNearPoint(entry.source, at, units, STREAM_RADIUS_UNITS)) {
        entry.requested = true;
        loadPlacedKit(entry, this.#onProgress);
      }
    }
  }

  /**
   * Builds the static scene's next part (`STATIC_PARTS` in all): the page's module realizing its seeded scene (its
   * terrain tiles, on the first read of the rest transforms), the decoded scene, the batches its groups stream into, the
   * ground (its far levels as the worker packed them, once seeded), the grass. The selection screen's prebuild builds one
   * per idle slice (#855). Three parts take several calls (#1919): the seeded scene's terrain tiles
   * (400 ms in one task), the decoded scene (its layout and its buffers read, then built) and the ground's far levels. False while a piece
   * of the part is left, true once it is built.
   */
  buildStaticPart(): boolean {
    const part = this.staticParts;
    // The load graph (#1810): the terrain tiles realized, the scenery decoded and batched, the ground and the grass.
    const node = part === 0 ? "derived:terrain-tiles" : part <= 2 ? "part:static-scenery"
      : part === GROUND_PART ? "part:terrain" : part === GRASS_PART ? "part:grass" : null;
    if (node) { loadGraph.report(node, "fetching"); }
    const content = this.scenery.staticScene;
    if (part === 0 && !wasm.advanceStaticScene()) { return false; }
    if (part === 1 && !this.#sceneLayout) {
      this.#sceneLayout = readStaticLayout(content);
      return false;
    }
    if (part === 1 && !this.#sceneData) {
      this.#sceneData = readStaticScene(content, this.#sceneLayout!);
      return false;
    }
    if (part === GROUND_PART) {
      this.#placing ??= this.#lifetime.own(new Ground(content.terrainStream(), this.scene!.surfaces, this.scene!.cutaways));
      if (!this.#placing.advance(GROUND_BUDGET_MS)) { return false; }
    }
    this.staticParts += 1;
    if (part === 0) {
      this.#restModels = content.staticSceneMotion(0, false);
      loadGraph.report("derived:terrain-tiles", "warmed");
    } else if (part === 1) {
      const scene = buildSceneryScene(this.scenery.scenery, content, this.#restModels ?? undefined, this.#sceneData!);
      this.#restModels = null;
      this.#sceneLayout = null;
      this.#sceneData = null;
      this.#builtScene = { scene, sceneryFrame: new SceneryFrame(scene) };
      loadGraph.report("part:static-scenery", "decoded");
      // WebGPU draws the world (#1382): the page keeps the scene's data (surfaces, rooms, areas) for the camera and the
      // interface, and builds none of its three.js batches, ground or grass.
      if (this.gpuDrawn) {
        this.staticParts = STATIC_PARTS;
        markStartup("static-built");
      }
    } else if (part === 2) {
      this.sceneryBatches = this.#lifetime.own(new BatchedScenery(this.scene!, content.groupStream()));
      this.rootsChanged();
      loadGraph.report("part:static-scenery", "warmed");
    } else if (part === GROUND_PART) {
      this.ground = this.#placing!;
      this.#placing = null;
      this.ground.setAnisotropy(this.settings().anisotropy);
      void this.ground.load().then(
        () => loadGraph.report("part:terrain", "warmed"),
        () => loadGraph.report("part:terrain", "failed"),
      );
    } else if (part === GRASS_PART) {
      const stream = content.grassSpecies ? content.grassStream?.() : undefined;
      this.grass = stream
        ? new Grass({
          species: JSON.parse(content.grassSpecies!()) as Partial<GrassSpeciesParams>[],
          update: (x, y, z, most) => stream.update(x, y, z, most),
          resident: () => stream.resident(),
          frame: (index) => stream.frame(index),
          heights: (index) => stream.heights(index),
          coverage: (index) => stream.coverage(index),
          free: () => stream.free(),
        }, this.settings().detail)
        : null;
      if (this.grass) { this.#lifetime.own(this.grass); }
      loadGraph.report("part:grass", this.grass ? "warmed" : "failed");
      markStartup("static-built");
    }
    return true;
  }

  /** Draws each ore vein full, or spent when the projection lists it (#917). */
  showVeins(spent: readonly number[]): void {
    this.scenery.veins.forEach((vein, index) => {
      const isSpent = spent.includes(index);
      this.gather.setHidden(vein.full, isSpent);
      this.gather.setHidden(vein.spent, !isSpent);
    });
  }

  /**
   * Starts behind the character, or turned in eighth turns until the sight
   * line clears every structure. The camera itself never collides; this only
   * frames the first view of a session, deterministically.
   */
  lookFirst(orbit: OrbitCamera, focus: Vec3, facing: number, groundAt: (x: number, z: number) => number): void {
    for (const step of [0, 2, -2, 1, -1, 3, -3, 4]) {
      orbit.lookAlong(facing + (step * Math.PI) / 4);
      const view = orbit.view(focus, groundAt);
      if (!obstructed(this.occluders, view.target, view.eye)) {
        return;
      }
    }
    orbit.lookAlong(facing);
  }

}

/** Enter World makes its figures over at most this many tasks before it prepares the frame (#580). */
const MAX_FIGURE_ROUNDS = 400;
/**
 * What a hidden frame is run for: the renderer's uploads, or only one part of the frame in a task of its own (#1919) —
 * its figures, made in steps, or its HUD and panels, whose first run took 50 ms of the first visible frame.
 */
type DrawPreparation = { pending: Promise<unknown>[]; signal?: AbortSignal; only?: "figures" | "hud" };
type KeptEntry = { nodes: readonly RendererSceneNode[]; instanceBatches: readonly RendererInstanceBatch[] };
type PreviewReadiness = "new" | "pending" | "ready";
type ViewHost = {
  settings: SceneSettings;
  rootsChanged(): void;
  chooseBackend(world: ZoneWorld): boolean;
  loadPanelsAndModels(world: ZoneWorld): void;
  attach(input: WorldInput, projection: ProjectionView | null): void;
  detach(): void;
  selectionLoading(): "figure" | "dress" | null;
  animate(): boolean;
  composeEntry(entry: EntryPreview): boolean;
  /**
   * One prebuild slice warming what the entry prepare compiles besides the world (#1919); true once done, "waiting" while
   * its input is on its way (`resumePrebuild` once it arrived).
   */
  warmEntry(): boolean | "waiting";
  entryPrepareKey(): string;
  prepareEntry(entry: EntryPreview): Promise<void>;
  frame(world: ZoneWorld, input: WorldInput, look: ViewerLook, now: number): void;
  /** Whether the zone's skeleton draws `player` (#1904): a fighter under the fresh rules, who has no art model to wait for. */
  freshFighter(player: number): boolean;
};

/**
 * Owns the renderer's loaded zone, selection prebuild and attached view. WorldSession owns source
 * admission and release; a detached view keeps the loaded zone so a character can re-enter it.
 */
export class WorldViewLifecycle {
  #zone: PresentedZone | null = null;
  #backendChanged = false;
  #attachment: AbortController | null = null;
  #preparation: DrawPreparation | null = null;
  #selectionKeep: KeptEntry | null = null;
  #selectionStage: RendererSceneNode[] = [];
  #previewReadiness: PreviewReadiness = "new";
  #previewRootsStale = false;
  /** A world prepare put its roots and environment in the renderer since the preview last drew. */
  #previewStageReplaced = false;
  #derived: DerivedParts = { far: false, grass: false };
  #frameStaticBuilds = 0;
  readonly #prebuild: EntryPrebuild<EntryPreview>;
  onArtProgress: (() => void) | null = null;

  constructor(private readonly models: QuaterniusUnits, private readonly host: ViewHost) {
    this.#prebuild = new EntryPrebuild<EntryPreview>({
      staticBuilt: () => (this.#zone?.staticParts ?? 0) >= STATIC_PARTS,
      staticPartReady: () => this.#zone?.staticParts === GROUND_PART ? this.#derived.far
        : this.#zone?.staticParts === GRASS_PART ? this.#derived.grass : true,
      buildStaticPart: () => this.#zone?.buildStaticPart() ?? true,
      compose: (entry) => host.composeEntry(entry),
      warm: () => host.warmEntry(),
      prepareKey: () => host.entryPrepareKey(),
      prepare: (entry) => host.prepareEntry(entry),
    });
  }

  get zone(): PresentedZone | null { return this.#zone; }
  get loaded(): boolean { return this.#zone !== null && !this.#backendChanged; }
  get preparation(): DrawPreparation | null { return this.#preparation; }
  get attachmentSignal(): AbortSignal | undefined { return this.#attachment?.signal; }
  get selectionStage(): readonly RendererSceneNode[] { return this.#selectionStage; }
  get previewReadiness(): PreviewReadiness { return this.#previewReadiness; }

  /** The next load recomputes which backend can draw the zone, even when its scenery is unchanged. */
  invalidateBackend(): void { this.#backendChanged = true; }

  load(world: ZoneWorld): void {
    if (this.loaded && this.#zone?.matches(world)) { return; }
    this.#attachment?.abort();
    this.#zone?.retire();
    this.#prebuild.reset();
    this.#selectionKeep = null;
    const gpuDrawn = this.host.chooseBackend(world);
    this.#backendChanged = false;
    this.#zone = new PresentedZone(
      world, gpuDrawn, this.models, this.host.settings, this.host.rootsChanged,
      () => this.onArtProgress?.(),
    );
    this.host.loadPanelsAndModels(world);
    this.#zone.warmAvatar(() => this.host.selectionLoading());
  }

  enter(input: WorldInput, projection: ProjectionView | null): void {
    this.#attachment?.abort();
    this.#attachment = new AbortController();
    this.#prebuild.pause();
    this.#selectionKeep = null;
    this.host.attach(input, projection);
  }

  leave(): void {
    this.#attachment?.abort();
    this.#attachment = null;
    this.host.detach();
  }

  prebuild(world: ZoneWorld, entry: EntryPreview | null, prepare: boolean, derived: DerivedParts): void {
    if (!this.loaded || !this.#zone?.matches(world)) { return; }
    this.#derived = derived;
    // On WebGPU only the scene's data is built: there is no three.js entry view to compose.
    if (this.#zone.gpuDrawn) {
      this.#prebuild.request(null, null, false);
      return;
    }
    // The selected look leads the decoder (#1459); the prebuild's kits and textures wait.
    if (this.host.selectionLoading() !== null) {
      this.#prebuild.pause();
      return;
    }
    const key = entry && `${entry.feet.join(",")}|${entry.facing}|${wasm.zoneSkyHour(entry.tick, this.host.animate())}`;
    this.#prebuild.request(entry, key, prepare);
  }

  /** A warm step's input arrived (`warmEntry` said "waiting"): the prebuild goes on if it is still requested. */
  resumePrebuild(): void {
    this.#prebuild.resume();
  }

  keepEntry(entry: KeptEntry): void { this.#selectionKeep = entry; }
  selectionKept(): KeptEntry | null { return this.#selectionKeep; }

  rememberSelectionStage(stage: readonly RendererSceneNode[]): void {
    if (this.#selectionStage.length !== stage.length) {
      this.#selectionStage = stage.map((node) => ({ ...node, visible: false }));
    }
  }

  preparingPreview(prepared: Promise<unknown>): void {
    this.#previewReadiness = "pending";
    void prepared.catch((error: unknown) => {
      console.warn("Preparing the selection preview failed; it draws unprepared.", error);
    }).finally(() => { this.#previewReadiness = "ready"; });
  }

  /**
   * What the selection frame does before drawing: wait for preparation, keep its submitted roots, prepare changed
   * roots, or `restore` its roots and environment after a world prepare replaced them (`selectionRootsReplaced`).
   */
  previewFrame(changed: boolean): "wait" | "prepare" | "restore" | "keep" {
    this.#previewRootsStale ||= changed;
    if (this.#previewReadiness === "pending") { return "wait"; }
    const restore = this.#previewStageReplaced;
    this.#previewStageReplaced = false;
    if (!this.#previewRootsStale) { return restore ? "restore" : "keep"; }
    this.#previewRootsStale = false;
    return "prepare";
  }

  /** After preparing the world, the preview must restore its own roots and environment before drawing again. */
  selectionRootsReplaced(): void { this.#previewStageReplaced = true; }

  prebuildReport(): PrebuildWork & { settled: boolean; prepared: boolean; frameStaticBuilds: number; keptNodes: number; keptBatches: number } {
    return {
      ...this.#prebuild.work, settled: this.#prebuild.settled, prepared: this.#prebuild.prepared, frameStaticBuilds: this.#frameStaticBuilds,
      keptNodes: this.#selectionKeep?.nodes.length ?? 0, keptBatches: this.#selectionKeep?.instanceBatches.length ?? 0,
    };
  }

  buildStaticBeforeGround(world: ZoneWorld): Promise<void> { return this.#buildBefore(world, GROUND_PART); }
  buildStaticBeforeGrass(world: ZoneWorld): Promise<void> { return this.#buildBefore(world, GRASS_PART); }

  /**
   * Builds the static scene's parts the prebuild has not, up to `part`, one per task (#1919): Enter World before the
   * prebuild finished built them in the task the worker's scene arrived in (960 ms on WebGPU).
   */
  async #buildBefore(world: ZoneWorld, part: number): Promise<void> {
    while (this.loaded && this.#zone?.matches(world) && this.#zone.staticParts < part) {
      this.#zone.buildStaticPart();
      if (this.#zone.staticParts < part) { await new Promise((resolve) => { setTimeout(resolve, 0); }); }
    }
  }

  sceneForFrame(): BuiltScene {
    const zone = this.#zone;
    if (zone && zone.staticParts < STATIC_PARTS) {
      // Synchronous work only when entry came before the selection prebuild finished (#855).
      this.#frameStaticBuilds += 1;
      zone.buildThrough(STATIC_PARTS);
    }
    if (!zone?.builtScene) { throw new Error("The world view has no scenery loaded."); }
    return zone.builtScene;
  }

  /** Collects the renderer's uploads during a synchronous composition, then waits for them. */
  async prepareDraw(draw: () => void, signal?: AbortSignal, only?: DrawPreparation["only"]): Promise<void> {
    const pending: Promise<unknown>[] = [];
    this.#preparation = { pending, ...(signal ? { signal } : {}), ...(only ? { only } : {}) };
    try {
      draw();
    } finally {
      this.#preparation = null;
    }
    await Promise.all(pending);
  }

  /** Runs the attached world's first frame until the viewer and the renderer's uploads are ready. */
  async prepare(world: ZoneWorld, input: WorldInput, look: ViewerLook, now: number, sessionSignal: AbortSignal): Promise<void> {
    const attachment = this.#attachment;
    if (!attachment) { throw new Error("The world view has no attached player."); }
    const signal = AbortSignal.any([sessionSignal, attachment.signal]);
    signal.throwIfAborted();
    const projection = world.source.latestProjection();
    const viewer = projection ? viewerIndex(projection) : -1;
    if (!projection || viewer < 0) { throw new Error("The projection is missing the viewer's own unit."); }
    const kind = projection.units.has(viewer, "shapeshifted") ? "Wolf" : "Ranger";
    if (!this.#zone?.gpuDrawn && !await this.models.preload(kind)) {
      throw new Error(`The viewer's ${kind} model could not load. Check the bundle files (scripts/fetch-kits.sh).`);
    }
    const deadline = performance.now() + 30_000;
    while (true) {
      signal.throwIfAborted();
      // The frame's figures first, a step's worth per task (#1919, render-engine#580: all of them in the prepare's one
      // task took 0.5–0.7 s); the prepare then compiles and uploads them with the rest, in steps of its own.
      for (let round = 0; !this.#zone?.gpuDrawn && round < MAX_FIGURE_ROUNDS; round++) {
        await this.prepareDraw(() => this.host.frame(world, input, look, now), signal, "figures");
        signal.throwIfAborted();
        if (this.models.deferredFigures === 0) { break; }
        await new Promise<void>((resolve) => setTimeout(resolve, 0));
      }
      await this.prepareDraw(() => this.host.frame(world, input, look, now), signal);
      signal.throwIfAborted();
      await new Promise<void>((resolve) => setTimeout(resolve, 0));
      signal.throwIfAborted();
      // The viewer is drawn: its art model, or under the fresh fighting rules the zone's skeleton, which has none (#1904).
      if (this.#zone?.gpuDrawn || this.models.has(`unit-player-${projection.viewerId}`) || this.host.freshFighter(projection.viewerId)) {
        await this.prepareDraw(() => this.host.frame(world, input, look, now), signal, "hud");
        signal.throwIfAborted();
        return;
      }
      if (performance.now() >= deadline || (kind === "Ranger" && this.models.playerStatus(look.sex) === "failed")) {
        throw new Error("The viewer's figure could not be drawn. Check the character bundle files (scripts/fetch-kits.sh).");
      }
      await new Promise<void>((resolve) => setTimeout(resolve, 50));
      now = performance.now();
    }
  }
}
