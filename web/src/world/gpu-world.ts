import { loadGraph } from "../load-graph/load-graph";
import { presentedCombat } from "./own-body-prediction";
import { faceEditorOptions, randomAppearance, type PickerBindings } from "./character-picker";
import type { FaceFeature, PlayerAppearanceOptions } from "./units/quaternius-units";
import { isHatStyle } from "../character-customization";
import type { EntityKind, EntityRef } from "../entity-ref";
import { ingestedProjection, type ProjectionView } from "../replication";
import type { GraphicsPreferences } from "../settings/preferences";

import type { WorldRenderer } from "../generated/mmorpg-webgpu/mmorpg_webgpu.js";
import { sharedSceneSkeleton, sharedTerrainGrids } from "./derived-world";
import { UnitTextures } from "./unit-textures";
import { GpuArt, type ArtModule, type ArtProgress } from "./gpu-art";
import { nextTask } from "./paced-links";
import { sameCue } from "./interaction-cue";

/** What the world uses of the generated `mmorpg-webgpu` module and of its renderer; a test stands in for both. */
export type GpuModule = Pick<typeof import("../generated/mmorpg-webgpu/mmorpg_webgpu.js"), "carriesContent" | "readBundleFiles" | "seedNature" | "seedContentBase" | "loadFightRules" | "loadCollision" | "loadContent"> & ArtModule & {
  creatorCapabilities?(female: boolean): string;
  WorldRenderer: { start(canvas: HTMLCanvasElement): Promise<Renderer> };
};
export type Renderer = Pick<WorldRenderer,
  "push" | "predictCombat" | "reset" | "leave" | "frame" | "setReducedMotion" | "setHeadwear" | "setGraphicsQuality" | "setInteraction" | "setInteractionCue" | "setPlacing" | "setTrainingGeometry" | "setWaterEffects" | "pick" | "report" | "loseDevice" | "stop" | "free"
  | "warm" | "warmStep" | "preview" | "previewState" | "hidePreview"> & Partial<Pick<WorldRenderer, "seedGrids" | "seedScene" | "setReviewHour" | "setReviewWeather" | "setRenderEffects" | "setFoliageEffects">>;

/**
 * Deterministic work of the page's side of the WebGPU world (the `gpu-world-frame` budget): calls into the module and
 * projections encoded for it.
 */
const work = { moduleCalls: 0, encodes: 0, previewUpdates: 0 };

export function gpuWorldWork(): Readonly<typeof work> {
  return { ...work };
}

/** What the WebGPU world did on the last animation frame (`mmorpg-webgpu`'s `WorldState`). */
export type GpuWorldState = "empty" | "uploading" | "drawing" | "recovering" | "failed";

const STATES: readonly GpuWorldState[] = ["empty", "uploading", "drawing", "recovering", "failed"];
const NO_OWN_BODY = new Float64Array(0);

/** How often the module is asked which unit art it wants (#1470): a cheap call, off the frame's path. */
const ART_POLL_MS = 100;

