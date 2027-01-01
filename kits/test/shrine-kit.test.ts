// Sunken shrine and cave kit (#345, kits/shrine-kit.md): the scripted Blender recipes build a verified
// gltf-resources-v1 bundle whose shrine modules sit on the 4 m grid, whose arch and cave passages stay open, whose cave
// modules join without seams and whose textures are stored once; the masonry (#981) keeps the shipped footprints and
// collision on the monuments' baked stone, with LOD chains that meet the kit LOD policy (#960). The build skips unless
// ASSET_TOOLING_BLENDER names a Blender.
import { BUDGET } from "../shrine-kit.ts";
import test from "node:test";
import assert from "node:assert/strict";
import os from "node:os";
import path from "node:path";
import { mkdtemp, readFile, readdir, rm } from "node:fs/promises";
import type { Document } from "asset-tooling/gltf.ts";
import { verifyAssetBundleTar } from "asset-tooling/asset-bundle-pack.ts";
import { GLTF_RESOURCES_BUNDLE_PROFILE, readAssetBundleAttachment, verifyAssetBundle } from "asset-tooling/asset-bundle.ts";
import { SHRINE_DESCRIPTOR_ATTACHMENT, SHRINE_DESCRIPTOR_SCHEMA, SHRINE_INLAY_MATERIAL, SHRINE_MASONRY, SHRINE_MASONRY_MATERIAL, SHRINE_PARTS, SHRINE_PROPS_MATERIAL, SHRINE_RELEASE, SHRINE_SURFACE_DETAIL, buildShrineKit, createShrineAssetSpec, shrineKey } from "../shrine-kit.ts";
import { kitBudget, kitBudgetViolations, kitCost } from "asset-tooling/game-kit.ts";
import { KIT_LOD_POLICY, checkLodChain } from "asset-tooling/kit-lod-policy.ts";
import { mossCoverage } from "asset-tooling/surface-detail.ts";

type Box = { min: number[]; max: number[] };
const overlaps = (a: Box, b: Box, epsilon = 1e-6) => [0, 1, 2].every((k) => a.min[k]! < b.max[k]! - epsilon && b.min[k]! < a.max[k]! - epsilon);
const proxyBox = (p: { center: number[]; size: number[] }): Box => ({ min: p.center.map((c, k) => c - p.size[k]! / 2), max: p.center.map((c, k) => c + p.size[k]! / 2) });
const schemaUrl = new URL("../../../asset-tooling/schemas/shrine-kit-descriptor-v3.schema.json", import.meta.url);

/** The subset of JSON Schema the descriptor schema uses: const, enum, type, required, additionalProperties, items, $ref. */
function conforms(schema: any, value: any, root: any, at = "$"): string[] {
  if (schema.$ref) return conforms(root.$defs[schema.$ref.split("/").pop()], value, root, at);
  if ("const" in schema) return value === schema.const ? [] : [`${at} is not ${schema.const}`];
  if (schema.enum) return schema.enum.includes(value) ? [] : [`${at} is not one of ${schema.enum}`];
  if (schema.type === "number" || schema.type === "integer") return typeof value === "number" && (schema.type === "number" || Number.isInteger(value)) ? [] : [`${at} is not a ${schema.type}`];
  if (schema.type === "string") return typeof value === "string" && (!schema.pattern || new RegExp(schema.pattern).test(value)) ? [] : [`${at} is not a matching string`];
  if (schema.type === "array") {
    if (!Array.isArray(value)) return [`${at} is not an array`];
    if ((schema.minItems ?? 0) > value.length || (schema.maxItems ?? Infinity) < value.length) return [`${at} has the wrong length`];
    return value.flatMap((item, i) => conforms(schema.items, item, root, `${at}[${i}]`));
  }
  if (schema.type === "object") {
    if (!value || typeof value !== "object" || Array.isArray(value)) return [`${at} is not an object`];
    const errors = (schema.required ?? []).filter((key: string) => !(key in value)).map((key: string) => `${at}.${key} is missing`);
    for (const [key, child] of Object.entries(value)) {
      if (schema.properties?.[key]) errors.push(...conforms(schema.properties[key], child, root, `${at}.${key}`));
      else if (schema.additionalProperties === false) errors.push(`${at}.${key} is not allowed`);
    }
    return errors;
  }
  return [];
}

