// Build the Greyhaven Outpost inn bundle (#272, #970, kits/greyhaven-inn.md) from the scripted Blender recipe
// kits/recipes/inn.py:
//   ASSET_TOOLING_BLENDER=<blender> bun kits/greyhaven-inn.ts [--textures half]
// Each part (shell, ceiling, roof, door, furniture, collision) is one external.blender.script@1 run,
// imported through scene.import.gltf@2. Every run but the collision's also declares inn_rooms.py, which models the
// part and bakes its maps, and the catalogued CC0 planks photograph its oak is cut from (Git LFS). The inn-descriptor
// attachment is measured on the imported GLBs. <directory> becomes the object-store root; the bundle is exported to
// <directory>/bundle and packed to <directory>/greyhaven.inn.tar (+ .sha256) with scripts/pack-asset-bundle.ts.
import path from "node:path";
import { mkdir } from "node:fs/promises";
import type { Document } from "asset-tooling/gltf.ts";
import { GLTF_RESOURCES_BUNDLE_PROFILE } from "asset-tooling/asset-bundle.ts";
import { storeAssetObject } from "asset-tooling/asset-store.ts";
import { blenderScriptSpec, type BlenderSpecInput } from "asset-tooling/blender-script-spec.ts";
import { readKitRecipe, runGameKit } from "asset-tooling/game-kit.ts";
import { canonicalJson } from "asset-tooling/canonical.ts";
import { sha256Bytes } from "asset-tooling/hash.ts";
import { buildKitPart, documentBounds as bounds, emptyTranslation, exportKitBundle, ktx2Assets, round, round3, type KitPart, type Vec3 } from "asset-tooling/kit-bundle.ts";
import { FITTED_VALIDATOR_WARNINGS, importCatalogSources } from "asset-tooling/scripts/fitted-kit.ts";

/** What the kit may cost: materials, megabytes of textures on the graphics card and of download, and what one entry may. */
export const BUDGET = { materials: 8, textureMemoryMB: 21, downloadMB: 5 };
const RECIPES = path.join(import.meta.dirname, "recipes");

export const INN_PARTS = ["shell", "ceiling", "roof", "door", "furniture", "collision"] as const;
export type InnPart = (typeof INN_PARTS)[number];
export const INN_KEY_PREFIX = "greyhaven.inn";
export const INN_VARIANT = "default";
export const INN_DESCRIPTOR_SCHEMA = "greyhaven-inn-descriptor-v1";
export const INN_DESCRIPTOR_ATTACHMENT = "inn-descriptor";
export const INN_TAR_NAME = "greyhaven.inn.tar";
/** One rolling release (Atlas Decision 7.1.5), never numbered; it replaces the immutable `greyhaven-inn-v1`. */
export const INN_RELEASE = "greyhaven-inn";
/** The parts a client draws, which inn_rooms.py models and bakes; `collision` is boxes. */
export const INN_DRAWN_PARTS = ["shell", "ceiling", "roof", "door", "furniture"] as const satisfies readonly InnPart[];
/** The catalogued CC0 photograph the oak is cut from. */
export const INN_WOOD = "poly-haven.old-planks-02-diff-2k-jpg";
/** The Python inputs of a drawn part's run, by the names inn.py declares (`ROOM_INPUTS`). */
export const INN_ROOM_RECIPES = { rooms: "inn_rooms.py", garden: "village_garden.py", common: "kit_common.py", lodBake: "lod_bake.py" } as const;
const WOOD_FILE = "wood.jpg";
/** mmorpg's Outpost inn collider 101: x 8..22 m, z -5..5 m, 6 m high (crates/mmorpg-core greyhaven_vale.rs). */
export const INN_PLACEMENT_FOOTPRINT = { width: 14, depth: 10, height: 6 } as const;
/** The door swings inward: +90 degrees about +Y turns the closed leaf (+X) to -Z, into the room. */
export const INN_DOOR_OPEN_ANGLE = Math.PI / 2;

export function createInnAssetSpec({ part, scriptSha256, blenderVersion, inputs = {} }: {
  part: InnPart; scriptSha256: string; blenderVersion: string;
  /** What a drawn part declares besides the script (`roomSources`). */
  inputs?: Record<string, BlenderSpecInput>;
}) {
  return blenderScriptSpec({
    assetId: `${INN_KEY_PREFIX}.${part}`, inputs: { script: { path: "inn.py", sha256: scriptSha256 }, ...inputs },
    blenderVersion, arguments: { schemaVersion: 1, part }, output: "inn.glb",
  });
}

/** The drawn parts' declared inputs with the bytes their files hold, and the lineage a recipe records of them. */
async function roomSources(root: string) {
  const { wood } = await importCatalogSources(root, { wood: INN_WOOD });
  const files: Record<string, Uint8Array> = { [WOOD_FILE]: wood.bytes };
  const inputs: Record<string, BlenderSpecInput> = { wood: { path: WOOD_FILE, sha256: sha256Bytes(wood.bytes) } };
  const recipe: Record<string, unknown> = { wood: { id: wood.id, license: wood.license, url: wood.url, sha256: inputs.wood!.sha256 } };
  for (const [name, file] of Object.entries(INN_ROOM_RECIPES)) {
    const source = await readKitRecipe(RECIPES, file);
    files[file] = source.bytes;
    inputs[name] = { path: file, sha256: source.sha256 };
    recipe[name] = { script: `kits/recipes/${file}`, sha256: source.sha256 };
  }
  return { files, inputs, recipe };
}

