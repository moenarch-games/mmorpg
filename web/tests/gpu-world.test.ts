import { describe, expect, test } from "bun:test";
import { gpuWorldFrames } from "./support/work/gpu-world-frame";

describe("the WebGPU world's page boundary (#1382)", () => {
  test("a frame crosses into the module for its camera, and once more when it brings a projection", () => {
    for (const frames of [1, 4, 16]) {
      const { previewUpdates, largestFrameModuleCalls, largestProjectionEncodes, largestFrameUnitDraws, fewestFrameUnits, largestFrameOwnBodyScalars } = gpuWorldFrames(frames);
      // The projection and the camera; an unchanged interaction and a projection already handed over cross nothing.
      expect(previewUpdates).toBe(1);
      expect(largestFrameModuleCalls).toBe(2);
      expect(largestFrameOwnBodyScalars).toBe(7);
      expect(largestProjectionEncodes).toBe(1);
      // The page's presenter places both units for the camera and the interface, and lays out nothing to draw (#1450).
      expect(largestFrameUnitDraws).toBe(0);
      expect(fewestFrameUnits).toBe(2);
    }
  });
});
