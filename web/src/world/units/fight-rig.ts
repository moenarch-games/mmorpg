import * as THREE from "three";
import type { FightParts } from "../../generated/mmorpg-wasm/mmorpg_wasm.js";

/** sim-fight BONE_PARTS order. Only the two endpoints of each segment are pose inputs. */
export type FightLines = FightParts["capsules"];
type Socket = { matrix: THREE.Matrix4 };
const names = ["pelvis", "spine_01", "neck_01", "Head",
  "upperarm_r", "lowerarm_r", "hand_r", "upperarm_l", "lowerarm_l", "hand_l",
  "thigh_r", "calf_r", "foot_r", "thigh_l", "calf_l", "foot_l"] as const;
type Name = typeof names[number];
type Joint = { node: THREE.Object3D; rest: THREE.Quaternion; point: THREE.Vector3 };

/** A dressed Ranger in its bind pose. Keep its authored skin and offsets. Moving the joints
 * also poses the face, hair and clothes that already follow them. No clip mixer runs here. */
export class FightRig {
  readonly #joint: Record<Name, Joint>;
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
  readonly #hips = new THREE.Quaternion();

  static bind(model: THREE.Object3D, sockets?: ReadonlyMap<string, Socket>): FightRig | null {
    model.updateWorldMatrix(true, true);
    const joints = {} as Record<Name, Joint>;
    for (const name of names) {
      const node = model.getObjectByName(name);
      if (!node?.parent) return null;
      joints[name] = { node, rest: node.getWorldQuaternion(new THREE.Quaternion()), point: node.getWorldPosition(new THREE.Vector3()) };
    }
    const grips = ["hand_r.weapon", "hand_l.weapon"].map((key) => {
      const socket = sockets?.get(key);
      return socket ? new THREE.Vector3().setFromMatrixPosition(socket.matrix) : new THREE.Vector3();
    });
    return new FightRig(joints, grips);
  }

  private constructor(joints: Record<Name, Joint>, grips: THREE.Vector3[]) {
    this.#joint = joints;
    this.#grips = grips;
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
    const z = this.#z.crossVectors(x, y).normalize();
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

  pose(lines: FightLines): void {
    this.#basis(lines, 6, 8, this.#hips);
    this.#basis(lines, 2, 4, this.#chest);
    this.#place(this.#joint.pelvis, this.#hips, this.#a.fromArray(lines[1]!));
    this.#place(this.#joint.spine_01, this.#chest);
    const head = lines[0]!;
    this.#turn.setFromUnitVectors(this.#y.set(0, 1, 0).applyQuaternion(this.#chest),
      this.#b.fromArray(head, 3).sub(this.#a.fromArray(head)).normalize()).multiply(this.#chest);
    this.#place(this.#joint.neck_01, this.#turn);
    this.#place(this.#joint.Head, this.#turn, this.#a.fromArray(head));
    this.#limb("upperarm_r", "lowerarm_r", "hand_r", lines, 2, this.#grips[0]);
    this.#limb("upperarm_l", "lowerarm_l", "hand_l", lines, 4, this.#grips[1]);
    this.#limb("thigh_r", "calf_r", "foot_r", lines, 6);
    this.#limb("thigh_l", "calf_l", "foot_l", lines, 8);
  }
}
