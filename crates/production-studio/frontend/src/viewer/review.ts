// The 3D review's rules, apart from three.js so they are tested directly (#1435,
// docs/PRODUCTION_STUDIO.md "3D review"): what the candidate and the game's geometry export say,
// the common frame both are normalized into, LOD choice, the shared timeline, how shapes are
// compared and how a view becomes a comment anchor and back. Nothing here changes either side.

import type { Anchor } from "../api";

// ---------------------------------------------------------------------------------------------
// Inputs

/** asset-tooling's `production-candidate-v1` manifest (asset-tooling#895), the parts the review reads. */
export type CandidateManifest = {
  kind?: string;
  schemaVersion?: number;
  logicalAssetId: string;
  artifacts: { path: string; role: string; mediaType: string; sha256: string; byteLength: number }[];
  lods: { level: number; path: string; switchDistanceM: number | null; triangles: number; vertices: number; materials: string[] }[];
  rig?: { animations: string[]; joints: number; skins: number; sockets: string[] } | null;
  /** The inputs it was built from, by role and digest: a clip-less figure names its `clip-library` files (#1436). */
  sources?: { role: string; sha256: string; mediaType?: string }[];
  frames?: { coordinateSystem: string; unit: string; origins?: string[] } | null;
  collision?: { declaration: string; proxies?: Proxy[]; reason?: string } | null;
  review?: { instructions?: string[]; poses?: { clip: string; timeSeconds: number }[]; views?: { distanceM: number; lod: number }[] } | null;
  profile?: { facets?: string[] } | null;
  technicalChecks?: { id: string; status: string; reason: string | null }[];
};

export type Proxy = {
  id: string;
  shape: string;
  space: string;
  target: string;
  geometry: { center: number[]; halfExtents?: number[]; halfHeight?: number; radius?: number };
};

type Vec3 = [number, number, number];

/** The game's `mmorpg-gameplay-geometry` export (#1434, docs/GAMEPLAY_GEOMETRY_EXPORT.md), the parts the review reads. */
export type GeometryExport = {
  format: string;
  schemaVersion: number;
  game: { id?: string; revision: string };
  frame: { unitsPerMetre: number; up: string; forward: string; handedness: string; yawUnitsPerTurn: number; tickHz: number };
  camera: {
    fieldOfViewDegrees: number;
    pivotHeightMetres: number;
    shoulderOffsetMetres: number;
    restingPitchRadians: number;
    startDistanceMetres: number;
    distanceRangeMetres: [number, number];
  };
  subjects: Subject[];
  missing: { layer: string; what: string; why: string }[];
  checks?: { contactTick?: number; pressedTick?: number };
};

export type GameSocket = { id: string; joint: string; translation: Vec3; rotation: [number, number, number, number] };
export type GameClip = { name: string; durationSeconds: number; loop: boolean; contact: { joint: string; seconds: number } | null };
/** One body-part hurt volume (#1539): a capsule's axis ends and radius, world units. */
export type HurtCapsule = { part: string; endsUnits: [Vec3, Vec3]; radiusUnits: number };
/** A body's one collider. */
export type BodyShape =
  | { shape: "capsule"; centreUnits: Vec3; halfSegmentUnits: number; radiusUnits: number; axis: string }
  | { shape: "aabb"; centreUnits: Vec3; halfExtentsUnits: Vec3 };
export type Shape = BodyShape | { shape: "capsules"; bodyPlan: string; volumes: HurtCapsule[] };
export type Strike = {
  apexFeetUnits: Vec3;
  facingRadians: number;
  reachUnits: number;
  halfWidthRadians: number;
  bandUnits: [number, number];
  contactTick: number;
  ticksToContact: number;
  /**
   * The weapon's traced slash (#1315), null for a jumping strike's slam. Since #1603 it also says when each
   * segment is: `segmentsPerSecond` apart, `contactSegment` at the contact, and `sweptSegments` the blade has
   * passed by this sample; an older export without them is drawn whole.
   */
  slash: { radiusUnits: number; segmentsUnits: [Vec3, Vec3][]; segmentsPerSecond?: number; contactSegment?: number; sweptSegments?: number } | null;
};
export type Sample = {
  id: string;
  state: string;
  tick: number;
  seconds: number;
  simulation: {
    feetUnits: Vec3;
    /** The body centre: the feet plus the standing box's half height, whatever the posture (#1605). */
    centreUnits: Vec3;
    facingRadians: number;
    movementCollider: BodyShape;
    hurtVolume: Shape;
    strike: Strike | null;
  };
  presentation: {
    lower: { clip: string; time: number };
    upper: { clip: string; time: number };
    layers: { clip: string; mask: string; time: number; weight: number }[];
    heightMetres: number;
    rootFeetMetres: Vec3;
  } | null;
  camera: { eyeMetres: Vec3; targetMetres: Vec3 } | null;
};
export type Subject = {
  id: string;
  kind: string;
  asset?: string;
  presentation?: { bundle?: { bundle: string; clips: GameClip[]; sockets: GameSocket[] } | null } | null;
  samples?: Sample[];
  authoredProxy?: { parts: { name: string; verticesUnits: Vec3[]; triangles: Vec3[] }[] };
  simulation?: { placement?: { originUnits: Vec3; yawRadians: number }; positionUnits?: Vec3; verticesUnits?: Vec3[]; triangles?: Vec3[] };
};