/** The closed and open AABBs of the door leaf in the shell frame, turned about its hinge. */
function doorExtents(leaf: { min: Vec3; max: Vec3 }, hinge: Vec3) {
  const extent = (angle: number) => {
    const c = Math.cos(angle), s = Math.sin(angle);
    const min = [Infinity, Infinity, Infinity], max = [-Infinity, -Infinity, -Infinity];
    for (const x of [leaf.min[0], leaf.max[0]]) for (const y of [leaf.min[1], leaf.max[1]]) for (const z of [leaf.min[2], leaf.max[2]]) {
      const p = [hinge[0] + x * c + z * s, hinge[1] + y, hinge[2] - x * s + z * c];
      for (let k = 0; k < 3; k += 1) { min[k] = Math.min(min[k]!, p[k]!); max[k] = Math.max(max[k]!, p[k]!); }
    }
    return { min: round3(min), max: round3(max) };
  };
  return { closed: extent(0), open: extent(INN_DOOR_OPEN_ANGLE) };
}

export async function buildGreyhavenInn({ outDir, log = () => {} }: { outDir: string; log?: (line: string) => void }) {
  const root = path.resolve(outDir);
  await mkdir(root, { recursive: true });
  const source = await readKitRecipe(RECIPES, "inn.py");
  const rooms = await roomSources(root);
  const parts = {} as Record<InnPart, KitPart>;
  for (const part of INN_PARTS) {
    log(`generate ${part} (external.blender.script@1 inn recipe, scene.import.gltf@2)`);
    const own = part === "collision" ? undefined : rooms;
    parts[part] = await buildKitPart(root, {
      workspace: path.join(root, "inn", part), files: { "inn.py": source.bytes, ...own?.files },
      spec: createInnAssetSpec({ part, scriptSha256: source.sha256, blenderVersion: source.blenderVersion, inputs: own?.inputs }),
      allowedValidatorWarnings: own ? FITTED_VALIDATOR_WARNINGS : [],
    });
  }

  log("measure the inn descriptor");
  const hinge = emptyTranslation(parts.shell.document, "door.hinge");
  const leaf = bounds(parts.door.document);
  const exterior = [bounds(parts.shell.document), bounds(parts.roof.document)];
  const overall = { min: round3([0, 1, 2].map((k) => Math.min(...exterior.map((b) => b.min[k]!)))), max: round3([0, 1, 2].map((k) => Math.max(...exterior.map((b) => b.max[k]!)))) };
  const colliders = parts.collision.document.getRoot().listNodes().filter((node) => node.getMesh()).map((node) => {
    const [, tag, ...rest] = node.getName().split(".");
    const box = bounds(parts.collision.document, node.getName());
    return { node: node.getName(), tag: tag!, name: rest.join("."), frame: tag === "door" ? "door" : "inn", min: box.min, max: box.max };
  }).sort((a, b) => a.node < b.node ? -1 : a.node > b.node ? 1 : 0);
  const furnitureNodes = parts.furniture.document.getRoot().listNodes().filter((node) => node.getMesh()).map((node) => node.getName()).sort();
  const key = (part: InnPart) => `${INN_KEY_PREFIX}.${part}`;
  const descriptor = {
    schema: INN_DESCRIPTOR_SCHEMA, units: "metre", up: "+Y", facing: "+Z", handedness: "right", origin: "footprint-base-center",
    footprint: { width: round(overall.max[0] - overall.min[0]), depth: round(overall.max[2] - overall.min[2]), height: round(overall.max[1]) },
    placementFootprint: INN_PLACEMENT_FOOTPRINT,
    bounds: overall,
    entries: Object.fromEntries(INN_PARTS.map((part) => [part, key(part)])),
    hideForInterior: [key("roof"), key("ceiling")],
    door: {
      key: key("door"), mount: { parent: key("shell"), translation: hinge }, hingeAxis: [0, 1, 0],
      closedAngle: 0, openAngle: round(INN_DOOR_OPEN_ANGLE), swing: "inward", leafBounds: leaf, ...doorExtents(leaf, hinge),
    },
    furniture: furnitureNodes,
    colliders,
  };
  const descriptorAsset = (await storeAssetObject(root, { bytes: Buffer.from(`${canonicalJson(descriptor)}\n`), kind: "inn-descriptor", mediaType: "application/json" })).asset;
  const selections = INN_PARTS.map((part) => ({ key: key(part), variant: INN_VARIANT, ...(part === "shell" ? { attachments: [{ name: INN_DESCRIPTOR_ATTACHMENT }] } : {}) }));
  const packed = await exportKitBundle(root, {
    tarName: INN_TAR_NAME, log,
    invocation: {
      parameters: { profile: GLTF_RESOURCES_BUNDLE_PROFILE, assets: selections },
      inputs: { assets: await ktx2Assets(root, "greyhaven-inn", INN_PARTS.map((part) => parts[part].asset)), attachments: [descriptorAsset] },
    },
  });
  return {
    ...packed, descriptor,
    documents: Object.fromEntries(INN_PARTS.map((part) => [part, parts[part].document])) as Record<InnPart, Document>,
    observations: Object.fromEntries(INN_PARTS.map((part) => [part, parts[part].observations])) as Record<InnPart, KitPart["observations"]>,
    lineage: {
      recipe: { script: "kits/recipes/inn.py", sha256: source.sha256, blenderVersion: source.blenderVersion, ...rooms.recipe },
      release: INN_RELEASE, parts: Object.fromEntries(INN_PARTS.map((part) => [part, parts[part].asset])), descriptor: descriptorAsset,
    },
  };
}

if (import.meta.main) await runGameKit({ repository: path.join(import.meta.dirname, ".."), name: "greyhaven.inn", budget: BUDGET, build: buildGreyhavenInn });
