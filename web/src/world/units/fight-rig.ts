import * as THREE from "three";
import type { FightParts } from "../../generated/mmorpg-wasm/mmorpg_wasm.js";

/** sim-fight BONE_PARTS order. Only the two endpoints of each segment are pose inputs. */
export type FightLines = FightParts["capsules"];
type Socket = { matrix: THREE.Matrix4 };
const spine = ["spine_01", "spine_02", "spine_03"] as const;
export const fightJoints = ["pelvis", ...spine, "neck_01", "Head",
  "upperarm_r", "lowerarm_r", "hand_r", "upperarm_l", "lowerarm_l", "hand_l",
  "thigh_r", "calf_r", "foot_r", "thigh_l", "calf_l", "foot_l"] as const;
type Name = typeof fightJoints[number];
type Joint = { node: THREE.Object3D; localTurn: THREE.Quaternion; rest: THREE.Quaternion; point: THREE.Vector3; local: THREE.Vector3 };

/** A dressed Ranger in its bind pose. Keep its authored skin and offsets. Moving the joints
 * also poses the face, hair and clothes that already follow them. Between strikes the presentation mixer can drive the same joints. */
export class FightRig {
  readonly #joint: Record<Name, Joint>;
  readonly #spineOffsets: THREE.Vector3[];
  readonly #socketInverse: THREE.Quaternion[];
  readonly #grips: THREE.Vector3[];
  readonly #a = new THREE.Vector3();
  readonly #b = new THREE.Vector3();
  readonly #x = new THREE.Vector3();
  readonly #y = new THREE.Vector3();
  readonly #z = new THREE.Vector3();
  readonly #frame = new THREE.Matrix4();
  readonly #linear = new THREE.Matrix3();
  readonly #turn = new THREE.Quaternion();
  readonly #parent = new THREE.Quaternion();
  readonly #chest = new THREE.Quaternion();
  readonly #neck = new THREE.Quaternion();
  readonly #gaze = new THREE.Quaternion();
  readonly #hips = new THREE.Quaternion();

  static bind(model: THREE.Object3D, sockets?: ReadonlyMap<string, Socket>): FightRig | null {
    model.updateWorldMatrix(true, true);
    const joints = {} as Record<Name, Joint>;
    for (const name of fightJoints) {
      const node = model.getObjectByName(name);
      if (!node?.parent) return null;
      joints[name] = { node, localTurn: node.quaternion.clone(), local: node.position.clone(), rest: node.getWorldQuaternion(new THREE.Quaternion()), point: node.getWorldPosition(new THREE.Vector3()) };
    }
    const grips = ["hand_r.weapon", "hand_l.weapon"].map((key) => {
      const socket = sockets?.get(key);
      return socket ? new THREE.Vector3().setFromMatrixPosition(socket.matrix) : new THREE.Vector3();
    });
    const socketInverse = (["hand_r", "hand_l"] as const).map((name, i) => {
      const socket = sockets?.get(name + (i ? ".shield" : ".weapon"));
      const orientation = new THREE.Quaternion();
      socket?.matrix.decompose(new THREE.Vector3(), orientation, new THREE.Vector3());
      return orientation.premultiply(joints[name].rest).invert();
    });
    return new FightRig(joints, grips, socketInverse);
  }