export const EXPORT_FORMAT = "mmorpg-gameplay-geometry";

export function parseGeometryExport(text: string): { export: GeometryExport | null; problem: string | null } {
  let value: GeometryExport;
  try { value = JSON.parse(text); } catch { return { export: null, problem: "the geometry export is not JSON" }; }
  if (value?.format !== EXPORT_FORMAT) { return { export: null, problem: `the geometry export is not ${EXPORT_FORMAT} (format ${JSON.stringify(value?.format ?? null)})` }; }
  // 2 hurts bodies by head, torso and limb capsules (#1539); 1 by a box, still read.
  if (value.schemaVersion !== 1 && value.schemaVersion !== 2) { return { export: null, problem: `geometry export schema ${value.schemaVersion} is not supported (1 and 2 are)` }; }
  return { export: value, problem: null };
}

/** The export subject a candidate is reviewed against: a prop by asset key, a figure by its bundle. */
/**
 * The export's subject a candidate is reviewed against: the one the revision's review configuration names (`subject`,
 * a composite figure such as the dressed Ranger, #1436), else the one drawn as the candidate's asset or bundle.
 */
export function matchSubject(candidate: CandidateManifest, exported: GeometryExport | null, named?: string | null): Subject | null {
  if (!exported) { return null; }
  if (named) { return exported.subjects.find((subject) => subject.id === named) ?? null; }
  return exported.subjects.find((subject) =>
    subject.asset === candidate.logicalAssetId || subject.presentation?.bundle?.bundle === candidate.logicalAssetId) ?? null;
}

// ---------------------------------------------------------------------------------------------
// Common frame

/** One explicit step of bringing both sides into the review frame: metres, right-handed, +Y up, facing +Z. */
export type FrameStep = { side: "candidate" | "game"; what: string; supported: boolean };
export type CandidateFrame = { metresPerUnit: number; zUp: boolean; steps: FrameStep[]; supported: boolean };

const UNIT_METRES: Record<string, number> = { meter: 1, metre: 1, m: 1, centimeter: 0.01, centimetre: 0.01, cm: 0.01, millimeter: 0.001 };

export function candidateFrame(candidate: CandidateManifest): CandidateFrame {
  const frames = candidate.frames;
  const steps: FrameStep[] = [];
  const unit = frames?.unit ?? "meter";
  const metresPerUnit = UNIT_METRES[unit];
  if (metresPerUnit === undefined) {
    steps.push({ side: "candidate", what: `unit "${unit}" is not one the review converts`, supported: false });
  } else {
    steps.push({ side: "candidate", what: metresPerUnit === 1 ? "lengths in metres: kept" : `lengths in ${unit}: ×${metresPerUnit} to metres`, supported: true });
  }
  const system = frames?.coordinateSystem ?? "right-handed-y-up";
  let zUp = false;
  if (system === "right-handed-y-up") {
    steps.push({ side: "candidate", what: "right-handed +Y up, front toward +Z (glTF): kept", supported: true });
  } else if (system === "right-handed-z-up") {
    zUp = true;
    steps.push({ side: "candidate", what: "right-handed +Z up: turned −90° about X to +Y up", supported: true });
  } else {
    steps.push({ side: "candidate", what: `coordinate system "${system}" is not one the review converts`, supported: false });
  }
  return { metresPerUnit: metresPerUnit ?? 1, zUp, steps, supported: steps.every((step) => step.supported) };
}

