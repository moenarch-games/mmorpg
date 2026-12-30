// Builds the workings of Greyhaven (greyhaven-workings.md): traps, things that break and their pieces, practice targets, a
// quarry's line and cranes, what mages raise, camps, a stockade, watchtowers, wheat.
//   ASSET_TOOLING_BLENDER=<blender> bun kits/greyhaven-workings.ts [--textures half]
// One Blender run writes every piece as a node of one GLB on shared atlases; each piece becomes an entry of its own here, what
// stands still in the world with coarser levels. It builds in target/kits and writes the finished models to assets/kits.
import path from "node:path";
import { mkdir, readFile } from "node:fs/promises";
import { Logger, NodeIO, cloneDocument, compactPrimitive, prune, type Document } from "asset-tooling/gltf.ts";
import { MeshoptSimplifier } from "meshoptimizer";
import { GLTF_RESOURCES_BUNDLE_PROFILE } from "asset-tooling/asset-bundle.ts";
import { storeAssetObject } from "asset-tooling/asset-store.ts";
import { blenderScriptSpec } from "asset-tooling/blender-script-spec.ts";
import { canonicalJson } from "asset-tooling/canonical.ts";
import { readKitRecipe, runGameKit } from "asset-tooling/game-kit.ts";
import { sha256Bytes } from "asset-tooling/hash.ts";
import { buildKitPart, documentBounds, exportKitBundle, ktx2Assets, round, round3, scaledLodDistances, triangles } from "asset-tooling/kit-bundle.ts";
import type { AssetRef } from "asset-tooling/operations.ts";
import { withLightingAttributes } from "asset-tooling/scripts/baked-rock-kit.ts";

const NAME = "greyhaven-workings";
const WORKINGS_TAR_NAME = "greyhaven-workings.kit.tar";
const WORKINGS_DESCRIPTOR = "greyhaven-workings-descriptor";
const workingsKey = (piece: string) => `greyhaven-workings.kit.${piece}`;
const RECIPES = { script: "greyhaven_workings.py", parts: "greyhaven_workings_pieces.py", shapes: "greyhaven_workings_shapes.py", halls: "crypt_halls.py", nodes: "crypt_undead.py" } as const;
/** What the finished kit may cost. */
const BUDGET = { materials: 5, textureMemoryMB: 30, downloadMB: 10 };

/** The CC0 Poly Haven scans the pieces are painted from, out of asset-tooling's catalogue. */
const WORKINGS_TEXTURES = {
  planks: "poly-haven.old-planks-02-diff-2k-jpg/old_planks_02_diff_2k.jpg", bark: "poly-haven.bark-brown-02-diff-2k-jpg/bark_brown_02_diff_2k.jpg",
  rock: "poly-haven.rock-boulder-dry-diff-2k-jpg/rock_boulder_dry_diff_2k.jpg", rockHeight: "poly-haven.rock-boulder-dry-disp-2k-jpg/rock_boulder_dry_disp_2k.jpg",
  mud: "poly-haven.brown-mud-02-diff-2k-jpg/brown_mud_02_diff_2k.jpg",
} as const;

/** What a game sets down in its world: these have coarser levels. Everything else moves, breaks or flies, and is near when it is seen. */
const WORKINGS_PLACED = [
  "rail-a", "rail-b", "rail-c", "mine-cart", "windlass", "derrick", "cut-block-a", "cut-block-b", "cut-block-c", "spoil-heap", "tent", "tent-worn", "campfire", "mine-entrance",
  "palisade-a", "palisade-b", "gate-post", "gate-beam", "crop-wheat", "dock-a", "dock-b", "loading-dock", "ramp-cart", "ramp-chute", "ramp-jetty", "headstone-a", "headstone-b", "headstone-c",
  "tower-wall", "tower-wall-slit", "tower-band", "tower-merlon", "tower-deck", "tower-door", "turret-storey", "turret-roof", "banner",
] as const;
/** A piece with fewer triangles than this has no coarser level. */
const LEVELS_FROM = 220;
/** The share of the full detail's triangles in lod1 and lod2. */
const LEVELS = [0.4, 0.14] as const;
/** Where the full detail and lod1 end for a piece up to 1 m across, metres at the reference field of view. */
const LOD_DISTANCES = [60, 180] as const;
const LOD_REFERENCE_FOV_Y = 60;
/** What a body walks through, or what a game's own simulation moves about. */
const WALKED = /^(rail|campfire|crop|gate-beam|banner|tower-band|earth-collar|earth-clod|ice-shard|fall-rock|rock-cradle|cradle|swing|blade|plate|pressure|spike|target|cart-wheel|bomb|flask|smoke|board|crate-.+|heavy-crate-.+|barrel-(stave|lid)|powder-barrel-(stave|lid)|fence-(post|rail))/;

