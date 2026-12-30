import { expect, test } from "bun:test";
import { existsSync, readFileSync } from "node:fs";
import * as THREE from "three";
import { GLTFLoader } from "three/examples/jsm/loaders/GLTFLoader.js";
import { wasm } from "../src/wasm";
import { encodeCommand } from "../src/command-wire";
import { carryStandIns, mixerPosable, QuaterniusUnits } from "../src/world/units/quaternius-units";
import { sandboxHost } from "../src/world/sandbox";
import { swordDuel } from "../src/world/sandbox-panel";
import { CLIPS, request } from "./support/work/unit-pose";

const viewer = { headwear: "none" as const, hair: { style: "bald" as const, color: "brown" as const }, face: {} };

/** The angle between two rotations by its sine: `angleTo`'s arccosine turns 32-bit rounding near zero into 1e-4. */
const turned = (a: THREE.Quaternion, b: THREE.Quaternion) => {
  const { x, y, z } = b.clone().invert().multiply(a);
  return 2 * Math.asin(Math.min(Math.hypot(x, y, z), 1));
};

for (const figure of ["humanoid.ranger.male", "humanoid.body.female"]) {
  test(`${figure} follows the joint lines, independent of hurt radii`, async () => {
    const file = (suffix: string) => new URL(`../public/characters/${figure}/${figure}.default.${suffix}`, import.meta.url);
    if (!existsSync(file("gltf")) && process.env.MMORPG_ALLOW_MISSING_BUNDLES === "1") {
      console.info(`SKIPPED: ${figure} is not fetched`);
      return;
    }
    // Read the shipped hierarchy and bind transforms, omitting mesh buffers and textures.
    const { nodes, scenes, scene, asset } = JSON.parse(readFileSync(file("gltf"), "utf8"));
    for (const node of nodes) {
      delete node.mesh;
      delete node.skin;
    }
    const model = (await new GLTFLoader().parseAsync(JSON.stringify({ nodes, scenes, scene, asset }), "")).scene;
    const fromRest = (name: string) => {
      const joint = model.getObjectByName(name)!;
      const inverse = joint.getWorldQuaternion(new THREE.Quaternion()).invert();
      return () => joint.getWorldQuaternion(new THREE.Quaternion()).multiply(inverse);
    };
    const hips = fromRest("pelvis"), lower = fromRest("spine_01"), middle = fromRest("spine_02");
    const chest = fromRest("spine_03"), head = fromRest("Head"), foot = fromRest("foot_r");
    const descriptor = JSON.parse(readFileSync(file("humanoid-sockets.json"), "utf8"));
    carryStandIns(model, descriptor, []);
    const units = new QuaterniusUnits(() => "Idle", [["Ranger", {
      clips: new Map(), floor: 0, height: 1.8, centre: [0, 0], instantiate: () => mixerPosable(model, CLIPS),
    }]]);
    const zone = wasm.LocalZone.forScenario("fresh-cleric", 0n);
    try {
      zone.tick();
      // The mace swings by posed motions; the sword plays a sampled take, below.
      zone.submit(zone.scenarioPlayer!, 100, encodeCommand({ kind: "fight", input: "basic", yaw: 32768, pitch: 0 }));
      let cut = false, woundUp = false;
      const planted = new THREE.Quaternion();
      for (let tick = 0; tick < 24; tick += 1) {
        zone.tick();
        const { parts, swept } = zone.fightSkeletons()!.fighters[0]!;
        cut ||= swept.length > 0;
        const unit = { ...request(1, false, 1), channel: null, fightLines: parts.capsules };
        units.update([unit], viewer);
        expect(units.fitted.has(parts.capsules)).toBe(true);
        if (!tick) planted.copy(foot());
        expect(turned(foot(), planted)).toBeLessThan(1e-5);
        const base = hips();
        if (base.angleTo(chest()) > 0.65) {
          woundUp = true;
          expect(base.angleTo(lower())).toBeGreaterThan(0);
          expect(base.angleTo(lower())).toBeLessThan(base.angleTo(middle()));
          expect(base.angleTo(middle())).toBeLessThan(base.angleTo(chest()));
          expect(base.angleTo(head())).toBeLessThan(base.angleTo(chest()));
        }
        for (const [hand, at] of [["hand_r", parts.hand], ["hand_l", parts.off]] as const) {
          const socket = descriptor.sockets.find((entry: { id: string }) => entry.id === hand + ".weapon");
          const grip = model.getObjectByName(hand)!.localToWorld(new THREE.Vector3().fromArray(socket.translation));
          expect(grip.distanceTo(new THREE.Vector3().fromArray(at))).toBeLessThan(1e-5);
        }
        const joints = ["pelvis", "Head", "lowerarm_l", "hand_r", "calf_r", "foot_l"].map((name) => model.getObjectByName(name)!);
        const snapshot = () => joints.map((node) => {
          node.updateWorldMatrix(true, false);
          return node.matrixWorld.toArray();
        });
        const before = snapshot();
        const wider = structuredClone(parts.capsules);
        for (const line of wider) line[6] *= 3;
        units.update([{ ...unit, fightLines: wider }], viewer);
        expect(snapshot()).toEqual(before);
      }
      expect(woundUp).toBe(true);
      expect(cut).toBe(true);

      // Leave a cut for an ordinary clip, release both hands, then return to combat on the same rig.
      const { parts } = zone.fightSkeletons()!.fighters[0]!;
      const body = { ...request(1, false, 1), channel: null, fightLines: parts.capsules };
      const clip = (time: number) => [{ clip: "Idle", mask: "all" as const, time, weight: 1 }];
      units.update([{ ...body, fightClip: "gripped", layers: clip(0) }], viewer);
      const start = lower();
      units.update([{ ...body, fightClip: "gripped", layers: clip(0.75) }], viewer);
      expect(lower().angleTo(start)).toBeGreaterThan(0.1);
      expect(units.freeHands.has(parts.capsules)).toBe(false);
      units.update([{ ...body, fightClip: "free", layers: clip(0.75) }], viewer);
      expect(units.freeHands.has(parts.capsules)).toBe(true);
      units.update([body], viewer);
      expect(units.freeHands.has(parts.capsules)).toBe(false);
      expect(turned(foot(), planted)).toBeLessThan(1e-5);

      sandboxHost(zone)!.setFight(swordDuel(JSON.parse(wasm.sandboxFightItems()), JSON.parse(wasm.sandboxTemplates())));
      zone.tick();
      zone.submit(zone.scenarioPlayer!, 101, encodeCommand({ kind: "fight", input: "basic", yaw: 32768, pitch: 0 }));
      const socket = descriptor.sockets.find((entry: { id: string }) => entry.id === "hand_r.weapon");
      const hand = model.getObjectByName("hand_r")!;
      for (let tick = 0; tick < 180; tick++) {
        zone.tick();
        const { parts } = zone.fightSkeletons()!.fighters[0]!;
        expect(parts.turns).toHaveLength(74);
        units.update([{ ...request(1, false, 1), channel: null, fightLines: parts.capsules, fightTurns: parts.turns! }], viewer);
        const grip = hand.localToWorld(new THREE.Vector3().fromArray(socket.translation));
        expect(grip.distanceTo(new THREE.Vector3().fromArray(parts.hand))).toBeLessThan(1e-5);
        const axis = new THREE.Vector3(0, 1, 0).applyQuaternion(new THREE.Quaternion().fromArray(socket.rotation))
          .applyQuaternion(hand.getWorldQuaternion(new THREE.Quaternion()));
        // The drawn sample carries the lean after the aim in sixteenths of a degree; the zone strikes by the exact one.
        const halfStep = THREE.MathUtils.degToRad(1 / 32);
        expect(axis.distanceTo(new THREE.Vector3().fromArray(parts.weapon![1]).sub(grip).normalize())).toBeLessThan(halfStep);
      }
    } finally {
      zone.free();
    }
  }, 60_000);
}
