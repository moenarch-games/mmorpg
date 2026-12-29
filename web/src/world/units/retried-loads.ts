import type { GLTF, GLTFLoader } from "three/examples/jsm/loaders/GLTFLoader.js";

/**
 * Downloads that are tried again: the figures and what residents and players wear. A dropped connection must not take a
 * garment away for the rest of the visit, nor keep the player out of the world.
 */

/** The waits between tries: an outage of about a quarter of a minute is bridged. */
const WAITS_MS: readonly number[] = [500, 1_000, 2_000, 4_000, 8_000];

const pause = (ms: number): Promise<void> => new Promise((done) => { setTimeout(done, ms); });

/** What loads a glTF by URL: three.js's loader, or one that tries again ({@link retriedLoader}). */
export type GltfSource = Pick<GLTFLoader, "loadAsync">;

/** Whether the server refused the file (a missing kit): asking again would not help. */
function refused(error: unknown): boolean {
  const status = (error as { response?: { status?: unknown } } | null)?.response?.status;
  return typeof status === "number" && status >= 400 && status < 500 && status !== 408 && status !== 429;
}

/** `load`, tried again after each wait until it succeeds or the server refuses the file; rejects with the last error. */
export async function retrying<T>(load: () => Promise<T>, wait: (ms: number) => Promise<void> = pause): Promise<T> {
  for (const ms of WAITS_MS) {
    try {
      return await load();
    } catch (error) {
      if (refused(error)) { throw error; }
      await wait(ms);
    }
  }
  return load();
}

/** The JSON file at `url`; rejects with the `response` when the server has none, as three.js's own loaders do. */
export async function fetchJson(url: URL | string): Promise<unknown> {
  const response = await fetch(url);
  if (!response.ok) { throw Object.assign(new Error(`${String(url)} ${response.status}`), { response }); }
  return response.json();
}

/**
 * `loader` with its downloads tried again. three.js draws a glTF without a texture that failed to load, so a glTF that
 * lacks one is tried again too, and drawn without it only when the last try lacked it as well.
 */
export function retriedLoader(loader: GltfSource, wait: (ms: number) => Promise<void> = pause): GltfSource {
  return {
    async loadAsync(url) {
      let partial: GLTF | null = null;
      try {
        return await retrying(async () => {
          const gltf = await loader.loadAsync(url);
          const textures = (gltf.parser.json as { textures?: unknown[] }).textures ?? [];
          // The parser's own answers: the texture it gave the materials, or null for one that failed.
          const loaded = await Promise.all(textures.map((_, index) => gltf.parser.getDependency("texture", index) as Promise<unknown>));
          if (loaded.includes(null)) {
            partial = gltf;
            throw new Error(`${url} loaded without one of its textures.`);
          }
          return gltf;
        }, wait);
      } catch (error) {
        if (partial) { return partial; }
        throw error;
      }
    },
  };
}
