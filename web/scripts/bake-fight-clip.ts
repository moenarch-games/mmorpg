/** Offline only. Run from web with Bun and Quaternius UAL2_Standard.glb as argv[2].
 * Use the original local rotations on the game's bind lengths. The host owns translation
 * along the floor, so export that separately from the body at each 60 Hz simulation tick. */
import { fightJoints as names } from "../src/world/units/fight-rig";
import { createHash } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import * as T from "three";
import { GLTFLoader } from "three/examples/jsm/loaders/GLTFLoader.js";

const source = readFileSync(process.argv[2]!);
if (createHash("sha256").update(source).digest("hex") !== "0815dd05531cae9bc313fc9c0ba81330bc72f8e19ec45f73738e74ddc5796a43") {
  throw Error("Expected the CC0 Quaternius Universal Animation Library 2 Standard GLB");
}
const loader = new GLTFLoader();
const library = await loader.parseAsync(Uint8Array.from(source).buffer, "");
const base = "public/characters/humanoid.ranger.male/humanoid.ranger.male.default.";
const { nodes, scenes, scene, asset } = JSON.parse(readFileSync(base + "gltf", "utf8"));
for (const node of nodes) {
  delete node.mesh;
  delete node.skin;
}
const body = (await loader.parseAsync(JSON.stringify({ nodes, scenes, scene, asset }), "")).scene;
const joint = (name: string) => body.getObjectByName(name)!;
const point = (name: string) => joint(name).getWorldPosition(new T.Vector3());
const rotation = (name: string) => joint(name).getWorldQuaternion(new T.Quaternion());
const { sockets } = JSON.parse(readFileSync(base + "humanoid-sockets.json", "utf8"));
for (const id of ["hand_r.weapon", "hand_l.shield"]) {
  const socket = sockets.find((s: { id: string }) => s.id === id);
  const object = new T.Group();
  object.name = id;
  object.position.fromArray(socket.translation);
  object.quaternion.fromArray(socket.rotation);
  joint(socket.joint).add(object);
}
const inverse = names.map(name => rotation(name).invert());
const frames: number[] = [];
for (const [name, ticks] of [["Sword_Regular_Combo", 180], ["Sword_Regular_A_Rec", 58], ["Sword_Regular_B_Rec", 62]] as const) {
  const clip = library.animations.find(c => c.name === name)!.clone();
  if (Math.round(clip.duration * 60) !== ticks) throw Error(name);
  clip.tracks = clip.tracks.filter(t => /^(root|pelvis)\.position$/.test(t.name) ||
    (t.name.endsWith(".quaternion") && !/^(thumb|index|middle|ring|pinky)_/.test(t.name)));
  const mixer = new T.AnimationMixer(body);
  const action = mixer.clipAction(clip).setLoop(T.LoopOnce, 1).play();
  action.clampWhenFinished = true;
  for (let tick = 0; tick <= ticks; tick++) {
    mixer.setTime(tick / 60);
    const root = point("root");
    frames.push(root.z);
    const head = point("Head"), up = new T.Vector3(0, 1, 0).applyQuaternion(rotation("Head").multiply(inverse[5]!));
    const shoulder = point("upperarm_r").lerp(point("upperarm_l"), 0.5);
    const anchors = [head, head.clone().addScaledVector(up, 0.14), point("pelvis"), shoulder,
      ...["upperarm_r", "lowerarm_r", "hand_r.weapon", "upperarm_l", "lowerarm_l", "hand_l.shield",
        "thigh_r", "calf_r", "foot_r", "thigh_l", "calf_l", "foot_l"].map(point)];
    for (const p of anchors) frames.push(p.x, p.y, p.z - root.z);
    const blade = new T.Vector3(0, 1, 0).applyQuaternion(rotation("hand_r.weapon"));
    const shield = new T.Vector3(0, 0, 1).applyQuaternion(rotation("hand_l.shield"));
    frames.push(...blade.toArray(), ...shield.toArray());
    // Retarget the hands by socket, since each body has its own grip in the bind pose.
    for (const [i, bone] of names.entries()) {
      const turn = bone === "hand_r" ? rotation("hand_r.weapon") : bone === "hand_l"
        ? rotation("hand_l.shield") : rotation(bone).multiply(inverse[i]!);
      frames.push(...turn.toArray());
    }
  }
  mixer.stopAllAction();
}
if (!frames.every(Number.isFinite)) throw Error("Invalid pose");
const bytes = Buffer.alloc(frames.length * 4);
frames.forEach((n, i) => bytes.writeFloatLE(n, i * 4));
writeFileSync("../content/fight/sword-combo.bin", bytes);
