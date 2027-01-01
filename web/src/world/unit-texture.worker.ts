import init, { filteredTextureMips, textureMips, unitTextureRgba } from "../generated/mmorpg-webgpu/mmorpg_webgpu.js";
import type { TextureLevels } from "./unit-textures.js";

const CONVERT: Record<TextureLevels, (bytes: Uint8Array) => Uint8Array> = { base: unitTextureRgba, file: textureMips, filtered: filteredTextureMips };

type Request = { module: WebAssembly.Module } | { id: number; bytes: Uint8Array; levels: TextureLevels };
let initialized: Promise<unknown>;
self.onmessage = async ({ data }: MessageEvent<Request>) => {
  if ("module" in data) {
    initialized = init({ module_or_path: data.module });
    return;
  }
  try {
    await initialized;
    const bytes = CONVERT[data.levels](data.bytes);
    self.postMessage({ id: data.id, bytes }, { transfer: [bytes.buffer] });
  } catch {
    // The page can still import the original KTX2 through the same decoder.
    self.postMessage({ id: data.id });
  }
};
