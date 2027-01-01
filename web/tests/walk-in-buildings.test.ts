import { expect, test } from "bun:test";
import { existsSync, readFileSync } from "node:fs";
import { WALK_IN_FOLDER } from "../src/world/walk-in-buildings";
import { greyhavenScenery } from "./support/work/scenery-frame";

// A bundle that is not where the page asks for it is only reported in the console: the building is missing.
// The first test of a run may have to build the WASM scenery, which takes longer than the usual five seconds.
test("every walk-in building's models are where the page asks for them", async () => {
  const set = (await greyhavenScenery()).world.buildings.set()!;
  const bundles = Array.from({ length: set.count() }, (_, index) => ({ bundle: set.bundle(index), entries: set.entries(index) })).filter(({ entries }) => entries.length > 0);
  expect(bundles.map(({ bundle }) => bundle)).toContain("greyhaven.inn");
  for (const { bundle, entries } of bundles) {
    const manifest = new URL(`../public/${WALK_IN_FOLDER}${bundle}/manifest.json`, import.meta.url);
    expect({ bundle, there: existsSync(manifest) }).toEqual({ bundle, there: true });
    const keys = (JSON.parse(readFileSync(manifest, "utf8")) as { assets: { key: string }[] }).assets.map(({ key }) => key);
    for (const entry of entries) { expect(keys).toContain(entry); }
  }
}, 60_000);