export function gameFrameSteps(exported: GeometryExport, subject: Subject | null): FrameStep[] {
  const f = exported.frame;
  const steps: FrameStep[] = [
    { side: "game", what: `simulation lengths ÷${f.unitsPerMetre} (${f.unitsPerMetre} units = 1 m); presentation lengths already metres`, supported: true },
    {
      side: "game",
      what: `${f.handedness}, ${f.up} up, ${f.forward}: the review frame`,
      supported: f.up === "+Y" && f.handedness === "right-handed",
    },
  ];
  if (subject?.kind === "prop") {
    steps.push({ side: "game", what: "placed simulation mesh moved back to the asset frame (minus its origin, turned back by its yaw)", supported: true });
  } else if (subject) {
    steps.push({ side: "game", what: "each sample moved so the body's feet are the origin and its facing is +Z", supported: true });
  }
  return steps;
}

/** Simulation units at a sample's feet, turned back by its facing, in metres (the review frame). */
export function toReviewFrame(unitsPerMetre: number, point: readonly number[], feetUnits: readonly number[], facingRadians: number): Vec3 {
  const x = point[0] - feetUnits[0];
  const z = point[2] - feetUnits[2];
  const c = Math.cos(-facingRadians);
  const s = Math.sin(-facingRadians);
  // Yaw turns +Z toward +X: a rotation about +Y by the yaw.
  return [(x * c + z * s) / unitsPerMetre, (point[1] - feetUnits[1]) / unitsPerMetre, (-x * s + z * c) / unitsPerMetre];
}

/** A placed prop's simulation vertex back in its asset frame, metres. */
export function unplace(unitsPerMetre: number, point: readonly number[], origin: readonly number[], yawRadians: number): Vec3 {
  return toReviewFrame(unitsPerMetre, point, origin, yawRadians);
}

/** How the clients scale a figure: to the collision height (`heightMetres`), from its bind-pose stature. */
export function presentationScale(heightMetres: number | undefined, statureMetres: number): number {
  if (!heightMetres || !(statureMetres > 0)) { return 1; }
  return heightMetres / statureMetres;
}

// ---------------------------------------------------------------------------------------------
// LOD

export type LodLevel = { level: number; switchDistanceM: number | null };

/** The level drawn at a camera distance: forced, or the farthest level whose switch distance is reached. */
export function chooseLod(levels: LodLevel[], distanceM: number, forced: number | null): number {
  const sorted = [...levels].sort((a, b) => a.level - b.level);
  if (sorted.length === 0) { return 0; }
  if (forced !== null) {
    return sorted.some((level) => level.level === forced) ? forced : sorted[sorted.length - 1].level;
  }
  let chosen = sorted[0].level;
  for (const level of sorted) {
    if ((level.switchDistanceM ?? 0) <= distanceM) { chosen = level.level; }
  }
  return chosen;
}

/** Near, switch and far camera distances for matched screenshots: around the first switch. */
export function lodDistances(levels: LodLevel[], views: { distanceM: number }[] = []): { near: number; switch: number; far: number } {
  const switches = levels.map((level) => level.switchDistanceM).filter((d): d is number => typeof d === "number" && d > 0).sort((a, b) => a - b);
  const first = switches[0] ?? 10;
  const near = Math.min(first * 0.5, ...views.map((view) => view.distanceM).filter((d) => d < first), 3.5);
  const last = switches[switches.length - 1] ?? first;
  const far = Math.max(last * 2, ...views.map((view) => view.distanceM));
  return { near: Math.max(near, 0.5), switch: first, far };
}

// ---------------------------------------------------------------------------------------------
// Timeline: one clock for both panes

export const FRAME_SECONDS = 1 / 60;

export type TimelineState = {
  mode: "clip" | "game";
  clip: string | null;
  state: string | null;
  duration: number;
  time: number;
  speed: number;
  playing: boolean;
  loop: boolean;
};

export function timeline(initial: Partial<TimelineState> = {}): TimelineState {
  return { mode: "clip", clip: null, state: null, duration: 0, time: 0, speed: 1, playing: false, loop: true, ...initial };
}

function wrap(state: TimelineState, time: number): number {
  if (state.duration <= 0) { return 0; }
  if (state.loop) { return ((time % state.duration) + state.duration) % state.duration; }
  return Math.min(Math.max(time, 0), state.duration);
}

/** Wall-clock seconds passed while playing, at the chosen speed. */
export function advance(state: TimelineState, seconds: number): TimelineState {
  if (!state.playing) { return state; }
  return { ...state, time: wrap(state, state.time + seconds * state.speed) };
}

