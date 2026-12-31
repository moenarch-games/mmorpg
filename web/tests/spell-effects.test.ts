import { describe, expect, test } from "bun:test";
import * as THREE from "three";
import { wasm } from "../src/wasm";
import { SpellEffects, SPELL_LIGHTS } from "../src/world/spell-effects";

/** One burst of `count` of emitter `kind` at `at`, one triangle there and one light, as `takeSpells` lays them out. */
function stream(kind: number, count: number, at: readonly [number, number, number]): Float32Array {
  const [x, y, z] = at;
  return Float32Array.from([
    1, 3, 3, 1,
    kind, count, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, x, y, z, 1,
    x, y, z, x + 1, y, z, x, y, z + 1,
    2, 1, 0, 1, 2, 1, 0, 1, 2, 1, 0, 0.5,
    0, 1, 2,
    x, y, z, 1, 0.5, 0.2, 900, 8,
  ]);
}

describe("spell effects on WebGL 2", () => {
  test("every shared emitter becomes one of three-lighting's, spawning only what a frame bursts", () => {
    const spells = new SpellEffects(() => wasm.spellEmitters(), () => new THREE.Texture());
    const nothing = new Float32Array(0);
    for (let frame = 0; frame < 5; frame += 1) { spells.update(nothing, 1 / 60); }
    expect(spells.work.alive).toBe(0);
    const kinds = (JSON.parse(wasm.spellEmitters()) as unknown[]).length;
    expect(spells.root.children.length).toBe(kinds + 1);
    for (let kind = 0; kind < kinds; kind += 1) {
      spells.update(stream(kind, 4, [10, 2, -3]), 1 / 60);
      expect(spells.work).toMatchObject({ bursts: 1, triangles: 1 });
      expect(spells.work.alive).toBeGreaterThan(0);
      spells.clear();
    }
  });

  test("a burst between two steps waits for the next, and its particles die out", () => {
    const spells = new SpellEffects(() => wasm.spellEmitters(), () => new THREE.Texture());
    spells.update(stream(0, 6, [0, 0, 0]), 0);
    expect(spells.work.alive).toBe(0);
    spells.update(new Float32Array(0), 1 / 60);
    expect(spells.work.alive).toBe(6);
    for (let frame = 0; frame < 180; frame += 1) { spells.update(new Float32Array(0), 1 / 60); }
    expect(spells.work.alive).toBe(0);
    expect(spells.root.children.every((child) => !child.visible)).toBe(true);
  });

  test("its lights join the scenery's, always as many", () => {
    const spells = new SpellEffects(() => wasm.spellEmitters(), () => new THREE.Texture());
    const scenery = Float32Array.from({ length: 16 }, (_, index) => index);
    spells.update(stream(0, 1, [5, 6, 7]), 1 / 60);
    const lit = spells.lights(scenery);
    expect(lit.length).toBe(16 + SPELL_LIGHTS * 8);
    expect([...lit.subarray(16, 19), lit[22]]).toEqual([5, 6, 7, 900]);
    spells.update(new Float32Array(0), 1 / 60);
    expect(spells.lights(scenery)[22]).toBe(0);
  });
});
