import { describe, expect, test } from "bun:test";
import { NoGraphicsBackendError } from "@moritzbrantner/three-lighting/backend";
import { DEFAULT_RENDERER, backendFailureText, backendOrder, rendererPreference, startBackend } from "../src/render-backend";

/** A browser with or without a WebGPU adapter and a WebGL 2 context with float render targets. */
function browser(webgpu: boolean, webgl2: boolean) {
  return {
    navigator: webgpu ? { gpu: { requestAdapter: async () => ({}) } } : { gpu: { requestAdapter: async () => null } },
    createCanvas: () => ({
      getContext: () => (webgl2 ? { getExtension: (name: string) => (name === "EXT_color_buffer_float" ? {} : null) } : null),
    }) as unknown as HTMLCanvasElement,
  };
}

const init = (log: string[], failing: readonly string[] = []) => ({
  webgpu: async () => {
    log.push("webgpu");
    if (failing.includes("webgpu")) { throw new Error("no canvas surface"); }
    return "gpu" as const;
  },
  webgl2: async () => {
    log.push("webgl2");
    return "gl" as const;
  },
});

describe("renderer preference (#1382)", () => {
  test("the address names the backend; anything else is the staged default", () => {
    expect(DEFAULT_RENDERER).toBe("webgl2");
    expect(rendererPreference("")).toBe("webgl2");
    expect(rendererPreference("?debug&renderer=webgpu")).toBe("webgpu");
    expect(rendererPreference("?renderer=AUTO")).toBe("auto");
    expect(rendererPreference("?renderer=webgl2")).toBe("webgl2");
    expect(rendererPreference("?renderer=vulkan")).toBe("webgl2");
    expect(rendererPreference("?renderer=vulkan", "auto")).toBe("auto");
  });

  test("auto tries WebGPU before WebGL 2; a forced backend tries only itself", () => {
    expect(backendOrder("auto")).toEqual(["webgpu", "webgl2"]);
    expect(backendOrder("webgpu")).toEqual(["webgpu"]);
    expect(backendOrder("webgl2")).toEqual(["webgl2"]);
  });
});

describe("backend start (#1382)", () => {
  test("forced WebGL 2 never starts WebGPU", async () => {
    const log: string[] = [];
    const started = await startBackend("webgl2", init(log), browser(true, true));
    expect(started.backend).toBe("webgl2");
    expect(log).toEqual(["webgl2"]);
  });

  test("forced WebGPU starts WebGPU where the browser has an adapter", async () => {
    const log: string[] = [];
    const started = await startBackend("webgpu", init(log), browser(true, true));
    expect(started).toEqual({ backend: "webgpu", value: "gpu", attempts: [] });
    expect(log).toEqual(["webgpu"]);
  });

  test("forced WebGPU without an adapter fails with the reason and no fallback", async () => {
    const log: string[] = [];
    const failure = await startBackend("webgpu", init(log), browser(false, true)).catch((error: unknown) => error);
    expect(failure).toBeInstanceOf(NoGraphicsBackendError);
    const { attempts } = failure as NoGraphicsBackendError;
    expect(attempts.map((attempt) => attempt.backend)).toEqual(["webgpu"]);
    expect(log).toEqual([]);
    expect(backendFailureText("webgpu", attempts)).toContain("WebGPU: no WebGPU adapter");
    expect(backendFailureText("webgpu", attempts)).toContain("Retry, or play with WebGL 2.");
  });

  test("auto starts WebGPU where it can", async () => {
    const log: string[] = [];
    const started = await startBackend("auto", init(log), browser(true, true));
    expect(started.backend).toBe("webgpu");
    expect(log).toEqual(["webgpu"]);
  });

  test("auto falls back to WebGL 2 without an adapter and keeps the reason", async () => {
    const log: string[] = [];
    const started = await startBackend("auto", init(log), browser(false, true));
    expect(started.backend).toBe("webgl2");
    expect(started.attempts).toEqual([{ backend: "webgpu", reason: "no WebGPU adapter (WebGPU disabled or the GPU is blocklisted)" }]);
    expect(log).toEqual(["webgl2"]);
  });

  test("auto falls back to WebGL 2 when WebGPU probes but cannot initialise", async () => {
    const log: string[] = [];
    const started = await startBackend("auto", init(log, ["webgpu"]), browser(true, true));
    expect(started.backend).toBe("webgl2");
    expect(started.attempts).toEqual([{ backend: "webgpu", reason: "initialisation failed: no canvas surface" }]);
    expect(log).toEqual(["webgpu", "webgl2"]);
  });

  test("auto with neither backend names both reasons", async () => {
    const failure = await startBackend("auto", init([]), browser(false, false)).catch((error: unknown) => error);
    expect(failure).toBeInstanceOf(NoGraphicsBackendError);
    const text = backendFailureText("auto", (failure as NoGraphicsBackendError).attempts);
    expect(text).toContain("WebGPU: no WebGPU adapter");
    expect(text).toContain("WebGL 2: no WebGL 2 context");
    expect(text).toContain("hardware acceleration");
  });
});
