// The game's own workings of Greyhaven (kits/greyhaven-workings.md), as committed: what the simulation knows as a box, a ball or a
// volume is as large as that shape, and what breaks has every piece it breaks into.
import { expect, test } from "bun:test";
import { existsSync, readFileSync } from "node:fs";
import path from "node:path";

const KIT = path.join(import.meta.dir, "../public/kits/greyhaven-workings.kit");
type Entry = { key: string; variant: string; path: string; resources: { path: string }[]; attachments?: { name: string; path: string }[] };
type Piece = { key: string; bounds: { min: number[]; max: number[] }; lods: { levels: { variant: string; triangles: number }[] } };
const entries: Entry[] = JSON.parse(readFileSync(path.join(KIT, "manifest.json"), "utf8")).assets;
const descriptor = entries.flatMap((entry) => entry.attachments ?? []).find(({ name }) => name === "greyhaven-workings-descriptor")!;
const pieces = new Map((JSON.parse(readFileSync(path.join(KIT, descriptor.path), "utf8")).assets as Piece[]).map((piece) => [piece.key.replace("greyhaven-workings.kit.", ""), piece]));

/** The half extents a piece keeps to about its middle or, with `foot`, over its foot: the piece table, hurt volumes and colliders. */
const BOXES: Record<string, { half: [number, number, number]; foot?: boolean; slack?: number }> = {
  crate: { half: [0.35, 0.35, 0.35] }, "heavy-crate": { half: [0.35, 0.35, 0.35] }, barrel: { half: [0.3, 0.45, 0.3] },
  "crate-lid": { half: [0.33, 0.03, 0.33] }, "crate-end": { half: [0.03, 0.29, 0.33] }, "crate-side": { half: [0.29, 0.29, 0.03] },
  "fence-post": { half: [0.06, 0.5, 0.066] }, "fence-rail": { half: [0.92, 0.05, 0.03] },
  boulder: { half: [0.7, 0.7, 0.7], slack: 0.06 }, "fall-rock-a": { half: [0.25, 0.25, 0.25], slack: 0.05 },
  "pressure-plate": { half: [0.7, 0.036, 0.7] },
  "mill-hoist": { half: [1, 4, 1], foot: true, slack: 0.03 }, "loading-dock": { half: [1.5, 0.75, 1.5], foot: true },
  "earth-pillar": { half: [0.9, 1.8, 0.9], foot: true, slack: 0.12 }, "headstone-a": { half: [0.34, 0.5, 1.4], foot: true, slack: 0.5 },
  // Stretched to half extents of the game's own.
  "board-a": { half: [1, 1, 1], slack: 0.03 }, "board-b": { half: [1, 1, 1], slack: 0.03 }, "seal-stone": { half: [1, 1, 1], slack: 0.03 },
};
/** What each thing breaks into. */
const BREAKS: Record<string, string[]> = {
  crate: ["cracked", "lid", "end", "side"], "heavy-crate": ["cracked", "lid", "end", "side"], barrel: ["cracked", "stave", "lid"],
  "powder-barrel": ["cracked", "stave", "lid"], fence: ["cracked", "post", "rail"], "earth-pillar": ["cracked"], "ice-a": ["cracked"], "ice-d": ["cracked"],
};

test("every piece and level is committed with its files", () => {
  for (const { key, variant, path: scene, resources } of entries) {
    for (const file of [scene, ...resources.map((resource) => resource.path)]) expect(existsSync(path.join(KIT, file)), `${key} ${variant}: ${file}`).toBe(true);
  }
  for (const { key, lods: { levels } } of pieces.values()) {
    for (const [index, { variant, triangles }] of levels.entries()) {
      expect(entries.some((entry) => entry.key === key && entry.variant === variant), `${key} ${variant}`).toBe(true);
      if (index) expect(triangles, `${key} ${variant}`).toBeLessThanOrEqual(levels[index - 1]!.triangles / 2);
    }
  }
});

test("a piece is as large as the shape it stands for", () => {
  for (const [name, { half, foot = false, slack = 0.012 }] of Object.entries(BOXES)) {
    const { min, max } = pieces.get(name)!.bounds;
    for (const axis of [0, 1, 2]) {
      const top = foot && axis === 1 ? half[1] * 2 : half[axis]!;
      expect(max[axis]!, `${name} on axis ${axis}`).toBeGreaterThanOrEqual(top - slack - 0.05);
      expect(max[axis]!, `${name} on axis ${axis}`).toBeLessThanOrEqual(top + slack);
      if (!(foot && axis === 1)) expect(min[axis]!, `${name} on axis ${axis}`).toBeGreaterThanOrEqual(-top - slack);
    }
  }
  // The blades hang where the pendulum's box swings: 2.2 to 3.4 m under the pivot, 0.4 m across the swing.
  const blade = pieces.get("swing-blade")!.bounds;
  expect(Math.abs(blade.min[1]! + 3.4)).toBeLessThan(0.01);
  expect(Math.abs(blade.max[2]! - 0.2)).toBeLessThan(0.01);
});

test("what breaks has every piece it breaks into", () => {
  for (const [whole, parts] of Object.entries(BREAKS)) for (const part of parts) expect(pieces.has(`${whole}-${part}`), `${whole}-${part}`).toBe(true);
});