type WorkingsPiece = { triangles: number; bounds: { min: number[]; max: number[] }; [extra: string]: unknown };

async function textures() {
  const root = path.join(import.meta.dirname, "../../asset-tooling");
  return Object.fromEntries(await Promise.all(Object.entries(WORKINGS_TEXTURES).map(async ([name, file]) => {
    const relative = `assets/canonical/${file}`;
    const bytes = new Uint8Array(await readFile(path.join(root, relative)));
    if (Buffer.from(bytes.subarray(0, 40)).toString("latin1").startsWith("version https://git-lfs")) throw new Error(`${relative} is a Git LFS pointer: run git lfs pull --include="${relative}" in asset-tooling`);
    return [name, { file: path.basename(file), bytes, sha256: sha256Bytes(bytes) }] as const;
  })));
}

/** What Blender's exporter cannot say: ice is drawn through, embers shine, wheat is cut out and seen from both sides. */
function finishMaterials(document: Document) {
  for (const material of document.getRoot().listMaterials()) {
    const name = material.getName();
    if (name.endsWith(".ice")) material.setAlphaMode("BLEND").setBaseColorFactor([1, 1, 1, 0.80]).setEmissiveFactor([0.012, 0.035, 0.05]);
    else if (name.endsWith(".ember")) material.setEmissiveFactor([0.9, 0.26, 0.045]);
    else if (name.endsWith(".wheat")) material.setAlphaMode("MASK").setAlphaCutoff(0.4).setDoubleSided(true).setMetallicFactor(0);
  }
}

/** One node of the run's scene as a document of its own. */
async function pieceDocument(whole: Document, name: string) {
  const document = cloneDocument(whole).setLogger(new Logger(Logger.Verbosity.WARN));
  for (const node of document.getRoot().listNodes()) if (node.getName() !== name) node.dispose();
  await document.transform(prune());
  return document;
}

/** The piece with `share` of its triangles, over the same maps. */
async function coarser(full: Document, share: number) {
  const document = cloneDocument(full).setLogger(new Logger(Logger.Verbosity.WARN));
  await MeshoptSimplifier.ready;
  for (const mesh of document.getRoot().listMeshes()) for (const primitive of mesh.listPrimitives()) {
    const positions = new Float32Array(primitive.getAttribute("POSITION")!.getArray()!), all = new Uint32Array(primitive.getIndices()!.getArray()!);
    const target = Math.max(8, Math.floor((all.length / 3) * share)) * 3;
    const [order] = MeshoptSimplifier.simplify(all, positions, 3, target, 1, ["Prune", "Permissive"]);
    if (order.length === 0) { if (mesh.listPrimitives().length > 1) mesh.removePrimitive(primitive); continue; }
    primitive.getIndices()!.setArray(new Uint32Array(order));
    compactPrimitive(primitive);
  }
  await document.transform(prune());
  return document;
}

