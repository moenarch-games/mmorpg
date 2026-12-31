// Greyhaven's monsters (#971, kits/greyhaven-monsters.md): the Mirefin Lurker, the Hill Ogre and the summoned skeleton
// that mmorpg drew as procedural stand-ins, each sculpted, painted, baked, rigged and animated by kits/recipes/monsters.py
// with the shared skinned bake (asset-tooling/adapters/blender/skinned_bake.py, #1324) as its declared Python input `bake`:
//   ASSET_TOOLING_BLENDER=<blender> bun kits/greyhaven-monsters.ts [--textures half]
// Each monster is one external.blender.script@1 run, checked through scene.import.gltf@2. Its levels of detail follow the
// kit LOD policy (#960, kit-lod-chain-v1): index-only levels over LOD0's own vertices (scripts/creature-lods.ts). The bundle (gltf-resources-v1, KTX2 textures) is packed to
// <directory>/greyhaven.monsters.tar beside the greyhaven-monsters-descriptor-v1, lineage.json and export.ref.json.
import path from "node:path";
import { mkdir, readFile, writeFile } from "node:fs/promises";
import { GLTF_RESOURCES_BUNDLE_ALLOWED_VALIDATOR_WARNINGS, GLTF_RESOURCES_BUNDLE_PROFILE, exportAssetBundle } from "asset-tooling/asset-bundle.ts";
import { ASSET_BUNDLE_REF_FILE, readAssetBundleTar } from "asset-tooling/asset-bundle-pack.ts";
import { storeAssetObject } from "asset-tooling/asset-store.ts";
import { blenderScriptSpec, runBlenderRecipe } from "asset-tooling/blender-recipe-run.ts";
import { readKitRecipe, runGameKit, TOOLING } from "asset-tooling/game-kit.ts";
import { canonicalJson } from "asset-tooling/canonical.ts";
import { executeGltfProductionImportOperation } from "asset-tooling/gltf-production-operations.ts";
import { ktx2Assets, single } from "asset-tooling/kit-bundle.ts";
import { KIT_LOD_POLICY } from "asset-tooling/kit-lod-policy.ts";
import type { AssetRef } from "asset-tooling/operations.ts";
import { creatureLods } from "asset-tooling/scripts/creature-lods.ts";

/** What the kit may cost: materials, megabytes of textures on the graphics card and of download, and what one entry may. */
export const BUDGET = { materials: 3, textureMemoryMB: 15, downloadMB: 19 };
const RECIPES = path.join(import.meta.dirname, "recipes");

type Json = Record<string, any>;
const ROOT = TOOLING;

/** One rolling release (Atlas Decision 7.1.5), never numbered. */
export const MONSTER_RELEASE = "greyhaven-monsters";
export const MONSTER_TAR_NAME = "greyhaven.monsters.tar";
export const MONSTER_DESCRIPTOR_SCHEMA = "greyhaven-monsters-descriptor-v1";
export const MONSTER_DESCRIPTOR_ATTACHMENT = "monsters-descriptor";
export const MONSTER_DESCRIPTOR_FILE = "greyhaven.monsters.descriptor.json";
/**
 * The three monsters, what mmorpg fights them as (content/greyhaven/creatures, its humanoid body plan) and their
 * content boxes (width x height x depth, metres), the recipe's triangle budget for LOD0 and its atlas size.
 */
export const MONSTERS = [
  { monster: "mirefin-lurker", mmorpg: { family: "Mirefin", templates: ["Mirefin Lurker", "Old Tarnjaw"], contentBox: [0.7, 1.6, 0.7] }, triangles: 6000, textureSize: 1024 },
  { monster: "hill-ogre", mmorpg: { family: "Ogre", templates: ["Hill Ogre", "Shrine Warden"], contentBox: [1.4, 2.8, 1.4] }, triangles: 9000, textureSize: 2048 },
  { monster: "skeleton", mmorpg: { family: "Necromancer minion (Raise Skeleton)", templates: ["summoned skeleton"], contentBox: [0.5, 1.6, 0.5] }, triangles: 6000, textureSize: 1024 },
] as const;
export type Monster = (typeof MONSTERS)[number]["monster"];
export const monsterKey = (monster: Monster) => `greyhaven.monster.${monster}`;
/** Cycles samples per baked texel (colour, normals and surface; the occlusion is painted per vertex by the recipe). */
export const BAKE_SAMPLES = 8;
/** Every monster's clips; the ogre also stomps (Attack_C) and the skeleton rises from its heap of bones (Raise). */
export const COMMON_CLIPS = ["Idle", "Walk", "Run", "Alert", "Attack_A", "Attack_B", "Hit", "hit_flinch_left", "hit_flinch_right", "hit_stagger",
  "hit_knockback", "Death"] as const;
export const MONSTER_CLIPS: Record<Monster, readonly string[]> = {
  "mirefin-lurker": COMMON_CLIPS,
  "hill-ogre": [...COMMON_CLIPS, "Attack_C"],
  skeleton: [...COMMON_CLIPS, "Raise"],
};
export const MONSTER_ONE_SHOT = ["Raise", "Alert", "Attack_A", "Attack_B", "Attack_C", "Hit", "hit_flinch_left", "hit_flinch_right", "hit_stagger",
  "hit_knockback", "Death"] as const;
