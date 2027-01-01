// Greyhaven's wildlife (#667, kits/greyhaven-wildlife.md) and the hostile creatures' combat clips (#715, #722), the lynx and adder (#778) and the
// stag's fights and the highland ram (#782), the badger, river crayfish and bog toad (#783) and the cave bat (#784), following the farm animals' conventions:
//   ASSET_TOOLING_BLENDER=<blender> bun kits/greyhaven-wildlife.ts [--textures half]
// Each animal is one external.blender.script@1 run of kits/recipes/wildlife.py, with the farm-animals recipe
// (kits/recipes/farm_animals.py) as its declared Python input `farm`: the stag, doe, fox, wolf and rat over their hash-pinned
// CC0 Quaternius catalog payloads (imported offline from hydrated LFS storage), the rabbit, four birds, marsh lurker, adder, river
// crayfish, bog toad and cave bat authored by the recipe itself, and the spider adapted from its CC0 Quaternius mesh. The
// spider, marsh lurker, crayfish and doe (#968) also take wildlife_sculpts.py, monsters.py and skinned_bake.py, and the bog toad, cave
// bat and marsh adder (#1299) wildlife_bodies.py besides. The boar, the bear (#961),
// the badger, the lynx and the highland ram (#1298) are runs of wildlife_beasts.py on the shared quadruped.py instead. Those twelve bake their surface into one atlas and ship KTX2 textures
// and a level-of-detail chain (scripts/creature-lods.ts). Each GLB is checked through scene.import.gltf@2 and exported as a gltf-resources-v1
// bundle packed to <directory>/greyhaven.wildlife.tar, next to the measured greyhaven-wildlife-descriptor-v1,
// lineage.json and export.ref.json.
import path from "node:path";
import { mkdir, readFile, writeFile } from "node:fs/promises";
import { NodeIO } from "asset-tooling/gltf.ts";
import { GLTF_RESOURCES_BUNDLE_ALLOWED_VALIDATOR_WARNINGS, GLTF_RESOURCES_BUNDLE_PROFILE, exportAssetBundle } from "asset-tooling/asset-bundle.ts";
import { ASSET_BUNDLE_REF_FILE, readAssetBundleTar } from "asset-tooling/asset-bundle-pack.ts";
import { resolveAssetObject, storeAssetObject } from "asset-tooling/asset-store.ts";
import { readKitRecipe, runGameKit, TOOLING } from "asset-tooling/game-kit.ts";
import { canonicalJson } from "asset-tooling/canonical.ts";
import { createAssetCatalog } from "asset-tooling/catalog.ts";
import { importAssetCatalogStorageSource } from "asset-tooling/catalog-storage.ts";
import { executeGltfProductionImportOperation } from "asset-tooling/gltf-production-operations.ts";
import { blenderScriptSpec, runBlenderRecipe } from "asset-tooling/blender-recipe-run.ts";
import { ktx2Assets } from "asset-tooling/kit-bundle.ts";
import { documentTriangles, KIT_LOD_POLICY } from "asset-tooling/kit-lod-policy.ts";
import { parseAssetSpec } from "asset-tooling/schema.ts";
import type { AssetOperationResult, AssetRef } from "asset-tooling/operations.ts";
import { CREATURE_LOD_VARIANTS, creatureLods, type CreaturePose } from "asset-tooling/scripts/creature-lods.ts";

/** What the kit may cost: materials, megabytes of textures on the graphics card and of download, and what one entry may. */
export const BUDGET = { materials: 57, textureMemoryMB: 10, downloadMB: 33 };
const RECIPES = path.join(import.meta.dirname, "recipes");

type Json = Record<string, any>;
const ROOT = TOOLING;

