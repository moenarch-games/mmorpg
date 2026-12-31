// Build the monuments kit (kits/monuments.md, #550):
//   ASSET_TOOLING_BLENDER=<blender> bun kits/monuments.ts [--textures half]
// <directory> becomes the object-store root; the bundle is exported to <directory>/bundle and packed to
// <directory>/monuments.kit.tar. The steps are in scripts/baked-rock-kit.ts.
import { bakedRockKey, buildBakedRockKit, createBakedRockSpec, type BakedRockKit } from "asset-tooling/scripts/baked-rock-kit.ts";
import { GREYHAVEN_MOSS, RUIN_MOSS_MASK, type KitSurfaceDetailSpec } from "asset-tooling/surface-detail.ts";
import path from "node:path";
import { readKitRecipe, runGameKit } from "asset-tooling/game-kit.ts";

/** What the kit may cost: materials, megabytes of textures on the graphics card and of download, and what one entry may. */
export const BUDGET = { materials: 4, textureMemoryMB: 26, downloadMB: 9 };

/**
 * Shader surface detail (#1007, docs/surface-detail.md): dressed-stone detail on every page, and moss by COLOR_0's alpha
 * (ground and patches), since the Wolfrun ruins (mmorpg #1693) are overgrown. The ruins' broken pieces read rougher.
 */
export const MONUMENT_SURFACE_DETAIL: KitSurfaceDetailSpec = {
  seed: "monuments",
  materials: {
    monument: { map: "stone-coursed", moss: { fields: GREYHAVEN_MOSS, mask: RUIN_MOSS_MASK } },
    "monument-ruin": { map: "stone-coursed", strength: 0.85, moss: { fields: GREYHAVEN_MOSS, mask: RUIN_MOSS_MASK } },
    "monument-hall": { map: "stone-coursed", moss: { fields: GREYHAVEN_MOSS, mask: RUIN_MOSS_MASK } },
  },
};

/** In the order of the recipe's table, which the atlas's numbered inputs follow. */
export const MONUMENT_PARTS = ["obelisk", "broken-column", "column-drum", "urn", "statue", "memorial-wall", "mausoleum-sealed", "mausoleum-walk-in", "mausoleum-walk-in-roof"] as const;
export type MonumentPart = (typeof MONUMENT_PARTS)[number];
export const MONUMENT_LOD_DISTANCES = [60, 180] as const;
/** The kit LOD policy (#960): lod1, lod2 and lod3 at 40, 18 and 8 % of LOD0, and where LOD0, lod1 and lod2 end in each piece's `lodChain`. */
export const MONUMENT_LOD_CHAIN = { ratios: [0.4, 0.18, 0.08], distances: [60, 180, 400] } as const;
/**
 * Full detail baked onto the far hulls (#1024, docs/levels-of-detail.md#baked-levels): each piece's lod2 and lod3 also
 * ship as `lod2.baked` and `lod3.baked`, baked from the piece's sculpt as LOD0 is, every one on the `monument-baked` page.
 */
export const MONUMENT_LOD_BAKE = { material: "monument-baked", levels: { lod2: 128, lod3: 64 }, source: "sculpt" } as const;
/** The gravestones' stone: the same scans, and its helpers through the recipe's `gravestones` input. */
export const MONUMENT_KIT: BakedRockKit<MonumentPart> = {
  release: "monuments", tarName: "monuments.kit.tar", keyPrefix: "monuments.kit", material: "monument",
  descriptorSchema: "monuments-descriptor-v1", descriptorAttachment: "monuments-descriptor", parts: MONUMENT_PARTS,
  readRecipe: (name) => readKitRecipe(path.join(import.meta.dirname, "recipes"), name),
  recipe: "kits/recipes/monuments.py",
  recipeInputs: { outcrop: "asset-tooling/adapters/blender/cliff_outcrop.py", limestone: "asset-tooling/adapters/blender/limestone_rocks.py", gravestones: "asset-tooling/adapters/blender/gravestones.py" },
  sources: {
    rockColour: "poly-haven.rock-face-03-diff-2k-jpg",
    rockHeight: "poly-haven.rock-face-03-disp-2k-jpg",
    mossColour: "poly-haven.mossy-rock-diff-2k-jpg",
  },
  lodDistances: MONUMENT_LOD_DISTANCES, scaleLodDistances: true, lodChain: MONUMENT_LOD_CHAIN, ownLevels: true,
  lodBake: MONUMENT_LOD_BAKE,
  surfaceDetail: MONUMENT_SURFACE_DETAIL,
  placement: "Fronts face +Z. Solid pieces carry `collisionProxies` boxes; `floor` boxes are walkable steps. mausoleum-walk-in and mausoleum-walk-in-roof share one frame, so place them with the same transform; `interior` on the walk-in names the roof piece and gives the room's volume, for a game that hides the roof while a character is inside.",
};
/** The atlas pages' materials (the recipe's `PAGES`): the sealed tomb, the ruins' column, statue, wall and obelisk, the rest. */
export const MONUMENT_MATERIALS = ["monument", "monument-ruin", "monument-hall"] as const;
/**
 * Width (x) and depth (z) in metres as #550 shipped each piece. A game places the pieces by them (mmorpg's Wolfrun ruins,
 * #1693), so the #975 rework keeps them to within a few centimetres.
 */
export const MONUMENT_FOOTPRINTS: Record<MonumentPart, readonly [number, number]> = {
  obelisk: [1.92, 1.91], "broken-column": [1.52, 1.52], "column-drum": [0.86, 0.9], urn: [0.76, 0.75], statue: [1.05, 1.05],
  "memorial-wall": [4.33, 0.75], "mausoleum-sealed": [5.0, 6.3], "mausoleum-walk-in": [6.6, 8.31], "mausoleum-walk-in-roof": [6.0, 7.16],
};
export const MONUMENT_RELEASE = MONUMENT_KIT.release;
export const MONUMENT_MATERIAL = MONUMENT_KIT.material;
export const MONUMENT_DESCRIPTOR_ATTACHMENT = MONUMENT_KIT.descriptorAttachment;
export const monumentKey = (part: MonumentPart) => bakedRockKey(MONUMENT_KIT, part);

export const createMonumentSpec = (options: Parameters<typeof createBakedRockSpec<MonumentPart>>[1]) => createBakedRockSpec(MONUMENT_KIT, options);
export const buildMonuments = (options: { outDir: string; log?: (line: string) => void }) => buildBakedRockKit(MONUMENT_KIT, options);

if (import.meta.main) await runGameKit({ repository: path.join(import.meta.dirname, ".."), name: "monuments.kit", budget: BUDGET, build: buildMonuments });