/** Whole frames (game ticks, 1/60 s) forward or back; stepping pauses. */
export function step(state: TimelineState, frames: number): TimelineState {
  const frame = Math.round(state.time / FRAME_SECONDS) + frames;
  return { ...state, playing: false, time: wrap(state, frame * FRAME_SECONDS) };
}

export function scrub(state: TimelineState, time: number): TimelineState {
  return { ...state, time: wrap(state, time) };
}

/** A game state's samples as one sequence: its first sample is time 0. */
export function gameSequence(subject: Subject | null, state: string): Sample[] {
  return (subject?.samples ?? []).filter((sample) => sample.state === state).sort((a, b) => a.tick - b.tick);
}

export function sequenceDuration(samples: Sample[]): number {
  return samples.length < 2 ? 0 : samples[samples.length - 1].seconds - samples[0].seconds;
}

/** What a game sequence shows at a time: the sample at or before it, and the clip it plays, advanced to the time. */
export function sampleAt(samples: Sample[], time: number): { sample: Sample; clip: string | null; clipTime: number } | null {
  if (samples.length === 0) { return null; }
  const at = samples[0].seconds + time;
  let sample = samples[0];
  for (const candidate of samples) {
    if (candidate.seconds <= at + 1e-6) { sample = candidate; }
  }
  const lower = sample.presentation?.lower ?? null;
  return { sample, clip: lower?.clip ?? null, clipTime: lower ? lower.time + (at - sample.seconds) : 0 };
}

// ---------------------------------------------------------------------------------------------
// Overlays

export type LayerId =
  | "mesh" | "wireframe" | "rig" | "sockets" | "candidate-collision" | "ghost" | "game-sockets" | "game-proxy" | "game-collision" | "combat";

/** `context`: drawn for orientation only, never part of the candidate, its counts or its findings (the ghost, #1622). */
export const LAYERS: { id: LayerId; label: string; colour: string; side: "candidate" | "context" | "game" }[] = [
  { id: "mesh", label: "Mesh", colour: "#c9c1b0", side: "candidate" },
  { id: "wireframe", label: "Wireframe", colour: "#f2c14e", side: "candidate" },
  { id: "rig", label: "Rig", colour: "#ff8a3d", side: "candidate" },
  { id: "sockets", label: "Sockets", colour: "#2ec4d6", side: "candidate" },
  { id: "candidate-collision", label: "Candidate collision proxies", colour: "#36b37e", side: "candidate" },
  { id: "ghost", label: "Ghost (reference model)", colour: "#9cc8ff", side: "context" },
  { id: "game-sockets", label: "Game sockets (presentation)", colour: "#f5f5f5", side: "game" },
  { id: "game-proxy", label: "Game authored proxy", colour: "#d65db1", side: "game" },
  { id: "game-collision", label: "Game collision (simulation)", colour: "#e5484d", side: "game" },
  { id: "combat", label: "Combat volumes (hurt box, strike)", colour: "#6e7bff", side: "game" },
];

export type Overlays = Record<LayerId, boolean>;

export function defaultOverlays(): Overlays {
  return {
    mesh: true, wireframe: false, rig: false, sockets: true, "candidate-collision": true, ghost: true,
    "game-sockets": false, "game-proxy": true, "game-collision": true, combat: true,
  };
}

export function toggle(overlays: Overlays, layer: LayerId): Overlays {
  return { ...overlays, [layer]: !overlays[layer] };
}

/**
 * Whether a layer has anything to draw for this revision, and why not (#1536): a reviewer sees an absent, inapplicable or
 * invalid layer named with its reason instead of an empty overlay that is checked.
 */
export type LayerStatus = "shown" | "absent" | "not-applicable" | "invalid";
export type LayerState = { id: LayerId; status: LayerStatus; reason: string };

/** What the candidate pane draws now: objects per layer, and where its sockets come from. */
export type LayerCounts = Partial<Record<LayerId, number>> & { socketNodes?: number; socketJoints?: number; bundleSockets?: number };