/** One rolling release (Atlas Decision 7.1.5), never numbered. */
export const WILD_RELEASE = "greyhaven-wildlife";
export const WILD_TAR_NAME = "greyhaven.wildlife.tar";
export const WILD_DESCRIPTOR_SCHEMA = "greyhaven-wildlife-descriptor-v1";
export const WILD_DESCRIPTOR_ATTACHMENT = "wildlife-descriptor";
export const WILD_DESCRIPTOR_FILE = "greyhaven.wildlife.descriptor.json";
const UAA_CLIPS = { Idle: "Idle", Walk: "Walk", Eat: "Eating" } as const;
const UAA = { pack: "Quaternius Ultimate Animated Animals", file: "source.glb", sourceClips: UAA_CLIPS } as const;
const AUTHORED = { pack: null, file: null, sourceClips: null } as const;
/** The source clip each shipped clip comes from; "<clip>+layer" is that clip re-timed under a scripted additive pose (#715), and
 * "<clip>+<clip>+layer" several blended one into the next (#782). */
const STAG_CLIPS = {
  ...UAA_CLIPS, Run: "Gallop", Death: "Death+layer", Attack_A: "Idle+Gallop+layer", Attack_B: "Idle+layer", Hit: "Idle_HitReact_Left+layer", Alert: "Idle+layer",
} as const;
const WOLF_CLIPS = {
  ...UAA_CLIPS, Run: "Gallop", Death: "Death", Attack_A: "Attack+layer", Attack_B: "Attack+layer", Hit: "Idle_HitReact_Left+layer", Alert: "Idle+layer",
  hit_flinch_left: "Idle_HitReact_Right+layer", hit_flinch_right: "Idle_HitReact_Left+layer", hit_stagger: "Idle+layer", hit_knockback: "Death+Idle+layer",
} as const;
const RAT_CLIPS = {
  Idle: "Rat_Idle", Walk: "Rat_Walk", Eat: "Rat_Idle+layer", Run: "Rat_Run", Death: "Rat_Death",
  Attack_A: "Rat_Attack+layer", Attack_B: "Rat_Idle+layer", Hit: "Rat_Idle+layer", Alert: "Rat_Idle+layer",
  hit_flinch_left: "Rat_Idle+layer", hit_flinch_right: "Rat_Idle+layer", hit_stagger: "Rat_Idle+layer", hit_knockback: "Rat_Death+Rat_Idle+layer",
} as const;
export const WILD_ANIMALS = [
  { animal: "stag", sourceId: "quaternius.ultimate-animated-animals-stag-glb", member: "Stag.glb", bird: false, hostile: false, ...UAA, sourceClips: STAG_CLIPS },
  { animal: "doe", sourceId: "quaternius.ultimate-animated-animals-deer-glb", member: "Deer.glb", bird: false, hostile: false, ...UAA },
  { animal: "fox", sourceId: "quaternius.ultimate-animated-animals-fox-glb", member: "Fox.glb", bird: false, hostile: false, ...UAA },
  { animal: "rabbit", sourceId: null, member: null, bird: false, hostile: false, ...AUTHORED },
  { animal: "boar", sourceId: null, member: null, bird: false, hostile: true, ...AUTHORED },
  { animal: "crow", sourceId: null, member: null, bird: true, hostile: false, ...AUTHORED },
  { animal: "duck", sourceId: null, member: null, bird: true, hostile: false, ...AUTHORED },
  { animal: "heron", sourceId: null, member: null, bird: true, hostile: false, ...AUTHORED },
  { animal: "songbird", sourceId: null, member: null, bird: true, hostile: false, ...AUTHORED },
  { animal: "wolf", sourceId: "quaternius.ultimate-animated-animals-wolf-glb", member: "Wolf.glb", bird: false, hostile: true, ...UAA, sourceClips: WOLF_CLIPS },
  { animal: "rat", sourceId: "quaternius.easy-enemy-rat-glb", member: "Rat.glb", bird: false, hostile: true, pack: "Quaternius Easy Enemy", file: "source.glb", sourceClips: RAT_CLIPS },
  { animal: "bear", sourceId: null, member: null, bird: false, hostile: true, ...AUTHORED },
  { animal: "spider", sourceId: "quaternius.easy-enemy-spider-glb", member: "Spider.glb", bird: false, hostile: true, pack: "Quaternius Easy Enemy", file: "source.glb", sourceClips: null },
  { animal: "marsh-lurker", sourceId: null, member: null, bird: false, hostile: true, ...AUTHORED },
  { animal: "lynx", sourceId: null, member: null, bird: false, hostile: true, ...AUTHORED },
  { animal: "marsh-adder", sourceId: null, member: null, bird: false, hostile: true, ...AUTHORED },
  { animal: "highland-ram", sourceId: null, member: null, bird: false, hostile: false, ...AUTHORED },
  { animal: "badger", sourceId: null, member: null, bird: false, hostile: false, ...AUTHORED },
  { animal: "river-crayfish", sourceId: null, member: null, bird: false, hostile: true, ...AUTHORED },
  { animal: "bog-toad", sourceId: null, member: null, bird: false, hostile: true, ...AUTHORED },
  { animal: "cave-bat", sourceId: null, member: null, bird: false, hostile: true, ...AUTHORED },
] as const;
export type WildAnimal = (typeof WILD_ANIMALS)[number]["animal"];
/** Neutral animals that still fight when threatened (#782; the badger, #783): they carry the combat clips without being hostile. */
export const NEUTRAL_FIGHTERS: readonly WildAnimal[] = ["stag", "highland-ram", "badger"];
export const fights = (entry: (typeof WILD_ANIMALS)[number]) => entry.hostile || NEUTRAL_FIGHTERS.includes(entry.animal);
/** The combat clips (#715, #722, #782, #783): a looping in-place Run and one-shot attacks, flinch, death and alert. */
export const COMBAT_CLIPS = ["Run", "Attack_A", "Attack_B", "Hit", "Death", "Alert"] as const;
/** The hit reactions mmorpg's zone plays (#945, mmorpg #1627): a flinch from a blow on the beast's left or right, a stagger from a
 * critical blow and a knockback down and back up, each one-shot, in place and ending in the idle stance. */
