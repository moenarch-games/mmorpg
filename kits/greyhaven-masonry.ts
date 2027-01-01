// Build the Greyhaven waterside masonry kit (kits/greyhaven-masonry.md) from the scripted recipe
// kits/recipes/greyhaven_masonry.py:
//   ASSET_TOOLING_BLENDER=<blender> bun kits/greyhaven-masonry.ts [--textures half]
// Each piece's level is one external.blender.script@1 run (ASSET_TOOLING_JOBS at a time, default 3), imported through
// scene.import.gltf@2, all on one stone atlas. <directory> becomes the object-store root; the bundle is exported to
// <directory>/bundle and packed to <directory>/greyhaven-masonry.kit.tar. No game places the kit yet (mmorpg#1598).
import path from "node:path";
import { mkdir, writeFile } from "node:fs/promises";
import { NodeIO, type Document } from "asset-tooling/gltf.ts";
import { KHRTextureBasisu } from "asset-tooling/gltf.ts";
import { GLTF_RESOURCES_BUNDLE_PROFILE } from "asset-tooling/asset-bundle.ts";
import { resolveAssetObject, storeAssetObject } from "asset-tooling/asset-store.ts";
import { runBlenderRecipe } from "asset-tooling/blender-recipe-run.ts";
import { blenderScriptSpec } from "asset-tooling/blender-script-spec.ts";
import { pLimit, readKitRecipe, runGameKit } from "asset-tooling/game-kit.ts";
import { canonicalJson } from "asset-tooling/canonical.ts";
import { executeGltfProductionImportOperation } from "asset-tooling/gltf-production-operations.ts";
import { sha256Bytes } from "asset-tooling/hash.ts";
import {
  HIGH_TO_LOW_RECIPE, HIGH_TO_LOW_REVIEW_ENV, HIGH_TO_LOW_TEXEL, highToLowMapEdge, highToLowTriptych, markHighToLow, runHighToLow, surfaceArea,
  type HighToLowSourceParameters,
} from "asset-tooling/high-to-low.ts";
import { buildKitPart, documentBounds, exportKitBundle, ktx2Assets, round, scaledLodDistances, single, triangles, type KitPart } from "asset-tooling/kit-bundle.ts";
import type { AssetRef } from "asset-tooling/operations.ts";
import { withLightingAttributes } from "asset-tooling/scripts/baked-rock-kit.ts";

/** What the kit may cost: materials, megabytes of textures on the graphics card and of download, and what one entry may. */
export const BUDGET = { materials: 2, textureMemoryMB: 14, downloadMB: 6 };
const RECIPES = path.join(import.meta.dirname, "recipes");

const HEIGHTS = ["h10", "h15", "h20"] as const;
/** The recipe's pieces, in its order (`PIECES` in greyhaven_masonry.py). */
export const MASONRY_PIECES = [
  ...HEIGHTS.flatMap((h) => [`wall-2m-${h}`, `wall-1m-${h}`, `curve-outer-${h}`, `curve-inner-${h}`, `corner-outer-${h}`, `corner-inner-${h}`]),
  "cap-2m", "cap-1m",
  ...HEIGHTS.map((h) => `steps-${h}`), "landing",
  ...HEIGHTS.map((h) => `abutment-${h}`),
  "foundation-8x6", "foundation-6x7", "foundation-8x7", "plinth-2m", "plinth-1m", "plinth-corner",
  "boulder-1", "boulder-2", "boulder-3", "riffle-2m", "riffle-3m", "cascade-2m", "cascade-3m",
] as const;
export type MasonryPiece = (typeof MASONRY_PIECES)[number];
export const MASONRY_VARIANTS = ["default", "lod1", "lod2"] as const;
/** Pieces whose coarsest level would not halve the one before ship two levels (`LEVELS` in the recipe). */
export const MASONRY_TWO_LEVELS: readonly MasonryPiece[] = ["cap-2m", "cap-1m", "landing", "plinth-1m"];
export const masonryVariants = (piece: MasonryPiece) => MASONRY_VARIANTS.slice(0, MASONRY_TWO_LEVELS.includes(piece) ? 2 : 3);
export const MASONRY_KEY_PREFIX = "greyhaven-masonry.kit";
/** One rolling release (Atlas Decision 7.1.5), never numbered. */
export const MASONRY_RELEASE = "greyhaven-masonry";
export const MASONRY_TAR_NAME = "greyhaven-masonry.kit.tar";
export const MASONRY_MATERIAL = "greyhaven-masonry";
export const MASONRY_DESCRIPTOR_SCHEMA = "greyhaven-masonry-descriptor-v1";
export const MASONRY_DESCRIPTOR_ATTACHMENT = "greyhaven-masonry-descriptor";
/** Full-detail triangle ceilings: the kit standard's modular guide, bed stones a little over its small-prop guide for the 3 m sill, and its hero guide for whole-house foundations. */
export const MASONRY_TRIANGLE_BUDGET = { modular: 1000, stones: 2200, foundation: 9000 } as const;
/** Where LOD0 and lod1 end for a piece up to 1 m across, in metres at the reference FOV; scaledLodDistances grows them. */
export const MASONRY_LOD_DISTANCES = [60, 180] as const;
const LOD_REFERENCE_FOV_Y = 60;
/** The recipe exports no tangents: withLightingAttributes adds them after the import. */
const VALIDATOR_WARNINGS = ["MESH_PRIMITIVE_GENERATED_TANGENT_SPACE"];
/** Recipe observations copied into the descriptor when a piece declares them. */
const EXTRAS = ["family", "module", "sockets", "bury"] as const;

