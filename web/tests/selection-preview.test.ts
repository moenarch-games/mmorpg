import { describe, expect, test } from "bun:test";
import { WorldViewLifecycle } from "../src/world/world-view-lifecycle";

// The selection turntable's frames (#855): after a prebuild prepare put the world's roots and environment in the renderer,
// the next frame restores the stage's (a prepare of its own frame, which links nothing) instead of drawing an extra frame
// under the world's fog and lights, whose program variants linked on the main thread behind the prepare's queued links.
describe("selection preview frames", () => {
  test("restores the stage once after a world prepare, then keeps it", () => {
    const lifecycle = new WorldViewLifecycle({} as never, {} as never);
    expect(lifecycle.previewFrame(false)).toBe("keep");
    expect(lifecycle.previewFrame(true)).toBe("submit");
    expect(lifecycle.previewFrame(false)).toBe("keep");
    lifecycle.selectionRootsReplaced();
    // A look that changed meanwhile is submitted by the restore too.
    expect(lifecycle.previewFrame(true)).toBe("restore");
    expect(lifecycle.previewFrame(false)).toBe("keep");
  });

  test("waits for the preview's own first prepare before restoring", async () => {
    const lifecycle = new WorldViewLifecycle({} as never, {} as never);
    let finish = () => {};
    lifecycle.preparingPreview(new Promise<void>((resolve) => { finish = resolve; }));
    lifecycle.selectionRootsReplaced();
    expect(lifecycle.previewFrame(false)).toBe("wait");
    finish();
    await Promise.resolve();
    await Promise.resolve();
    expect(lifecycle.previewReadiness).toBe("ready");
    expect(lifecycle.previewFrame(false)).toBe("restore");
    expect(lifecycle.previewFrame(false)).toBe("keep");
  });
});
