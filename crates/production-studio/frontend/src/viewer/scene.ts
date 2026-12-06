// The 3D review's drawing (#1435): one three.js renderer, two panes (reference and candidate)
// drawn side by side through the same camera, lights and clock, so whatever one pane shows the
// other shows at the same view and time. The candidate's own GLBs play their named clips on their
// own skeletons; the game's shapes come from its geometry export and are only drawn, in the
// review frame (metres, +Y up, facing +Z). three.js and its glTF loader are what the browser
// client and asset-tooling's animation viewer already use.

import * as THREE from "three";
import { OrbitControls } from "three/examples/jsm/controls/OrbitControls.js";
import { MeshoptDecoder } from "three/examples/jsm/libs/meshopt_decoder.module.js";
import { GLTFLoader } from "three/examples/jsm/loaders/GLTFLoader.js";

import { ReviewKtx2Loader, transcoderPath, type TextureReport } from "./textures";

import {
  advance, boxOf, candidateFrame, chooseLod, compareByDesign, compareClips, compareCoincide, gameSequence, ghostPairing, LAYERS,
  presentationScale, sampleAt, toReviewFrame, unplace, union,
  type Box, type CameraView, type CandidateManifest, type Finding, type GeometryExport, type LayerCounts, type LayerId, type Measured, type Overlays,
  type Proxy, type Sample, type Shape, type Subject, type TimelineState, type View,
} from "./review";
import { partLevel } from "./compose";

const COLOUR = Object.fromEntries(LAYERS.map((layer) => [layer.id, new THREE.Color(layer.colour)])) as Record<LayerId, THREE.Color>;

type Level = {
  level: number;
  root: THREE.Object3D;
  mixer: THREE.AnimationMixer;
  clips: Map<string, THREE.AnimationClip>;
  meshes: THREE.Mesh[];
  layers: Record<"wireframe" | "rig" | "sockets" | "candidate-collision" | "game-sockets", THREE.Object3D[]>;
  measured: Measured;
  /** Candidate sockets drawn: `socket.*` nodes, or else the joints `rig.sockets` declares. */
  socketNodes: number;
  socketJoints: number;
  /** Each node's transform as the file stores it: the pose with no clip playing. */
  rest: { node: THREE.Object3D; position: THREE.Vector3; quaternion: THREE.Quaternion; scale: THREE.Vector3 }[];
};

/** `clips`: verified clip-library GLBs whose clips every level plays by joint name, unless it has its own of that name. */
type PaneInput = { candidate: CandidateManifest; levels: { level: number; bytes: ArrayBuffer }[]; label: string; clips?: ArrayBuffer[] };

/** Another part of a look drawn beside the candidate on the shared rig (#1541): its levels play the pane's clip. */
type PartLevel = { level: number; root: THREE.Object3D; mixer: THREE.AnimationMixer; clips: Map<string, THREE.AnimationClip>; meshes: THREE.Mesh[]; rest: Level["rest"] };
type PartModel = { asset: string; label: string; levels: PartLevel[]; shown: number | null };
/** A part's levels to draw: a candidate's GLBs, or a released glTF whose URIs point at verified bytes. */
export type PartInput = { asset: string; label: string; levels: { level: number; source: ArrayBuffer | string }[] };
/** An item tried on a socket (#1541): the joint it rides, its transform in the joint's frame (column-major) and its model. */
export type TryOn = { socket: string; item: string; joint: string; matrix: number[]; model: THREE.Object3D };
/**
 * The revision's reference model drawn as a translucent ghost (#1622), such as the body a garment is worn on. It is posed
 * by the candidate's skeleton: each of its joints takes the local transform of the drawn level's joint of the same name
 * (`pairs`, per level), so it follows every clip, scrub and level switch; joints the candidate lacks keep its rest pose.
 * A socket-attached piece (a hairstyle, a beard) shares no skeleton with it, only the joint it attaches by, as its own
 * root: the ghost then keeps its rest (bind) pose and is placed whole so that its joint of that name coincides with the
 * piece's (`anchors`, per level), which is where the figure's socket puts the piece in the game (#1622).
 * It is never measured, compared or bounded with the candidate.
 */
type GhostPair = [THREE.Object3D, THREE.Object3D];
type Ghost = { root: THREE.Object3D; meshes: THREE.Mesh[]; rest: Level["rest"]; pairs: Map<number, GhostPair[]>; anchors: Map<number, GhostPair>; joints: number };

class Pane {
  readonly scene = new THREE.Scene();
  readonly model = new THREE.Group();
  readonly game = new THREE.Group();
  readonly hemisphere = new THREE.HemisphereLight(0xe8eef5, 0x4a4136, 1.6);
  readonly sun = new THREE.DirectionalLight(0xfff3dc, 2.2);
  levels: Level[] = [];
  shown = 0;
  clip: string | null = null;
  clipTime = 0;
  label = "";
  candidate: CandidateManifest | null = null;
  /** The clips of the verified clip libraries, which the look's other parts play too. */
  libraries: THREE.AnimationClip[] = [];
  parts: PartModel[] = [];
  ghost: Ghost | null = null;

  constructor() {
    this.scene.background = new THREE.Color(0x1c2621);
    // A metre grid out past the farthest LOD distance.
    const ground = new THREE.GridHelper(240, 240, 0x5d6b62, 0x34423a);
    ground.name = "ground";
    this.scene.add(ground, this.hemisphere, this.sun, this.sun.target, this.model, this.game);
  }

  show(level: number) {
    this.shown = level;
    for (const entry of this.levels) { entry.root.visible = entry.level === level; }
    // Each other part draws the same level, or its nearest below (a release has only its one).
    for (const part of this.parts) {
      part.shown = partLevel(part.levels.map((each) => each.level), level);
      for (const entry of part.levels) { entry.root.visible = entry.level === part.shown; }
    }
  }

  current(): Level | null {
    return this.levels.find((entry) => entry.level === this.shown) ?? this.levels[0] ?? null;
  }

  /** Every level plays the same clip at the same time, so switching levels never jumps. */
  pose(clip: string | null, time: number) {
    this.clip = clip;
    this.clipTime = time;
    for (const entry of [...this.levels, ...this.parts.flatMap((part) => part.levels)]) {
      entry.mixer.stopAllAction();
      // A clip moves only the nodes it animates; every other node keeps the file's rest pose.
      toRest(entry);
      const source = clip ? entry.clips.get(clip) : undefined;
      if (source) {
        const action = entry.mixer.clipAction(source);
        action.reset().play();
        const looping = source.duration > 0 ? ((time % source.duration) + source.duration) % source.duration : 0;
        action.time = Math.min(looping, source.duration);
        entry.mixer.update(0);
      }
    }
    if (this.ghost) {
      toRest(this.ghost);
      const level = this.current()?.level ?? this.shown;
      for (const [joint, candidate] of this.ghost.pairs.get(level) ?? []) {
        joint.position.copy(candidate.position);
        joint.quaternion.copy(candidate.quaternion);
        joint.scale.copy(candidate.scale);
      }
      const anchor = this.ghost.anchors.get(level);
      if (anchor) {
        this.scene.updateMatrixWorld(true);
        placeOn(this.ghost.root, anchor[0], anchor[1]);
      }
    }
    this.scene.updateMatrixWorld(true);
  }

  actionTime(): number | null {
    const entry = this.current();
    const source = this.clip ? entry?.clips.get(this.clip) : undefined;
    return source && entry ? entry.mixer.existingAction(source)?.time ?? null : null;
  }
}

function toRest(level: Pick<Level, "rest" | "root">) {
  for (const rest of level.rest) {
    rest.node.position.copy(rest.position);
    rest.node.quaternion.copy(rest.quaternion);
    rest.node.scale.copy(rest.scale);
  }
  level.root.updateMatrixWorld(true);
}

