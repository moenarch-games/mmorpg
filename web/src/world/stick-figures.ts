import * as THREE from "three";
import type { HitboxView } from "../generated/mmorpg-wasm/mmorpg_wasm.js";
import type { CarriedFigure } from "./units/quaternius-units";

/**
 * Stick-figure mode (#1783, the combat sandbox's default): every unit drawn as the volumes the zone hits instead of its
 * art model. Each hurt capsule of a unit's joint-chain skeleton (#1718, `LocalZone.hitboxDebug`) is a solid capsule: the
 * gameplay truth. A flat arrow at the feet marks every unit's facing; a unit without a skeleton is its collision box.
 * The viewer is blue, other players orange, creatures red. A fighter under the fresh fighting rules (#1904) is not drawn
 * here, in this mode or out of it: `FreshFighters` alone draws it, from the zone's skeleton with the weapon in its hand.
 *
 * Two overlays are kept apart from the capsules (#1839). A winding or swinging strike's blade, exactly as the zone
 * traces it frame by frame, is a gold rod: the canonical strike trace. A player's carried items are those its full model
 * shows, on the same sockets, drawn or sheathed by the shared presenter's `imported::placements` from the live or replayed
 * projections (`QuaterniusUnits.carried`): each a translucent grey box of the real item's measured bounds. That box is
 * an abstraction of the item's shape, never hit geometry, and the sandbox panel's legend says so. Nothing here chooses a
 * weapon, its length or the hand that holds it.
 */
const CAPACITY = { rods: 2_048, balls: 4_096, boxes: 128, items: 256, arrows: 256 };
/** The viewer is blue and another player orange, here and as a fresh fighter (`FreshFighters`). */
export const COLOURS = {
  viewer: new THREE.Color("#4aa8ff"),
  player: new THREE.Color("#ff9a2a"),
  creature: new THREE.Color("#e5484d"),
  other: new THREE.Color("#b8b8b8"),
  trace: new THREE.Color("#ffc83d"),
  item: new THREE.Color("#c8ccd4"),
};
const TRACE_RADIUS = 0.04;
/** The thinnest an item's box is drawn (metres a side from its centre), so a blade's edge still shows. */
const ITEM_MIN_HALF = 0.01;

/** Unit geometry shaded by a fixed light from above (multiplied with each instance's colour), so shapes read without scene lights. */
function shaded(geometry: THREE.BufferGeometry): THREE.BufferGeometry {
  const paint = geometry.getAttribute("color");
  const normals = geometry.getAttribute("normal");
  const light = new THREE.Vector3(0.35, 1, 0.25).normalize();
  const colours = new Float32Array(normals.count * 3);
  const normal = new THREE.Vector3();
  for (let i = 0; i < normals.count; i += 1) {
    normal.fromBufferAttribute(normals, i);
    const shade = 0.45 + 0.55 * Math.max(0, normal.dot(light));
    if (paint) {
      colours[i * 3] = paint.getX(i) * shade;
      colours[i * 3 + 1] = paint.getY(i) * shade;
      colours[i * 3 + 2] = paint.getZ(i) * shade;
    } else {
      colours.fill(shade, i * 3, i * 3 + 3);
    }
  }
  geometry.setAttribute("color", new THREE.BufferAttribute(colours, 3));
  return geometry;
}

/** Instances of one shaded shape, each with its own colour; the fresh fighters' drawer builds on it too (#1904). */
export class Batch {
  readonly mesh: THREE.InstancedMesh;
  count = 0;
  readonly #matrix = new THREE.Matrix4();

  constructor(geometry: THREE.BufferGeometry, capacity: number, opacity = 1) {
    const material = new THREE.MeshBasicMaterial({ vertexColors: true, transparent: opacity < 1, opacity, depthWrite: opacity >= 1 });
    this.mesh = new THREE.InstancedMesh(shaded(geometry), material, capacity);
    this.mesh.instanceMatrix.setUsage(THREE.DynamicDrawUsage);
    this.mesh.setColorAt(0, COLOURS.other);
    this.mesh.frustumCulled = false;
  }

