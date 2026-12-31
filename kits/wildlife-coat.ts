// The painted coat (asset-tooling#1324) for an animal that keeps its CC0 mesh: the doe as kits/recipes/wildlife.py builds her uncoated, and
// the same mesh, rig and clips in a coat painted and baked by kits/recipes/wildlife_coat.py. To compare only: the game's doe
// has the coat of kits/recipes/wildlife_sculpts.py, which the owner approved (asset-tooling#968).
//   ASSET_TOOLING_BLENDER=<blender> bun kits/wildlife-coat.ts --out <directory>
// It writes <directory>/<animal>/before/<animal>.glb and <directory>/<animal>/after/<animal>.glb; asset-tooling's scripts/review-creature.py
// renders the two side by side. In asset-tooling, first run git lfs pull --include="assets/canonical/quaternius.ultimate-animated-animals-deer-glb/**".
import path from "node:path";
import { mkdir, readFile } from "node:fs/promises";
import { resolveAssetObject } from "asset-tooling/asset-store.ts";
import { blenderScriptSpec, runBlenderRecipe } from "asset-tooling/blender-recipe-run.ts";
import { createAssetCatalog } from "asset-tooling/catalog.ts";
import { importAssetCatalogStorageSource } from "asset-tooling/catalog-storage.ts";
import { readKitRecipe, TOOLING as ROOT } from "asset-tooling/game-kit.ts";
import { createWildAnimalAssetSpec, WILD_ANIMALS, wildKey } from "./greyhaven-wildlife.ts";

const readRecipe = (name: string) => readKitRecipe(path.join(import.meta.dirname, "recipes"), name);
/** The coats wildlife_coat.py has, each with the kit standard's map size for its animal's size class. */
export const COATED = [{ animal: "doe", textureSize: 512 }] as const;
const BAKE_SAMPLES = 8;

export async function buildWildlifeCoat({ outDir, log = () => {} }: { outDir: string; log?: (line: string) => void }) {
  const root = path.resolve(outDir);
  await mkdir(root, { recursive: true });
  const read = async (file: string) => JSON.parse(await readFile(path.join(ROOT, file), "utf8"));
  const [providers, sources, storage] = await Promise.all(["catalog/providers.json", "catalog/sources.json", "catalog/storage.json"].map(read));
  const catalog = createAssetCatalog({ providers: providers.providers, sources: sources.sources });
  const [wildlife, farm, coat, bake] = await Promise.all([readRecipe("wildlife.py"), readRecipe("farm_animals.py"),
    readRecipe("wildlife_coat.py"), readRecipe("skinned_bake.py")]);
  const built = [];
  for (const { animal, textureSize } of COATED) {
    const entry = WILD_ANIMALS.find((item) => item.animal === animal)!;
    const { asset: source } = await importAssetCatalogStorageSource({ catalog, storage, sourceId: entry.sourceId!, storageRoot: ROOT, objectStoreRoot: root });
    log(`${wildKey(animal)}: wildlife.py (uncoated)`);
    const before = await runBlenderRecipe(root, {
      workspace: path.join(root, animal, "before"),
      files: { "wildlife.py": wildlife.bytes, "farm_animals.py": farm.bytes, [entry.file!]: await resolveAssetObject(root, source) },
      spec: createWildAnimalAssetSpec({ animal, file: entry.file, sourceSha256: source.sha256, scriptSha256: wildlife.sha256, farmSha256: farm.sha256, blenderVersion: wildlife.blenderVersion }),
    });
    log(`${wildKey(animal)}: wildlife_coat.py (paint and bake)`);
    const after = await runBlenderRecipe(root, {
      workspace: path.join(root, animal, "after"),
      files: { "wildlife_coat.py": coat.bytes, "skinned_bake.py": bake.bytes, "source.glb": await resolveAssetObject(root, before.glb) },
      spec: blenderScriptSpec({ assetId: wildKey(animal), blenderVersion: coat.blenderVersion,
        inputs: { script: { path: "wildlife_coat.py", sha256: coat.sha256 }, bake: { path: "skinned_bake.py", sha256: bake.sha256 }, source: { path: "source.glb", sha256: before.glb.sha256 } },
        // approximate: a few baked texels may differ by some levels between runs (skinned_bake.py)
        arguments: { schemaVersion: 1, animal, textureSize, bakeSamples: BAKE_SAMPLES }, output: `${animal}.glb`, reproducibility: "approximate" }),
    });
    built.push({ animal, textureSize, before: path.join(root, animal, "before", `${animal}.glb`), after: path.join(root, animal, "after", `${animal}.glb`), observations: after.observations });
  }
  return built;
}

if (import.meta.main) {
  const args = process.argv.slice(2);
  if (args.length !== 2 || args[0] !== "--out") {
    console.error("Usage: ASSET_TOOLING_BLENDER=<blender> bun kits/wildlife-coat.ts --out <directory>");
    process.exit(2);
  }
  console.log(JSON.stringify(await buildWildlifeCoat({ outDir: args[1]!, log: (line) => console.error(`[coat] ${line}`) }), null, 2));
}