/**
 * Pieces built high to low (#1038, kits/greyhaven-masonry.md#high-to-low) through src/high-to-low.ts's operations: the
 * recipe's `source` level (its relief on a 2 cm grid), stone detail on it (`mesh.high-to-low.source@1`), LOD0 collapsed
 * to the recipe's own LOD0 triangles (`simplify`), the source's object-space normal and occlusion baked onto TEXCOORD_1
 * beside the atlas on TEXCOORD_0 (`bake`), and the next `levels - 1` levels collapsed from that LOD0 to the recipe's own
 * counts, keeping both UV sets, so they read the one bake through its mip chain. A level past them stays the recipe's
 * own: a collapse cannot reach the wall's 34-triangle lod2, whose coping the recipe merges into strips (five closed
 * stones alone take 60), and at its switch the bake shows on a few pixels. The kit's other pieces follow in #1029's slice 4.
 */
export const MASONRY_HIGH_TO_LOW: Partial<Record<MasonryPiece, { detail: Omit<HighToLowSourceParameters, "material"> & { material: "stone" }; levels: number }>> = {
  "wall-2m-h15": { detail: { material: "stone", seed: 915, amplitude: 0.008, edge: 0.012 }, levels: 2 },
};
/** The high-to-low pieces' material: the atlas on TEXCOORD_0 with each piece's bake on TEXCOORD_1 (one page each, for now). */
export const MASONRY_BAKED_MATERIAL = "greyhaven-masonry-baked";
const ATLAS_TEXTURES = ["greyhaven-masonry-colour", "greyhaven-masonry-normal", "greyhaven-masonry-orm"] as const;

export const masonryKey = (piece: MasonryPiece) => `${MASONRY_KEY_PREFIX}.${piece}`;

export function createMasonrySpec({ piece, level, scriptSha256, commonSha256, blenderVersion }: {
  piece: MasonryPiece; level: number | "source"; scriptSha256: string; commonSha256: string; blenderVersion: string;
}) {
  return blenderScriptSpec({
    assetId: masonryKey(piece),
    inputs: { script: { path: "greyhaven_masonry.py", sha256: scriptSha256 }, common: { path: "kit_common.py", sha256: commonSha256 } },
    blenderVersion, arguments: { schemaVersion: 1, piece, level }, output: "masonry.glb",
  });
}

type Built = KitPart & { piece: MasonryPiece; variant: (typeof MASONRY_VARIANTS)[number]; highToLow?: boolean };

/**
 * One piece high to low (MASONRY_HIGH_TO_LOW): the module's operations from the recipe's source level, each level
 * replacing the recipe's in `levels` (same triangles, sockets and frame), its material the atlas plus its bake.
 */