function disposeTree(object: THREE.Object3D) {
  object.traverse((child) => {
    const mesh = child as THREE.Mesh;
    mesh.geometry?.dispose();
    const materials = Array.isArray(mesh.material) ? mesh.material : mesh.material ? [mesh.material] : [];
    for (const material of materials) { material.dispose(); }
  });
}

function line(colour: THREE.Color, transparent = false): THREE.LineBasicMaterial {
  return new THREE.LineBasicMaterial({ color: colour, depthTest: false, transparent, opacity: transparent ? 0.75 : 1 });
}

function solid(colour: THREE.Color, opacity = 0.18): THREE.MeshBasicMaterial {
  return new THREE.MeshBasicMaterial({ color: colour, transparent: true, opacity, depthWrite: false, side: THREE.DoubleSide });
}

/** A shape drawn as translucent fill plus edges, so overlapping layers stay readable. */
function outlined(geometry: THREE.BufferGeometry, colour: THREE.Color, fill = 0.14): THREE.Object3D {
  const group = new THREE.Group();
  const body = new THREE.Mesh(geometry, solid(colour, fill));
  body.renderOrder = 2;
  const edges = new THREE.LineSegments(new THREE.EdgesGeometry(geometry, 25), line(colour));
  edges.renderOrder = 3;
  group.add(body, edges);
  return group;
}

/**
 * The part of a cut still ahead of the blade: thin lines along its grip and tip paths and across each frame, no
 * volume, so it reads as where the weapon will go rather than as a hitbox already there.
 */
function ribbon(frames: { grip: THREE.Vector3; tip: THREE.Vector3 }[], colour: THREE.Color): THREE.Object3D {
  const points: THREE.Vector3[] = [];
  frames.forEach((frame, index) => {
    points.push(frame.grip, frame.tip);
    const previous = frames[index - 1];
    if (previous) { points.push(previous.grip, frame.grip, previous.tip, frame.tip); }
  });
  const lines = new THREE.LineSegments(new THREE.BufferGeometry().setFromPoints(points), line(colour, true));
  lines.renderOrder = 3;
  return lines;
}

function capsule(radius: number, halfSegment: number, colour: THREE.Color): THREE.Object3D {
  return outlined(new THREE.CapsuleGeometry(radius, halfSegment * 2, 6, 16), colour);
}

function proxyObject(proxy: Proxy, colour: THREE.Color): THREE.Object3D | null {
  const g = proxy.geometry;
  let object: THREE.Object3D | null = null;
  if (proxy.shape === "box" && g.halfExtents) {
    object = outlined(new THREE.BoxGeometry(g.halfExtents[0] * 2, g.halfExtents[1] * 2, g.halfExtents[2] * 2), colour);
  } else if (proxy.shape === "capsule" && g.radius !== undefined && g.halfHeight !== undefined) {
    object = capsule(g.radius, g.halfHeight, colour);
  } else if (proxy.shape === "sphere" && g.radius !== undefined) {
    object = outlined(new THREE.SphereGeometry(g.radius, 16, 12), colour);
  }
  if (object) {
    object.position.fromArray(g.center);
    object.name = `proxy:${proxy.id}`;
    object.userData.proxy = proxy.id;
  }
  return object;
}

function marker(colour: THREE.Color, size: number): THREE.Object3D {
  const group = new THREE.Group();
  const dot = new THREE.Mesh(new THREE.OctahedronGeometry(size), new THREE.MeshBasicMaterial({ color: colour, depthTest: false }));
  dot.renderOrder = 4;
  const axes = new THREE.AxesHelper(size * 3);
  (axes.material as THREE.Material).depthTest = false;
  axes.renderOrder = 4;
  group.add(dot, axes);
  return group;
}

/** The world size of one candidate unit at a node: joint-local lengths are metres, whatever the bones' scale. */
function cancelScale(object: THREE.Object3D, parent: THREE.Object3D, wrapper: THREE.Object3D) {
  parent.updateWorldMatrix(true, false);
  const parentScale = new THREE.Vector3();
  parent.matrixWorld.decompose(new THREE.Vector3(), new THREE.Quaternion(), parentScale);
  const wrapperScale = new THREE.Vector3();
  wrapper.matrixWorld.decompose(new THREE.Vector3(), new THREE.Quaternion(), wrapperScale);
  object.scale.set(wrapperScale.x / parentScale.x, wrapperScale.y / parentScale.y, wrapperScale.z / parentScale.z);
  object.position.multiply(object.scale);
}

export type SceneSnapshot = {
  camera: { position: number[]; target: number[]; fov: number; distance: number; kind: string };
  panes: { label: string; lod: number; clip: string | null; time: number | null; actionTime: number | null; visible: Record<string, boolean>; levels: number[] ;
    /** The look's other parts in this pane (#1541): the level drawn and whether any of its meshes is. */
    parts: { asset: string; label: string; level: number | null; drawn: boolean }[];
    /** The candidate's own meshes drawn (its part may be hidden while composed). */
    candidateDrawn: boolean;
    /**
     * The reference model's ghost (#1622): drawn, how many of its joints the drawn level poses, and for a socket-attached
     * piece the joint it is placed by and that joint's world position (the piece's joint of that name is at the same).
     */
    ghost: { drawn: boolean; posed: number; joints: number; anchor: string | null; anchorWorld: number[] | null } | null;
  }[];
  /** Items tried on: socket, item, joint and how many shown levels across both panes carry it. */
  tryOn: { socket: string; item: string; joint: string; shown: number; worldPosition: number[] | null }[];
  timeline: TimelineState;
  overlays: Overlays;
  sample: string | null;
  scale: number;
  /** World boxes in the review frame (metres): the drawn candidate level and each game layer. */
  bounds: Record<string, Box | null>;
  /** KTX2 textures decoded and not decoded (drawn untextured) across both panes. */
  textures: TextureReport;
};

export class ReviewScene {
  readonly renderer: THREE.WebGLRenderer;
  readonly camera = new THREE.PerspectiveCamera(50, 1, 0.05, 2000);
  readonly controls: OrbitControls;
  readonly ktx2: ReviewKtx2Loader;
  readonly panes = [new Pane(), new Pane()];
  view: View;
  exported: GeometryExport | null = null;
  subject: Subject | null = null;
  scale = 1;
  centreY = 0.9;
  sample: Sample | null = null;
  light = { azimuth: 215, elevation: 50, intensity: 1 };
  /** Compose and try-on state (#1541), the same in both panes: viewer state only. */
  primaryAsset = "";
  partsShown: Record<string, boolean> = {};
  hiddenRegions = new Set<string>();
  /** Why the declared reference model could not be drawn as the ghost (#1622), if it could not. */
  ghostProblem: string | null = null;
  private tryOns = new Map<string, { item: string; joint: string; objects: THREE.Object3D[] }>();
  private frame = 0;
  private last = 0;
  private listeners = new Set<() => void>();
  private syncing = false;

