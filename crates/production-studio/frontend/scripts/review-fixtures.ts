// Candidate folders the 3D review (#1435) is exercised with, in asset-tooling's
// `production-candidate-v1` shape (moritzbrantner/asset-tooling#895, docs/production-candidates.md):
// level GLBs plus `candidate.json`. They stand in for asset-tooling's own candidates until the
// Ranger LOD pilot (asset-tooling#896) produces real ones; nothing here is gameplay geometry.
//
//   bun scripts/review-fixtures.ts                       # the committed barrel fixtures
//   bun scripts/review-fixtures.ts --ranger BUNDLE --out DIR
//
// `barrel` proxies match the game's authored proxy of `settlement.props.barrel`;
// `barrel-mismatched` is deliberately wrong (too wide, too tall) so the review reports it. The
// Ranger candidate is the fetched figure bundle (`scripts/fetch-bundles.sh`) with the clips the
// game plays on it, LOD1 simplified to a quarter, three weapon sockets and joint-local capsules.

import { createHash } from "node:crypto";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";

import { Document, NodeIO, type Node as GltfNode } from "@gltf-transform/core";
import { ALL_EXTENSIONS } from "@gltf-transform/extensions";
import { dequantize, getBounds, mergeDocuments, prune, simplify, unpartition, weld } from "@gltf-transform/functions";
import { MeshoptDecoder, MeshoptSimplifier } from "meshoptimizer";

const sha256 = (bytes: Uint8Array) => createHash("sha256").update(bytes).digest("hex");

/** asset-tooling's canonical JSON: sorted keys, two spaces, LF, trailing newline. */
function canonical(value: unknown): string {
  const sort = (v: unknown): unknown => Array.isArray(v)
    ? v.map(sort)
    : v && typeof v === "object"
      ? Object.fromEntries(Object.keys(v as object).sort().map((key) => [key, sort((v as Record<string, unknown>)[key])]))
      : v;
  return `${JSON.stringify(sort(value), null, 2)}\n`;
}

async function io(): Promise<NodeIO> {
  await MeshoptDecoder.ready;
  await MeshoptSimplifier.ready;
  return new NodeIO().registerExtensions(ALL_EXTENSIONS).registerDependencies({ "meshopt.decoder": MeshoptDecoder });
}

type Level = { level: number; path: string; switchDistanceM: number | null; doc: Document };

function measure(level: Level) {
  const root = level.doc.getRoot();
  let triangles = 0;
  let vertices = 0;
  const materials = new Set<string>();
  for (const mesh of root.listMeshes()) {
    for (const primitive of mesh.listPrimitives()) {
      vertices += primitive.getAttribute("POSITION")!.getCount();
      triangles += (primitive.getIndices()?.getCount() ?? primitive.getAttribute("POSITION")!.getCount()) / 3;
      const material = primitive.getMaterial();
      if (material) { materials.add(material.getName()); }
    }
  }
  const bounds = getBounds(root.getDefaultScene() ?? root.listScenes()[0]);
  const round = (v: number[]) => v.map((x) => Math.round(x * 1e4) / 1e4);
  return {
    bounds: { max: round(bounds.max), min: round(bounds.min) },
    level: level.level,
    materials: [...materials].sort(),
    path: level.path,
    switchDistanceM: level.switchDistanceM,
    triangles,
    vertices,
  };
}

