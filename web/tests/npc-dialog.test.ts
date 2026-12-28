import { expect, test } from "bun:test";
import { wasm } from "../src/wasm";
import { decodeCatalog } from "../src/world/catalog";
import { WorldInteraction } from "../src/world/world-interaction";
import { HEALTHY_VIEWER, pageView, playerEntity, testSnapshot } from "./support/snapshots";

test("the first Interact press opens the dialog of an NPC who only awaits a decision (#2034)", () => {
  const catalog = decodeCatalog(wasm.catalog());
  const [cobb] = [...catalog.npcs].find(([, npc]) => npc.name === "Cobb the Digger")!;
  expect([...catalog.quests.values()].some((quest) => quest.giver === cobb || quest.ender === cobb)).toBe(false);
  const far = 900_000;
  const see = (acknowledgedSequence: number, target: { kind: "npc"; id: number } | null) => pageView(testSnapshot({
    zoneId: 1, contentRevision: 5n, tick: 1n, acknowledgedSequence, viewerId: 1, viewer: { ...HEALTHY_VIEWER, target },
    entities: [playerEntity(1, [far, 90, far]), { ...playerEntity(cobb, [far + 150, 90, far]), kind: "npc" as const }],
  }));
  const page = Object.getOwnPropertyDescriptor(globalThis, "document");
  Object.defineProperty(globalThis, "document", { configurable: true, value: { pointerLockElement: null } });
  let opened = 0;
  const projection = see(0, null);
  const interaction = new WorldInteraction({
    projection, catalog, arena: false, panelOpen: false, units: undefined, seconds: 0, canvas: { dataset: {} },
    vendor: { open: false, toggle() {} },
    quests: { dialogOpen: false, toggleDialog() { opened += 1; }, state: { sheet: null } },
    queue(intent: (at: typeof projection) => unknown, onSent?: (sequence: number) => void) {
      expect(intent(projection)).toEqual({ kind: "select-target", target: { kind: "npc", id: cobb } });
      onSent?.(1);
    },
  } as unknown as ConstructorParameters<typeof WorldInteraction>[0]);
  try {
    interaction.interact();
    expect(opened).toBe(0);
    interaction.observe(see(1, { kind: "npc", id: cobb }), catalog);
    expect(opened).toBe(1);
  } finally {
    if (page) { Object.defineProperty(globalThis, "document", page); } else { Reflect.deleteProperty(globalThis, "document"); }
  }
});
