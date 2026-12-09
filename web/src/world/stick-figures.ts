import * as THREE from "three";
import type { HitboxView } from "../generated/mmorpg-wasm/mmorpg_wasm.js";

/**
 * Stick-figure mode (#1783, the combat sandbox's default): every unit drawn as the volumes the zone hits instead of its
 * art model. Each hurt capsule of a unit's joint-chain skeleton (#1718, `LocalZone.hitboxDebug`) is a solid capsule; a
 * player's weapon is a rod from its right hand (the winding strike's blade exactly, frame by frame, as the zone traces it)
 * and its shield a disc at its left hand; a flat arrow at the feet marks every unit's facing; a unit without a skeleton is
 * its collision box. The viewer is blue, other players orange, creatures red.
 */
const CAPACITY = { rods: 2_048, balls: 4_096, boxes: 128, discs: 64, arrows: 256 };
const COLOURS = {
  viewer: new THREE.Color("#4aa8ff"),
  player: new THREE.Color("#ff9a2a"),
  creature: new THREE.Color("#e5484d"),
  other: new THREE.Color("#b8b8b8"),
  weapon: new THREE.Color("#e8e8f0"),
  shield: new THREE.Color("#c9a44a"),
};
/** Drawn lengths of a held weapon by family, in metres, and whether it is held upright (a staff, a bow). */
const WEAPONS: Readonly<Record<string, { length: number; upright: boolean }>> = {
  sword: { length: 0.9, upright: false },
  mace: { length: 0.7, upright: false },
  dagger: { length: 0.35, upright: false },
  staff: { length: 1.6, upright: true },
  spear: { length: 2.0, upright: false },
  bow: { length: 1.2, upright: true },
  twohanded: { length: 1.4, upright: false },
};
const SHIELD_RADIUS = 0.3;
const WEAPON_RADIUS = 0.025;

/** Unit geometry shaded by a fixed light from above (multiplied with each instance's colour), so shapes read without scene lights. */
function shaded(geometry: THREE.BufferGeometry): THREE.BufferGeometry {
  const normals = geometry.getAttribute("normal");
  const light = new THREE.Vector3(0.35, 1, 0.25).normalize();
  const colours = new Float32Array(normals.count * 3);
  const normal = new THREE.Vector3();
  for (let i = 0; i < normals.count; i += 1) {
    normal.fromBufferAttribute(normals, i);
    colours.fill(0.45 + 0.55 * Math.max(0, normal.dot(light)), i * 3, i * 3 + 3);
  }
  geometry.setAttribute("color", new THREE.BufferAttribute(colours, 3));
  return geometry;
}

class Batch {
  readonly mesh: THREE.InstancedMesh;
  count = 0;
  readonly #matrix = new THREE.Matrix4();

  constructor(geometry: THREE.BufferGeometry, capacity: number, opacity = 1) {
    const material = new THREE.MeshBasicMaterial({ vertexColors: true, transparent: opacity < 1, opacity });
    this.mesh = new THREE.InstancedMesh(shaded(geometry), material, capacity);
    this.mesh.instanceMatrix.setUsage(THREE.DynamicDrawUsage);
    this.mesh.setColorAt(0, COLOURS.other);
    this.mesh.frustumCulled = false;
  }

  add(position: THREE.Vector3, quaternion: THREE.Quaternion, scale: THREE.Vector3, colour: THREE.Color): void {
    if (this.count >= this.mesh.instanceMatrix.count) return;
    this.mesh.setMatrixAt(this.count, this.#matrix.compose(position, quaternion, scale));
    this.mesh.setColorAt(this.count, colour);
    this.count += 1;
  }

  finish(): void {
    this.mesh.count = this.count;
    this.mesh.instanceMatrix.needsUpdate = true;
    if (this.mesh.instanceColor) this.mesh.instanceColor.needsUpdate = true;
  }
}

const UP = new THREE.Vector3(0, 1, 0);
const IDENTITY = new THREE.Quaternion();

export class StickFigures {
  readonly root = new THREE.Group();
  readonly #rods = new Batch(new THREE.CylinderGeometry(1, 1, 1, 10, 1, true), CAPACITY.rods);
  readonly #balls = new Batch(new THREE.SphereGeometry(1, 12, 8), CAPACITY.balls);
  readonly #boxes = new Batch(new THREE.BoxGeometry(2, 2, 2), CAPACITY.boxes, 0.75);
  readonly #discs = new Batch(new THREE.CylinderGeometry(1, 1, 1, 18), CAPACITY.discs);
  readonly #arrows = new Batch(new THREE.ConeGeometry(1, 1, 3), CAPACITY.arrows);
  readonly #a = new THREE.Vector3();
  readonly #b = new THREE.Vector3();
  readonly #mid = new THREE.Vector3();
  readonly #scale = new THREE.Vector3();
  readonly #turn = new THREE.Quaternion();
  readonly #basis = new THREE.Matrix4();

