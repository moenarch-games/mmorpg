import type { EntityKind, EntityRef } from "../entity-ref";
import { ingestedProjection, type ProjectionView } from "../replication";
import type { GraphicsPreferences } from "../settings/preferences";

import type { WorldRenderer } from "../generated/mmorpg-webgpu/mmorpg_webgpu.js";

/** What the world uses of the generated `mmorpg-webgpu` module and of its renderer; a test stands in for both. */
export type GpuModule = Pick<typeof import("../generated/mmorpg-webgpu/mmorpg_webgpu.js"), "bundlePaths" | "provideBundleFile" | "carriesContent"> & {
  WorldRenderer: { start(canvas: HTMLCanvasElement): Promise<Renderer> };
};
export type Renderer = Pick<WorldRenderer,
  "push" | "reset" | "leave" | "frame" | "setReducedMotion" | "setHeadwear" | "setGraphicsQuality" | "setInteraction" | "pick" | "report" | "loseDevice" | "stop" | "free"
  | "warm" | "warmStep">;

/**
 * Deterministic work of the page's side of the WebGPU world (the `gpu-world-frame` budget): calls into the module and
 * projections encoded for it.
 */
const work = { moduleCalls: 0, encodes: 0 };

export function gpuWorldWork(): Readonly<typeof work> {
  return { ...work };
}

/** What the WebGPU world did on the last animation frame (`mmorpg-webgpu`'s `WorldState`). */
export type GpuWorldState = "empty" | "uploading" | "drawing" | "recovering" | "failed";

const STATES: readonly GpuWorldState[] = ["empty", "uploading", "drawing", "recovering", "failed"];

/** Bundle files fetched at once; the browser queues the rest of a host's requests anyway. */
const FETCHES = 8;
/** Tries per bundle file: a dropped connection is retried, a missing file is not. */
const FETCH_TRIES = 3;

/** The renderer's counters (`WorldRenderer.report`), for the debug report and acceptance scripts. */
export type GpuWorldReport = {
  state: number; generation: number; frames: number; draws: number; shadowDraws: number; triangles: number; shadowTriangles: number;
  buildMs: number; renderMs: number; frameErrors: number; lastFrameError: string | null; gpuErrors: number; lastGpuError: string | null;
  lost: string | null; failed: string | null;
  /** Main-thread milliseconds of entering the zone, by step, and of the warm-up before it (#1455). */
  entry: {
    sceneryMs: number; sceneMs: number; presentationMs: number; uploadBuildMs: number; uploadMs: number; uploadFrames: number;
    /** `state`: 0 none, 1 running, 2 done, 3 ended by entering first. */
    warm: { state: number; ms: number; longestMs: number; pieces: number };
  };
};

/** Runs `piece` when the page has a moment, or soon after when the browser cannot say. */
function whenIdle(piece: () => void): void {
  if (typeof requestIdleCallback === "function") {
    requestIdleCallback(piece, { timeout: 500 });
  } else {
    setTimeout(piece, 50);
  }
}

/** How far the presentation's bundle files are: `failed` names the first one that could not be fetched. */
export type BundleProgress = { loaded: number; total: number; bytes: number; failed: string | null };

async function fetchFile(url: string): Promise<Uint8Array> {
  let last: unknown = null;
  for (let attempt = 0; attempt < FETCH_TRIES; attempt += 1) {
    try {
      const response = await fetch(url);
      if (response.ok) { return new Uint8Array(await response.arrayBuffer()); }
      // A missing or refused file stays that way: only a failed request or a server error is tried again.
      last = new Error(`${response.status} ${response.statusText}`);
      if (response.status < 500) { break; }
    } catch (error) {
      last = error;
    }
  }
  throw new Error(`${url}: ${last instanceof Error ? last.message : String(last)}`);
}

/**
 * Greyhaven drawn on WebGPU (#1382): the native client's presentation on render-engine, compiled to WASM
 * (`mmorpg-webgpu`), on its own canvas behind the page's. The page keeps the zone source, input, camera, interface and
 * sound; this draws the projections the source decoded from the camera the page computed, and answers what is under a
 * point. It decides nothing about the game.
 *
 * The module is fetched only here, so a page on WebGL 2 never downloads it. Its bundle files (the same ones the three.js
 * client reads from the site) are fetched in the background from the start and handed over; a world can be entered once
 * `bundles` resolved.
 */
