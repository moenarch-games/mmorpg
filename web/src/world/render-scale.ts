import type { RenderScale } from "../settings/preferences";

/**
 * Render scale (#1107): the 3D scene drawn at a share of the canvas resolution, upscaled to the canvas by the browser
 * (bilinear). The HUD and every menu are DOM over the canvas, so they stay at full resolution; the lighting's
 * tone-mapping and post passes run on the scaled drawing buffer as they do at any size.
 *
 * `Auto` is dynamic resolution: [`RenderScaleController`] lowers the scale by [`SCALE_STEP`] when the GPU's frame
 * time stays above the 60 fps budget, raises it again only well under it (hysteresis), waits between changes, and
 * never goes below [`MIN_SCALE`]. It reads the GPU time of each frame where the browser can time it
 * (`EXT_disjoint_timer_query_webgl2`, [`GpuFrameTimer`]); without that it reads the frame pacing, which also counts
 * main-thread time, so it only lowers the scale when frames are slow at all.
 */
export const MIN_SCALE = 0.5;
export const SCALE_STEP = 0.05;
/** The 60 fps frame budget, a little under 16.7 ms so a frame that just fits still counts as fitting. */
export const BUDGET_MS = 16;
/** Raise the scale only when frames take less than this share of the budget. */
export const RAISE_BELOW = 0.75;
/** Frames a decision averages over. */
export const WINDOW_FRAMES = 30;
/** Frames to wait after a change before the next, so the new size's cost is what is measured. */
export const SETTLE_FRAMES = 60;

/** The scale a setting draws at now: a fixed one as set, `auto` at the controller's. */
export function effectiveScale(setting: RenderScale, controller: RenderScaleController): number {
  return setting === "auto" ? controller.scale : setting;
}

export class RenderScaleController {
  scale = 1;
  #samples: number[] = [];
  #settle = 0;

  /** Starts Auto over at full resolution, as when it is chosen. */
  reset(): void {
    this.scale = 1;
    this.#samples = [];
    this.#settle = 0;
  }

  /** One frame's milliseconds; returns the new scale when this frame changed it, else `null`. */
  sample(milliseconds: number): number | null {
    if (!Number.isFinite(milliseconds) || milliseconds <= 0) return null;
    if (this.#settle > 0) {
      this.#settle -= 1;
      return null;
    }
    this.#samples.push(milliseconds);
    if (this.#samples.length < WINDOW_FRAMES) return null;
    const mean = this.#samples.reduce((sum, value) => sum + value, 0) / this.#samples.length;
    this.#samples = [];
    let next = this.scale;
    if (mean > BUDGET_MS) next = Math.max(MIN_SCALE, this.scale - SCALE_STEP);
    else if (mean < BUDGET_MS * RAISE_BELOW) next = Math.min(1, this.scale + SCALE_STEP);
    next = Math.round(next * 100) / 100;
    if (next === this.scale) return null;
    this.scale = next;
    this.#settle = SETTLE_FRAMES;
    return next;
  }
}

type TimerQueryExtension = { TIME_ELAPSED_EXT: number; GPU_DISJOINT_EXT: number };
/** Frame queries in flight at most. */
const MAX_PENDING_QUERIES = 5;
/** Calls to `take` a query may wait for its result before it is dropped. */
const STALE_QUERY_FRAMES = 10;

/**
 * The GPU time of each whole frame, from one `EXT_disjoint_timer_query_webgl2` query round the frame's drawing.
 * Results arrive a few frames late; [`take`] returns the finished ones. Unsupported, it times nothing and
 * [`supported`] is false.
 */
export class GpuFrameTimer {
  readonly #gl: WebGL2RenderingContext;
  readonly #ext: TimerQueryExtension | null;
  #pending: { query: WebGLQuery; age: number }[] = [];
  #open: WebGLQuery | null = null;

  constructor(gl: WebGL2RenderingContext) {
    this.#gl = gl;
    this.#ext = gl.getExtension("EXT_disjoint_timer_query_webgl2") as TimerQueryExtension | null;
  }

  get supported(): boolean {
    return this.#ext !== null;
  }

  /** Queries waiting for their result and whether one is open, for `?debug` review. */
  get state(): { pending: number; open: boolean } {
    return { pending: this.#pending.length, open: this.#open !== null };
  }

  begin(): void {
    // Timer queries cannot nest: one open at a time, and none while a profiler's per-pass timing runs (the caller's).
    if (!this.#ext || this.#open || this.#pending.length >= MAX_PENDING_QUERIES) return;
    const query = this.#gl.createQuery();
    if (!query) return;
    this.#gl.beginQuery(this.#ext.TIME_ELAPSED_EXT, query);
    // A begin the context refused (another query active, a lost context) leaves no query to wait for.
    if (!this.#gl.isQuery(query)) {
      this.#gl.deleteQuery(query);
      return;
    }
    this.#open = query;
  }

  end(): void {
    if (!this.#ext || !this.#open) return;
    this.#gl.endQuery(this.#ext.TIME_ELAPSED_EXT);
    this.#pending.push({ query: this.#open, age: 0 });
    this.#open = null;
  }

  /**
   * The finished frames' GPU milliseconds, oldest first; a disjoint period discards them, and a query still without a
   * result after [`STALE_QUERY_FRAMES`] calls is dropped, so one lost query never stops the timing.
   */
  take(): number[] {
    if (!this.#ext) return [];
    const gl = this.#gl;
    const done: number[] = [];
    const disjoint = gl.getParameter(this.#ext.GPU_DISJOINT_EXT) as boolean;
    const waiting: { query: WebGLQuery; age: number }[] = [];
    for (const entry of this.#pending) {
      if (gl.getQueryParameter(entry.query, gl.QUERY_RESULT_AVAILABLE)) {
        const nanoseconds = gl.getQueryParameter(entry.query, gl.QUERY_RESULT) as number;
        gl.deleteQuery(entry.query);
        if (!disjoint) done.push(nanoseconds / 1e6);
      } else if (entry.age + 1 >= STALE_QUERY_FRAMES) {
        gl.deleteQuery(entry.query);
      } else {
        waiting.push({ query: entry.query, age: entry.age + 1 });
      }
    }
    this.#pending = waiting;
    return done;
  }
}