async function writeCandidate(out: string, input: {
  asset: string;
  levels: Level[];
  facets: string[];
  collision: unknown;
  rig: unknown;
  origins: string[];
  review: unknown;
  checks: string[];
  baseline: unknown;
}) {
  const writer = await io();
  mkdirSync(out, { recursive: true });
  const artifacts = [];
  for (const level of input.levels) {
    const bytes = await writer.writeBinary(level.doc);
    writeFileSync(join(out, level.path), bytes);
    artifacts.push({ byteLength: bytes.byteLength, mediaType: "model/gltf-binary", path: level.path, role: "lod", sha256: sha256(bytes) });
  }
  const identity = canonical({ artifacts, logicalAssetId: input.asset });
  const candidate = {
    artifacts,
    baseline: input.baseline,
    candidateSha256: sha256(new TextEncoder().encode(identity)),
    collision: input.collision,
    evidence: {},
    frames: { coordinateSystem: "right-handed-y-up", origins: input.origins, unit: "meter" },
    kind: "asset-tooling.production-candidate",
    lods: input.levels.map(measure),
    logicalAssetId: input.asset,
    producer: {
      note: "Production Studio review fixture (crates/production-studio/frontend/scripts/review-fixtures.ts), not an asset-tooling build",
      processors: [{ id: "gltf-transform", version: "4.5.1" }],
      receipts: [],
      repository: "moenarch-games/mmorpg",
      revision: "fixture",
    },
    profile: { facets: input.facets },
    recipes: [],
    review: input.review,
    rig: input.rig,
    schemaVersion: 1,
    sources: [],
    technicalChecks: input.checks.map((id) => ({ id, reason: null, status: "pass" })),
  };
  writeFileSync(join(out, "candidate.json"), canonical(candidate));
  console.log(`${out}: ${input.levels.map((level) => level.path).join(", ")}, candidate.json`);
}

/** A closed cylinder standing on y = 0, the barrel's stand-in mesh. */
function barrel(segments: number, radius: number, height: number): Document {
  const doc = new Document();
  const buffer = doc.createBuffer();
  const positions: number[] = [];
  const normals: number[] = [];
  const indices: number[] = [];
  for (let i = 0; i <= segments; i++) {
    const a = (i / segments) * Math.PI * 2;
    const [x, z] = [Math.sin(a), Math.cos(a)];
    // A barrel's belly: a little wider at mid height.
    for (const [y, bulge] of [[0, 0.9], [height / 2, 1], [height, 0.9]] as const) {
      positions.push(x * radius * bulge, y, z * radius * bulge);
      normals.push(x, 0, z);
    }
  }
  for (let i = 0; i < segments; i++) {
    for (let ring = 0; ring < 2; ring++) {
      const a = i * 3 + ring;
      const b = (i + 1) * 3 + ring;
      indices.push(a, b, a + 1, a + 1, b, b + 1);
    }
  }
  for (const [y, ny, top] of [[0, -1, false], [height, 1, true]] as const) {
    const centre = positions.length / 3;
    positions.push(0, y, 0);
    normals.push(0, ny, 0);
    const first = positions.length / 3;
    for (let i = 0; i <= segments; i++) {
      const a = (i / segments) * Math.PI * 2;
      positions.push(Math.sin(a) * radius * 0.9, y, Math.cos(a) * radius * 0.9);
      normals.push(0, ny, 0);
    }
    for (let i = 0; i < segments; i++) {
      if (top) { indices.push(centre, first + i, first + i + 1); } else { indices.push(centre, first + i + 1, first + i); }
    }
  }
  const material = doc.createMaterial("barrel-wood").setBaseColorFactor([0.46, 0.3, 0.17, 1]).setRoughnessFactor(0.8);
  const primitive = doc.createPrimitive()
    .setAttribute("POSITION", doc.createAccessor().setType("VEC3").setArray(new Float32Array(positions)).setBuffer(buffer))
    .setAttribute("NORMAL", doc.createAccessor().setType("VEC3").setArray(new Float32Array(normals)).setBuffer(buffer))
    .setIndices(doc.createAccessor().setType("SCALAR").setArray(new Uint16Array(indices)).setBuffer(buffer))
    .setMaterial(material);
  const node = doc.createNode("barrel").setMesh(doc.createMesh("barrel").addPrimitive(primitive));
  doc.createScene("barrel").addChild(node);
  return doc;
}