/** Every vertex of a document in its module frame. */
function vertices(document: Document): number[][] {
  const out: number[][] = [];
  for (const node of document.getRoot().listNodes()) {
    const mesh = node.getMesh();
    if (!mesh) continue;
    const m = node.getWorldMatrix();
    for (const primitive of mesh.listPrimitives()) {
      const position = primitive.getAttribute("POSITION")!, p: number[] = [0, 0, 0];
      for (let i = 0; i < position.getCount(); i += 1) {
        position.getElement(i, p);
        out.push([0, 1, 2].map((k) => m[k]! * p[0]! + m[4 + k]! * p[1]! + m[8 + k]! * p[2]! + m[12 + k]!));
      }
    }
  }
  return out;
}

/** The (y, z) cross-section of a cave module's vertices at one open end, as sorted rounded keys. */
function endSection(document: Document, x: number) {
  return [...new Set(vertices(document).filter((v) => Math.abs(v[0]! - x) < 1e-4).map((v) => `${v[1]!.toFixed(3)},${v[2]!.toFixed(3)}`))].sort();
}

test("the shrine spec runs the packaged recipe with exactly one module", () => {
  const spec = createShrineAssetSpec({ part: "arch", scriptSha256: "a".repeat(64), commonSha256: "d".repeat(64), gradeSha256: "e".repeat(64), blenderVersion: "5.2.2" });
  assert.deepEqual(spec.parameters, { blenderVersion: "5.2.2", arguments: { schemaVersion: 1, part: "arch" } });
  assert.equal(spec.assetId, "shrine.kit.arch");
  assert.equal(SHRINE_PARTS.length, 14);
  assert.equal(SHRINE_RELEASE, "shrine-kit");
});

test("the shrine-kit-descriptor-v3 schema names the descriptor and its keys", async () => {
  const schema = JSON.parse(await readFile(schemaUrl, "utf8"));
  assert.equal(schema.properties.schema.const, SHRINE_DESCRIPTOR_SCHEMA);
  const key = new RegExp(schema.$defs.asset.properties.key.pattern);
  for (const part of SHRINE_PARTS) assert.ok(key.test(shrineKey(part)), part);
  assert.ok(conforms(schema, { schema: "shrine-kit-descriptor-v3" }, schema).length > 0, "an incomplete descriptor is rejected");
});