export const REACTION_CLIPS = ["hit_flinch_left", "hit_flinch_right", "hit_stagger", "hit_knockback"] as const;
/** The beasts mmorpg fights (#889) carry the reactions. */
export const REACTING: readonly string[] = ["wolf", "rat", "boar", "bear", "spider", "marsh-lurker"];
/** The beasts wildlife_beasts.py builds on the shared quadruped (#961, #1298, #1324), each with the clip poses its levels are weighed
 * in: one baked material, KTX2 textures and a level-of-detail chain (scripts/creature-lods.ts). */
export const BEASTS: Partial<Record<string, readonly CreaturePose[]>> = {
  boar: [{ clip: "Walk", at: 0.3 }, { clip: "Run", at: 0.1667 }, { clip: "Attack_B", at: 0.625 }, { clip: "Death", at: "end" }],
  bear: [{ clip: "Walk", at: 0.3 }, { clip: "Run", at: 0.1667 }, { clip: "Attack_B", at: 0.625 }, { clip: "Death", at: "end" }],
  badger: [{ clip: "Walk", at: 0.3 }, { clip: "Attack_A", at: 0.2083 }, { clip: "Attack_B", at: 0.2917 }, { clip: "Death", at: "end" }],
  lynx: [{ clip: "Walk", at: 0.3 }, { clip: "Crouch_Stalk_Loop", at: 0.5 }, { clip: "Pounce_Lunge", at: 0.2083 }, { clip: "Death", at: "end" }],
  "highland-ram": [{ clip: "Walk", at: 0.3 }, { clip: "Attack_A", at: 0.3333 }, { clip: "Attack_B", at: 0.5417 }, { clip: "Death", at: "end" }],
};
/** The animals wildlife_sculpts.py models or paints with the monsters recipe's tools (#968), leveled in the same way. */
export const BAKED: Partial<Record<string, readonly CreaturePose[]>> = {
  spider: [{ clip: "Walk", at: 0.125 }, { clip: "Attack_A", at: 0.25 }, { clip: "hit_knockback", at: 0.4 }, { clip: "Death", at: "end" }],
  "marsh-lurker": [{ clip: "Walk", at: 0.25 }, { clip: "Attack_A", at: 0.25 }, { clip: "Attack_B", at: 0.5833 }, { clip: "Death", at: "end" }],
  "river-crayfish": [{ clip: "Walk", at: 0.25 }, { clip: "Alert", at: 0.4 }, { clip: "Attack_A", at: 0.75 }, { clip: "Death", at: "end" }],
  doe: [{ clip: "Walk", at: 0.3 }, { clip: "Walk", at: 0.8 }, { clip: "Eat", at: 2 }],
};
/** The animals wildlife_bodies.py builds round wildlife.py's own rigs, with the same baking tools (#1299), leveled in the same way. */
export const BODIED: Partial<Record<string, readonly CreaturePose[]>> = {
  "bog-toad": [{ clip: "Walk", at: 0.3 }, { clip: "Attack_A", at: 0.5417 }, { clip: "Attack_B", at: 0.3333 }, { clip: "Death", at: "end" }],
  "cave-bat": [{ clip: "Perch", at: 0 }, { clip: "Fly", at: 0.2083 }, { clip: "Dive_Contact", at: 0.3333 }, { clip: "Death", at: "end" }],
  "marsh-adder": [{ clip: "Idle_Coil_Loop", at: 0 }, { clip: "Slither_Loop", at: 0.5 }, { clip: "Warn_Hiss_Loop", at: 0.3 }, { clip: "Strike", at: 0.2083 }],
};
/** Every animal with one baked material and a level-of-detail chain, by any of the recipes. */
export const LEVELED = { ...BEASTS, ...BAKED, ...BODIED };
/** The kit standard's map size for the beasts' size class (asset-tooling, docs/kit-standard.md#creatures-and-characters) and the bake's samples per texel. */
const BEAST_TEXTURES = { textureSize: 512, bakeSamples: 8 } as const;
export const ONE_SHOT_CLIPS = [
  "Attack_A", "Attack_B", "Hit", "Death", "Alert", "Pounce_Windup", "Pounce_Lunge", "Pounce_Recover", "Strike", "Strike_Recover",
  "Launch", "Land", "Dive_Windup", "Dive_Contact", "Dive_Recover", ...REACTION_CLIPS,
] as const;
/** The forest lynx, marsh adder (#778) and cave bat (#784) have their own clip sets instead of Idle, Walk, Eat and the combat clips: the lynx
 * stalks and pounces in three phases, the adder rests coiled, slithers, rears to warn and strikes, the bat hangs at its roost,
 * launches, flies, dives in three phases and lands back. */
