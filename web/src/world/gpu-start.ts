import { nextTask } from "./paced-links";

/** What the page's WebGL context is made with; a canvas keeps what it was first asked for. */
export const CONTEXT_ATTRIBUTES = { alpha: true, antialias: false } as const;

const SYNC_GPU_COMMANDS_COMPLETE = 0x9117;
const SYNC_STATUS = 0x9114;
const SIGNALED = 0x9119;
/** Longer than any start seen; after it the page's first query waits for the rest. */
const START_LIMIT_MS = 10_000;

/**
 * Makes `canvas`'s WebGL context without blocking the page (#1919). A browser's first context waits synchronously until
 * the GPU process and the graphics driver run, 100 ms at best and 2–5 s after a cold start: a worker makes that one. The
 * page's own context is then made by the GPU process while the page goes on; the first query would wait for it (over
 * 100 ms), so this settles once a fence, whose status is read without waiting, says it stands. Without workers that
 * draw, or without WebGL, it settles and leaves the wait or the failure to the renderer.
 */
export async function startGpu(canvas: HTMLCanvasElement): Promise<void> {
  await startGpuProcess();
  const gl = canvas.getContext("webgl2", CONTEXT_ATTRIBUTES) as WebGL2RenderingContext | null;
  const fence = gl?.fenceSync(SYNC_GPU_COMMANDS_COMPLETE, 0);
  if (!gl || !fence) { return; }
  gl.flush();
  const asked = performance.now();
  while (!gl.isContextLost() && gl.getSyncParameter(fence, SYNC_STATUS) !== SIGNALED && performance.now() - asked < START_LIMIT_MS) {
    await new Promise((resolve) => { setTimeout(resolve, 4); });
  }
  gl.deleteSync(fence);
  await nextTask();
}

function startGpuProcess(): Promise<void> {
  if (typeof Worker === "undefined" || typeof OffscreenCanvas === "undefined") { return Promise.resolve(); }
  return new Promise((resolve) => {
    const worker = new Worker(new URL("./gpu-start.worker.ts", import.meta.url), { type: "module" });
    const settle = () => {
      worker.terminate();
      resolve();
    };
    worker.addEventListener("message", settle);
    worker.addEventListener("error", settle);
  });
}
