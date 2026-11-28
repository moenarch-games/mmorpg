import { describe, expect, test } from "bun:test";
import { clientPreferences, RENDER_SCALE_CHOICES } from "../src/settings/preferences";
import {
  BUDGET_MS,
  MIN_SCALE,
  RAISE_BELOW,
  RenderScaleController,
  SCALE_STEP,
  SETTLE_FRAMES,
  WINDOW_FRAMES,
  effectiveScale,
} from "../src/world/render-scale";

/** Feeds `frames` frames of `ms` and returns every scale the controller moved to. */
function feed(controller: RenderScaleController, ms: number, frames: number): number[] {
  const changes: number[] = [];
  for (let frame = 0; frame < frames; frame += 1) {
    const next = controller.sample(ms);
    if (next !== null) changes.push(next);
  }
  return changes;
}

describe("render scale (#1107)", () => {
  test("the setting reads each choice and defaults to full resolution", () => {
    expect(clientPreferences({}).renderScale).toBe(1);
    for (const [option, scale] of Object.entries(RENDER_SCALE_CHOICES)) {
      const preferences = clientPreferences({ "graphics.render_scale": { type: "choice", value: option } });
      expect(preferences.renderScale).toBe(scale);
    }
  });

  test("a fixed scale ignores the controller; auto follows it", () => {
    const controller = new RenderScaleController();
    controller.scale = 0.7;
    expect(effectiveScale(0.75, controller)).toBe(0.75);
    expect(effectiveScale("auto", controller)).toBe(0.7);
  });

  test("auto steps down while the GPU is over budget, waits between steps and stops at 50 %", () => {
    const controller = new RenderScaleController();
    // One window over budget: one step down.
    expect(feed(controller, BUDGET_MS * 1.5, WINDOW_FRAMES)).toEqual([1 - SCALE_STEP]);
    // The next window starts only after the settle frames.
    expect(feed(controller, BUDGET_MS * 1.5, SETTLE_FRAMES + WINDOW_FRAMES - 1)).toEqual([]);
    expect(feed(controller, BUDGET_MS * 1.5, 1)).toEqual([0.9]);
    // However slow, never below the floor.
    feed(controller, BUDGET_MS * 3, 100 * (SETTLE_FRAMES + WINDOW_FRAMES));
    expect(controller.scale).toBe(MIN_SCALE);
  });

  test("auto rises again only well under budget, so a frame near it holds the scale", () => {
    const controller = new RenderScaleController();
    feed(controller, BUDGET_MS * 2, 3 * (SETTLE_FRAMES + WINDOW_FRAMES));
    const lowered = controller.scale;
    expect(lowered).toBeLessThan(1);
    // Just under budget but above the hysteresis band: no change.
    expect(feed(controller, BUDGET_MS * (RAISE_BELOW + 0.1), 5 * (SETTLE_FRAMES + WINDOW_FRAMES))).toEqual([]);
    // Comfortably under: back up to full resolution, never above it.
    feed(controller, BUDGET_MS * 0.4, 100 * (SETTLE_FRAMES + WINDOW_FRAMES));
    expect(controller.scale).toBe(1);
  });

  test("a bad sample is ignored and reset starts over at full resolution", () => {
    const controller = new RenderScaleController();
    expect(controller.sample(Number.NaN)).toBeNull();
    expect(controller.sample(0)).toBeNull();
    feed(controller, BUDGET_MS * 2, WINDOW_FRAMES);
    expect(controller.scale).toBeLessThan(1);
    controller.reset();
    expect(controller.scale).toBe(1);
  });
});
