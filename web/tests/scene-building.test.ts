import { describe, expect, test } from "bun:test";
import type { IndexedMeshGeometry } from "@moritzbrantner/three-d-renderer";
import { BatchedMesh } from "three";
import { Ground, unpackTile } from "../src/world/ground";
import { SceneryFrame, batchVisible, buildSceneryScene, type StaticSceneContent, type TerrainStreamSource } from "../src/world/scenery-nodes";
import { expectValidMesh } from "./support/geometry";
import { greyhavenScenery, warmSceneryFrames } from "./support/work/scenery-frame";

// The shared Rust static world (#184) through the real WASM export; generator
// behaviour itself is tested in crates/mmorpg-presentation.
const { wasm, world, scene } = await greyhavenScenery();

describe("the shared static scene in the browser", () => {
  test("decodes valid indexed geometry with one payload per resource key", () => {
    const geometries = new Map<string, IndexedMeshGeometry>();
    const meshes = [
      ...scene.batches.map(({ node }) => node.geometry),
      ...scene.instanceBatches.map(({ batch }) => batch.geometry as IndexedMeshGeometry),
      ...scene.water.map((node) => node.geometry as IndexedMeshGeometry),
      ...scene.animated.flat().map((node) => node.geometry as IndexedMeshGeometry),
    ];
    for (const geometry of meshes) {
      expectValidMesh(geometry, geometry.resourceKey);
      const previous = geometries.get(geometry.resourceKey);
      if (previous) { expect(geometry).toBe(previous); }
      geometries.set(geometry.resourceKey, geometry);
    }
    expect(scene.instanceBatches.every(({ batch }) => batch.instances.length > 0)).toBe(true);
    expect(scene.stats.staticNodes).toBe(scene.batches.length + scene.surfaces.length + scene.cutaways.length + scene.instanceBatches.length);
    const modelled = Object.values(scene.stats.props).reduce((sum, count) => sum + (count ?? 0), 0);
    expect(modelled).toBe(world.scenery.props.length);
  });

  test("near ground tiles placed a few a call end at the levels placed at once", () => {
    const eye = [0, 5, 0] as const;
    const shown = new Uint8Array();
    const grounds = [0, 1].map(() => { const ground = new Ground(world.staticScene.terrainStream()); ground.advance(); return ground; });
    grounds[0]!.update(eye, shown);
    const whole = grounds[0]!.observe();
    expect(whole.near).toBeGreaterThan(1);
    // Out of time at once, it still places a tile a call; the others draw their far level meanwhile.
    for (let placed = 1; placed <= whole.near; placed += 1) {
      grounds[1]!.update(eye, shown, 0);
      expect(grounds[1]!.observe().near).toBe(placed);
    }
    // The stream also fetches two farther tiles a call, until it has them all.
    for (const ground of grounds) { for (let call = 0; call < 20; call += 1) { ground.update(eye, shown); } }
    expect(grounds[1]!.observe()).toEqual(grounds[0]!.observe());
    for (const ground of grounds) { ground.dispose(); }
  });

  test("terrain carries vertex colours with upward faces, lights glow and water stays translucent", () => {
    // The terrain's visual tiles (#526): a flat far level for every tile, and near levels (the textured grass base and
    // weighted overlays of #525) streamed around the camera.
    const stream = world.staticScene.terrainStream();
    const tiles = stream.count();
    expect(tiles).toBeGreaterThan(50);
    const update = stream.update(0, 5, 0);
    const built = Array.from(update.subarray(1, 1 + update[0]!));
    expect(built.length).toBeGreaterThan(0);
    expect(update.length).toBe(2 + built.length + update[1 + built.length]! + tiles);
    const near = built.flatMap((tile) => unpackTile(stream.near(tile)));
    expect(near.find((draw) => draw.layer === "grass" && !draw.overlay && !draw.far)).toBeDefined();
    const far = unpackTile(stream.far(built[0]!));
    expect(far.some((draw) => draw.far && draw.layer === "grass")).toBe(true);
    expect(far.every((draw) => draw.far)).toBe(true);
    const ground = new Ground(stream);
    // Out of time at once, it still places a tile a call.
    for (let placed = 1; placed < tiles; placed += 1) { expect(ground.advance(0)).toBe(false); }
    expect(ground.advance(0)).toBe(true);
    const coarseRock = ground.root.children.find((child) => child.name === "terrain:rock-far");
    if (!(coarseRock instanceof BatchedMesh)) { throw new Error("coarse cliffs lost their separate material batch"); }
    expect(coarseRock.geometry.getAttribute("uv")).toBeDefined();
    for (const child of ground.root.children) {
      if (child instanceof BatchedMesh) { child.dispose(); }
    }
    expect(scene.surfaces.some((draw) => draw.layer === "rock")).toBe(true);
    for (const draw of [...near, ...far, ...scene.surfaces]) {
      const count = draw.positions.length / 3;
      expect([draw.normals.length, draw.colors.length, draw.uvs.length, draw.tangents.length, draw.alpha.length]).toEqual([count * 3, count * 3, count * 2, count * 4, count]);
      expect(draw.colors.every((channel) => channel >= 0 && channel <= 1)).toBe(true);
      expect(draw.indices.every((index) => index < count)).toBe(true);
    }
    expect(scene.batches.some((batch) => batch.node.emissive !== undefined)).toBe(true);
    expect(scene.water.length).toBeGreaterThan(0);
    expect(scene.water.every((node) => node.opacity !== undefined && node.opacity < 1)).toBe(true);
    expect(scene.surfaceY(0, 0)).toBe(wasm.surfaceY(0, 0));
  });

  test("frames keep node IDs, move animated parts only with time and hide far groups", () => {
    const frame = new SceneryFrame(scene);
    const still = frame.nodes([0, 5, 0], { seconds: 3, animate: false });
    const again = frame.nodes([0, 5, 0], { seconds: 9, animate: false });
    expect(again.nodes).toEqual(still.nodes);
    const moving = frame.nodes([0, 5, 0], { seconds: 9, animate: true });
    expect(moving.nodes.map((node) => node.id)).toEqual(still.nodes.map((node) => node.id));
    expect(moving.nodes).not.toEqual(still.nodes);
    expect(new Set(still.nodes.map((node) => node.id)).size).toBe(still.nodes.length);
    const far = frame.nodes([5_000, 5, 5_000], { seconds: 0, animate: false });
    expect(far.visibleBatches).toBeLessThan(still.visibleBatches);
    const [batch] = scene.batches.filter((candidate) => candidate.cull === "near");
    expect(batch!.reach).toBe(75); // `Cull::Near.reach()`, through the static-scene layout
    const reach = batch!.reach + batch!.radius;
    expect(batchVisible(batch!, batch!.center[0] + reach - 0.01, batch!.center[1])).toBe(true);
    expect(batchVisible(batch!, batch!.center[0] + reach + 0.01, batch!.center[1])).toBe(false);
  });

  test("an export of another format or content revision fails closed", () => {
    const content = (layout: object): StaticSceneContent => ({
      ...world.staticScene,
      staticScene: () => JSON.stringify(layout),
    });
    const real = JSON.parse(world.staticScene.staticScene());
    expect(() => buildSceneryScene(world.scenery, content({ ...real, format: "other" }))).toThrow("Invalid static scene");
    expect(() => buildSceneryScene(world.scenery, content({ ...real, prefix: "scenery:1:0" }))).toThrow("Invalid static scene");
  });
  test("textured cave roofs keep the shared cutaway in the ground material batch", () => {
    const roof = scene.cutaways.find((surface) => surface.model[14]! < -120);
    if (!roof) { throw new Error("Redbrand's textured roof is missing"); }
    expect(roof.draw.layer).toBe("rock");
    const vertices = roof.draw.positions.length / 3;
    expect(roof.draw.uvs.length).toBe(vertices * 2);
    expect(roof.draw.tangents.length).toBe(vertices * 4);
    const empty: TerrainStreamSource = {
      count: () => 0, far: () => new Float32Array(), near: () => new Float32Array(),
      update: () => new Uint32Array([0, 0]),
    };
    const ground = new Ground(empty, [], [roof]);
    expect(ground.advance()).toBe(true);
    const batch = ground.root.children.find((child) => child instanceof BatchedMesh);
    if (!(batch instanceof BatchedMesh)) { throw new Error("roof did not enter the material batch"); }
    ground.update([64, 30, -138], scene.shown([64, 11, -138], { outpost: false, settlementProps: false, nature: false, limestone: false, climbing: false, crag: false, workings: false, fortress: false }));
    expect(batch.getVisibleAt(0)).toBe(false);
    ground.update([64, 30, -138], scene.shown(null, { outpost: false, settlementProps: false, nature: false, limestone: false, climbing: false, crag: false, workings: false, fortress: false }));
    expect(batch.getVisibleAt(0)).toBe(true);
    batch.dispose();
  });
});

