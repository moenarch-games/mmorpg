// Greyhaven waterside masonry (kits/greyhaven-masonry.md): the recipe builds a verified gltf-resources-v1 bundle of the
// kit's pieces on one stone atlas, each with LODs that at least halve, collision, and snap or attach nodes on the grid.
// The build skips unless ASSET_TOOLING_BLENDER names a Blender.
import { BUDGET } from "../greyhaven-masonry.ts";
import test from "node:test";
import assert from "node:assert/strict";
import os from "node:os";
import path from "node:path";
import { mkdtemp, readFile, readdir, rm } from "node:fs/promises";
import { verifyAssetBundleTar } from "asset-tooling/asset-bundle-pack.ts";
import { GLTF_RESOURCES_BUNDLE_PROFILE, readAssetBundleAttachment, verifyAssetBundle } from "asset-tooling/asset-bundle.ts";
import {
  MASONRY_BAKED_MATERIAL, MASONRY_DESCRIPTOR_ATTACHMENT, MASONRY_HIGH_TO_LOW, MASONRY_MATERIAL, MASONRY_PIECES, MASONRY_RELEASE, MASONRY_TRIANGLE_BUDGET,
  buildGreyhavenMasonry, createMasonrySpec, masonryKey, masonryVariants, type MasonryPiece,
} from "../greyhaven-masonry.ts";
import { kitBudget, kitBudgetViolations, kitCost } from "asset-tooling/game-kit.ts";
import { emptyTranslation } from "asset-tooling/kit-bundle.ts";

const near = (a: number, b: number, tolerance = 1e-4) => Math.abs(a - b) <= tolerance;
const onGrid = (value: number, step: number) => near(value / step, Math.round(value / step));

test("the masonry spec runs the packaged recipe for exactly one piece and level", () => {
  const spec = createMasonrySpec({ piece: "steps-h15", level: 1, scriptSha256: "a".repeat(64), commonSha256: "b".repeat(64), blenderVersion: "5.2.2" });
  assert.deepEqual(spec.parameters, { blenderVersion: "5.2.2", arguments: { schemaVersion: 1, piece: "steps-h15", level: 1 } });
  assert.equal(spec.assetId, "greyhaven-masonry.kit.steps-h15");
  assert.equal(MASONRY_RELEASE, "greyhaven-masonry");
  assert.deepEqual(masonryVariants("cap-1m"), ["default", "lod1"], "the coping alone has no third level that would halve");
});