/** The clip poses each vertex is weighed in when a level is simplified (deformation-aware): clip and time in seconds. */
export const MONSTER_LOD_POSES = [
  { clip: "Walk", at: 0.25 }, { clip: "Attack_A", at: "contact" }, { clip: "hit_knockback", at: 0.45 }, { clip: "Death", at: "end" },
] as const;
const POLICY = { allowedValidatorWarnings: [...GLTF_RESOURCES_BUNDLE_ALLOWED_VALIDATOR_WARNINGS] };

/** The spec arguments of one monster's recipe run. */
export function monsterArguments(entry: (typeof MONSTERS)[number]) {
  return { schemaVersion: 1, monster: entry.monster, textureSize: entry.textureSize, bakeSamples: BAKE_SAMPLES, triangles: entry.triangles };
}

export async function buildGreyhavenMonsters({ outDir, log = () => {} }: { outDir: string; log?: (line: string) => void }) {
  const root = path.resolve(outDir);
  await mkdir(root, { recursive: true });
  const [recipe, bake] = await Promise.all([readKitRecipe(RECIPES, "monsters.py"), readKitRecipe(RECIPES, "skinned_bake.py")]);
  const recipeRef = { script: "kits/recipes/monsters.py", sha256: recipe.sha256, bake: { script: "asset-tooling/adapters/blender/skinned_bake.py", sha256: bake.sha256 },
    blenderVersion: recipe.blenderVersion };
  const built = [];
  for (const entry of MONSTERS) {
    const key = monsterKey(entry.monster);
    log(`${key}: external.blender.script@1 monsters.py (sculpt, paint, bake, rig and clips)`);
    const { glb, observations } = await runBlenderRecipe(root, {
      workspace: path.join(root, "monsters", entry.monster), files: { "monsters.py": recipe.bytes, "skinned_bake.py": bake.bytes },
      spec: blenderScriptSpec({ assetId: key, inputs: { script: { path: "monsters.py", sha256: recipe.sha256 }, bake: { path: "skinned_bake.py", sha256: bake.sha256 } },
        blenderVersion: recipe.blenderVersion,
        // approximate: geometry, rig, clips and atlas layout rebuild byte-identically, but Cycles resolves a few rays that
        // graze an edge differently between runs, leaving a handful of baked texels one level apart (kits/greyhaven-monsters.md#build)
        arguments: monsterArguments(entry), output: `${entry.monster}.glb`, reproducibility: "approximate" }),
    });
    const importGlb = async (source: AssetRef) => single(await executeGltfProductionImportOperation(root, { inputs: { source }, parameters: { policy: POLICY } }));
    const generated = await importGlb(glb);
    log(`${key}: index-only levels over LOD0`);
    const { variants, assets, chain, silhouette } = await creatureLods(root, generated, {
      key, joints: observations.joints, workspace: path.join(root, "silhouettes", entry.monster), importGlb,
      poses: MONSTER_LOD_POSES.map(({ clip, at }) => ({ clip, at: at === "contact" ? observations.clips[clip].contactSeconds as number : at })),
    });
    built.push({ entry, key, glb, generated, observations, variants, assets, lodChain: chain, silhouette });
  }

  log("measure the monsters descriptor");
  const descriptor = {
    schema: MONSTER_DESCRIPTOR_SCHEMA, units: "metre", up: "+Y", facing: "+Z", handedness: "right", origin: "footprint-ground-center",
    placement: "The monsters' presentation for mmorpg's procedural stand-ins. The consumer owns placement, movement, collision, hit volumes, "
      + "combat timing and everything else about behaviour; the clips, contact times and boxes here are what it measures them against.",
    rig: "one humanoid skeleton per monster: Hips, Spine, Chest, Neck, Head, Jaw, Shoulder/UpperArm/Forearm/Hand/Fingers and Thigh/Shin/Foot/Toe "
      + "per side (.L/.R), the Mirefin also Tail and Tail2, the ogre and skeleton a Weapon joint in the right hand with WeaponTip at the striking end",
    clips: {
      names: [...new Set(Object.values(MONSTER_CLIPS).flat())], common: [...COMMON_CLIPS], oneShot: [...MONSTER_ONE_SHOT],
      reactions: { clips: ["hit_flinch_left", "hit_flinch_right", "hit_stagger", "hit_knockback"], ends: "the stance Idle starts from", rootMotion: "in-place" },
      rootMotion: "in-place; travelSpeed (m/s) on Walk and Run says how fast the consumer moves the root", loop: "Idle, Walk and Run",
      contact: "contactSeconds on each attack: when the blow lands; strike names the joint that lands it (WeaponTip for the club and the sword) "
        + "and strikeAtContact where its tip is then (glTF axes, metres from the origin, the monster facing +Z)",
    },
    lodPolicy: KIT_LOD_POLICY,
    assets: built.map(({ entry, key, observations, variants, lodChain: chain, glb, generated, silhouette }) => ({
      key, variant: "default", monster: entry.monster, mmorpg: entry.mmorpg,
      idleBounds: observations.idleBounds, idleBoundsWithWeapon: observations.idleBoundsWithWeapon,
      size: Object.fromEntries((["width", "height", "depth"] as const).map((name, axis) => [name, +(observations.idleBounds.max[axis] - observations.idleBounds.min[axis]).toFixed(5)])),
      triangles: variants[0]!.triangles, joints: observations.joints, jointNames: observations.jointNames, textureSize: observations.textureSize,
      clips: Object.fromEntries(Object.entries(observations.clips as Record<string, Json>).sort(([a], [b]) => (a < b ? -1 : 1)).map(([name, clip]) => [name, {
        seconds: +(clip.frames / clip.fps).toFixed(5), loop: clip.loop,
        ...(clip.contactSeconds === undefined ? {} : { contactSeconds: clip.contactSeconds, strike: clip.strike }),
        ...(clip.travelSpeed === undefined ? {} : { travelSpeed: clip.travelSpeed }),
        ...(clip.strikeAtContact === undefined ? {} : { strikeAtContact: clip.strikeAtContact }),
        sinkMetres: clip.sinkMetres,
      }])),
      walkTravel: observations.walkTravel, restClip: "Idle", moveClip: "Walk",
      collisionProxy: {
        shape: "box", pose: "Idle",
        center: (observations.idleBounds.min as number[]).map((low, axis) => +((low + observations.idleBounds.max[axis]) / 2).toFixed(5)),
        size: (observations.idleBounds.min as number[]).map((low, axis) => +(observations.idleBounds.max[axis] - low).toFixed(5)),
      },
      lods: variants.slice(1).map(({ variant, triangles, errorM }) => ({ variant, triangles, errorM: +(errorM ?? 0).toFixed(5) })),
      lodChain: chain,
      provenance: { authored: "original sculpt, paint, rig and clips by the recipe; no source model", license: "original", recipe: recipeRef,
        generated: glb, imported: generated, silhouette: { recipe: silhouette.recipe } },
    })),
  };
  const descriptorBytes = Buffer.from(`${canonicalJson(descriptor)}\n`);
  await writeFile(path.join(root, MONSTER_DESCRIPTOR_FILE), descriptorBytes);
  const attachment = (await storeAssetObject(root, { bytes: descriptorBytes, kind: "descriptor", mediaType: "application/json", metadata: { schema: MONSTER_DESCRIPTOR_SCHEMA } })).asset;

  log("export gltf-resources-v1 bundle with KTX2 textures and pack the release tar");
  const bundleDir = path.join(root, "bundle");
  const exported = await exportAssetBundle(root, bundleDir, {
    parameters: {
      profile: GLTF_RESOURCES_BUNDLE_PROFILE,
      assets: built.flatMap(({ key, variants }, index) => variants.map(({ variant }, v) => ({
        key, variant, ...(index === 0 && v === 0 ? { attachments: [{ name: MONSTER_DESCRIPTOR_ATTACHMENT }] } : {}),
      }))),
    },
    inputs: { assets: await ktx2Assets(root, MONSTER_RELEASE, built.flatMap(({ assets }) => assets)), attachments: [attachment] },
  });
  const tar = path.join(root, MONSTER_TAR_NAME);
  const pack = Bun.spawnSync(["bun", path.join(ROOT, "scripts/pack-asset-bundle.ts"), bundleDir, tar], { stdout: "pipe", stderr: "pipe" });
  if (pack.exitCode !== 0) throw new Error(`bundle packing failed: ${pack.stderr.toString()}`);
  const packed = JSON.parse(pack.stdout.toString());
  const ref = readAssetBundleTar(await readFile(tar)).find((item) => item.path === ASSET_BUNDLE_REF_FILE);
  if (!ref) throw new Error("packed monsters bundle has no export ref");
  await writeFile(path.join(root, ASSET_BUNDLE_REF_FILE), ref.bytes);
  const lineage = {
    release: MONSTER_RELEASE, recipe: recipeRef,
    monsters: Object.fromEntries(built.map(({ entry, key, glb, generated, observations }) => [entry.monster, { key, license: "original", generated: glb, imported: generated, observations }])),
  };
  await writeFile(path.join(root, "lineage.json"), `${JSON.stringify(lineage, null, 2)}\n`);
  return {
    bundleDir, exportRefPath: path.join(root, ASSET_BUNDLE_REF_FILE), tar, tarSha256: packed.sha256 as string, tarByteLength: packed.byteLength as number, descriptor, manifest: exported.manifest,
    exportRef: JSON.parse(ref.bytes.toString("utf8")) as Json, lineage,
  };
}

if (import.meta.main) await runGameKit({ repository: path.join(import.meta.dirname, ".."), name: "greyhaven.monsters", budget: BUDGET, build: buildGreyhavenMonsters });
