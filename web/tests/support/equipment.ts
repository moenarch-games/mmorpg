import { existsSync, readFileSync } from "node:fs";
import { MeshoptDecoder } from "three/examples/jsm/libs/meshopt_decoder.module.js";
import { GLTFLoader } from "three/examples/jsm/loaders/GLTFLoader.js";
import {
  bundleEntry, descriptorFrame, entryFile, EQUIPMENT, equipmentModel, gripped, type EquipmentModel,
} from "../../src/world/units/equipment-models";

// The fetched `humanoid-equipment` release (`scripts/fetch-bundles.sh`) read from `web/public/` for a bun test, through
// the page's own reading of its index, descriptors, grips and bounds (equipment-models.ts): only the fetching differs.
// A model's textures are left out (bun has no KTX2 transcoder); its geometry, frames and materials' colours are whole.

const RELEASE = new URL(`../../public/characters/${EQUIPMENT}/`, import.meta.url);
// three's file loader reports progress with an event bun does not have.
(globalThis as { ProgressEvent?: unknown }).ProgressEvent ??= class { constructor(readonly type: string) {} };

/**
 * The fetched release's download index. A missing release fails with the fetch hint, as the Rust tests do (#1158);
 * `MMORPG_ALLOW_MISSING_BUNDLES=1` turns that into a printed skip (null).
 */
export function fetchedEquipmentIndex(): unknown | null {
  const index = new URL(`${EQUIPMENT.replaceAll(".", "-")}.index.json`, RELEASE);
  if (!existsSync(index)) {
    if (process.env.MMORPG_ALLOW_MISSING_BUNDLES === "1") {
      console.info(`SKIPPED: web/public/characters/${EQUIPMENT} is not fetched (MMORPG_ALLOW_MISSING_BUNDLES=1)`);
      return null;
    }
    throw new Error(`web/public/characters/${EQUIPMENT} is missing: run scripts/fetch-bundles.sh, or set MMORPG_ALLOW_MISSING_BUNDLES=1 to skip`);
  }
  return JSON.parse(readFileSync(index, "utf8"));
}

/** Equipment item `key` of the fetched release as the fresh fighters' drawer places it. */
export async function fetchedEquipment(index: unknown, key: string): Promise<EquipmentModel> {
  const entry = bundleEntry(index, key);
  const gltf = JSON.parse(readFileSync(new URL(entryFile(entry, ".gltf"), RELEASE), "utf8")) as {
    buffers?: { uri?: string }[]; materials?: Record<string, unknown>[]; textures?: unknown; images?: unknown; samplers?: unknown;
    extensionsRequired?: string[]; extensionsUsed?: string[];
  };
  for (const buffer of gltf.buffers ?? []) {
    if (buffer.uri) { buffer.uri = `data:application/octet-stream;base64,${readFileSync(new URL(buffer.uri, RELEASE)).toString("base64")}`; }
  }
  delete gltf.textures;
  delete gltf.images;
  delete gltf.samplers;
  const textured = (name: string) => name !== "KHR_texture_basisu";
  gltf.extensionsRequired = gltf.extensionsRequired?.filter(textured);
  gltf.extensionsUsed = gltf.extensionsUsed?.filter(textured);
  for (const material of gltf.materials ?? []) {
    for (const slot of ["normalTexture", "occlusionTexture", "emissiveTexture"]) { delete material[slot]; }
    const pbr = material.pbrMetallicRoughness as Record<string, unknown> | undefined;
    if (pbr) { delete pbr.baseColorTexture; delete pbr.metallicRoughnessTexture; }
  }
  await MeshoptDecoder.ready;
  const { scene } = await new GLTFLoader().setMeshoptDecoder(MeshoptDecoder).parseAsync(JSON.stringify(gltf), "");
  const { gripInverse } = gripped(scene);
  if (!gripInverse) { throw new Error(`The equipment item ${key} has no grip frame.`); }
  const descriptor = JSON.parse(readFileSync(new URL(entryFile(entry, ".humanoid-item.json"), RELEASE), "utf8")) as unknown;
  return equipmentModel(key, scene, gripInverse, descriptorFrame(descriptor, "strike.tip")?.[1] ?? null);
}
