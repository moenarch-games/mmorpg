import { describe, expect, test } from "bun:test";
import * as THREE from "three";
import { farPlane } from "../src/world/lighting";
import { WeatherEffects,type WeatherFallSource, type WeatherView } from "../src/world/weather";

/** One layer of rain as `mmorpg-wasm`'s `WeatherFall` describes it. */
const RAIN = {
  sprite: { name: "drop", file: "effects/weather/drop.png" },
  flipbook: null,
  capacity: 256,
  spawner: { count: 100, spawnDuration: 1, period: 1, cycles: 0 },
  seed: 7,
  init: [
    { kind: "position", value: { min: [-1, 0, -1], max: [1, 8, 1] } },
    { kind: "lifetime", value: { min: 2, max: 2 } },
  ],
  accel: [0, 0, 0],
  sizeOverLife: [[0, [0.1, 0.1]]],
  colorOverLife: { gradient: [[0, [1, 1, 1, 1]]], blend: "multiply" },
  orient: "alongVelocity",
  roundness: 0,
  depthFade: 0,
  lighting: null,
  fog: true,
  blend: "alpha",
  active: true,
  cosmetic: true,
};
const MODEL = new THREE.Matrix4().makeTranslation(5, 0, 0).elements;

/** Rains while there is weather, and removes its layer when it is over. */
function fall(): WeatherFallSource {
  let raining = false;
  return {
    frame(weather) {
      const now = weather.length > 0;
      const orders = now
        ? [...(raining ? [] : [{ kind: "set", layer: 3, emitter: RAIN }]), { kind: "place", layer: 3, model: MODEL }]
        : raining ? [{ kind: "remove", layer: 3 }] : [];
      raining = now;
      return orders.length > 0 ? JSON.stringify(orders) : undefined;
    },
    clear() { raining = false; },
  };
}

const view = (weather: number[]): WeatherView => ({
  weather: Float32Array.from(weather), hour: 12, eye: [0, 2, 0], target: [0, 1, 5], interior: 0, seconds: 1,
});

describe("weather on WebGL 2 (#1306)", () => {
  test("fetches the kit with the first weather and drops what fell when it is over", async () => {
    let loads = 0;
    const effects = new WeatherEffects(async () => { loads += 1; return fall(); }, () => new THREE.Texture());
    effects.update(view([]), 1 / 60, 1);
    expect(loads).toBe(0);
    effects.update(view([1]), 1 / 60, 1);
    await Promise.resolve();
    for (let frame = 0; frame < 60; frame += 1) { effects.update(view([1]), 1 / 60, 1); }
    expect(loads).toBe(1);
    expect(effects.work.emitters).toBe(1);
    // The page draws a share of what the GPU simulates.
    expect(effects.work.alive).toBeGreaterThan(20);
    expect(effects.work.alive).toBeLessThan(80);
    effects.update(view([]), 1 / 60, 1);
    expect(effects.work.emitters).toBe(0);
    expect(effects.root.children).toEqual([effects.sky.mesh]);
  });

  test("the closed sky reaches almost as far as the camera sees", () => {
    const camera = new THREE.PerspectiveCamera(50, 1, 0.1, 1400);
    camera.far = 2000;
    expect(farPlane(camera)).toBeCloseTo(1400, 0);
    const { sky } = new WeatherEffects(async () => fall(), () => new THREE.Texture());
    const grey = [0.2, 0.2, 0.2];
    sky.set({ zenith: grey, horizon: grey, cover: 1 }, new THREE.Vector3(3, 2, 1), farPlane(camera));
    expect(sky.mesh.visible).toBe(true);
    expect(sky.mesh.scale.x).toBeCloseTo(1330, 0);
    expect(sky.mesh.position.toArray()).toEqual([3, 2, 1]);
    sky.set(null);
    expect(sky.mesh.visible).toBe(false);
  });

  test("reduced motion drops what falls at once", async () => {
    const effects = new WeatherEffects(async () => fall(), () => new THREE.Texture());
    effects.update(view([1]), 1 / 60, 1);
    await Promise.resolve();
    effects.update(view([1]), 1 / 60, 1);
    expect(effects.work.emitters).toBe(1);
    effects.update(null, 1 / 60, 1);
    expect(effects.root.children).toEqual([effects.sky.mesh]);
  });
});
