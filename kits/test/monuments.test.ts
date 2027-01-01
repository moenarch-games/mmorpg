// Monuments (kits/monuments.md, #550, #975): the recipe builds a verified gltf-resources-v1 bundle of nine pieces on three atlas pages, whose
// solid pieces carry box collision on the footprints a game places them by, whose LODs at least halve, scale with size and meet the
// kit LOD policy (#960), whose walk-in mausoleum is a real room with
// a separate roof, and whose rebuild is byte-identical. The build skips unless ASSET_TOOLING_BLENDER names a Blender.
import { BUDGET } from "../monuments.ts";
import test from "node:test";
import assert from "node:assert/strict";
import os from "node:os";
import path from "node:path";
import { mkdtemp, readFile, readdir, rm } from "node:fs/promises";
import { verifyAssetBundleTar } from "asset-tooling/asset-bundle-pack.ts";
import { GLTF_RESOURCES_BUNDLE_PROFILE, readAssetBundleAttachment, verifyAssetBundle } from "asset-tooling/asset-bundle.ts";
import { MONUMENT_DESCRIPTOR_ATTACHMENT, MONUMENT_FOOTPRINTS, MONUMENT_LOD_BAKE, MONUMENT_LOD_DISTANCES, MONUMENT_MATERIALS, MONUMENT_PARTS, MONUMENT_RELEASE, MONUMENT_SURFACE_DETAIL, buildMonuments, createMonumentSpec, monumentKey } from "../monuments.ts";
import { mossCoverage } from "asset-tooling/surface-detail.ts";
import { kitBudget, kitBudgetViolations, kitCost } from "asset-tooling/game-kit.ts";
import { scaledLodDistances } from "asset-tooling/kit-bundle.ts";
import { KIT_LOD_POLICY, checkLodChain } from "asset-tooling/kit-lod-policy.ts";
import { LOD_BAKE_RULE } from "asset-tooling/lod-bake.ts";

const box = (proxy: any) => ({ min: proxy.center.map((c: number, i: number) => c - proxy.size[i] / 2), max: proxy.center.map((c: number, i: number) => c + proxy.size[i] / 2) });

test("the monument spec runs the packaged recipe for exactly one piece", () => {
  const spec = createMonumentSpec({
    part: "statue", recipeSha256: { script: "a".repeat(64), outcrop: "b".repeat(64), limestone: "c".repeat(64), gravestones: "d".repeat(64) },
    inputSha256: { rockColour: "e".repeat(64), rockHeight: "f".repeat(64), mossColour: "0".repeat(64) }, blenderVersion: "5.2.2",
  });
  assert.deepEqual(spec.parameters, { blenderVersion: "5.2.2", arguments: { schemaVersion: 1, part: "statue" } });
  assert.equal(spec.assetId, "monuments.kit.statue");
  assert.equal(MONUMENT_RELEASE, "monuments");
});

