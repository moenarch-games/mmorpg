import { describe, expect, test } from "bun:test";
import { TICK_HZ } from "../src/replication";
import { createLocalWorld, type LocalZoneModule } from "../src/world/local-world";
import { PROP_KINDS, createSceneryProvider, decodeScenery } from "../src/world/scenery";
import { catalogJson } from "./support/catalog";
import { exportHandle, exportParts, fixtureExport, fixtureScenery } from "./support/scenery-fixture";
import { sceneryDecodeWork } from "./support/work/scenery-decode";

const decode = (patch: Record<string, unknown> = {}) => fixtureScenery(patch);

describe("scenery export boundary (format v3)", () => {
  test("decodes terrain, the far ring, prop records, structures, roads and areas", () => {
    const scenery = decode();
    expect(scenery.contentRevision).toBe(7n);
    expect(scenery.terrain.columns).toBe(9);
    expect(scenery.farTerrain.columns).toBe(5);
    expect(scenery.props.map((prop) => prop.kind)).toEqual([...PROP_KINDS]);
    const keep = scenery.props[0]!;
    expect(keep).toEqual({
      kind: "keep",
      position: [-1_200, 0, -1_200],
      yaw: 0,
      scale: 1,
      halfExtents: [900, 500, 600],
      collider: { id: 100, center: [-1_200, 500, -1_200], halfExtents: [900, 500, 600] },
    });
    const grass = scenery.props.find((prop) => prop.kind === "grass-tuft")!;
    expect(grass.collider).toBeNull();
    expect(grass.scale).toBeCloseTo(1.1, 9);
    expect(scenery.roads).toEqual([{ name: "Test Road", halfWidth: 150, points: [[-1_600, 0], [0, 0], [1_600, 400]] }]);
    expect(scenery.areas[0]?.name).toBe("Greyhaven Outpost");
  });

  test("record order in the kind table does not matter, names do", () => {
    const reversed = [...PROP_KINDS].reverse();
    const props = (fixtureExport().props as number[][]).map(([kind, ...rest]) => [PROP_KINDS.length - 1 - kind!, ...rest]);
    expect(decode({ propKinds: reversed, props }).props.map((prop) => prop.kind)).toEqual([...PROP_KINDS]);
  });

  test("fails closed on unknown or malformed content", () => {
    const base = fixtureExport();
    const terrain = base.terrain as Record<string, unknown>;
    const [record] = base.props as number[][];
    const [structure] = base.structures as Record<string, unknown>[];
    for (const patch of [
      { format: "other" },
      { presentationFingerprint: 1 },
      { presentationFingerprint: "0123456789ABCDEf" },
      { presentationFingerprint: "123456789abcdef" },
      { contentRevision: 7 },
      { contentRevision: "07" },
      { extra: true },
      { propKinds: [...PROP_KINDS, "dragon"] },
      { propKinds: [...PROP_KINDS, "keep"] },
      { props: [[99, 0, 0, 0, 0, 1_000, 1, 1, 1]] },
      { props: [[0, 0, 0, 0, 0, 1_000, 0, 1, 1]] },
      { props: [[0, 0, 0, 0, 65_536, 1_000, 1, 1, 1]] },
      { props: [[0, 0, 0, 0, 0, 0, 1, 1, 1]] },
      { props: [[0, 0, 0, 0, 0, 1_000, 1, 1]] },
      { props: [record], structures: [structure, structure] },
      { structures: [{ ...structure, prop: 999 }] },
      { roads: [{ name: "Stub", halfWidth: 150, points: [[0, 0]] }] },
      { roads: [{ name: "Thin", halfWidth: 0, points: [[0, 0], [1, 1]] }] },
      { minimap: undefined },
      { minimap: { min: [-1, -1], max: [1, 1], roads: [], water: [], buildings: [], trees: [{ kind: "tree-oak", center: [0, 0], radius: -1 }] } },
      { terrain: { ...terrain, heights: [0] } },
      { terrain: { ...terrain, biomes: (terrain.biomes as number[]).map(() => 42) } },
      { farTerrain: undefined },
      { areas: [{ id: 1, name: "Inverted", minXz: [1, 0], maxXz: [0, 0] }] },
      { biomes: [{ id: 0, name: "a", color: "#000000" }, { id: 0, name: "b", color: "#000000" }] },
    ]) {
      expect(() => decode(patch), JSON.stringify(patch).slice(0, 80)).toThrow("Invalid scenery");
    }
    const parts = exportParts(base);
    for (const broken of [
      { metadata: "{" },
      { structures: parts.structures.subarray(1) },
      { props: parts.props.subarray(1) },
      { terrainHeights: new Int32Array(1) },
      { farTerrainBiomes: Uint8Array.from(parts.farTerrainBiomes, () => 42) },
      { terrainHeights: Array.from(parts.terrainHeights) as unknown as Int32Array },
    ]) {
      expect(() => decodeScenery({ ...parts, ...broken }), Object.keys(broken)[0]).toThrow("Invalid scenery");
    }
  });

  test("decoding creates nothing per terrain sample and reads the export once (scenery-decode, #1085)", () => {
    const work = [81, 4_096, 65_536].map(sceneryDecodeWork);
    for (const { objectsPerTerrainSample, terrainSampleCopies, exportReads } of work) {
      expect(objectsPerTerrainSample).toBe(0);
      expect(terrainSampleCopies).toBe(0);
      expect(exportReads).toBe(7);
    }
    expect(new Set(work.map(({ decodedObjects }) => decodedObjects)).size).toBe(1);
  });

  test("keeps the terrain arrays it was handed instead of copying them per sample (#1085)", () => {
    const parts = exportParts(fixtureExport());
    const scenery = decodeScenery(parts);
    expect(scenery.terrain.heights).toBe(parts.terrainHeights);
    expect(scenery.terrain.biomes).toBe(parts.terrainBiomes);
    expect(scenery.farTerrain.heights).toBe(parts.farTerrainHeights);
    expect(scenery.farTerrain.biomes).toBe(parts.farTerrainBiomes);
  });
});

