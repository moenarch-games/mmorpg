import * as THREE from "three";
import type { HitboxView } from "../../../src/generated/mmorpg-wasm/mmorpg_wasm.js";
import { StickFigures } from "../../../src/world/stick-figures";
import { carryStandIns, mixerPosable, QuaterniusUnits, takeItemsMeasured } from "../../../src/world/units/quaternius-units";
import type { ImportedRequest } from "../../../src/world/unit-presenter";
import { CLIPS, JOINTS, SOCKETS, request } from "./unit-pose";

// The `stick-figure-frame` measurement (#1839): `web/tests/stick-figures.test.ts` asserts its bounds and
// `web/scripts/work-evidence.ts` emits it as work evidence. Each frame the sandbox's stick figures draw every unit's hurt
// capsules, each strike's trace and each player's carried items where its posed figure carries them; an item's bounds
// are measured once, when its first copy is hung, never on a frame.

/** What a stand-in player carries, sized so its bounds can be measured: a sword, a shield, a quiver and a hidden bucket. */
export const CARRIED = [
  { key: "sword", socket: "hand_r.weapon", shown: true, size: [0.05, 0.9, 0.02] as const },
  { key: "shield", socket: "hand_l.shield", shown: true, size: [0.5, 0.6, 0.05] as const },
  { key: "quiver", socket: "back.quiver", shown: true, size: [0.12, 0.7, 0.12] as const },
  { key: "bucket", socket: "hand_r.carry", shown: false, size: [0.3, 0.3, 0.3] as const },
];

/** Figures dressed as {@link CARRIED} on the unit-pose stand-in's rig, posed by the clip mixer. */
export function carryingUnits(): QuaterniusUnits {
  const instantiate = () => {
    const model = new THREE.Group();
    const joints = new Map<string, THREE.Object3D>();
    for (const [name, parent] of JOINTS) {
      const joint = new THREE.Bone();
      joint.name = name;
      joint.position.set(0, 0.15, 0);
      (parent ? joints.get(parent)! : model).add(joint);
      joints.set(name, joint);
    }
    carryStandIns(model, SOCKETS, CARRIED);
    return mixerPosable(model, CLIPS);
  };
  const asset = { clips: new Map([...CLIPS].map(([name, clip]) => [name, clip.duration])), floor: 0, height: 1.8, centre: [0, 0] as [number, number], instantiate };
  return new QuaterniusUnits(() => "Idle", [["Ranger", asset]]);
}

/** Player `index + 1`'s figure request in `frame`: it moves, swings and sheathes every other frame (`unit-pose`'s). */
export function playerRequest(index: number, frame: number): ImportedRequest {
  return { ...request(index, false, frame), id: `unit-player-${index + 1}`, entity: { kind: "player", id: index + 1 } };
}

/** The zone's view of `players` players, each a ten-capsule body facing `facing`, the first one striking. */
export function playerView(players: number, facing = 0): HitboxView {
  const capsule = (x: number, y: number) => ({ part: "arm", ends: [[x, y, 0], [x, y + 0.3, 0]], radius: 0.05 });
  return {
    bodies: Array.from({ length: players }, (_, index) => ({
      kind: "player", id: index + 1, centre: [index, 0.9, 0], half: [0.3, 0.9, 0.3], trim: [0, 0, 0], facing,
      volumes: Array.from({ length: 10 }, (_, volume) => capsule(index, volume * 0.15)),
      carried: { mainHand: 3, offHand: null, weaponDrawn: true },
    })),
    strikes: players > 0 ? [{
      player: 1, family: "sword", variant: "first", feet: [0, 0, 0], facing, reach: 2, halfWidth: 1, band: [0, 2], contactTicks: 3,
      slash: [[0, 1, 0, 0, 1, 1], [0, 1, 0, 1, 1, 0]], slashRadius: 0.1, sweptFrames: 1,
    }] : [],
    bites: [],
  } as unknown as HitboxView;
}

const VIEWER = { headwear: "none" as const, hair: { style: "bald" as const, color: "brown" as const }, face: {} };

/**
 * `players` posed stand-in players drawn as stick figures over `frames` warm frames after a first that dresses them:
 * the most instances and item boxes any warm frame drew, and the item bounds any warm frame measured.
 */
export function stickFigureFrames(players: number, frames: number) {
  const units = carryingUnits();
  const sticks = new StickFigures();
  const frame = (number: number) => {
    const requests = Array.from({ length: players }, (_, index) => playerRequest(index, number));
    units.update(requests, VIEWER);
    sticks.update(playerView(players), 1, (player) => units.carried(`unit-player-${player}`));
  };
  frame(0);
  takeItemsMeasured();
  const largest = { instances: 0, items: 0, measured: 0 };
  for (let number = 1; number <= frames; number += 1) {
    frame(number);
    const { instances, items } = sticks.drawn;
    largest.instances = Math.max(largest.instances, instances);
    largest.items = Math.max(largest.items, items);
    largest.measured = Math.max(largest.measured, takeItemsMeasured());
  }
  return largest;
}
