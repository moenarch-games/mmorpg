/**
 * Starts the browser's GPU process without blocking the page (#1919). The first WebGL context of a browser waits
 * synchronously until that process and the graphics driver run: 100 ms at best, 2–5 s after a cold start. A worker
 * makes that first context and waits; the page makes its own once this settles. Settles at once where workers cannot draw.
 */
export function startGpu(): Promise<void> {
  if (typeof Worker === "undefined" || typeof OffscreenCanvas === "undefined") { return Promise.resolve(); }
  return new Promise((resolve) => {
    const worker = new Worker(new URL("./gpu-start.worker.ts", import.meta.url), { type: "module" });
    const settle = () => {
      worker.terminate();
      resolve();
    };
    worker.addEventListener("message", settle);
    // A worker that cannot run leaves the wait to the page's own context, as without it.
    worker.addEventListener("error", settle);
  });
}
