// Limestone caves (kits/limestone-caves.md, #559): the recipe builds a verified gltf-resources-v1 bundle of twelve pieces on two tiling
// materials, whose modules declare their openings and end exactly on the shared arch, whose LODs at least halve and whose rebuild is
// byte-identical. The build skips unless ASSET_TOOLING_BLENDER names a Blender.
import { BUDGET } from "../limestone-caves.ts";
import test from "node:test";
import assert from "node:assert/strict";
import os from "node:os";
import path from "node:path";
import { mkdtemp, readFile, readdir, rm } from "node:fs/promises";
import type { Document } from "asset-tooling/gltf.ts";
import { Matrix4, Ray, Vector3 } from "three";
import { verifyAssetBundleTar } from "asset-tooling/asset-bundle-pack.ts";
import { GLTF_RESOURCES_BUNDLE_PROFILE, readAssetBundleAttachment, verifyAssetBundle } from "asset-tooling/asset-bundle.ts";
import { CAVE_DESCRIPTOR_ATTACHMENT, CAVE_LOD_DISTANCES, CAVE_MATERIALS, CAVE_PIECES, CAVE_RELEASE, CAVE_TRIANGLE_BUDGET, CAVE_VARIANTS, buildLimestoneCaves, caveKey, createCaveSpec } from "../limestone-caves.ts";
import { kitBudget, kitBudgetViolations, kitCost } from "asset-tooling/game-kit.ts";
import { scaledLodDistances } from "asset-tooling/kit-bundle.ts";

const HALF = 2.15, TALL = 3.3, OVERLAP = 0.25;

type Triangle = readonly [Vector3, Vector3, Vector3];
type CollisionMesh = { vertices: [number, number, number][]; triangles: [number, number, number][] };

function renderTriangles(document: Document, offset: Vector3): Triangle[] {
  const triangles: Triangle[] = [];
  const scene = document.getRoot().getDefaultScene() ?? document.getRoot().listScenes()[0]!;
  scene.traverse((node) => {
    const world = new Matrix4().fromArray(node.getWorldMatrix());
    for (const primitive of node.getMesh()?.listPrimitives() ?? []) {
      const positions = primitive.getAttribute("POSITION")!;
      const indices = primitive.getIndices()?.getArray();
      const vertices = Array.from({ length: positions.getCount() }, (_, i) => new Vector3()
        .fromArray(positions.getElement(i, [0, 0, 0])).applyMatrix4(world).add(offset));
      for (let i = 0; i < (indices?.length ?? vertices.length); i += 3) {
        triangles.push([vertices[indices?.[i] ?? i]!, vertices[indices?.[i + 1] ?? i + 1]!, vertices[indices?.[i + 2] ?? i + 2]!]);
      }
    }
  });
  return triangles;
}

function collisionTriangles(mesh: CollisionMesh, offset: Vector3): Triangle[] {
  const vertices = mesh.vertices.map((vertex) => new Vector3(...vertex).add(offset));
  return mesh.triangles.map(([a, b, c]) => [vertices[a]!, vertices[b]!, vertices[c]!]);
}

function assertClearMouthJoin(mouth: Triangle[], room: Triangle[], socket: Vector3, label: string) {
  const joined = [...mouth, ...room];
  const hit = new Vector3();
  function clearRay(x: number, y: number, start: number, end: number) {
    const ray = new Ray(socket.clone().add(new Vector3(x, y, start)), new Vector3(0, 0, -1));
    for (const [a, b, c] of joined) {
      const crossing = ray.intersectTriangle(a, b, c, false, hit);
      assert.ok(!crossing || crossing.z < socket.z + end, `${label}: corridor blocked at ${hit.toArray()}`);
    }
  }
  // Cross the join and continue well into the chamber. Checking only the socket
  // plane missed the disconnected exterior rock farther inside the next module.
  for (const x of [-0.55, 0, 0.55]) for (const y of [0.18, 0.45, 0.75, 1.05, 1.35, 1.65, 1.95, 2.25]) {
    clearRay(x, y, 2.5, -5.5);
  }
  for (const [x, y] of [[-1.95, 0.18], [1.95, 0.18], [0, 2.95]] as const) clearRay(x, y, 0.7, -0.7);
  const rear = Math.min(...mouth.flatMap((triangle) => triangle.map((vertex) => vertex.z)));
  assert.ok(rear >= socket.z - OVERLAP - 0.04, `${label}: mound overhangs its socket at z=${rear}`);
}

