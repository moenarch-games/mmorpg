import { ProjectionDecoder } from "../../../src/replication";
import { wasm } from "../../../src/wasm";
import { GpuWorld, gpuWorldWork, type GpuModule, type Renderer } from "../../../src/world/gpu-world";
import { playerEntity, testSnapshot } from "../snapshots";

// The `gpu-world-frame` measurement (#1382): `web/tests/gpu-world.test.ts` asserts its bounds and
// `web/scripts/work-evidence.ts` emits it as work evidence. A world frame on WebGPU crosses into the `mmorpg-webgpu`
// module once, for its camera; a projection crosses once more, encoded once, however many frames show it.

/** Projections each measurement shows. */
export const PROJECTIONS = 8;

/** A renderer that draws nothing: the page's side of the boundary is what is counted. */
function renderer(): Renderer {
  return {
    push: () => false, reset: () => undefined, leave: () => undefined, frame: () => 2, setReducedMotion: () => undefined, setHeadwear: () => undefined,
    setGraphicsQuality: () => undefined,
    setInteraction: () => undefined, pick: () => undefined, report: () => "{}", loseDevice: () => undefined, stop: () => undefined, free: () => undefined,
  } as unknown as Renderer;
}

const MODULE: GpuModule = {
  bundlePaths: () => [],
  provideBundleFile: () => undefined,
  carriesContent: () => true,
  WorldRenderer: { start: () => Promise.reject(new Error("not started in tests")) },
};

/**
 * `PROJECTIONS` projections through a session, each shown for `frames` world frames as the world view shows them (the
 * projection, the unchanged interaction, then the camera): the most calls into the module any one frame made, and the
 * most projections any one projection's frames encoded.
 */
export function gpuWorldFrames(frames: number): { largestFrameModuleCalls: number; largestProjectionEncodes: number } {
  const world = new GpuWorld(MODULE, renderer(), {} as HTMLCanvasElement, "/");
  const decoder = new ProjectionDecoder();
  let largestFrameModuleCalls = 0;
  let largestProjectionEncodes = 0;
  for (let tick = 1; tick <= PROJECTIONS; tick += 1) {
    const projection = decoder.decode(wasm.encodeSnapshot(testSnapshot({
      zoneId: 1, contentRevision: 7n, viewerId: 1, tick: BigInt(tick), acknowledgedSequence: 0, entities: [playerEntity(1, [tick * 10, 90, 0])],
    })));
    const encodesBefore = gpuWorldWork().encodes;
    for (let frame = 0; frame < frames; frame += 1) {
      const callsBefore = gpuWorldWork().moduleCalls;
      world.push(projection);
      world.setInteraction(false, null);
      world.frame([0, 2, -6], [0, 1, 0], 50);
      largestFrameModuleCalls = Math.max(largestFrameModuleCalls, gpuWorldWork().moduleCalls - callsBefore);
    }
    largestProjectionEncodes = Math.max(largestProjectionEncodes, gpuWorldWork().encodes - encodesBefore);
  }
  return { largestFrameModuleCalls, largestProjectionEncodes };
}
