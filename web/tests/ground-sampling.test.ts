import { describe, expect, test } from "bun:test";
import { LitMaterial } from "@moritzbrantner/three-lighting";
import { layerSampling } from "../src/world/ground";

// #1676: each ground layer samples as asset-tooling's greyhaven-terrain kit declares it (#951).
const kit = { stochastic: "hex", rotation: "free", weight: "height", latticeScaleRepeats: 1, macroMetres: 9, macroStrength: 0.18 } as const;

describe("ground layer sampling", () => {
  test("a stochastic layer is hex-tiled over its UVs with macro variation, height-weighted", () => {
    expect(layerSampling("forest", kit, false)).toEqual({
      mapping: "uv0",
      hex: { scale: 1, rotation: "free", weight: "heightAlpha", seed: 2 },
      macro: { scaleM: 9, strength: 0.18 },
    });
  });

  test("a masked overlay weighs its copies by luminance, so its height alpha stays its mask", () => {
    expect(layerSampling("rock", kit, true)?.hex?.weight).toBe("luminance");
    const material = new LitMaterial({ alphaMode: "mask", alphaCutoff: 0.5, sampling: layerSampling("rock", kit, true) });
    expect(material.sampling?.hex?.weight).toBe("luminance");
    material.dispose();
  });

  test("a layer that declares no sampling repeats as before", () => {
    expect(layerSampling("grass", undefined, false)).toBeNull();
    expect(layerSampling("grass", { stochastic: "none" }, false)).toBeNull();
  });
});
