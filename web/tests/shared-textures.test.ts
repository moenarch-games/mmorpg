import { afterEach, expect, test } from "bun:test";
import * as THREE from "three";
import { canonicalUrl, textureNamed } from "../src/world/shared-textures";

const KIT = "https://game.test/mmorpg/scenery/masonry.kit";
const wall = `${KIT}/scenes/wall/../../resources/stone.ktx2`;
const tower = `${KIT}/scenes/tower/../../resources/stone.ktx2`;

const realFetch = globalThis.fetch;
afterEach(() => { globalThis.fetch = realFetch; });

test("a kit's pieces name one image by one URL", () => {
  expect(canonicalUrl(wall)).toBe(`${KIT}/resources/stone.ktx2`);
  expect(canonicalUrl(tower)).toBe(canonicalUrl(wall));
  for (const kept of [`${KIT}/resources/stone.ktx2`, "manifest.json", "blob:https://game.test/1f", "data:application/octet-stream;base64,AA=="]) {
    expect(canonicalUrl(kept)).toBe(kept);
  }
});

test("three.js fetches a file once for every piece asking at the same time", async () => {
  const asked: string[] = [];
  globalThis.fetch = (async (request: Request) => {
    asked.push(request.url);
    // No body stream: three.js reports a stream's progress with the browser's ProgressEvent.
    return { ok: true, status: 200, arrayBuffer: async () => new Uint8Array([1, 2, 3]).buffer };
  }) as unknown as typeof fetch;
  const load = (url: string) => new THREE.FileLoader().setResponseType("arraybuffer").loadAsync(url);
  const [first, second] = await Promise.all([load(wall), load(tower)]);
  expect(asked).toEqual([`${KIT}/resources/stone.ktx2`]);
  // The same buffer: three.js's KTX2 loader then transcodes it once.
  expect(second).toBe(first);
});

test("each naming keeps its own sampler and colour space on the shared pixels", () => {
  const level = { data: new Uint8Array(16), width: 4, height: 4 };
  const image = new THREE.CompressedTexture([level], 4, 4, THREE.RGBA_BPTC_Format);
  image.colorSpace = THREE.SRGBColorSpace;
  image.needsUpdate = true;
  const uploads = image.source.version;

  const walls = textureNamed(image, wall);
  expect(walls).toBe(image);
  // What a glTF does with its texture must not reach the other piece's.
  walls.wrapS = THREE.RepeatWrapping;
  walls.colorSpace = THREE.NoColorSpace;
  const towers = textureNamed(image, tower);
  expect(towers).not.toBe(image);
  expect(towers).toBeInstanceOf(THREE.CompressedTexture);
  expect([towers.wrapS, towers.colorSpace]).toEqual([THREE.ClampToEdgeWrapping, THREE.SRGBColorSpace]);
  // The same pixels in memory and on the GPU, which a later naming does not upload again.
  expect(towers.source).toBe(image.source);
  expect(towers.mipmaps[0]).toBe(level);
  expect(towers.version).toBeGreaterThan(0);
  expect(image.source.version).toBe(uploads);
  // Asked again under the same name, a glTF gets the texture it had.
  expect(textureNamed(image, tower)).toBe(towers);
  expect(textureNamed(image, wall)).toBe(image);
});
