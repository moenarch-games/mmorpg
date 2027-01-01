// Build the sunken shrine and cave kit bundle (#345, kits/shrine-kit.md) from the scripted Blender recipes:
//   ASSET_TOOLING_BLENDER=<blender> bun kits/shrine-kit.ts [--textures half]
// The cave modules and the hanging weed are one external.blender.script@1 run of kits/recipes/shrine.py each, imported through
// scene.import.gltf@2. The masonry (wall, arch, pillar, pillar-broken; #981) and the stone props (floor, altar, fallen blocks,
// silt drift, shells; #1000) are laid by kits/recipes/shrine_masonry.py
// on the monuments' baked stone and levels (scripts/baked-rock-kit.ts): two atlas pages, lod1 to lod3 and a measured
// lodChain each. The shrine-kit-descriptor-v3 attachment combines the recipes' observations (proxies, opening, relic,
// lights, tunnel, air pocket) with bounds measured on the imported GLBs. <directory> becomes the object-store root; the
// bundle is exported to <directory>/bundle and packed to <directory>/shrine.kit.tar (+ .sha256).
import path from "node:path";
import { mkdir } from "node:fs/promises";
import type { Document } from "asset-tooling/gltf.ts";
import { GLTF_RESOURCES_BUNDLE_PROFILE } from "asset-tooling/asset-bundle.ts";
import { storeAssetObject } from "asset-tooling/asset-store.ts";
import { blenderScriptSpec } from "asset-tooling/blender-script-spec.ts";
import { readKitRecipe, runGameKit } from "asset-tooling/game-kit.ts";
import { canonicalJson } from "asset-tooling/canonical.ts";
import { buildKitPart, byKey, documentBounds, exportKitBundle, ktx2Assets, kitEntry, round, triangles, type KitPart } from "asset-tooling/kit-bundle.ts";
import { NodeIO } from "asset-tooling/gltf.ts";
import { bakeRockKitAssets, type BakedRockKit } from "asset-tooling/scripts/baked-rock-kit.ts";
import { MONUMENT_KIT, MONUMENT_LOD_CHAIN, MONUMENT_LOD_DISTANCES } from "./monuments.ts";
import { GREYHAVEN_MOSS, RUIN_MOSS_MASK, kitSurfaceDetail, writeVertexMasks, type KitSurfaceDetailSpec } from "asset-tooling/surface-detail.ts";

/** What the kit may cost: materials, megabytes of textures on the graphics card and of download, and what one entry may. */
export const BUDGET = { materials: 9, textureMemoryMB: 21, downloadMB: 8 };
const RECIPES = path.join(import.meta.dirname, "recipes");