// #526: nothing decodes a group's geometry until it is resident; a frame without residency info lists every batch.
test("static geometry decodes on first read and resident-filtered frames omit the rest", () => {
  const lazy = buildSceneryScene(world.scenery, world.staticScene);
  const frame = new SceneryFrame(lazy);
  const all = frame.nodes([0, 5, 0], { seconds: 0, animate: false });
  expect(all.instanceBatches.length).toBe(lazy.instanceBatches.length);
  const none = frame.nodes([0, 5, 0], { seconds: 0, animate: false, resident: () => false });
  expect(none.instanceBatches).toEqual([]);
  const [resident] = lazy.instanceBatches;
  const one = frame.nodes([0, 5, 0], { seconds: 0, animate: false, resident: (group) => group === resident!.group });
  expect(one.instanceBatches.length).toBe(1);
  expect(one.instanceBatches[0]!.geometry.kind).toBe("mesh");
  expect(lazy.batches[0]!.node.geometry.kind).toBe("mesh");
  expect(lazy.batches[0]!.buffers().positions.length).toBe(lazy.batches[0]!.node.geometry.positions.length * 3);
});

// The Battle Royale arena streams its own static groups through the same Streamer (#526).
test("the arena's static groups stream from the arena scene", () => {
  const presentation = new wasm.ArenaPresentation();
  const layout = JSON.parse(presentation.staticScene()) as { groups: { min: [number, number] }[] };
  const stream = presentation.groupStream();
  const update = stream.update(0, 2, 0, false, false, false, false, false, false, Uint32Array.from(presentation.dressedProps()));
  const built = Array.from(update.subarray(1, 1 + update[0]!));
  expect(built.length).toBeGreaterThan(0);
  expect(built.every((group) => group < layout.groups.length)).toBe(true);
});

