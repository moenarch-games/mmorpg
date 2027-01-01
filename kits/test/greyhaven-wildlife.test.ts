// Greyhaven wildlife (#667, #715, #722, #778, #779, #782, #783, #784, kits/greyhaven-wildlife.md): the recipe turns six hash-pinned CC0 Quaternius sources and
// fifteen authored animals (the boar and the bear on the shared quadruped, #961) into a verified gltf-resources-v1 bundle of grounded, forward-facing, metre-sized skinned animals
// with in-place Idle, Walk and Eat clips (and Fly on the birds), and replays byte for byte but for a few baked texels of the twelve baked ones (#961, #968, #1298, #1299). The build skips unless
// ASSET_TOOLING_BLENDER names a Blender and the canonical sources are hydrated (git lfs pull).
import { TOOLING } from "asset-tooling/game-kit.ts";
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
  BAKED, BEASTS, BODIED, LEVELED, REACTING, REACTION_CLIPS, WILD_ANIMALS, WILD_CLIPS, WILD_DESCRIPTOR_ATTACHMENT, WILD_DESCRIPTOR_FILE, WILD_DESCRIPTOR_SCHEMA, WILD_RELEASE,
  buildGreyhavenWildlife, createBeastAssetSpec, createWildAnimalAssetSpec, fights, wildKey,
} from "../greyhaven-wildlife.ts";
import { CREATURE_LOD_VARIANTS } from "asset-tooling/scripts/creature-lods.ts";
import { assertBakedReplay } from "../../../asset-tooling/test/baked-replay.ts";

const root = TOOLING;
const storage: { entries: { sourceId: string; path: string }[] } = JSON.parse(await readFile(path.join(root, "catalog/storage.json"), "utf8"));
const pointers = [];
for (const { sourceId } of WILD_ANIMALS) {
  if (!sourceId) continue;
  const entry = storage.entries.find((item) => item.sourceId === sourceId);
  assert.ok(entry, `${sourceId} has canonical storage`);
  if ((await readFile(path.join(root, entry.path))).subarray(0, 64).toString().startsWith("version https://git-lfs.github.com/spec/v1")) pointers.push(entry.path);
}
const skip = !process.env.ASSET_TOOLING_BLENDER ? "set ASSET_TOOLING_BLENDER to a Blender (snap Blender: TMPDIR under $HOME)"
  : pointers.length ? "requires hydrated canonical animal sources (git lfs pull)" : false;

/** Greyhaven heights in metres, at the top of each idle pose; the marsh adder is authored at life size and measured by its length. */
const HEIGHTS: Partial<Record<string, number>> = { stag: 2.0, doe: 1.45, fox: 0.5, rabbit: 0.3, boar: 0.95, crow: 0.3, duck: 0.36, heron: 0.95, songbird: 0.17, wolf: 0.9, rat: 0.3, bear: 1.3, spider: 0.45, "marsh-lurker": 0.3, lynx: 0.8, "highland-ram": 1.0, badger: 0.35, "river-crayfish": 0.32, "bog-toad": 0.35 };

