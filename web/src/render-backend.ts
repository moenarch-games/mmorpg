import { selectBackend, type Attempt, type Backend } from "@moritzbrantner/three-lighting/backend";

/**
 * Which graphics backend draws the world (#1382). The page has two: the three.js client on WebGL 2, and the native
 * client's presentation on render-engine through WebGPU (`mmorpg-webgpu`), which draws Greyhaven only.
 *
 * - `webgl2`: three.js on WebGL 2, never WebGPU.
 * - `webgpu`: WebGPU or nothing. A browser that cannot start it gets an error with a retry, not a silent fallback.
 * - `auto`: WebGPU first, WebGL 2 when WebGPU cannot start (`selectBackend`'s order), with the reason kept for the
 *   debug report.
 */
export type RendererPreference = "auto" | "webgpu" | "webgl2";

/**
 * What a page draws with when its address names no renderer. The rollout is staged (Atlas 6.3.i1382): WebGPU stays
 * opt-in (`?renderer=auto` or `?renderer=webgpu`) until its world has the three.js client's whole gameplay
 * presentation, then this becomes `auto`.
 */
export const DEFAULT_RENDERER: RendererPreference = "webgl2";

const PREFERENCES: readonly RendererPreference[] = ["auto", "webgpu", "webgl2"];

/** The address's `?renderer=`; anything else is the default, so a mistyped value still starts the game. */
export function rendererPreference(search: string, fallback: RendererPreference = DEFAULT_RENDERER): RendererPreference {
  const named = new URLSearchParams(search).get("renderer")?.toLowerCase();
  return PREFERENCES.find((preference) => preference === named) ?? fallback;
}

/** The backends a preference tries, in order. */
export function backendOrder(preference: RendererPreference): readonly Backend[] {
  switch (preference) {
    case "auto": return ["webgpu", "webgl2"];
    case "webgpu": return ["webgpu"];
    case "webgl2": return ["webgl2"];
  }
}

/** What started, and every backend that was tried before it with the reason it did not start. */
export type StartedBackend<G, W> =
  | { backend: "webgpu"; value: G; attempts: readonly Attempt[] }
  | { backend: "webgl2"; value: W; attempts: readonly Attempt[] };

/**
 * Starts the first backend of `preference` that the browser has and that initialises, through render-engine's
 * `selectBackend`: a probe that fails or an initialiser that throws falls through to the next. Rejects with its
 * `NoGraphicsBackendError`, whose message names each backend's reason, when none starts.
 */
export function startBackend<G, W>(
  preference: RendererPreference,
  init: { webgpu: () => Promise<G>; webgl2: () => Promise<W> },
  probes: Parameters<typeof selectBackend>[1] = {},
): Promise<StartedBackend<G, W>> {
  return selectBackend(init, { ...probes, backends: backendOrder(preference) });
}

/** One line for the player when no backend started: what was tried, why each failed and what to do. */
export function backendFailureText(preference: RendererPreference, attempts: readonly Attempt[]): string {
  const label = { webgpu: "WebGPU", webgl2: "WebGL 2" } as const;
  const reasons = attempts.map((attempt) => `${label[attempt.backend]}: ${attempt.reason}`).join("; ");
  const advice = preference === "webgpu"
    ? "Retry, or play with WebGL 2."
    : "Turn on hardware acceleration (graphics acceleration) in the browser settings, or restart the browser, then retry.";
  return `This browser could not start the game's graphics. ${reasons}. ${advice}`;
}

/** The address that reopens this page with `preference`, keeping every other parameter. */
export function addressWithRenderer(href: string, preference: RendererPreference): string {
  const url = new URL(href);
  url.searchParams.set("renderer", preference);
  return url.toString();
}
