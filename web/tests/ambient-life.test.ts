import { describe, expect, test } from "bun:test";
import * as THREE from "three";
import { AmbientLife, type AmbientLifeSource } from "../src/world/ambient-life";

/** Two sites' emitters as `mmorpg-wasm`'s `AmbientLife.emitter` describes them: site 0 by day, site 1 at night. */
function emitter(index: number, hour: number): string {
  const day = hour >= 8 && hour < 18;
  return JSON.stringify({
    centre: [index * 10, 1, 0],
    sprite: { name: index === 0 ? "butterfly" : "soft", file: null },
    flipbook: index === 0 ? { grid: [8, 8], frames: 64 } : null,
    capacity: 16,
    spawner: { count: 8, spawnDuration: 1, period: 1, cycles: 0 },
    seed: 7 + index,
    init: [
      { kind: "position", value: { min: [-1, 0, -1], max: [1, 1, 1] } },
      { kind: "lifetime", value: { min: 2, max: 3 } },
    ],
    accel: [0, 0, 0],
    sizeOverLife: [[0, [0.1, 0.1]]],
    colorOverLife: { gradient: [[0, [1, 1, 1, 1]]], blend: "multiply" },
    orient: "cameraPlane",
    roundness: 0,
    depthFade: 0,
    lighting: null,
    fog: true,
    blend: "add",
    active: index === 0 ? day : !day,
    cosmetic: true,
  });
}

function source(): AmbientLifeSource & { nearCalls: number } {
  let last: number | null = null;
  return {
    nearCalls: 0,
    near(x) {
      if (last !== null && Math.abs(x - last) < 4) { return undefined; }
      last = x;
      this.nearCalls += 1;
      return Uint32Array.from(x < 50 ? [0, 1] : [1]);
    },
    active: (index, hour) => (index === 0) === (hour >= 8 && hour < 18),
    emitter,
  };
}

describe("ambient life on WebGL 2 (#1698)", () => {
  test("runs the nearest sites, follows the camera and stops when disabled", () => {
    const fake = source();
    const sprites: string[] = [];
    const life = new AmbientLife(() => fake, ({ name }) => { sprites.push(name); return new THREE.Texture(); });
    life.update([0, 2, 0], 12, 1 / 60, true, 1);
    expect(life.work).toMatchObject({ emitters: 2, added: 2, removed: 0, steps: 1 });
    expect(life.root.children.length).toBe(2);
    expect(sprites).toEqual(["butterfly", "soft"]);
    // A small step chooses nothing again.
    life.update([1, 2, 0], 12, 1 / 60, true, 1);
    expect(fake.nearCalls).toBe(1);
    expect(life.work.added + life.work.removed).toBe(0);
    // Farther on, only site 1 runs.
    life.update([60, 2, 0], 12, 1 / 60, true, 0.5);
    expect(life.work).toMatchObject({ emitters: 1, removed: 1 });
    life.update([60, 2, 0], 12, 1 / 60, false, 1);
    expect(life.root.children.length).toBe(0);
  });

  test("spawns only in its kind's hours, thinned by the cosmetic budget", () => {
    const life = new AmbientLife(() => source(), () => new THREE.Texture());
    for (let frame = 0; frame < 120; frame += 1) { life.update([0, 2, 0], 12, 1 / 60, true, 1); }
    const [butterflies, fireflies] = life.root.children as unknown as { aliveCount: number; desc: { active: boolean } }[];
    expect(butterflies!.aliveCount).toBeGreaterThan(0);
    expect(fireflies!.aliveCount).toBe(0);
    life.update([0, 2, 0], 22, 1 / 60, true, 1);
    expect(butterflies!.desc.active).toBe(false);
    expect(fireflies!.desc.active).toBe(true);
  });
});