async function barrels(root: string) {
  // The game's authored proxy of settlement.props.barrel: ±31 units wide, 90 tall (0.62 × 0.9 m).
  const box = (centre: number[], halfExtents: number[]) => ({
    authority: "game",
    declaration: "proxies",
    path: null,
    proxies: [{ geometry: { center: centre, halfExtents }, id: "body", shape: "box", space: "asset-local", target: "barrel" }],
  });
  const common = {
    asset: "settlement.props.barrel",
    facets: ["static-scenery"],
    origins: ["ground-center"],
    rig: { animations: [], joints: 0, skins: 0, sockets: [] },
    checks: ["collision-declared", "collision-shapes", "lod-order", "lod-reduction", "material-names-stable"],
    baseline: { id: "settlement.props:barrel:default", sha256: null, source: "release" },
    review: {
      instructions: ["Compare lod0 and lod1 at the game camera; the proxy must match the game's authored barrel proxy."],
      poses: [],
      views: [{ distanceM: 6, lod: 0 }, { distanceM: 40, lod: 1 }],
    },
  };
  const levels = (): Level[] => [
    { level: 0, path: "lod0.glb", switchDistanceM: null, doc: barrel(32, 0.31, 0.9) },
    { level: 1, path: "lod1.glb", switchDistanceM: 25, doc: barrel(8, 0.31, 0.9) },
  ];
  await writeCandidate(join(root, "barrel"), { ...common, levels: levels(), collision: box([0, 0.45, 0], [0.31, 0.45, 0.31]) });
  await writeCandidate(join(root, "barrel-mismatched"), { ...common, levels: levels(), collision: box([0.08, 0.6, 0], [0.45, 0.6, 0.45]) });
}

// The clips the shared presenter plays on the Ranger in the game's geometry export.
const RANGER_CLIPS: Record<string, string[]> = {
  "clips.base.glb": ["Idle_Loop", "Walk_Loop", "Run_Fwd_Loop", "Grip_Weapon_R", "Grip_Weapon_L"],
  "clips.dagger.glb": ["Dagger_Idle_Loop"],
  "clips.strike.glb": ["Dagger_Stab_R"],
};
const RANGER_SOCKETS = ["hand_r.weapon", "hand_l.weapon", "back.quiver"];