  constructor(readonly canvas: HTMLCanvasElement, view: View) {
    this.view = view;
    this.renderer = new THREE.WebGLRenderer({ canvas, antialias: true, preserveDrawingBuffer: true });
    this.renderer.setPixelRatio(Math.min(devicePixelRatio, 2));
    this.renderer.setScissorTest(true);
    this.ktx2 = new ReviewKtx2Loader().setTranscoderPath(transcoderPath()).detectSupport(this.renderer) as ReviewKtx2Loader;
    this.controls = new OrbitControls(this.camera, canvas);
    this.controls.enableDamping = false;
    this.controls.addEventListener("change", () => {
      if (this.syncing) { return; }
      // A drag turns the view into an orbit around the same target.
      const offset = this.camera.position.clone().sub(this.controls.target);
      const spherical = new THREE.Spherical().setFromVector3(offset);
      this.view = {
        ...this.view,
        camera: {
          ...this.view.camera,
          kind: "orbit",
          distance: spherical.radius,
          azimuth: THREE.MathUtils.radToDeg(spherical.theta),
          elevation: 90 - THREE.MathUtils.radToDeg(spherical.phi),
        },
      };
      this.notify();
    });
    this.applyLight();
    this.loop = this.loop.bind(this);
    this.frame = requestAnimationFrame(this.loop);
  }

  subscribe(listener: () => void): () => void {
    this.listeners.add(listener);
    return () => { this.listeners.delete(listener); };
  }

  private notify() { for (const listener of this.listeners) { listener(); } }

  dispose() {
    cancelAnimationFrame(this.frame);
    this.controls.dispose();
    this.ktx2.dispose();
    for (const pane of this.panes) {
      for (const level of [...pane.levels, ...pane.parts.flatMap((part) => part.levels)]) { disposeTree(level.root); }
      if (pane.ghost) { disposeTree(pane.ghost.root); }
      disposeTree(pane.game);
    }
    this.renderer.dispose();
  }

  /** Parses each level's GLB into a pane, normalized into the review frame. */
  async load(index: number, input: PaneInput): Promise<void> {
    const pane = this.panes[index];
    for (const level of pane.levels) { pane.model.remove(level.root); disposeTree(level.root); }
    pane.levels = [];
    pane.label = input.label;
    pane.candidate = input.candidate;
    this.primaryAsset = input.candidate.logicalAssetId;
    const frame = candidateFrame(input.candidate);
    pane.model.scale.setScalar(frame.metresPerUnit);
    pane.model.rotation.set(frame.zUp ? -Math.PI / 2 : 0, 0, 0);
    const loader = new GLTFLoader().setMeshoptDecoder(MeshoptDecoder).setKTX2Loader(this.ktx2);
    const libraries: THREE.AnimationClip[] = [];
    for (const bytes of input.clips ?? []) { libraries.push(...(await loader.parseAsync(bytes, "")).animations); }
    pane.libraries = libraries;
    for (const { level, bytes } of input.levels) {
      const gltf = await loader.parseAsync(bytes, "");
      const root = gltf.scene;
      root.name = `lod${level}`;
      const mixer = new THREE.AnimationMixer(root);
      const clips = new Map([...libraries, ...gltf.animations].map((clip) => [clip.name, clip]));
      const meshes: THREE.Mesh[] = [];
      root.traverse((object) => { if ((object as THREE.Mesh).isMesh) { meshes.push(object as THREE.Mesh); } });
      pane.model.add(root);
      const bones = new Set<THREE.Bone>();
      let triangles = 0;
      let vertices = 0;
      const materials = new Set<string>();
      for (const mesh of meshes) {
        const position = mesh.geometry.getAttribute("position");
        vertices += position.count;
        triangles += (mesh.geometry.index?.count ?? position.count) / 3;
        for (const material of Array.isArray(mesh.material) ? mesh.material : [mesh.material]) { materials.add(material.name); }
        if ((mesh as THREE.SkinnedMesh).isSkinnedMesh) { for (const bone of (mesh as THREE.SkinnedMesh).skeleton.bones) { bones.add(bone); } }
        mesh.frustumCulled = false;
      }
      this.panes[index].levels.push({
        level,
        root,
        mixer,
        clips,
        meshes,
        layers: { wireframe: [], rig: [], sockets: [], "candidate-collision": [], "game-sockets": [] },
        measured: { level, triangles, vertices, materials: [...materials].sort(), bones: bones.size },
        socketNodes: 0,
        socketJoints: 0,
        rest: captureRest(root),
      });
    }
    pane.levels.sort((a, b) => a.level - b.level);
    this.normalizeScale();
    for (const level of pane.levels) { this.decorate(pane, level); }
    pane.show(pane.levels[0]?.level ?? 0);
    this.update();
  }

  /** The clients scale a figure to its collision height; props are drawn at their own size. */
  private normalizeScale() {
    const height = this.sample?.presentation?.heightMetres ?? this.subject?.samples?.[0]?.presentation?.heightMetres;
    for (const pane of this.panes) {
      const first = pane.levels[0];
      if (!first) { continue; }
      const metres = candidateFrame(pane.candidate!).metresPerUnit;
      pane.model.scale.setScalar(metres);
      pane.model.updateMatrixWorld(true);
      for (const entry of pane.levels) { entry.mixer.stopAllAction(); }
      toRest(first);
      const bind = new THREE.Box3().setFromObject(first.root, true);
      const stature = bind.max.y - bind.min.y;
      const factor = this.subject?.kind === "humanoid" ? presentationScale(height, stature) : 1;
      if (pane === this.panes[1]) {
        this.scale = factor;
        // A figure pivots where the game camera does: above its body centre (the standing box's;
        // a posture trims only the movement capsule, #1605).
        const body = this.sample?.simulation.movementCollider;
        this.centreY = this.subject?.kind === "humanoid" && body && this.sample
          ? (this.sample.simulation.centreUnits[1] - this.sample.simulation.feetUnits[1]) / this.units()
          : (bind.max.y - bind.min.y) * factor / 2 + bind.min.y * factor;
      }
      pane.model.scale.setScalar(metres * factor);
      pane.model.updateMatrixWorld(true);
    }
  }

  /** The candidate-side overlays, attached to the level's own nodes so they follow its pose. */
  private decorate(pane: Pane, level: Level) {
    const wire = new THREE.MeshBasicMaterial({ color: COLOUR.wireframe, wireframe: true, transparent: true, opacity: 0.55, depthTest: true });
    for (const mesh of level.meshes) {
      const copy = mesh.clone() as THREE.Mesh;
      copy.material = wire;
      copy.name = `wire:${mesh.name}`;
      copy.renderOrder = 1;
      mesh.parent!.add(copy);
      level.layers.wireframe.push(copy);
    }
    const skinned = level.meshes.find((mesh) => (mesh as THREE.SkinnedMesh).isSkinnedMesh) as THREE.SkinnedMesh | undefined;
    if (skinned) {
      const helper = new THREE.SkeletonHelper(skinned.skeleton.bones[0].parent ?? skinned.skeleton.bones[0]);
      helper.material = line(COLOUR.rig);
      helper.renderOrder = 5;
      pane.scene.add(helper);
      helper.userData.level = level.level;
      level.layers.rig.push(helper);
    }
    pane.model.updateMatrixWorld(true);
    level.root.traverse((object) => {
      if (gltfName(object).startsWith("socket.")) {
        const dot = marker(COLOUR.sockets, 0.025);
        dot.name = `candidate-socket:${gltfName(object)}`;
        object.add(dot);
        cancelScale(dot, object, pane.model);
        level.layers.sockets.push(dot);
        level.socketNodes++;
      }
    });
    // A candidate whose sockets live on its rig (asset-tooling's dressed Ranger, #1536) declares the joints they attach
    // to (`rig.sockets`) and carries no socket nodes: mark those joints, so its declared sockets are seen where they are.
    if (level.socketNodes === 0) {
      for (const name of pane.candidate?.rig?.sockets ?? []) {
        const joint = byName(level.root, name);
        if (!joint) { continue; }
        const dot = marker(COLOUR.sockets, 0.025);
        dot.name = `candidate-socket-joint:${name}`;
        joint.add(dot);
        cancelScale(dot, joint, pane.model);
        level.layers.sockets.push(dot);
        level.socketJoints++;
      }
    }
    for (const proxy of pane.candidate?.collision?.proxies ?? []) {
      const object = proxyObject(proxy, COLOUR["candidate-collision"]);
      if (!object) { continue; }
      const target = proxy.space === "joint-local" || proxy.space === "part-local" ? byName(level.root, proxy.target) : level.root;
      if (!target) { continue; }
      target.add(object);
      if (proxy.space !== "asset-local") { cancelScale(object, target, pane.model); }
      level.layers["candidate-collision"].push(object);
    }
    for (const socket of this.subject?.presentation?.bundle?.sockets ?? []) {
      const joint = byName(level.root, socket.joint);
      if (!joint) { continue; }
      const place = new THREE.Group();
      place.name = `game-socket:${socket.id}`;
      place.position.fromArray(socket.translation);
      place.quaternion.fromArray(socket.rotation);
      place.add(marker(COLOUR["game-sockets"], 0.02));
      joint.add(place);
      level.layers["game-sockets"].push(place);
    }
  }

