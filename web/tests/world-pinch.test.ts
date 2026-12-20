import { expect, test } from "bun:test";
import { WorldInteraction } from "../src/world/world-interaction";

test("lifting a third finger does not interrupt the original pinch", () => {
  const documentBefore = Object.getOwnPropertyDescriptor(globalThis, "document");
  const zooms: number[] = [];
  const captured = new Set<number>();
  const interaction = new WorldInteraction({
    canvas: {
      dataset: {},
      setPointerCapture: (id: number) => captured.add(id),
      hasPointerCapture: (id: number) => captured.has(id),
      releasePointerCapture: (id: number) => captured.delete(id),
    },
    orbit: { zoomBy: (ratio: number) => zooms.push(ratio) },
    projection: null,
  } as unknown as ConstructorParameters<typeof WorldInteraction>[0]);
  const touch = (pointerId: number, clientX: number, type = "pointerdown") =>
    ({ pointerType: "touch", pointerId, clientX, clientY: 0, button: 0, type }) as PointerEvent;

  Object.defineProperty(globalThis, "document", { configurable: true, value: { pointerLockElement: null } });
  try {
    interaction.pointerDown(touch(1, 0));
    interaction.pointerDown(touch(2, 100));
    interaction.pointerDown(touch(3, 200));
    interaction.pointerEnd(touch(3, 200, "pointerup"));
    interaction.pointerMove(touch(2, 150, "pointermove"));
    expect(zooms).toEqual([1.5]);
    interaction.pointerEnd(touch(2, 150, "pointerup"));
    interaction.pointerMove(touch(1, 20, "pointermove"));
    expect(captured.size).toBe(0);
    expect(zooms).toEqual([1.5]);
  } finally {
    if (documentBefore) Object.defineProperty(globalThis, "document", documentBefore);
    else Reflect.deleteProperty(globalThis, "document");
  }
});
