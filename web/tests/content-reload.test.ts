import { describe, expect, test } from "bun:test";
import { mkdtempSync, mkdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { editedSince, readContent } from "../scripts/content-reload";
import { reportText } from "../src/dev-content";

describe("tuning loop (#1591)", () => {
  test("the dev server serves only the content files edited since it started", () => {
    const root = mkdtempSync(join(tmpdir(), "content-reload-"));
    try {
      mkdirSync(join(root, "greyhaven", "vendors"), { recursive: true });
      writeFileSync(join(root, "greyhaven", "vendors", "maren.json"), "{\"markup\": 120}");
      writeFileSync(join(root, "greyhaven", "region.json"), "{}");
      writeFileSync(join(root, "greyhaven", "notes.txt"), "not content");
      const baseline = readContent(root);
      expect([...baseline.keys()].sort()).toEqual(["greyhaven/region.json", "greyhaven/vendors/maren.json"]);
      writeFileSync(join(root, "greyhaven", "vendors", "maren.json"), "{\"markup\": 130}");
      writeFileSync(join(root, "greyhaven", "waystones.json"), "{}");
      expect(editedSince(baseline, readContent(root))).toEqual({
        "greyhaven/vendors/maren.json": "{\"markup\": 130}",
        "greyhaven/waystones.json": "{}",
      });
    } finally {
      rmSync(root, { recursive: true, force: true });
    }
  });

  test("the overlay names the loader's errors and the edits that need a rebuild", () => {
    const text = reportText({
      applied: ["greyhaven/waystones.json"],
      ignored: ["greyhaven/design.json"],
      errors: ["greyhaven/waystones.json: at version: invalid type"],
    });
    expect(text).toContain("greyhaven/waystones.json: at version: invalid type");
    expect(text).toContain("restart `bun run dev`");
    expect(text).toContain("greyhaven/design.json");
    expect(reportText({ applied: [], ignored: [], errors: [] })).toBe("");
  });
});
