import { ingestedProjection, ProjectionDecoder } from "../../../src/replication";
import { wasm } from "../../../src/wasm";
import { GpuWorld, gpuWorldWork, type GpuModule, type Renderer } from "../../../src/world/gpu-world";
import { SharedUnits } from "../../../src/world/unit-presenter";
import { interpolated } from "../../../src/world/world-source";
import { playerEntity, testSnapshot } from "../snapshots";

// The `gpu-world-frame` measurement (#1382): `web/tests/gpu-world.test.ts` asserts its bounds and
// `web/scripts/work-evidence.ts` emits it as work evidence. A world frame on WebGPU crosses into the `mmorpg-webgpu`
// module once, for its camera; a projection crosses once more, encoded once, however many frames show it. The page's
// shared unit presenter lays out only where the units stand (#1450): the module draws them.

/** Projections each measurement shows. */
export const PROJECTIONS = 8;

/** A renderer that draws nothing: the page's side of the boundary is what is counted. */
function renderer(recordOwnBody: (length: number) => void): Renderer {
  return {
    preview: () => undefined, previewState: () => 2,
    push: () => false, reset: () => undefined, leave: () => undefined,
    frame: (...args: Parameters<Renderer["frame"]>) => { recordOwnBody(args[7].length); return 2; },
    setReducedMotion: () => undefined, setHeadwear: () => undefined,
    setGraphicsQuality: () => undefined,
    setInteraction: () => undefined, setInteractionCue: () => undefined, pick: () => undefined, report: () => "{}", loseDevice: () => undefined, stop: () => undefined, free: () => undefined,
  } as unknown as Renderer;
}

const MODULE: GpuModule = {
  essentialBundlePaths: () => [],
  provideBundleFile: () => undefined,
  sceneryTexturePaths: () => [],
  provideBundleTexture: () => undefined,
  provideUnitTexture: () => undefined,
  bundleFilesWanted: () => false,
  wantedBundleFiles: () => [],
  bundleFileUnavailable: () => undefined,
  readBundleFiles: () => [],
  carriesContent: () => true,
  seedNature: () => undefined,
  seedContentBase: () => undefined,
  loadFightRules: () => undefined,
  loadCollision: () => undefined,
  loadContent: () => undefined,
  WorldRenderer: { start: () => Promise.reject(new Error("not started in tests")) },
};

/**
 * `PROJECTIONS` projections through a session, each shown for `frames` world frames as the world view shows them (the
 * projection, the unchanged interaction and Interact cue (#1649), then the page's presenter where the units stand, then the camera): the most
 * calls into the module any one frame made, the most projections any one projection's frames encoded, the most draws,
 * imported models, platforms and effects the page's presenter laid out in one frame, and the fewest units it placed.
 */
export function gpuWorldFrames(frames: number): {
  previewUpdates: number; largestFrameModuleCalls: number; largestProjectionEncodes: number; largestFrameUnitDraws: number; fewestFrameUnits: number;
  largestFrameOwnBodyScalars: number;
} {
  let largestFrameOwnBodyScalars = 0;
  const world = new GpuWorld(MODULE, renderer((length) => {
    largestFrameOwnBodyScalars = Math.max(largestFrameOwnBodyScalars, length);
  }), {} as HTMLCanvasElement, "/");
  const ownBody = new Float64Array([0, 90, 0, 0, 0, 0, 0]);
  const before = gpuWorldWork().previewUpdates;
  for (let frame = 0; frame < frames; frame++) {
    world.preview("unchanged picker", () => [0, 1, [], undefined, 0, 48, 0, 1, -3, 0, 1, 0]);
  }
  const previewUpdates = gpuWorldWork().previewUpdates - before;
  const units = new SharedUnits(new wasm.UnitPresenter(1));
  const decoder = new ProjectionDecoder();
  let largestFrameModuleCalls = 0;
  let largestProjectionEncodes = 0;
  let largestFrameUnitDraws = 0;
  let fewestFrameUnits = Number.POSITIVE_INFINITY;
  for (let tick = 1; tick <= PROJECTIONS; tick += 1) {
    const projection = decoder.decode(wasm.encodeSnapshot(testSnapshot({
      zoneId: 1, contentRevision: 7n, viewerId: 1, tick: BigInt(tick), acknowledgedSequence: 0,
      entities: [playerEntity(1, [tick * 10, 90, 0]), playerEntity(2, [tick * 10 + 300, 90, 200])],
    })));
    units.push(ingestedProjection(projection)!, tick / 60);
    const encodesBefore = gpuWorldWork().encodes;
    for (let frame = 0; frame < frames; frame += 1) {
      const callsBefore = gpuWorldWork().moduleCalls;
      world.push(projection);
      world.setInteraction(false, null);
      world.setInteractionCue([]);
      ownBody[0] = tick * 10 + frame;
      const presented = units.frame(interpolated(frame / frames, ownBody), projection, {
        seconds: (tick + frame / frames) / 60, dt: 1 / (60 * frames), reducedMotion: false, look: LOOK, standOnly: true,
      });
      units.takeAudio();
      largestFrameUnitDraws = Math.max(largestFrameUnitDraws, presented.nodes.length + presented.imported.length + presented.platforms.length + presented.effects.length);
      fewestFrameUnits = Math.min(fewestFrameUnits, presented.units.length);
      world.frame([0, 2, -6], [0, 1, 0], 50, ownBody);
      largestFrameModuleCalls = Math.max(largestFrameModuleCalls, gpuWorldWork().moduleCalls - callsBefore);
    }
    largestProjectionEncodes = Math.max(largestProjectionEncodes, gpuWorldWork().encodes - encodesBefore);
  }
  units.dispose();
  return { previewUpdates, largestFrameModuleCalls, largestProjectionEncodes, largestFrameUnitDraws, fewestFrameUnits, largestFrameOwnBodyScalars };
}

/** The viewer's look: the presenter would dress it, were it drawing. */
const LOOK = { classId: "warden", sex: "female", headwear: null } as const;
