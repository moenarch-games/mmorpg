import { describe, expect, test } from "bun:test";
import { PREVIEW_CHARACTER } from "../src/character-selection.ts";

describe("character selection presentation gate", () => {
  test("keeps equipment ordering deterministic for the preview", () => {
    expect(PREVIEW_CHARACTER.equipment.map((item) => item.slot)).toEqual([
      "Head",
      "Shoulders",
      "Chest",
      "Hands",
      "Feet",
      "Main hand",
    ]);
  });
});
