import type { SceneryExportParts } from "./scenery";
import type { StartZone } from "./start-zone";

/**
 * The zone content's costly base parts and the presented world's derived scenery, static scene, terrain far levels and
 * grass, built in a
 * worker (#855) by its own instance of the same `mmorpg-wasm` build, so the page's instance seeds them instead of
 * blocking the page for seconds deriving them.
 * Every failure, or a browser without workers, reads as null: the page then derives as before.
 */

/**
 * What the page sends the worker: the compiled module at once, then the start zone to derive (#2117) with what the
 * derived-data cache held of it for this release
 * (#526, #855): the terrain grids and the zone content's base parts (`LocalZone.hostedContentSeed`), each or both null.
 * The zone's fetched dressing files (`zoneDressingFiles`) arrive once the character has been shown.
 */
export type DerivedWorldRequest =
  | { kind: "module"; module: WebAssembly.Module }
  | { kind: "cached"; zone: ZoneToDerive; grids: Uint8Array | null; content: Int32Array | null }
  | { kind: "dressing"; files: Uint8Array[] }
  | { kind: "projection"; id: number; request: EntryProjectionRequest };

/** The start zone a worker derives: its ID and its name, by which its dressing is seeded. */
export type ZoneToDerive = Pick<StartZone, "zone" | "name">;

/**
 * What `entryProjection` reads for the selected character (#1919): its stored entry (as the page's character storage
 * holds it, absent for a character never stored), the browser's saved world and the chosen class, sex, look and
 * pending physique. The worker answers with the same bytes the page's own instance would make.
 */
export type EntryProjectionRequest = {
  character: string;
  /** The start zone the page hosts. */
  zone: number;
  entry: Uint8Array | undefined;
  classId: number;
  sex: number;
  checkpoint: Uint8Array | undefined;
  look: Uint8Array | undefined;
  physique: Uint16Array | undefined;
};

/** The terrain grids (`terrainGridCache`) and the scenery export's parts (`scenery`, #1085). */
export type DerivedScenery = { grids: Uint8Array; scenery: SceneryExportParts };

/**
 * The static scene's layout (`staticSceneLayout`: its JSON as UTF-8, handed to the page's instance without decoding),
 * its buffers (`staticScene*`) and its skeleton (`staticSceneSkeleton`, with the terrain's weights).
 */
export type DerivedScene = {
  layout: Uint8Array;
  vertices: Float32Array;
  indices: Uint32Array;
  models: Float32Array;
  skeleton: Uint8Array;
};

/** Every terrain tile's far level (`terrainFarLevels`) of the scene with `prefix` (`staticScenePrefix`). */
export type DerivedFarLevels = { prefix: string; levels: Float32Array };

export type DerivedWorldMessage =
  | { kind: "content"; seed: Int32Array | null }
  | ({ kind: "scenery" } & DerivedScenery)
  | ({ kind: "scene" } & DerivedScene)
  | ({ kind: "far" } & DerivedFarLevels)
  | { kind: "grass"; grass: Uint8Array }
  | { kind: "projection"; id: number; bytes: Uint8Array | null }
  | { kind: "failed"; message: string };

/**
 * The worker's five answers, in order, each null once the worker failed or never ran. The worker starts once
 * `supplyCached` gave it the derived-data cache's terrain grids and content seed (each null on a miss). `content` is the
 * zone content's costly base parts and compiled definitions (`LocalZone.hostedContentSeed`) as the worker built them,
 * or null when it reused the cached seed or the zone is not Greyhaven, whose content alone has a seed. `far` is the
 * terrain's far levels, `grass` the grass's seed (`grassSeed`).
 *
 * The worker also answers `projection` (#1919), from when its content is in until `stop` (Enter World): the selected
 * character's expected entry projection, a read-only zone copy that blocked the picker for a third of a second on the
 * page. It resolves to null once the worker failed or was stopped, and the page then makes it itself.
 *
 * `stop` ends only the projections at once: the entry waits for the five answers, so the worker ends after the last of
 * them (#1964). One that never got the dressing ends there, with null for the rest.
 */
export type DerivedWorld = {
  supplyCached(zone: ZoneToDerive, grids: Uint8Array | null, content: Int32Array | null): void;
  supplyDressing(files: Uint8Array[]): void;
  projection(request: EntryProjectionRequest): Promise<Uint8Array | null>;
  stop(): void;
  content: Promise<Int32Array | null>;
  scenery: Promise<DerivedScenery | null>;
  scene: Promise<DerivedScene | null>;
  far: Promise<DerivedFarLevels | null>;
  grass: Promise<Uint8Array | null>;
};