  /** The game's geometry export and the subject the candidate is reviewed against. */
  setGame(exported: GeometryExport | null, subject: Subject | null) {
    this.exported = exported;
    this.subject = subject;
    this.view.camera.fov = exported?.camera.fieldOfViewDegrees ?? this.view.camera.fov;
    this.sample = subject?.samples?.[0] ?? null;
    this.rebuildGame();
  }

  private units(): number { return this.exported?.frame.unitsPerMetre ?? 100; }

  private shapeObject(shape: Shape, feet: readonly number[], facing: number, colour: THREE.Color): THREE.Object3D {
    const u = this.units();
    if (shape.shape === "capsules") {
      // The head, torso and limb capsules the zone tests every attack against (#1539).
      const group = new THREE.Group();
      for (const volume of shape.volumes) {
        const [a, b] = volume.endsUnits.map((end) => new THREE.Vector3(...toReviewFrame(u, end, feet, facing)));
        const axis = new THREE.Vector3().subVectors(b, a);
        const object = capsule(volume.radiusUnits / u, axis.length() / 2, colour);
        object.position.copy(a).add(b).multiplyScalar(0.5);
        if (axis.lengthSq() > 1e-12) { object.quaternion.setFromUnitVectors(new THREE.Vector3(0, 1, 0), axis.normalize()); }
        group.add(object);
      }
      return group;
    }
    const centre = toReviewFrame(u, shape.centreUnits, feet, facing);
    const object = shape.shape === "capsule"
      ? capsule(shape.radiusUnits / u, shape.halfSegmentUnits / u, colour)
      // An axis-aligned box stays axis-aligned in the world; turned back by the facing it would
      // turn, so it is drawn about the facing exactly as the zone tests it.
      : outlined(new THREE.BoxGeometry(shape.halfExtentsUnits[0] * 2 / u, shape.halfExtentsUnits[1] * 2 / u, shape.halfExtentsUnits[2] * 2 / u), colour);
    if (shape.shape === "aabb") { object.rotation.y = -facing; }
    object.position.fromArray(centre);
    return object;
  }

  /** The game layers at the current sample, drawn the same in both panes. */
  private rebuildGame() {
    for (const pane of this.panes) {
      disposeTree(pane.game);
      pane.game.clear();
      const groups = Object.fromEntries((["game-proxy", "game-collision", "combat"] as const).map((id) => {
        const group = new THREE.Group();
        group.name = id;
        pane.game.add(group);
        return [id, group];
      })) as Record<"game-proxy" | "game-collision" | "combat", THREE.Group>;
      const subject = this.subject;
      const u = this.units();
      if (subject?.kind === "prop") {
        for (const part of subject.authoredProxy?.parts ?? []) {
          groups["game-proxy"].add(outlined(triangleGeometry(part.verticesUnits.map((v) => [v[0] / u, v[1] / u, v[2] / u]), part.triangles), COLOUR["game-proxy"], 0.1));
        }
        const sim = subject.simulation;
        if (sim?.verticesUnits && sim.triangles && sim.placement) {
          const position = sim.positionUnits ?? sim.placement.originUnits;
          const vertices = sim.verticesUnits.map((v) => unplace(u, [v[0] + position[0], v[1] + position[1], v[2] + position[2]], sim.placement!.originUnits, sim.placement!.yawRadians));
          groups["game-collision"].add(outlined(triangleGeometry(vertices, sim.triangles), COLOUR["game-collision"], 0.08));
        }
      } else if (this.sample) {
        const s = this.sample.simulation;
        groups["game-collision"].add(this.shapeObject(s.movementCollider, s.feetUnits, s.facingRadians, COLOUR["game-collision"]));
        groups.combat.add(this.shapeObject(s.hurtVolume, s.feetUnits, s.facingRadians, COLOUR.combat));
        if (s.strike) { groups.combat.add(this.strikeObject(s.strike, s.feetUnits, s.facingRadians)); }
      }
      this.applyOverlays(pane);
    }
  }

  private strikeObject(strike: NonNullable<Sample["simulation"]["strike"]>, feet: readonly number[], facing: number): THREE.Object3D {
    const u = this.units();
    const group = new THREE.Group();
    group.name = "strike";
    const segments = strike.slash?.segmentsUnits ?? [];
    if (segments.length === 0) {
      // The sector a jumping strike slams: reach, half width about the facing, band of heights. A basic strike's
      // sector only broad-phases its slash, so it is not drawn as what it hits (#1603).
      const apex = toReviewFrame(u, strike.apexFeetUnits, feet, facing);
      const sector = new THREE.CylinderGeometry(strike.reachUnits / u, strike.reachUnits / u, (strike.bandUnits[1] - strike.bandUnits[0]) / u, 24, 1, false,
        strike.facingRadians - facing - strike.halfWidthRadians, strike.halfWidthRadians * 2);
      const wedge = outlined(sector, COLOUR.combat, 0.06);
      wedge.position.set(apex[0], apex[1] + (strike.bandUnits[0] + strike.bandUnits[1]) / 2 / u, apex[2]);
      group.add(wedge);
      return group;
    }
    // The slash the hit test sweeps: capsules of its radius along the traced segments. While it winds up, the frames the
    // blade has passed are solid and the rest of the cut thin lines, so it follows the drawn weapon (#1603); at the contact the
    // whole cut it tests is magenta, the follow-through past the contact frame fainter.
    const contact = strike.ticksToContact === 0;
    const slash = strike.slash!;
    const swept = slash.sweptSegments ?? segments.length;
    const contactSegment = slash.contactSegment ?? segments.length - 1;
    const magenta = new THREE.Color(0xff4fd8);
    const frames = segments.map(([a, b]) => ({
      grip: new THREE.Vector3(...toReviewFrame(u, a, feet, facing)),
      tip: new THREE.Vector3(...toReviewFrame(u, b, feet, facing)),
    }));
    frames.forEach(({ grip: p, tip: q }, index) => {
      if (!contact && index >= swept) { return; }
      const geometry = new THREE.CapsuleGeometry(slash.radiusUnits / u, p.distanceTo(q), 6, 16);
      const piece = contact ? outlined(geometry, magenta, index > contactSegment ? 0.05 : 0.14) : outlined(geometry, COLOUR.combat);
      piece.name = contact ? "slash-contact" : "slash-swept";
      piece.position.copy(p).add(q).multiplyScalar(0.5);
      piece.quaternion.setFromUnitVectors(new THREE.Vector3(0, 1, 0), q.clone().sub(p).normalize());
      group.add(piece);
    });
    if (!contact && swept < frames.length) {
      const ahead = ribbon(frames.slice(Math.max(swept - 1, 0)), COLOUR.combat);
      ahead.name = "slash-ahead";
      group.add(ahead);
    }
    return group;
  }