export function layerStates(input: {
  candidate: CandidateManifest;
  exported: GeometryExport | null;
  exportProblem: string | null;
  subject: Subject | null;
  namedSubject: string | null;
  counts: LayerCounts;
  /** The ghost's state (#1622): drawn, or why not; without one the revision declares no reference. */
  ghost?: { status: LayerStatus; reason: string };
}): LayerState[] {
  const { candidate, exported, subject, namedSubject, counts } = input;
  const n = (id: LayerId) => counts[id] ?? 0;
  const declaredSockets = candidate.rig?.sockets ?? [];
  // Why the game layers have nothing to draw when no subject is bound.
  const noSubject: LayerState["status"] = exported && namedSubject ? "invalid" : "absent";
  const noSubjectReason = !exported
    ? input.exportProblem ?? "this revision names no game geometry export"
    : namedSubject
      ? `review_config.subject ${namedSubject} is not among the export's subjects (${exported.subjects.map((s) => s.id).join(", ")})`
      : `the export has no subject drawn as ${candidate.logicalAssetId} (it has ${exported.subjects.map((s) => s.id).join(", ")}); name one in review_config.subject`;
  const state = (id: LayerId, status: LayerStatus, reason: string): LayerState => ({ id, status, reason });

  const out: LayerState[] = [];
  out.push(n("mesh") > 0 ? state("mesh", "shown", `${n("mesh")} meshes of the drawn level`) : state("mesh", "invalid", "no level of the candidate could be loaded"));
  out.push(n("wireframe") > 0 ? state("wireframe", "shown", "the drawn level's triangles") : state("wireframe", "invalid", "no level of the candidate could be loaded"));
  out.push(n("rig") > 0 ? state("rig", "shown", "the skinned meshes' skeleton") : state("rig", "absent", "the candidate has no skinned mesh"));

  if ((counts.socketNodes ?? 0) > 0) {
    out.push(state("sockets", "shown", `${counts.socketNodes} socket.* nodes of the candidate`));
  } else if ((counts.socketJoints ?? 0) > 0) {
    out.push(state("sockets", "shown", `the candidate's ${counts.socketJoints} declared socket joints (rig.sockets): its levels carry no socket.* nodes, so the offsets on them are the game's (Game sockets)`));
  } else if (declaredSockets.length > 0) {
    out.push(state("sockets", "invalid", `the candidate declares sockets on ${declaredSockets.join(", ")}, none of which is a node of its levels`));
  } else {
    out.push(state("sockets", "absent", "the candidate declares no sockets"));
  }

  const collision = candidate.collision;
  if (n("candidate-collision") > 0) {
    out.push(state("candidate-collision", "shown", `${n("candidate-collision")} declared proxies`));
  } else if (!collision || collision.declaration === "none" || !(collision.proxies?.length)) {
    out.push(state("candidate-collision", "absent", `the candidate declares no collision proxies${collision?.reason ? `: ${collision.reason}` : ""}`));
  } else {
    out.push(state("candidate-collision", "invalid", `${collision.proxies.length} proxies are declared but none could be drawn (an unsupported shape or a target node the levels lack)`));
  }
  out.push(input.ghost
    ? state("ghost", input.ghost.status, input.ghost.reason)
    : state("ghost", "absent", "the revision declares no reference model (review_config.reference)"));

  if (!subject) {
    for (const id of ["game-sockets", "game-proxy", "game-collision", "combat"] as const) { out.push(state(id, noSubject, noSubjectReason)); }
    return out;
  }
  const bundle = subject.presentation?.bundle?.sockets ?? [];
  if (subject.kind === "prop") {
    out.push(state("game-sockets", "not-applicable", "the export names presentation sockets for figures, not props"));
  } else if (n("game-sockets") > 0) {
    out.push(state("game-sockets", "shown", `${n("game-sockets")} of the bundle's ${bundle.length} sockets, placed on the candidate's joint of that name`));
  } else if (bundle.length === 0) {
    out.push(state("game-sockets", "absent", `the export's subject ${subject.id} has no bundle sockets`));
  } else {
    out.push(state("game-sockets", "invalid", `none of the bundle sockets' joints (${[...new Set(bundle.map((s) => s.joint))].join(", ")}) is a node of the candidate's levels`));
  }

  if (subject.kind === "prop") {
    out.push(n("game-proxy") > 0 ? state("game-proxy", "shown", "the prop's authored collision parts, asset frame") : state("game-proxy", "absent", "the export has no authored proxy for this prop"));
    out.push(n("game-collision") > 0 ? state("game-collision", "shown", "the prop's simulated mesh, moved back to its asset frame") : state("game-collision", "absent", "the export has no simulated mesh for this prop"));
    out.push(state("combat", "not-applicable", "a prop has no hurt box or strike"));
    return out;
  }
  out.push(state("game-proxy", "not-applicable", "the game authors collision proxies for props only; a figure's game shapes are its movement capsule (Game collision) and hurt box (Combat volumes)"));
  const samples = subject.samples ?? [];
  if (samples.length === 0) {
    out.push(state("game-collision", "absent", `the export has no samples of ${subject.id}`));
    out.push(state("combat", "absent", `the export has no samples of ${subject.id}`));
    return out;
  }
  out.push(state("game-collision", "shown", "the movement capsule at the current game sample (with a candidate clip: the sample that plays it, else at rest)"));
  const striking = samples.filter((sample) => sample.simulation.strike).map((sample) => sample.tick);
  const contact = exported?.checks?.contactTick;
  out.push(state("combat", "shown", striking.length
    ? `the hurt volumes at every sample; while a strike is pending (ticks ${Math.min(...striking)}–${Math.max(...striking)}) its traced slash, the frames its blade has passed solid and the rest of the cut as thin lines, all of it magenta at contact${contact !== undefined ? ` (tick ${contact})` : ""} with the follow-through fainter; a jumping strike's slam sector instead`
    : "the hurt box at every sample; no sample has a pending strike"));
  return out;
}

