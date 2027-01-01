/**
 * The page fetches zone-wide essentials immediately. The renderer requests each static entry or detail level
 * from the current view, and each figure from the units in its projection (#1470, #1480). It takes up only
 * complete entries and can draw an object's own coarse geometry while its finer level arrives.
 *
 * Requests for the selected viewer share the fetch slots with essential files. Other units follow both groups. An
 * asked file that could not be fetched is handed back to the module after a growing delay, so it asks again while its
 * unit is still shown; requests not started when their zone is left are handed back at once.
 */

import type { TextureLevels } from "./unit-textures.js";

/** What the scheduler uses of the generated `mmorpg-webgpu` module; a test stands in for it. */
export type ArtModule = {
  essentialBundlePaths(): string[];
  provideBundleFile(path: string, bytes: Uint8Array): void;
  /** The scenery's images: each is handed over with the mip levels the worker made of it. */
  sceneryTexturePaths(): string[];
  provideBundleTexture(path: string, bytes: Uint8Array, mips: Uint8Array): void;
  /** The same for an image a figure or building samples. */
  provideUnitTexture(path: string, bytes: Uint8Array, mips: Uint8Array): void;
  bundleFilesWanted(): boolean;
  wantedBundleFiles(): string[];
  bundleFileUnavailable(path: string): void;
};

/**
 * How far the art is. `loaded` of `total` essential files are handed over, and `failed` names the first that could not
 * be fetched. Of the files the module asked for, `asked` were taken up, `arrived` handed over and `unavailable` given
 * back at least once. `cancelled` counts queued requests dropped on a source switch. `bytes` counts every file handed
 * over, `staticBytes` includes the shared essentials, and `viewerBytes` counts viewer-priority requests.
 */
export type ArtProgress = {
  loaded: number; total: number; bytes: number; failed: string | null;
  essentialBytes: number; staticBytes: number; viewerBytes: number; asked: number; arrived: number; unavailable: number; cancelled: number;
};

/** Files fetched at once; the browser queues the rest of a host's requests anyway. */
const FETCHES = 8;
/** Keep capacity for static art even when the viewer’s requests stall. */
const VIEWER_FETCHES_DURING_ENTRY = FETCHES / 2;
/** Tries per file: a dropped connection is retried, a missing file is not. */
const FETCH_TRIES = 3;
/** The first wait before an asked file that failed may be asked for again, doubling to the longest. */
const FIRST_RETRY_MS = 2_000;
const LONGEST_RETRY_MS = 60_000;

