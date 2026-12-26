import { afterEach, describe, expect, test } from "bun:test";
import type { GLTF } from "three/examples/jsm/loaders/GLTFLoader.js";
import { fetchJson, retriedLoader, retrying, type GltfSource } from "../src/world/units/retried-loads";

const realFetch = globalThis.fetch;
afterEach(() => { globalThis.fetch = realFetch; });

const answer = (status: number, body = "{}") => (async () => new Response(body, { status })) as unknown as typeof fetch;

/** A wait that only notes how long it would have been. */
function waits(): { asked: number[]; wait: (ms: number) => Promise<void> } {
  const asked: number[] = [];
  return { asked, wait: async (ms) => { asked.push(ms); } };
}

/** A glTF whose textures loaded or, where null, did not. */
function gltf(...textures: ({} | null)[]): GLTF {
  return { parser: { json: { textures: textures.map(() => ({})) }, getDependency: async (_: string, index: number) => textures[index] } } as unknown as GLTF;
}

describe("downloads that are tried again", () => {
  test("a dropped connection is tried again, waiting longer each time", async () => {
    const { asked, wait } = waits();
    let tries = 0;
    const value = await retrying(async () => {
      tries += 1;
      if (tries < 4) { throw new TypeError("Failed to fetch"); }
      return "garment";
    }, wait);
    expect(value).toBe("garment");
    expect(asked).toEqual([500, 1_000, 2_000]);
  });

  test("an outage ends in the last error", async () => {
    const { asked, wait } = waits();
    await expect(retrying(async () => { throw new TypeError(`try ${asked.length}`); }, wait)).rejects.toThrow("try 5");
    expect(asked).toHaveLength(5);
  });

  test("a missing file is asked for once, a failing server again", async () => {
    const { asked, wait } = waits();
    globalThis.fetch = answer(404);
    await expect(retrying(() => fetchJson("https://game.test/manifest.json"), wait)).rejects.toThrow("404");
    expect(asked).toEqual([]);
    globalThis.fetch = answer(503);
    await expect(retrying(() => fetchJson("https://game.test/manifest.json"), wait)).rejects.toThrow("503");
    expect(asked).toHaveLength(5);
  });

  test("a glTF that lost a texture is loaded again, and drawn without it only at the end", async () => {
    const whole = gltf({}, {});
    const partial = gltf({}, null);
    const answers = [partial, whole];
    const source: GltfSource = { loadAsync: async () => answers.shift()! };
    expect(await retriedLoader(source, waits().wait).loadAsync("body.gltf")).toBe(whole);
    const always: GltfSource = { loadAsync: async () => partial };
    expect(await retriedLoader(always, waits().wait).loadAsync("body.gltf")).toBe(partial);
  });
});