/**
 * The reference model the revision's review configuration declares (#1622), if any: `review_config.reference` names one
 * of the revision's artifacts, as a string or `{ artifact, asset?, note? }`, such as the body a garment is worn on. It is
 * context for the reviewer only: drawn as a translucent ghost, never part of the candidate manifest, its counts or checks.
 */
export type ReferenceModel = { artifact: string; asset: string | null; note: string | null; ref: { name: string; sha256: string; bytes: number } | null };

export function referenceModel(
  reviewConfig: Record<string, unknown> | null | undefined,
  artifacts: { name: string; sha256: string; bytes: number }[],
): ReferenceModel | { problem: string } | null {
  const value = reviewConfig?.reference;
  if (value === undefined || value === null) { return null; }
  const declared = typeof value === "string" ? { artifact: value } : typeof value === "object" && !Array.isArray(value) ? value as Record<string, unknown> : null;
  if (!declared || typeof declared.artifact !== "string" || declared.artifact === "") {
    return { problem: "review_config.reference must name an artifact: a string or { artifact, asset?, note? }" };
  }
  const ref = artifacts.find((each) => each.name === declared.artifact) ?? null;
  return {
    artifact: declared.artifact,
    asset: typeof declared.asset === "string" ? declared.asset : null,
    note: typeof declared.note === "string" ? declared.note : null,
    ref: ref && { name: ref.name, sha256: ref.sha256, bytes: ref.bytes },
  };
}

/**
 * How the ghost follows the candidate (#1622): its joints the candidate has under the same parent (`shared`: a garment on
 * the body's whole skeleton) take that joint's local transform; a joint of the same name under another parent is where a
 * socket-attached piece meets the model (`anchors`: a hairstyle's or beard's root `Head`, which the figure's socket lands
 * on the body's `Head`), so the whole ghost is placed to make the two coincide. A parent of `null` is the file's scene.
 */
export function ghostPairing(
  ghost: { name: string; parent: string | null }[],
  candidate: Map<string, string | null>,
): { shared: string[]; anchors: string[] } {
  const shared: string[] = [];
  const anchors: string[] = [];
  for (const joint of ghost) {
    if (!candidate.has(joint.name)) { continue; }
    (candidate.get(joint.name) === joint.parent ? shared : anchors).push(joint.name);
  }
  return { shared, anchors };
}

/** The subject the revision's review configuration names, if any (`review_config.subject`). */
export function namedSubject(reviewConfig: Record<string, unknown> | null | undefined): string | null {
  return typeof reviewConfig?.subject === "string" ? reviewConfig.subject : null;
}

/**
 * The clip libraries a revision plays (#1436): those the candidate names among its sources (role `clip-library`, by
 * digest) and those its review configuration adds by artifact name (`clip_libraries`), once each. A library the revision
 * did not submit is listed without a reference.
 */
export function clipLibraries(
  candidate: CandidateManifest,
  artifacts: { name: string; sha256: string }[],
  reviewConfig: Record<string, unknown> | null | undefined,
): { source: string; name: string | null; sha256: string | null }[] {
  const named = reviewConfig?.clip_libraries;
  const wanted = [
    ...(candidate.sources ?? []).filter((each) => each.role === "clip-library").map((source) => ({ source: source.sha256, ref: artifacts.find((a) => a.sha256 === source.sha256) })),
    ...(Array.isArray(named) ? named : []).map((name) => ({ source: String(name), ref: artifacts.find((a) => a.name === String(name)) })),
  ];
  const seen = new Set<string>();
  const out: { source: string; name: string | null; sha256: string | null }[] = [];
  for (const { source, ref } of wanted) {
    if (ref && seen.has(ref.sha256)) { continue; }
    if (ref) { seen.add(ref.sha256); }
    out.push({ source, name: ref?.name ?? null, sha256: ref?.sha256 ?? null });
  }
  return out;
}