export class GpuWorld {
  readonly #module: GpuModule;
  readonly #base: string;
  #renderer: Renderer;
  #canvas: HTMLCanvasElement;
  #progress: BundleProgress;
  #onProgress: (() => void) | null = null;
  /** The last projection pushed, by identity: a paused source hands the same one over every frame. */
  #pushed: ProjectionView | null = null;
  /** A warm-up was asked of this renderer. */
  #warmed = false;
  /** The interaction the renderer was last told. */
  #lootWindow = false;
  #npc: number | null = null;
  /** Resolves once every bundle file is handed over; rejects with the first that could not be fetched. */
  readonly bundles: Promise<void>;

  /** Over a started renderer of `module`; `start` is the page's way in, and tests hand in stand-ins. */
  constructor(module: GpuModule, renderer: Renderer, canvas: HTMLCanvasElement, base: string) {
    this.#module = module;
    this.#renderer = renderer;
    this.#canvas = canvas;
    this.#base = base;
    const paths = module.bundlePaths();
    this.#progress = { loaded: 0, total: paths.length, bytes: 0, failed: null };
    this.bundles = this.#fetchBundles(paths);
    // Awaited where a world is entered; a failure before that must not be an unhandled rejection.
    this.bundles.catch(() => undefined);
  }

  /** A canvas for the WebGPU world, behind `before` (the page's own canvas, which keeps the pointer). */
  static #canvasBehind(before: HTMLCanvasElement): HTMLCanvasElement {
    const canvas = document.createElement("canvas");
    canvas.className = "world-gpu";
    canvas.setAttribute("aria-hidden", "true");
    before.before(canvas);
    return canvas;
  }

  /**
   * Fetches and instantiates `mmorpg-webgpu` and creates its device on a new canvas behind `before`. Rejects, leaving
   * no canvas, when the browser cannot give an adapter, a device or a canvas surface: backend selection then falls
   * through to WebGL 2.
   */
  static async start(before: HTMLCanvasElement, base: string): Promise<GpuWorld> {
    const module = await import("../generated/mmorpg-webgpu/mmorpg_webgpu.js");
    await module.default();
    const canvas = GpuWorld.#canvasBehind(before);
    try {
      return new GpuWorld(module, await module.WorldRenderer.start(canvas), canvas, base);
    } catch (error) {
      canvas.remove();
      throw error;
    }
  }

  async #fetchBundles(paths: readonly string[]): Promise<void> {
    let next = 0;
    const worker = async (): Promise<void> => {
      while (next < paths.length && !this.#progress.failed) {
        const path = paths[next]!;
        next += 1;
        try {
          const bytes = await fetchFile(`${this.#base}${path}`);
          this.#module.provideBundleFile(path, bytes);
          this.#progress.loaded += 1;
          this.#progress.bytes += bytes.byteLength;
        } catch (error) {
          this.#progress.failed ??= error instanceof Error ? error.message : String(error);
        }
        this.#onProgress?.();
      }
    };
    await Promise.all(Array.from({ length: FETCHES }, worker));
    if (this.#progress.failed) { throw new Error(`A world art file could not be fetched (${this.#progress.failed}).`); }
  }

  get bundleProgress(): Readonly<BundleProgress> {
    return this.#progress;
  }

  set onBundleProgress(callback: (() => void) | null) {
    this.#onProgress = callback;
  }

  /** The WebGPU canvas, shown while a world is drawn on it. */
  get canvas(): HTMLCanvasElement {
    return this.#canvas;
  }

  /** Whether this build draws the world of content `revision` (Greyhaven); the three.js client draws any other. */
  carries(revision: bigint): boolean {
    return this.#module.carriesContent(revision);
  }

  /**
   * Presents `projection` once. The first of a zone builds its scene, which blocks for seconds: returns whether it did.
   * Throws for a projection no session ingested or of content this build does not carry.
   */
  push(projection: ProjectionView): boolean {
    if (projection === this.#pushed) { return false; }
    const ingested = ingestedProjection(projection);
    if (!ingested) { throw new Error("The projection was not ingested by a session."); }
    const bytes = ingested.store.encoded(ingested.id);
    // A hosted zone keeps sending while the page is busy (the scene build); the session retains only its newest
    // projections, and one it dropped since is simply not presented, like a projection that never arrived.
    if (!bytes) {
      this.#pushed = projection;
      return false;
    }
    work.encodes += 1;
    work.moduleCalls += 1;
    const built = this.#renderer.push(bytes);
    this.#pushed = projection;
    return built;
  }

  /**
   * Prepares zone `zone` for a character of `classId` and `sex` (their wire codes) while the character screen still
   * shows (#1455): once the bundle files are handed over, the module builds the zone's scene and decodes and uploads
   * what a new character of that class sees at its spawn, one piece per idle moment and then a slice per animation
   * frame, so Enter World waits for little of it. Entering first simply ends it. Once per renderer.
   */
  warm(zone: number, classId: number, sex: number): void {
    if (this.#warmed) { return; }
    this.#warmed = true;
    const renderer = this.#renderer;
    void this.bundles.then(() => {
      renderer.warm(zone, classId, sex);
      const piece = (): void => {
        try {
          if (renderer === this.#renderer && renderer.warmStep()) { whenIdle(piece); }
        } catch (error) {
          console.warn("The WebGPU world could not prepare the zone ahead of entry; entering prepares it.", error);
        }
      };
      whenIdle(piece);
    }, () => undefined);
  }

  /** The source restored its connection: the next projections do not blend with the old ones. */
  reset(): void {
    this.#renderer.reset();
  }

  /** Leaves the world; the canvas clears. */
  leave(): void {
    this.#forget();
    this.#renderer.leave();
  }

  /** The next zone's presentation starts without a projection or an interaction. */
  #forget(): void {
    this.#pushed = null;
    this.#lootWindow = false;
    this.#npc = null;
  }

  /** Sets the camera the next animation frame draws from (metres, degrees) and returns what the last one did. */
  frame(eye: readonly [number, number, number], target: readonly [number, number, number], fieldOfViewDegrees: number): GpuWorldState {
    work.moduleCalls += 1;
    return STATES[this.#renderer.frame(eye[0], eye[1], eye[2], target[0], target[1], target[2], fieldOfViewDegrees)] ?? "failed";
  }

  setReducedMotion(reduced: boolean): void {
    this.#renderer.setReducedMotion(reduced);
  }

  /**
   * The graphics settings (#1383): the preset (shadows, scenery levels of detail, ambient particles), the world detail
   * (ambient creatures) and the render scale, which the frame renderer applies inside the canvas (`auto`: dynamic).
   */
  setGraphicsQuality({ graphicsQuality, worldDetail, renderScale }: GraphicsPreferences): void {
    try {
      this.#renderer.setGraphicsQuality(graphicsQuality, worldDetail, renderScale === "auto" ? 0 : renderScale);
    } catch (error) {
      console.warn("The WebGPU world refused the graphics settings.", error);
    }
  }

  /** The viewer's headwear style as the page's look names it; `none` wears none. An unknown style changes nothing. */
  setHeadwear(style: string): void {
    try {
      this.#renderer.setHeadwear(style === "none" ? undefined : style);
    } catch (error) {
      console.warn(`The WebGPU world does not know the headwear ${style}.`, error);
    }
  }

  /** The open loot window and the NPC the viewer talks to, which their units turn to. */
  setInteraction(lootWindow: boolean, npc: number | null): void {
    // Asked every frame, told only on a change: an unchanged interaction is no call into the module.
    if (lootWindow === this.#lootWindow && npc === this.#npc) { return; }
    this.#lootWindow = lootWindow;
    this.#npc = npc;
    work.moduleCalls += 1;
    this.#renderer.setInteraction(lootWindow, npc ?? undefined);
  }

  /** The unit or door leaf under a page point in the last drawn frame, or null over neither. */
  pick(clientX: number, clientY: number): EntityRef | { kind: "door"; id: number } | null {
    const rect = this.#canvas.getBoundingClientRect();
    if (rect.width <= 0 || rect.height <= 0) { return null; }
    const ratio = this.#canvas.width / rect.width;
    const key = this.#renderer.pick((clientX - rect.left) * ratio, (clientY - rect.top) * (this.#canvas.height / rect.height), ratio);
    const [kind, id] = key?.split(":") ?? [];
    return kind && id ? { kind: kind as EntityKind | "door", id: Number(id) } : null;
  }

  report(): GpuWorldReport {
    return JSON.parse(this.#renderer.report()) as GpuWorldReport;
  }

  /** Loses the device as a GPU reset would; the renderer recovers onto a new one. For acceptance scripts. */
  loseDevice(): void {
    this.#renderer.loseDevice();
  }

  /**
   * Starts a new renderer on a new canvas after the last one failed for good; the bundle files stay handed over.
   * Rejects, keeping the failed one, when the browser still gives no device.
   */
  async restart(): Promise<void> {
    const canvas = GpuWorld.#canvasBehind(this.#canvas);
    canvas.hidden = this.#canvas.hidden;
    let renderer: Renderer;
    try {
      renderer = await this.#module.WorldRenderer.start(canvas);
    } catch (error) {
      canvas.remove();
      throw error;
    }
    this.#renderer.stop();
    this.#renderer.free();
    this.#canvas.remove();
    this.#renderer = renderer;
    this.#canvas = canvas;
    this.#forget();
  }

  /** Stops drawing and releases the device and the canvas. */
  stop(): void {
    this.#renderer.stop();
    this.#renderer.free();
    this.#canvas.remove();
  }
}