// #1011: the nature and limestone bundles load independently, so each keeps its own stand-ins until it is drawn.
test("nature and limestone stand-ins each wait for their own bundle", () => {
  const frame = new SceneryFrame(scene);
  const groups = [...scene.batches, ...scene.instanceBatches];
  const none = { outpost: false, settlementProps: false, nature: false, limestone: false, climbing: false, crag: false, workings: false, fortress: false };
  // Each group's visibility from `eye` while the bundles in `drawn` are loaded.
  const visible = (eye: readonly [number, number, number], drawn: { nature: boolean; limestone: boolean }) => {
    const shown = frame.nodes(eye, { seconds: 0, animate: false, kits: { ...none, ...drawn } });
    return [...shown.nodes.slice(0, scene.batches.length), ...shown.instanceBatches].map((node) => node.visible !== false);
  };
  for (const [ready, pending] of [["nature", "limestone"], ["limestone", "nature"]] as const) {
    const at = groups.find((group) => group.fallback === pending)!;
    const eye = [at.center[0], 5, at.center[1]] as const;
    const before = visible(eye, { nature: false, limestone: false });
    const after = visible(eye, { nature: ready === "nature", limestone: ready === "limestone" });
    const stand = (kit: string, shown: boolean[]) => groups.flatMap((group, index) => group.fallback === kit && before[index] ? [shown[index]] : []);
    // The pending bundle's stand-ins near the eye stay; the ready bundle's go.
    expect(stand(pending, after).length).toBeGreaterThan(0);
    expect(stand(pending, after).every(Boolean)).toBe(true);
    expect(stand(ready, after).some(Boolean)).toBe(false);
  }
});