// ---------------------------------------------------------------------------------------------
// Anchors: a view as a comment anchor and back

export type CameraView = { kind: "game" | "orbit"; distance: number; fov: number; azimuth: number; elevation: number };
export type View = {
  lod: number;
  forcedLod: number | null;
  camera: CameraView;
  timeline: TimelineState;
  sampleId: string | null;
  overlays: Overlays;
};

const r1 = (value: number) => Math.round(value * 10) / 10;

export function cameraText(camera: CameraView): string {
  const base = `${camera.kind} d=${r1(camera.distance)}m fov=${Math.round(camera.fov)}`;
  return camera.kind === "orbit" ? `${base} az=${Math.round(camera.azimuth)} el=${Math.round(camera.elevation)}` : base;
}

export function parseCamera(text: string | undefined): Partial<CameraView> | null {
  if (!text) { return null; }
  const match = text.match(/^(game|orbit)\b/);
  if (!match) { return null; }
  const out: Partial<CameraView> = { kind: match[1] as CameraView["kind"] };
  for (const [, key, value] of text.matchAll(/(d|fov|az|el)=(-?[\d.]+)/g)) {
    const n = Number(value);
    if (key === "d") { out.distance = n; } else if (key === "fov") { out.fov = n; } else if (key === "az") { out.azimuth = n; } else { out.elevation = n; }
  }
  return out;
}

/** The anchor a comment on the current view carries (the service keeps it opaque). */
export function anchorFor(view: View): Anchor {
  const anchor: Anchor = { lod: view.lod, camera: cameraText(view.camera) };
  if (view.timeline.mode === "game" && view.sampleId) { anchor.component = `game-sample:${view.sampleId}`; }
  if (view.timeline.clip) { anchor.clip = view.timeline.clip; }
  if (view.timeline.clip || view.timeline.mode === "game") { anchor.time_ms = Math.round(view.timeline.time * 1000); }
  const layers = LAYERS.filter((layer) => view.overlays[layer.id] && layer.id !== "mesh").map((layer) => layer.id);
  if (layers.length) { anchor.layer = layers.join(","); }
  return anchor;
}

/** What an anchor asks the viewer to show again; parts it does not name stay as they are. */
export type ViewRequest = {
  lod: number | null;
  camera: Partial<CameraView> | null;
  clip: string | null;
  gameState: string | null;
  sampleId: string | null;
  time: number | null;
  layers: LayerId[] | null;
};

export function requestFrom(anchor: Anchor): ViewRequest {
  const sample = anchor.component?.startsWith("game-sample:") ? anchor.component.slice("game-sample:".length) : null;
  const known = new Set(LAYERS.map((layer) => layer.id as string));
  const layers = anchor.layer ? anchor.layer.split(",").map((part) => part.trim()).filter((part) => known.has(part)) as LayerId[] : null;
  return {
    lod: anchor.lod ?? null,
    camera: parseCamera(anchor.camera),
    clip: anchor.clip ?? null,
    gameState: sample ? sample.replace(/-\d+$/, "") : null,
    sampleId: sample,
    time: anchor.time_ms !== undefined ? anchor.time_ms / 1000 : null,
    layers: layers && layers.length ? layers : null,
  };
}

// ---------------------------------------------------------------------------------------------
// Comparison and validation: findings, never changes

export type Box = { min: Vec3; max: Vec3 };
export type Status = "match" | "mismatch" | "by-design" | "unsupported" | "info";
export type Finding = { status: Status; layer: string; pose: string; what: string; detail: string };

export function boxOf(points: readonly (readonly number[])[]): Box {
  const min: Vec3 = [Infinity, Infinity, Infinity];
  const max: Vec3 = [-Infinity, -Infinity, -Infinity];
  for (const p of points) {
    for (let i = 0; i < 3; i++) { min[i] = Math.min(min[i], p[i]); max[i] = Math.max(max[i], p[i]); }
  }
  return { min, max };
}

export function union(boxes: Box[]): Box | null {
  return boxes.length ? boxOf(boxes.flatMap((box) => [box.min, box.max])) : null;
}