export const SPECIES_CLIPS = {
  lynx: ["Idle", "Walk", "Run", "Crouch_Stalk_Loop", "Pounce_Windup", "Pounce_Lunge", "Pounce_Recover", "Hit", "Death"],
  "marsh-adder": ["Idle_Coil_Loop", "Slither_Loop", "Warn_Hiss_Loop", "Strike", "Strike_Recover", "Hit", "Death"],
  "cave-bat": ["Perch", "Launch", "Idle", "Fly", "Dive_Windup", "Dive_Contact", "Dive_Recover", "Land", "Hit", "Death"],
} as const;
/** Every animal has Idle, Walk and Eat (grazing, rooting, pecking); the birds also a looping wingbeat, Fly; the hostile
 * wolf, boar, rat, bear, spider, marsh lurker, river crayfish and bog toad and the neutral stag, highland ram and badger also the combat clips;
 * the wolf, rat, boar, bear, spider and marsh lurker also the hit reactions (#945). */
export const WILD_CLIPS: Record<WildAnimal, readonly string[]> = Object.fromEntries(WILD_ANIMALS.map((entry) => [
  entry.animal, (SPECIES_CLIPS as Record<string, readonly string[]>)[entry.animal] ?? [
    "Idle", "Walk", "Eat", ...(entry.bird ? ["Fly"] : []), ...(fights(entry) ? COMBAT_CLIPS : []), ...(REACTING.includes(entry.animal) ? REACTION_CLIPS : []),
  ],
])) as Record<WildAnimal, readonly string[]>;
export const wildKey = (animal: WildAnimal) => `greyhaven.wild.${animal}`;
const POLICY = { allowedValidatorWarnings: [...GLTF_RESOURCES_BUNDLE_ALLOWED_VALIDATOR_WARNINGS] };