export const SHRINE_PARTS = [
  "wall", "arch", "pillar", "pillar-broken", "floor", "altar", "cave-mouth", "cave-tunnel", "cave-end", "air-pocket",
  "fallen-blocks", "hanging-weed", "silt-drift", "shells",
] as const;
export type ShrinePart = (typeof SHRINE_PARTS)[number];
/** The masonry (#981) and the stone props (#1000) laid on the monuments' stone, in the order of shrine_masonry.py's PARTS. */
export const SHRINE_MASONRY = ["arch", "wall", "pillar", "pillar-broken", "floor", "altar", "fallen-blocks", "silt-drift", "shells"] as const satisfies readonly ShrinePart[];
export type ShrineMasonryPart = (typeof SHRINE_MASONRY)[number];
export const SHRINE_KEY_PREFIX = "shrine.kit";
export const SHRINE_VARIANT = "default";
export const SHRINE_DESCRIPTOR_SCHEMA = "shrine-kit-descriptor-v3";
export const SHRINE_DESCRIPTOR_ATTACHMENT = "shrine-descriptor";
/** One rolling release (Atlas Decision 7.1.5), never numbered. */
export const SHRINE_RELEASE = "shrine-kit";
export const SHRINE_TAR_NAME = "shrine.kit.tar";
/** The masonry's atlas page and material, the props' page and material, and the altar's unbaked emissive inlay. */
export const SHRINE_MASONRY_MATERIAL = "shrine-stone";
export const SHRINE_PROPS_MATERIAL = "shrine-stone-props";
export const SHRINE_INLAY_MATERIAL = "shrine-inlay-glow";
export const SHRINE_GRID = { module: 4, wallHeight: 3, wallThickness: 0.6, floorTop: 0, caveWidth: 4, caveHeight: 3 } as const;
const CATEGORY: Record<ShrinePart, "structure" | "cave" | "prop"> = {
  wall: "structure", arch: "structure", pillar: "structure", "pillar-broken": "structure", floor: "structure", altar: "prop",
  "cave-mouth": "cave", "cave-tunnel": "cave", "cave-end": "cave", "air-pocket": "cave",
  "fallen-blocks": "prop", "hanging-weed": "prop", "silt-drift": "prop", shells: "prop",
};
/** Recipe observations copied into the descriptor when a module declares them. */
const EXTRAS = ["module", "opening", "relic", "lights", "tunnel", "airPocket", "anchor"] as const;
const isMasonry = (part: ShrinePart): part is ShrineMasonryPart => (SHRINE_MASONRY as readonly string[]).includes(part);
export const SHRINE_SCRIPTED = SHRINE_PARTS.filter((part) => !isMasonry(part));

export const shrineKey = (part: ShrinePart) => `${SHRINE_KEY_PREFIX}.${part}`;

/** The `lods` of a module with one level: its bounding sphere (box centre, half diagonal) and the default variant. */
function singleLevel(document: Document) {
  const bounds = documentBounds(document);
  return {
    boundingSphere: { center: [0, 1, 2].map((k) => round((bounds.min[k]! + bounds.max[k]!) / 2)), radius: round(Math.hypot(...[0, 1, 2].map((k) => bounds.max[k]! - bounds.min[k]!)) / 2) },
    levels: [{ variant: SHRINE_VARIANT, triangles: triangles(document), minScreenSize: 0, referenceMaxDistance: null }],
  };
}

/**
 * Shader surface detail (#1007, docs/surface-detail.md): dressed-stone detail and moss by COLOR_0's alpha on the masonry,
 * the stone props' page (#1000), rough-stone detail without moss on the cave rock. The inlay, weed and light shaft
 * take none.
 */
export const SHRINE_SURFACE_DETAIL: KitSurfaceDetailSpec = {
  seed: "shrine",
  materials: {
    "shrine-stone": { map: "stone-coursed", strength: 0.85, moss: { fields: GREYHAVEN_MOSS, mask: RUIN_MOSS_MASK } },
    "shrine-stone-props": { map: "stone-coursed", moss: { fields: GREYHAVEN_MOSS, mask: RUIN_MOSS_MASK } },
    "shrine-rock": { map: "stone-rough" },
  },
};

/**
 * The stone props' levels (#1000): the policy's top shares, since a small prop is measured at the 24 px floor, where a
 * few loose stones lose their outline sooner than a wall does.
 */
const PROP_RATIOS = [0.5, 0.24, 0.115] as const;
/** Every masonry piece and prop but the shells, a 0.9 m prop of at most 300 triangles, which the art direction draws without levels. */
export const SHRINE_CHAINED = SHRINE_MASONRY.filter((part) => part !== "shells");
export const SHRINE_PROP_LOD_RATIOS = Object.fromEntries(SHRINE_MASONRY.slice(4).map((part) => [part, PROP_RATIOS])) as Partial<Record<ShrineMasonryPart, readonly [number, number, number]>>;