async function buildGreyhavenWorkings({ outDir, log = () => {} }: { outDir: string; log?: (line: string) => void }) {
  const root = path.resolve(outDir);
  await mkdir(root, { recursive: true });
  const recipes = await Promise.all(Object.entries(RECIPES).map(async ([input, name]) => ({ input, name, ...await readKitRecipe(path.join(import.meta.dirname, "recipes"), name) })));
  const images = await textures(), { blenderVersion } = recipes[0]!;
  const sources = Object.fromEntries([...recipes.map(({ input, name, sha256 }) => [input, { path: name, sha256 }]), ...Object.entries(images).map(([name, { file, sha256 }]) => [name, { path: file, sha256 }])]);
  log("build the pieces and bake their atlases");
  const part = await buildKitPart(root, {
    workspace: path.join(root, "pieces"), use: "source",
    files: { ...Object.fromEntries(recipes.map(({ name, bytes }) => [name, bytes])), ...Object.fromEntries(Object.values(images).map(({ file, bytes }) => [file, bytes])) },
    spec: blenderScriptSpec({ assetId: workingsKey("pieces"), blenderVersion, arguments: { schemaVersion: 1 }, output: "greyhaven-workings.glb", reproducibility: "approximate", inputs: { ...sources, script: sources.script! } }),
  });
  const whole = part.document.setLogger(new Logger(Logger.Verbosity.WARN));
  await withLightingAttributes(whole);
  finishMaterials(whole);

  log("take the pieces apart");
  const pieces = (part.observations as { pieces: Record<string, WorkingsPiece> }).pieces;
  const names = Object.keys(pieces).filter((name) => !/\.lod\d$/.test(name));
  const built: { key: string; variant: string; asset: AssetRef; document: Document }[] = [];
  const io = new NodeIO(), tan = Math.tan((LOD_REFERENCE_FOV_Y / 2) * Math.PI / 180);
  const assets: Record<string, unknown>[] = [];
  for (const name of names) {
    const full = await pieceDocument(whole, name), levels = [full];
    if (pieces[`${name}.lod1`]) levels.push(...await Promise.all([1, 2].map((level) => pieceDocument(whole, `${name}.lod${level}`))));
    else if ((WORKINGS_PLACED as readonly string[]).includes(name) && triangles(full) >= LEVELS_FROM) {
      for (const share of LEVELS) {
        const level = await coarser(full, share);
        if (triangles(level) <= triangles(levels.at(-1)!) / 2) levels.push(level);
      }
    }
    for (const [index, document] of levels.entries()) {
      const { asset } = await storeAssetObject(root, { bytes: await io.writeBinary(document), kind: "scene", mediaType: "model/gltf-binary" });
      built.push({ key: workingsKey(name), variant: index === 0 ? "default" : `lod${index}`, asset, document });
    }
    const bounds = documentBounds(full), radius = round(Math.hypot(...[0, 1, 2].map((k) => bounds.max[k]! - bounds.min[k]!)) / 2);
    const distances = scaledLodDistances(LOD_DISTANCES, bounds), { triangles: _, bounds: __, ...extras } = pieces[name]!;
    const low = Math.max(0, bounds.min[1]!);
    assets.push({
      key: workingsKey(name), role: name, bounds, triangles: triangles(full), ...extras,
      ...(WALKED.test(name) ? { collision: "none" } : {
        collisionProxies: [{ name: "body", tag: "solid", center: round3([(bounds.min[0]! + bounds.max[0]!) / 2, (low + bounds.max[1]!) / 2, (bounds.min[2]! + bounds.max[2]!) / 2]), size: round3([bounds.max[0]! - bounds.min[0]!, bounds.max[1]! - low, bounds.max[2]! - bounds.min[2]!]) }],
      }),
      lods: {
        boundingSphere: { center: round3([0, 1, 2].map((k) => (bounds.min[k]! + bounds.max[k]!) / 2)), radius },
        levels: levels.map((document, index) => {
          const distance = index === levels.length - 1 ? undefined : distances[index];
          return { variant: index === 0 ? "default" : `lod${index}`, triangles: triangles(document), minScreenSize: distance ? round(Number((radius / (distance * tan)).toFixed(4))) : 0, referenceMaxDistance: distance ?? null };
        }),
      },
    });
  }

  const descriptor = {
    schema: `${WORKINGS_DESCRIPTOR}-v1`, units: "metre", up: "+Y", facing: "+Z", handedness: "right",
    origin: "The middle of the foot on the ground; for what breaks, flies or turns, its own middle, hinge or pivot (kits/greyhaven-workings.md).",
    rule: "`unit` pieces fill a cube of one either way and are scaled to half extents. `flame` and `lantern` say where a light stands, `hands`, `axle` and `wheel` where the handcart is held and rolls.",
    lodSelection: {
      metric: "projected-bounding-sphere-height-fraction", referenceFovYDegrees: LOD_REFERENCE_FOV_Y,
      rule: "Use the first level whose minScreenSize is at most the asset's projected bounding-sphere diameter divided by the viewport height (radius / (distance * tan(fovY / 2)), scaled by the instance scale). referenceMaxDistance is the distance in metres at which that level ends for an unscaled instance at referenceFovYDegrees.",
    },
    assets,
  };
  const descriptorAsset = (await storeAssetObject(root, { bytes: Buffer.from(`${canonicalJson(descriptor as never)}\n`), kind: WORKINGS_DESCRIPTOR, mediaType: "application/json" })).asset;
  log("encode the atlases as KTX2 (ktx create)");
  const delivered = await ktx2Assets(root, NAME, built.map(({ asset }) => asset));
  const packed = await exportKitBundle(root, {
    tarName: WORKINGS_TAR_NAME, log,
    invocation: {
      parameters: { profile: GLTF_RESOURCES_BUNDLE_PROFILE, assets: built.map(({ key, variant }, index) => ({ key, variant, ...(index === 0 ? { attachments: [{ name: WORKINGS_DESCRIPTOR }] } : {}) })) },
      inputs: { assets: delivered, attachments: [descriptorAsset] },
    },
  });
  log(`${names.length} pieces, ${built.length} entries`);
  return {
    ...packed,
    lineage: {
      kit: NAME, descriptor: descriptorAsset, blenderVersion, recipe: Object.fromEntries(recipes.map(({ name, sha256 }) => [name.startsWith("greyhaven") ? `kits/recipes/${name}` : `asset-tooling/adapters/blender/${name}`, sha256])),
      sources: Object.fromEntries(Object.entries(images).map(([name, { sha256 }]) => [name, sha256])),
    },
  };
}

await runGameKit({ repository: path.join(import.meta.dirname, ".."), name: `${NAME}.kit`, budget: BUDGET, build: buildGreyhavenWorkings });
