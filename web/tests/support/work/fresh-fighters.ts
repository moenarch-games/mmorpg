import { HitboxOverlay } from "../../../src/world/hitbox-overlay";
import * as THREE from "three";
import type { FightSkeleton, FightWeapon } from "../../../src/generated/mmorpg-wasm/mmorpg_wasm.js";
import { FreshFighters } from "../../../src/world/fresh-fighters";
import type { EquipmentModel } from "../../../src/world/units/equipment-models";

// The `fresh-fighter-frame` measurement (#1904, #1910): `web/tests/fresh-fight.test.ts` asserts its bounds and
// `web/scripts/work-evidence.ts` emits it as work evidence. Each frame the fresh fighters' drawer draws every fighter's
// ten capsules, its weapon or weapons and its shield from the zone's skeleton, and takes a tick's swept lines into the
// cut's ribbon once, however many frames show that tick. Where the fighter's items name models, it places one copy of
// the model on each weapon line and on the shield instead of the plain shapes, and copies a model only when a fighter
// first holds it.

/** A pair of daggers: the fighter with the most to draw (two weapons, each with its guard). */
const WEAPONS: readonly FightWeapon[] = [{ name: "daggers", kind: "blade", dual: true, ranged: false }];
/** Both weapons sampled this often a tick (`sim_fight::SWEEP_STEPS`). */
const SWEEP_STEPS = 6;
/** The stand-in items a modelled fighter holds: a dagger in each hand and a shield. */
const DAGGER = "equipment.stand-in.dagger";
const SHIELD = "equipment.stand-in.shield";

/** A stand-in item model: a box from its grip `reach` metres along +Y. */
function standIn(reach: number): EquipmentModel {
  const scene = new THREE.Group();
  const mesh = new THREE.Mesh(new THREE.BoxGeometry(0.04, reach, 0.02), new THREE.MeshBasicMaterial());
  mesh.position.y = reach / 2;
  scene.add(mesh);
  scene.updateMatrixWorld(true);
  return { scene, gripInverse: new THREE.Matrix4(), bounds: new THREE.Box3().setFromObject(scene), reach, skinned: false };
}

/**
 * Fighter `index + 1` at `tick`, cutting with both weapons and carrying a shield: the widest skeleton the zone gives.
 * `modelled` names its items' models, as a fighter whose items have them.
 */
export function cuttingFighter(index: number, tick: number, modelled = false): FightSkeleton {
  const x = index * 2;
  const line = (turn: number, height: number): [[number, number, number], [number, number, number]] =>
    [[x, height, 0], [x + Math.cos(turn) * 0.42, height, Math.sin(turn) * 0.42]];
  return {
    player: index + 1,
    weapon: 0,
    weaponModel: modelled ? DAGGER : null,
    shieldModel: modelled ? SHIELD : null,
    parts: {
      capsules: Array.from({ length: 10 }, (_, bone) => [x, bone * 0.18, 0, x, bone * 0.18 + 0.16, 0, 0.06]),
      hand: [x, 1.1, 0],
      off: [x, 1, 0],
      weapon: line(tick, 1.1),
      weapon2: line(tick, 1),
      muzzle: [x, 1.1, 0.42],
      offArm: [[x, 1.2, 0], [x, 1, 0]],
      shield: { centre: [x, 1.1, 0.2], normal: [0, 0, 1], radius: 0.32 },
    },
    swept: Array.from({ length: SWEEP_STEPS }, (_, sample) => {
      const turn = tick - 1 + (sample + 1) / SWEEP_STEPS;
      return [line(turn, 1.1), line(turn, 1)];
    }).flat(),
    sweptLines: 2,
    sweepRadius: 0.1,
  } as FightSkeleton;
}

/**
 * `fighters` cutting fighters drawn over `frames` ticks of a 60 Hz zone, each tick shown by two frames: the most
 * instances and ribbon pieces any frame drew, and the pieces a frame added for a tick already taken; and, with the
 * same fighters holding their items' models, the most models any frame placed and the most copies a frame after the
 * first made.
 */
export function freshFighterFrames(fighters: number, frames: number) {
  const drawer = new FreshFighters(() => WEAPONS);
  const modelled = new FreshFighters(() => WEAPONS, null, [[DAGGER, standIn(0.4)], [SHIELD, standIn(0.3)]]);
  const geometry = new HitboxOverlay();
  const largest = { vertices: 0, instances: 0, ribbon: 0, repeated: 0, models: 0, built: 0 };
  for (let tick = 1; tick <= frames; tick += 1) {
    const skeletons = Array.from({ length: fighters }, (_, index) => cuttingFighter(index, tick));
    drawer.update(skeletons, 1, tick, tick / 60);
    largest.vertices = Math.max(largest.vertices, geometry.combat(skeletons, null));
    const { instances, ribbon } = drawer.drawn;
    drawer.update(skeletons, 1, tick, tick / 60);
    largest.instances = Math.max(largest.instances, instances);
    largest.ribbon = Math.max(largest.ribbon, ribbon);
    largest.repeated = Math.max(largest.repeated, drawer.drawn.ribbon - ribbon);
    for (let frame = 0; frame < 2; frame += 1) {
      modelled.update(Array.from({ length: fighters }, (_, index) => cuttingFighter(index, tick, true)), 1, tick, tick / 60);
      largest.models = Math.max(largest.models, modelled.models.placed);
      if (tick > 1 || frame > 0) { largest.built = Math.max(largest.built, modelled.models.built); }
    }
  }
  return largest;
}
