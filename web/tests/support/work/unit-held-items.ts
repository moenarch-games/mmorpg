import * as THREE from "three";
import { holdWhileHidden } from "../../../src/world/held-matrices";
import { onceAcrossPasses } from "../../../src/world/lighting";

// The `unit-held-items` measurement (#1113): `web/tests/unit-held-items.test.ts` asserts its bounds and
// `web/scripts/work-evidence.ts` emits it as work evidence. A figure carries each item it may show on a joint, hidden,
// and the frame's matrix walk leaves the hidden ones out ([`holdWhileHidden`]).

/** Joints of one stand-in figure, posed each frame as a clip does. */
export const JOINTS = 6;
/** Nodes below one item holder: an item's group and its meshes. */
export const ITEM_NODES = 6;

export type Figure = { root: THREE.Group; joints: THREE.Bone[]; holders: THREE.Group[]; items: THREE.Object3D[] };

/**
 * One figure as `quaternius-units` leaves it: a chain of joints and `carried` item holders on its last (the hand),
 * each hidden, holding an item of `ITEM_NODES` nodes, and held while hidden.
 */
export function figure(carried: number): Figure {
  const root = new THREE.Group();
  const joints = Array.from({ length: JOINTS }, () => new THREE.Bone());
  joints.forEach((joint, index) => {
    joint.position.set(0, 0.2, 0);
    (index === 0 ? root : joints[index - 1]!).add(joint);
  });
  const items: THREE.Object3D[] = [];
  const holders = Array.from({ length: carried }, (_, index) => {
    const holder = new THREE.Group();
    holder.matrixAutoUpdate = false;
    holder.matrix.makeTranslation(0.05 * index, 0.1, 0);
    const item = new THREE.Group();
    item.position.set(0, 0.3, 0);
    item.rotation.x = 0.4;
    items.push(item);
    for (let mesh = 1; mesh < ITEM_NODES; mesh += 1) {
      const part = new THREE.Mesh();
      part.position.set(0.01 * mesh, 0, 0);
      item.add(part);
    }
    holder.add(item);
    holder.visible = false;
    joints[JOINTS - 1]!.add(holder);
    holdWhileHidden(holder);
    return holder;
  });
  return { root, joints, holders, items };
}

/** Poses `figure`'s joints as a sampled clip does. */
export function pose(figure: Figure, angle: number): void {
  for (const joint of figure.joints) { joint.rotation.z = angle; }
}

/**
 * One figure carrying `carried` items, `shown` of them (in turn) shown each frame, posed over `frames` warm frames after
 * a first: the most item nodes any warm frame's walk recomputed, and of those the most below a hidden holder.
 */
export function heldItemFrames(carried: number, shown: number, frames: number) {
  const scene = new THREE.Scene();
  scene.matrixAutoUpdate = false;
  const held = figure(carried);
  scene.add(held.root);
  const below = new Set<THREE.Object3D>();
  for (const holder of held.holders) { holder.traverse((node) => { if (node !== holder) { below.add(node); } }); }
  const walk = THREE.Object3D.prototype.updateMatrixWorld;
  let recomputed = 0;
  let hidden = 0;
  THREE.Object3D.prototype.updateMatrixWorld = function updateMatrixWorld(this: THREE.Object3D, force?: boolean): void {
    if (below.has(this)) {
      recomputed += 1;
      let holder: THREE.Object3D | null = this.parent;
      while (holder && !held.holders.includes(holder as THREE.Group)) { holder = holder.parent; }
      if (holder && !holder.visible) { hidden += 1; }
    }
    walk.call(this, force);
  };
  const largest = { recomputed: 0, hidden: 0 };
  try {
    for (let frame = 0; frame <= frames; frame += 1) {
      showInTurn(held.holders, shown, frame);
      pose(held, frame / 10);
      recomputed = 0;
      hidden = 0;
      onceAcrossPasses(scene, () => {});
      if (frame === 0) { continue; }
      largest.recomputed = Math.max(largest.recomputed, recomputed);
      largest.hidden = Math.max(largest.hidden, hidden);
    }
  } finally {
    THREE.Object3D.prototype.updateMatrixWorld = walk;
  }
  return { ...largest, figure: held, scene };
}

/** Shows `shown` of `holders` in turn: those from `frame × shown` on, wrapping. */
export function showInTurn(holders: readonly THREE.Object3D[], shown: number, frame: number): void {
  holders.forEach((holder) => { holder.visible = false; });
  for (let index = 0; index < Math.min(shown, holders.length); index += 1) {
    holders[(frame * shown + index) % holders.length]!.visible = true;
  }
}
