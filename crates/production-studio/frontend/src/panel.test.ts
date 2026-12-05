import { describe, expect, test } from "bun:test";

import { actorLabel } from "./App";
import { initialOpen } from "./panel";

describe("collapsible sections (#1592)", () => {
  test("lighting and overlays start closed on a phone and open on a wide screen", () => {
    expect(initialOpen(undefined, "wide", true)).toBe(false);
    expect(initialOpen(undefined, "wide", false)).toBe(true);
    expect(initialOpen(undefined, true, true)).toBe(true);
  });

  test("the reviewer's remembered choice wins over the default", () => {
    expect(initialOpen(true, "wide", true)).toBe(true);
    expect(initialOpen(false, true, false)).toBe(false);
  });
});

describe("the header's reviewer label", () => {
  test("an opaque account ID is cut short; the full ID stays in the identity menu", () => {
    expect(actorLabel("reviewer:https://moenarch.com/accounts/#71a1406a-9df3-4114-8912-828fa4c642cd")).toBe("71a1406a…");
  });

  test("a short name is shown whole", () => {
    expect(actorLabel("reviewer:dev#reviewer")).toBe("reviewer");
    expect(actorLabel("producer:dev")).toBe("producer:dev");
  });
});