  setView(view: View) {
    const sampleChanged = view.sampleId !== this.view.sampleId;
    this.view = view;
    if (sampleChanged) { this.syncSample(); }
    this.update();
  }

  setLight(light: { azimuth: number; elevation: number; intensity: number }) {
    this.light = light;
    this.applyLight();
  }

  private applyLight() {
    const a = THREE.MathUtils.degToRad(this.light.azimuth);
    const e = THREE.MathUtils.degToRad(this.light.elevation);
    for (const pane of this.panes) {
      pane.sun.position.set(Math.sin(a) * Math.cos(e) * 20, Math.sin(e) * 20, Math.cos(a) * Math.cos(e) * 20);
      pane.sun.intensity = 2.2 * this.light.intensity;
      pane.hemisphere.intensity = 1.6 * this.light.intensity;
    }
  }

  private syncSample() {
    if (!this.subject) { return; }
    let next: Sample | null;
    if (this.view.timeline.mode === "game") {
      next = sampleAt(gameSequence(this.subject, this.view.timeline.state ?? ""), this.view.timeline.time)?.sample ?? null;
    } else {
      // A candidate clip: the game's shapes at the first sample whose presenter plays that clip, else at rest (the first
      // sample), never a stale sample of another state (#1536).
      const samples = this.subject.samples ?? [];
      next = samples.find((sample) => this.view.timeline.clip && sample.presentation?.lower.clip === this.view.timeline.clip) ?? samples[0] ?? null;
    }
    if (next && next.id !== this.sample?.id) {
      this.sample = next;
      this.rebuildGame();
    }
  }

  /** The camera of the review: the game's orbit rig behind the subject, or a free orbit. */
  private placeCamera() {
    const c = this.view.camera;
    this.camera.fov = c.fov;
    const target = new THREE.Vector3(0, this.centreY, 0);
    if (c.kind === "game" && this.exported) {
      const cam = this.exported.camera;
      // OrbitCamera: behind the facing (+Z), pivoting above the body centre, shoulder to the right (−X).
      const pivot = this.subject?.kind === "humanoid" ? this.centreY + cam.pivotHeightMetres : this.centreY;
      target.set(this.subject?.kind === "humanoid" ? -cam.shoulderOffsetMetres : 0, pivot, 0);
      const pitch = cam.restingPitchRadians;
      this.camera.position.set(target.x, target.y + Math.sin(pitch) * c.distance, target.z - Math.cos(pitch) * c.distance);
    } else {
      const theta = THREE.MathUtils.degToRad(c.azimuth);
      const phi = THREE.MathUtils.degToRad(90 - c.elevation);
      this.camera.position.copy(target).add(new THREE.Vector3().setFromSphericalCoords(c.distance, phi, theta));
    }
    this.syncing = true;
    this.controls.target.copy(target);
    this.camera.lookAt(target);
    this.controls.update();
    this.syncing = false;
    this.camera.updateProjectionMatrix();
  }

  /** The level each pane draws now: forced, or chosen by the camera's distance. */
  lodFor(pane: Pane): number {
    const declared = pane.candidate?.lods.map((lod) => ({ level: lod.level, switchDistanceM: lod.switchDistanceM })) ?? [];
    const available = declared.filter((lod) => pane.levels.some((level) => level.level === lod.level));
    const distance = this.camera.position.distanceTo(new THREE.Vector3(0, this.centreY, 0));
    return chooseLod(available, distance, this.view.forcedLod);
  }

  private clipAndTime(): { clip: string | null; time: number } {
    const t = this.view.timeline;
    if (t.mode === "game") {
      const at = sampleAt(gameSequence(this.subject, t.state ?? ""), t.time);
      return { clip: at?.clip ?? null, time: at?.clipTime ?? 0 };
    }
    return { clip: t.clip, time: t.time };
  }

  update() {
    this.placeCamera();
    this.syncSample();
    const { clip, time } = this.clipAndTime();
    this.panes.forEach((pane, index) => {
      // The reference pane shows the source level (LOD0) unless it is another revision.
      const level = index === 0 && pane.label.startsWith("Source") ? 0 : this.lodFor(pane);
      pane.show(level);
      pane.pose(clip, time);
      this.applyOverlays(pane);
    });
    this.view = { ...this.view, lod: this.panes[1].shown, sampleId: this.view.timeline.mode === "game" ? this.sample?.id ?? null : this.view.sampleId };
  }

  private applyOverlays(pane: Pane) {
    const o = this.view.overlays;
    for (const level of pane.levels) {
      const visible = level.level === pane.shown;
      for (const mesh of level.meshes) { mesh.visible = o.mesh && this.partShown(this.primaryAsset) && !this.regionHidden(mesh, level.root); }
      for (const id of ["wireframe", "rig", "sockets", "candidate-collision", "game-sockets"] as const) {
        for (const object of level.layers[id]) { object.visible = visible && o[id]; }
      }
    }
    for (const part of pane.parts) {
      for (const level of part.levels) {
        for (const mesh of level.meshes) { mesh.visible = o.mesh && this.partShown(part.asset) && !this.regionHidden(mesh, level.root); }
      }
    }
    // The ghost is whole whatever the garments drawn hide: seeing the body under them is its purpose.
    if (pane.ghost) { pane.ghost.root.visible = o.ghost; }
    for (const child of pane.game.children) { child.visible = o[child.name as LayerId] ?? true; }
  }

  private loop(now: number) {
    this.frame = requestAnimationFrame(this.loop);
    const dt = this.last ? Math.min((now - this.last) / 1000, 0.1) : 0;
    this.last = now;
    if (this.view.timeline.playing) {
      this.view = { ...this.view, timeline: advance(this.view.timeline, dt) };
      this.update();
      this.notify();
    }
    this.render();
  }

  render() {
    const width = this.canvas.clientWidth;
    const height = this.canvas.clientHeight;
    if (this.canvas.width !== Math.floor(width * this.renderer.getPixelRatio()) || this.canvas.height !== Math.floor(height * this.renderer.getPixelRatio())) {
      this.renderer.setSize(width, height, false);
    }
    const half = Math.floor(width / 2);
    this.camera.aspect = half / Math.max(height, 1);
    this.camera.updateProjectionMatrix();
    this.panes.forEach((pane, index) => {
      this.renderer.setViewport(index * half, 0, half, height);
      this.renderer.setScissor(index * half, 0, half, height);
      this.renderer.render(pane.scene, this.camera);
    });
  }

  // -------------------------------------------------------------------------------------------
  // Comparison at sampled poses: findings only

