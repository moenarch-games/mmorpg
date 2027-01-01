import { describe, expect, test } from "bun:test";
import { ingestedProjection, ProjectionDecoder, type ZoneEvent } from "../src/replication";
import { createLocalWorld } from "../src/world/local-world";
import { SharedUnits, appearanceCode } from "../src/world/unit-presenter";
import { expectValidMesh } from "./support/geometry";
import { testCharacters } from "./support/local-characters";
import { wasm } from "../src/wasm";
import { encodeSnapshot } from "./support/wire";
import { entitiesOf, testSnapshot } from "./support/snapshots";

// The shared Rust unit presenter (#184) through the real WASM export; its models, poses and
// effects are tested in crates/mmorpg-presentation and the native client.

async function joined() {
  const world = createLocalWorld(wasm, testCharacters());
  await world.source.join();
  const projection = world.source.latestProjection()!;
  const units = new SharedUnits(world.scenery.unitPresenter(projection.viewerId));
  expect(units.push(ingestedProjection(projection)!, 0)).toBe(true);
  return { world, projection, units };
}

const look = { classId: "warden", sex: "female", headwear: "ironcrest-helm" } as const;
/** The residents with an authored preset of their own; guards and villagers vary by entity. */
const NAMED_RESIDENTS = new Set(["Marshal Elden Greywatch", "Innkeeper Bram Tolliver", "Farmer Osric Mill", "Brother Aldous", "Tanner Hilda Brook"]);