/** The renderer's counters (`WorldRenderer.report`), for the debug report and acceptance scripts. */
export type GpuWorldReport = {
  state: number; generation: number; frames: number; draws: number; shadowDraws: number; triangles: number; shadowTriangles: number;
  combatMarkDraws: number;
  buildMs: number; renderMs: number; frameErrors: number; lastFrameError: string | null; gpuErrors: number; lastGpuError: string | null;
  lost: string | null; failed: string | null;
  /** Unit art still to come (#1470): the kinds the projection shows that are not decoded, and the units not drawn yet. */
  pendingArt: number;
  trainingGeometry: boolean;
  /** Kit pipelines still compiling in the background (#1758); the world shows once none is. */
  pipelinesCompiling: number;
  /** Main-thread milliseconds of entering the zone, by step, and of the warm-up before it (#1455). */
  entry: {
    presentationMs: number; uploadBuildMs: number; uploadMs: number; uploadFrames: number;
    /** `state`: 0 none, 1 running, 2 done, 3 ended by entering first. */
    warm: { state: number; ms: number; longestMs: number; viewerDecodeMs: number; pieces: number };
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

/**
 * Greyhaven drawn on WebGPU (#1382): the native client's presentation on render-engine, compiled to WASM
 * (`mmorpg-webgpu`), on its own canvas behind the page's. The page keeps the zone source, input, camera, interface and
 * sound; this draws the projections the source decoded from the camera the page computed, and answers what is under a
 * point. It decides nothing about the game.
 *
 * The module is fetched only here, so a page on WebGL 2 never downloads it. Its art files are the ones the three.js
 * client reads from the site (`GpuArt`, #1470): zone-wide essentials are fetched from the start, and a
 * world can be entered once `bundles` resolves. Static entries, levels and units are fetched on demand, each omitted
 * meanwhile.
 */
export class GpuWorld {
  readonly #module: GpuModule;
  #renderer: Renderer;
  #canvas: HTMLCanvasElement;
  readonly #art: GpuArt;
  #textures: UnitTextures | null = null;
  /** The timer that takes up the unit art the module asks for; started with the first warm-up or projection. */
  #artPoll: ReturnType<typeof setInterval> | null = null;
  /** The last projection pushed, by identity: a paused source hands the same one over every frame. */
  #pushed: ProjectionView | null = null;
  /** A warm-up was asked of this renderer; `failed` when it could not run, so entering does the work. */
  #warmed: { key: string; failed: boolean } | null = null;
  /** The interaction the renderer was last told. */
  #lootWindow = false;
  #npc: number | null = null;
  /** The cue words last told to the renderer (#1649). */
  #cue: readonly number[] = [];
  /** The renderer was told of a held placed spell. */
  #placing = false;
  /** Resolves once every essential art file is handed over; rejects with the first that could not be fetched. */
  readonly bundles: Promise<void>;

  /** Over a started renderer of `module`; `start` is the page's way in, and tests hand in stand-ins. */
  constructor(
    module: GpuModule, renderer: Renderer, canvas: HTMLCanvasElement, base: string,
    readonly pickerBindings: PickerBindings | null = null,
  ) {
    this.#module = module;
    this.#renderer = renderer;
    this.#canvas = canvas;
    this.#art = new GpuArt(module, base);
    this.bundles = this.#art.essential;
  }

  /** Starts taking up the unit art the module asks for: from the first warm-up or projection on, something may. */
  #watchArt(): void {
    if (this.#artPoll !== null) { return; }
    this.#artPoll = setInterval(() => {
      this.#art.collect();
      if (this.#previewKey !== null) {
        const state = STATES[this.#renderer.previewState()] ?? "failed";
        if (state !== this.#previewState) { this.#previewState = state; this.onPreviewState?.(state); }
      }
    }, ART_POLL_MS);
    // Never what keeps a script or a test alive.
    (this.#artPoll as { unref?: () => void }).unref?.();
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
      const world = new GpuWorld(module, await module.WorldRenderer.start(canvas), canvas, base, module);
      try {
        const textures = new UnitTextures(module.compiledModule());
        world.#textures = textures;
        world.#art.convertTexture = (bytes, levels) => textures.convert(bytes, levels);
      } catch {
        // Worker creation can be restricted by the browser. The ordinary importer handles KTX2.
      }
      return world;
    } catch (error) {
      canvas.remove();
      throw error;
    }
  }

  /** How far the presentation's art files are (`GpuArt`): the essential ones a world waits for, and those asked for since. */
  get bundleProgress(): Readonly<ArtProgress> {
    return this.#art.progress;
  }

  set onBundleProgress(callback: (() => void) | null) {
    this.#art.onProgress = callback;
  }

  /** The WebGPU canvas, shown while a world is drawn on it. */
  get canvas(): HTMLCanvasElement {
    return this.#canvas;
  }

  /** Whether this build draws the world of content `revision` (Greyhaven); the three.js client draws any other. */
  carries(revision: bigint): boolean {
    return this.#module.carriesContent(revision);
  }

  /** Gives the module the world's content, each part in a task of its own (#1919). */
  async seedWorldData(nature: Uint8Array, content: Int32Array | null): Promise<void> {
    const module = this.#module;
    module.seedNature(nature);
    await nextTask();
    if (content) {
      module.seedContentBase(content);
      await nextTask();
    }
    module.loadFightRules();
    await nextTask();
    module.loadCollision();
    await nextTask();
    module.loadContent();
  }

  /**
   * Presents `projection` once. The first in a zone starts sliced scene preparation; returns whether entry began.
   * Throws for a projection no session ingested or of content this build does not carry.
   */
  push(projection: ProjectionView): boolean {
    this.#previewKey = null;
    if (projection === this.#pushed) { return false; }
    this.#watchArt();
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
    const built = this.#renderer.push(bytes, presentedCombat(projection));
    this.#pushed = projection;
    return built;
  }

  predictCombat(values: Float64Array): void { this.#renderer.predictCombat(values); }

  #previewKey: string | null = null;
  #previewState: GpuWorldState = "empty";
  onPreviewState: ((state: GpuWorldState) => void) | null = null;

  readonly #creator = new Map<string, { options: PlayerAppearanceOptions; features: FaceFeature[]; controls: string[] }>();
  creator(sex: "male" | "female") {
    const cached = this.#creator.get(sex);
    if (cached) return cached;
    const raw = this.#module.creatorCapabilities?.(sex === "female");
    if (!raw) return undefined;
    const data: {
      descriptor: { face?: { features?: FaceFeature[] } };
      hair: { hair: { id: string }[]; facialHair: { id: string }[] };
      controls: string[]; headwear: string[];
    } = JSON.parse(raw);
    const options: PlayerAppearanceOptions = {
      headwear: data.headwear.filter(isHatStyle),
      hair: data.hair.hair.map(row => row.id), facialHair: data.hair.facialHair.map(row => row.id),
      knight: true, face: faceEditorOptions(data.descriptor),
      random: seed => randomAppearance(`humanoid.body.${sex}`, data.descriptor, seed),
    };
    const result = { options, features: data.descriptor.face?.features ?? [], controls: data.controls };
    this.#creator.set(sex, result);
    return result;
  }

  preview(key: string, inputs: () => Parameters<WorldRenderer["preview"]>): void {
    if (this.#previewKey === key) return;
    this.#previewKey = key;
    this.#previewState = "uploading";
    this.#watchArt();
    this.#renderer.preview(...inputs());
    work.previewUpdates += 1;
    this.#art.collect(true);
  }

  hidePreview(): void {
    if (this.#previewKey === null) return;
    this.#previewKey = null;
    this.#renderer.hidePreview();
    this.#canvas.hidden = true;
  }

  previewReady(): boolean {
    return this.#previewState === "drawing";
  }

  /**
   * Request the selection's own art once its entry projection arrives (made off the page, #1919). Prepare its scene once
   * the static files arrive.
   */
  warm(key: string, headwear: string, projection: () => Promise<Uint8Array>): void {
    if (this.#warmed?.key === key) { return; }
    const selection = { key, failed: false };
    this.#warmed = selection;
    this.#watchArt();
    const renderer = this.#renderer;
    try {
      this.#art.drop();
      this.setHeadwear(headwear);
      if (sharedTerrainGrids) { renderer.seedGrids?.(sharedTerrainGrids); }
      void sharedSceneSkeleton.then(bytes => {
        if (bytes && renderer === this.#renderer) { renderer.seedScene?.(bytes); }
      });
      loadGraph.report("derived:gpu-warm", "fetching");
    } catch (error) {
      selection.failed = true;
      console.warn("The selected character's entry could not be prepared.", error);
      return;
    }
    void projection().then((bytes) => {
      // Entering pushed its own projection first: its warm-up runs already, and this one would restart it.
      if (selection !== this.#warmed || renderer !== this.#renderer || this.#pushed !== null) { return; }
      try {
        renderer.warm(bytes);
        this.#art.collect(true);
      } catch (error) {
        selection.failed = true;
        console.warn("The selected character's entry could not be prepared.", error);
        return;
      }
      this.#warmScene(selection, renderer);
    }, (error: unknown) => {
      selection.failed = true;
      if (selection === this.#warmed) { console.warn("The selected character's entry could not be prepared.", error); }
    });
  }

  /** Prepares the warmed entry's scene in idle pieces once the static files arrive. */
  #warmScene(selection: { key: string }, renderer: Renderer): void {
    void this.bundles.then(() => {
      const piece = (): void => {
        try {
          if (selection !== this.#warmed || renderer !== this.#renderer) { return; }
          // The load graph (#1810): the zone composed ahead of entry once no step is left.
          if (renderer.warmStep()) { whenIdle(piece); } else { loadGraph.report("derived:gpu-warm", "warmed"); }
        } catch (error) {
          console.warn("The WebGPU world could not prepare the zone ahead of entry; entering prepares it.", error);
        }
      };
      whenIdle(piece);
    }, () => undefined);
  }

  /**
   * Whether nothing is left to prepare ahead of the warmed entry (#1964): its zone is built, decoded and uploaded and its
   * pipelines compiled, or the warm-up ended without that and entering does the rest. Reads the renderer's report, so ask
   * a few times a second at most.
   */
  warmSettled(): boolean {
    if (!this.#warmed) { return false; }
    if (this.#warmed.failed) { return true; }
    const { entry, pipelinesCompiling } = this.report();
    return entry.warm.state === 3 || (entry.warm.state === 2 && pipelinesCompiling === 0);
  }

  /** The selection switched to a source whose entry is unknown until it sends a projection. */
  cancelWarm(): void {
    if (this.#warmed && this.#pushed === null) { this.leave(); }
  }

  /** The source restored its connection: the next projections do not blend with the old ones. */
  reset(): void {
    this.#renderer.reset();
  }

  /** Leaves the world; the canvas clears. */
  leave(): void {
    this.#forget();
    this.#renderer.leave();
    // What its units still waited for is asked for again if another world shows them.
    this.#art.drop();
  }

  /** The next zone's presentation starts without a projection or an interaction. */
  #forget(): void {
    this.#previewKey = null;
    this.#warmed = null;
    this.#pushed = null;
    this.#lootWindow = false;
    this.#npc = null;
    this.#cue = [];
    this.#placing = false;
  }

  /** Sets the next frame's camera and own-body pose and returns what the last frame did. */
  frame(eye: readonly [number, number, number], target: readonly [number, number, number], fieldOfViewDegrees: number, ownBody: Float64Array | null = null): GpuWorldState {
    work.moduleCalls += 1;
    return STATES[this.#renderer.frame(eye[0], eye[1], eye[2], target[0], target[1], target[2], fieldOfViewDegrees, ownBody ?? NO_OWN_BODY)] ?? "failed";
  }

  setReducedMotion(reduced: boolean): void {
    this.#renderer.setReducedMotion(reduced);
  }

  setTrainingGeometry(shown: boolean): void {
    this.#renderer.setTrainingGeometry(shown);
  }

  setWaterEffects(shown: boolean): void {
    this.#renderer.setWaterEffects(shown);
  }

  /** Review only (#1698): the ambient occlusion, bloom, the fog's sun glow and the ambient life drawn or not. */
  setRenderEffects(shown: boolean): void {
    this.#renderer.setRenderEffects?.(shown);
  }

  /** Review only (#1705): foliage wind, backlit leaves, alpha-to-coverage, kept back faces and the colour grade drawn or not. */
  setFoliageEffects(shown: boolean): void {
    this.#renderer.setFoliageEffects?.(shown);
  }

  /** Review only (#1530): the hour the sky and lights are drawn at; null follows the zone. */
  setReviewHour(hour: number | null): void {
    this.#renderer.setReviewHour?.(hour ?? Number.NaN);
  }

  /** Review only (#1306): the weather drawn; null follows the zone. */
  setReviewWeather(name: string | null): void {
    this.#renderer.setReviewWeather?.(name ?? undefined);
  }

  /**
   * The graphics settings (#1383): the preset (shadows, scenery levels of detail, ambient particles), the world detail
   * (ambient creatures), the render scale, which the frame renderer applies inside the canvas (`auto`: dynamic), and
   * the anti-aliasing (#1791: temporal or 4× MSAA).
   */
  setGraphicsQuality({ graphicsQuality, worldDetail, renderScale, temporalAntiAliasing }: GraphicsPreferences): void {
    try {
      this.#renderer.setGraphicsQuality(graphicsQuality, worldDetail, renderScale === "auto" ? 0 : renderScale, temporalAntiAliasing);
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

  /** The object the Interact prompt names (#1649), from `interactPrompt`'s cue; an unchanged cue is no call into the module. */
  setInteractionCue(cue: readonly number[]): void {
    if (sameCue(cue, this.#cue)) { return; }
    this.#cue = cue;
    work.moduleCalls += 1;
    this.#renderer.setInteractionCue(Int32Array.from(cue));
  }

  /** Where the viewer's held placed spell points and its radius, `[x, y, z, radius]` in zone units; null once it is let go. */
  setPlacing(placing: Int32Array | null): void {
    if (placing === null && !this.#placing) { return; }
    this.#placing = placing !== null;
    work.moduleCalls += 1;
    this.#renderer.setPlacing(placing ?? new Int32Array(0));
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

  /** The art files the module read so far, as site paths: what its entries and frames needed. */
  filesRead(): string[] {
    return this.#module.readBundleFiles();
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
    if (this.#artPoll !== null) { clearInterval(this.#artPoll); }
    this.#artPoll = null;
    this.#art.stop();
    this.#textures?.stop();
    this.#renderer.stop();
    this.#renderer.free();
    this.#canvas.remove();
  }
}