/** The largest distance between corresponding faces of two boxes, and which face. */
export function boxDelta(a: Box, b: Box): { delta: number; face: string } {
  const faces = ["−X", "−Y", "−Z", "+X", "+Y", "+Z"];
  let delta = 0;
  let face = faces[0];
  for (let i = 0; i < 3; i++) {
    for (const [side, d] of [[i, Math.abs(a.min[i] - b.min[i])], [i + 3, Math.abs(a.max[i] - b.max[i])]] as const) {
      if (d > delta) { delta = d; face = faces[side]; }
    }
  }
  return { delta, face };
}

const cm = (metres: number) => `${(metres * 100).toFixed(1)} cm`;

/** Shapes that should coincide (the same asset's proxies): a mismatch past the tolerance. */
export function compareCoincide(layer: string, pose: string, what: string, candidate: Box, game: Box, toleranceM = 0.02): Finding {
  const { delta, face } = boxDelta(candidate, game);
  return {
    status: delta <= toleranceM ? "match" : "mismatch",
    layer,
    pose,
    what,
    detail: delta <= toleranceM ? `within ${cm(toleranceM)} (largest ${cm(delta)})` : `${cm(delta)} apart at ${face} (tolerance ${cm(toleranceM)})`,
  };
}

/** Shapes the game deliberately keeps different (a body box against per-limb proxies): shown, never judged. */
export function compareByDesign(layer: string, pose: string, what: string, candidate: Box, game: Box, why: string): Finding {
  const { delta, face } = boxDelta(candidate, game);
  return { status: "by-design", layer, pose, what, detail: `${cm(delta)} apart at ${face}; ${why}` };
}

export function compareClips(candidateClips: Map<string, number>, gameClips: GameClip[]): Finding[] {
  const findings: Finding[] = [];
  for (const clip of gameClips) {
    const duration = candidateClips.get(clip.name);
    if (duration === undefined) {
      findings.push({ status: "unsupported", layer: "presentation", pose: "—", what: `clip ${clip.name}`, detail: "the game plays it; the candidate has no clip of that name" });
      continue;
    }
    const off = Math.abs(duration - clip.durationSeconds);
    findings.push({
      status: off <= FRAME_SECONDS ? "match" : "mismatch",
      layer: "presentation",
      pose: "—",
      what: `clip ${clip.name} duration`,
      detail: `candidate ${duration.toFixed(3)} s, game ${clip.durationSeconds.toFixed(3)} s${clip.contact ? `; contact at ${clip.contact.seconds} s (${clip.contact.joint})` : ""}`,
    });
  }
  return findings;
}

export type Measured = { level: number; triangles: number; vertices: number; materials: string[]; bones: number };
export type Validation = { ok: boolean; what: string; detail: string };

/** Counts measured from the loaded bytes against what the candidate manifest declares. */
export function validateCounts(candidate: CandidateManifest, measured: Measured[]): Validation[] {
  const out: Validation[] = [];
  for (const declared of candidate.lods) {
    const got = measured.find((m) => m.level === declared.level);
    if (!got) { out.push({ ok: false, what: `LOD${declared.level}`, detail: `${declared.path} was not loaded` }); continue; }
    const same = got.triangles === declared.triangles && got.vertices === declared.vertices &&
      [...got.materials].sort().join() === [...declared.materials].sort().join();
    out.push({
      ok: same,
      what: `LOD${declared.level} counts`,
      detail: same
        ? `${got.triangles} triangles, ${got.vertices} vertices, ${got.materials.length} materials, ${got.bones} bones, as declared`
        : `measured ${got.triangles}/${got.vertices}/${got.materials.join(",")} against declared ${declared.triangles}/${declared.vertices}/${declared.materials.join(",")} (triangles/vertices/materials)`,
    });
  }
  const sorted = [...candidate.lods].sort((a, b) => a.level - b.level);
  const ordered = sorted.every((lod, i) => i === 0 || (lod.switchDistanceM ?? 0) > (sorted[i - 1].switchDistanceM ?? 0));
  out.push({ ok: ordered, what: "LOD switch distances", detail: sorted.map((lod) => `LOD${lod.level} ${lod.switchDistanceM ?? 0} m`).join(" → ") });
  if (candidate.rig && candidate.rig.joints > 0) {
    const bones = measured.find((m) => m.level === 0)?.bones ?? 0;
    out.push({ ok: bones === candidate.rig.joints, what: "rig", detail: `${bones} bones measured, ${candidate.rig.joints} declared` });
  }
  return out;
}