describe("the shared unit presenter in the browser", () => {
  test("presenters share a model's motion data, which outlives the one it was first given to", async () => {
    const { world, projection, units } = await joined();
    const motions = new wasm.ModelMotions(JSON.stringify({ schema: "humanoid-clips-v1", clips: [{ name: "Climb_Up", climbSpeedMetersPerSecond: 1 }] }));
    units.modelReady("Ranger", [["Idle_Loop", 2]], motions);
    units.dispose();
    const next = new SharedUnits(world.scenery.unitPresenter(projection.viewerId));
    next.modelReady("Ranger", [["Idle_Loop", 2]], motions);
    expect(next.push(ingestedProjection(projection)!, 0)).toBe(true);
    next.dispose();
    expect(() => new wasm.ModelMotions("{}")).toThrow("humanoid-clips-v1");
  });

  test("places every interpolated unit and hides imported units while their models load", async () => {
    const { world, projection, units } = await joined();
    const shown = world.source.shown();
    const frame = units.frame(shown, projection, { seconds: 0, dt: 0, reducedMotion: false, look });
    expect(frame.units.map(({ entity }) => `unit-${entity.kind}-${entity.id}`).sort()).toEqual(entitiesOf(projection).map((e) => `unit-${e.kind}-${e.entityId}`).sort());
    expect(frame.imported).toEqual([]);
    expect(frame.nodes.some((node) => node.id.startsWith(`unit-player-${projection.viewerId}-`))).toBe(false);
    for (const node of frame.nodes) {
      if (node.geometry.kind === "mesh") { expectValidMesh(node.geometry, node.id); }
    }
    // The next frame reuses every geometry the page already holds.
    const next = units.frame(shown, projection, { seconds: 0.1, dt: 0.1, reducedMotion: false, look });
    const keys = new Map(frame.nodes.map((node) => [node.geometry.kind === "mesh" ? node.geometry.resourceKey : "", node.geometry]));
    for (const node of next.nodes) {
      if (node.geometry.kind === "mesh" && keys.has(node.geometry.resourceKey)) {
        expect(node.geometry).toBe(keys.get(node.geometry.resourceKey)!);
      }
    }
  });

  test("keeps each draw's renderer node and updates it in place from the typed layout (#1057)", async () => {
    const { world, projection, units } = await joined();
    const shown = world.source.shown();
    const options = { dt: 0.1, reducedMotion: false, look } as const;
    units.modelReady("Ranger", [["Idle_Loop", 2]]);
    const first = units.frame(shown, projection, { ...options, seconds: 0 });
    const nodes = new Map(first.nodes.map((node) => [node.id, node]));
    const next = units.frame(shown, projection, { ...options, seconds: 0.5 });
    expect(next.nodes.length).toBeGreaterThan(0);
    for (const node of next.nodes) {
      if (nodes.has(node.id)) { expect(node).toBe(nodes.get(node.id)!); }
      // The renderer requires a plain 16-number array.
      expect(Array.isArray(node.modelMatrix) && node.modelMatrix.length === 16).toBe(true);
      expect(node.id.startsWith("fx-")).toBe(false);
    }
    // Each presented unit carries its record in the newest projection, and is found by entity without a search.
    for (const unit of next.units) {
      expect(unit.record).toBeGreaterThanOrEqual(0);
      expect(units.unitOf(unit.entity)).toBe(unit);
    }
    expect(next.records.id(units.unitOf({ kind: "player", id: projection.viewerId })!.record)).toBe(projection.viewerId);
  });

  test("a stand-only frame places every unit where the whole frame does, and lays out nothing to draw (#1450)", async () => {
    const { world, projection, units } = await joined();
    const { units: whole } = await joined();
    const shown = world.source.shown();
    const options = { seconds: 0.25, dt: 0.1, reducedMotion: false, look } as const;
    const drawn = whole.frame(shown, projection, options);
    const placed = units.frame(shown, projection, { ...options, standOnly: true });
    expect(placed.nodes).toEqual([]);
    expect(placed.imported).toEqual([]);
    expect(placed.effects).toEqual([]);
    expect(placed.platforms).toEqual([]);
    const where = (frame: typeof drawn) => frame.units.map(({ entity, feet, centreY, yaw, label, record }) => ({ entity, feet, centreY, yaw, label, record }));
    expect(where(placed)).toEqual(where(drawn));
    expect(placed.kick).toEqual(drawn.kick);
    // Back to whole frames (a fallback to WebGL 2 in place), the bodies are laid out again with their geometry.
    const again = units.frame(shown, projection, { ...options, seconds: 0.35 });
    expect(again.nodes.length).toBe(drawn.nodes.length);
    for (const node of again.nodes) {
      if (node.geometry.kind === "mesh") { expectValidMesh(node.geometry, node.id); }
    }
  });

  test("a ready model is requested with its chosen clip, sword and shield and headwear", async () => {
    const { world, projection, units } = await joined();
    units.modelReady("Ranger", [["Idle_Loop", 2], ["Walk_Loop", 1], ["Jog_Fwd_Loop", 1], ["Sword_Attack", 1], ["Death01", 1], ["Idle_Shield_Loop", 1]]);
    const frame = units.frame(world.source.shown(), projection, { seconds: 0, dt: 0, reducedMotion: false, look });
    const viewer = frame.imported.find((unit) => unit.entity.id === projection.viewerId)!;
    // The imported model itself wears the viewer's headwear (#374); no procedural hat is drawn.
    expect(viewer).toMatchObject({ kind: "Ranger", clip: "Idle_Loop", loadout: "sword-and-shield", resident: null, headwear: true, tint: null });
    // The viewer wears the Warden's starter outfit (#379), no drop equipped yet.
    expect(viewer.outfit).toEqual({ preset: "class.warden", replaced: [], drops: [] });
    // Standing idle, the whole body plays one clip (#384).
    expect(viewer.layers).toEqual([{ clip: "Idle_Loop", time: 0, weight: 1, mask: "all" }]);
    expect(viewer.lower).toEqual(["Idle_Loop", 0]);
    // Residents wait for their own presets.
    expect(frame.imported.some((unit) => unit.entity.kind === "npc")).toBe(false);
  });

  test("named residents become Rangers in their presets once those loaded (#418)", async () => {
    const { world, projection, units } = await joined();
    units.modelReady("Ranger", [["Idle_Loop", 2], ["Walk_Loop", 1], ["Jog_Fwd_Loop", 1], ["Sword_Attack", 1], ["Death01", 1], ["Idle_Shield_Loop", 1]]);
    units.residentsReady();
    const frame = units.frame(world.source.shown(), projection, { seconds: 0, dt: 0, reducedMotion: false, look });
    const residents = frame.imported.filter((unit) => unit.entity.kind === "npc");
    expect(residents.length).toBeGreaterThan(0);
    for (const resident of residents) {
      expect(resident.kind).toBe("Ranger");
      expect(resident.resident).toMatch(/^resident\./);
      expect(resident.headwear).toBe(false);
      expect(resident.loadout).toBe(resident.resident === "resident.guard" ? "sword" : null);
      // Each guard and villager (#819) is their own person (asset-tooling #380); the named residents keep their presets.
      const named = NAMED_RESIDENTS.has(world.catalog.npcs.get(resident.entity.id)?.name ?? "");
      expect(resident.variety).toBe(named ? null : resident.entity.id);
      // Tanner Hilda Brook is drawn on the female figure (#493), everyone else on the male.
      expect(resident.figure).toBe(resident.resident === "resident.tanner" ? "humanoid.ranger.female" : "humanoid.ranger.male");
    }
    expect(residents.some((resident) => resident.resident === "resident.tanner")).toBe(true);
  });

  test("an attack press winds the viewer up until the zone answers, and abandoning lets it go (Atlas 6.6.10)", async () => {
    const { world, projection, units } = await joined();
    units.modelReady("Ranger", [["Idle_Loop", 2], ["Walk_Loop", 1], ["Jog_Fwd_Loop", 1], ["Sword_Attack", 1.5], ["Death01", 1], ["Idle_Shield_Loop", 1]]);
    const viewerAt = (seconds: number) => units.frame(world.source.shown(), projection, { seconds, dt: 0.1, reducedMotion: false, look })
      .imported.find((unit) => unit.entity.id === projection.viewerId)!;
    viewerAt(0);
    units.prepare(1, 0);
    units.preparedSent(0);
    // The arms wind up at once and hold short of the swing; the legs keep standing.
    viewerAt(0.1);
    expect(viewerAt(0.2).layers.some((layer) => layer.clip === "Sword_Attack" && layer.mask === "upper")).toBe(true);
    expect(viewerAt(0.5).lower[0]).toBe("Idle_Loop");
    units.abandonPreparation();
    for (let step = 1; step <= 10; step += 1) { viewerAt(0.5 + step * 0.1); }
    expect(viewerAt(1.6).layers.every((layer) => layer.clip === "Idle_Loop")).toBe(true);
  });

  test("hands the page each new projection's hits as particles, once", async () => {
    const { projection, units } = await joined();
    const other = { kind: projection.units.kind(1), id: projection.units.id(1) };
    const me = { kind: "player", id: projection.viewerId } as const;
    const events: ZoneEvent[] = [
      { kind: "damage-taken", source: other, target: me, amount: 5, critical: false },
    ];
    const decoder = new ProjectionDecoder();
    // The strict test encoder refuses what a host's packing would leave for a later tick: the
    // events need the room of the farther units, so the struck projection keeps only the viewer
    // and one unit beside it.
    const near = [0, 1].map((index) => projection.units.record(index));
    const struck = decoder.decode(encodeSnapshot(testSnapshot({ ...projection, tick: projection.tick + 1n, events, entities: near })));
    const drawn = () => {
      units.frame({ kind: "interpolated", elapsedTicks: 0, ownBody: null }, struck, { seconds: 0, dt: 0, reducedMotion: false, look: { classId: null, sex: "female", headwear: null } });
      return units.takeSpells();
    };
    units.push(ingestedProjection(struck)!, 0);
    const spells = drawn();
    expect(spells[0] ?? 0).toBeGreaterThan(0);
    expect(spells.length).toBe(4 + spells[0]! * 18 + spells[1]! * 7 + spells[2]! + spells[3]! * 8);
    // A projection pushed again hits nothing twice.
    units.push(ingestedProjection(struck)!, 0);
    expect(drawn()[0] ?? 0).toBe(0);
  });

  test("the viewer look maps to the appearance code the presenter reads", () => {
    expect([appearanceCode({ classId: "warden", sex: "female" }), appearanceCode({ classId: "arcanist", sex: "male" }),
      appearanceCode({ classId: null, sex: "female" })]).toEqual([1, 6, 0]);
  });
});

test("the village review follows two residents on independent errands", () => {
  const zone = wasm.LocalZone.forScenario("village-errands", 0n);
  try {
    const body = (id: number) => zone.hitboxDebug().bodies.find(b => b.kind === "npc" && b.id === id)!;
    const stride = (id: number) => {
      const { centre, volumes } = body(id);
      return volumes.filter(v => v.part === "leg").map(v => v.ends[1].map((x, i) => Math.round((x - centre[i]!) * 100)));
    };
    zone.tick();
    const ada = body(18), ben = body(19);
    for (let i = 1; i < 210; i++) zone.tick();
    expect(body(18).centre).not.toEqual(ada.centre);
    expect(body(18).facing).not.toBe(ada.facing);
    expect(body(19).centre).toEqual(ben.centre);
    const walking = stride(18);
    expect(walking.length).toBeGreaterThan(0);
    for (let i = 0; i < 12; i++) zone.tick();
    expect(stride(18)).not.toEqual(walking);
    for (let i = 222; i < 390; i++) zone.tick();
    expect(body(19).centre).not.toEqual(ben.centre);
  } finally {
    zone.free();
  }
});
