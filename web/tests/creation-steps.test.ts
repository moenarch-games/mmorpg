import { expect, test } from "bun:test";
import { CREATION_STEPS, FRAMING_AMOUNT } from "../src/creation-steps";
import { creatorModel } from "../src/world/character-picker";

// The creation steps (#1528): the page's list before the WASM module loads is the shared layout both clients present.
test("the browser's creation steps and framings are the shared creator layout's", () => {
  const model = creatorModel();
  expect(model.steps).toEqual([...CREATION_STEPS]);
  for (const [framing, amount] of Object.entries(FRAMING_AMOUNT)) {
    expect(model.framings[framing as keyof typeof FRAMING_AMOUNT]).toBeCloseTo(amount, 5);
  }
  // Every group is edited in exactly one step, in the layout's order; the class and the name frame the whole figure.
  expect(CREATION_STEPS.flatMap((step) => step.groups)).toEqual(model.groups.map((group) => group.id));
  expect(CREATION_STEPS.filter((step) => step.groups.length === 0).map((step) => step.framing)).toEqual(["full-body", "full-body"]);
  expect(CREATION_STEPS.filter((step) => step.optional).map((step) => step.id)).toEqual(["body", "face", "hair"]);
});
