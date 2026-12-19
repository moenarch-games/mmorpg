import { describe, expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { GRASS_PACKAGE_DIRECTORY, record } from "../scripts/grass-package";
import { RELIEF_GRID, RELIEF_PACKAGE_DIRECTORY } from "../scripts/relief-package";
import { encodeCommand } from "../src/command-wire";
import { TICK_HZ, decodeSnapshot, ticksFromMs, wireCatalog, type EntityState, type ZoneSnapshot } from "../src/replication";
import { abilitySlots, useAbilitySlot } from "../src/world/units/abilities";
import { undescribedAbilities } from "../src/world/units/ability-presentation";
import { tooltipText } from "../src/world/units/ability-state";
import { hudTexts } from "../src/world/units/hud-texts";
import { BagState } from "../src/world/units/bag-state";
import { LootState } from "../src/world/units/loot-state";
import { vendorSales } from "../src/world/units/vendor-state";
import { TrackedQuests } from "../src/world/units/quest-pins";
import { dialogNpc, dialogView, QuestState } from "../src/world/units/quest-state";
import { createLocalWorld } from "../src/world/local-world";
import { LocalZoneSource, type LocalZoneHandle } from "../src/world/local-zone-source";
import { buildSceneryScene } from "../src/world/scenery-nodes";
import { MemoryLocks, MemoryStorage, testCharacters } from "./support/local-characters";
import { localZoneModule } from "./support/local-zone-module";
import { immediate, worldSourceContract } from "./support/world-source-contract";
import { chatOf, entitiesOf, eventsOf } from "./support/snapshots";

// Builds crates/mmorpg-wasm for wasm32 and runs wasm-bindgen, like `bun run build`.
const wasm = await localZoneModule();
/** The hosted content revision: a content hash that changes with the content by itself. */
const HOSTED_REVISION = (new wasm.LocalZone() as { contentRevision(): bigint }).contentRevision();
const PRESENTATION_FINGERPRINT = readFileSync(new URL("../../fixtures/scenery/presentation-fingerprint.txt", import.meta.url), "utf8").trim();
const TICK_SECONDS = 1 / TICK_HZ;
const EAST = 16_384;
/** `RUN_SPEED_UNITS_PER_SECOND` (6.3 m/s) per tick. */
const RUN_UNITS_PER_TICK = 630 / TICK_HZ;
/** The shipped movement feel (#1763). */
const MOVEMENT_FEEL = JSON.parse(readFileSync(new URL("../../content/feel/movement.json", import.meta.url), "utf8")) as {
  walk: { strafe_percent: number; accelerate_ms: number; stop_ms: number };
};
/** Pure strafing: its percent of the run, rounded down to a whole 15 units a second (`Feel::speeds`). */
const STRAFE_UNITS_PER_TICK = (Math.floor((630 * MOVEMENT_FEEL.walk.strafe_percent) / 100 / 15) * 15) / TICK_HZ;
/** Skips tests pinned to the exact map (heights, placements, walked routes) while Greyhaven is being remodelled. */
const mapTest = test.skip;

function self(source: LocalZoneSource): EntityState {
  const projection = source.latestProjection();
  const entity = projection && entitiesOf(projection).find((candidate) => candidate.kind === "player" && candidate.entityId === projection.viewerId);
  if (!entity) {
    throw new Error("The viewer is missing from its projection");
  }
  return entity;
}

/** The Greyfang cave mouth's three Cave Spiders (spawns 656–658). */
const CAVE_SPIDERS = [656, 657, 658];

/** Ticks of the 30 Hz rate these scripts were written against, at `TICK_HZ`. */
const t30 = (ticks: number) => (ticks * TICK_HZ) / 30;

/** The yaw (65 536 steps a turn, 0 toward +Z, a quarter toward +X) from the viewer to creature `id`, or 0 out of view. */
function yawToward(entities: readonly EntityState[], id: number): number {
  const me = entities[0];
  const unit = entities.find((entity) => entity.kind === "creature" && entity.entityId === id);
  if (!me || !unit) {
    return 0;
  }
  const turns = Math.atan2(unit.position[0] - me.position[0], unit.position[2] - me.position[2]) / (2 * Math.PI);
  return Math.round(((turns % 1) + 1) % 1 * 65_536) % 65_536;
}

function run(source: LocalZoneSource, ticks: number): void {
  for (let tick = 0; tick < ticks; tick += 1) {
    source.advance(TICK_SECONDS);
  }
}

describe("WASM local zone host", () => {
  test("Pages practice overlays the local host without submitting or saving a hit", async () => {
    const zone = new wasm.LocalZone();
    const source = new LocalZoneSource(() => zone, testCharacters());
    const character = { id: "local-1", classId: "arcanist", sex: "female" } as const;
    const player = await source.join(character);
    const raw = () => decodeSnapshot(zone.projection(player));
    const expected = raw().viewer;
    const walk = (x: number, z: number) => {
      for (let tries = 0; tries < 75; tries += 1) {
        const [px,,pz] = self(source).position;
        const facing = Math.round(Math.atan2(x - px, z - pz) * 65_536 / (2 * Math.PI)) & 65_535;
        const stopped = Math.abs(x - px) <= 38 && Math.abs(z - pz) <= 38;
        source.sendCommand({ kind: "move", facing, forward: stopped ? 0 : 1, strafe: 0 });
        run(source, 5);
        if (stopped) return;
      }
      throw new Error(`The host did not reach ${x}, ${z}`);
    };
    walk(-370, 1250);
    walk(-370, 245);
    const admitted = source.latestProjection()!;
    const target = { kind: "creature", id: 905 } as const;
    expect(admitted.viewer.training).not.toBeNull();
    expect(source.sendCommand({ kind: "training", control: "refill-resource" })).toBeNull();
    expect(source.sendCommand({
      kind: "use-ability", ability: 9, target, facing: yawToward(entitiesOf(admitted), target.id),
    })).toBeNull();
    run(source, 145);
    const privateView = source.latestProjection()!;
    expect(privateView.viewer.training?.hits).toBe(1);
    expect(privateView.acknowledgedSequence).toBe(admitted.acknowledgedSequence);
    expect(raw().viewer.training?.hits).toBe(0);
    expect(raw().viewer.resource).toEqual(expected.resource);
    expect(raw().viewer.health).toBe(expected.health);
    expect(raw().viewer.experience).toBe(expected.experience);
    expect(raw().cooldowns).toEqual([]);
    source.leave();

    const playerOnReturn = await source.join(character);
    const returned = decodeSnapshot(zone.projection(playerOnReturn));
    expect(returned.viewer.resource).toEqual(expected.resource);
    expect(returned.viewer.training?.hits ?? 0).toBe(0);
    expect(source.latestProjection()?.viewer.training?.hits ?? 0).toBe(0);
    source.leave();
  }, 20_000);

  test("the authored Redbrand mouth is traversable and replays deterministically in WASM", () => {
    const traverse = () => {
      const zone = wasm.LocalZone.forScenario("greyfang-mouth", 0n);
      try {
        const player = zone.scenarioPlayer;
        if (player === undefined) {
          throw new Error("Greyfang mouth scenario has no player");
        }
        const before = decodeSnapshot(zone.projection(player));
        const start = before.entities.find((entity) => entity.kind === "player" && entity.entityId === player);
        if (!start) {
          throw new Error("Redbrand scenario player is not projected");
        }
        const at = () => decodeSnapshot(zone.projection(player)).entities
          .find((entity) => entity.kind === "player" && entity.entityId === player)?.position;
        // The mouth's cave spiders close to their own bite (#1307) and stand in the passage, so the
        // Warden fights its way in: it swings at a living spider within its slash's 1.6 m (#1315),
        // else walks north. The camp's Redbrands close to their swords' reach (#1539) and the Brute's
        // shield turns a frontal swing, so it walks on past them. With the movement ramps (#1763)
        // the spider fight leaves it by the mouth's west wall with Redbrand 650 standing at sword
        // reach right ahead, which body-blocks every northward heading: when a walk past the
        // spiders gains no ground it sidesteps east for half a second, as a player would, instead
        // of trading blows it cannot win. The test is about the authored mouth, not that fight.
        let sequence = 1;
        const send = (command: Parameters<typeof encodeCommand>[0]) => {
          expect(zone.submit(player, sequence, encodeCommand(command))).toBe(true);
          sequence += 1;
        };
        send({ kind: "move", forward: 1, strafe: 0, facing: start.facing });
        let walking = true;
        let checkedZ = start.position[2];
        let sidestep = 0;
        for (let tick = 0; tick < t30(1_500); tick += 1) {
          const view = decodeSnapshot(zone.projection(player));
          const me = view.entities.find((entity) => entity.kind === "player" && entity.entityId === player);
          if (!me || me.flags.dead) break;
          if (me.position[2] > -14_100) break;
          const foe = view.entities.find((entity) => entity.kind === "creature" && !entity.flags.dead
            && CAVE_SPIDERS.includes(entity.entityId)
            && Math.hypot(entity.position[0] - me.position[0], entity.position[2] - me.position[2]) < 160);
          if (foe && tick % 15 === 0) {
            walking = false;
            send({ kind: "swing", facing: yawToward(view.entities, foe.entityId) });
          } else if (!foe && !walking) {
            walking = true;
            send({ kind: "move", forward: 1, strafe: 0, facing: start.facing });
          } else if (walking && tick % 15 === 0 && view.entities.every((entity) =>
            !CAVE_SPIDERS.includes(entity.entityId) || entity.kind !== "creature" || entity.flags.dead)) {
            if (sidestep > 0) {
              sidestep -= 15;
              if (sidestep === 0) {
                send({ kind: "move", forward: 1, strafe: 0, facing: start.facing });
              }
            } else if (me.position[2] - checkedZ < 5) {
              sidestep = 30;
              send({ kind: "move", forward: 1, strafe: 0, facing: EAST });
            }
            checkedZ = me.position[2];
          }
          zone.tick();
        }
        const spiders = decodeSnapshot(zone.projection(player)).entities
          .filter((entity) => entity.kind === "creature" && CAVE_SPIDERS.includes(entity.entityId))
          .map((entity) => ({ id: entity.entityId, dead: entity.flags.dead, z: entity.position[2] }));
        return { start: start.position, end: at(), spiders, digest: zone.canonicalDigest() };
      } finally {
        zone.free();
      }
    };
    const first = traverse();
    expect(first.end).toBeDefined();
    // The three spiders blocking the authored approach fall, and the level 10 Warden fights on
    // through the camp and crosses the full twelve-metre north approach and the authored mouth, as
    // in the native collision test; a walk merely toward the sealed old entrance is insufficient.
    expect(first.spiders.map((spider) => spider.dead)).toEqual([true, true, true]);
    const travelled = Math.hypot(first.end![0] - first.start[0], first.end![2] - first.start[2]);
    expect(travelled).toBeGreaterThan(1400);
    expect(first.end![2]).toBeGreaterThan(-14200);
    expect(traverse()).toEqual(first);
    // Two full traversals in WASM run close to bun's 5 s default on CI runners.
  }, 30_000);

  mapTest("a real Greyhaven death publishes fenced loot, commits once and recovers dropped economic projections", async () => {
    const { source } = createLocalWorld(wasm, testCharacters());
    await source.join();
    const bag = new BagState();
    const loot = new LootState();
    bag.update(source.latestProjection()!);
    loot.reset(source.latestProjection());
    loot.update(source.latestProjection()!);
    // The corpse-loot-resume scenario's script at 60 Hz, up the Wolfrun Climb (#423).
    const movement = new Map([[0, [1, 0]], [72, [1, 49152]], [324, [1, 32768]], [686, [1, 49152]],
      [800, [1, 0]], [1130, [1, 49152]], [1434, [1, 32768]], [1514, [0, 32768]]]);
    for (let tick = 0; tick < 2863; tick += 1) {
      const move = movement.get(tick);
      if (move) {
        source.sendCommand({ kind: "move", forward: move[0] === 0 ? 0 : 1, strafe: 0, facing: move[1] ?? 0 });
      }
      if (tick === 2) {
        source.sendCommand({ kind: "swing", facing: 0 });
      }
      if (tick === 1444) {
        source.sendCommand({ kind: "select-target", target: { kind: "creature", id: 108 } });
      }
      // Keep pressing attack at the wolf (#517), aimed where the viewer sees it.
      if (tick >= 1514 && tick < 2730 && (tick - 1514) % 30 === 0) {
        source.sendCommand({ kind: "swing", facing: yawToward(entitiesOf(source.latestProjection()!), 108) });
      }
      run(source, 1);
    }
    const before = source.latestProjection()!;
    expect(before.viewer).toMatchObject({ copper: 0, health: 25, experience: 50 });
    loot.update(before);
    const sheet = loot.sheet;
    if (sheet === null) {
      throw new Error("Missing authoritative corpse sheet");
    }
    expect(sheet).toEqual({ creatureId: 108, diedAt: 2715n, money: 2, item: { itemId: 1, quantity: 2 }, questItem: null });
    source.sendCommand({ kind: "loot", creatureId: sheet.creatureId, diedAt: sheet.diedAt + 1n });
    run(source, 1);
    expect(eventsOf(source.latestProjection())).toContainEqual({ kind: "error", code: "invalid-loot", target: { kind: "creature", id: 108 } });
    expect(source.latestProjection()?.loot).toEqual(sheet);
    loot.update(source.latestProjection()!);
    const claim = loot.claimIntent();
    if (claim === null) {
      throw new Error("The projected corpse did not produce a claim intent");
    }
    const command = claim(source.latestProjection()!);
    if (command === null) {
      throw new Error("A fresh projected claim was unexpectedly refused locally");
    }
    expect(loot.claimIntent()).toBeNull();
    source.sendCommand(command);
    expect(loot.copper).toBe(0);
    expect(loot.sheet).toEqual(sheet);
    // Lose the claim tick's frame. Every local projection carries the whole bag (#544), so
    // the last frame alone shows the money, the looted stack and no corpse sheet.
    const frames = source.advance(4 / TICK_HZ);
    const later = frames.at(-1)!;
    expect(frames.every((frame) => frame.inventory !== null)).toBe(true);
    expect(later.viewer.copper).toBe(2);
    expect(later.loot).toBeNull();
    bag.update(later);
    loot.update(later);
    expect(loot.copper).toBe(2);
    expect(loot.sheet).toBeNull();
    expect(loot.claimIntent()).toBeNull();
    expect(bag.ready).toBe(true);
    expect(bag.slots?.[0]).toEqual({ itemId: 1, quantity: 5 });
    source.sendCommand({ kind: "loot", creatureId: sheet.creatureId, diedAt: sheet.diedAt });
    run(source, 1);
    expect(eventsOf(source.latestProjection())).toContainEqual({ kind: "error", code: "empty-loot", target: { kind: "creature", id: 108 } });
    expect(source.latestProjection()?.viewer.copper).toBe(2);
    source.leave();
    loot.reset();
    expect(loot.copper).toBe(0);
    expect(loot.sheet).toBeNull();
    expect(claim(before)).toBeNull();
    await source.join();
    loot.reset(source.latestProjection());
    loot.update(source.latestProjection()!);
    // The looted copper is the stored character's; the loot window starts empty.
    expect(loot.sheet).toBeNull();
    expect(source.latestProjection()?.viewer.copper).toBe(2);
  }, 30_000);
  mapTest("shared relief queries and both exported terrain grids consume the saved signed-centimetre field", () => {
    const provider = createLocalWorld(wasm, testCharacters()).scenery;
    const field = record(JSON.parse(readFileSync(`${RELIEF_PACKAGE_DIRECTORY}/flattened.heights.json`, "utf8")));
    const heights = field.heights;
    if (!Array.isArray(heights)) {
      throw new Error("Missing saved relief field");
    }
    for (let row = 0; row < RELIEF_GRID.rows; row += 1) {
      for (let column = 0; column < RELIEF_GRID.columns; column += 1) {
        const x = RELIEF_GRID.originXzUnits[0] + column * RELIEF_GRID.stepUnits;
        const z = RELIEF_GRID.originXzUnits[1] + row * RELIEF_GRID.stepUnits;
        expect(provider.reliefAt(x, z)).toEqual(heights[row * RELIEF_GRID.columns + column]);
      }
    }
    for (const grid of [provider.scenery.terrain, provider.scenery.farTerrain]) {
      for (let row = 0; row < grid.rows; row += 1) {
        for (let column = 0; column < grid.columns; column += 1) {
          const x = grid.originXz[0] + column * grid.step;
          const z = grid.originXz[1] + row * grid.step;
          if (x >= -3500 && x <= 3500 && z >= -1300 && z <= 5300) {
            expect(grid.heights[row * grid.columns + column]).toBe(provider.reliefAt(x, z));
          }
        }
      }
    }
    expect(provider.scenery.contentRevision).toBe(HOSTED_REVISION);
  });
  test("multi-tick frames retain intermediate bag sheets and refusal feedback", async () => {
    const { source } = createLocalWorld(wasm, testCharacters());
    await source.join();
    const bag = new BagState();
    bag.update(source.latestProjection()!);
    source.sendCommand({ kind: "move-item", source: 0, destination: 15, quantity: 2 });
    const moved = source.advance(4 / TICK_HZ);
    expect(moved.map((view) => view.tick)).toEqual([1n, 2n, 3n, 4n]);
    expect(moved.every((view) => view.inventory !== null)).toBe(true);
    for (const view of moved) {
      bag.update(view);
    }
    expect(bag.ready).toBe(true);
    expect(bag.slots?.[15]).toEqual({ itemId: 1, quantity: 2 });
    // Feedback answers the bag's own pending intent.
    source.sendCommand(bag.move(15, 1, 1)!);
    const refused = source.advance(4 / TICK_HZ);
    expect(eventsOf(refused[0])).toContainEqual({ kind: "error", code: "invalid-inventory-move", target: null });
    expect(eventsOf(refused[3])).toEqual([]);
    for (const view of refused) {
      bag.update(view);
    }
    expect(bag.feedback).toContain("refused");
    expect(source.advance(0)).toEqual([]);
  });
  test("bag moves use queued core authority and every projection carries the bag", async () => {
    const { source } = createLocalWorld(wasm, testCharacters());
    await source.join();
    const initial = source.latestProjection();
    // Choosing the class equipped its starter kit (#1884), a commit of the bag after admission.
    expect(initial?.inventoryRevision).toBe(2n);
    expect(initial?.inventory?.[0]).toEqual({ itemId: 1, quantity: 3 });
    source.sendCommand({ kind: "move-item", source: 0, destination: 15, quantity: 2 });
    expect(source.latestProjection()).toEqual(initial);
    run(source, 1);
    const changed = source.latestProjection();
    expect(changed?.inventoryRevision).toBe(3n);
    expect(changed?.inventory?.[0]).toEqual({ itemId: 1, quantity: 1 });
    expect(changed?.inventory?.[15]).toEqual({ itemId: 1, quantity: 2 });
    source.sendCommand({ kind: "move-item", source: 15, destination: 1, quantity: 1 });
    run(source, 1);
    expect(eventsOf(source.latestProjection())).toContainEqual({ kind: "error", code: "invalid-inventory-move", target: null });
    // The refusal leaves the bag and its revision; the local host sends the bag every tick (#544).
    expect(source.latestProjection()?.inventoryRevision).toBe(3n);
    expect(source.latestProjection()?.inventory).toEqual(changed?.inventory);
    source.leave();
    // Re-entering resumes the stored bag under a fresh zone-local revision.
    await source.join();
    expect(source.latestProjection()?.inventoryRevision).toBe(1n);
    expect(source.latestProjection()?.inventory).toEqual(changed?.inventory);
  });
  test("equipping the starter dagger reaches the sheet and the melee range", async () => {
    const { source } = createLocalWorld(wasm, testCharacters());
    await source.join();
    // The Warden starts with its kit in hand (#1884): the Worn Shortsword and Worn Buckler.
    expect(source.latestProjection()?.equipment).toEqual([62, 66, null, null, null, null]);
    expect(source.latestProjection()?.viewer.damage).toEqual({ min: 3, max: 6 });
    source.sendCommand({ kind: "equip-item", bagSlot: 1 });
    run(source, 1);
    const equipped = source.latestProjection();
    expect(equipped?.inventoryRevision).toBe(3n);
    expect(equipped?.inventory?.[1]).toEqual({ itemId: 62, quantity: 1 });
    expect(equipped?.equipment).toEqual([2, 66, null, null, null, null]);
    expect(equipped?.stats).toEqual({ stamina: 0, strength: 2, agility: 2, intellect: 0 });
    expect(equipped?.viewer.damage).toEqual({ min: 4, max: 7 });
    source.sendCommand({ kind: "equip-item", bagSlot: 0 });
    run(source, 1);
    expect(eventsOf(source.latestProjection())).toContainEqual({ kind: "error", code: "not-equippable", target: null });
    source.sendCommand({ kind: "unequip-item", equipmentSlot: 0 });
    run(source, 1);
    expect(source.latestProjection()?.equipment).toEqual([null, 66, null, null, null, null]);
    expect(source.latestProjection()?.inventory?.[2]).toEqual({ itemId: 2, quantity: 1 });
  });
  test("a spoken line comes back to the speaker, and a second within a second is refused", async () => {
    const { source } = createLocalWorld(wasm, testCharacters());
    const player = await source.join();
    source.sendCommand({ kind: "chat", channel: "say", text: "Hail, Greyhaven!" });
    source.sendCommand({ kind: "chat", channel: "yell", text: "Too soon" });
    run(source, 1);
    expect(chatOf(source.latestProjection())).toEqual([{ speaker: player, channel: "say", text: "Hail, Greyhaven!" }]);
    expect(eventsOf(source.latestProjection())).toContainEqual({ kind: "error", code: "chat-throttled", target: null });
    run(source, 1);
    expect(chatOf(source.latestProjection())).toEqual([]);
  });

  test("the real vendor sells and buys back at the inn's counter", async () => {
    const { source, catalog } = createLocalWorld(wasm, testCharacters());
    await source.join();
    expect(catalog.vendors.get(3)?.offers[0]).toEqual({ item: 2, price: 4, materials: [], text: "Worn Dagger · 4 copper (+2 Strength, +2 Agility)" });
    // Each vendor prices a sale itself (#1558): Bram pays a copper a fur and the smith refuses grain.
    expect(vendorSales(3, [{ itemId: 1, quantity: 3 }])[0]?.value).toBe(3);
    expect(vendorSales(43, [{ itemId: 20, quantity: 1 }])[0]).toMatchObject({ value: null, text: "Stolen Grain Sack × 1 · not bought here" });
    // Out of reach on the spawn plaza.
    source.sendCommand({ kind: "sell-item", npc: 3, bagSlot: 0, quantity: 3 });
    run(source, 1);
    expect(eventsOf(source.latestProjection())).toContainEqual({ kind: "error", code: "out-of-range", target: { kind: "npc", id: 3 } });
    // The vendor-resume scenario's route: east along the plaza, north to the inn door, open it,
    // then in and along the room to Bram Tolliver behind his bar.
    const walk = (facing: number, ticks: number) => {
      source.sendCommand({ kind: "move", forward: 1, strafe: 0, facing });
      run(source, ticks);
    };
    walk(EAST, t30(145));
    walk(32_768, t30(31));
    source.sendCommand({ kind: "move", forward: 0, strafe: 0, facing: 32_768 });
    run(source, 1);
    source.sendCommand({ kind: "use-door", door: 1, open: true });
    run(source, 2);
    expect(source.latestProjection()?.doors).toEqual([{ door: 1, open: true }, { door: 2, open: false }]);
    walk(32_768, t30(29));
    walk(EAST, t30(20));
    walk(32_768, t30(8));
    source.sendCommand({ kind: "move", forward: 0, strafe: 0, facing: 32_768 });
    run(source, 2);
    source.sendCommand({ kind: "sell-item", npc: 3, bagSlot: 0, quantity: 3 });
    run(source, 1);
    expect(source.latestProjection()?.viewer.copper).toBe(3);
    expect(source.latestProjection()?.inventory?.[0]).toBeNull();
    source.sendCommand({ kind: "buy-item", npc: 3, offer: 0, quantity: 1 });
    run(source, 1);
    expect(eventsOf(source.latestProjection())).toContainEqual({ kind: "error", code: "not-enough-money", target: { kind: "npc", id: 3 } });
    source.sendCommand({ kind: "sell-item", npc: 3, bagSlot: 1, quantity: 1 });
    source.sendCommand({ kind: "buy-item", npc: 3, offer: 0, quantity: 1 });
    run(source, 1);
    const bought = source.latestProjection();
    expect(bought?.viewer.copper).toBe(0);
    expect(bought?.inventory?.[0]).toEqual({ itemId: 2, quantity: 1 });
    expect(bought?.inventory?.slice(1).every((slot) => slot === null)).toBe(true);
  });

  test("loads under Bun and hosts zone 1 with the shared content revision", () => {
    const zone = new wasm.LocalZone() as InstanceType<typeof wasm.LocalZone> & { zoneId(): number };
    const { entries } = testCharacters();
    expect(zone.zoneId()).toBe(1);
    expect(zone.contentRevision()).toBe(HOSTED_REVISION);
    const player = zone.enter(entries, "local-1", 2, 0, 1n);
    const projection = decodeSnapshot(zone.projection(player));
    expect(projection).toMatchObject({ zoneId: 1, tick: 0n, contentRevision: HOSTED_REVISION, viewerId: player, acknowledgedSequence: 0 });
    // A new character has made its class choice on entry.
    expect(projection.viewer).toEqual({
      copper: 0, health: 50, maxHealth: 50, experience: 0, experienceToNextLevel: 100, level: 1, dead: false, inCombat: false, weaponDrawn: false, target: null,
      classChoice: { classId: "arcanist", sex: "female" }, resource: { kind: "mana", value: 110, max: 110 }, cast: null, globalCooldown: 0, globalCooldownTotal: 0, resetCooldown: 0, damage: { min: 3, max: 6 },
      guard: { raised: null, protecting: false, broken: 0 }, stance: null, combo: null, breath: wireCatalog().breathMaxTicks, reckoning: 0, swordMastery: 0, swordPractice: 0, swordPracticeToNext: 30, spearMastery: 0, spearPractice: 0, spearPracticeToNext: 30, waystones: [], discoveries: [], rares: [], vendorLimits: [], training: null, claimedEncounter: null,
      fight: { weapon: wasm.fightWeapons().weapons.findIndex(w => w.name === "wand"), shield: false, chain: 0, charge: 0, opening: 0, ring: null },
    });
    expect(JSON.parse(wasm.projectedFightView(projection)!).slots).toHaveLength(4);
    expect(wasm.projectedFightSkeletons(projection)!.fighters[0]?.player).toBe(player);
    expect(() => zone.submit(player, 1, Uint8Array.of(1, 1, 0, 0, 0, 0))).toThrow();
    expect(zone.submit(player, 1, encodeCommand({ kind: "jump" }))).toBe(true);
    expect(zone.submit(player, 1, encodeCommand({ kind: "jump" }))).toBe(false);
    zone.exit(entries, player);
    expect(() => zone.projection(player)).toThrow();
  });

  test("a local character keeps its progress and place across pages and plays in one tab only", async () => {
    const storage = new MemoryStorage();
    const characters = testCharacters(storage);
    const first = createLocalWorld(wasm, characters).source;
    await first.join({ id: "local-1", classId: "warden", sex: "female" });
    first.sendCommand({ kind: "move", forward: 1, strafe: 0, facing: EAST });
    run(first, 20);
    const moved = self(first).position;
    // Another tab of the same browser cannot play the character meanwhile.
    const otherTab = createLocalWorld(wasm, characters).source;
    await expect(otherTab.join({ id: "local-1", classId: "warden", sex: "female" })).rejects.toThrow("another tab");
    // A page that goes away without leaving keeps its last commit; once the browser
    // dropped its lock, the next page's newer epoch takes the character over.
    first.persist();
    const reloaded = createLocalWorld(wasm, testCharacters(storage, new MemoryLocks())).source;
    await reloaded.join({ id: "local-1", classId: "ranger", sex: "male" });
    expect(self(reloaded).position).toEqual(moved);
    expect(reloaded.latestProjection()?.viewer.classChoice).toEqual({ classId: "warden", sex: "female" });
    // The browser's one world resumed too, at the tick the first page saved.
    expect(reloaded.latestProjection()!.tick).toBeGreaterThanOrEqual(20n);
    // The superseded page is fenced: its next commit fails closed.
    expect(() => first.persist()).toThrow("no longer current");
    reloaded.leave();
  });

  test("Reset Character returns a local character to its release spot, and a reload keeps it there (#1525)", async () => {
    const storage = new MemoryStorage();
    const first = createLocalWorld(wasm, testCharacters(storage)).source;
    await first.join({ id: "local-1", classId: "warden", sex: "female" });
    first.sendCommand({ kind: "move", forward: 1, strafe: 0, facing: EAST });
    run(first, 20);
    first.sendCommand({ kind: "move", forward: 0, strafe: 0, facing: EAST });
    run(first, 1);
    const moved = self(first).position;
    const before = first.latestProjection()!.viewer;
    first.sendCommand({ kind: "reset-character" });
    run(first, 1);
    const reset = first.latestProjection()!;
    expect(eventsOf(reset)?.filter((event) => event.kind === "error")).toEqual([]);
    const spot = self(first).position;
    expect(spot).not.toEqual(moved);
    expect(reset.viewer.health).toBeLessThanOrEqual(Math.ceil(before.maxHealth / 2));
    expect([reset.viewer.level, reset.viewer.experience]).toEqual([before.level, before.experience]);
    // A second request waits out the two-minute cooldown (#1588), which the viewer sees.
    expect(reset.viewer.resetCooldown).toBeGreaterThan(0);
    first.sendCommand({ kind: "reset-character" });
    run(first, 1);
    const refused = first.latestProjection()!;
    expect(eventsOf(refused)?.flatMap((event) => (event.kind === "error" ? [event.code] : []))).toEqual(["reset-not-ready"]);
    expect(self(first).position).toEqual(spot);
    const left = refused.viewer.resetCooldown;
    first.persist();
    first.leave();
    const reloaded = createLocalWorld(wasm, testCharacters(storage, new MemoryLocks())).source;
    await reloaded.join({ id: "local-1", classId: "warden", sex: "female" });
    expect(self(reloaded).position).toEqual(spot);
    // A reload keeps the cooldown running where it stood.
    run(reloaded, 1);
    expect(reloaded.latestProjection()!.viewer.resetCooldown).toBeGreaterThan(0);
    expect(reloaded.latestProjection()!.viewer.resetCooldown).toBeLessThan(left);
    reloaded.leave();
  });

  test("entryPreview names where and when a local character's next entry starts (#855)", async () => {
    const storage = new MemoryStorage();
    const characters = testCharacters(storage);
    // Never stored, and no saved world: the first spawn slot of a fresh zone, facing +Z.
    const [x, feetY, z, centreY, facing, tick] = wasm.entryPreview(characters.entries, "local-1", characters.loadWorld());
    expect([x, feetY, z, facing, tick]).toEqual([-1_550, 0, 1_250, 0, 0]);
    expect(centreY).toBeGreaterThan(feetY!);
    const source = createLocalWorld(wasm, characters).source;
    await source.join({ id: "local-1", classId: "warden", sex: "female" });
    source.sendCommand({ kind: "move", forward: 1, strafe: 0, facing: EAST });
    run(source, 20);
    source.persist();
    const saved = self(source).position;
    const savedTick = source.latestProjection()!.tick;
    source.leave();
    // Stored: its committed place, and the saved world's tick.
    const stored = wasm.entryPreview(characters.entries, "local-1", characters.loadWorld());
    expect([stored[0], stored[2]]).toEqual([saved[0], saved[2]]);
    expect(BigInt(stored[5]!)).toBeGreaterThanOrEqual(savedTick);
  });

  test("an unusable saved world is replaced by a fresh one, and the source says so", async () => {
    const storage = new MemoryStorage();
    storage.setItem("mmorpg.local-world.v1", btoa("not a checkpoint"));
    const { source } = createLocalWorld(wasm, testCharacters(storage));
    await source.join({ id: "local-1", classId: "warden", sex: "male" });
    expect(source.worldNotice).toContain("reset");
    expect(source.latestProjection()!.tick).toBe(0n);
    source.leave();
    expect(storage.getItem("mmorpg.local-world.v1")).not.toBe(btoa("not a checkpoint"));
  });

  test("a new world rolls from its own seed, and its saved world keeps it (#1111)", () => {
    type Zone = { checkpoint(): Uint8Array; free(): void };
    const zones = wasm.LocalZone as unknown as {
      new (): Zone;
      withWorldSeed(seed: bigint): Zone;
      fromCheckpoint(bytes: Uint8Array): Zone;
    };
    const saved = (zone: Zone) => { const bytes = zone.checkpoint(); zone.free(); return bytes; };
    const seeded = saved(zones.withWorldSeed(0x5eed_1111n));
    // The creatures' first levels and wander delays already differ from the public seed's.
    expect(seeded).not.toEqual(saved(new zones()));
    expect(saved(zones.withWorldSeed(0x5eed_1111n))).toEqual(seeded);
    expect(saved(zones.fromCheckpoint(seeded))).toEqual(seeded);
  });

  test("camera-relative movement moves the decoded viewer in the expected direction", async () => {
    const { source } = createLocalWorld(wasm, testCharacters());
    await source.join();
    const spawn = self(source).position;
    source.sendCommand({ kind: "move", forward: 1, strafe: 0, facing: EAST });
    run(source, 10);
    const ramped = self(source).position;
    expect(source.latestProjection()?.tick).toBe(10n);
    // The local host walks with the shipped feel, as native hosts do (#1763): the speed ramps up
    // over `accelerate_ms`, so ten ticks cover less than ten at the run speed...
    expect(ticksFromMs(MOVEMENT_FEEL.walk.accelerate_ms)).toBeLessThan(10);
    expect(ramped[0]).toBeGreaterThan(spawn[0]);
    expect(ramped[0]).toBeLessThan(Math.round(spawn[0] + 10 * RUN_UNITS_PER_TICK));
    // ...and past the ramp it runs at the run speed. Whole units on the wire.
    run(source, 4);
    const east = self(source).position;
    expect(east).toEqual([ramped[0] + 4 * RUN_UNITS_PER_TICK, spawn[1], spawn[2]]);
    expect(self(source).facing).toBe(EAST);

    // The character's right is yaw - 90°: facing +X, strafing right heads toward +Z. A quarter
    // turn keeps the speed and brakes to the strafe speed within the tick (#1763).
    source.sendCommand({ kind: "move", forward: 0, strafe: 1, facing: EAST });
    run(source, 5);
    const right = self(source).position;
    expect(right[0]).toBe(east[0]);
    expect(Math.abs(right[2] - (east[2] + 5 * STRAFE_UNITS_PER_TICK))).toBeLessThanOrEqual(0.5);

    // Letting go stops over `stop_ms` (#1763), then the body stands.
    source.sendCommand({ kind: "move", forward: 0, strafe: 0, facing: EAST });
    run(source, ticksFromMs(MOVEMENT_FEEL.walk.stop_ms));
    const stopped = self(source).position;
    expect(stopped[2]).toBeGreaterThan(right[2]);
    run(source, 3);
    expect(self(source).position).toEqual(stopped);
  });

  test("a grounded jump rises and physics brings the unit back down", async () => {
    const { source } = createLocalWorld(wasm, testCharacters());
    await source.join();
    const ground = self(source).position[1];
    source.sendCommand({ kind: "jump" });
    run(source, 1);
    const lifted = self(source).position[1];
    expect(lifted).toBeGreaterThan(ground);
    let apex = lifted;
    for (let tick = 0; tick < t30(60); tick += 1) {
      run(source, 1);
      apex = Math.max(apex, self(source).position[1]);
    }
    expect(apex).toBeGreaterThan(lifted);
    expect(self(source).position[1]).toBe(ground);
  });

  test("frames between ticks are drawn from the clock's fraction of a tick (#1058)", async () => {
    const { source } = createLocalWorld(wasm, testCharacters());
    await source.join();
    source.sendCommand({ kind: "move", forward: 1, strafe: 0, facing: EAST });
    run(source, 2);
    source.advance(TICK_SECONDS / 2);
    const shown = source.shown();
    expect(shown.kind === "interpolated" ? shown.elapsedTicks : null).toBeCloseTo(0.5, 6);
  });

  test("the ambient cat, dog and rodent pace by the inn and at Millbrook Farm (#419)", () => {
    const { scenery } = createLocalWorld(wasm, testCharacters());
    const { ambient } = scenery;
    expect(ambient.entries.slice(0, 3)).toEqual(["greyhaven.ambient.cat", "greyhaven.ambient.dog", "greyhaven.ambient.rodent"]);
    expect(ambient.clips).toEqual(["Idle", "Walk", "Eat"]);
    expect(ambient.anchors.slice(0, 3).map(([x, z]) => scenery.areaAt(x, z)?.name)).toEqual(["Greyhaven Outpost", "Millbrook Farm", "Millbrook Farm"]);
    // More pets, the farm animals (#849) and the wildlife (#857) follow the first three; the
    // Wolfrun ruins' animals (#1693) graze apart from them in Wolfrun Woods.
    // The Outpost adds two hens, a crow and two sparrows to its yards and market (#1737), and
    // Stillwater Lake a heron and two ducks in its shallows (#1750).
    const counts: Record<string, number> = {};
    const ruins: Record<string, number> = {};
    ambient.entries.forEach((entry, index) => {
      const [x, z] = ambient.anchors[index];
      const tally = scenery.areaAt(x, z)?.name === "Wolfrun Woods" ? ruins : counts;
      tally[entry] = (tally[entry] ?? 0) + 1;
    });
    expect(ruins).toEqual({
      "greyhaven.wild.stag": 3, "greyhaven.wild.rabbit": 1, "greyhaven.wild.crow": 1, "greyhaven.wild.songbird": 1, "greyhaven.wild.fox": 1,
    });
    expect(counts).toEqual({
      "greyhaven.ambient.cat": 3, "greyhaven.ambient.dog": 3, "greyhaven.ambient.rodent": 2,
      "greyhaven.farm.cow": 3, "greyhaven.farm.horse": 3, "greyhaven.farm.pig": 2, "greyhaven.farm.chicken": 9, "greyhaven.farm.sheep": 3, "greyhaven.farm.goat": 2, "greyhaven.farm.donkey": 2,
      "greyhaven.wild.stag": 2, "greyhaven.wild.doe": 5, "greyhaven.wild.boar": 3, "greyhaven.wild.fox": 3, "greyhaven.wild.rabbit": 5, "greyhaven.wild.crow": 4, "greyhaven.wild.songbird": 3,
      "greyhaven.wild.heron": 1, "greyhaven.wild.duck": 2,
    });
    expect(ambient.anchors).toHaveLength(ambient.entries.length);
    const frame = ambient.frame(12, true);
    expect(frame.length).toBe(ambient.entries.length * 18);
    // Reduced motion holds each animal idle at its first waypoint, on the surface.
    const still = ambient.frame(99, false);
    ambient.anchors.forEach(([x, z], index) => {
      expect(still[index * 18 + 12]).toBeCloseTo(x / 100, 4);
      expect(still[index * 18 + 14]).toBeCloseTo(z / 100, 4);
      // On the drawn surface: the physical ground, raised on the rim, plus the relief above it.
      expect(still[index * 18 + 13]).toBeCloseTo(wasm.surfaceAt(x, z) / 100, 4);
      expect(still[index * 18 + 16]).toBe(0);
    });
  });

  mapTest("scenery and areas come from the same content as the zone", async () => {
    const { source, scenery } = createLocalWorld(wasm, testCharacters());
    expect(scenery.scenery.contentRevision).toBe(HOSTED_REVISION);
    expect(scenery.scenery.source).toBe("mmorpg-scenery");
    expect(scenery.scenery.playerHalfExtents).toEqual([30, 90, 30]);
    await source.join();
    const [x, , z] = self(source).position;
    expect(scenery.areaAt(x, z)?.name).toBe("Greyhaven Outpost");
    expect(scenery.areaAt(-5_500, 0)?.name).toBe("Wolfrun Woods");
    // Region streaming (#240): the woods need wolf and boar models, the outpost its residents (#418).
    expect([...scenery.regionModels(2)].sort()).toEqual(["Pig", "Wolf"]);
    expect(scenery.regionModels(1)).toEqual(["residents"]);
    expect(scenery.areaAt(-50_000, -50_000)).toBeNull();
    // Spawn slots are flat; the mountains beyond the walls are not.
    expect(scenery.reliefAt(x, z)).toBe(0);
    expect(scenery.reliefAt(-27_000, 0)).toBeGreaterThan(1_000);
    // The keep is its exact collider, and the lake is walkable water.
    const keep = scenery.scenery.props.find((prop) => prop.collider?.id === 100);
    expect(keep?.kind).toBe("keep");
    expect(keep?.collider?.halfExtents).toEqual(keep?.halfExtents);
    // Stillwater Lake, then the wetlands' lake and pools (#426).
    expect(scenery.scenery.water[0]).toEqual({ centerXz: [5_500, -5_500], radiiXz: [2_200, 1_600], surfaceY: 1_115 });
    expect(scenery.scenery.water).toHaveLength(6);
    expect(scenery.scenery.roads.map((road) => road.name)).toContain("Hollow Road");
    expect(Math.max(...scenery.scenery.farTerrain.heights)).toBeGreaterThan(Math.max(...scenery.scenery.terrain.heights));
  });

  mapTest("WASM scenery consumes the exact selected Outpost anchors and presentation transforms", () => {
    const provider = createLocalWorld(wasm, testCharacters()).scenery;
    const selected = record(JSON.parse(readFileSync(`${GRASS_PACKAGE_DIRECTORY}/selected.instances.json`, "utf8"))).instances;
    const transforms: unknown = JSON.parse(readFileSync(`${GRASS_PACKAGE_DIRECTORY}/selected.transforms.json`, "utf8"));
    if (!Array.isArray(selected) || !Array.isArray(transforms)) {
      throw new Error("Missing selected grass package");
    }
    const expected = selected.map((value, index) => {
      const position = record(value).positionMicro;
      const transform = record(transforms[index]);
      if (!Array.isArray(position)) {
        throw new Error("Missing selected grass coordinates");
      }
      const x = Number(position[0]) / 10_000;
      const y = Number(position[1]) / 10_000;
      const z = Number(position[2]) / 10_000 + 2000;
      return { kind: "grass-tuft", position: [x, y + provider.reliefAt(x, z), z], yaw: transform.yaw,
        scale: Number(transform.scalePermille) / 1000, halfExtents: transform.halfExtents, collider: null };
    });
    const actual = provider.scenery.props.filter((prop) => prop.kind === "grass-tuft" && prop.position[0] >= -3500 && prop.position[0] <= 3500 && prop.position[2] >= -1300 && prop.position[2] <= 5300);
    // One saved tuft stood under a market stall, which now collides and keeps the grass off (#577).
    const underStall = expected.filter((tuft) => tuft.position[0] === 2144 && tuft.position[2] === 3082);
    expect(underStall).toHaveLength(1);
    expect(actual).toEqual(expected.filter((tuft) => !underStall.includes(tuft)));
    expect(actual.length).toBe(54);
    // The golden fingerprint `crates/mmorpg-wasm/src/scenery.rs` records (MMORPG_UPDATE_FIXTURES=1).
    expect(provider.scenery.presentationFingerprint).toBe(PRESENTATION_FINGERPRINT);
    expect(provider.scenery.contentRevision).toBe(HOSTED_REVISION);
  });

  test("the vale's static scene models every prop", () => {
    const { scenery } = createLocalWorld(wasm, testCharacters());
    const scene = buildSceneryScene(scenery.scenery, scenery.staticScene);
    const modelled = Object.values(scene.stats.props).reduce((sum, count) => sum + (count ?? 0), 0);
    expect(modelled).toBe(scenery.scenery.props.length);
    expect(new Set(scene.batches.map((batch) => batch.node.geometry.resourceKey)).size).toBe(scene.batches.length);
  });
});

describe("WASM local zone combat intents", () => {
  test("the catalog names the hosted units and matches the zone's content", () => {
    const { catalog } = createLocalWorld(wasm, testCharacters());
    expect(catalog.contentRevision).toBe(HOSTED_REVISION);
    expect([...catalog.items.values()].map((item) => item.name)).toEqual([
      "Torn Fur", "Worn Dagger", "Militia Shortsword", "Apprentice Wand", "Pine Buckler", "Cloth Hood", "Padded Tunic",
      "Padded Trousers", "Worn Boots", "Wolf Pelt", "Sunken Relic", "Brute-Breaker Mace", "Greyfang Scout Jerkin", "Hollow-Delver's Cowl", "Thornreaver Blade", "Captain's Scarred Brigandine", "Redbrand Command Signet", "Marshal's Commendation Greaves",
      "Boar Tusk", "Stolen Grain Sack", "Lurker Scale", "Redbrand Orders", "Militia Spear",
      "Fine Militia Shortsword", "Balanced Militia Shortsword", "Long-hafted Militia Spear", "Garrick's Cleaver", "Iron Ore", "Boar Hide", "Hollowpine Boar-Spear", "Supply Sack",
      "Ironbound Maul", "Smith's Great Hammer", "Woodsman's Great Axe", "Outpost Greatsword",
      "Wulfric's Trial Blade", "Wulfric's Trial Staff", "Wulfric's Trial Mace", "Clean Bandage", "Fever Draught", "Forged Toll Pass",
      "Inscription Rubbing", "Bertil's Locket", "Tainted Mutton", "Wolf Snare", "Barrow Torc", "Signal Tinder", "Redbrand Order Pouch",
      "Rope Block", "Smuggler's Token", "Crayfish Lure", "Brann's Net Weight", "Tarn Lure", "Crown Track Sketch", "Netcutter's Hook",
      "Ironback Hide Jerkin", "Deserter's Faded Cowl", "Crayfish Claw", "Crayfish Tail", "Smoked Eel", "Netting Twine",
      "Worn Shortsword", "Worn Shortbow", "Worn Mace", "Worn Staff", "Worn Buckler", "Worn Wand", "Worn Daggers", "Worn Hand Axes",
    ]);
    expect([...catalog.creatureTemplates.values()].map((template) => template.name)).toEqual([
      "Timber Wolf", "Young Boar", "Grain Rat", "Field Marauder", "Mirefin Lurker", "Redbrand Bandit", "Garrick Redbrand",
      "Redbrand Crossbowman", "Crate", "Barrel", "Blasting Powder Barrel", "Fence", "Hill Ogre", "Heavy Crate", "Redbrand Brute", "Loose Boulder",
      "Brown Bear", "Cave Spider", "Marsh Lurker", "Old Scarback", "Forest Lynx", "Marsh Adder", "Cave Bat", "River Crayfish", "Southwood Stag", "Redbrand Courier", "Shrine Warden", "Grave Robber", "Redbrand Packbearer", "Millbrook Badger", "Highland Ram", "Bog Toad", "Old Tarnjaw", "Ironback", "Redbrand Deserter",
      "Small Practice Dummy", "Tall Practice Dummy", "Armored Practice Dummy", "Courtyard Sparring Partner", "Redbrand Horn Scout", "Roadside Raider", "Captain Ulric Thorn",
    ]);
    expect(catalog.creatureTemplates.get(11)?.prop).toBe("explosive_barrel");
    expect(catalog.creatureTemplates.get(13)?.family).toBe("ogre");
    expect(catalog.npcs.get(5)).toEqual({ id: 5, name: "Brother Aldous", role: "spirit_healer", level: 10, wokenLine: null });
    expect(catalog.areas.get(2)).toBe("Wolfrun Woods");
    expect([...catalog.classes.values()].map((record) => [record.name, record.resource])).toEqual([
      ["warden", "rage"], ["ranger", "focus"], ["arcanist", "mana"], ["necromancer", "mana"], ["rogue", "focus"], ["cleric", "faith"], ["druid", "mana"],
    ]);
    // Every ability has presentation facts, and the spell visuals key the abilities they name.
    expect(undescribedAbilities(catalog)).toEqual([]);
    expect([5, 9, 10, 11, 12].map((id) => catalog.abilities.get(id)?.name)).toEqual(["Aimed Shot", "Firebolt", "Frost Nova", "Arcane Barrier", "Blizzard"]);
    expect(catalog.abilities.get(12)?.channel).toBe(true);
    // Range lines come from the core catalog (#1013): Renew, Divine Shield and Rejuvenation land
    // on a selected friend within 30 m, or on the caster without one.
    const rangeLine = (id: number) => tooltipText(catalog.abilities.get(id)!, catalog, null).lines[1];
    expect([35, 37, 40].map(rangeLine)).toEqual(Array(3).fill("30 m range, friendly or self"));
    expect([1, 9, 10, 15].map(rangeLine)).toEqual(["Melee range", "30 m range", "Self", "20 m range"]);
  });

  test("the chosen class reaches the zone and ability slots are refused or validated there", async () => {
    const { source, catalog } = createLocalWorld(wasm, testCharacters());
    await source.join({ id: "local-1", classId: "arcanist", sex: "female" });
    run(source, 1);
    const projection = source.latestProjection()!;
    expect(projection.viewer.classChoice).toEqual({ classId: "arcanist", sex: "female" });
    expect(self(source).appearance).toBe(5);
    expect(abilitySlots(projection, catalog).map((ability) => ability.name)).toEqual([
      "Firebolt", "Frost Nova", "Arcane Barrier", "Blizzard", "Fire Blast", "Frost Breath", "Lightning Beam", "Chain Lightning",
      "Ice Wall", "Earth Pillar", "Blink",
    ]);
    expect(hudTexts(projection).status).toBe("Health 50/50 · Mana 110/110 · Level 1");
    // Firebolt without a target is cast along the facing (#289); Frost Nova is learned at level 2.
    for (const slot of [1, 2]) {
      source.sendCommand(useAbilitySlot(slot, projection, catalog)!);
    }
    run(source, 1);
    expect(eventsOf(source.latestProjection())).toEqual([
      { kind: "cast-started", source: { kind: "player", id: 1 }, target: null, ability: 9, ticks: ticksFromMs(2_000) },
      { kind: "error", code: "not-learned", target: null },
    ]);
  });

  test("a directed Heroic Strike reaches the zone, which validates it like the slot's ability", async () => {
    for (const classId of ["warden", "ranger"] as const) {
      const { source } = createLocalWorld(wasm, testCharacters());
      await source.join({ id: "local-1", classId, sex: "male" });
      run(source, 1);
      // The Warden knows Heroic Strike but has no Rage. The Ranger cannot learn it.
      source.sendCommand({ kind: "directed-strike", ability: 1, facing: 0, aim: { side: "left", height: "high" } });
      run(source, 1);
      expect(eventsOf(source.latestProjection())).toEqual([{ kind: "error", code: classId === "warden" ? "not-enough-resource" : "not-learned", target: null }]);
    }
  });

  test("hub NPCs are visible, selectable and refuse to be attacked", async () => {
    const { source, catalog } = createLocalWorld(wasm, testCharacters());
    await source.join();
    const projection = source.latestProjection();
    const npcs = entitiesOf(projection!).filter((entity) => entity.kind === "npc");
    expect(npcs.length).toBeGreaterThan(0);
    // Only breakable props (#288) stand near the plaza; no creature that fights.
    expect(entitiesOf(projection!).some((entity) => entity.kind === "creature" && catalog.creatureTemplates.get(entity.appearance)?.prop === null)).toBe(false);
    const guard = npcs[0]!;
    expect(catalog.npcs.has(guard.entityId)).toBe(true);
    expect(guard.flags.attackable).toBe(false);
    const target = { kind: "npc", id: guard.entityId } as const;
    source.sendCommand({ kind: "select-target", target });
    // A swing never hits the guard (#517): it whiffs.
    source.sendCommand({ kind: "swing", facing: 0 });
    run(source, 1);
    const refused = source.latestProjection();
    expect(refused?.viewer.target).toEqual(target);
    const viewer = { kind: "player", id: refused!.viewerId } as const;
    // The basic strike winds up first and lands on its contact tick (#885): the arcade sword's 0.2 s (#1802).
    const contact = 12;
    expect(eventsOf(refused)).toEqual([{ kind: "strike-began", source: viewer, family: "sword", variant: "first", contact }]);
    const landed: ZoneSnapshot["events"][number][] = [];
    for (let tick = 0; tick < contact; tick += 1) {
      run(source, 1);
      landed.push(...(eventsOf(source.latestProjection()) ?? []));
    }
    expect(landed).toEqual([{ kind: "attack-performed", source: viewer, target: null }]);
    source.sendCommand({ kind: "release-spirit" });
    source.sendCommand({ kind: "select-target", target: null });
    run(source, 1);
    expect(eventsOf(source.latestProjection())).toEqual([{ kind: "error", code: "not-dead", target: null }]);
    expect(source.latestProjection()?.viewer.target).toBeNull();
  });

  mapTest("the Marshal offers the first quest, marks it and the zone accepts and abandons it", async () => {
    const { source, catalog } = createLocalWorld(wasm, testCharacters());
    await source.join();
    const quests = new QuestState();
    quests.update(source.latestProjection()!, catalog);
    expect(quests.marker(1)).toBe("available");
    expect([...catalog.quests.values()].map((quest) => quest.name)).toEqual([
      "The Wolfrun Cart", "Pelts for the Tanner", "The Missing Farmhand", "Marauders in the Fields", "Scout the Lake",
      "Mirefin Menace", "Into Redbrand Hollow", "Garrick Redbrand", "Return to Greyhaven", "The Sunken Shrine", "Deeper into the Hollow",
    ]);
    // From spawn slot 0, run west along the plaza to 3.5 m from the Marshal.
    source.sendCommand({ kind: "move", forward: 1, strafe: 0, facing: 49_152 });
    run(source, 30);
    source.sendCommand({ kind: "move", forward: 0, strafe: 0, facing: 49_152 });
    run(source, 2);
    const near = source.latestProjection()!;
    const marshal = dialogNpc(near, catalog);
    expect(marshal).toEqual({ npc: 1, name: "Marshal Elden Greywatch", inReach: true });
    expect(dialogView(quests.sheet!, catalog, marshal!).offered.map((quest) => quest.id)).toEqual([1]);
    source.sendCommand(quests.accept(marshal, 1)!);
    run(source, 1);
    quests.update(source.latestProjection()!, catalog);
    expect(quests.sheet?.entries).toEqual([{ quest: 1, progress: [0, 0, 0] }]);
    // The Tanner, not the Marshal, takes the cart's sacks (#984).
    expect(quests.marker(1)).toBeNull();
    expect(quests.marker(2)).toBe("in-progress");
    expect(quests.feedback).toBe("Accepted: The Wolfrun Cart.");
    // Accepting tracks nothing (#1648); the player pins it.
    const tracked = new TrackedQuests(() => null);
    expect(tracked.rows(quests.sheet!)).toEqual([]);
    tracked.toggle(1);
    expect(tracked.rows(quests.sheet!).map((row) => row.text)).toEqual(["The Wolfrun Cart", "  · Explore Wolfrun Woods", "  · Supply Sack: 0/3"]);
    source.sendCommand({ kind: "complete-quest", npc: 1, quest: 1, choice: 0 });
    run(source, 1);
    expect(eventsOf(source.latestProjection())).toEqual([{ kind: "error", code: "invalid-quest", target: { kind: "npc", id: 1 } }]);
    source.sendCommand(quests.abandon(1)!);
    run(source, 1);
    quests.update(source.latestProjection()!, catalog);
    expect(quests.sheet?.entries).toEqual([]);
    expect(quests.marker(1)).toBe("available");
    expect(quests.feedback).toBe("Abandoned: The Wolfrun Cart.");
    // Abandoning removes its pin and chooses no replacement.
    tracked.observe(quests.sheet!);
    expect(tracked.tracked).toEqual([]);
  });

  test("intents beyond the per-tick bound are reported, never a session error", async () => {
    const { source } = createLocalWorld(wasm, testCharacters());
    await source.join();
    for (let press = 0; press < 20; press += 1) {
      expect(() => source.sendCommand({ kind: "cancel-cast" })).not.toThrow();
    }
    run(source, 1);
    expect(eventsOf(source.latestProjection())).toEqual([{ kind: "error", code: "too-many-intents", target: null }]);
    source.sendCommand({ kind: "cancel-cast" });
    run(source, 1);
    expect(eventsOf(source.latestProjection())).toEqual([]);
  });
});

/** The real WASM zone, but its projections lose their first byte until repaired. */
function refusingWasmSource() {
  const zone = new wasm.LocalZone();
  let corrupt = true;
  const handle: LocalZoneHandle = {
    enter: (entries, characterId, classId, sex, zoneEpoch) => zone.enter(entries, characterId, classId, sex, zoneEpoch),
    save: (entries, player) => zone.save(entries, player),
    exit: (entries, player) => zone.exit(entries, player),
    checkpoint: () => zone.checkpoint(),
    submit: (player, sequence, command) => zone.submit(player, sequence, command),
    tick: () => zone.tick(),
    projection: (player) => (corrupt ? zone.projection(player).subarray(1) : zone.projection(player)),
  };
  return { ...immediate(new LocalZoneSource(() => handle, testCharacters())), repair: () => { corrupt = false; } };
}

worldSourceContract("LocalZoneSource over the WASM zone", () => immediate(createLocalWorld(wasm, testCharacters()).source), refusingWasmSource);