// #1598: Greyhaven ground 4's brook fences collide as their own pieces, whose surfaces are drawn on the rock layer as the
// settlement props' stand-ins. Each stays a batch, so it goes once the props draw, instead of a rock slab over the fence.
test("a kit's stand-in on the rock layer goes once its kit draws", () => {
  type Layout = { groups: { fallback?: string; instanced: boolean; draws: { ground?: unknown }[] }[] };
  const layout = JSON.parse(world.staticScene.staticScene()) as Layout;
  const rocky = layout.groups.flatMap((group, index) =>
    group.fallback === "settlementProps" && !group.instanced && group.draws[0]?.ground ? [index] : []);
  expect(rocky.length).toBeGreaterThan(0);
  const batches = scene.batches.flatMap((batch, index) => rocky.includes(batch.group) ? [{ batch, index }] : []);
  expect(batches.length).toBe(rocky.length);
  const frame = new SceneryFrame(scene);
  const none = { outpost: false, settlementProps: false, nature: false, limestone: false, climbing: false, crag: false, workings: false, fortress: false };
  for (const { batch, index } of batches.slice(0, 5)) {
    const eye = [batch.center[0], 5, batch.center[1]] as const;
    const shown = (settlementProps: boolean) =>
      frame.nodes(eye, { seconds: 0, animate: false, kits: { ...none, settlementProps } }).nodes[index]!.visible !== false;
    expect(shown(false)).toBe(true);
    expect(shown(true)).toBe(false);
  }
});

// The `scenery-frame` budget (#1091, `.performance/contract.json`): a frame reuses each resident instance batch's shown
// or hidden renderer batch instead of copying every one of the world's instance batches again. `support/work/scenery-frame.ts`
// measures it; `scripts/work-evidence.ts` emits the same measurement (#1120).
for (const frames of [16, 64, 256]) {
  test(`${frames} warm scenery frames build no instance-batch view`, () => {
    const { firstViews, built, reused } = warmSceneryFrames(scene, frames);
    // The first frame builds one view per resident batch, shown or hidden.
    expect(firstViews).toBe(scene.instanceBatches.length);
    expect({ built, reused }).toEqual({ built: 0, reused: true });
  });
}

test("an instance batch keeps one shown and one hidden view whatever the eye does", () => {
  const frame = new SceneryFrame(scene);
  const near = frame.nodes([0, 5, 0], { seconds: 0, animate: false });
  const far = frame.nodes([5_000, 5, 5_000], { seconds: 0, animate: false });
  const back = frame.nodes([0, 5, 0], { seconds: 0, animate: false });
  const toggled = near.instanceBatches.filter((batch, index) => batch.visible !== far.instanceBatches[index]!.visible).length;
  expect(toggled).toBeGreaterThan(0);
  expect(frame.viewsBuilt).toBe(scene.instanceBatches.length + toggled);
  expect(back.instanceBatches.every((batch, index) => batch === near.instanceBatches[index])).toBe(true);
  // A view is a plain copy of its batch with its visibility, as before (#1091).
  const [view] = near.instanceBatches;
  const [{ batch }] = scene.instanceBatches;
  expect({ ...view, visible: undefined }).toEqual({ ...batch, visible: undefined });
});