describe("scenery provider and local world", () => {
  const content = (areaId: number | undefined) => ({
    scenery: () => exportHandle(fixtureExport()),
    areaAt: () => areaId,
    reliefAt: (x: number, z: number) => x + z,
    regionModels: () => JSON.stringify([{ area: 1, models: [] }, { area: 2, models: ["Wolf", "Pig"] }]),
    cottageRoofs: () => new Uint32Array(),
    // The ambient cat rests at (18 m, 6 m) (#419); every other kit is empty.
    kitEntries: (kit: string) => kit === "ambient" ? ["greyhaven.ambient.cat"] : [],
    kitKeys: (kit: string) => kit === "ambient" ? ["greyhaven.ambient.cat"] : [],
    kitModels: (kit: string) => kit === "ambient" ? Float32Array.of(1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 18, 0, 6, 1) : new Float32Array(),
    settlementTrainingTargets: () => new Uint32Array(),
    kitWear: () => new Float32Array(),
    kitTints: () => new Float32Array(),
    KitLods: class { variants() { return []; } update() { return new Float32Array(); } },
    kitSurface: () => undefined,
    kitSurfaceDetail: () => undefined,
    placedKits: () => JSON.stringify([{ name: "den", bundle: "scenery/wolf-den.kit", descriptor: "wolf-den-descriptor", label: "wolf-den.kit" }]),
    ambientAnimalClips: () => ["Idle", "Walk"],
    ambientAnimalFrame: () => new Float32Array(18),
    livestockSpecies: () => "greyhaven.farm.sheep",
    raidArea: () => new Int32Array(),
    raidAid: () => new Int32Array(),
    gatherNodes: () => new Int32Array(),
    veinSlots: () => new Uint32Array(),
    raidPrep: () => new Int32Array(),
  });

  test("registers every ordinary placed kit of the shared inventory alike (#683)", () => {
    const kits = createSceneryProvider(content(1)).kits;
    expect(kits.map(({ kit, bundle }) => ({ kit, bundle }))).toEqual([
      { kit: "den", bundle: { bundle: "scenery/wolf-den.kit", descriptor: "wolf-den-descriptor", label: "wolf-den.kit" } },
    ]);
  });

  test("decodes the ambient animals' anchors (#419)", () => {
    expect(createSceneryProvider(content(1)).ambient.anchors).toEqual([[1_800, 600]]);
  });

  test("routes area and relief queries to the WASM owners", () => {
    expect(createSceneryProvider(content(1)).areaAt(0, 0)?.name).toBe("Greyhaven Outpost");
    expect(createSceneryProvider(content(undefined)).areaAt(0, 0)).toBeNull();
    expect(() => createSceneryProvider(content(9)).areaAt(0, 0)).toThrow("missing");
    expect(createSceneryProvider(content(1)).reliefAt(1.4, 2.6)).toBe(4);
    // Region streaming (#240): each area's creature models, none for unknown areas.
    expect(createSceneryProvider(content(1)).regionModels(2)).toEqual(["Wolf", "Pig"]);
    expect(createSceneryProvider(content(1)).regionModels(7)).toEqual([]);
  });

  test("refuses scenery or a catalog from another content revision than the zone", () => {
    const module = (revision: bigint, catalogRevision = "7", tickHz = TICK_HZ): LocalZoneModule => ({
      ...content(1),
      catalog: () => JSON.stringify(catalogJson(catalogRevision)),
      tickHz: () => tickHz,
      LocalZone: class {
        join() { return 1; }
        leave() { return true; }
        submit() { return true; }
        tick() { return 1n; }
        projection(): Uint8Array { throw new Error("unused"); }
        contentRevision() { return revision; }
        static hostedContentRevision() { return revision; }
        static withWorldSeed() { return new this(); }
      },
    });
    expect(() => createLocalWorld(module(8n))).toThrow("Scenery content revision 7 does not match");
    expect(() => createLocalWorld(module(7n, "8"))).toThrow("Catalog content revision 8 does not match");
    expect(() => createLocalWorld(module(7n, "7", TICK_HZ * 2))).toThrow("not the browser's");
    const world = createLocalWorld(module(7n));
    expect(world.scenery.scenery.contentRevision).toBe(7n);
    expect(world.catalog.creatureTemplates.get(1)?.name).toBe("Timber Wolf");
  });
});