  private constructor(joints: Record<Name, Joint>, grips: THREE.Vector3[], socketInverse: THREE.Quaternion[]) {
    this.#socketInverse = socketInverse;
    this.#joint = joints;
    this.#grips = grips;
    const scale = joints.pelvis.node.getWorldScale(this.#x).y;
    this.#spineOffsets = spine.map((name) => joints[name].point.clone().sub(joints.pelvis.point).divideScalar(scale));
  }

  /** Convert a world-space rotation from rest and an optional joint anchor to parent space. */
  #place(joint: Joint, rotation: THREE.Quaternion, anchor?: THREE.Vector3): void {
    const { node, rest } = joint;
    const parent = node.parent!;
    parent.getWorldQuaternion(this.#parent);
    node.quaternion.copy(this.#parent.invert()).multiply(rotation).multiply(rest);
    if (anchor) node.position.copy(parent.worldToLocal(anchor));
    node.updateMatrix();
  }

  #basis(lines: FightLines, right: number, left: number, rotation: THREE.Quaternion): void {
    const x = this.#x.fromArray(lines[left]!).sub(this.#a.fromArray(lines[right]!)).normalize();
    const y = this.#y.fromArray(lines[1]!, 3).sub(this.#a.fromArray(lines[1]!)).normalize();
    // A lean is not a step. Keep the soles level through a lunge, fading back
    // to the body frame as the fighter rolls through horizontal and upside down.
    if (rotation === this.#hips) y.lerp(this.#b.set(0, 1, 0), THREE.MathUtils.smoothstep(y.y, 0, 0.6));
    const z = this.#z.crossVectors(x, y).normalize();
    if (!z.lengthSq()) {
      rotation.identity();
      return;
    }
    rotation.setFromRotationMatrix(this.#frame.makeBasis(x, y.crossVectors(z, x), z));
  }

  #limb(start: Name, middle: Name, end: Name, lines: FightLines, index: number, grip?: THREE.Vector3): void {
    const upper = this.#joint[start], lower = this.#joint[middle], tip = this.#joint[end];
    const base = grip ? this.#chest : this.#hips;
    this.#aim(upper, lower, lines[index]!, base);
    this.#aim(lower, tip, lines[index + 1]!, base);
    const target = this.#a.fromArray(lines[index + 1]!, 3);
    if (grip) {
      // The line ends at the palm. Translate the wrist by the model's actual socket offset.
      this.#place(tip, this.#turn);
      tip.node.updateWorldMatrix(true, false);
      target.sub(this.#b.copy(grip).applyMatrix3(this.#linear.setFromMatrix4(tip.node.matrixWorld)));
    }
    this.#place(tip, grip ? this.#turn : this.#hips, target);
  }

  #aim(joint: Joint, child: Joint, line: number[], base: THREE.Quaternion): void {
    const rest = this.#x.subVectors(child.point, joint.point).normalize().applyQuaternion(base);
    const start = this.#a.fromArray(line);
    const direction = this.#b.fromArray(line, 3).sub(start).normalize();
    this.#turn.setFromUnitVectors(rest, direction).multiply(base);
    this.#place(joint, this.#turn, start);
  }

  // Positions alone lose wrist roll. The baked pose carries each joint's rotation
  // from rest, except the hands which carry absolute socket orientations.
  #sample(lines: FightLines, turns: readonly number[]): void {
    this.#hips.setFromAxisAngle(this.#y.set(0, 1, 0), Math.atan2(turns[0]!, turns[1]!));
    for (let i = 0; i < fightJoints.length; i++) {
      const joint = this.#joint[fightJoints[i]!];
      this.#turn.fromArray(turns, 2 + i * 4).premultiply(this.#hips);
      if (i < 6) {
        if (i >= 1 && i <= 3) joint.node.position.copy(joint.local);
        this.#place(joint, this.#turn, i === 0 ? this.#a.fromArray(lines[1]!) : i === 5 ? this.#a.fromArray(lines[0]!) : undefined);
        continue;
      }
      const limb = Math.floor((i - 6) / 3), part = (i - 6) % 3;
      const line = lines[2 + limb * 2 + Math.min(part, 1)]!;
      const target = this.#a.fromArray(line, part === 2 ? 3 : 0);
      if (part === 2 && limb < 2) {
        this.#turn.multiply(this.#socketInverse[limb]!);
        this.#place(joint, this.#turn);
        joint.node.updateWorldMatrix(true, false);
        target.sub(this.#b.copy(this.#grips[limb]!).applyMatrix3(this.#linear.setFromMatrix4(joint.node.matrixWorld)));
      }
      this.#place(joint, this.#turn, target);
    }
  }

  /** A combat pose changes even translations that an authored clip may leave unkeyed. */
  reset(): void {
    for (const name of fightJoints) {
      const joint = this.#joint[name];
      joint.node.position.copy(joint.local);
      joint.node.quaternion.copy(joint.localTurn);
      joint.node.updateMatrix();
    }
  }

  #arms(lines: FightLines): void {
    this.#limb("upperarm_r", "lowerarm_r", "hand_r", lines, 2, this.#grips[0]);
    this.#limb("upperarm_l", "lowerarm_l", "hand_l", lines, 4, this.#grips[1]);
  }

  /** Keep the clip's gait, torso and head while the arms meet the equipped items. */
  grip(lines: FightLines): void {
    this.#basis(lines, 2, 4, this.#chest);
    this.#arms(lines);
  }

  pose(lines: FightLines, turns?: readonly number[]): void {
    if (turns) return this.#sample(lines, turns);
    this.#basis(lines, 6, 8, this.#hips);
    this.#basis(lines, 2, 4, this.#chest);
    this.#place(this.#joint.pelvis, this.#hips, this.#a.fromArray(lines[1]!));
    // Keep the bind offsets along the combat torso, but share the turn over
    // the back. The top joint carries the full shoulder frame into both arms.
    const scale = this.#joint.pelvis.node.getWorldScale(this.#x).y;
    for (let i = 0; i < spine.length; i++) {
      const joint = this.#joint[spine[i]!];
      const offset = this.#a.copy(this.#spineOffsets[i]!).applyQuaternion(this.#chest);
      const anchor = this.#b.fromArray(lines[1]!).add(offset.multiplyScalar(scale));
      this.#place(joint, this.#turn.slerpQuaternions(this.#hips, this.#chest, (i + 1) / spine.length), anchor);
    }

    // Both frames point up the exact head line. Blending between them changes
    // only the gaze around that axis, so the nod survives a deep shoulder turn.
    const head = lines[0]!;
    const axis = this.#b.fromArray(head, 3).sub(this.#a.fromArray(head)).normalize();
    this.#turn.setFromUnitVectors(this.#y.set(0, 1, 0).applyQuaternion(this.#chest), axis).multiply(this.#chest);
    this.#gaze.setFromUnitVectors(this.#y.set(0, 1, 0).applyQuaternion(this.#hips), axis).multiply(this.#hips);
    this.#place(this.#joint.neck_01, this.#neck.slerpQuaternions(this.#turn, this.#gaze, 0.4));
    this.#place(this.#joint.Head, this.#turn.slerp(this.#gaze, 0.8), this.#a.fromArray(head));
    this.#arms(lines);
    this.#limb("thigh_r", "calf_r", "foot_r", lines, 6);
    this.#limb("thigh_l", "calf_l", "foot_l", lines, 8);
  }
}