test("the shrine recipe builds a verified bundle with an open arch, open cave passages that join, a lit relic altar and shared textures", {
  skip: process.env.ASSET_TOOLING_BLENDER ? false : "set ASSET_TOOLING_BLENDER to a Blender (snap Blender: TMPDIR under $HOME)", timeout: 2_700_000,
}, async () => {
  const outDir = await mkdtemp(path.join(os.tmpdir(), "shrine-kit-"));
  try {
    const built = await buildShrineKit({ outDir });
    await verifyAssetBundleTar(await readFile(built.tar), { sha256: built.tarSha256, ref: built.exportRef });
    const { manifest } = await verifyAssetBundle(built.bundleDir, built.exportRef, { profile: GLTF_RESOURCES_BUNDLE_PROFILE });
    assert.deepEqual([...new Set(manifest.assets.map((entry) => entry.key))].sort(), SHRINE_PARTS.map(shrineKey).sort());
    const d = JSON.parse((await readAssetBundleAttachment(built.bundleDir, manifest, "shrine.kit.wall", "default", SHRINE_DESCRIPTOR_ATTACHMENT)).toString("utf8"));
    const schema = JSON.parse(await readFile(schemaUrl, "utf8"));
    assert.deepEqual(conforms(schema, d, schema), []);
    const asset = Object.fromEntries(d.assets.map((a: any) => [a.role, a]));
    // Shader surface detail (#1007): every stone material names its detail map and scale, the masonry and the props' page
    // their moss by COLOR_0's alpha, which every level of a mossed module carries.
    assert.deepEqual(Object.keys(d.surfaceDetail.materials).sort(), Object.keys(SHRINE_SURFACE_DETAIL.materials).sort());
    for (const [name, fields] of Object.entries(d.surfaceDetail.materials) as [string, any][]) {
      assert.ok(fields.detailNormal.uvScale > 0 && fields.detailNormal.key.startsWith("surface-detail."), `${name} has a detail normal`);
      assert.equal(fields.moss?.mask, SHRINE_SURFACE_DETAIL.materials[name]!.moss ? "vertexColor.a" : undefined, `${name}'s moss mask`);
    }
    for (const level of Object.values(built.levels.wall)) for (const mesh of level.getRoot().listMeshes()) for (const primitive of mesh.listPrimitives()) {
      const colour = primitive.getAttribute("COLOR_0")!;
      assert.equal(colour.getType(), "VEC4");
      const alpha = Array.from({ length: colour.getCount() }, (_, i) => colour.getElement(i, [0, 0, 0, 0])[3]!);
      assert.ok(Math.min(...alpha) >= 0 && Math.max(...alpha) <= 1 && Math.max(...alpha) - Math.min(...alpha) > 0.1, "the wall's moss mask varies");
    }
    // Clumps, never a sheet (mmorpg#1749's review): at most 40 % of any module's tops are mossed.
    for (const part of SHRINE_PARTS) {
      const coverage = mossCoverage(built.documents[part], SHRINE_SURFACE_DETAIL);
      assert.ok(coverage.tops <= 0.4 && coverage.surface <= 0.25, `${part}: ${JSON.stringify(coverage)}`);
    }
    assert.ok(asset.wall.surfaceDetail["shrine-stone"].uvScale > 0, "the wall carries its own uvScale");

    // Three cave-rock textures and three on each baked page (the masonry's and the props'), as KTX2 and each stored once for every module that uses it.
    const textures = (await readdir(path.join(built.bundleDir, "resources"))).filter((name) => /\.(ktx2|png|jpe?g)$/.test(name));
    assert.deepEqual([...new Set(textures.map((name) => path.extname(name)))], [".ktx2"]);
    assert.equal(textures.length, 9);

    // The wall and the arch fill their 4 m module; the floor tile's top is y = 0.
    for (const part of ["wall", "arch"]) assert.ok(Math.abs(asset[part].footprint.width - 4) < 0.15, `${part} fills its module`);
    assert.ok(asset.wall.bounds.max[1] <= 3.05 && asset.arch.bounds.max[1] <= 4.02);
    assert.ok(asset.floor.bounds.max[1] <= 0 && asset.floor.bounds.max[1] > -0.02 && Math.abs(asset.floor.footprint.width - 4) < 0.02);

    // Nothing reaches into the arch's round-headed opening.
    const o = asset.arch.opening;
    assert.deepEqual([o.width, o.springline, o.crown], [2.4, 1.8, 3]);
    for (const v of vertices(built.documents.arch)) {
      const [x, y, z] = v as [number, number, number];
      if (Math.abs(z) > 0.29 || y <= 1e-4) continue;
      const r = o.width / 2 - 1e-3;
      const inside = y < o.springline ? Math.abs(x) < r : Math.hypot(x, y - o.springline) < r;
      assert.ok(!inside, `arch vertex ${v} is inside the opening`);
    }
    for (const p of asset.arch.collisionProxies) assert.ok(!overlaps(proxyBox(p), { min: [-1.2, 0, -0.3], max: [1.2, 1.8, 0.3] }), `arch ${p.name} stays out of the opening`);

    // The masonry (#981) and the stone props (#1000): every level on its baked page, the shrine's footprints and collision
    // boxes as #345 shipped them (mmorpg places the arch and the stump in its Wolfrun ruins), and LOD chains within the policy.
    assert.deepEqual(d.lodPolicy, KIT_LOD_POLICY);
    const shipped: Record<string, { footprint: [number, number]; proxies: Record<string, [number, number, number]> }> = {
      arch: { footprint: [4.044, 0.74], proxies: { "left-jamb": [0.8, 4, 0.74], "right-jamb": [0.8, 4, 0.74], crown: [2.4, 1, 0.74] } },
      wall: { footprint: [3.988, 0.618], proxies: {} },
      pillar: { footprint: [0.8, 0.8], proxies: { pillar: [0.8, 3, 0.8] } },
      "pillar-broken": { footprint: [0.8, 0.8], proxies: { pillar: [0.8, 1.75, 0.8] } },
      floor: { footprint: [3.988, 3.988], proxies: { floor: [4, 0.2, 4] } },
      altar: { footprint: [1.8, 1.3], proxies: { altar: [1.8, 1, 1.3] } },
      "fallen-blocks": { footprint: [2.245, 2.218], proxies: { "block.0": [0.88, 0.55, 0.88], "block.1": [0.64, 0.5, 0.64], "block.2": [0.72, 0.33, 0.72], drum: [0.8, 0.46, 0.6] } },
      "silt-drift": { footprint: [2.71, 1.845], proxies: {} },
      shells: { footprint: [0.909, 0.81], proxies: {} },
    };
    for (const part of SHRINE_MASONRY) {
      const entry = asset[part];
      // The shells, at most 300 triangles, need no chain under the art direction (#1000); every other piece has one.
      if (part === "shells") assert.ok(entry.lodChain === undefined && entry.triangles <= 300, `shells: ${entry.triangles} triangles`);
      else assert.deepEqual(checkLodChain(entry.lodChain, { impostor: "forbidden" }), [], `${part} meets the kit LOD policy`);
      assert.ok(Math.abs(entry.footprint.width - shipped[part]!.footprint[0]) < 0.06 && Math.abs(entry.footprint.depth - shipped[part]!.footprint[1]) < 0.06,
        `${part}: footprint ${entry.footprint.width} x ${entry.footprint.depth}`);
      if (Object.keys(shipped[part]!.proxies).length) assert.deepEqual(entry.collisionProxies.map((p: any) => p.name), Object.keys(shipped[part]!.proxies), part);
      for (const p of entry.collisionProxies) if (shipped[part]!.proxies[p.name]) assert.deepEqual(p.size, shipped[part]!.proxies[p.name], `${part} ${p.name}`);
      const page = ["arch", "wall", "pillar", "pillar-broken"].includes(part) ? SHRINE_MASONRY_MATERIAL : SHRINE_PROPS_MATERIAL;
      for (const [variant, level] of Object.entries(built.levels[part])) {
        // The altar's inlay keeps its own emissive material wherever it survives the level's cut.
        assert.deepEqual(level.getRoot().listMaterials().map((material) => material.getName()).filter((name) => name !== SHRINE_INLAY_MATERIAL), [page], `${part} ${variant}`);
      }
      // Within the art direction's modular budget (#1000).
      if (!["arch", "wall", "pillar", "pillar-broken"].includes(part)) assert.ok(entry.triangles <= 1000, `${part}: ${entry.triangles} LOD0 triangles`);
    }
    assert.deepEqual(asset.wall.collisionProxies.map((p: any) => p.name), ["wall.0", "wall.1", "wall.2", "wall.3"]);
    assert.deepEqual(kitBudgetViolations(await kitCost(built.bundleDir), kitBudget(BUDGET)), []);

    // Every cave module keeps its 4 x 3 m passage clear of geometry and proxies, and its open ends share
    // the tunnel's cross-section, so any sequence of them joins without seams.
    const reference = endSection(built.documents["cave-tunnel"], 2);
    assert.ok(reference.length > 100);
    assert.deepEqual(endSection(built.documents["cave-tunnel"], -2), reference);
    for (const part of ["cave-mouth", "cave-tunnel", "cave-end", "air-pocket"] as const) {
      const tunnel = asset[part].tunnel;
      const clear: Box = { min: tunnel.clear.min.map((c: number, k: number) => c + (k === 1 ? 1e-3 : 1e-3)), max: tunnel.clear.max.map((c: number) => c - 1e-3) };
      for (const v of vertices(built.documents[part])) assert.ok(!overlaps({ min: v, max: v }, clear, -1e-9), `${part} vertex ${v} is inside the passage`);
      for (const p of asset[part].collisionProxies) assert.ok(!overlaps(proxyBox(p), tunnel.clear), `${part} ${p.name} stays out of the passage`);
      for (const end of tunnel.ends) {
        const x = end === "+X" ? tunnel.clear.max[0] : tunnel.clear.min[0];
        assert.deepEqual(endSection(built.documents[part], x).map((key) => key), reference, `${part} ${end} end joins the tunnel`);
      }
    }
    assert.deepEqual(asset["cave-mouth"].tunnel.ends, ["+X"]);
    assert.deepEqual(asset["cave-end"].tunnel.ends, ["-X"]);
    assert.ok(asset["air-pocket"].footprint.depth > 8 && asset["air-pocket"].airPocket.max[2] - asset["air-pocket"].airPocket.min[2] >= 8, "the air pocket is a wider room");

    // The altar holds the relic under a teal light; the cave mouth suggests its light shaft.
    assert.equal(asset.altar.relic.node, "relic");
    const altar = built.levels.altar.default!;
    assert.ok(altar.getRoot().listNodes().some((node) => node.getName() === "relic"), "the altar's LOD0 carries the relic node");
    const inlay = altar.getRoot().listMaterials().find((material) => material.getName() === SHRINE_INLAY_MATERIAL);
    assert.ok(inlay && Math.max(...inlay.getEmissiveFactor()) > 0.5 && !inlay.getBaseColorTexture(), "the inlay glows teal in its own unbaked material");
    assert.deepEqual(asset.altar.lights.map((l: any) => l.kind), ["point"]);
    assert.deepEqual(asset["cave-mouth"].lights.map((l: any) => l.kind), ["spot"]);
    assert.equal(asset["hanging-weed"].anchor.at, "top");
    for (const part of ["hanging-weed", "silt-drift", "shells"]) assert.deepEqual(asset[part].collisionProxies, [], part);
  } finally {
    await rm(outDir, { recursive: true, force: true });
  }
});