async function ranger(bundle: string, out: string) {
  const reader = await io();
  const base = "humanoid.ranger.male";
  const load = async () => {
    const doc = await reader.read(join(bundle, `${base}.default.gltf`));
    const nodes = new Map(doc.getRoot().listNodes().map((node) => [node.getName(), node]));
    for (const [file, wanted] of Object.entries(RANGER_CLIPS)) {
      const clips = await reader.read(join(bundle, `${base}.${file}`));
      for (const animation of clips.getRoot().listAnimations()) {
        if (!wanted.includes(animation.getName())) { animation.dispose(); }
      }
      const before = new Set(doc.getRoot().listAnimations());
      mergeDocuments(doc, clips);
      // Bind the merged clips to the figure's own joints by name, as the clients do.
      for (const animation of doc.getRoot().listAnimations().filter((a) => !before.has(a))) {
        for (const channel of animation.listChannels()) {
          const target = channel.getTargetNode();
          const own = target ? nodes.get(target.getName()) : undefined;
          if (own) { channel.setTargetNode(own); } else { channel.dispose(); }
        }
      }
      for (const scene of doc.getRoot().listScenes().slice(1)) { scene.dispose(); }
      const own = new Set(nodes.values());
      for (const node of doc.getRoot().listNodes()) {
        if (!own.has(node)) { node.dispose(); }
      }
    }
    // Review geometry, not textures: drop the KTX2 images and keep each material's name and factors.
    for (const texture of doc.getRoot().listTextures()) { texture.dispose(); }
    for (const extension of doc.getRoot().listExtensionsUsed()) {
      if (extension.extensionName === "KHR_texture_basisu" || extension.extensionName === "EXT_meshopt_compression") { extension.dispose(); }
    }
    const sockets = JSON.parse(readFileSync(join(bundle, `${base}.default.humanoid-sockets.json`), "utf8")).sockets as
      { id: string; joint: string; translation: number[]; rotation: number[] }[];
    for (const socket of sockets.filter((s) => RANGER_SOCKETS.includes(s.id))) {
      const joint = nodes.get(socket.joint) as GltfNode;
      joint.addChild(doc.createNode(`socket.${socket.id}`).setTranslation(socket.translation as [number, number, number])
        .setRotation(socket.rotation as [number, number, number, number]));
    }
    await doc.transform(prune({ keepLeaves: true }), dequantize(), unpartition());
    console.log(`ranger: ${doc.getRoot().listNodes().length} nodes, ${doc.getRoot().listAnimations().length} clips`);
    return doc;
  };
  const lod0 = await load();
  const lod1 = await load();
  await lod1.transform(weld(), simplify({ simplifier: MeshoptSimplifier, ratio: 0.25, error: 0.01 }), prune({ keepLeaves: true }));
  const skin = lod0.getRoot().listSkins()[0];
  const capsule = (id: string, target: string, centre: number[], halfHeight: number, radius: number) =>
    ({ geometry: { center: centre, halfHeight, radius }, id, shape: "capsule", space: "joint-local", target });
  await writeCandidate(out, {
    asset: "humanoid.ranger.male",
    levels: [
      { level: 0, path: "lod0.glb", switchDistanceM: null, doc: lod0 },
      { level: 1, path: "lod1.glb", switchDistanceM: 12, doc: lod1 },
    ],
    facets: ["skinned"],
    origins: ["root-joint"],
    rig: {
      animations: lod0.getRoot().listAnimations().map((a) => a.getName()).sort(),
      joints: skin.listJoints().length,
      skins: 1,
      sockets: RANGER_SOCKETS.map((id) => `socket.${id}`),
    },
    collision: {
      authority: "game",
      declaration: "proxies",
      path: null,
      proxies: [
        capsule("spine", "spine_02", [0, 0.12, 0], 0.18, 0.17),
        capsule("head", "Head", [0, 0.1, 0], 0.04, 0.12),
        capsule("thigh_l", "thigh_l", [0, 0.22, 0], 0.16, 0.08),
        capsule("thigh_r", "thigh_r", [0, 0.22, 0], 0.16, 0.08),
        capsule("upperarm_r", "upperarm_r", [0, 0.14, 0], 0.1, 0.055),
        capsule("lowerarm_r", "lowerarm_r", [0, 0.13, 0], 0.09, 0.045),
      ],
    },
    checks: ["collision-declared", "collision-shapes", "lod-order", "lod-reduction", "material-names-stable", "skin-present", "sockets-present"],
    baseline: { id: "humanoid-ranger-male:humanoid.ranger.male:default", sha256: null, source: "release" },
    review: {
      instructions: ["Play the game's strike at the contact frame at LOD0 and LOD1; the weapon hand must stay inside the game's slash."],
      poses: [{ clip: "Dagger_Stab_R", timeSeconds: 0.2167 }, { clip: "Run_Fwd_Loop", timeSeconds: 0.3 }],
      views: [{ distanceM: 3.5, lod: 0 }, { distanceM: 12, lod: 1 }, { distanceM: 30, lod: 1 }],
    },
  });
}

const args = process.argv.slice(2);
const option = (name: string) => { const i = args.indexOf(name); return i >= 0 ? args[i + 1] : undefined; };
const ROOT = resolve(dirname(new URL(import.meta.url).pathname), "../../fixtures/candidates");
if (option("--ranger")) {
  const out = option("--out");
  if (!out) { throw new Error("--ranger needs --out DIR"); }
  await ranger(resolve(option("--ranger")!), resolve(out));
} else {
  await barrels(option("--out") ? resolve(option("--out")!) : ROOT);
}