/** The worker as the page sees it; tests replace it. */
export type DerivedWorldWorker = {
  onmessage: ((event: MessageEvent<DerivedWorldMessage>) => void) | null;
  onerror: ((event: ErrorEvent) => void) | null;
  postMessage(message: DerivedWorldRequest): void;
  terminate(): void;
};

function createWorker(): DerivedWorldWorker | null {
  if (typeof Worker !== "function") { return null; }
  try {
    return new Worker(new URL("./derived-world.worker.ts", import.meta.url), { type: "module" });
  } catch {
    return null;
  }
}

/** Starts the derivation in a worker; it ends with the page's `stop` and its last answer, or with a failure. */
export function deriveWorld(module: WebAssembly.Module, create: () => DerivedWorldWorker | null = createWorker): DerivedWorld {
  const worker = create();
  if (!worker) {
    return {
      supplyCached: () => {}, supplyDressing: () => {}, projection: () => Promise.resolve(null), stop: () => {},
      content: Promise.resolve(null), scenery: Promise.resolve(null), scene: Promise.resolve(null),
      far: Promise.resolve(null), grass: Promise.resolve(null),
    };
  }
  let stopped = false;
  let supplied = false;
  let answered = false;
  let nextProjection = 0;
  const projections = new Map<number, (bytes: Uint8Array | null) => void>();
  let settleContent: (value: Int32Array | null) => void = () => {};
  let settleScenery: (value: DerivedScenery | null) => void = () => {};
  let settleScene: (value: DerivedScene | null) => void = () => {};
  let settleFar: (value: DerivedFarLevels | null) => void = () => {};
  let settleGrass: (value: Uint8Array | null) => void = () => {};
  const content = new Promise<Int32Array | null>((resolve) => { settleContent = resolve; });
  const scenery = new Promise<DerivedScenery | null>((resolve) => { settleScenery = resolve; });
  const scene = new Promise<DerivedScene | null>((resolve) => { settleScene = resolve; });
  const far = new Promise<DerivedFarLevels | null>((resolve) => { settleFar = resolve; });
  const grass = new Promise<Uint8Array | null>((resolve) => { settleGrass = resolve; });
  const endProjections = () => {
    stopped = true;
    for (const settle of projections.values()) { settle(null); }
    projections.clear();
  };
  /** Ends the worker; what it has not answered is null, so nothing waits for it any more. */
  const end = () => {
    worker.terminate();
    endProjections();
    settleContent(null);
    settleScenery(null);
    settleScene(null);
    settleFar(null);
    settleGrass(null);
  };
  const fail = (message: string) => {
    console.warn(`Deriving the world in a worker failed; the page derives it instead: ${message}`);
    end();
  };
  worker.onmessage = ({ data }) => {
    if (data.kind === "content") {
      settleContent(data.seed);
    } else if (data.kind === "scenery") {
      settleScenery({ grids: data.grids, scenery: data.scenery });
    } else if (data.kind === "scene") {
      const { layout, vertices, indices, models, skeleton } = data;
      settleScene({ layout, vertices, indices, models, skeleton });
    } else if (data.kind === "far") {
      settleFar({ prefix: data.prefix, levels: data.levels });
    } else if (data.kind === "grass") {
      // The last answer.
      settleGrass(data.grass);
      answered = true;
      if (stopped) { end(); }
    } else if (data.kind === "projection") {
      projections.get(data.id)?.(data.bytes);
      projections.delete(data.id);
    } else {
      fail(data.message);
    }
  };
  worker.onerror = (event) => {
    event.preventDefault();
    fail(event.message);
  };
  worker.postMessage({ kind: "module", module });
  return {
    supplyCached: ({ zone, name }, grids, content) => { worker.postMessage({ kind: "cached", zone: { zone, name }, grids, content }); },
    supplyDressing: (files) => {
      supplied = true;
      worker.postMessage({ kind: "dressing", files });
    },
    projection: (request) => {
      if (stopped) { return Promise.resolve(null); }
      const id = nextProjection++;
      return new Promise<Uint8Array | null>((resolve) => {
        projections.set(id, resolve);
        worker.postMessage({ kind: "projection", id, request });
      });
    },
    stop: () => { if (answered || !supplied) { end(); } else { endProjections(); } },
    content, scenery, scene, far, grass,
  };
}


/** The exact terrain grids restored or derived for the other presentation module on this page. */
export let sharedTerrainGrids: Uint8Array | null = null;
export function shareTerrainGrids(bytes: Uint8Array | null): void { sharedTerrainGrids = bytes; }


export let sharedSceneSkeleton: Promise<Uint8Array | null> = Promise.resolve(null);
export function shareSceneSkeleton(scene: Promise<DerivedScene | null>): void {
  sharedSceneSkeleton = scene.then(result => result?.skeleton ?? null);
}
