import * as THREE from "three";
import { Batch } from "./stick-figures";

// A ring along one capsule. Longitudinal distances are fractions of its endpoint span,
// transverse distances are multiples of its radius. The colour belongs to the band below.
type Ring = [along: number, width: number, colour: number, depth?: number, forward?: number];
const dark = 0x152332, steel = 0x91aec4, edge = 0xd7e9ef, gold = 0xe9ae54, hide = 0x693e2e;
const plate = 0x46647d, cloth = 0x136179, black = 0x080f1c;
const helm: Ring[] = [
  [-1, 0, dark], [-0.8, 0.76, dark], [-0.56, 0.92, gold], [0.54, 1, plate, 1.08],
  [0.65, 1.04, steel], [0.74, 0.95, black], [1.13, 0.96, black], [1.22, 1.08, gold],
  [1.36, 1.07, edge], [1.88, 0.88, steel], [2.28, 0.48, steel], [2.48, 0, gold],
];
const cuirass: Ring[] = [
  [-0.18, 0, dark], [-0.1, 1.14, dark, 0.88], [-0.06, 1.18, dark, 0.9],
  [0.08, 1.1, dark, 0.86], [0.1, 1.04, gold, 0.81], [0.22, 1, hide, 0.79],
  [0.24, 1.02, gold, 0.8], [0.42, 0.96, plate, 0.76], [0.45, 1.03, steel, 0.81],
  [0.49, 0.99, plate, 0.8], [0.68, 1.22, plate], [0.82, 1.36, steel, 1.05],
  [0.99, 1.19, steel, 0.83], [1.03, 1.02, gold, 0.76], [1.08, 0.89, cloth, 0.74],
  [1.16, 0.84, cloth, 0.74], [1.18, 0, dark],
];
const sleeve: Ring[] = [
  [-0.32, 0, gold], [-0.24, 1.02, steel], [-0.04, 1.46, steel], [0.21, 1.56, plate],
  [0.27, 1.55, gold], [0.29, 1.28, dark], [0.44, 1.35, steel], [0.49, 1.34, gold],
  [0.51, 1, dark], [0.85, 0.94, cloth], [1.1, 0.88, dark], [1.16, 0, dark],
];
const gauntlet: Ring[] = [
  [-0.16, 0, dark], [0, 1, dark], [0.13, 1.32, gold], [0.17, 1.34, gold], [0.64, 0.91, plate],
  [0.68, 0.94, steel], [0.77, 0.92, hide], [0.81, 1, gold], [0.86, 0.87, dark],
  [0.96, 1.18, hide], [1.12, 1.08, hide], [1.2, 0, dark],
];
const thigh: Ring[] = [
  [-0.18, 0, dark], [0, 1.02, dark], [0.54, 1.03, dark], [0.63, 1.02, hide],
  [0.82, 0.84, dark], [0.93, 1, steel], [1.07, 0.9, plate], [1.15, 0, dark],
];
const boot: Ring[] = [
  [-0.09, 0, dark], [0.04, 1, dark], [0.14, 1.14, gold], [0.18, 1.14, gold],
  [0.33, 1.09, steel], [0.69, 0.78, plate], [0.74, 0.87, gold], [0.87, 0.86, hide],
  [0.99, 0.96, hide, 1.48, 0.64], [1.1, 1, hide, 1.72, 0.8], [1.18, 1, dark, 1.72, 0.8], [1.18, 0, dark],
];

