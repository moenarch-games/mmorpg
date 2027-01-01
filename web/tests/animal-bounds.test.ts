import { expect, test } from "bun:test";
import { readdirSync, readFileSync } from "node:fs";
import * as THREE from "three";
import { MeshoptDecoder } from "three/examples/jsm/libs/meshopt_decoder.module.js";
import { GLTFLoader } from "three/examples/jsm/loaders/GLTFLoader.js";
import { clone as cloneSkinned } from "three/examples/jsm/utils/SkeletonUtils.js";
import { mergedTemplate } from "../src/world/skin-materials";

// three's file loader reports progress with an event bun does not have.
(globalThis as { ProgressEvent?: unknown }).ProgressEvent ??= class { constructor(readonly type: string) {} };

/** A committed kit's animal without its textures, which bun cannot decode. */
async function animal(file: URL): Promise<{ scene: THREE.Group; animations: THREE.AnimationClip[] }> {
  const gltf = JSON.parse(readFileSync(file, "utf8"));
  for (const buffer of gltf.buffers) {
    buffer.uri = `data:application/octet-stream;base64,${readFileSync(new URL(buffer.uri, file)).toString("base64")}`;
  }
  for (const key of ["textures", "images", "samplers"]) { delete gltf[key]; }
  const textured = (name: string) => name !== "KHR_texture_basisu";
  gltf.extensionsRequired = gltf.extensionsRequired?.filter(textured);
  gltf.extensionsUsed = gltf.extensionsUsed?.filter(textured);
  gltf.materials = gltf.materials?.map(({ name, pbrMetallicRoughness: pbr }: { name: string; pbrMetallicRoughness?: Record<string, unknown> }) => ({
    name, pbrMetallicRoughness: { baseColorFactor: pbr?.baseColorFactor ?? [1, 1, 1, 1], roughnessFactor: pbr?.roughnessFactor ?? 1 },
  }));
  await MeshoptDecoder.ready;
  return new GLTFLoader().setMeshoptDecoder(MeshoptDecoder).parseAsync(JSON.stringify(gltf), "");
}

for (const kit of ["greyhaven.ambient-animals", "greyhaven.farm-animals", "greyhaven.wildlife"]) {
  test(`a clone of a ${kit} animal is bounded in every ambient pose without skinning its vertices (#1919)`, async () => {
    const scenes = new URL(`../public/kits/${kit}/scenes/`, import.meta.url);
    const beyond: string[] = [];
    let skins = 0;
    for (const key of readdirSync(scenes)) {
      const { scene, animations } = await animal(new URL(`${key}/default.gltf`, scenes));
      const root = cloneSkinned(mergedTemplate(scene));
      const mixer = new THREE.AnimationMixer(root);
      const vertex = new THREE.Vector3();
      for (const clip of animations.filter(({ name }) => ["Idle", "Walk", "Eat"].includes(name))) {
        mixer.stopAllAction();
        const action = mixer.clipAction(clip).play();
        for (const part of [0, 0.25, 0.5, 0.75]) {
          action.time = clip.duration * part;
          mixer.update(0);
          root.updateMatrixWorld(true);
          root.traverse((object) => {
            const mesh = object as THREE.SkinnedMesh;
            if (!mesh.isSkinnedMesh) { return; }
            skins += 1;
            const bounds = mesh.boundingSphere;
            if (!bounds) { throw new Error(`${key} has no bounds of its own`); }
            let reach = 0;
            for (let index = 0; index < mesh.geometry.attributes.position!.count; index += 1) {
              reach = Math.max(reach, mesh.getVertexPosition(index, vertex).distanceTo(bounds.center) / bounds.radius);
            }
            if (reach > 1) { beyond.push(`${key} reaches ${reach.toFixed(2)} of its bounds in ${clip.name} at ${part}`); }
          });
        }
      }
    }
    expect(beyond).toEqual([]);
    expect(skins).toBeGreaterThan(0);
  });
}