  constructor() {
    this.root.name = "stick-figures";
    for (const batch of [this.#rods, this.#balls, this.#boxes, this.#discs, this.#arrows]) this.root.add(batch.mesh);
    this.root.visible = false;
  }

  hide(): void {
    this.root.visible = false;
  }

  /** Draws every unit of `view` (metres); `viewer` is the viewing player's ID. */
  update(view: HitboxView, viewer: number): void {
    const batches = [this.#rods, this.#balls, this.#boxes, this.#discs, this.#arrows];
    for (const batch of batches) batch.count = 0;
    const blades = new Map<number, readonly number[]>();
    for (const strike of view.strikes) {
      const frame = strike.slash[Math.min(Math.max(strike.sweptFrames, 1), strike.slash.length) - 1];
      if (frame) blades.set(strike.player, frame);
    }
    for (const body of view.bodies) {
      const colour = body.kind === "player" ? (body.id === viewer ? COLOURS.viewer : COLOURS.player)
        : body.kind === "creature" ? COLOURS.creature : COLOURS.other;
      const [cx, cy, cz] = body.centre as [number, number, number];
      const forward = new THREE.Vector3(Math.sin(body.facing), 0, Math.cos(body.facing));
      // A character's right is its facing less a quarter turn.
      const right = new THREE.Vector3(-Math.cos(body.facing), 0, Math.sin(body.facing));
      if (body.volumes.length === 0) {
        this.#boxes.add(this.#a.set(cx, cy, cz), IDENTITY, this.#scale.set(body.half[0]!, body.half[1]!, body.half[2]!), colour);
      }
      for (const volume of body.volumes) this.#capsule(volume.ends[0], volume.ends[1], volume.radius, colour);
      this.#arrow(cx, cy - body.half[1]! + 0.03, cz, forward, Math.max(body.half[0]!, body.half[2]!) + 0.35, colour);
      if (body.kind !== "player") continue;
      const hands = this.#hands(body.volumes, body.centre, right);
      const blade = blades.get(body.id);
      if (blade) {
        this.#rod(this.#a.set(blade[0]!, blade[1]!, blade[2]!), this.#b.set(blade[3]!, blade[4]!, blade[5]!), WEAPON_RADIUS * 1.6, COLOURS.weapon);
      } else if (body.weapon && hands.right && WEAPONS[body.weapon]) {
        const { length, upright } = WEAPONS[body.weapon]!;
        const along = upright ? UP.clone() : forward.clone().multiplyScalar(0.8).addScaledVector(UP, 0.45).normalize();
        const grip = hands.right;
        const start = grip.clone().addScaledVector(along, upright ? -length * 0.4 : 0);
        this.#rod(start, start.clone().addScaledVector(along, length), WEAPON_RADIUS, COLOURS.weapon);
      }
      if (body.shield && hands.left) {
        const centre = hands.left.clone().addScaledVector(forward, 0.08);
        this.#turn.setFromUnitVectors(UP, forward);
        this.#discs.add(centre, this.#turn, this.#scale.set(SHIELD_RADIUS, 0.04, SHIELD_RADIUS), COLOURS.shield);
      }
    }
    for (const batch of batches) batch.finish();
    this.root.visible = true;
  }

  /** The arm ends farthest from the torso's top on each side: the hands. */
  #hands(volumes: HitboxView["bodies"][number]["volumes"], centre: readonly number[], right: THREE.Vector3):
    { right: THREE.Vector3 | null; left: THREE.Vector3 | null } {
    const torso = volumes.find((volume) => volume.part === "torso");
    const neck = torso
      ? new THREE.Vector3(...(torso.ends[0][1] > torso.ends[1][1] ? torso.ends[0] : torso.ends[1]))
      : new THREE.Vector3(centre[0], centre[1]! + 0.4, centre[2]);
    let best: { right: [THREE.Vector3, number] | null; left: [THREE.Vector3, number] | null } = { right: null, left: null };
    for (const volume of volumes) {
      if (volume.part !== "arm") continue;
      for (const end of volume.ends) {
        const point = new THREE.Vector3(...end);
        const side = point.clone().sub(neck).dot(right) >= 0 ? "right" : "left";
        const reach = point.distanceTo(neck);
        const held = best[side];
        if (!held || reach > held[1]) best = { ...best, [side]: [point, reach] };
      }
    }
    return { right: best.right?.[0] ?? null, left: best.left?.[0] ?? null };
  }

  #capsule(a: readonly number[], b: readonly number[], radius: number, colour: THREE.Color): void {
    this.#rod(this.#a.set(a[0]!, a[1]!, a[2]!), this.#b.set(b[0]!, b[1]!, b[2]!), radius, colour);
    this.#balls.add(this.#a, IDENTITY, this.#scale.setScalar(radius), colour);
    this.#balls.add(this.#b, IDENTITY, this.#scale.setScalar(radius), colour);
  }

  #rod(a: THREE.Vector3, b: THREE.Vector3, radius: number, colour: THREE.Color): void {
    const axis = this.#mid.copy(b).sub(a);
    const length = axis.length();
    if (length < 1e-4) return;
    this.#turn.setFromUnitVectors(UP, axis.divideScalar(length));
    const centre = a.clone().add(b).multiplyScalar(0.5);
    this.#rods.add(centre, this.#turn, this.#scale.set(radius, length, radius), colour);
  }

  /** A flat arrowhead at `(x, y, z)` pointing along `forward`, `reach` metres out. */
  #arrow(x: number, y: number, z: number, forward: THREE.Vector3, reach: number, colour: THREE.Color): void {
    // The cone points up (+Y) and is thin along Z: its Y turns to the facing and its Z to the sky, so it lies flat.
    const across = forward.clone().cross(UP);
    this.#turn.setFromRotationMatrix(this.#basis.makeBasis(across, forward, UP));
    const at = new THREE.Vector3(x, y, z).addScaledVector(forward, reach);
    this.#arrows.add(at, this.#turn, this.#scale.set(0.16, 0.3, 0.03), colour);
  }
}
