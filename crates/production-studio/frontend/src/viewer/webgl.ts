// Whether this browser can draw the 3D review (#1620). A browser with WebGL turned off (hardware
// acceleration off, Brave Shields or fingerprinting protection) makes three.js throw while the
// viewer is built; the studio asks first and shows a fallback instead, so the rest of the task view
// keeps working. No three.js here: the fallback must load even when the viewer chunk cannot.

import type { ArtifactRef, Manifest } from "../api";

export type WebGLStatus = { ok: true } | { ok: false; reason: string };

/** A canvas-like object, so tests can stand in for the DOM. */
export type ProbeCanvas = { getContext(kind: string): unknown };

/** Why the review cannot draw, for the fallback's heading line. */
export const WEBGL_DISABLED = "WebGL is disabled or unavailable in this browser, so the 3D review cannot be drawn.";
export const CONTEXT_LOST = "The browser took the 3D view's WebGL context away (a GPU reset, a driver update or too many open 3D pages).";

/** Asks the browser for a WebGL context on a throwaway canvas, and gives it back at once. */
export function probeWebGL(create: () => ProbeCanvas | null = defaultCanvas): WebGLStatus {
  try {
    const canvas = create();
    if (!canvas) { return { ok: false, reason: WEBGL_DISABLED }; }
    const context = (canvas.getContext("webgl2") ?? canvas.getContext("webgl")) as { getExtension?: (name: string) => { loseContext?: () => void } | null } | null;
    if (!context) { return { ok: false, reason: WEBGL_DISABLED }; }
    // Release it now rather than when the canvas is collected: browsers cap live contexts.
    context.getExtension?.("WEBGL_lose_context")?.loseContext?.();
    return { ok: true };
  } catch {
    return { ok: false, reason: WEBGL_DISABLED };
  }
}

function defaultCanvas(): ProbeCanvas | null {
  return typeof document === "undefined" ? null : document.createElement("canvas");
}

/** Whether an error thrown while building the viewer is the browser refusing WebGL. */
export function isWebGLError(error: unknown): boolean {
  return /webgl|graphics context|gl context/i.test(error instanceof Error ? error.message : String(error));
}

const IMAGE_TYPES = new Set(["image/png", "image/jpeg", "image/webp", "image/gif", "image/avif"]);
const IMAGE_EXTENSIONS: Record<string, string> = { png: "image/png", jpg: "image/jpeg", jpeg: "image/jpeg", webp: "image/webp", gif: "image/gif", avif: "image/avif" };

/** The image type of a submitted file by its declared type, else its extension; `null` for anything else. */
export function imageType(ref: ArtifactRef): string | null {
  if (ref.media_type) { return IMAGE_TYPES.has(ref.media_type) ? ref.media_type : null; }
  return IMAGE_EXTENSIONS[ref.name.split(".").pop()?.toLowerCase() ?? ""] ?? null;
}

/** The static pictures a revision submitted (thumbnails, review renders), in submission order. */
export function previewImages(manifest: Manifest, limit = 12): ArtifactRef[] {
  const seen = new Set<string>();
  return [manifest.candidate, ...manifest.artifacts]
    .filter((ref) => imageType(ref) !== null && !seen.has(ref.name) && seen.add(ref.name))
    .slice(0, limit);
}