/** The masonry as a baked kit: the monuments' recipes and scans, with shrine_masonry.py's own table on top. */
export const SHRINE_MASONRY_KIT: BakedRockKit<ShrineMasonryPart> = {
  release: SHRINE_RELEASE, tarName: SHRINE_TAR_NAME, keyPrefix: SHRINE_KEY_PREFIX, material: SHRINE_MASONRY_MATERIAL,
  descriptorSchema: SHRINE_DESCRIPTOR_SCHEMA, descriptorAttachment: SHRINE_DESCRIPTOR_ATTACHMENT, parts: SHRINE_MASONRY,
  readRecipe: (name) => readKitRecipe(RECIPES, name),
  recipe: "kits/recipes/shrine_masonry.py",
  recipeInputs: { monuments: MONUMENT_KIT.recipe, shrine: "kits/recipes/shrine.py", common: "asset-tooling/adapters/blender/kit_common.py", ...MONUMENT_KIT.recipeInputs },
  sources: MONUMENT_KIT.sources,
  lodDistances: MONUMENT_LOD_DISTANCES, scaleLodDistances: true, lodChain: { ...MONUMENT_LOD_CHAIN, parts: SHRINE_CHAINED, partRatios: SHRINE_PROP_LOD_RATIOS }, ownLevels: true,
  surfaceDetail: SHRINE_SURFACE_DETAIL,
  placement: "",
};

/** `gradeSha256`: Greyhaven's stone grade (asset-tooling/adapters/blender/stone_grade.py, #1000). */
export function createShrineAssetSpec({ part, scriptSha256, commonSha256, gradeSha256, blenderVersion }: { part: ShrinePart; scriptSha256: string; commonSha256: string; gradeSha256: string; blenderVersion: string }) {
  return blenderScriptSpec({
    assetId: shrineKey(part),
    inputs: { script: { path: "shrine.py", sha256: scriptSha256 }, common: { path: "kit_common.py", sha256: commonSha256 }, grade: { path: "stone_grade.py", sha256: gradeSha256 } },
    blenderVersion, arguments: { schemaVersion: 1, part }, output: "shrine.glb",
  });
}