async function masonryHighToLow(root: string, piece: MasonryPiece, recipeLevels: Built[], recipe: { files: Record<string, Uint8Array>; spec: (level: "source") => ReturnType<typeof createMasonrySpec> }, log: (line: string) => void) {
  const { detail, levels: count } = MASONRY_HIGH_TO_LOW[piece]!;
  const levels = recipeLevels.slice(0, count);
  const io = new NodeIO();
  const read = async (asset: AssetRef) => io.readBinary(new Uint8Array(await resolveAssetObject(root, asset)));
  log(`high to low ${piece}: the recipe's source level, then ${detail.material} detail (mesh.high-to-low.source@1)`);
  const { glb: recipeSource, observations: sourceLevel } = await runBlenderRecipe(root, { workspace: path.join(root, "pieces", `${piece}.source`), files: recipe.files, spec: recipe.spec("source") });
  const source = await runHighToLow(root, "source", { parameters: detail, inputs: { mesh: recipeSource } });
  log(`high to low ${piece}: LOD0 at ${triangles(levels[0]!.document)} triangles (mesh.high-to-low.simplify@1)`);
  const lod0 = await runHighToLow(root, "simplify", { parameters: { triangles: triangles(levels[0]!.document) }, inputs: { mesh: source.asset } });
  const area = surfaceArea(await read(lod0.asset)), size = highToLowMapEdge(area);
  log(`high to low ${piece}: object-space normal and occlusion on TEXCOORD_1 at ${size} px for ${round(area)} m² (mesh.high-to-low.bake@1)`);
  const baked = await runHighToLow(root, "bake", { parameters: { size, channel: "uv1", maps: ["normal", "occlusion"] }, inputs: { source: source.asset, mesh: lod0.asset } });
  const glbs = [baked.asset];
  for (const level of levels.slice(1)) {
    log(`high to low ${piece}: ${level.variant} at ${triangles(level.document)} triangles from the baked LOD0, both UV sets kept`);
    glbs.push((await runHighToLow(root, "simplify", { parameters: { triangles: triangles(level.document) }, inputs: { mesh: baked.asset } })).asset);
  }
  const atlas = new Map(levels[0]!.document.getRoot().listTextures().map((texture) => [texture.getName(), texture.getImage()!]));
  const material = `${MASONRY_BAKED_MATERIAL}.${piece}`;
  let maps: Map<string, Uint8Array> | undefined;
  for (const [index, glb] of glbs.entries()) {
    const imported = single(await executeGltfProductionImportOperation(root, { inputs: { source: glb }, parameters: { policy: { allowedValidatorWarnings: VALIDATOR_WARNINGS } } }));
    const document = await read(imported);
    const [only, ...others] = document.getRoot().listMaterials();
    if (!only || others.length) throw new Error(`${piece} ${levels[index]!.variant}: a high-to-low level has one material`);
    markHighToLow(only.setName(material));
    // The atlas exactly as the kit stores it; the bake named for the piece, every level on LOD0's bytes.
    for (const texture of document.getRoot().listTextures()) {
      const name = texture.getName();
      if ((ATLAS_TEXTURES as readonly string[]).includes(name)) texture.setImage(atlas.get(name)!).setMimeType("image/png");
      else if (texture === only.getNormalTexture() || texture === only.getOcclusionTexture()) texture.setName(`${material}.${texture === only.getNormalTexture() ? "normal" : "occlusion"}`);
      else throw new Error(`${piece} ${levels[index]!.variant}: unexpected texture '${name}'`);
    }
    maps ??= new Map(document.getRoot().listTextures().filter((t) => t.getName().startsWith(material)).map((t) => [t.getName(), t.getImage()!]));
    for (const texture of document.getRoot().listTextures()) if (maps.has(texture.getName())) texture.setImage(maps.get(texture.getName())!);
    const level = levels[index]!;
    level.document = document;
    level.asset = (await storeAssetObject(root, { bytes: await io.writeBinary(document), kind: "scene", mediaType: "model/gltf-binary" })).asset;
    level.highToLow = true;
  }
  const entry = {
    recipe: HIGH_TO_LOW_RECIPE, material,
    source: { level: "source", triangles: (source.observations as { triangles: number }).triangles, recipeTriangles: (sourceLevel as { triangleCount: number }).triangleCount, ...detail },
    maps: { texCoord: 1, normalMapSpace: "object", normal: size, occlusion: size, areaM2: round(area), texelMetres: round(Math.sqrt(area / (baked.observations as { coverage: number }).coverage) / size), targetTexelMetres: round(HIGH_TO_LOW_TEXEL) },
    levels: levels.map((level) => ({ variant: level.variant, triangles: triangles(level.document) })),
    recipeLevels: recipeLevels.slice(count).map((level) => level.variant),
  };
  return { entry, review: { source: source.asset, game: baked.asset } };
}

