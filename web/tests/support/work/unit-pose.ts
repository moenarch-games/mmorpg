import * as THREE from "three";
import { cuttingFighter } from "./fresh-fighters";
import { carryStandIns, mixerPosable, QuaterniusUnits } from "../../../src/world/units/quaternius-units";
import { PLACE, type HeldPlacement, type ImportedRequest } from "../../../src/world/unit-presenter";

// The `unit-pose-frame` measurement (#1089): `web/tests/unit-pose.test.ts` asserts its bounds and
// `web/scripts/work-evidence.ts` emits it as work evidence. Imported units pose through `QuaterniusUnits.update` as the
// world frame poses them: each looks its joints and sockets up once, and a unit asking the pose it has poses nothing.

/** The stand-in figure's joints, child after parent: a spine and two arms on the humanoid rig's names. */
export const JOINTS: readonly [string, string | null][] = [
  ["pelvis", null], ["spine_01", "pelvis"], ["spine_02", "spine_01"], ["spine_03", "spine_02"],
  ["upperarm_r", "spine_03"], ["lowerarm_r", "upperarm_r"], ["hand_r", "lowerarm_r"],
  ["upperarm_l", "spine_03"], ["lowerarm_l", "upperarm_l"], ["hand_l", "lowerarm_l"],
  ["neck_01", "spine_03"], ["Head", "neck_01"],
  ["thigh_l", "pelvis"], ["calf_l", "thigh_l"], ["foot_l", "calf_l"],
  ["thigh_r", "pelvis"], ["calf_r", "thigh_r"], ["foot_r", "calf_r"],
];

/** Its sockets, as a `humanoid-sockets` descriptor: hands, the right hip, the back and its quiver (which hangs). */
export const SOCKETS = {
  sockets: [
    ["hand_r.weapon", "hand_r"], ["hand_l.shield", "hand_l"], ["hip_r.stowed", "pelvis"], ["back.stowed", "spine_01"],
    ["back.quiver", "spine_01"], ["hand_r.carry", "hand_r"],
  ].map(([id, joint], index) => ({ id, joint, translation: [0.01 * index, 0.05, 0], rotation: [0, 0, 0, 1] })),
};

/** What it carries: a sword and shield, a quiver and a chore item carried hidden. */
const ITEMS = [
  { key: "sword", socket: "hand_r.weapon", shown: true }, { key: "shield", socket: "hand_l.shield", shown: true },
  { key: "quiver", socket: "back.quiver", shown: true }, { key: "bucket", socket: "hand_r.carry", shown: false },
];

/** The sheathed weapons and the shown chore item a moving unit asks for every other frame. */
const SHEATHED: readonly HeldPlacement[] = [
  { item: "sword", socket: "hand_r.weapon", mode: PLACE.socket, place: "hip_r.stowed" },
  { item: "shield", socket: "hand_l.shield", mode: PLACE.joint, place: "upperarm_l" },
  { item: "bucket", socket: "hand_r.carry", mode: PLACE.socket, place: "hand_r.carry" },
];

/** A turn of `angle` radians about +Y as quaternion values. */
const turn = (angle: number): number[] => [0, Math.sin(angle / 2), 0, Math.cos(angle / 2)];

export const CLIPS = new Map([
  ["Idle", new THREE.AnimationClip("Idle", 1, [
    new THREE.QuaternionKeyframeTrack("spine_01.quaternion", [0, 1], [...turn(0), ...turn(0.3)]),
    new THREE.QuaternionKeyframeTrack("upperarm_r.quaternion", [0, 1], [...turn(0), ...turn(-0.4)]),
  ])],
  ["TimedSword_Slash", new THREE.AnimationClip("TimedSword_Slash", 1, [
    new THREE.QuaternionKeyframeTrack("upperarm_r.quaternion", [0, 1], [...turn(0.2), ...turn(0.9)]),
  ])],
]);

/** One stand-in figure: the rig, dressed with {@link ITEMS}, posed by the clip mixer the bundles' figures use. */
function standIn() {
  const model = new THREE.Group();
  const joints = new Map<string, THREE.Object3D>();
  for (const [name, parent] of JOINTS) {
    const joint = new THREE.Bone();
    joint.name = name;
    joint.position.set(0, 0.15, 0);
    (parent ? joints.get(parent)! : model).add(joint);
    joints.set(name, joint);
  }
  carryStandIns(model, SOCKETS, ITEMS);
  return mixerPosable(model, CLIPS);
}

/** A loaded Ranger asset whose every instance is a stand-in figure; `made` hears of each figure made. */
export function standInUnits(made: () => void = () => {}): QuaterniusUnits {
  const asset = { clips: new Map([...CLIPS].map(([name, clip]) => [name, clip.duration])), floor: 0, height: 1.8, centre: [0, 0] as [number, number], instantiate: () => { made(); return standIn(); } };
  return new QuaterniusUnits(() => "Idle", [["Ranger", asset]]);
}

/**
 * Unit `index`'s request in `frame`: a still unit asks the same pose every frame (in new objects, as the frame reader
 * hands them over); a moving one's clip runs on, it swings a sword and bends every third frame, and every other frame
 * it sheathes its weapons, shows its chore item and channels a spell from its left hand.
 */
