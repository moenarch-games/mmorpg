import * as THREE from "three";
import { clone as cloneSkinned } from "three/examples/jsm/utils/SkeletonUtils.js";
import { shareSkeletons } from "../../../src/world/held-matrices";
import { litObject } from "../../../src/world/lighting";
import { mergedTemplate } from "../../../src/world/skin-materials";

// The `ambient-skin-draws` measurement (#1420): `web/tests/skin-materials.test.ts` asserts its bounds and
// `web/scripts/work-evidence.ts` emits it as work evidence. An ambient animal is drawn as `AmbientAnimals` and
// `Livestock` draw it: a skinned clone of its species' merged template, lit.

/** A base colour texture of 4×4 texels in one colour, as a decoded glTF image would be sampled. */
function texture(shade: number): THREE.DataTexture {
  const map = new THREE.DataTexture(new Uint8Array(4 * 4 * 4).fill(shade), 4, 4);
  map.colorSpace = THREE.SRGBColorSpace;
  map.needsUpdate = true;
  return map;
}

/**
 * A stand-in species as three's glTF loader leaves a skinned mesh of `materials` primitives: one `SkinnedMesh` each,
 * every one with its own skeleton over the same two joints, its own material (a colour and roughness, every other
 * one with one of two base colour textures) and a box of its own.
 */
export function species(materials: number): THREE.Group {
  const scene = new THREE.Group();
  const root = new THREE.Bone();
  const tip = new THREE.Bone();
  tip.position.y = 0.5;
  root.add(tip);
  scene.add(root);
  scene.updateMatrixWorld(true);
  const inverses = [root, tip].map((bone) => bone.matrixWorld.clone().invert());
  const maps = [texture(180), texture(90)];
  for (let index = 0; index < materials; index += 1) {
    const geometry = new THREE.BoxGeometry(0.2, 0.2, 0.2).translate(0, index * 0.1, 0);
    // One primitive, as glTF has it: no material groups.
    geometry.clearGroups();
    const count = geometry.attributes.position!.count;
    const joints = new Uint16Array(count * 4);
    const weights = new Float32Array(count * 4);
    for (let vertex = 0; vertex < count; vertex += 1) {
      joints[vertex * 4] = index % 2;
      weights[vertex * 4] = 1;
    }
    geometry.setAttribute("skinIndex", new THREE.Uint16BufferAttribute(joints, 4));
    geometry.setAttribute("skinWeight", new THREE.Float32BufferAttribute(weights, 4));
    const material = new THREE.MeshStandardMaterial({
      name: `part-${index}`, color: new THREE.Color().setHSL(index / materials, 0.5, 0.5), roughness: 0.3 + 0.05 * index,
      metalness: 0, side: THREE.DoubleSide, map: index % 2 === 0 ? maps[(index / 2) % 2]! : null,
    });
    const mesh = new THREE.SkinnedMesh(geometry, material);
    mesh.name = `part-${index}`;
    scene.add(mesh);
    mesh.bind(new THREE.Skeleton([root, tip], inverses.map((inverse) => inverse.clone())), new THREE.Matrix4());
  }
  return scene;
}

/** The meshes and distinct materials an animal of `species(materials)` draws, as the ambient animals clone it. */
export function skinDraws(materials: number, animals = 4): { meshesPerAnimal: number; materialsPerSpecies: number; skeletonsPerAnimal: number } {
  const scene = species(materials);
  const drawn = new Set<THREE.Material>();
  let meshesPerAnimal = 0;
  let skeletonsPerAnimal = 0;
  for (let animal = 0; animal < animals; animal += 1) {
    const root = cloneSkinned(mergedTemplate(scene));
    shareSkeletons(root);
    litObject(root);
    const meshes: THREE.SkinnedMesh[] = [];
    root.traverse((object) => { if ((object as THREE.SkinnedMesh).isSkinnedMesh) { meshes.push(object as THREE.SkinnedMesh); } });
    for (const mesh of meshes) { drawn.add(mesh.material as THREE.Material); }
    meshesPerAnimal = Math.max(meshesPerAnimal, meshes.length);
    skeletonsPerAnimal = Math.max(skeletonsPerAnimal, new Set(meshes.map((mesh) => mesh.skeleton)).size);
  }
  return { meshesPerAnimal, materialsPerSpecies: drawn.size, skeletonsPerAnimal };
}
