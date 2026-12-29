import init, * as bindings from "./generated/mmorpg-wasm/mmorpg_wasm.js";
import { CACHE_NAME } from "./asset-cache/policy";
import { countWasmBoundary, profiling } from "./world/frame-profile";

/** The generated `mmorpg-wasm` bindings: the local zone host and the wire boundary (#541). */
export * as wasm from "./generated/mmorpg-wasm/mmorpg_wasm.js";

let loading: Promise<WebAssembly.Module> | null = null;

/** Told how much of the module has arrived, from 0 to 1; null before anything has. */
export type DownloadProgress = (fraction: number | null) => void;
let onProgress: DownloadProgress = () => {};

/** Whether the asset cache (#410) already holds `url`; its file name changes with its content. */
async function stored(url: URL): Promise<boolean> {
  try {
    return await caches.match(url, { cacheName: CACHE_NAME, ignoreSearch: true }) !== undefined;
  } catch {
    return false;
  }
}

/**
 * The same response, telling `progress` as its bytes arrive. `total` is the module's size from the build: the server
 * sends it compressed, so its Content-Length is not the number of bytes the page reads.
 */
export function countedResponse(response: Response, total: number, progress: DownloadProgress): Response {
  if (!response.body || total <= 0) { return response; }
  let read = 0;
  const counter = new TransformStream<Uint8Array<ArrayBuffer>, Uint8Array<ArrayBuffer>>({
    transform(chunk, controller) {
      read += chunk.byteLength;
      progress(Math.min(.99, read / total));
      controller.enqueue(chunk);
    },
    flush: () => progress(1),
  });
  return new Response(response.body.pipeThrough(counter), { status: response.status, headers: response.headers });
}

/** Compiles the module's build, streaming where the server sends it as `application/wasm`. */
async function compile(): Promise<WebAssembly.Module> {
  const url = new URL("./generated/mmorpg-wasm/mmorpg_wasm_bg.wasm", import.meta.url);
  // A return visit reads the stored file: there is no download to count, and the browser may reuse its compiled code,
  // which it keeps only for the response as it came.
  const total = import.meta.env.WASM_BYTES ?? 0;
  const counted = total > 0 && !await stored(url);
  if (counted) { onProgress(null); }
  let response = await fetch(url);
  if (!response.ok) { throw new Error(`failed to fetch Wasm: ${response.status} ${response.statusText}`); }
  if (counted) { response = countedResponse(response, total, onProgress); }
  if (response.headers.get("Content-Type") === "application/wasm") {
    return WebAssembly.compileStreaming(response);
  }
  return WebAssembly.compile(await response.arrayBuffer());
}

/**
 * Fetches and instantiates `mmorpg-wasm` once per page. Everything that decodes a projection or
 * encodes a command, local or online, needs it first. Resolves to the compiled module, which a
 * worker instantiates without compiling again (#855). `progress` hears of its download from then on.
 */
export function loadWasm(progress?: DownloadProgress): Promise<WebAssembly.Module> {
  if (progress) { onProgress = progress; }
  loading ??= compile().then(async (module) => {
    onProgress(1);
    // Under `?profile` each frame counts its boundary crossings (#1256).
    const instantiate = () => init({ module_or_path: module });
    await (profiling() ? countWasmBoundary(instantiate) : instantiate());
    // `bun run dev` only (#1591): the content files edited since the dev server started, installed before anything
    // reads content, and every later edit checked and applied by a reload.
    if (import.meta.env.DEV) {
      const dev = await import("./dev-content");
      await dev.installEditedContent(bindings);
      dev.watchEditedContent(bindings);
    }
    return module;
  });
  return loading;
}
