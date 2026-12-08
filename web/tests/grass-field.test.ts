import { describe, expect, test } from "bun:test";
import { grassFieldFrames } from "./support/work/grass-field";

describe("the grass field on WebGL 2 (#1760)", () => {
  test("a resting eye culls the same squares into view whatever the tiles held, and adds or drops no tile (grass-field-frame)", () => {
    const counts = [4, 9, 16].map((tiles) => grassFieldFrames(tiles));
    for (const [index, { squares, added, removed, tiles }] of counts.entries()) {
      expect(tiles).toBe([4, 9, 16][index]!);
      expect(squares).toBeGreaterThan(0);
      // Squares beyond the view's distance are never culled in: the high view's 120 m bound the frame.
      expect(squares).toBeLessThanOrEqual(32);
      expect(added).toBe(0);
      expect(removed).toBe(0);
    }
    expect(counts[1]!.squares).toBe(counts[0]!.squares);
    expect(counts[2]!.squares).toBe(counts[0]!.squares);
  });
});