/** Fetches `url` whole; rejects naming it when it cannot be had. */
export async function fetchFile(url: string): Promise<Uint8Array> {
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

function unitArt(path: string): boolean {
  return /^(characters\/|kits\/greyhaven\.(ambient-animals|farm-animals|wildlife|monsters)\/)/.test(path);
}

export class GpuArt {
  readonly #module: ArtModule;
  readonly #base: string;
  readonly #fetch: (url: string) => Promise<Uint8Array>;
  readonly #later: (run: () => void, ms: number) => void;
  /** Essential files not requested yet, in the module's order. */
  readonly #essential: string[];
  /** Asked files not requested yet, in the order asked. */
  #asked: string[] = [];
  readonly #static: string[] = [];
  #unitInFlight = 0;
  readonly #viewer: string[] = [];
  #inFlight = 0;
  #viewerInFlight = 0;
  /** Decodes an image off the page's thread; the same bytes where it cannot. */
  convertTexture?: (bytes: Uint8Array, levels: TextureLevels) => Promise<Uint8Array>;
  /** Read at the first image asked for: the module lists them from its parsed kits. */
  #sceneryTextures: ReadonlySet<string> | null = null;
  /** How often each asked file failed: its next wait doubles. */
  readonly #failures = new Map<string, number>();
  #progress: ArtProgress;
  #onProgress: (() => void) | null = null;
  #stopped = false;
  #settle: { resolve: () => void; reject: (error: Error) => void } | null = null;
  /** Resolves once every essential file is handed over; rejects with the first that could not be fetched. */
  readonly essential: Promise<void>;

  /**
   * Starts fetching `module`'s essential files from under `base`. `fetchOne` and `later` (a timer) are the browser's;
   * a test hands in its own.
   */
  constructor(
    module: ArtModule, base: string,
    fetchOne: (url: string) => Promise<Uint8Array> = fetchFile,
    later: (run: () => void, ms: number) => void = (run, ms) => { setTimeout(run, ms); },
  ) {
    this.#module = module;
    this.#base = base;
    this.#fetch = fetchOne;
    this.#later = later;
    this.#essential = [...module.essentialBundlePaths()];
    this.#progress = { loaded: 0, total: this.#essential.length, bytes: 0, failed: null, essentialBytes: 0, staticBytes: 0, viewerBytes: 0, asked: 0, arrived: 0, unavailable: 0, cancelled: 0 };
    this.essential = new Promise<void>((resolve, reject) => { this.#settle = { resolve, reject }; });
    // Awaited where a world is entered; a failure before that must not be an unhandled rejection.
    this.essential.catch(() => undefined);
    if (this.#essential.length === 0) { this.#settle?.resolve(); }
    this.#pump();
  }

  get progress(): Readonly<ArtProgress> {
    return this.#progress;
  }

  set onProgress(callback: (() => void) | null) {
    this.#onProgress = callback;
  }

  /** Takes up the files the module asked for since the last call; cheap when it asked for none. */
  collect(viewer = false): void {
    if (this.#stopped || !this.#module.bundleFilesWanted()) { return; }
    const wanted = this.#module.wantedBundleFiles();
    this.#progress.asked += wanted.length;
    for (const path of wanted) {
      const queue = viewer ? this.#viewer : unitArt(path) ? this.#asked : this.#static;
      queue.push(path);
    }
    this.#pump();
  }

  /** The zone the asked files were for was left: those not requested yet are handed back, to be asked for again if shown again. */
  drop(): void {
    const pending = this.#module.bundleFilesWanted() ? this.#module.wantedBundleFiles() : [];
    const queued = [...this.#viewer.splice(0), ...this.#static.splice(0), ...this.#asked.splice(0)];
    this.#progress.cancelled += queued.length;
    for (const path of [...pending, ...queued]) {
      this.#module.bundleFileUnavailable(path);
    }
  }

  /** Requests nothing further; requests under way finish and are handed over. */
  stop(): void {
    this.#stopped = true;
    this.#viewer.length = 0;
    this.#asked = [];
    this.#static.length = 0;
    this.#essential.length = 0;
  }

  #pump(): void {
    while (!this.#stopped && this.#inFlight < FETCHES) {
      const viewer = this.#viewer.length > 0 && this.#viewerInFlight < VIEWER_FETCHES_DURING_ENTRY && this.#unitInFlight < FETCHES - 2;
      const essential = !viewer && this.#progress.failed === null && this.#essential.length > 0;
      let path: string | undefined;
      if (viewer) { path = this.#viewer.shift(); }
      else if (essential) { path = this.#essential.shift(); }
      else { path = this.#static.shift() ?? (this.#unitInFlight < FETCHES - 2 ? this.#asked.shift() : undefined); }
      if (path === undefined) { return; }
      this.#inFlight += 1;
      if (viewer) { this.#viewerInFlight += 1; }
      const unit = viewer || unitArt(path);
      if (unit) { this.#unitInFlight += 1; }
      void this.#request(path, essential, viewer, unit);
    }
  }

  async #request(path: string, essential: boolean, viewer: boolean, unit: boolean): Promise<void> {
    try {
      const bytes = await this.#fetch(`${this.#base}${path}`);
      const terrain = path.startsWith("scenery/greyhaven.terrain/");
      const convert = !essential && path.endsWith(".ktx2") ? this.convertTexture : undefined;
      if (convert && (terrain || path.startsWith("characters/"))) {
        this.#module.provideBundleFile(path, await convert(bytes, terrain ? "file" : "base"));
      } else if (convert) {
        const scenery = (this.#sceneryTextures ??= new Set(this.#module.sceneryTexturePaths())).has(path);
        const mips = await convert(bytes, scenery ? "file" : "filtered");
        if (mips === bytes) { this.#module.provideBundleFile(path, bytes); }
        else if (scenery) { this.#module.provideBundleTexture(path, bytes, mips); }
        else { this.#module.provideUnitTexture(path, bytes, mips); }
      } else {
        this.#module.provideBundleFile(path, bytes);
      }
      this.#progress.bytes += bytes.byteLength;
      if (!unit) { this.#progress.staticBytes += bytes.byteLength; }
      if (essential) {
        this.#progress.loaded += 1;
        this.#progress.essentialBytes += bytes.byteLength;
        if (this.#progress.loaded === this.#progress.total) { this.#settle?.resolve(); }
      } else {
        this.#progress.arrived += 1;
        if (viewer) { this.#progress.viewerBytes += bytes.byteLength; }
        this.#failures.delete(path);
      }
    } catch (error) {
      const message = error instanceof Error ? error.message : String(error);
      if (essential) {
        this.#progress.failed ??= message;
        this.#settle?.reject(new Error(`A world art file could not be fetched (${this.#progress.failed}).`));
      } else {
        // The unit stays undrawn; the module asks again once the wait is over and the unit is still shown.
        const failures = (this.#failures.get(path) ?? 0) + 1;
        this.#failures.set(path, failures);
        this.#progress.unavailable += 1;
        console.warn(`A unit's art file could not be fetched (${message}); its unit is not drawn yet.`);
        this.#later(() => { this.#module.bundleFileUnavailable(path); }, Math.min(FIRST_RETRY_MS * 2 ** (failures - 1), LONGEST_RETRY_MS));
      }
    } finally {
      this.#inFlight -= 1;
      if (unit) { this.#unitInFlight -= 1; }
      if (viewer) { this.#viewerInFlight -= 1; }
    }
    this.#onProgress?.();
    this.#pump();
  }
}
