// asset-tooling's skinned bake (asset-tooling#1324, its docs/kit-standard.md#creatures-and-characters) on an animal that keeps its mesh: the doe's
// own triangles, rig and clips under one material with one unique atlas. Skips unless ASSET_TOOLING_BLENDER names a Blender.
import test from "node:test";
import assert from "node:assert/strict";
import os from "node:os";
import path from "node:path";
import { spawnSync } from "node:child_process";
import { mkdtemp, rm } from "node:fs/promises";
import { type Document, NodeIO } from "asset-tooling/gltf.ts";
import { buildWildlifeCoat } from "../wildlife-coat.ts";
import { documentTriangles } from "asset-tooling/kit-lod-policy.ts";
import { TOOLING } from "asset-tooling/game-kit.ts";

const blender = process.env.ASSET_TOOLING_BLENDER;
const skip = !blender || process.env.BLENDER_TESTS !== "1";

const primitives = (document: Document) => document.getRoot().listMeshes().flatMap((mesh) => mesh.listPrimitives());
/** The skinned vertices' positions, in the file's units. */
const places = (document: Document) => primitives(document).flatMap((primitive) => {
  const position = primitive.getAttribute("POSITION")!;
  return Array.from({ length: position.getCount() }, (_, i) => position.getElement(i, []));
});
/** How far the vertex of `from` that is farthest from any of `to` is from it. */
const farthest = (from: number[][], to: number[][]) => Math.max(...from.map((p) => Math.min(...to.map((q) => Math.hypot(p[0]! - q[0]!, p[1]! - q[1]!, p[2]! - q[2]!)))));

test("a kept mesh takes a baked coat: same triangles, rig and clips, one material and one atlas", { skip, timeout: 900_000 }, async () => {
  const outDir = await mkdtemp(path.join(os.tmpdir(), "skinned-bake-"));
  try {
    const [doe] = await buildWildlifeCoat({ outDir });
    const io = new NodeIO();
    const [before, after] = await Promise.all([io.read(doe!.before), io.read(doe!.after)]) as [Document, Document];
    assert.equal(documentTriangles(after), documentTriangles(before), "the wireframe is the source's");
    const [own, kept] = [places(before), places(after)];
    const height = Math.max(...own.map((p) => p[1]!)) - Math.min(...own.map((p) => p[1]!));
    assert.ok(Math.max(farthest(own, kept), farthest(kept, own)) < height * 1e-4, "no vertex moved");
    const joints = (document: Document) => document.getRoot().listSkins()[0]!.listJoints().map((joint) => joint.getName()).sort();
    assert.deepEqual(joints(after), joints(before), "the same joints");
    const clips = (document: Document) => document.getRoot().listAnimations().map((clip) => [clip.getName(),
      Math.max(...clip.listSamplers().map((sampler) => sampler.getInput()!.getMax([])[0]!)).toFixed(3)]).sort();
    assert.deepEqual(clips(after), clips(before), "the same clips");
    assert.ok(before.getRoot().listMaterials().length > 1, "the source spends a material per colour");
    assert.equal(after.getRoot().listMaterials().length, 1);
    const material = after.getRoot().listMaterials()[0]!;
    assert.deepEqual(material.getBaseColorTexture()!.getSize(), [512, 512]);
    assert.deepEqual(material.getNormalTexture()!.getSize(), [512, 512]);
    assert.deepEqual(material.getMetallicRoughnessTexture()!.getSize(), [256, 256]);
    assert.equal(material.getOcclusionTexture(), material.getMetallicRoughnessTexture(), "occlusion is packed with roughness");
    const [primitive, ...more] = primitives(after);
    assert.equal(more.length, 0, "one draw");
    assert.ok(primitive!.getAttribute("TANGENT"), "the bake's tangents are in the file");
    assert.ok(primitive!.getAttribute("JOINTS_0") && !primitive!.getAttribute("JOINTS_1"), "four influences");
    const uv = primitive!.getAttribute("TEXCOORD_0")!;
    for (let i = 0; i < uv.getCount(); i += 1) assert.ok(uv.getElement(i, []).every((v) => v >= 0 && v <= 1), "the atlas is unique, inside the unit square");

    const run = spawnSync(blender!, ["-b", "--factory-startup", "-P", path.join(import.meta.dirname, "wireframe.py"), "--",
      path.join(TOOLING, "scripts"), doe!.after, path.join(outDir, "wire.png")], { encoding: "utf8" });
    const line = /^WIREFRAME (.*)$/m.exec(run.stdout)?.[1];
    assert.ok(line, `the wireframe tile renders\n${run.stdout}\n${run.stderr}`);
    const tile = JSON.parse(line);
    assert.equal(tile.triangles, documentTriangles(after), "the tile states the triangle count");
    assert.ok(tile.restored, "the scene is as it was");
    assert.ok(tile.lines > 200 && tile.surface > 200, `lines over a surface (${line})`);
    assert.ok(tile.label > 20, `the count is written on the tile (${line})`);
  } finally {
    await rm(outDir, { recursive: true, force: true });
  }
});