function single(result: AssetOperationResult): AssetRef {
  const output = result.outputs.output;
  if (!output || Array.isArray(output)) throw new Error("asset operation returned no single output");
  return output;
}

export function createWildAnimalAssetSpec({ animal, file, sourceSha256, scriptSha256, farmSha256, baking, blenderVersion }: {
  animal: WildAnimal; file: string | null; sourceSha256: string | null; scriptSha256: string; farmSha256: string;
  /** The hashes of the BAKED and BODIED animals' extra recipes. The doe also runs without them, in her source's flat colours (scripts/build-wildlife-coat.ts). */
  baking?: Record<"sculpts" | "monsters" | "bake" | "bodies", string>;
  blenderVersion: string;
}) {
  const baked = baking && (animal in BAKED || animal in BODIED);
  return parseAssetSpec({
    schemaVersion: 1, assetId: wildKey(animal), generator: { id: "external.blender.script", version: "1" }, randomness: { mode: "none" },
    inputs: {
      script: { path: "wildlife.py", sha256: scriptSha256 }, farm: { path: "farm_animals.py", sha256: farmSha256 },
      ...(baked ? { sculpts: { path: "wildlife_sculpts.py", sha256: baking.sculpts }, monsters: { path: "monsters.py", sha256: baking.monsters }, bake: { path: "skinned_bake.py", sha256: baking.bake } } : {}),
      ...(baked && animal in BODIED ? { bodies: { path: "wildlife_bodies.py", sha256: baking.bodies } } : {}),
      ...(file && sourceSha256 ? { source: { path: file, sha256: sourceSha256 } } : {}),
    }, models: {},
    // Cycles resolves a few rays that graze an edge differently between runs, so a baked texel may come out one level apart
    // (docs/greyhaven-monsters.md#build); everything else rebuilds byte for byte.
    parameters: { blenderVersion, arguments: { schemaVersion: 1, animal } }, output: { path: `${animal}.glb` }, reproducibility: { expected: baked ? "approximate" : "exact" },
  });
}

/** The spec of a beast on the shared quadruped: its recipe with the rig and the shared bake as declared Python inputs. */
export function createBeastAssetSpec({ animal, scriptSha256, rigSha256, bakeSha256, blenderVersion }:
  { animal: WildAnimal; scriptSha256: string; rigSha256: string; bakeSha256: string; blenderVersion: string }) {
  return blenderScriptSpec({
    assetId: wildKey(animal), blenderVersion, arguments: { schemaVersion: 1, animal, ...BEAST_TEXTURES }, output: `${animal}.glb`,
    inputs: { script: { path: "wildlife_beasts.py", sha256: scriptSha256 }, rig: { path: "quadruped.py", sha256: rigSha256 }, bake: { path: "skinned_bake.py", sha256: bakeSha256 } },
    reproducibility: "approximate", // a few baked texels may differ by some levels between runs (skinned_bake.py)
  });
}