export async function buildShrineKit({ outDir, log = () => {} }: { outDir: string; log?: (line: string) => void }) {
  const root = path.resolve(outDir);
  await mkdir(root, { recursive: true });
  const source = await readKitRecipe(RECIPES, "shrine.py");
  const common = await readKitRecipe(RECIPES, "kit_common.py");
  const grade = await readKitRecipe(RECIPES, "stone_grade.py");
  const parts = {} as Record<ShrinePart, KitPart>;
  for (const part of SHRINE_SCRIPTED) {
    log(`generate ${part} (external.blender.script@1 shrine recipe, scene.import.gltf@2)`);
    parts[part] = await buildKitPart(root, {
      workspace: path.join(root, "shrine", part), files: { "shrine.py": source.bytes, "kit_common.py": common.bytes, "stone_grade.py": grade.bytes },
      spec: createShrineAssetSpec({ part, scriptSha256: source.sha256, commonSha256: common.sha256, gradeSha256: grade.sha256, blenderVersion: source.blenderVersion }),
    });
    // Moss masks into COLOR_0's alpha (#1007); a part without a masked material stays as imported.
    if (writeVertexMasks(parts[part].document, SHRINE_SURFACE_DETAIL) > 0) {
      parts[part].asset = (await storeAssetObject(root, { bytes: await new NodeIO().writeBinary(parts[part].document), kind: "scene", mediaType: "model/gltf-binary" })).asset;
    }
  }
  log("lay the masonry on the monuments' stone (shrine_masonry.py)");
  const masonry = await bakeRockKitAssets(SHRINE_MASONRY_KIT, { outDir: root, log });
  const levels = SHRINE_MASONRY.map((part) => masonry.pieces.filter((piece) => piece.part === part));
  for (const [index, part] of SHRINE_MASONRY.entries()) parts[part] = levels[index]![0]!;
  const masonryEntries = Object.fromEntries(masonry.descriptor.assets.map((entry) => [entry.role, entry]));

  log("measure the shrine-kit descriptor");
  const detail = kitSurfaceDetail(SHRINE_SURFACE_DETAIL, Object.fromEntries(SHRINE_PARTS.map((part) => [shrineKey(part), parts[part].document])));
  const assets = SHRINE_PARTS.map((part) => ({
    ...kitEntry({ key: shrineKey(part), role: part, fields: { category: CATEGORY[part], parentName: `shrine.${part}` }, extras: EXTRAS, ...parts[part] }),
    // With lodSelection in the descriptor a reader expects `lods` on every asset (mmorpg's lod.rs): a scripted module has
    // one level, its default, drawn at every distance.
    ...(isMasonry(part) ? { lods: masonryEntries[part]!.lods, ...(masonryEntries[part]!.lodChain ? { lodChain: masonryEntries[part]!.lodChain } : {}) } : { lods: singleLevel(parts[part].document) }),
    ...(detail.entries[shrineKey(part)] ? { surfaceDetail: detail.entries[shrineKey(part)] } : {}),
  })).sort(byKey);
  const descriptor = {
    schema: SHRINE_DESCRIPTOR_SCHEMA, units: "metre", up: "+Y", facing: "+Z", handedness: "right", origin: "module-base-center",
    grid: SHRINE_GRID, lodSelection: masonry.descriptor.lodSelection, lodPolicy: masonry.descriptor.lodPolicy, assets,
    surfaceDetail: detail.fields,
  };
  const descriptorAsset = (await storeAssetObject(root, { bytes: Buffer.from(`${canonicalJson(descriptor)}\n`), kind: "shrine-descriptor", mediaType: "application/json" })).asset;

  // The scripted parts first, then every level of the masonry, each selection beside its asset.
  const selections = [
    ...SHRINE_SCRIPTED.map((part) => ({ key: shrineKey(part), variant: SHRINE_VARIANT })),
    ...masonry.pieces.map((piece) => ({ key: shrineKey(piece.part), variant: piece.variant, ...(piece.part === "wall" && piece.variant === "default" ? { attachments: [{ name: SHRINE_DESCRIPTOR_ATTACHMENT }] } : {}) })),
  ];
  const delivered = [...await ktx2Assets(root, SHRINE_RELEASE, SHRINE_SCRIPTED.map((part) => parts[part].asset)), ...masonry.delivered];
  const packed = await exportKitBundle(root, {
    tarName: SHRINE_TAR_NAME, log,
    invocation: { parameters: { profile: GLTF_RESOURCES_BUNDLE_PROFILE, assets: selections }, inputs: { assets: delivered, attachments: [descriptorAsset] } },
  });
  return {
    ...packed, descriptor,
    documents: Object.fromEntries(SHRINE_PARTS.map((part) => [part, parts[part].document])) as Record<ShrinePart, Document>,
    levels: Object.fromEntries(SHRINE_MASONRY.map((part, index) => [part, Object.fromEntries(levels[index]!.map((level) => [level.variant, level.document]))])) as Record<ShrineMasonryPart, Record<string, Document>>,
    lineage: {
      recipe: { script: "kits/recipes/shrine.py", sha256: source.sha256, common: { script: "asset-tooling/adapters/blender/kit_common.py", sha256: common.sha256 }, grade: { script: "asset-tooling/adapters/blender/stone_grade.py", sha256: grade.sha256 }, blenderVersion: source.blenderVersion },
      masonry: masonry.lineage, release: SHRINE_RELEASE, descriptor: descriptorAsset,
      parts: Object.fromEntries(SHRINE_SCRIPTED.map((part) => [part, parts[part].asset])),
    },
  };
}

if (import.meta.main) await runGameKit({ repository: path.join(import.meta.dirname, ".."), name: "shrine.kit", budget: BUDGET, build: buildShrineKit });