export function request(index: number, still: boolean, frame: number): ImportedRequest {
  const time = still ? 0.5 : (frame * 0.05) % 1;
  const sword = !still && frame % 3 === 0;
  const sheathed = !still && frame % 2 === 0;
  return {
    id: `unit-${index}`, kind: "Ranger", entity: { kind: "npc", id: index }, feet: [index, 0, still ? 0 : frame * 0.1], yaw: still ? 0 : 0.1 * frame, pitch: 0,
    heightMetres: 1.8, clip: "Idle", time, lower: ["Idle", time],
    layers: [{ clip: "Idle", time, weight: 1, mask: "all" }, ...(sword ? [{ clip: "TimedSword_Slash", time, weight: 1, mask: "upper" as const }] : [])],
    tint: still ? [0.4, 0.4, 0.4] : null, loadout: null, resident: null, figure: null, wearer: null, variety: null, outfit: null, headwear: false,
    swing: still ? null : turn(0.05 * Math.sin(frame)) as [number, number, number, number], chains: null,
    placements: sheathed ? SHEATHED : [], bowDraw: 0,
    channel: sheathed ? { joint: "hand_l", point: [0, 0.1, 0] } : null, aim: sword ? 0.2 : 0,
  };
}

/** Runs `measure` with every `Matrix4` construction counted into `counts.matrices`. */
function countingMatrices<T>(counts: { matrices: number }, measure: () => T): T {
  const prototype = THREE.Matrix4.prototype as unknown as Record<string, unknown>;
  // `new Matrix4()` assigns its `elements`: an accessor on the prototype sees each, then leaves an own property.
  Object.defineProperty(prototype, "elements", {
    configurable: true,
    set(this: object, value: unknown) {
      counts.matrices += 1;
      Object.defineProperty(this, "elements", { value, writable: true, enumerable: true, configurable: true });
    },
  });
  try {
    return measure();
  } finally {
    delete prototype.elements;
  }
}

/** Runs `measure` with every outermost name lookup or scene walk counted into `counts.lookups`. */
function countingLookups<T>(counts: { lookups: number }, measure: () => T): T {
  const prototype = THREE.Object3D.prototype;
  const methods = ["getObjectByName", "getObjectByProperty", "getObjectsByProperty", "traverse", "traverseVisible"] as const;
  const originals = methods.map((method) => prototype[method]);
  let depth = 0;
  methods.forEach((method, index) => {
    const original = originals[index] as (...args: unknown[]) => unknown;
    (prototype as unknown as Record<string, unknown>)[method] = function counted(this: THREE.Object3D, ...args: unknown[]): unknown {
      if (depth === 0) { counts.lookups += 1; }
      depth += 1;
      try {
        return original.apply(this, args);
      } finally {
        depth -= 1;
      }
    };
  });
  try {
    return measure();
  } finally {
    methods.forEach((method, index) => { (prototype as unknown as Record<string, unknown>)[method] = originals[index]; });
  }
}

/** The figures made while `count` units all leave and come back, three times over: each keeps the one it had. */
export function returningFiguresMade(count: number): number {
  let made = 0;
  const units = standInUnits(() => { made += 1; });
  const viewer = { headwear: "none" as const, hair: { style: "bald" as const, color: "brown" as const }, face: {} };
  const all = (frame: number) => Array.from({ length: count }, (_, index) => request(index, false, frame));
  units.update(all(0), viewer);
  const first = made;
  for (let round = 1; round <= 3; round += 1) {
    units.update([], viewer);
    units.update(all(round), viewer);
  }
  return made - first;
}

/**
 * `still` units asking the same pose and `moving` ones changing theirs, posed over `frames` warm frames after two that
 * dress them and resolve every place they use: the most name lookups (or scene walks), `Matrix4` constructions and clip
 * mixer updates any warm frame made.
 */
export function unitPoseFrames(still: number, moving: number, frames: number) {
  const units = standInUnits();
  const viewer = { headwear: "none" as const, hair: { style: "bald" as const, color: "brown" as const }, face: {} };
  // Exercise an equally large group of retargeted fighters alongside the moving clip users.
  const turns = [0, 1, ...Array.from({ length: 18 }, () => [0, 0, 0, 1]).flat()];
  const fighters = Array.from({ length: moving }, (_, index) => ({
    ...request(still + moving + index, true, 0), ...(index % 2 ? { fightTurns: turns } : {}), fightLines: cuttingFighter(index, 1).parts.capsules,
  }));
  const frame = (number: number) => units.update([
    ...Array.from({ length: still + moving }, (_, index) => request(index, index < still, number)), ...fighters,
  ], viewer);
  frame(0);
  frame(1);
  const counts = { lookups: 0, matrices: 0, poses: 0 };
  const largest = { lookups: 0, matrices: 0, poses: 0 };
  const update = THREE.AnimationMixer.prototype.update;
  THREE.AnimationMixer.prototype.update = function counted(this: THREE.AnimationMixer, delta: number) {
    counts.poses += 1;
    return update.call(this, delta);
  };
  try {
    for (let number = 2; number < frames + 2; number += 1) {
      counts.lookups = 0; counts.matrices = 0; counts.poses = 0;
      countingLookups(counts, () => countingMatrices(counts, () => frame(number)));
      largest.lookups = Math.max(largest.lookups, counts.lookups);
      largest.matrices = Math.max(largest.matrices, counts.matrices);
      largest.poses = Math.max(largest.poses, counts.poses);
    }
  } finally {
    THREE.AnimationMixer.prototype.update = update;
  }
  return { ...largest, units };
}
