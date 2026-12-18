/** Bake the default wolf from the fetched wildlife bundle. Run from web with Bun. */
import { sampleClip } from "./motion-samples";
import { wolfCoat } from "../src/world/units/wolf-coat";
import { readFileSync, writeFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import * as T from "three";
import { GLTFLoader } from "three/examples/jsm/loaders/GLTFLoader.js";

if (!globalThis.ProgressEvent) Object.assign(globalThis, { ProgressEvent: class extends Event {} });
const path = "public/scenery/greyhaven.wildlife/scenes/greyhaven.wild.wolf/default.gltf";
const source = JSON.parse(readFileSync(path, "utf8"));
for (const buffer of source.buffers) {
  buffer.uri =
    "data:application/octet-stream;base64," + readFileSync(resolve(dirname(path), buffer.uri)).toString("base64");
}
for (const mesh of source.meshes) for (const primitive of mesh.primitives) delete primitive.material;
delete source.images;
delete source.materials;
delete source.textures;
const { scene, animations } = await new GLTFLoader().parseAsync(JSON.stringify(source), "");
wolfCoat(scene);
const meshes: T.SkinnedMesh[] = [];
scene.traverse((node) => {
  if (node instanceof T.SkinnedMesh) meshes.push(node);
});
// Calibrate once at frame zero of Idle, the first clip below.
function calibrate() {
  const vertex = (mesh: T.SkinnedMesh, i: number) =>
    mesh.getVertexPosition(i, new T.Vector3()).applyMatrix4(mesh.matrixWorld);
  const box = new T.Box3();
  let nose: (() => T.Vector3) | undefined;
  for (const mesh of meshes) {
    for (let i = 0; i < mesh.geometry.getAttribute("position").count; i++) {
      const p = vertex(mesh, i);
      if (p.z > box.max.z) nose = () => vertex(mesh, i);
      box.expandByPoint(p);
    }
  }
  if (!nose) throw Error("Missing wolf mesh");
  const origin = box.getCenter(new T.Vector3());
  origin.y = box.min.y;
  const scale = 0.9 / (box.max.y - box.min.y);
  return { nose, origin, scale };
}
let rest: ReturnType<typeof calibrate> | undefined;
// The shipped wolf has no jaw bone. Follow the front of the skinned muzzle
// and use the head joint only to find the direction back towards the cheeks.
const samples: number[] = [];
for (const [name, last] of [
  ["Idle", 80],
  ["Run", 13],
  ["Attack_A", 21],
  ["Hit", 8],
  ["Death", 25],
] as const) {
  samples.push(
    ...sampleClip(
      scene,
      animations.find((a) => a.name === name),
      name,
      24,
      last,
      60,
      () => {
        for (const mesh of meshes) mesh.skeleton.update();
        const { nose, origin, scale } = (rest ??= calibrate());
        const joint = (name: string) =>
          scene.getObjectByName(name)!.getWorldPosition(new T.Vector3()).sub(origin).multiplyScalar(scale);
        const muzzle = nose().sub(origin).multiplyScalar(scale);
        const head = joint("Head");
        const back = joint("Back").lerp(joint("BackLegL").lerp(joint("BackLegR"), 0.5), 0.7);
        const chest = joint("Torso3").lerp(joint("FrontShoulderL").lerp(joint("FrontShoulderR"), 0.5), 0.45);
        const anchors = [
          back,
          chest,
          joint("Neck3"),
          head,
          muzzle,
          ...[
            "FrontUpperLegL",
            "FrontLowerLegL",
            "FFL",
            "FrontUpperLegR",
            "FrontLowerLegR",
            "FFR",
            "BackLegL",
            "BackLowerLegL",
            "FFBL",
            "BackLegR",
            "BackLowerLegR",
            "FFBR",
            "Tail1",
            "Tail5",
            "Tail8",
          ].map(joint),
        ];
        return anchors.flatMap((point) => point.toArray().map((n) => Math.round(n * 1000)));
      },
    ),
  );
}
const bytes = Buffer.alloc(samples.length * 2);
samples.forEach((v, i) => bytes.writeInt16LE(v, i * 2));
writeFileSync("../content/fight/wolf.bin", bytes);
