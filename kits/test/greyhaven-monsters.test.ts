// Greyhaven monsters (#971, kits/greyhaven-monsters.md): the recipe sculpts, paints, bakes, rigs and animates the Mirefin
// Lurker, the Hill Ogre and the summoned skeleton into a verified gltf-resources-v1 bundle of grounded, forward-facing
// skinned monsters at mmorpg's content heights, each with its clips timed for the zone's attacks and reactions and a
// kit-lod-chain-v1 chain of index-only levels, and replays byte for byte but for a handful of baked texels one level apart.
// The build skips unless ASSET_TOOLING_BLENDER
// names a Blender.
import test from "node:test";
import assert from "node:assert/strict";
import os from "node:os";
import path from "node:path";
import { mkdtemp, readFile, rm } from "node:fs/promises";
import { NodeIO } from "asset-tooling/gltf.ts";
import { KHRTextureBasisu } from "asset-tooling/gltf.ts";
import { verifyAssetBundleTar } from "asset-tooling/asset-bundle-pack.ts";
import { readAssetBundleAttachment, readAssetBundleGltf, verifyAssetBundle, type GltfResourcesBundleManifest } from "asset-tooling/asset-bundle.ts";
import {
  COMMON_CLIPS, MONSTER_CLIPS, MONSTER_DESCRIPTOR_ATTACHMENT, MONSTER_DESCRIPTOR_FILE, MONSTER_DESCRIPTOR_SCHEMA, MONSTER_ONE_SHOT,
  MONSTER_RELEASE, MONSTERS, buildGreyhavenMonsters, monsterArguments, monsterKey,
} from "../greyhaven-monsters.ts";
import { CREATURE_LOD_LEVELS } from "asset-tooling/scripts/creature-lods.ts";
import { assertBakedReplay } from "../../../asset-tooling/test/baked-replay.ts";


const withoutProvenance = ({ provenance: _provenance, ...asset }: any) => asset;

const skip = !process.env.ASSET_TOOLING_BLENDER ? "set ASSET_TOOLING_BLENDER to a Blender (snap Blender: TMPDIR under $HOME)" : false;

test("the monsters are one rolling release of three recipe runs with their clip sets", async () => {
  assert.equal(MONSTER_RELEASE, "greyhaven-monsters");
  assert.deepEqual(MONSTERS.map((entry) => entry.monster), ["mirefin-lurker", "hill-ogre", "skeleton"]);
  assert.deepEqual(monsterArguments(MONSTERS[1]), { schemaVersion: 1, monster: "hill-ogre", textureSize: 2048, bakeSamples: 8, triangles: 9000 });
  for (const entry of MONSTERS) for (const clip of COMMON_CLIPS) assert.ok(MONSTER_CLIPS[entry.monster].includes(clip), `${entry.monster} ${clip}`);
  assert.ok(MONSTER_CLIPS["hill-ogre"].includes("Attack_C"), "the ogre also stomps");
  assert.ok(MONSTER_CLIPS.skeleton.includes("Raise"), "the skeleton rises from its bones");
  assert.deepEqual(CREATURE_LOD_LEVELS.map((level) => level.level), ["lod1", "lod2", "lod3"]);
});

