import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

test("a focused toolbar or turntable button gets the gold ring and keeps its own layout", () => {
  const css = readFileSync(new URL("../src/character-selection-layout.css", import.meta.url), "utf8").replace(/\/\*[\s\S]*?\*\//g, "");
  const buttons = [".turntable-controls button", ...["bags", "character", "vendor", "quest-log", "game-menu"].map((name) => `#${name}-toggle`)];
  for (const button of buttons) {
    const rules = [...css.matchAll(/([^{}]+)\{([^{}]*)\}/g)]
      .filter(([, selectors]) => selectors!.split(",").some((selector) => selector.trim() === `${button}:focus-visible`))
      .map(([, , body]) => body!);
    assert.equal(rules.length, 1, button);
    assert.match(rules[0]!, /outline: 2px solid var\(--gold-bright\)/, button);
    assert.doesNotMatch(rules[0]!, /display|flex|gap/, button);
  }
});
