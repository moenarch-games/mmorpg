import { describe, expect, test } from "bun:test";
import { gpuWorldFrames } from "./support/work/gpu-world-frame";

describe("the WebGPU world's page boundary (#1382)", () => {
  test("a frame crosses into the module for its camera, and once more when it brings a projection", () => {
    for (const frames of [1, 4, 16]) {
      const { largestFrameModuleCalls, largestProjectionEncodes } = gpuWorldFrames(frames);
      // The projection and the camera; an unchanged interaction and a projection already handed over cross nothing.
      expect(largestFrameModuleCalls).toBe(2);
      expect(largestProjectionEncodes).toBe(1);
    }
  });
});