  /** Compares the candidate's shapes with the game's in the review frame at the sampled poses. */
  compare(): Finding[] {
    const pane = this.panes[1];
    const candidate = pane.candidate;
    if (!candidate || pane.levels.length === 0) { return []; }
    const findings: Finding[] = [];
    const subject = this.subject;
    const u = this.units();
    const saved = { clip: pane.clip, time: pane.clipTime, shown: pane.shown };
    const proxyBoxes = (level: Level): Box[] => level.layers["candidate-collision"].map((object) => worldBox(object.children[0]));
    const meshBox = (level: Level): Box => union(level.meshes.map((mesh) => worldBox(mesh, true)))!;

    if (!subject) {
      findings.push({ status: "unsupported", layer: "game", pose: "—", what: "game geometry", detail: this.exported
        ? `the export has no subject for ${candidate.logicalAssetId}; game layers are not shown`
        : "this revision has no readable game geometry export" });
    } else if (subject.kind === "prop") {
      const level = pane.levels[0];
      pane.pose(null, 0);
      const proxies = union(proxyBoxes(level));
      const authored = union((subject.authoredProxy?.parts ?? []).map((part) => boxOf(part.verticesUnits.map((v) => [v[0] / u, v[1] / u, v[2] / u]))));
      const sim = subject.simulation;
      const placed = sim?.verticesUnits && sim.placement
        ? boxOf(sim.verticesUnits.map((v) => {
          const position = sim.positionUnits ?? sim.placement!.originUnits;
          return unplace(u, [v[0] + position[0], v[1] + position[1], v[2] + position[2]], sim.placement!.originUnits, sim.placement!.yawRadians);
        }))
        : null;
      if (!proxies) {
        findings.push({ status: "unsupported", layer: "candidate-collision", pose: "rest", what: "candidate proxies", detail: candidate.collision?.reason ?? "the candidate declares no proxies the review can draw" });
      } else {
        if (authored) { findings.push(compareCoincide("game-proxy", "rest", "candidate proxies ↔ game authored proxy", proxies, authored)); }
        if (placed) { findings.push(compareCoincide("game-collision", "rest", "candidate proxies ↔ simulated mesh (unplaced)", proxies, placed)); }
      }
      const mesh = meshBox(level);
      if (authored) { findings.push({ ...compareByDesign("game-proxy", "rest", "LOD0 mesh ↔ game authored proxy", mesh, authored, "a proxy simplifies the drawn shape"), status: "info" }); }
      for (const other of pane.levels.slice(1)) {
        findings.push(compareCoincide("mesh", "rest", `LOD${other.level} silhouette ↔ LOD0`, meshBox(other), mesh, 0.03));
      }
    } else {
      const clipDurations = new Map([...pane.levels[0].clips.values()].map((clip) => [clip.name, clip.duration]));
      findings.push(...compareClips(clipDurations, subject.presentation?.bundle?.clips ?? []));
      const contactTick = this.exported?.checks?.contactTick;
      const poses = (subject.samples ?? []).filter((sample, i, all) =>
        sample.tick === contactTick || all.findIndex((other) => other.state === sample.state) === i);
      for (const sample of poses) {
        const label = sample.tick === contactTick ? `${sample.id} (contact)` : sample.id;
        const clip = sample.presentation?.lower.clip ?? null;
        pane.pose(clip, sample.presentation?.lower.time ?? 0);
        const level0 = pane.levels[0];
        const mesh = meshBox(level0);
        const s = sample.simulation;
        const hurt = shapeBox(u, s.hurtVolume, s.feetUnits, s.facingRadians);
        const body = shapeBox(u, s.movementCollider, s.feetUnits, s.facingRadians);
        findings.push(compareByDesign("combat", label, "posed LOD0 mesh ↔ hurt volumes", mesh, hurt, "the zone hits head, torso and limb capsules measured from the clips, a little inside the mesh"));
        const proxies = union(proxyBoxes(level0));
        if (proxies) { findings.push(compareByDesign("game-collision", label, "candidate proxies ↔ movement capsule", proxies, body, "the zone moves one capsule; limb proxies are the candidate's")); }
        for (const other of pane.levels.slice(1)) {
          findings.push(compareCoincide("mesh", label, `LOD${other.level} posed silhouette ↔ LOD0`, meshBox(other), mesh, 0.03));
        }
        for (const socket of level0.layers["game-sockets"]) {
          const id = socket.name.slice("game-socket:".length);
          const own = byName(level0.root, `socket.${id}`);
          if (!own) { continue; }
          const a = own.getWorldPosition(new THREE.Vector3());
          const b = socket.getWorldPosition(new THREE.Vector3());
          const d = a.distanceTo(b);
          findings.push({ status: d <= 0.01 ? "match" : "mismatch", layer: "sockets", pose: label, what: `socket ${id} ↔ game socket`, detail: `${(d * 100).toFixed(1)} cm apart` });
        }
        if (sample.tick === contactTick && s.strike?.slash) {
          const hand = byName(level0.root, "socket.hand_r.weapon") ?? byName(level0.root, "hand_r");
          if (hand) {
            const p = hand.getWorldPosition(new THREE.Vector3());
            let nearest = Infinity;
            for (const [a, b] of s.strike.slash.segmentsUnits) {
              const line3 = new THREE.Line3(new THREE.Vector3(...toReviewFrame(u, a, s.feetUnits, s.facingRadians)), new THREE.Vector3(...toReviewFrame(u, b, s.feetUnits, s.facingRadians)));
              nearest = Math.min(nearest, line3.closestPointToPoint(p, true, new THREE.Vector3()).distanceTo(p));
            }
            findings.push({ status: "info", layer: "combat", pose: label, what: `${gltfName(hand)} ↔ game slash at contact`, detail: `${(nearest * 100).toFixed(1)} cm from the traced blade (slash radius ${(s.strike.slash.radiusUnits / u * 100).toFixed(0)} cm)` });
          }
        }
        const masked = sample.presentation?.layers.filter((layer) => layer.clip !== clip && layer.weight > 0) ?? [];
        if (masked.length) {
          findings.push({ status: "unsupported", layer: "presentation", pose: label, what: "masked clip layers", detail: `${masked.map((layer) => `${layer.clip} (${layer.mask}, ${layer.weight.toFixed(2)})`).join(", ")} not blended: the export names masks, not their bones` });
        }
      }
    }
    for (const missing of this.exported?.missing ?? []) {
      findings.push({ status: "unsupported", layer: missing.layer, pose: "—", what: missing.what, detail: missing.why });
    }
    pane.show(saved.shown);
    pane.pose(saved.clip, saved.time);
    return findings;
  }

  // -------------------------------------------------------------------------------------------
  // Compose and try on (#1541): other parts of a look on the shared rig, items on sockets

  private partShown(asset: string): boolean { return this.partsShown[asset] !== false; }

  /** Whether a shown garment hides the body region `mesh` draws (a node of it or above it named so). */
  private regionHidden(mesh: THREE.Object3D, root: THREE.Object3D): boolean {
    if (this.hiddenRegions.size === 0) { return false; }
    for (let node: THREE.Object3D | null = mesh; node && node !== root.parent; node = node.parent) {
      if (this.hiddenRegions.has(gltfName(node))) { return true; }
    }
    return false;
  }

  /** Parses a GLB, or a released glTF whose URIs already point at verified bytes, with the review's decoders. */
  async parseModel(source: ArrayBuffer | string): Promise<{ scene: THREE.Group; animations: THREE.AnimationClip[] }> {
    const loader = new GLTFLoader().setMeshoptDecoder(MeshoptDecoder).setKTX2Loader(this.ktx2);
    const gltf = await loader.parseAsync(source, "");
    return { scene: gltf.scene, animations: gltf.animations };
  }

  /** Adds another part of the look to a pane, in the candidate's frame and scale, playing the pane's clip. */
  async addPart(index: number, input: PartInput): Promise<void> {
    const pane = this.panes[index];
    const part: PartModel = { asset: input.asset, label: input.label, levels: [], shown: null };
    for (const { level, source } of input.levels) {
      const { scene: root, animations } = await this.parseModel(source);
      root.name = `part:${input.asset}:lod${level}`;
      const meshes: THREE.Mesh[] = [];
      root.traverse((object) => { if ((object as THREE.Mesh).isMesh) { meshes.push(object as THREE.Mesh); (object as THREE.Mesh).frustumCulled = false; } });
      pane.model.add(root);
      part.levels.push({
        level,
        root,
        mixer: new THREE.AnimationMixer(root),
        clips: new Map([...pane.libraries, ...animations].map((clip) => [clip.name, clip])),
        meshes,
        rest: captureRest(root),
      });
    }
    part.levels.sort((a, b) => a.level - b.level);
    // The part last parsed wins: one drawn per asset however the loads raced.
    this.removePart(index, input.asset);
    pane.parts.push(part);
    pane.model.updateMatrixWorld(true);
    pane.show(pane.shown);
    pane.pose(pane.clip, pane.clipTime);
    this.applyOverlays(pane);
    this.notify();
  }