test("the recipe builds a verified, reproducible kit on three atlas pages within its limits", {
  skip: process.env.ASSET_TOOLING_BLENDER ? false : "set ASSET_TOOLING_BLENDER to a Blender (snap Blender: TMPDIR under $HOME)", timeout: 5_400_000,
}, async () => {
  const outDir = await mkdtemp(path.join(os.tmpdir(), "monuments-"));
  const rebuildDir = await mkdtemp(path.join(os.tmpdir(), "monuments-rebuild-"));
  try {
    const built = await buildMonuments({ outDir });
    await verifyAssetBundleTar(await readFile(built.tar), { sha256: built.tarSha256, ref: built.exportRef });
    const { manifest } = await verifyAssetBundle(built.bundleDir, built.exportRef, { profile: GLTF_RESOURCES_BUNDLE_PROFILE });
    assert.deepEqual(manifest.assets.map((entry) => `${entry.key}#${entry.variant}`).sort(),
      (built.descriptor.assets as any[]).flatMap((entry) => [...entry.lodChain.levels, ...entry.lodBake.levels].map((level: any) => `${entry.key}#${level.variant}`)).sort(), "each piece ships its chain's levels and their baked variants");
    assert.deepEqual((built.descriptor.assets as any[]).map((entry) => entry.key).sort(), MONUMENT_PARTS.map(monumentKey).sort());

    const resources = await readdir(path.join(built.bundleDir, "resources"));
    assert.equal(resources.filter((name) => name.endsWith(".png") || name.endsWith(".jpg")).length, 0);
    assert.equal(resources.filter((name) => name.endsWith(".ktx2")).length, 3 * (MONUMENT_MATERIALS.length + 1), "colour, normal and roughness per page, and the baked page's colour, normal and ORM");
    const cost = await kitCost(built.bundleDir);
    assert.deepEqual([...cost.materials].sort(), [...MONUMENT_MATERIALS, MONUMENT_LOD_BAKE.material].sort());
    assert.deepEqual(kitBudgetViolations(cost, kitBudget(BUDGET)), []);
    assert.ok(cost.maxima.triangles <= 9000, `${cost.maxima.triangles} triangles is within the hero-object guide`);

    const d = JSON.parse((await readAssetBundleAttachment(built.bundleDir, manifest, monumentKey(MONUMENT_PARTS[0]), "default", MONUMENT_DESCRIPTOR_ATTACHMENT)).toString("utf8"));
    assert.equal(d.assets.length, MONUMENT_PARTS.length);
    assert.deepEqual(d.lodPolicy, KIT_LOD_POLICY);
    for (const entry of d.assets) {
      assert.deepEqual(entry.lodChain.levels.map((level: any) => level.variant).slice(0, 3), ["default", "lod1", "lod2"]);
      if (entry.lodChain.levels.length === 3) assert.ok(entry.lodChain.levels[2].triangles <= 64, `${entry.role}: the chain stops at lod2 only when it is irreducibly small`);
      assert.deepEqual(checkLodChain(entry.lodChain, { impostor: "forbidden" }), [], `${entry.role} meets the kit LOD policy`);
      // A game places the pieces by their footprints (mmorpg's Wolfrun ruins): they stay as #550 shipped them.
      const footprint = MONUMENT_FOOTPRINTS[entry.role as keyof typeof MONUMENT_FOOTPRINTS];
      assert.ok(Math.abs(entry.footprint.width - footprint[0]) < 0.06 && Math.abs(entry.footprint.depth - footprint[1]) < 0.06,
        `${entry.role}: footprint ${entry.footprint.width} x ${entry.footprint.depth}, shipped ${footprint.join(" x ")}`);
    }
    // Full detail baked onto the far hulls (#1024): each piece's lod2 and lod3 also ship baked, all on one page.
    assert.equal(d.lodBake.rule, LOD_BAKE_RULE);
    assert.deepEqual(d.lodBake.pages.map((page: any) => page.material), [MONUMENT_LOD_BAKE.material]);
    for (const entry of d.assets) {
      const far = entry.lodChain.levels.filter((level: any) => level.level in MONUMENT_LOD_BAKE.levels);
      assert.deepEqual(entry.lodBake.levels.map((level: any) => [level.level, level.variant, level.texels, level.material]),
        far.map((level: any) => [level.level, `${level.variant}.baked`, MONUMENT_LOD_BAKE.levels[level.level as keyof typeof MONUMENT_LOD_BAKE.levels], MONUMENT_LOD_BAKE.material]));
      entry.lodBake.levels.forEach((level: any, index: number) => assert.ok(Math.abs(level.triangles - far[index].triangles) <= far[index].triangles * 0.02,
        `${entry.role} ${level.level}: the baked level keeps the level's ${far[index].triangles} triangles (${level.triangles})`));
    }
    // mmorpg's lit material needs both, or a piece renders black up close.
    for (const part of MONUMENT_PARTS) for (const mesh of built.documents[part].getRoot().listMeshes()) for (const primitive of mesh.listPrimitives()) {
      assert.ok(primitive.getAttribute("COLOR_0") && primitive.getAttribute("TANGENT"), `${part} has vertex colours and tangents`);
    }
    // Shader surface detail (#1007): every page names its detail map and moss, each piece its own uvScale, and the moss
    // mask is in COLOR_0's alpha, varying over the piece.
    assert.deepEqual(Object.keys(d.surfaceDetail.materials).sort(), [...MONUMENT_MATERIALS, MONUMENT_LOD_BAKE.material].sort());
    for (const fields of Object.values(d.surfaceDetail.materials) as any[]) {
      assert.equal(fields.detailNormal.key, "surface-detail.stone-coursed");
      assert.equal(fields.moss.mask, "vertexColor.a");
    }
    for (const entry of d.assets) assert.equal(Object.keys(entry.surfaceDetail).length, 1, `${entry.role} has its own uvScale`);
    for (const part of MONUMENT_PARTS) {
      const colour = built.documents[part].getRoot().listMeshes()[0]!.listPrimitives()[0]!.getAttribute("COLOR_0")!;
      const alpha = Array.from({ length: colour.getCount() }, (_, i) => colour.getElement(i, [0, 0, 0, 0])[3]!);
      assert.ok(Math.max(...alpha) - Math.min(...alpha) > 0.1, `${part}'s moss mask varies`);
      // Clumps, never a sheet (mmorpg#1749's review): at most 40 % of a piece's tops are mossed, upright or (drums,
      // fallen columns) lying on their side.
      for (const up of [[0, 1, 0], [0, 0, -1]] as const) {
        const coverage = mossCoverage(built.documents[part], MONUMENT_SURFACE_DETAIL, up);
        assert.ok(coverage.tops <= 0.4 && coverage.surface <= 0.25, `${part} (up ${up}): ${JSON.stringify(coverage)}`);
      }
    }
    for (const entry of d.assets) {
      const [lod0, lod1, lod2] = entry.lods.levels;
      assert.ok(lod1.triangles * 2 <= lod0.triangles && lod2.triangles * 2 <= lod1.triangles, `${entry.role}: LODs ${lod0.triangles} ${lod1.triangles} ${lod2.triangles} at least halve`);
      assert.deepEqual(entry.lods.levels.map((level: any) => level.referenceMaxDistance), [...scaledLodDistances(MONUMENT_LOD_DISTANCES, entry.bounds), null]);
      if (entry.role === "mausoleum-walk-in-roof") {
        assert.equal(entry.collision, "none", "the roof is out of reach, and is hidden while a character is inside");
        continue;
      }
      assert.ok(entry.collisionProxies.length >= 1, `${entry.role} has collision`);
      for (const proxy of entry.collisionProxies) assert.ok(proxy.size.every((side: number) => side > 0.05), `${entry.role}: ${proxy.name} is a real box`);
    }

    const byRole = Object.fromEntries(d.assets.map((entry: any) => [entry.role, entry]));
    const walkIn = byRole["mausoleum-walk-in"];
    assert.equal(walkIn.interior.roof, "mausoleum-walk-in-roof", "the walk-in names its roof piece");
    const { center, size } = walkIn.interior.volume;
    const room = { min: center.map((c: number, i: number) => c - size[i] / 2), max: center.map((c: number, i: number) => c + size[i] / 2) };
    const proxies = Object.fromEntries(walkIn.collisionProxies.map((proxy: any) => [proxy.name, box(proxy)]));
    const halfDoor = 0.8;
    assert.ok(proxies["side-left"].max[0] <= room.min[0] + 0.1 && proxies["side-right"].min[0] >= room.max[0] - 0.1, "the side walls stand outside the room");
    assert.ok(proxies.back.max[2] <= room.min[2] + 0.1, "the back wall stands behind the room");
    assert.ok(proxies["pier-left"].max[0] <= -halfDoor + 0.05 && proxies["pier-right"].min[0] >= halfDoor - 0.05, "the piers leave the doorway open");
    assert.ok(proxies.lintel.min[1] >= 2.5, "a character can walk under the lintel");
    assert.ok(proxies.floor.max[1] < 0.4, "the floor is a low step");
    // The two pieces share one frame, so the roof lands on top of the walls.
    const roof = byRole["mausoleum-walk-in-roof"];
    assert.ok(Math.abs(roof.bounds.min[1] - walkIn.bounds.max[1]) < 0.15, `roof ${roof.bounds.min[1]} meets walls ${walkIn.bounds.max[1]}`);
    assert.ok(Math.abs((roof.bounds.min[0] + roof.bounds.max[0]) / 2) < 0.1, "the roof is centred in the shared frame");

    const rebuilt = await buildMonuments({ outDir: rebuildDir });
    assert.equal(rebuilt.tarSha256, built.tarSha256, "two builds give identical tars");
  } finally {
    await rm(outDir, { recursive: true, force: true });
    await rm(rebuildDir, { recursive: true, force: true });
  }
});