test("the cave spec runs the packaged recipe for exactly one piece", () => {
  const spec = createCaveSpec({
    piece: "ramp", recipeSha256: { script: "a".repeat(64), outcrop: "b".repeat(64), common: "c".repeat(64) },
    inputSha256: { rockColour: "d".repeat(64), rockHeight: "e".repeat(64), gravelColour: "f".repeat(64), earthColour: "0".repeat(64) }, blenderVersion: "5.2.2",
  });
  assert.deepEqual(spec.parameters, { blenderVersion: "5.2.2", arguments: { schemaVersion: 1, piece: "ramp" } });
  assert.equal(spec.assetId, "limestone-caves.kit.ramp");
  assert.equal(CAVE_RELEASE, "limestone-caves");
});

test("the recipe builds a verified, reproducible kit whose modules meet on the shared arch", {
  skip: process.env.ASSET_TOOLING_BLENDER ? false : "set ASSET_TOOLING_BLENDER to a Blender (snap Blender: TMPDIR under $HOME)", timeout: 1_500_000,
}, async () => {
  const outDir = await mkdtemp(path.join(os.tmpdir(), "limestone-caves-"));
  const rebuildDir = await mkdtemp(path.join(os.tmpdir(), "limestone-caves-rebuild-"));
  try {
    const built = await buildLimestoneCaves({ outDir });
    await verifyAssetBundleTar(await readFile(built.tar), { sha256: built.tarSha256, ref: built.exportRef });
    const { manifest } = await verifyAssetBundle(built.bundleDir, built.exportRef, { profile: GLTF_RESOURCES_BUNDLE_PROFILE });
    assert.deepEqual(manifest.assets.map((entry) => `${entry.key}#${entry.variant}`).sort(),
      CAVE_PIECES.flatMap((piece) => CAVE_VARIANTS.map((variant) => `${caveKey(piece)}#${variant}`)).sort());

    const resources = await readdir(path.join(built.bundleDir, "resources"));
    assert.equal(resources.filter((name) => name.endsWith(".png") || name.endsWith(".jpg")).length, 0);
    assert.equal(resources.filter((name) => name.endsWith(".ktx2")).length, 4, "a colour and a normal map for rock and for floor");
    const cost = await kitCost(built.bundleDir);
    assert.deepEqual([...cost.materials].sort(), [...CAVE_MATERIALS]);
    assert.deepEqual(kitBudgetViolations(cost, kitBudget(BUDGET)), []);
    assert.ok(cost.maxima.triangles <= CAVE_TRIANGLE_BUDGET, `${cost.maxima.triangles} triangles`);

    const d = JSON.parse((await readAssetBundleAttachment(built.bundleDir, manifest, caveKey(CAVE_PIECES[0]), "default", CAVE_DESCRIPTOR_ATTACHMENT)).toString("utf8"));
    assert.equal(d.assets.length, CAVE_PIECES.length);
    for (const entry of d.assets) {
      const [lod0, lod1, lod2] = entry.lods.levels;
      assert.ok(lod1.triangles * 2 <= lod0.triangles && lod2.triangles * 2 <= lod1.triangles, `${entry.role}: LODs ${lod0.triangles} ${lod1.triangles} ${lod2.triangles} at least halve`);
      assert.deepEqual(entry.lods.levels.map((level: any) => level.referenceMaxDistance), [...scaledLodDistances(CAVE_LOD_DISTANCES, entry.bounds), null]);
      if (entry.role.startsWith("spikes")) continue;
      assert.ok(entry.openings.length >= 1, `${entry.role} has openings`);
      assert.ok(entry.collisionMesh.triangles.length <= 430, `${entry.role}: ${entry.collisionMesh.triangles.length} collision triangles`);
      for (const opening of entry.openings) {
        assert.equal(opening.width, 4);
        assert.equal(opening.height, 3);
        assert.equal(Math.abs(opening.facing[0]) + Math.abs(opening.facing[2]), 1, `${entry.role}: ${opening.name} faces along an axis`);
      }
    }
    const byRole = Object.fromEntries(d.assets.map((entry: any) => [entry.role, entry]));
    const north = byRole.mouth.openings.find((opening: { name: string }) => opening.name === "north");
    const south = byRole["room-small"].openings.find((opening: { name: string }) => opening.name === "south");
    const mouthSocket = new Vector3().fromArray(north.position);
    const roomOffset = mouthSocket.clone().sub(new Vector3().fromArray(south.position));
    assert.deepEqual(north.facing, [0, 0, -1]);
    assert.deepEqual(south.facing, [0, 0, 1]);
    assertClearMouthJoin(renderTriangles(built.documents.mouth, new Vector3()),
      renderTriangles(built.documents["room-small"], roomOffset), mouthSocket, "render mesh");
    assertClearMouthJoin(collisionTriangles(byRole.mouth.collisionMesh, new Vector3()),
      collisionTriangles(byRole["room-small"].collisionMesh, roomOffset), mouthSocket, "collision mesh");
    assert.deepEqual(byRole.tunnel.openings.map((opening: any) => opening.position), [[0, 0, 4], [0, 0, -4]]);
    assert.deepEqual(byRole.ramp.openings.map((opening: any) => opening.position[1]), [0, -4], "the ramp drops 4 m");
    assert.equal(byRole["room-large"].openings.length, 4);
    assert.equal(byRole["spikes-roof"].collision, "none");

    for (const piece of CAVE_PIECES) for (const mesh of built.documents[piece].getRoot().listMeshes()) for (const primitive of mesh.listPrimitives()) {
      // mmorpg's lit material needs both, or a piece renders black up close.
      assert.ok(primitive.getAttribute("COLOR_0") && primitive.getAttribute("TANGENT"), `${piece} has vertex colours and tangents`);
    }
    // Every vertex at the end of a passage sits on the one arch, so neighbouring modules meet.
    for (const piece of ["tunnel", "ramp"] as const) {
      let rim = 0;
      for (const mesh of built.documents[piece].getRoot().listMeshes()) for (const primitive of mesh.listPrimitives()) {
        const position = primitive.getAttribute("POSITION")!;
        for (let i = 0, p = [0, 0, 0]; i < position.getCount(); i += 1) {
          position.getElement(i, p);
          if (Math.abs(Math.abs(p[2]!) - (4 + OVERLAP)) > 1e-3) continue;
          rim += 1;
          const rise = p[1]! - (piece === "ramp" && p[2]! < 0 ? -4 : 0);
          if (rise < 0.08) assert.ok(Math.abs(p[0]!) <= HALF + 1e-3, `${piece}: floor rim ${p}`);
          else assert.ok(Math.abs(Math.hypot(p[0]! / HALF, rise / TALL) - 1) < 1e-3, `${piece}: rim vertex ${p} is on the arch`);
        }
      }
      assert.ok(rim >= 20, `${piece} has a rim at each end (${rim} vertices)`);
    }

    const rebuilt = await buildLimestoneCaves({ outDir: rebuildDir });
    assert.equal(rebuilt.tarSha256, built.tarSha256, "two builds give identical tars");
  } finally {
    await rm(outDir, { recursive: true, force: true });
    await rm(rebuildDir, { recursive: true, force: true });
  }
});