function shell(profile: Ring[], capacity: number): Batch {
  const vertices: number[] = [];
  const colours: number[] = [];
  const sides = 12;
  function point([y, width, , depth = width, forward = 0]: Ring, side: number) {
    const angle = (side - 0.5) * 2 * Math.PI / sides;
    vertices.push(width * Math.sin(angle), y, depth * Math.cos(angle) + forward);
  }
  for (let i = 1; i < profile.length; i += 1) {
    const a = profile[i - 1]!, b = profile[i]!;
    for (let side = 0; side < sides; side += 1) {
      // The visor wraps around the face. The back of the helmet is solid.
      const paint = b[2] === black && side > 2 && side < sides - 2 ? plate : b[2];
      const colour = new THREE.Color(paint);
      for (let j = 0; j < 6; j += 1) colours.push(colour.r, colour.g, colour.b);
      point(a, side); point(a, side + 1); point(b, side);
      point(b, side); point(a, side + 1); point(b, side + 1);
    }
  }
  // Raised trim uses the same local axes as the plate, including during a roll.
  function badge(y: number, z: number, width: number, height: number, paint: number) {
    const corners = [[0, height], [-width, 0], [0, -height], [width, 0]] as const;
    for (let i = 0; i < corners.length; i += 1) {
      const [x1, y1] = corners[i]!, [x2, y2] = corners[(i + 1) % corners.length]!;
      vertices.push(0, y, z + 0.13, x1, y + y1, z, x2, y + y2, z);
      const colour = new THREE.Color(paint);
      for (let j = 0; j < 3; j += 1) colours.push(colour.r, colour.g, colour.b);
    }
  }
  if (profile === cuirass) {
    badge(0.8, 1.02, 0.44, 0.19, gold);
    badge(0.8, 1.1, 0.27, 0.12, cloth);
    badge(0.16, 0.81, 0.24, 0.08, gold);
  }
  if (profile === helm) {
    badge(0.51, 1.05, 0.14, 0.98, gold);
    badge(1.61, 0.96, 0.23, 0.52, gold);
    badge(1.61, 1.04, 0.13, 0.31, cloth);
  }
  const geometry = new THREE.BufferGeometry();
  geometry.setAttribute("position", new THREE.Float32BufferAttribute(vertices, 3));
  geometry.computeVertexNormals();
  geometry.setAttribute("color", new THREE.Float32BufferAttribute(colours, 3));
  return new Batch(geometry, capacity);
}

const white = new THREE.Color(0xffffff);
const rival = new THREE.Color(0xffbc89);
const enemy = new THREE.Color(0xff8172);

/** Rigid plates fitted to sim-fight's BONE_PARTS, shared by players and humanoid foes.
 * Nothing here advances an animation clock or changes an endpoint. */
export class FightArmour {
  readonly batches = [shell(helm, 64), shell(cuirass, 64), shell(sleeve, 128),
    shell(gauntlet, 128), shell(thigh, 128), shell(boot, 128)];
  readonly #parts = [0, 1, 2, 3, 2, 3, 4, 5, 4, 5];
  readonly #origin = new THREE.Vector3();
  readonly #axis = new THREE.Vector3();
  readonly #across = new THREE.Vector3();
  readonly #front = new THREE.Vector3();
  readonly #matrix = new THREE.Matrix4();

  draw(bones: readonly number[][], team: "viewer" | "partner" | "foe"): void {
    const tint = team === "viewer" ? white : team === "partner" ? rival : enemy;
    for (let i = 0; i < this.#parts.length; i += 1) {
      const bone = bones[i]!;
      const origin = this.#origin.fromArray(bone);
      const axis = this.#axis.fromArray(bone, 3).sub(origin);
      const span = axis.length(), radius = bone[6]!;
      axis.normalize();
      // The shoulder line turns with the chest. The hip line remains independent during a twist.
      const left = i < 6 ? 4 : 8, right = i < 6 ? 2 : 6;
      const across = this.#across.fromArray(bones[left]!).sub(this.#front.fromArray(bones[right]!));
      if (i >= 2) across.negate();
      const front = this.#front.crossVectors(across, axis);
      if (front.lengthSq() < 1e-8) {
        across.set(0, 0, 1);
        if (Math.abs(axis.z) > 0.9) across.set(1, 0, 0);
        front.crossVectors(across, axis);
      }
      front.normalize();
      across.crossVectors(axis, front).normalize();
      this.#matrix.makeBasis(across.multiplyScalar(radius), axis.multiplyScalar(span), front.multiplyScalar(radius));
      this.batches[this.#parts[i]!]!.addMatrix(this.#matrix.setPosition(origin), tint);
    }
  }
}
