/** What the page's WebGL context is made with; a canvas keeps what it was first asked for. */
export const CONTEXT_ATTRIBUTES = { alpha: true, antialias: false } as const;

/** The extensions three and the lighting use: asked for here, later requests are answered without the GPU process. */
const EXTENSIONS = [
  "EXT_clip_control", "EXT_color_buffer_float", "EXT_color_buffer_half_float", "EXT_depth_clamp", "EXT_texture_filter_anisotropic",
  "KHR_parallel_shader_compile", "OES_texture_float_linear", "WEBGL_clip_cull_distance", "WEBGL_multi_draw",
] as const;

const SYNC_GPU_COMMANDS_COMPLETE = 0x9117;
const SYNC_STATUS = 0x9114;
const SIGNALED = 0x9119;
/** Longer than any start seen; after it the page's next query waits for the rest. */
const START_LIMIT_MS = 10_000;

/**
 * Makes `canvas`'s WebGL context and asks for its extensions without blocking the page (#1919). Each of these calls
 * answers only once the GPU process reached it, and that process is busy on a first visit:
 * - The browser's first context waits until the process and the graphics driver run, 100 ms at best and seconds after a
 *   cold start. A worker makes that one, and keeps it until the page's stands, which would wait for its removal.
 * - The page's own context, and the browser's other work between two requests, take 100–200 ms. A fence, whose status
 *   is read without waiting, says when the process is through, and the next request follows only then.
 *
 * Without workers that draw, or without WebGL, it settles and leaves the wait or the failure to the renderer.
 */
export async function startGpu(canvas: HTMLCanvasElement): Promise<void> {
  const worker = await startGpuProcess();
  const gl = canvas.getContext("webgl2", CONTEXT_ATTRIBUTES) as WebGL2RenderingContext | null;
  if (gl) {
    const deadline = performance.now() + START_LIMIT_MS;
    await reached(gl, deadline);
    for (const name of EXTENSIONS) {
      gl.getExtension(name);
      await reached(gl, deadline);
    }
  }
  worker?.terminate();
}

/** Settles, in a later task, once the GPU process has done everything `gl` was given, or at `deadline`. */
async function reached(gl: WebGL2RenderingContext, deadline: number): Promise<void> {
  const fence = gl.fenceSync(SYNC_GPU_COMMANDS_COMPLETE, 0);
  if (!fence) { return; }
  gl.flush();
  do {
    await new Promise((resolve) => { setTimeout(resolve, 0); });
  } while (!gl.isContextLost() && gl.getSyncParameter(fence, SYNC_STATUS) !== SIGNALED && performance.now() < deadline);
  gl.deleteSync(fence);
}

/** The worker holding the browser's first context, once it has one or failed to; null where workers cannot draw. */
function startGpuProcess(): Promise<Worker | null> {
  if (typeof Worker === "undefined" || typeof OffscreenCanvas === "undefined") { return Promise.resolve(null); }
  return new Promise((resolve) => {
    const worker = new Worker(new URL("./gpu-start.worker.ts", import.meta.url), { type: "module" });
    worker.addEventListener("message", () => { resolve(worker); });
    worker.addEventListener("error", () => { resolve(worker); });
  });
}