test("the recipe builds a verified kit on one atlas, on the grid, with collision and LODs", {
  skip: process.env.ASSET_TOOLING_BLENDER ? false : "set ASSET_TOOLING_BLENDER to a Blender (snap Blender: TMPDIR under $HOME)", timeout: 2_400_000,
}, async () => {
  const outDir = await mkdtemp(path.join(os.tmpdir(), "greyhaven-masonry-"));
  try {
    const built = await buildGreyhavenMasonry({ outDir });
    await verifyAssetBundleTar(await readFile(built.tar), { sha256: built.tarSha256, ref: built.exportRef });
    const { manifest } = await verifyAssetBundle(built.bundleDir, built.exportRef, { profile: GLTF_RESOURCES_BUNDLE_PROFILE });
    assert.deepEqual(manifest.assets.map((entry) => `${entry.key}#${entry.variant}`).sort(),
      MASONRY_PIECES.flatMap((piece) => masonryVariants(piece).map((variant) => `${masonryKey(piece)}#${variant}`)).sort());

    // One opaque material on one atlas of colour, normal and roughness, stored once as KTX2, inside the cost limit; each
    // high-to-low piece (#1038) adds its own material: the atlas plus its bake (normal and occlusion), two more files.
    const highToLow = Object.keys(MASONRY_HIGH_TO_LOW) as MasonryPiece[];
    const resources = await readdir(path.join(built.bundleDir, "resources"));
    assert.equal(resources.filter((name) => name.endsWith(".png")).length, 0);
    assert.equal(resources.filter((name) => name.endsWith(".ktx2")).length, 3 + 2 * highToLow.length);
    const cost = await kitCost(built.bundleDir);
    assert.deepEqual(cost.materials, [MASONRY_MATERIAL, ...highToLow.map((piece) => `${MASONRY_BAKED_MATERIAL}.${piece}`)].sort());
    assert.equal(cost.maxima.drawCalls, 1);
    assert.deepEqual(kitBudgetViolations(cost, kitBudget(BUDGET)), []);

    // mmorpg's lit material reads tangents and COLOR_0; the kit's damp, wet and moss tints are COLOR_0. A high-to-low
    // piece's normal map is in object space on TEXCOORD_1 and needs no tangents.
    for (const [piece, document] of Object.entries(built.documents)) {
      const baked = highToLow.includes(piece as MasonryPiece);
      for (const mesh of document.getRoot().listMeshes()) for (const primitive of mesh.listPrimitives()) {
        assert.equal(!!primitive.getAttribute("TANGENT"), !baked, `${piece} has tangents unless its normal map is in object space`);
        assert.ok(primitive.getAttribute("COLOR_0"), `${piece} has COLOR_0`);
        assert.equal(!!primitive.getAttribute("TEXCOORD_1"), baked, `${piece}: TEXCOORD_1 only where a bake reads it`);
        if (!baked) continue;
        const material = primitive.getMaterial()!;
        assert.deepEqual(material.getExtras(), { normalMapSpace: "object" });
        assert.equal(material.getNormalTextureInfo()!.getTexCoord(), 1);
        assert.equal(material.getOcclusionTextureInfo()!.getTexCoord(), 1);
        assert.equal(material.getBaseColorTextureInfo()!.getTexCoord(), 0, `${piece}: the atlas stays on TEXCOORD_0`);
      }
    }

    const descriptor = JSON.parse((await readAssetBundleAttachment(built.bundleDir, manifest, masonryKey(MASONRY_PIECES[0]), "default", MASONRY_DESCRIPTOR_ATTACHMENT)).toString("utf8"));
    assert.equal(descriptor.assets.length, MASONRY_PIECES.length);
    for (const piece of highToLow) {
      const entry = descriptor.assets.find((asset: any) => asset.role === piece).highToLow;
      // A detailed source many times the game mesh, the levels at the recipe's own budgets, one bake at about 1 cm.
      assert.ok(entry.source.triangles > 50 * entry.levels[0].triangles, `${piece}: source ${entry.source.triangles}, LOD0 ${entry.levels[0].triangles}`);
      assert.equal(entry.maps.texCoord, 1);
      assert.ok(entry.maps.texelMetres <= 0.0125, `${piece}: ${entry.maps.texelMetres} m per texel`);
    }
    const byRole = Object.fromEntries(descriptor.assets.map((asset: any) => [asset.role, asset]));
    for (const asset of descriptor.assets) {
      const family = asset.family as string;
      // Walls, steps and abutments are walkable solids; riffles are walked through.
      if (asset.role.startsWith("riffle")) assert.equal(asset.collision, "none", `${asset.key} is walk-through`);
      else assert.ok(asset.collisionProxies?.length || asset.collisionMesh?.triangles.length, `${asset.key} declares its collision`);
      if (asset.collisionMesh) assert.ok(asset.collisionMesh.triangles.length <= 240, `${asset.key}: collision mesh within 240 triangles`);
      for (const proxy of asset.collisionProxies ?? []) assert.equal(proxy.tag, "solid", `${asset.key}: ${proxy.name} is solid`);
      const budget = family === "foundation" && asset.role.startsWith("foundation") ? MASONRY_TRIANGLE_BUDGET.foundation
        : family === "bed" ? MASONRY_TRIANGLE_BUDGET.stones : MASONRY_TRIANGLE_BUDGET.modular;
      const levels = asset.lods.levels;
      assert.ok(levels[0].triangles <= budget, `${asset.key}: ${levels[0].triangles} triangles over ${budget}`);
      for (let i = 1; i < levels.length; i += 1) {
        assert.ok(levels[i].triangles * 2 <= levels[i - 1].triangles, `${asset.key}: ${levels[i].variant} ${levels[i].triangles} is at most half of ${levels[i - 1].triangles}`);
      }
      assert.ok(levels[0].referenceMaxDistance >= 60, `${asset.key}: full detail to at least 60 m`);
      assert.equal(levels.at(-1).minScreenSize, 0);
      // Snap and attach nodes are in the GLB where the descriptor says, on the 0.5 m grid along straight modules.
      const document = built.documents[asset.role as keyof typeof built.documents];
      for (const socket of asset.sockets ?? []) {
        const at = emptyTranslation(document, socket.name);
        assert.ok(socket.position.every((value: number, k: number) => near(value, at[k]!, 1e-3)), `${asset.key}: ${socket.name} at ${at}`);
      }
      if (asset.module?.axis === "x") {
        assert.ok(onGrid(asset.module.length, 0.5), `${asset.key}: its length is on the 0.5 m grid`);
        for (const socket of (asset.sockets ?? []).filter((s: any) => s.name.startsWith("socket.snap."))) {
          assert.ok(onGrid(socket.position[0], 0.5) && near(socket.yawDegrees, 0), `${asset.key}: ${socket.name} on the grid, facing +Z`);
        }
      }
      // Wall, flight and pier heights step by risers; the coping alone is one 0.16 m course.
      if (asset.module?.height && !asset.role.startsWith("cap-")) assert.ok(onGrid(asset.module.height, 0.25), `${asset.key}: its height is on the 0.25 m grid`);
    }
    // Neighbours meet: a 2 m wall's snap nodes are its ends, and a flight replaces it exactly.
    assert.deepEqual(byRole["wall-2m-h15"].sockets.map((s: any) => s.position), [[-1, 0, 0], [1, 0, 0]]);
    assert.deepEqual(byRole["steps-h15"].sockets.filter((s: any) => s.name.startsWith("socket.snap.")).map((s: any) => s.position), [[-1, 0, 0], [1, 0, 0]]);
    assert.deepEqual(byRole["steps-h20"].sockets.find((s: any) => s.name === "socket.attach.landing").position, [0, -1.75, 0], "the landing goes one riser above the bed");
    // Two 45 degree curves make a 90 degree bend whose ends are on the grid, concentric with a 3 m channel.
    const outer = byRole["curve-outer-h10"].sockets;
    assert.ok(near(Math.abs(outer[0].yawDegrees - outer[1].yawDegrees), 45, 1e-3));
    assert.equal(byRole["curve-outer-h10"].module.faceRadius - byRole["curve-inner-h10"].module.faceRadius, 3);
    // The abutment carries the 2.2 m footbridge with room to spare, and the foundations fit the Outpost footprints.
    assert.ok(byRole["abutment-h15"].module.width >= byRole["abutment-h15"].module.bridge.width + 0.6);
    assert.deepEqual(byRole["foundation-8x6"].module.footprint, [8, 6]);
    assert.ok(near(byRole["foundation-8x6"].footprint.width, 8 + 2 * byRole["foundation-8x6"].module.proud + 0.06, 0.02));
  } finally {
    await rm(outDir, { recursive: true, force: true });
  }
});