  removePart(index: number, asset: string) {
    const pane = this.panes[index];
    for (const part of pane.parts.filter((each) => each.asset === asset)) {
      for (const level of part.levels) { pane.model.remove(level.root); disposeTree(level.root); }
    }
    pane.parts = pane.parts.filter((each) => each.asset !== asset);
  }

  /** Which parts are drawn and which body regions the drawn garments hide, in both panes. */
  setParts(shown: Record<string, boolean>, hidden: Set<string>) {
    this.partsShown = { ...shown };
    this.hiddenRegions = hidden;
    for (const pane of this.panes) { this.applyOverlays(pane); }
    this.notify();
  }

  /**
   * Puts `tryOn`'s item on its socket of every level of the candidate in both panes, or takes the socket's item off
   * (`null`), so it follows each level's pose; returns how many levels lacked the joint.
   */
  setTryOn(socket: string, tryOn: TryOn | null): number {
    for (const object of this.tryOns.get(socket)?.objects ?? []) { object.parent?.remove(object); disposeTree(object); }
    this.tryOns.delete(socket);
    if (!tryOn) { this.notify(); return 0; }
    const objects: THREE.Object3D[] = [];
    let lacking = 0;
    const matrix = new THREE.Matrix4().fromArray(tryOn.matrix);
    for (const pane of this.panes) {
      for (const level of pane.levels) {
        const joint = byName(level.root, tryOn.joint);
        if (!joint) { lacking++; continue; }
        const holder = new THREE.Group();
        holder.name = `try-on:${socket}:${tryOn.item}`;
        matrix.decompose(holder.position, holder.quaternion, holder.scale);
        const model = tryOn.model.clone(true);
        model.traverse((object) => { if ((object as THREE.Mesh).isMesh) { (object as THREE.Mesh).frustumCulled = false; } });
        holder.add(model);
        joint.add(holder);
        objects.push(holder);
      }
      pane.scene.updateMatrixWorld(true);
    }
    this.tryOns.set(socket, { item: tryOn.item, joint: tryOn.joint, objects });
    this.notify();
    return lacking;
  }

  // -------------------------------------------------------------------------------------------
  // The ghost (#1622): the revision's reference model, translucent and posed by the candidate

  /**
   * Draws `source`, the revision's verified reference model, as a translucent ghost in both panes, in the candidate's
   * frame and scale, posed by its joints of the same name. A depth-only pass first keeps the ghost one clean surface (no
   * darker overlaps where the body folds over itself); the candidate, drawn opaque before it, hides what it covers.
   * Nothing picks, measures or compares it.
   */
  async setGhost(source: ArrayBuffer): Promise<void> {
    for (const pane of this.panes) {
      const { scene: root } = await this.parseModel(source);
      root.name = "ghost";
      const meshes: THREE.Mesh[] = [];
      const joints: THREE.Object3D[] = [];
      root.traverse((object) => {
        if ((object as THREE.Mesh).isMesh) { meshes.push(object as THREE.Mesh); }
        if ((object as THREE.Bone).isBone) { joints.push(object); }
      });
      const colour = new THREE.MeshStandardMaterial({ color: COLOUR.ghost, transparent: true, opacity: 0.35, depthWrite: false, roughness: 0.85, metalness: 0 });
      const depth = new THREE.MeshBasicMaterial({ colorWrite: false, transparent: true });
      const ignore = () => {};
      for (const mesh of meshes) {
        for (const material of Array.isArray(mesh.material) ? mesh.material : [mesh.material]) { material.dispose(); }
        mesh.material = colour;
        mesh.renderOrder = 3;
        mesh.frustumCulled = false;
        mesh.raycast = ignore;
        const prepass = mesh.clone() as THREE.Mesh;
        prepass.name = `ghost-depth:${mesh.name}`;
        prepass.material = depth;
        prepass.renderOrder = 2;
        mesh.parent!.add(prepass);
      }
      const pairs = new Map<number, GhostPair[]>();
      const anchors = new Map<number, GhostPair>();
      const ghostJoints = new Map(joints.map((joint) => [gltfName(joint), joint]));
      for (const level of pane.levels) {
        const named = new Map<string, THREE.Object3D>();
        level.root.traverse((object) => { if (object !== level.root && !named.has(gltfName(object))) { named.set(gltfName(object), object); } });
        const { shared, anchors: attach } = ghostPairing(
          joints.map((joint) => ({ name: gltfName(joint), parent: parentName(joint, root) })),
          new Map([...named].map(([name, object]) => [name, parentName(object, level.root)])),
        );
        pairs.set(level.level, shared.map((name) => [ghostJoints.get(name)!, named.get(name)!]));
        if (attach[0]) { anchors.set(level.level, [ghostJoints.get(attach[0])!, named.get(attach[0])!]); }
      }
      if (pane.ghost) { pane.model.remove(pane.ghost.root); disposeTree(pane.ghost.root); }
      pane.model.add(root);
      pane.ghost = { root, meshes, rest: captureRest(root), pairs, anchors, joints: joints.length };
      pane.pose(pane.clip, pane.clipTime);
      this.applyOverlays(pane);
    }
    this.notify();
  }

  /** How many of the ghost's joints the pane's drawn level poses. */
  private ghostPosed(pane: Pane): number {
    return pane.ghost?.pairs.get(pane.current()?.level ?? pane.shown)?.length ?? 0;
  }

  /** The joint the ghost is placed by in the pane's drawn level (a socket-attached piece's), else null. */
  private ghostAnchor(pane: Pane): THREE.Object3D | null {
    return pane.ghost?.anchors.get(pane.current()?.level ?? pane.shown)?.[0] ?? null;
  }

  /** The candidate pane's ghost: meshes, joints posed by the drawn level, joints in all and the joint it is placed by. */
  ghostSummary(): { meshes: number; posed: number; joints: number; anchor: string | null } | null {
    const pane = this.panes[1];
    const anchor = this.ghostAnchor(pane);
    return pane.ghost && { meshes: pane.ghost.meshes.length, posed: this.ghostPosed(pane), joints: pane.ghost.joints, anchor: anchor && gltfName(anchor) };
  }

  /** Every joint name of the candidate's levels: what its sockets can attach to. */
  jointNames(): Set<string> {
    const names = new Set<string>();
    for (const level of this.panes[1].levels) { level.root.traverse((object) => names.add(gltfName(object))); }
    return names;
  }

  measured(index: number): Measured[] { return this.panes[index].levels.map((level) => level.measured); }

  /** What each layer of the candidate pane has to draw (its drawn level and the game groups), for the layer states. */
  layerCounts(): LayerCounts {
    const pane = this.panes[1];
    const level = pane.current();
    const counts: LayerCounts = {
      mesh: level?.meshes.length ?? 0,
      wireframe: level?.layers.wireframe.length ?? 0,
      rig: level?.layers.rig.length ?? 0,
      sockets: level?.layers.sockets.length ?? 0,
      "candidate-collision": level?.layers["candidate-collision"].length ?? 0,
      "game-sockets": level?.layers["game-sockets"].length ?? 0,
      ghost: pane.ghost?.meshes.length ?? 0,
      socketNodes: level?.socketNodes ?? 0,
      socketJoints: level?.socketJoints ?? 0,
    };
    for (const group of pane.game.children) { counts[group.name as LayerId] = group.children.length; }
    return counts;
  }