export async function buildGreyhavenMasonry({ outDir, log = () => {} }: { outDir: string; log?: (line: string) => void }) {
  const root = path.resolve(outDir);
  await mkdir(root, { recursive: true });
  const source = await readKitRecipe(RECIPES, "greyhaven_masonry.py");
  const common = await readKitRecipe(RECIPES, "kit_common.py");
  const pool = pLimit(process.env.ASSET_TOOLING_JOBS ? Number(process.env.ASSET_TOOLING_JOBS) : 3);
  const jobs = MASONRY_PIECES.flatMap((piece) => masonryVariants(piece).map((variant, level) => ({ piece, variant, level })));
  const built: Built[] = await Promise.all(jobs.map(({ piece, variant, level }) => pool(async () => {
    log(`generate ${piece} ${variant}`);
    return { piece, variant, ...await buildKitPart(root, {
      workspace: path.join(root, "pieces", `${piece}.${variant}`), allowedValidatorWarnings: VALIDATOR_WARNINGS,
      files: { "greyhaven_masonry.py": source.bytes, "kit_common.py": common.bytes },
      spec: createMasonrySpec({ piece, level, scriptSha256: source.sha256, commonSha256: common.sha256, blenderVersion: source.blenderVersion }),
    }) };
  })));

  const highToLow: Partial<Record<MasonryPiece, Awaited<ReturnType<typeof masonryHighToLow>>["entry"]>> = {};
  const reviewDirectory = process.env[HIGH_TO_LOW_REVIEW_ENV];
  for (const piece of Object.keys(MASONRY_HIGH_TO_LOW) as MasonryPiece[]) {
    const levels = built.filter((part) => part.piece === piece);
    const recipeLod0 = levels[0]!.asset;
    const { entry, review } = await masonryHighToLow(root, piece, levels, {
      files: { "greyhaven_masonry.py": source.bytes, "kit_common.py": common.bytes },
      spec: (level) => createMasonrySpec({ piece, level, scriptSha256: source.sha256, commonSha256: common.sha256, blenderVersion: source.blenderVersion }),
    }, log);
    highToLow[piece] = entry;
    if (reviewDirectory) {
      // The triptych against the source: the high-to-low LOD0 (object space), and the recipe's own LOD0 as it shipped before.
      await mkdir(reviewDirectory, { recursive: true });
      const file = async (name: string, asset: AssetRef) => {
        const at = path.join(reviewDirectory, name);
        await writeFile(at, new Uint8Array(await resolveAssetObject(root, asset)));
        return at;
      };
      const sourceFile = await file(`${masonryKey(piece)}.source.glb`, review.source);
      await highToLowTriptych({ out: reviewDirectory, name: masonryKey(piece), source: sourceFile, game: await file(`${masonryKey(piece)}.glb`, review.game), log });
      await highToLowTriptych({ out: reviewDirectory, name: `${masonryKey(piece)}.recipe`, source: sourceFile, game: await file(`${masonryKey(piece)}.recipe.glb`, recipeLod0), normalSpace: "tangent", log });
    }
  }

  log("add tangents");
  const io = new NodeIO().registerExtensions([KHRTextureBasisu]);
  const finished: AssetRef[] = [];
  const atlas = new Map<string, string>();
  for (const part of built) {
    for (const texture of part.document.getRoot().listTextures()) {
      const sha = sha256Bytes(texture.getImage()!);
      const name = texture.getName();
      if ((atlas.get(name) ?? sha) !== sha) throw new Error(`${part.piece} ${part.variant}: texture '${name}' differs from the shared atlas`);
      atlas.set(name, sha);
    }
    // An object-space bake needs no tangents; the atlas's tangent-space normal map does.
    if (!part.highToLow) await withLightingAttributes(part.document);
    finished.push((await storeAssetObject(root, { bytes: await io.writeBinary(part.document), kind: "scene", mediaType: "model/gltf-binary" })).asset);
  }

  log("measure the descriptor");
  const tan = Math.tan((LOD_REFERENCE_FOV_Y / 2) * Math.PI / 180);
  const assets = MASONRY_PIECES.map((piece) => {
    const levels = built.filter((part) => part.piece === piece);
    const { document, observations } = levels[0]!;
    const bounds = documentBounds(document);
    const radius = round(Math.hypot(...[0, 1, 2].map((k) => bounds.max[k]! - bounds.min[k]!)) / 2);
    const distances = scaledLodDistances(MASONRY_LOD_DISTANCES, bounds);
    const collision = observations.collisionProxies ? { collisionProxies: observations.collisionProxies }
      : observations.collisionMesh ? { collisionMesh: observations.collisionMesh } : { collision: observations.collision };
    const entry: Record<string, unknown> = {
      key: masonryKey(piece), role: piece, triangles: triangles(document), bounds,
      footprint: { width: round(bounds.max[0] - bounds.min[0]), depth: round(bounds.max[2] - bounds.min[2]), height: round(bounds.max[1] - bounds.min[1]) },
      ...collision,
      lods: {
        boundingSphere: { center: [0, 1, 2].map((k) => round((bounds.min[k]! + bounds.max[k]!) / 2)), radius },
        levels: levels.map((level, index) => {
          const distance = index < levels.length - 1 ? distances[index] : undefined;
          return { variant: level.variant, triangles: triangles(level.document), minScreenSize: distance ? round(Number((radius / (distance * tan)).toFixed(4))) : 0, referenceMaxDistance: distance ?? null };
        }),
      },
    };
    for (const extra of EXTRAS) if (observations[extra] !== undefined) entry[extra] = observations[extra];
    if (highToLow[piece]) entry.highToLow = highToLow[piece];
    return entry;
  });
  const descriptor = {
    schema: MASONRY_DESCRIPTOR_SCHEMA, units: "metre", up: "+Y", facing: "+Z", handedness: "right",
    grid: { horizontal: 0.5, vertical: 0.25 },
    origin: "Walls, caps, steps and abutments: on the walkable top (y = 0, the bank) at the middle of the water face line, the water towards +Z. Foundations and plinths: on the house's ground line, the house's outer wall face on the origin. Landing: its top at the face line. Bed stones: on the bed.",
    placement: "Walls lean back 0.05 m per metre of height and run 0.3 m (`bury`) below the bed; the bank's ground meets their coping at y = 0. Pieces snap where their `socket.snap.*` nodes (in the GLB and in `sockets`) meet with the same yaw. `socket.attach.landing` on a flight takes the landing's origin; `socket.attach.bridge` is the abutment's face-line centre, the settlement props' footbridge running along its Z axis; `socket.attach.house` takes an Outpost house composition's origin. A flight's `module.cut` is the bank the game's terrain removes for it.",
    lodSelection: {
      metric: "projected-bounding-sphere-height-fraction", referenceFovYDegrees: LOD_REFERENCE_FOV_Y,
      rule: "Use the first level whose minScreenSize is at most the asset's projected bounding-sphere diameter divided by the viewport height (radius / (distance * tan(fovY / 2)), scaled by the instance scale). referenceMaxDistance is the distance in metres at which that level ends for an unscaled instance at referenceFovYDegrees.",
    },
    highToLow: {
      recipe: HIGH_TO_LOW_RECIPE,
      rule: "An asset with `highToLow` is built high to low (asset-tooling#1038): the levels in `highToLow.levels` draw with a material of their own (`highToLow.material`), the kit's atlas on TEXCOORD_0 (base colour times COLOR_0, roughness) and maps baked from a detailed source on TEXCOORD_1: normalTexture (texCoord 1) in object space (extras.normalMapSpace \"object\": the mesh's local normal x 0.5 + 0.5, linear, glTF's +Y-up frame; render-engine NormalMapSpace::Object with UvChannel::Uv1, three-lighting normalMapSpace 'object' and normalMapChannel 'uv1') and occlusionTexture (texCoord 1). They share the one bake and carry no tangents; the levels in `highToLow.recipeLevels` are the recipe's own, on the kit's atlas material.",
    },
    assets,
  };
  const descriptorAsset = (await storeAssetObject(root, { bytes: Buffer.from(`${canonicalJson(descriptor)}\n`), kind: MASONRY_DESCRIPTOR_ATTACHMENT, mediaType: "application/json" })).asset;

  log("encode the atlas as KTX2 (ktx create)");
  const delivered = await ktx2Assets(root, MASONRY_RELEASE, finished);
  const selections = built.map((part, index) => ({ key: masonryKey(part.piece), variant: part.variant, ...(index === 0 ? { attachments: [{ name: MASONRY_DESCRIPTOR_ATTACHMENT }] } : {}) }));
  const packed = await exportKitBundle(root, {
    tarName: MASONRY_TAR_NAME, log,
    invocation: { parameters: { profile: GLTF_RESOURCES_BUNDLE_PROFILE, assets: selections }, inputs: { assets: delivered, attachments: [descriptorAsset] } },
  });
  return {
    ...packed, descriptor,
    documents: Object.fromEntries(built.filter((part) => part.variant === "default").map((part) => [part.piece, part.document])) as Record<MasonryPiece, Document>,
    lineage: {
      recipe: { script: "kits/recipes/greyhaven_masonry.py", sha256: source.sha256, common: { script: "asset-tooling/adapters/blender/kit_common.py", sha256: common.sha256 }, blenderVersion: source.blenderVersion },
      release: MASONRY_RELEASE, descriptor: descriptorAsset,
    },
  };
}

if (import.meta.main) await runGameKit({ repository: path.join(import.meta.dirname, ".."), name: "greyhaven-masonry.kit", budget: BUDGET, build: buildGreyhavenMasonry });
