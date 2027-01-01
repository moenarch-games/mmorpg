import { afterAll, beforeAll, describe, expect, test } from "bun:test";
import { createCharacterPreview, PREVIEW_CHARACTER } from "../src/character-selection";
import { loadCreatedCharacters, ROSTER_KEY, saveCreatedCharacters } from "../src/character-roster";
import { TICK_HZ } from "../src/replication";
import { wasm } from "../src/wasm";
import { committedZone, startZones } from "../src/world/character-picker";
import { createLocalWorld } from "../src/world/local-world";
import { chosenStartZone, openedCharacter, pageAddress } from "../src/world/start-zone";
import { entitiesOf } from "./support/snapshots";
import { MemoryLocks, MemoryStorage, testCharacters } from "./support/local-characters";

// Where a page's local world starts (#2117).
describe("the start zone of a page", () => {
  test("is named by ?start=, and Greyhaven without it or with an unknown name", () => {
    const zones = startZones();
    expect(zones.map(({ name, zone, title, areaName }) => ({ name, zone, title, areaName }))).toEqual([
      { name: "greyhaven", zone: 1, title: "Greyhaven Vale", areaName: "Greyhaven Outpost" },
      { name: "isendale", zone: 2, title: "Isendale", areaName: zones[1]!.areaName },
    ]);
    expect(chosenStartZone(zones, "").name).toBe("greyhaven");
    expect(chosenStartZone(zones, "?debug&start=isendale").zone).toBe(2);
    expect(chosenStartZone(zones, "?start=nowhere").zone).toBe(1);
  });

  test("changes with the page's address, which keeps its other parameters", () => {
    const [greyhaven, isendale] = startZones();
    const there = pageAddress("https://example.test/game/?debug=1", isendale!, "local-2");
    expect(there).toBe("https://example.test/game/?debug=1&start=isendale&character=local-2");
    expect(openedCharacter(new URL(there).search)).toBe("local-2");
    expect(pageAddress(there, greyhaven!, "local-1")).toBe("https://example.test/game/?debug=1&character=local-1");
  });

  test("is kept with a created character, and a roster from before the choice still loads", () => {
    const storage = new MemoryStorage();
    const alina = createCharacterPreview({ name: "Alina", sex: "female", classId: "ranger", start: "isendale" }, [PREVIEW_CHARACTER]);
    saveCreatedCharacters(storage, [alina]);
    expect(loadCreatedCharacters(storage)).toEqual([alina]);
    const before = { id: "local-1", name: "Alina", classId: "ranger", sex: "female" };
    storage.setItem(ROSTER_KEY, JSON.stringify({ schemaVersion: 1, characters: [before] }));
    expect(loadCreatedCharacters(storage)[0]).not.toHaveProperty("start");
    storage.setItem(ROSTER_KEY, JSON.stringify({ schemaVersion: 1, characters: [{ ...before, start: 2 }] }));
    expect(() => loadCreatedCharacters(storage)).toThrow("invalid character");
  });
});

describe("a local world started in Isendale", () => {
  beforeAll(() => { wasm.presentZone(2); });
  // The test process shares one module, which presents Greyhaven everywhere else.
  afterAll(() => { wasm.presentZone(1); });

  test("resumes there after a reload, beside the untouched saved world of Greyhaven", async () => {
    const storage = new MemoryStorage();
    const greyhaven = btoa("Greyhaven's saved world");
    storage.setItem("mmorpg.local-world.v1", greyhaven);
    const characters = testCharacters(storage);
    const world = createLocalWorld(wasm, characters, undefined, 2);
    const first = world.source;
    await first.join({ id: "local-1", classId: "warden", sex: "female" });
    expect(first.worldNotice).toBeNull();
    const entered = first.latestProjection()!;
    expect(entered.zoneId).toBe(2);
    const place = (projection: typeof entered) => entitiesOf(projection).find((unit) => unit.kind === "player" && unit.entityId === projection.viewerId)!.position;
    const start = place(entered);
    expect(world.scenery.areaAt(start[0], start[2])?.name).toBe(startZones()[1]!.areaName);
    first.sendCommand({ kind: "move", forward: 1, strafe: 0, facing: 0 });
    for (let tick = 0; tick < TICK_HZ; tick += 1) { first.advance(1 / TICK_HZ); }
    for (let tick = 0; tick < TICK_HZ; tick += 1) { first.advance(1 / TICK_HZ); }
    const moved = place(first.latestProjection()!);
    expect(moved).not.toEqual(start);
    first.persist();
    first.leave();
    expect(committedZone(characters, "local-1")).toBe(2);

    const reloaded = createLocalWorld(wasm, testCharacters(storage, new MemoryLocks()), undefined, 2).source;
    await reloaded.join({ id: "local-1", classId: "warden", sex: "female" });
    expect(reloaded.worldNotice).toBeNull();
    expect(reloaded.latestProjection()!.zoneId).toBe(2);
    expect(place(reloaded.latestProjection()!)).toEqual(moved);
    reloaded.leave();
    expect(storage.getItem("mmorpg.local-world.v1")).toBe(greyhaven);
  });
});