  clipNames(): string[] { return [...(this.panes[1].levels[0]?.clips.keys() ?? [])].sort(); }

  clipDuration(name: string): number { return this.panes[1].levels[0]?.clips.get(name)?.duration ?? 0; }

  /** Everything a test or a screenshot needs to know about what is drawn now. */
  snapshot(): SceneSnapshot {
    return {
      camera: {
        position: this.camera.position.toArray().map(r4),
        target: this.controls.target.toArray().map(r4),
        fov: this.camera.fov,
        distance: r4(this.camera.position.distanceTo(new THREE.Vector3(0, this.centreY, 0))),
        kind: this.view.camera.kind,
      },
      panes: this.panes.map((pane) => {
        const level = pane.current();
        const visible: Record<string, boolean> = {};
        if (level) {
          visible.mesh = level.meshes.some((mesh) => mesh.visible) && level.root.visible;
          for (const id of ["wireframe", "rig", "sockets", "candidate-collision", "game-sockets"] as const) {
            visible[id] = level.layers[id].some((object) => object.visible);
          }
        }
        for (const child of pane.game.children) { visible[child.name] = child.visible && child.children.length > 0; }
        const parts = pane.parts.map((part) => {
          const entry = part.levels.find((each) => each.level === part.shown);
          return { asset: part.asset, label: part.label, level: part.shown, drawn: !!entry?.root.visible && entry.meshes.some((mesh) => mesh.visible) };
        });
        const candidateDrawn = !!level?.root.visible && level.meshes.some((mesh) => mesh.visible);
        const anchor = this.ghostAnchor(pane);
        const ghost = pane.ghost && {
          drawn: isShown(pane.ghost.root) && pane.ghost.meshes.length > 0, posed: this.ghostPosed(pane), joints: pane.ghost.joints,
          anchor: anchor && gltfName(anchor), anchorWorld: anchor && anchor.getWorldPosition(new THREE.Vector3()).toArray().map(r4),
        };
        return { label: pane.label, lod: pane.shown, clip: pane.clip, time: pane.clip ? r4(pane.clipTime) : null, actionTime: nullableR4(pane.actionTime()), visible, levels: pane.levels.map((l) => l.level), parts, candidateDrawn, ghost };
      }),
      timeline: this.view.timeline,
      overlays: this.view.overlays,
      sample: this.sample?.id ?? null,
      scale: r4(this.scale),
      bounds: this.bounds(),
      textures: { ...this.ktx2.report, reasons: [...this.ktx2.report.reasons] },
      tryOn: [...this.tryOns].map(([socket, entry]) => {
        const shown = entry.objects.filter((object) => isShown(object));
        const at = shown.find((object) => object.parent && this.panes[1].scene === rootOf(object));
        return { socket, item: entry.item, joint: entry.joint, shown: shown.length, worldPosition: at ? at.getWorldPosition(new THREE.Vector3()).toArray().map(r4) : null };
      }),
    };
  }

  cameraView(): CameraView { return this.view.camera; }

  private bounds(): Record<string, Box | null> {
    const pane = this.panes[1];
    const level = pane.current();
    const round = (box: Box | null) => box && { min: box.min.map(r4) as Box["min"], max: box.max.map(r4) as Box["max"] };
    const out: Record<string, Box | null> = { mesh: level ? round(union(level.meshes.map((mesh) => worldBox(mesh, true)))) : null };
    for (const group of pane.game.children) {
      out[group.name] = group.children.length ? round(worldBox(group)) : null;
    }
    out["candidate-collision"] = level && level.layers["candidate-collision"].length
      ? round(union(level.layers["candidate-collision"].map((object) => worldBox(object.children[0])))) : null;
    return out;
  }
}

const r4 = (value: number) => Math.round(value * 1e4) / 1e4;
const nullableR4 = (value: number | null) => (value === null ? null : r4(value));

function triangleGeometry(vertices: readonly (readonly number[])[], triangles: readonly (readonly number[])[]): THREE.BufferGeometry {
  const geometry = new THREE.BufferGeometry();
  geometry.setAttribute("position", new THREE.Float32BufferAttribute(vertices.flat() as number[], 3));
  geometry.setIndex(triangles.flat() as number[]);
  geometry.computeVertexNormals();
  return geometry;
}

function worldBox(object: THREE.Object3D, precise = false): Box {
  object.updateWorldMatrix(true, true);
  const box = new THREE.Box3().setFromObject(object, precise);
  return { min: box.min.toArray(), max: box.max.toArray() };
}

function shapeBox(u: number, shape: Shape, feet: readonly number[], facing: number): Box {
  if (shape.shape === "capsules") {
    const min = [Infinity, Infinity, Infinity], max = [-Infinity, -Infinity, -Infinity];
    for (const volume of shape.volumes) {
      const r = volume.radiusUnits / u;
      for (const end of volume.endsUnits) {
        const p = toReviewFrame(u, end, feet, facing);
        for (let i = 0; i < 3; i += 1) { min[i] = Math.min(min[i]!, p[i]! - r); max[i] = Math.max(max[i]!, p[i]! + r); }
      }
    }
    return { min: min as Box["min"], max: max as Box["max"] };
  }
  const c = toReviewFrame(u, shape.centreUnits, feet, facing);
  const h: [number, number, number] = shape.shape === "capsule"
    ? [shape.radiusUnits / u, (shape.halfSegmentUnits + shape.radiusUnits) / u, shape.radiusUnits / u]
    : [shape.halfExtentsUnits[0] / u, shape.halfExtentsUnits[1] / u, shape.halfExtentsUnits[2] / u];
  return { min: [c[0] - h[0], c[1] - h[1], c[2] - h[2]], max: [c[0] + h[0], c[1] + h[1], c[2] + h[2]] };
}


function captureRest(root: THREE.Object3D): Level["rest"] {
  const rest: Level["rest"] = [];
  root.traverse((node) => rest.push({ node, position: node.position.clone(), quaternion: node.quaternion.clone(), scale: node.scale.clone() }));
  return rest;
}

/** The name of a node's parent, or null when its parent is `root` (the file's scene). */
function parentName(object: THREE.Object3D, root: THREE.Object3D): string | null {
  return object.parent && object.parent !== root ? gltfName(object.parent) : null;
}

/**
 * Places `root`, its pose already set, so that its descendant `joint` coincides with `target` in position, rotation and
 * scale: the ghost under a socket-attached piece, put where the piece's attach joint is (#1622).
 */
function placeOn(root: THREE.Object3D, joint: THREE.Object3D, target: THREE.Object3D) {
  const inRoot = root.matrixWorld.clone().invert().multiply(joint.matrixWorld);
  const inParent = root.parent!.matrixWorld.clone().invert().multiply(target.matrixWorld);
  inParent.multiply(inRoot.invert()).decompose(root.position, root.quaternion, root.scale);
  root.updateMatrixWorld(true);
}

/** A node's name as the file spells it: three's loader strips dots and other path characters from `name`. */
function gltfName(object: THREE.Object3D): string {
  return (object.userData.name as string | undefined) ?? object.name;
}

function byName(root: THREE.Object3D, name: string): THREE.Object3D | undefined {
  let found: THREE.Object3D | undefined;
  root.traverse((object) => { if (!found && gltfName(object) === name) { found = object; } });
  return found;
}

/** Whether an object and every ancestor are visible. */
function isShown(object: THREE.Object3D): boolean {
  for (let node: THREE.Object3D | null = object; node; node = node.parent) { if (!node.visible) { return false; } }
  return true;
}

function rootOf(object: THREE.Object3D): THREE.Object3D {
  let node = object;
  while (node.parent) { node = node.parent; }
  return node;
}
