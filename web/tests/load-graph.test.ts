import { describe, expect, test } from "bun:test";
import { LoadGraphLog, programFamily, sitePath } from "../src/load-graph/load-graph";
import { createSceneryProvider, type SceneryContent } from "../src/world/scenery";
import { wasm } from "../src/wasm";

describe("load graph (#1810)", () => {
  test("the log reaches the shared tracker: tiers, findings and what the first frame waited for", () => {
    const graph = new LoadGraphLog();
    graph.phase("picker", 0);
    graph.report("part:Ranger", "fetching", 0, 1);
    graph.report("part:Ranger", "warmed", 0, 9);
    graph.report("part:fortress", "warmed", 0, 9);
    graph.phase("entering", 10);
    graph.report("derived:scenery-build", "fetching", 0, 11);
    graph.report("derived:scenery-build", "warmed", 0, 40);
    graph.firstWorldFrame(50);
    const summary = graph.summary();
    expect(summary).not.toBeNull();
    expect(summary!.client).toBe("webgl2");
    expect(summary!.phase).toBe("world");
    expect(summary!.tiers.map((tier) => tier.tier)).toEqual(["T0", "T1", "T2", "T3", "T4", "unplanned"]);
    expect(summary!.findings).toEqual(["part:fortress"]);
    expect(summary!.firstFrame!.blockers[0]).toMatchObject({ id: "derived:scenery-build", ms: 29, planned: true });
    const report = graph.exportReport() as { schema: string; nodes: { id: string; planned: boolean }[] };
    expect(report.schema).toBe("mmorpg-load-graph-v1");
    expect(report.nodes.find((node) => node.id === "part:Ranger")?.planned).toBe(true);
  });

  test("a backend change replays the log into the other client's plan", () => {
    const graph = new LoadGraphLog();
    graph.report("derived:gpu-warm", "warmed", 0, 5);
    expect(graph.summary()!.findings).toEqual(["derived:gpu-warm"]);
    graph.setClient("webgpu");
    expect(graph.summary()!.client).toBe("webgpu");
    expect(graph.summary()!.findings).toEqual([]);
  });

  test("programs count once each by family, and resources map to site paths", () => {
    const graph = new LoadGraphLog();
    const [skin, terrain, batch, released] = [{ name: "MeshStandardMaterial [skin]" }, { name: "terrain" }, { name: "x [batch]" }, { name: "y" }];
    graph.phase("picker", 0);
    graph.programs([skin, terrain]);
    graph.programs([skin, terrain]);
    graph.phase("entering", 1);
    // three appends a new program and drops a released one: the list need not grow.
    graph.programs([released, terrain, batch]);
    const report = graph.exportReport() as { nodes: { id: string; count: number }[]; programs: Record<string, Record<string, number>> };
    expect(report.nodes.find((node) => node.id === "pipeline:skinned")?.count).toBe(1);
    expect(report.nodes.find((node) => node.id === "pipeline:batched")?.count).toBe(1);
    expect(report.programs).toEqual({ picker: { skinned: 1, terrain: 1 }, entering: { batched: 1 } });
    expect(programFamily("Grass")).toBe("grass");
    expect(programFamily("MeshStandardMaterial", "#version 300 es\n#define USE_SKINNING\n")).toBe("skinned");
    expect(programFamily("MeshStandardMaterial", "#define USE_BATCHING\n")).toBe("batched");
    expect(sitePath("https://x.test/mmorpg/characters/a.gltf?v=1", "https://x.test/mmorpg/")).toBe("characters/a.gltf");
    expect(sitePath("https://y.test/a.gltf", "https://x.test/mmorpg/")).toBeNull();
  });

  /**
   * `RegionArt`'s piece lists moved into the shared plan (`areaPieces`); this is the page's former derivation over the
   * same scenery export, which they must equal area by area and in order.
   */
  test("each area's pieces equal the page's former derivation", () => {
    const content = wasm as unknown as SceneryContent;
    const provider = createSceneryProvider(content);
    const art = JSON.parse(wasm.areaPieces()) as { pieces: Record<string, string[]>; all: string[]; innArea: number | null };
    const innProp = provider.scenery.props.find((prop) => prop.kind === "inn");
    const innArea = innProp ? provider.areaAt(innProp.position[0], innProp.position[2])?.id ?? null : null;
    const unit = provider.scenery.unitsPerMetre;
    const areas = (placements: readonly { matrix: Float32Array }[]) => new Set(placements.flatMap(({ matrix }) => {
      const area = provider.areaAt(matrix[12]! * unit, matrix[14]! * unit);
      return area ? [area.id] : [];
    }));
    const outpost = areas(provider.outpost.placements);
    const settlement = areas(provider.settlement.placements);
    const ambient = new Set(provider.ambient.anchors.flatMap(([x, z]) => {
      const area = provider.areaAt(x, z);
      return area ? [area.id] : [];
    }));
    expect(art.innArea).toBe(innArea);
    for (const area of provider.scenery.areas) {
      const former = [
        "Ranger",
        ...provider.regionModels(area.id),
        ...(area.id === innArea ? ["inn"] : []),
        ...(outpost.has(area.id) ? ["outpost"] : []),
        ...(settlement.has(area.id) ? ["settlement"] : []),
        ...(ambient.has(area.id) ? ["ambient"] : []),
      ];
      expect(art.pieces[String(area.id)]).toEqual(former);
    }
    expect(art.all).toEqual(["Ranger", "Wolf", "Rat", "Boar", "Bear", "Spider", "Lurker", "Lynx", "Adder", "Bat", "Crayfish",
      "Stag", "Badger", "Ram", "Toad", "Mirefin", "Ogre", "Skeleton", "residents", "inn", "outpost", "settlement", "ambient"]);
  }, 300_000);

  /**
   * Enter World waits for `entryKits`, and the page requests the same list (#1972). Each name must be a kit the page
   * places, or it is never requested; and the list is the kits within 50 m of the area's rectangle on the page, not of
   * its larger traced outline, which held Wolfrun Woods for the forest beyond it.
   */
  test("every start area's entry kits are the page's placed kits near it", () => {
    const { scenery, climbing, crag, gather, kits } = createSceneryProvider(wasm as unknown as SceneryContent);
    const padding = (JSON.parse(wasm.loadBudgets()) as { entryKitPaddingUnits: number }).entryKitPaddingUnits;
    const placed = [climbing, crag, gather, ...kits];
    const wolfrun = scenery.areas.find((area) => area.name === "Wolfrun Woods")!;
    for (const area of scenery.areas) {
      const near = placed.filter(({ placements }) => placements.some(({ matrix }) => {
        const x = matrix[12]! * scenery.unitsPerMetre;
        const z = matrix[14]! * scenery.unitsPerMetre;
        const dx = Math.max(area.minXz[0] - x, 0, x - area.maxXz[0]);
        const dz = Math.max(area.minXz[1] - z, 0, z - area.maxXz[1]);
        return dx * dx + dz * dz <= padding * padding;
      }));
      expect({ area: area.name, kits: wasm.entryKits(area.id) }).toEqual({ area: area.name, kits: near.map(({ kit }) => kit) });
    }
    const wolfrunKits = wasm.entryKits(wolfrun.id);
    expect(wolfrunKits.length).toBeGreaterThan(0);
    for (const distant of ["pines", "deadwood", "forest-floor"]) {
      expect(wolfrunKits).not.toContain(distant);
    }
  }, 300_000);
});
