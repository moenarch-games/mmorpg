// KTX2 textures (KHR_texture_basisu) in the 3D review (#1471). three's Basis transcoder is served
// by the studio beside the page at `basis/` (scripts/basis-transcoder.ts builds it without eval,
// so it runs under the studio's Content-Security-Policy). A texture that still cannot be decoded
// never refuses the model: it becomes a plain white texture, so the mesh is drawn untextured, and
// the report says how many were not decoded and why.

import * as THREE from "three";
import { KTX2Loader } from "three/examples/jsm/loaders/KTX2Loader.js";

export type TextureReport = { decoded: number; undecoded: number; reasons: string[] };

/** How long one texture may take before it counts as not decoded (a dead transcoder never answers). */
const DECODE_TIMEOUT_MS = 30_000;

/** The transcoder's folder, relative to the page: `/` on loopback, `/production-studio/` behind the edge. */
export function transcoderPath(base: string = document.baseURI): string {
  return new URL("basis/", base).href;
}

function untextured(): THREE.CompressedTexture {
  const texture = new THREE.DataTexture(new Uint8Array([255, 255, 255, 255]), 1, 1);
  texture.userData.untextured = true;
  texture.needsUpdate = true;
  return texture as unknown as THREE.CompressedTexture;
}

export class ReviewKtx2Loader extends KTX2Loader {
  readonly report: TextureReport = { decoded: 0, undecoded: 0, reasons: [] };
  /** Set once the transcoder missed the deadline: later textures fail at once instead of waiting. */
  private silent: string | null = null;

  // GLTFLoader hands a GLB's embedded KTX2 bytes to `parse` and a referenced file to `load`.
  override load(
    url: string,
    onLoad: (texture: THREE.CompressedTexture) => void,
    onProgress?: (event: ProgressEvent) => void,
    _onError?: (error: unknown) => void,
  ): void {
    this.guarded(onLoad, (ok, fail) => super.load(url, ok, onProgress, fail));
  }

  override parse(buffer: ArrayBuffer, onLoad?: (texture: THREE.CompressedTexture) => void, _onError?: (error: unknown) => void): void {
    this.guarded(onLoad ?? (() => {}), (ok, fail) => super.parse(buffer, ok, fail));
  }

  /** Runs one decode; an error, a throw or no answer in time yields the untextured stand-in. */
  private guarded(
    onLoad: (texture: THREE.CompressedTexture) => void,
    start: (ok: (texture: THREE.CompressedTexture) => void, fail: (error: unknown) => void) => void,
  ): void {
    let settled = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const fail = (error: unknown) => {
      if (settled) { return; }
      settled = true;
      clearTimeout(timer);
      this.report.undecoded += 1;
      const reason = error instanceof Error ? error.message : typeof error === "string" ? error : "the transcoder failed";
      if (!this.report.reasons.includes(reason)) { this.report.reasons.push(reason); }
      console.warn(`KTX2 texture not decoded, drawn untextured: ${reason}`);
      onLoad(untextured());
    };
    if (this.silent) { fail(new Error(this.silent)); return; }
    timer = setTimeout(() => {
      // A transcoder that never answered will not answer the next texture either.
      this.silent = `no answer from the transcoder within ${DECODE_TIMEOUT_MS / 1000} s`;
      fail(new Error(this.silent));
    }, DECODE_TIMEOUT_MS);
    try {
      start((texture) => {
        if (settled) { texture.dispose(); return; }
        settled = true;
        clearTimeout(timer);
        this.report.decoded += 1;
        onLoad(texture);
      }, fail);
    } catch (error) {
      fail(error);
    }
  }
}

/** The note the review shows when textures were not decoded, or null when all were. */
export function textureNote(report: TextureReport): string | null {
  if (report.undecoded === 0) { return null; }
  const total = report.decoded + report.undecoded;
  return `Texture not decoded: ${report.undecoded} of ${total} KTX2 textures could not be decoded (${report.reasons.join("; ")}); those meshes are drawn untextured.`;
}