test("each wildlife spec runs the packaged recipe with the farm recipe, over its pinned source or none when authored", () => {
  const base = { scriptSha256: "a".repeat(64), farmSha256: "c".repeat(64), baking: { sculpts: "d".repeat(64), monsters: "e".repeat(64), bake: "f".repeat(64), bodies: "9".repeat(64) }, blenderVersion: "5.2.2" };
  const sourced = createWildAnimalAssetSpec({ animal: "stag", file: "source.glb", sourceSha256: "b".repeat(64), ...base });
  assert.deepEqual(sourced.parameters, { blenderVersion: "5.2.2", arguments: { schemaVersion: 1, animal: "stag" } });
  assert.deepEqual(Object.keys(sourced.inputs).sort(), ["farm", "script", "source"]);
  const authored = createWildAnimalAssetSpec({ animal: "heron", file: null, sourceSha256: null, ...base });
  assert.deepEqual(Object.keys(authored.inputs).sort(), ["farm", "script"]);
  // The sculpted beasts and the doe (#968) also take the sculpts, the shared bake and the monsters recipe's tools, the spider its CC0 mesh.
  assert.deepEqual(Object.keys(BAKED).sort(), ["doe", "marsh-lurker", "river-crayfish", "spider"]);
  const lurker = createWildAnimalAssetSpec({ animal: "marsh-lurker", file: null, sourceSha256: null, ...base });
  assert.deepEqual(Object.keys(lurker.inputs).sort(), ["bake", "farm", "monsters", "script", "sculpts"]);
  // The toad, bat and adder (#1299) take those and their own bodies.
  assert.deepEqual(Object.keys(BODIED).sort(), ["bog-toad", "cave-bat", "marsh-adder"]);
  const toad = createWildAnimalAssetSpec({ animal: "bog-toad", file: null, sourceSha256: null, ...base });
  assert.deepEqual(Object.keys(toad.inputs).sort(), ["bake", "bodies", "farm", "monsters", "script", "sculpts"]);
  assert.equal(WILD_ANIMALS.find((item) => item.animal === "spider")!.sourceId, "quaternius.easy-enemy-spider-glb");
  // The boar, the bear (#961), the badger, the lynx and the ram (#1298) are their own recipe, with the shared quadruped and the shared bake as inputs.
  assert.deepEqual(Object.keys(BEASTS).sort(), ["badger", "bear", "boar", "highland-ram", "lynx"]);
  const beast = createBeastAssetSpec({ animal: "boar", scriptSha256: "a".repeat(64), rigSha256: "b".repeat(64), bakeSha256: "c".repeat(64), blenderVersion: "5.2.2" });
  assert.deepEqual(Object.keys(beast.inputs).sort(), ["bake", "rig", "script"]);
  assert.deepEqual((beast.parameters as any).arguments, { schemaVersion: 1, animal: "boar", textureSize: 512, bakeSamples: 8 });
  assert.deepEqual(WILD_ANIMALS.map((item) => item.animal), ["stag", "doe", "fox", "rabbit", "boar", "crow", "duck", "heron", "songbird", "wolf", "rat", "bear", "spider", "marsh-lurker", "lynx", "marsh-adder", "highland-ram", "badger", "river-crayfish", "bog-toad", "cave-bat"]);
  assert.deepEqual(WILD_CLIPS.lynx, ["Idle", "Walk", "Run", "Crouch_Stalk_Loop", "Pounce_Windup", "Pounce_Lunge", "Pounce_Recover", "Hit", "Death"]);
  assert.deepEqual(WILD_CLIPS["marsh-adder"], ["Idle_Coil_Loop", "Slither_Loop", "Warn_Hiss_Loop", "Strike", "Strike_Recover", "Hit", "Death"]);
  assert.deepEqual(WILD_CLIPS["cave-bat"], ["Perch", "Launch", "Idle", "Fly", "Dive_Windup", "Dive_Contact", "Dive_Recover", "Land", "Hit", "Death"]);
  assert.deepEqual(WILD_CLIPS.wolf, ["Idle", "Walk", "Eat", "Run", "Attack_A", "Attack_B", "Hit", "Death", "Alert", ...REACTION_CLIPS]);
  // The beasts mmorpg fights carry the hit reactions (#945); the others do not.
  for (const entry of WILD_ANIMALS) assert.equal(REACTION_CLIPS.every((clip) => WILD_CLIPS[entry.animal].includes(clip)), REACTING.includes(entry.animal), entry.animal);
  assert.deepEqual(WILD_CLIPS.duck, ["Idle", "Walk", "Eat", "Fly"]);
  assert.deepEqual(WILD_CLIPS.fox, ["Idle", "Walk", "Eat"]);
  // The neutral stag, highland ram (#782) and badger (#783) fight back without being hostile.
  for (const animal of ["stag", "highland-ram", "badger"] as const) {
    const entry = WILD_ANIMALS.find((item) => item.animal === animal)!;
    assert.ok(!entry.hostile && fights(entry), `${animal} is neutral but fights`);
    assert.deepEqual(WILD_CLIPS[animal], ["Idle", "Walk", "Eat", "Run", "Attack_A", "Attack_B", "Hit", "Death", "Alert"]);
  }
  assert.equal(WILD_RELEASE, "greyhaven-wildlife");
});