test("the monsters recipe builds a verified, reproducible bundle of grounded, rigged and animated monsters", { skip, timeout: 3_600_000 }, async () => {
  const outDir = await mkdtemp(path.join(os.tmpdir(), "monsters-"));
  const replayDir = await mkdtemp(path.join(os.tmpdir(), "monsters-replay-"));
  try {
    const built = await buildGreyhavenMonsters({ outDir });
    await verifyAssetBundleTar(await readFile(built.tar), { sha256: built.tarSha256, ref: built.exportRef });
    const manifest = (await verifyAssetBundle(built.bundleDir, built.exportRef, { profile: "gltf-resources-v1" })).manifest as GltfResourcesBundleManifest;
    assert.deepEqual([...new Set(manifest.assets.map((item) => item.key))].sort(), MONSTERS.map((entry) => monsterKey(entry.monster)).sort());
    const descriptor = JSON.parse((await readAssetBundleAttachment(built.bundleDir, manifest, monsterKey("mirefin-lurker"), "default", MONSTER_DESCRIPTOR_ATTACHMENT)).toString());
    assert.equal(descriptor.schema, MONSTER_DESCRIPTOR_SCHEMA);
    assert.deepEqual(descriptor, JSON.parse(await readFile(path.join(outDir, MONSTER_DESCRIPTOR_FILE), "utf8")), "the attachment is the descriptor file");
    const io = new NodeIO().registerExtensions([KHRTextureBasisu]);  // the bundle ships KTX2 textures
    for (const entry of MONSTERS) {
      const key = monsterKey(entry.monster);
      const asset = descriptor.assets.find((item: any) => item.key === key);
      for (const variant of ["default", "lod1", "lod2", "lod3"]) {
        const item = await readAssetBundleGltf(built.bundleDir, manifest, key, variant);
        const gltf = (await io.readJSON({ json: JSON.parse(item.gltf.toString()), resources: Object.fromEntries(item.resources) })).getRoot();
        assert.equal(gltf.listSkins().length, 1, `${key}/${variant} is one skinned rig`);
        assert.deepEqual(gltf.listAnimations().map((a) => a.getName()).sort(), [...MONSTER_CLIPS[entry.monster]].sort(), `${key}/${variant} clips`);
        assert.equal(gltf.getDefaultScene()?.listChildren().map((node) => node.getName()).join(), key, `${key}/${variant} root node`);
        assert.equal(gltf.listMaterials().length, 1, `${key}/${variant} draws with one material`);
        const material = gltf.listMaterials()[0]!;
        assert.ok(material.getBaseColorTexture() && material.getNormalTexture() && material.getMetallicRoughnessTexture(), `${key} painted and baked maps`);
        for (const primitive of gltf.listMeshes().flatMap((mesh) => mesh.listPrimitives())) {
          for (const semantic of ["COLOR_0", "TANGENT", "TEXCOORD_0", "JOINTS_0", "WEIGHTS_0"]) assert.ok(primitive.getAttribute(semantic), `${key}/${variant} ${semantic}`);
        }
      }
      // Standing on its footprint at mmorpg's content height, facing +Z, no longer than its box allows.
      const { min, max } = asset.idleBounds;
      assert.equal(min[1], 0, `${key} stands on y = 0`);
      for (const k of [0, 2]) assert.ok(Math.abs(min[k] + max[k]) < 1e-3, `${key} is centred on its footprint`);
      assert.ok(Math.abs(asset.size.height - entry.mmorpg.contentBox[1]) < 1e-3, `${key} is ${entry.mmorpg.contentBox[1]} m tall`);
      assert.deepEqual(asset.collisionProxy.size, [asset.size.width, asset.size.height, asset.size.depth], `${key} collision box`);
      assert.ok(asset.walkTravel < 0.02, `${key} walks in place`);
      // Clips: loops and one-shots, attacks that land inside their clip, real gaits, grounded bodies.
      for (const [name, clip] of Object.entries(asset.clips) as [string, any][]) {
        assert.equal(clip.loop, !(MONSTER_ONE_SHOT as readonly string[]).includes(name), `${key} ${name} loop`);
        assert.ok(clip.sinkMetres <= 0.015, `${key} ${name} keeps its body on the ground (sinks ${clip.sinkMetres} m)`);
        if (name.startsWith("Attack_")) {
          assert.ok(clip.contactSeconds > 0.25 && clip.contactSeconds < clip.seconds - 0.2, `${key} ${name} lands at ${clip.contactSeconds}s of ${clip.seconds}s`);
          assert.ok(clip.strike && clip.strikeAtContact[2] > 0.2, `${key} ${name} strikes in front of it`);
        }
      }
      for (const gait of ["Walk", "Run"]) assert.ok(asset.clips[gait].travelSpeed > 0.3, `${key} ${gait} travel speed`);
      assert.ok(asset.clips.Run.travelSpeed > asset.clips.Walk.travelSpeed * 2, `${key} runs`);
      const [left, right, stagger, knockback] = ["hit_flinch_left", "hit_flinch_right", "hit_stagger", "hit_knockback"].map((clip) => asset.clips[clip]);
      assert.equal(left.seconds, right.seconds, `${key} flinches both ways alike`);
      assert.ok(stagger.seconds > left.seconds && knockback.seconds > stagger.seconds, `${key} stagger and knockback`);
      assert.ok(asset.clips.Death.seconds >= 1.2, `${key} Death lasts`);
      // The LOD chain (#960): index-only levels that keep the rig and the clips, halving, with measured silhouettes.
      const chain = asset.lodChain;
      assert.deepEqual(chain.levels.map((level: any) => level.level), ["lod0", "lod1", "lod2", "lod3"]);
      assert.equal(chain.rig.joints, asset.joints);
      assert.deepEqual(chain.rig.sockets, []);
      for (const level of chain.levels.slice(1)) assert.ok(level.silhouette.iou >= 0.9, `${key} ${level.level} silhouette ${level.silhouette.iou}`);
      assert.ok(asset.triangles <= 9000, `${key} stays within the hero budget`);
    }
    // A rebuild repeats everything but a handful of baked texels byte for byte (kits/greyhaven-monsters.md#build).
    const replay = await buildGreyhavenMonsters({ outDir: replayDir });
    assert.deepEqual(replay.descriptor.assets.map(withoutProvenance), built.descriptor.assets.map(withoutProvenance), "the rebuild measures the same");
    for (const entry of MONSTERS) {
      const [first, second] = await Promise.all([outDir, replayDir].map((dir) => readFile(path.join(dir, "monsters", entry.monster, `${entry.monster}.glb`))));
      assertBakedReplay(first!, second!, entry.monster);
    }
  } finally {
    await rm(outDir, { recursive: true, force: true });
    await rm(replayDir, { recursive: true, force: true });
  }
});