  add(position: THREE.Vector3, quaternion: THREE.Quaternion, scale: THREE.Vector3, colour: THREE.Color): void {
    this.addMatrix(this.#matrix.compose(position, quaternion, scale), colour);
  }

  addMatrix(matrix: THREE.Matrix4, colour: THREE.Color): void {
    if (this.count >= this.mesh.instanceMatrix.count) return;
    this.mesh.setMatrixAt(this.count, matrix);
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

/** A player's carried figure by player ID, or null where it has none (no dressed model, or the WebGPU world poses it). */
export type CarriedOf = (player: number) => CarriedFigure | null;
const NOTHING_CARRIED: CarriedOf = () => null;
const NO_FRESH: ReadonlySet<number> = new Set();

export class StickFigures {
  readonly root = new THREE.Group();
  readonly #rods = new Batch(new THREE.CylinderGeometry(1, 1, 1, 10, 1, true), CAPACITY.rods);
  readonly #balls = new Batch(new THREE.SphereGeometry(1, 12, 8), CAPACITY.balls);
  readonly #boxes = new Batch(new THREE.BoxGeometry(2, 2, 2), CAPACITY.boxes, 0.75);
  readonly #items = new Batch(new THREE.BoxGeometry(2, 2, 2), CAPACITY.items, 0.6);
  readonly #arrows = new Batch(new THREE.ConeGeometry(1, 1, 3), CAPACITY.arrows);
  readonly #batches = [this.#rods, this.#balls, this.#boxes, this.#items, this.#arrows];
  readonly #a = new THREE.Vector3();
  readonly #b = new THREE.Vector3();
  readonly #mid = new THREE.Vector3();
  readonly #axis = new THREE.Vector3();
  readonly #centre = new THREE.Vector3();
  readonly #scale = new THREE.Vector3();
  readonly #turn = new THREE.Quaternion();
  readonly #basis = new THREE.Matrix4();
  readonly #reroot = new THREE.Matrix4();
  readonly #step = new THREE.Matrix4();
  readonly #place = new THREE.Matrix4();

  constructor() {
    this.root.name = "stick-figures";
    for (const batch of this.#batches) this.root.add(batch.mesh);
    this.root.visible = false;
  }

  /** Instances drawn by the last update, per kind: the `stick-figure-frame` work counters. */
  get drawn(): { instances: number; items: number } {
    let instances = 0;
    for (const batch of this.#batches) instances += batch.count;
    return { instances, items: this.#items.count };
  }

  hide(): void {
    this.root.visible = false;
  }

  /**
   * Draws every unit of `view` (metres); `viewer` is the viewing player's ID, `carried` each player's figure's items.
   * A player in `fresh` fights by the fresh rules (#1904) and is left out whole: `FreshFighters` alone draws it, from
   * the zone's skeleton, weapon in hand. So is a creature in `foes`, which fights on a skeleton (#1916).
   */
  update(
    view: HitboxView, viewer: number, carried: CarriedOf = NOTHING_CARRIED, fresh: ReadonlySet<number> = NO_FRESH,
    foes: ReadonlySet<number> = NO_FRESH,
  ): void {
    for (const batch of this.#batches) batch.count = 0;
    for (const strike of view.strikes) {
      const blade = strike.slash[Math.min(Math.max(strike.sweptFrames, 1), strike.slash.length) - 1];
      if (blade) this.#rod(this.#a.set(blade[0]!, blade[1]!, blade[2]!), this.#b.set(blade[3]!, blade[4]!, blade[5]!), TRACE_RADIUS, COLOURS.trace);
    }
    for (const body of view.bodies) {
      if (body.kind === "player" && fresh.has(body.id)) continue;
      if (body.kind === "creature" && foes.has(body.id)) continue;
      const colour = body.kind === "player" ? (body.id === viewer ? COLOURS.viewer : COLOURS.player)
        : body.kind === "creature" ? COLOURS.creature : COLOURS.other;
      const [cx, cy, cz] = body.centre as [number, number, number];
      const feet = cy - body.half[1]!;
      if (body.volumes.length === 0) {
        this.#boxes.add(this.#a.set(cx, cy, cz), IDENTITY, this.#scale.set(body.half[0]!, body.half[1]!, body.half[2]!), colour);
      }
      for (const volume of body.volumes) this.#capsule(volume.ends[0], volume.ends[1], volume.radius, colour);
      const forward = this.#mid.set(Math.sin(body.facing), 0, Math.cos(body.facing));
      this.#arrow(cx, feet + 0.03, cz, forward, Math.max(body.half[0]!, body.half[2]!) + 0.35, colour);
      if (body.kind === "player") this.#carried(carried(body.id), [cx, feet, cz], body.facing);
    }
    for (const batch of this.#batches) batch.finish();
    this.root.visible = true;
  }

  /**
   * `figure`'s items on the zone's body standing at `feet` facing `facing`: the figure stands where the presenter
   * interpolated it, so it is moved by the difference, keeping each item where the figure holds it.
   */
  #carried(figure: CarriedFigure | null, [x, y, z]: readonly [number, number, number], facing: number): void {
    if (!figure || figure.items.length === 0) return;
    this.#reroot.makeTranslation(x, y, z)
      .multiply(this.#step.makeRotationY(facing - figure.yaw))
      .multiply(this.#step.makeTranslation(-figure.feet.x, -figure.feet.y, -figure.feet.z));
    for (const { matrix, bounds } of figure.items) {
      bounds.getCenter(this.#a);
      bounds.getSize(this.#b).multiplyScalar(0.5).max(this.#scale.setScalar(ITEM_MIN_HALF));
      this.#place.multiplyMatrices(this.#reroot, matrix).multiply(this.#step.compose(this.#a, IDENTITY, this.#b));
      this.#items.addMatrix(this.#place, COLOURS.item);
    }
  }

  #capsule(a: readonly number[], b: readonly number[], radius: number, colour: THREE.Color): void {
    this.#rod(this.#a.set(a[0]!, a[1]!, a[2]!), this.#b.set(b[0]!, b[1]!, b[2]!), radius, colour);
    this.#balls.add(this.#a, IDENTITY, this.#scale.setScalar(radius), colour);
    this.#balls.add(this.#b, IDENTITY, this.#scale.setScalar(radius), colour);
  }

  #rod(a: THREE.Vector3, b: THREE.Vector3, radius: number, colour: THREE.Color): void {
    const axis = this.#axis.copy(b).sub(a);
    const length = axis.length();
    if (length < 1e-4) return;
    this.#turn.setFromUnitVectors(UP, axis.divideScalar(length));
    const centre = this.#centre.copy(a).add(b).multiplyScalar(0.5);
    this.#rods.add(centre, this.#turn, this.#scale.set(radius, length, radius), colour);
  }

  /** A flat arrowhead at `(x, y, z)` pointing along `forward`, `reach` metres out. */
  #arrow(x: number, y: number, z: number, forward: THREE.Vector3, reach: number, colour: THREE.Color): void {
    // The cone points up (+Y) and is thin along Z: its Y turns to the facing and its Z to the sky, so it lies flat.
    const across = this.#a.copy(forward).cross(UP);
    this.#turn.setFromRotationMatrix(this.#basis.makeBasis(across, forward, UP));
    const at = this.#b.set(x, y, z).addScaledVector(forward, reach);
    this.#arrows.add(at, this.#turn, this.#scale.set(0.16, 0.3, 0.03), colour);
  }
}