test("the wildlife recipe builds a verified, reproducible bundle of grounded animals with in-place clips", { skip, timeout: 3_000_000 }, async () => {
  const outDir = await mkdtemp(path.join(os.tmpdir(), "wildlife-"));
  const replayDir = await mkdtemp(path.join(os.tmpdir(), "wildlife-replay-"));
  try {
    const built = await buildGreyhavenWildlife({ outDir });
    await verifyAssetBundleTar(await readFile(built.tar), { sha256: built.tarSha256, ref: built.exportRef });
    const manifest = (await verifyAssetBundle(built.bundleDir, built.exportRef, { profile: "gltf-resources-v1" })).manifest as GltfResourcesBundleManifest;
    assert.deepEqual(manifest.assets.map((item) => `${item.key}/${item.variant}`).sort(), WILD_ANIMALS.flatMap((item) =>
      (item.animal in LEVELED ? CREATURE_LOD_VARIANTS : ["default"]).map((variant) => `${wildKey(item.animal)}/${variant}`)).sort());
    const descriptor = JSON.parse((await readAssetBundleAttachment(built.bundleDir, manifest, "greyhaven.wild.stag", "default", WILD_DESCRIPTOR_ATTACHMENT)).toString());
    assert.equal(descriptor.schema, WILD_DESCRIPTOR_SCHEMA);
    assert.deepEqual(descriptor, JSON.parse(await readFile(path.join(outDir, WILD_DESCRIPTOR_FILE), "utf8")), "the attachment is the descriptor file");
    const io = new NodeIO().registerExtensions([KHRTextureBasisu]); // the baked animals ship KTX2 textures
    for (const entry of WILD_ANIMALS) {
      const key = wildKey(entry.animal);
      const item = await readAssetBundleGltf(built.bundleDir, manifest, key, "default");
      const document = await io.readJSON({ json: JSON.parse(item.gltf.toString()), resources: Object.fromEntries(item.resources) });
      const gltf = document.getRoot();
      assert.equal(gltf.listSkins().length, 1, `${entry.animal} is one skinned rig`);
      assert.deepEqual(gltf.listAnimations().map((a) => a.getName()).sort(), [...WILD_CLIPS[entry.animal]].sort(), `${entry.animal} clips`);
      assert.equal(gltf.getDefaultScene()?.listChildren().map((node) => node.getName()).join(), key, `${entry.animal} root node`);
      for (const node of gltf.listNodes().filter((n) => n.getMesh())) assert.ok(node.getSkin(), `${entry.animal} mesh ${node.getName()} is skinned`);
      // Organic surface (#779): every material is nonmetallic and the animal's main surface carries a detail texture.
      if (!(entry.animal in LEVELED)) for (const material of gltf.listMaterials()) assert.equal(material.getMetallicFactor(), 0, `${entry.animal} ${material.getName()} is nonmetallic`);
      assert.ok(gltf.listMaterials().some((material) => material.getBaseColorTexture()), `${entry.animal} has a textured surface`);

      const asset = descriptor.assets.find((a: any) => a.key === key);
      const { min, max } = asset.idleBounds;
      if (entry.animal === "cave-bat") {
        // It flies, so its origin is its centre, inside its hovering body; it hangs from a grip point above that origin,
        // lies dead with the origin on its belly above the ground, and spreads a broad span (#784).
        assert.ok(min[1] < 0 && max[1] > 0 && min[2] < 0 && max[2] > 0, "the bat's origin is inside its body");
        assert.ok(Math.abs(min[0] + max[0]) < 1e-3, "the bat hovers symmetric about its midline");
        const { origin, gripHeight, groundHeight, landSeconds, wingspan } = asset.flight;
        assert.equal(origin, "body");
        assert.ok(gripHeight > 0.1 && gripHeight < 0.3, `the bat hangs ${gripHeight} m below its grip`);
        assert.ok(groundHeight > 0.02 && groundHeight < 0.1, `the dead bat lies ${groundHeight} m deep`);
        assert.ok(landSeconds > 0.3 && landSeconds < asset.clips.Death.seconds - 0.3, "the dead bat lands and lies still");
        assert.ok(wingspan > 1.1 && wingspan < 1.5, `the bat spans ${wingspan} m`);
        const { metres, startSeconds, endSeconds } = asset.clips.Dive_Contact.rootTravel;
        assert.ok(metres > 1.5 && startSeconds < endSeconds && Math.abs(endSeconds - asset.clips.Dive_Contact.contactSeconds) < 1e-6, "bat dive");
        assert.ok(asset.clips.Dive_Windup.seconds >= 0.4, "a readable dive wind-up");
      } else {
        assert.equal(min[1], 0, `${entry.animal} stands on y = 0`);
        for (const k of [0, 2]) assert.ok(Math.abs(min[k] + max[k]) < 1e-3, `${entry.animal} is centred on its footprint`);
      }
      if (entry.animal === "marsh-adder") {
        // It rests coiled, so its idle footprint is round; its length is what is life-size (#778).
        assert.ok(asset.length >= 1.2 && asset.length <= 1.5, `the adder is ${asset.length} m long`);
      } else if (entry.animal !== "cave-bat") {
        assert.ok(asset.size.depth > asset.size.width * 1.4, `${entry.animal} is long along +Z, the facing axis`);
        assert.ok(Math.abs(asset.size.height - HEIGHTS[entry.animal]!) < 1e-3, `${entry.animal} is ${HEIGHTS[entry.animal]} m high`);
      }
      assert.deepEqual(asset.collisionProxy.size, [asset.size.width, asset.size.height, asset.size.depth], `${entry.animal} collision box`);
      assert.ok(asset.walkTravel < 0.02, `${entry.animal} walks in place`);
      assert.ok(asset.triangles < 5000, `${entry.animal} keeps a modest triangle count`);
      const joints = gltf.listSkins()[0]!.listJoints().map((joint) => joint.getName());
      if (entry.animal in BEASTS) {
        // The beasts share one skeleton (#961); mmorpg knows the lynx's trunk as Hips (#1298).
        assert.equal(joints.length, 26, `${entry.animal} joints`);
        // mmorpg measures its hurt volumes and strikes at these joints, each leg's shin hanging from its upper bone.
        for (const joint of [entry.animal === "lynx" ? "Hips" : "Body", "Chest", "Neck", "Head", "Jaw", "EarL", "EarR", ...["FL", "FR", "HL", "HR"].flatMap((leg) => [`Leg${leg}`, `Shin${leg}`, `Paw${leg}`])]) assert.ok(joints.includes(joint), `${entry.animal} ${joint}`);
        for (const leg of ["FL", "FR", "HL", "HR"]) assert.equal(gltf.listNodes().find((node) => node.getName() === `Shin${leg}`)!.getParentNode()!.getName(), `Leg${leg}`);
        for (const clip of ["Walk", "Run"]) assert.ok(asset.clips[clip].travelSpeed > 0, `${entry.animal} ${clip} travel speed`);
      }
      if (entry.animal in LEVELED) {
        // The creature rule (#1324, docs/kit-standard.md#creatures-and-characters): a simple mesh, one material with the
        // detail in its maps, and index-only levels that keep the rig and the clips (#960).
        assert.ok(asset.triangles <= (entry.animal === "bear" ? 4000 : 3000), `${entry.animal} has ${asset.triangles} triangles`);
        for (const variant of CREATURE_LOD_VARIANTS) {
          const level = await readAssetBundleGltf(built.bundleDir, manifest, key, variant);
          const levelRoot = (await io.readJSON({ json: JSON.parse(level.gltf.toString()), resources: Object.fromEntries(level.resources) })).getRoot();
          assert.equal(levelRoot.listMaterials().length, 1, `${key}/${variant} draws with one material`);
          const material = levelRoot.listMaterials()[0]!;
          assert.ok(material.getBaseColorTexture() && material.getNormalTexture() && material.getMetallicRoughnessTexture(), `${key}/${variant} baked maps`);
          // The approved crayfish and doe (#968) have their occlusion in the colour only.
          if (!["river-crayfish", "doe"].includes(entry.animal)) assert.ok(material.getOcclusionTexture(), `${key}/${variant} occlusion`);
          for (const primitive of levelRoot.listMeshes().flatMap((mesh) => mesh.listPrimitives()))
            for (const semantic of ["COLOR_0", "TANGENT", "TEXCOORD_0", "JOINTS_0", "WEIGHTS_0"]) assert.ok(primitive.getAttribute(semantic), `${key}/${variant} ${semantic}`);
          assert.deepEqual(levelRoot.listSkins()[0]!.listJoints().map((joint) => joint.getName()), joints, `${key}/${variant} joints`);
          assert.deepEqual(levelRoot.listAnimations().map((a) => a.getName()).sort(), [...WILD_CLIPS[entry.animal]].sort(), `${key}/${variant} clips`);
        }
        assert.deepEqual(asset.lodChain.levels.map((level: any) => level.level), ["lod0", "lod1", "lod2", "lod3"]);
        for (const level of asset.lodChain.levels.slice(1)) assert.ok(level.silhouette.iou >= 0.9, `${key} ${level.level} silhouette ${level.silhouette.iou}`);
      }
      for (const clip of WILD_CLIPS[entry.animal]) assert.ok(asset.clips[clip].seconds > 0.3, `${entry.animal} ${clip} is a real loop`);
      assert.equal(asset.combat, fights(entry), `${entry.animal} combat flag`);
      if (fights(entry)) {
        // The combat clips (#715, #722, #782): attacks land inside their clip, and the death lies down for at least a second.
        const attacks = { lynx: ["Pounce_Lunge"], "marsh-adder": ["Strike"], "cave-bat": ["Dive_Contact"] }[entry.animal as string] ?? ["Attack_A", "Attack_B"];
        for (const clip of attacks) {
          const { seconds, contactSeconds, loop } = asset.clips[clip];
          assert.equal(loop, false, `${entry.animal} ${clip} is one-shot`);
          assert.ok(contactSeconds > 0.2 && contactSeconds < seconds - 0.1, `${entry.animal} ${clip} lands at ${contactSeconds}s of ${seconds}s`);
        }
        assert.ok(asset.clips.Death.seconds >= 1, `${entry.animal} Death lasts at least a second`);
        if (asset.clips.Run) assert.equal(asset.clips.Run.loop, true, `${entry.animal} Run loops`);
      }
      if (REACTING.includes(entry.animal)) {
        // The hit reactions (#945): one-shot, a flinch about half a second, a longer stagger and a longer knockback with its get-up.
        const [left, right, stagger, knockback] = REACTION_CLIPS.map((clip) => asset.clips[clip]);
        for (const clip of [left, right, stagger, knockback]) assert.equal(clip.loop, false, `${entry.animal} reactions are one-shot`);
        assert.equal(left.seconds, right.seconds, `${entry.animal} flinches both ways alike`);
        assert.ok(left.seconds >= 0.45 && left.seconds <= 0.7, `${entry.animal} flinch ${left.seconds}s`);
        assert.ok(stagger.seconds > left.seconds && knockback.seconds > stagger.seconds && knockback.seconds <= 1.5, `${entry.animal} stagger and knockback`);
      }
      if (entry.animal === "lynx") {
        // Its gaits name the root speed that keeps planted paws still, and the pounce how far it flies (#778).
        for (const clip of ["Walk", "Run", "Crouch_Stalk_Loop"]) assert.ok(asset.clips[clip].travelSpeed > 0, `lynx ${clip} travel speed`);
        const { metres, startSeconds, endSeconds } = asset.clips.Pounce_Lunge.rootTravel;
        assert.ok(metres > 1 && startSeconds < endSeconds && endSeconds <= asset.clips.Pounce_Lunge.contactSeconds + 1e-6, "lynx pounce flight");
        assert.ok(asset.clips.Pounce_Windup.seconds >= 0.4 && asset.clips.Pounce_Windup.seconds <= 0.6, "a readable pounce wind-up");
      }
      if (entry.animal === "marsh-adder") assert.ok(asset.clips.Slither_Loop.travelSpeed > 0, "adder slither travel speed");
      if (entry.animal === "stag" || entry.animal === "highland-ram") {
        // The stag's and ram's charges gallop in place; the consumer moves the root up to the contact (#782). The stag's is
        // Attack_A, its rearing swipe Attack_B (#804).
        const charge = asset.clips[entry.animal === "stag" ? "Attack_A" : "Attack_B"];
        const { metres, startSeconds, endSeconds } = charge.rootTravel;
        assert.ok(metres >= 1.5 && startSeconds < endSeconds && Math.abs(endSeconds - charge.contactSeconds) < 1e-6, `${entry.animal} charge`);
      }
      if (entry.animal === "bog-toad") {
        // The toad's hop-bite hops in place; the consumer moves the root through the hop up to the bite (#783).
        const { metres, startSeconds, endSeconds } = asset.clips.Attack_B.rootTravel;
        assert.ok(metres > 0.3 && startSeconds < endSeconds && Math.abs(endSeconds - asset.clips.Attack_B.contactSeconds) < 1e-6, "toad hop");
      }
      if (entry.sourceId) {
        assert.equal(asset.provenance.license, "CC0-1.0");
        assert.equal(asset.provenance.catalogSource, entry.sourceId);
        assert.match(asset.provenance.source.sha256, /^[0-9a-f]{64}$/);
      }
    }

    const replay = await buildGreyhavenWildlife({ outDir: replayDir });
    const measured = ({ provenance: _provenance, ...asset }: any) => asset;
    assert.deepEqual(replay.descriptor.assets.map(measured), built.descriptor.assets.map(measured), "the rebuild measures the same");
    for (const { animal } of WILD_ANIMALS) {
      const [first, second] = await Promise.all([outDir, replayDir].map((dir) => readFile(path.join(dir, "animals", animal, `${animal}.glb`))));
      if (animal in LEVELED) assertBakedReplay(first!, second!, animal);
      else assert.ok(first!.equals(second!), `${animal} rebuilds byte for byte`);
    }
  } finally {
    await rm(outDir, { recursive: true, force: true });
    await rm(replayDir, { recursive: true, force: true });
  }
});