export async function buildGreyhavenWildlife({ outDir, log = () => {} }: { outDir: string; log?: (line: string) => void }) {
  const root = path.resolve(outDir);
  await mkdir(root, { recursive: true });
  const read = async (file: string) => JSON.parse(await readFile(path.join(ROOT, file), "utf8"));
  const [providers, sources, storage] = await Promise.all(["catalog/providers.json", "catalog/sources.json", "catalog/storage.json"].map(read));
  const catalog = createAssetCatalog({ providers: providers.providers, sources: sources.sources });
  const recipe = await readKitRecipe(RECIPES, "wildlife.py");
  const farm = await readKitRecipe(RECIPES, "farm_animals.py");
  const [beasts, rig, bake, sculpts, monsters, bodies] = await Promise.all(["wildlife_beasts.py", "quadruped.py", "skinned_bake.py", "wildlife_sculpts.py", "monsters.py", "wildlife_bodies.py"].map((file) => readKitRecipe(RECIPES, file)));
  const baking = { sculpts: sculpts!.sha256, monsters: monsters!.sha256, bake: bake!.sha256, bodies: bodies!.sha256 };
  const io = new NodeIO();
  const built = [];
  for (const entry of WILD_ANIMALS) {
    const beast = entry.animal in BEASTS;
    log(`generate ${wildKey(entry.animal)} (external.blender.script@1 ${beast ? "wildlife_beasts" : "wildlife"} recipe${entry.sourceId ? ` over ${entry.sourceId}` : ", authored"})`);
    const workspace = path.join(root, "animals", entry.animal);
    const source = entry.sourceId ? (await importAssetCatalogStorageSource({ catalog, storage, sourceId: entry.sourceId, storageRoot: ROOT, objectStoreRoot: root })).asset as AssetRef : null;
    const { glb, observations } = await runBlenderRecipe(root, beast ? {
      workspace, files: { "wildlife_beasts.py": beasts!.bytes, "quadruped.py": rig!.bytes, "skinned_bake.py": bake!.bytes },
      spec: createBeastAssetSpec({ animal: entry.animal, scriptSha256: beasts!.sha256, rigSha256: rig!.sha256, bakeSha256: bake!.sha256, blenderVersion: beasts!.blenderVersion }),
    } : {
      workspace, files: {
        "wildlife.py": recipe.bytes, "farm_animals.py": farm.bytes, ...(source ? { [entry.file!]: await resolveAssetObject(root, source) } : {}),
        ...(entry.animal in BAKED || entry.animal in BODIED ? { "wildlife_sculpts.py": sculpts!.bytes, "monsters.py": monsters!.bytes, "skinned_bake.py": bake!.bytes } : {}),
        ...(entry.animal in BODIED ? { "wildlife_bodies.py": bodies!.bytes } : {}),
      },
      spec: createWildAnimalAssetSpec({ animal: entry.animal, file: entry.file, sourceSha256: source?.sha256 ?? null, scriptSha256: recipe.sha256, farmSha256: farm.sha256, baking, blenderVersion: recipe.blenderVersion }),
    });
    const poses = LEVELED[entry.animal];
    const importGlb = async (stored: AssetRef) => single(await executeGltfProductionImportOperation(root, { inputs: { source: stored }, parameters: { policy: POLICY } }));
    const imported = await importGlb(glb);
    if (poses) {
      log(`levels of detail for ${wildKey(entry.animal)}`);
      const lods = await creatureLods(root, imported, { key: wildKey(entry.animal), poses, joints: observations.joints, workspace: path.join(root, "silhouettes", entry.animal), importGlb });
      built.push({ entry, source, glb, observations, document: lods.document, lods, variants: await ktx2Assets(root, WILD_RELEASE, lods.assets) });
    } else {
      const document = await io.readBinary(new Uint8Array(await resolveAssetObject(root, imported)));
      built.push({ entry, source, glb, observations, document, lods: null, variants: [imported] });
    }
  }

  log("measure the wildlife descriptor");
  const recipeRef = { script: "kits/recipes/wildlife.py", sha256: recipe.sha256, farm: { script: "kits/recipes/farm_animals.py", sha256: farm.sha256 } };
  const bakeRef = { script: "asset-tooling/adapters/blender/skinned_bake.py", sha256: bake!.sha256 };
  const beastRef = { script: "kits/recipes/wildlife_beasts.py", sha256: beasts!.sha256, rig: { script: "asset-tooling/adapters/blender/quadruped.py", sha256: rig!.sha256 }, bake: bakeRef };
  const bakedRef = {
    ...recipeRef, sculpts: { script: "kits/recipes/wildlife_sculpts.py", sha256: sculpts!.sha256 },
    monsters: { script: "kits/recipes/monsters.py", sha256: monsters!.sha256 }, bake: bakeRef,
  };
  const bodiedRef = { ...bakedRef, bodies: { script: "kits/recipes/wildlife_bodies.py", sha256: bodies!.sha256 } };
  const recipeOf = (animal: WildAnimal) => animal in BEASTS ? beastRef : animal in BODIED ? bodiedRef : animal in BAKED ? bakedRef : recipeRef;
  const descriptor = {
    schema: WILD_DESCRIPTOR_SCHEMA, units: "metre", up: "+Y", facing: "+Z", handedness: "right", origin: "footprint-ground-center",
    placement: "Cosmetic wildlife and the hostile creatures' presentation. The consumer owns world placement, wandering, flight paths, fleeing, collision, combat and gameplay; none is implied here.",
    clips: {
      names: [...new Set(["Idle", "Walk", "Eat", "Fly", ...COMBAT_CLIPS, ...Object.values(SPECIES_CLIPS).flat(), ...REACTION_CLIPS])], required: ["Idle", "Walk", "Eat"], birds: ["Fly"], hostile: [...COMBAT_CLIPS],
      species: SPECIES_CLIPS,
      reactions: { clips: [...REACTION_CLIPS], animals: [...REACTING], ends: "Idle", rootMotion: "in-place" },
      oneShot: [...ONE_SHOT_CLIPS], rootMotion: "in-place; travelSpeed (m/s) or rootTravel says how far the consumer moves the root", loop: "every clip but the oneShot ones",
    },
    lodPolicy: KIT_LOD_POLICY,
    assets: built.map(({ entry, source, observations, document, lods }) => ({
      key: wildKey(entry.animal), variant: "default", animal: entry.animal, bird: entry.bird, hostile: entry.hostile, combat: fights(entry),
      idleBounds: observations.idleBounds,
      size: Object.fromEntries((["width", "height", "depth"] as const).map((name, axis) => [name, +(observations.idleBounds.max[axis] - observations.idleBounds.min[axis]).toFixed(5)])),
      triangles: documentTriangles(document),
      joints: observations.joints,
      clips: Object.fromEntries(document.getRoot().listAnimations().map((a) => [a.getName(), {
        seconds: +Math.max(...a.listSamplers().map((s) => s.getInput()!.getMax([])[0]!)).toFixed(5),
        source: entry.sourceClips ? (entry.sourceClips as Record<string, string>)[a.getName()] : "authored",
        loop: observations.clips[a.getName()].loop,
        ...(observations.clips[a.getName()].contactSeconds === undefined ? {} : { contactSeconds: observations.clips[a.getName()].contactSeconds }),
        ...(observations.clips[a.getName()].travelSpeed === undefined ? {} : { travelSpeed: observations.clips[a.getName()].travelSpeed }),
        ...(observations.clips[a.getName()].rootTravel === undefined ? {} : { rootTravel: observations.clips[a.getName()].rootTravel }),
      }])),
      walkTravel: observations.walkTravel,
      restClip: observations.restClip, moveClip: observations.moveClip,
      ...(observations.length === undefined ? {} : { length: observations.length }),
      // The bat flies, so its origin is its centre: where it hangs from in Perch and lies once dead (#784).
      ...(observations.flight === undefined ? {} : { flight: observations.flight }),
      // A box around the idle pose for the consumer's creature collision (#778); the consumer may shrink or swap it.
      collisionProxy: {
        shape: "box", pose: observations.restClip,
        center: (observations.idleBounds.min as number[]).map((low, axis) => +((low + observations.idleBounds.max[axis]) / 2).toFixed(5)),
        size: (observations.idleBounds.min as number[]).map((low, axis) => +(observations.idleBounds.max[axis] - low).toFixed(5)),
      },
      // The LEVELED animals (#961, #968, #1298, #1299) follow the kit LOD policy (#960): lod1-lod3 keep LOD0's vertices, skin and clips.
      ...(lods ? {
        lods: lods.variants.slice(1).map(({ variant, triangles, errorM }) => ({ variant, triangles, errorM: +(errorM ?? 0).toFixed(5) })),
        lodChain: lods.chain,
      } : {}),
      provenance: source
        ? { pack: entry.pack, member: entry.member, catalogSource: entry.sourceId, license: "CC0-1.0", source, recipe: recipeOf(entry.animal) }
        : { authored: "original scripted model, rig and clips", license: "original", recipe: recipeOf(entry.animal) },
    })),
  };
  const descriptorBytes = Buffer.from(`${canonicalJson(descriptor)}\n`);
  await writeFile(path.join(root, WILD_DESCRIPTOR_FILE), descriptorBytes);
  const attachment = (await storeAssetObject(root, { bytes: descriptorBytes, kind: "descriptor", mediaType: "application/json", metadata: { schema: WILD_DESCRIPTOR_SCHEMA } })).asset;

  log("export gltf-resources-v1 bundle and pack the release tar");
  const bundleDir = path.join(root, "bundle");
  const exported = await exportAssetBundle(root, bundleDir, {
    parameters: {
      profile: GLTF_RESOURCES_BUNDLE_PROFILE,
      assets: built.flatMap(({ entry, variants }, index) => variants.map((_, v) => ({
        key: wildKey(entry.animal), variant: CREATURE_LOD_VARIANTS[v]!, ...(index === 0 && v === 0 ? { attachments: [{ name: WILD_DESCRIPTOR_ATTACHMENT }] } : {}),
      }))),
    },
    inputs: { assets: built.flatMap(({ variants }) => variants), attachments: [attachment] },
  });
  const tar = path.join(root, WILD_TAR_NAME);
  const pack = Bun.spawnSync(["bun", path.join(ROOT, "scripts/pack-asset-bundle.ts"), bundleDir, tar], { stdout: "pipe", stderr: "pipe" });
  if (pack.exitCode !== 0) throw new Error(`bundle packing failed: ${pack.stderr.toString()}`);
  const packed = JSON.parse(pack.stdout.toString());
  const ref = readAssetBundleTar(await readFile(tar)).find((item) => item.path === ASSET_BUNDLE_REF_FILE);
  if (!ref) throw new Error("packed wildlife bundle has no export ref");
  await writeFile(path.join(root, ASSET_BUNDLE_REF_FILE), ref.bytes);
  const lineage = {
    release: WILD_RELEASE, recipe: { ...recipeRef, blenderVersion: recipe.blenderVersion },
    animals: Object.fromEntries(built.map(({ entry, source, glb, variants, observations }) => [entry.animal, {
      key: wildKey(entry.animal), catalogSource: entry.sourceId, license: source ? "CC0-1.0" : "original", source, generated: glb, imported: variants[0], observations,
    }])),
  };
  await writeFile(path.join(root, "lineage.json"), `${JSON.stringify(lineage, null, 2)}\n`);
  return {
    bundleDir, exportRefPath: path.join(root, ASSET_BUNDLE_REF_FILE), tar, tarSha256: packed.sha256 as string, tarByteLength: packed.byteLength as number, descriptor, manifest: exported.manifest,
    exportRef: JSON.parse(ref.bytes.toString("utf8")) as Json, lineage, glbs: Object.fromEntries(built.map(({ entry, glb }) => [entry.animal, glb])) as Record<WildAnimal, AssetRef>,
  };
}

if (import.meta.main) await runGameKit({ repository: path.join(import.meta.dirname, ".."), name: "greyhaven.wildlife", budget: BUDGET, build: buildGreyhavenWildlife });
