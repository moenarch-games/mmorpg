// KTX2 textures in the 3D review (#1471): the served Basis transcoder runs without eval, a
// KTX2-textured GLB loads through the review's loader, and an undecodable texture leaves the
// mesh untextured instead of refusing the model.

import { afterAll, beforeAll, describe, expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { join } from "node:path";

import { Document, WebIO } from "@gltf-transform/core";
import { KHRTextureBasisu } from "@gltf-transform/extensions";
import * as THREE from "three";
import { GLTFLoader } from "three/examples/jsm/loaders/GLTFLoader.js";

import { transcoderFiles, withoutEval } from "../../scripts/basis-transcoder";
import { ReviewKtx2Loader, textureNote, transcoderPath } from "./textures";

// toktx 4.4 from a 16×16 PNG: red, green / blue, white quadrants (top-left first).
const FIXTURES = join(import.meta.dir, "../../../fixtures/textures");
const fixture = (name: string) => new Uint8Array(readFileSync(join(FIXTURES, name)));
const QUADRANTS = { "0,0": [255, 0, 0], "15,0": [0, 255, 0], "0,15": [0, 0, 255], "15,15": [255, 255, 255] } as const;
const RGBA32 = 13;

// three's FileLoader reports progress with the DOM's ProgressEvent, which Bun lacks.
(globalThis as { ProgressEvent?: unknown }).ProgressEvent ??= class extends Event {
  constructor(type: string, init: object = {}) { super(type); Object.assign(this, init); }
};

/** A WebGL renderer without compressed formats: the worker transcodes to RGBA32. */
const plainRenderer = { extensions: { has: () => false, get: () => null } } as unknown as THREE.WebGLRenderer;

function expectQuadrants(pixels: Uint8Array, width: number, tolerance: number) {
  for (const [at, rgb] of Object.entries(QUADRANTS)) {
    const [x, y] = at.split(",").map(Number);
    const i = (y * width + x) * 4;
    rgb.forEach((channel, c) => expect(Math.abs(pixels[i + c] - channel)).toBeLessThanOrEqual(tolerance));
  }
}

type Basis = { initializeBasis(): void; KTX2File: new (bytes: Uint8Array) => {
  startTranscoding(): boolean; getImageTranscodedSizeInBytes(...a: number[]): number;
  transcodeImage(dst: Uint8Array, ...a: number[]): number; close(): void; delete(): void;
} };

/**
 * Evaluates a transcoder wrapper where building a function from a string throws, as under the
 * studio's CSP, and outside Node (`process` hidden), as in the browser's worker.
 */
async function basisWithoutEval(source: string): Promise<Basis> {
  const refuse = () => { throw new EvalError("eval is not allowed by the Content-Security-Policy"); };
  const noEval = new Proxy(Function, { apply: refuse, construct: refuse });
  // The test itself may build a function from a string; the transcoder may not.
  const BASIS = new Function("Function", "process", `${source}\nreturn BASIS;`)(noEval, undefined) as (module: object) => void;
  const { "basis/basis_transcoder.wasm": wasmBinary } = transcoderFiles();
  const module: Record<string, unknown> = { wasmBinary };
  await new Promise<void>((resolve, reject) => {
    module.onRuntimeInitialized = resolve;
    module.onAbort = reject;
    try { Promise.resolve(BASIS(module)).catch(reject); } catch (error) { reject(error); }
  });
  (module as unknown as Basis).initializeBasis();
  return module as unknown as Basis;
}

describe("served Basis transcoder", () => {
  const three = readFileSync(require.resolve("three/examples/jsm/libs/basis/basis_transcoder.js"), "utf8");

  test("three's own build needs eval, so it is patched", async () => {
    await expect(basisWithoutEval(three).then((basis) => new basis.KTX2File(fixture("quadrants-uastc.ktx2")))).rejects.toThrow(EvalError);
  });

  test.each(["quadrants-uastc.ktx2", "quadrants-etc1s.ktx2"])("the served build transcodes %s without eval", async (name) => {
    const basis = await basisWithoutEval(withoutEval(three));
    const file = new basis.KTX2File(fixture(name));
    expect(file.startTranscoding()).toBeTruthy();
    const pixels = new Uint8Array(file.getImageTranscodedSizeInBytes(0, 0, 0, RGBA32));
    expect(file.transcodeImage(pixels, 0, 0, 0, RGBA32, 0, -1, -1)).toBeTruthy();
    file.close();
    file.delete();
    expectQuadrants(pixels, 16, 24);
  });

  test("the transcoder folder is relative to the page, so it works under a path prefix", () => {
    expect(transcoderPath("https://moenarch.com/production-studio/#/mmorpg/tasks/1")).toBe("https://moenarch.com/production-studio/basis/");
    expect(transcoderPath("http://127.0.0.1:8738/")).toBe("http://127.0.0.1:8738/basis/");
  });
});

describe("KTX2-textured GLB", () => {
  let server: ReturnType<typeof Bun.serve>;
  beforeAll(() => {
    const files = transcoderFiles();
    server = Bun.serve({
      port: 0,
      fetch(request) {
        const path = new URL(request.url).pathname.slice(1) as keyof typeof files;
        return path in files ? new Response(files[path]) : new Response("not found", { status: 404 });
      },
    });
  });
  afterAll(() => server.stop(true));

  async function texturedQuad(image: Uint8Array): Promise<ArrayBuffer> {
    const doc = new Document();
    doc.createExtension(KHRTextureBasisu).setRequired(true);
    const buffer = doc.createBuffer();
    const position = doc.createAccessor().setType("VEC3").setBuffer(buffer).setArray(new Float32Array([0, 0, 0, 1, 0, 0, 1, 1, 0, 0, 1, 0]));
    const uv = doc.createAccessor().setType("VEC2").setBuffer(buffer).setArray(new Float32Array([0, 1, 1, 1, 1, 0, 0, 0]));
    const indices = doc.createAccessor().setType("SCALAR").setBuffer(buffer).setArray(new Uint16Array([0, 1, 2, 0, 2, 3]));
    const texture = doc.createTexture("quadrants").setImage(image).setMimeType("image/ktx2");
    const material = doc.createMaterial("quadrants").setBaseColorTexture(texture);
    const primitive = doc.createPrimitive().setAttribute("POSITION", position).setAttribute("TEXCOORD_0", uv).setIndices(indices).setMaterial(material);
    doc.createScene().addChild(doc.createNode("quad").setMesh(doc.createMesh("quad").addPrimitive(primitive)));
    const glb = await new WebIO().registerExtensions([KHRTextureBasisu]).writeBinary(doc);
    return glb.slice().buffer;
  }

  async function load(image: Uint8Array) {
    const ktx2 = new ReviewKtx2Loader().setTranscoderPath(`http://127.0.0.1:${server.port}/basis/`).detectSupport(plainRenderer) as ReviewKtx2Loader;
    try {
      const gltf = await new GLTFLoader().setKTX2Loader(ktx2).parseAsync(await texturedQuad(image), "");
      let map: THREE.Texture | null = null;
      gltf.scene.traverse((object) => { if ((object as THREE.Mesh).isMesh) { map = ((object as THREE.Mesh).material as THREE.MeshStandardMaterial).map; } });
      return { map: map as THREE.Texture | null, report: ktx2.report };
    } finally {
      ktx2.dispose();
    }
  }

  test("loads with its texture decoded", async () => {
    const { map, report } = await load(fixture("quadrants-uastc.ktx2"));
    expect(report).toEqual({ decoded: 1, undecoded: 0, reasons: [] });
    expect(textureNote(report)).toBeNull();
    const image = map!.image as { width: number; height: number };
    expect([image.width, image.height]).toEqual([16, 16]);
    const pixels = (map as THREE.CompressedTexture).mipmaps![0].data as Uint8Array;
    expectQuadrants(pixels, 16, 24);
  });

  test("an undecodable texture leaves the mesh untextured with a note, not a refused model", async () => {
    const { map, report } = await load(new Uint8Array([0xab, 0x4b, 0x54, 0x58, 1, 2, 3, 4]));
    expect(report.decoded).toBe(0);
    expect(report.undecoded).toBe(1);
    expect(map!.userData.untextured).toBe(true);
    expect(textureNote(report)).toContain("Texture not decoded: 1 of 1 KTX2 textures");
  });
});
