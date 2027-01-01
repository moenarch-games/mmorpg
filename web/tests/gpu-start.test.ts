import { expect, test } from "bun:test";
import { startGpu } from "../src/world/gpu-start";

const SIGNALED = 0x9119;

/** A canvas whose GPU process reaches each fence after `polls` status reads; `log` names the calls that wait for it. */
function busyCanvas(polls: number) {
  const log: string[] = [];
  let pending = 0;
  const gl = {
    fenceSync: () => { pending = polls; return {}; },
    flush() {}, deleteSync() {}, isContextLost: () => false,
    getSyncParameter: () => { pending -= 1; return pending <= 0 ? SIGNALED : 0; },
    getExtension: (name: string) => { log.push(pending <= 0 ? name : `${name} waited`); return {}; },
  };
  return { log, canvas: { getContext: () => gl } as unknown as HTMLCanvasElement };
}

test("each extension is asked for only once the GPU process is through with the last request", async () => {
  const { canvas, log } = busyCanvas(3);
  await startGpu(canvas);
  expect(log).toContain("KHR_parallel_shader_compile");
  expect(log.filter((call) => call.endsWith("waited"))).toEqual([]);
});

test("a page without WebGL settles and leaves the failure to the renderer", async () => {
  await startGpu({ getContext: () => null } as unknown as HTMLCanvasElement);
});
