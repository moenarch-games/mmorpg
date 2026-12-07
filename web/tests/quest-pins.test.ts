import { describe, expect, test } from "bun:test";
import type { QuestSheet } from "../src/replication";
import { QUEST_PINS_KEY, TrackedQuests } from "../src/world/units/quest-pins";

function sheet(entries: [number, number[]][]): QuestSheet {
  return { completed: [], entries: entries.map(([quest, progress]) => ({ quest, progress })), markers: [] };
}

function memoryStorage(): Pick<Storage, "getItem" | "setItem"> & { items: Map<string, string> } {
  const items = new Map<string, string>();
  return { items, getItem: (key) => items.get(key) ?? null, setItem: (key, value) => void items.set(key, value) };
}

const headings = (tracked: TrackedQuests, received: QuestSheet) =>
  tracked.rows(received).filter((row) => row.objective === null).map((row) => row.quest);

describe("tracked quests (#1648)", () => {
  test("three pins in the chosen order, a refused fourth, untracking and hand-in", () => {
    const storage = memoryStorage();
    const tracked = new TrackedQuests(() => storage);
    tracked.select("local", "local-a");
    const active = sheet([[1, [0, 0, 0]], [2, [0, 0, 0]], [3, [0, 0, 0]], [4, [0, 0, 0]]]);
    for (const quest of [3, 1, 4]) { tracked.toggle(quest); }
    expect(headings(tracked, active)).toEqual([3, 1, 4]);
    expect(tracked.label(2)).toBe("Track");
    tracked.toggle(2);
    expect(tracked.notice).toContain("up to 3 quests");
    expect(tracked.tracked).toEqual([3, 1, 4]);
    tracked.toggle(1);
    expect(tracked.label(1)).toBe("Track");
    expect(tracked.notice).toBe("");
    tracked.toggle(2);
    expect(headings(tracked, active)).toEqual([3, 4, 2]);
    // Re-tracking quest 1 later puts it last; nothing reorders itself.
    tracked.toggle(4);
    tracked.toggle(1);
    expect(tracked.tracked).toEqual([3, 2, 1]);
    // Quest 1 complete: its heading says where to hand it in and its done objectives leave the HUD.
    const done = sheet([[1, [1, 3, 0]], [2, [0, 0, 0]], [3, [0, 0, 0]], [4, [0, 0, 0]]]);
    const rows = tracked.rows(done).filter((row) => row.quest === 1);
    expect(rows).toHaveLength(1);
    expect(rows[0]!.text).toStartWith("The Wolfrun Cart — return to ");
    expect(rows[0]!.done).toBe(true);
    // Halfway: only the unfinished objective shows.
    const half = sheet([[1, [1, 0, 0]], [2, [0, 0, 0]], [3, [0, 0, 0]]]);
    expect(tracked.rows(half).filter((row) => row.quest === 1).map((row) => row.text))
      .toEqual(["The Wolfrun Cart", "  · Supply Sack: 0/3"]);
    // Handed in: the pin goes and no other quest takes its place.
    tracked.observe(sheet([[2, [0, 0, 0]], [3, [0, 0, 0]], [4, [0, 0, 0]]]));
    expect(tracked.tracked).toEqual([3, 2]);
  });

  test("pins reload per character and world without mixing", () => {
    const storage = memoryStorage();
    const first = new TrackedQuests(() => storage);
    first.select("local", "local-a");
    first.toggle(2);
    first.toggle(1);
    first.select("local", "local-b");
    expect(first.tracked).toEqual([]);
    first.toggle(4);
    first.select("online/127.0.0.1:4433", "local-a");
    expect(first.tracked).toEqual([]);
    expect(storage.items.has(QUEST_PINS_KEY)).toBe(true);
    // A reload reads them back.
    const reloaded = new TrackedQuests(() => storage);
    reloaded.select("local", "local-a");
    expect(reloaded.tracked).toEqual([2, 1]);
    reloaded.select("local", "local-b");
    expect(reloaded.tracked).toEqual([4]);
  });
});
