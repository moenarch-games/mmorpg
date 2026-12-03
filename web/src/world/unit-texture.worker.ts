import init, { terrainTextureMips, unitTextureRgba } from "../generated/mmorpg-webgpu/mmorpg_webgpu.js";

type Request = { module: WebAssembly.Module } | { id: number; bytes: Uint8Array; terrain: boolean };
let initialized: Promise<unknown>;
self.onmessage = async ({ data }: MessageEvent<Request>) => {
  if ("module" in data) {
    initialized = init({ module_or_path: data.module });
    return;
  }
  try {
    await initialized;
    const bytes = data.terrain ? terrainTextureMips(data.bytes) : unitTextureRgba(data.bytes);
    self.postMessage({ id: data.id, bytes }, { transfer: [bytes.buffer] });
  } catch {
    // The page can still import the original KTX2 through the same decoder.
    self.postMessage({ id: data.id });
  }
};
