import { afterEach, beforeEach, describe, expect, test } from "bun:test";
import { abilityIcon } from "../src/world/units/ability-icon";
import { ABILITY_PRESENTATION, artworkOf } from "../src/world/units/ability-presentation";

/** As much of an element as `abilityIcon` uses. */
class FakeElement extends EventTarget {
  readonly attributes = new Map<string, string>();
  readonly children: FakeElement[] = [];
  parent: FakeElement | null = null;

  constructor(readonly tag: string) { super(); }
  setAttribute(name: string, value: string): void { this.attributes.set(name, value); }
  append(child: FakeElement): void { child.parent = this; this.children.push(child); }
  replaceWith(other: FakeElement): void {
    if (!this.parent) { return; }
    this.parent.children[this.parent.children.indexOf(this)] = other;
    other.parent = this.parent;
  }
}

const page = globalThis as { document?: unknown };
const before = page.document;
beforeEach(() => {
  page.document = { createElement: (tag: string) => new FakeElement(tag), createElementNS: (_: string, tag: string) => new FakeElement(tag) };
});
afterEach(() => { page.document = before; });

const iconOf = (ability: number) => abilityIcon(ability) as unknown as FakeElement;

describe("ability icons (#1968)", () => {
  test("every described ability but the four painted ones shows its icon of the release", () => {
    for (const ability of ABILITY_PRESENTATION.keys()) {
      const artwork = artworkOf(ability);
      if (ability <= 4) {
        expect(artwork?.regular).toEndWith(`/warden-${ability}-64.png`);
      } else {
        expect(artwork?.regular).toEndWith(`interface/ability-icons/${ability}-64px.png`);
        expect(artwork?.highDpi).toEndWith(`interface/ability-icons/${ability}-128px.png`);
      }
    }
    expect(iconOf(9).tag).toBe("img");
  });

  test("an icon that fails to load gives way to the ability's glyph, and is not asked for again", () => {
    const slot = new FakeElement("span");
    slot.append(iconOf(10));
    expect(slot.children[0]?.tag).toBe("img");
    slot.children[0]?.dispatchEvent(new Event("error"));
    const glyph = slot.children[0];
    expect(glyph?.tag).toBe("svg");
    expect(glyph?.children[0]?.attributes.get("d")).toBe(ABILITY_PRESENTATION.get(10)?.glyph);
    expect(glyph?.children[0]?.attributes.get("fill")).toBe("#8fd8ff");
    expect(iconOf(10).tag).toBe("svg");
    expect(iconOf(11).tag).toBe("img");
  });

  test("an ability this build does not describe shows the neutral glyph without a request", () => {
    expect(iconOf(999).tag).toBe("svg");
  });
});
