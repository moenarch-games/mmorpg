import { describe, expect, test } from "bun:test";

import {
  advance, anchorFor, boxOf, candidateFrame, chooseLod, compareByDesign, compareClips, compareCoincide, defaultOverlays, FRAME_SECONDS,
  clipLibraries, gameSequence, ghostPairing, layerStates, lodDistances, matchSubject, namedSubject, parseGeometryExport, referenceModel, requestFrom, sampleAt, scrub, step, timeline, toggle, toReviewFrame,
  unplace, validateCounts, type CandidateManifest, type GeometryExport, type Sample, type View,
} from "./review";

const close = (a: readonly number[], b: readonly number[], digits = 6) => a.forEach((value, i) => expect(value).toBeCloseTo(b[i], digits));

describe("common frame", () => {
  test("simulation units are metres at the sample's feet, turned back by the facing", () => {
    close(toReviewFrame(100, [0, 90, 473], [0, 0, 473], 0), [0, 0.9, 0]);
    // Facing +X (a quarter turn: yaw turns +Z toward +X): a point 1 m ahead is +Z in the review frame.
    close(toReviewFrame(100, [100, 0, 0], [0, 0, 0], Math.PI / 2), [0, 0, 1]);
  });

  test("a placed prop's simulation mesh goes back to its asset frame", () => {
    // settlement.props.barrel: the authored corner (−31, 0, 31) placed at yaw 45° lands on (0, 0, 43).
    const corner = unplace(100, [-300 + 0, 0, 150 + 43], [-300, 0, 150], Math.PI / 4);
    close(corner, [-0.304, 0, 0.304], 3);
  });

  test("candidate units and axes are converted explicitly, and unknown ones are reported", () => {
    const metres = candidateFrame({ frames: { coordinateSystem: "right-handed-y-up", unit: "meter" } } as CandidateManifest);
    expect(metres).toMatchObject({ metresPerUnit: 1, zUp: false, supported: true });
    const centimetres = candidateFrame({ frames: { coordinateSystem: "right-handed-z-up", unit: "centimeter" } } as CandidateManifest);
    expect(centimetres).toMatchObject({ metresPerUnit: 0.01, zUp: true, supported: true });
    expect(candidateFrame({ frames: { coordinateSystem: "left-handed-y-up", unit: "furlong" } } as CandidateManifest).supported).toBe(false);
  });
});

describe("LOD", () => {
  const levels = [{ level: 0, switchDistanceM: null }, { level: 1, switchDistanceM: 25 }];

  test("automatic LOD switches at the declared distance; forced LOD ignores the distance", () => {
    expect(chooseLod(levels, 5, null)).toBe(0);
    expect(chooseLod(levels, 24.9, null)).toBe(0);
    expect(chooseLod(levels, 25, null)).toBe(1);
    expect(chooseLod(levels, 100, 0)).toBe(0);
    expect(chooseLod(levels, 1, 1)).toBe(1);
  });

  test("matched screenshot distances straddle the first switch", () => {
    const d = lodDistances(levels, [{ distanceM: 6 }, { distanceM: 40 }]);
    expect(d.near).toBeLessThan(d.switch);
    expect(d.switch).toBe(25);
    expect(d.far).toBeGreaterThan(d.switch);
    expect(chooseLod(levels, d.near, null)).toBe(0);
    expect(chooseLod(levels, d.far, null)).toBe(1);
  });
});

describe("timeline", () => {
  test("one clock: play, frame steps, scrub and speed", () => {
    let t = timeline({ mode: "clip", clip: "Dagger_Stab_R", duration: 0.5, playing: true, speed: 0.5 });
    t = advance(t, 0.2);
    expect(t.time).toBeCloseTo(0.1);
    t = step(t, 3);
    expect(t.playing).toBe(false);
    expect(t.time).toBeCloseTo(9 * FRAME_SECONDS);
    expect(step(t, -20).time).toBeCloseTo(0.5 - 11 * FRAME_SECONDS); // loops back over the start
    expect(scrub(t, 0.75).time).toBeCloseTo(0.25);
    expect(advance({ ...t, playing: false }, 1).time).toBe(t.time);
  });

  test("a game sequence plays the presenter's clip from each sample", () => {
    const sample = (tick: number, time: number): Sample => ({
      id: `attack-${tick}`, state: "attack", tick, seconds: tick / 60,
      simulation: {} as Sample["simulation"],
      presentation: { lower: { clip: "Dagger_Stab_R", time }, upper: { clip: "Dagger_Idle_Loop", time: 0 }, layers: [], heightMetres: 1.8, rootFeetMetres: [0, 0, 0] },
      camera: null,
    });
    const subject = { id: "s", kind: "humanoid", samples: [sample(122, 0.0), sample(121, 0), sample(135, 0.227)] };
    const sequence = gameSequence(subject, "attack");
    expect(sequence.map((s) => s.tick)).toEqual([121, 122, 135]);
    const at = sampleAt(sequence, (130 - 121) / 60)!;
    expect(at.sample.tick).toBe(122);
    expect(at.clip).toBe("Dagger_Stab_R");
    expect(at.clipTime).toBeCloseTo(8 / 60);
    expect(sampleAt(sequence, 14 / 60)!.sample.tick).toBe(135);
  });
});

describe("overlays and anchors", () => {
  const view: View = {
    lod: 1,
    forcedLod: 1,
    camera: { kind: "orbit", distance: 12.34, fov: 50, azimuth: 30.2, elevation: 14.8 },
    timeline: timeline({ mode: "game", state: "attack", time: 0.2333, duration: 0.3 }),
    sampleId: "attack-14",
    overlays: toggle(toggle(defaultOverlays(), "rig"), "game-proxy"),
  };

  test("overlay toggles are independent", () => {
    const overlays = defaultOverlays();
    const rig = toggle(overlays, "rig");
    expect(rig.rig).toBe(!overlays.rig);
    expect({ ...rig, rig: overlays.rig }).toEqual(overlays);
  });

  test("a view becomes an anchor and the anchor asks for the same view", () => {
    const anchor = anchorFor(view);
    expect(anchor).toEqual({
      lod: 1,
      camera: "orbit d=12.3m fov=50 az=30 el=15",
      component: "game-sample:attack-14",
      time_ms: 233,
      layer: "rig,sockets,candidate-collision,ghost,game-collision,combat",
    });
    const request = requestFrom(anchor);
    expect(request.lod).toBe(1);
    expect(request.camera).toEqual({ kind: "orbit", distance: 12.3, fov: 50, azimuth: 30, elevation: 15 });
    expect(request.gameState).toBe("attack");
    expect(request.time).toBeCloseTo(0.233);
    expect(request.layers).toEqual(["rig", "sockets", "candidate-collision", "ghost", "game-collision", "combat"]);
    expect(requestFrom({ layer: "unknown-layer" }).layers).toBeNull();
  });
});

describe("comparison", () => {
  const authored = boxOf([[-0.31, 0, -0.31], [0.31, 0.9, 0.31]]);

  test("the same asset's proxies coincide or are a mismatch", () => {
    expect(compareCoincide("game-proxy", "rest", "proxy", boxOf([[-0.31, 0, -0.31], [0.31, 0.9, 0.31]]), authored).status).toBe("match");
    const wrong = compareCoincide("game-proxy", "rest", "proxy", boxOf([[-0.37, 0, -0.45], [0.53, 1.2, 0.45]]), authored);
    expect(wrong.status).toBe("mismatch");
    expect(wrong.detail).toContain("30.0 cm apart at +Y");
  });

  test("shapes the game keeps different are shown, never judged", () => {
    expect(compareByDesign("combat", "attack", "mesh ↔ hurt box", authored, boxOf([[-0.3, 0, -0.3], [0.3, 1.8, 0.3]]), "no per-bone volumes").status).toBe("by-design");
  });

  test("clips the game plays are checked against the candidate's", () => {
    const findings = compareClips(new Map([["Dagger_Stab_R", 0.5], ["Idle_Loop", 2.0]]), [
      { name: "Dagger_Stab_R", durationSeconds: 0.5, loop: false, contact: { joint: "hand_r", seconds: 0.2167 } },
      { name: "Idle_Loop", durationSeconds: 2.5, loop: true, contact: null },
      { name: "Run_Fwd_Loop", durationSeconds: 0.6, loop: true, contact: null },
    ]);
    expect(findings.map((f) => f.status)).toEqual(["match", "mismatch", "unsupported"]);
  });

  test("measured counts are checked against the candidate manifest", () => {
    const candidate = {
      logicalAssetId: "settlement.props.barrel",
      artifacts: [],
      lods: [
        { level: 0, path: "lod0.glb", switchDistanceM: null, triangles: 192, vertices: 165, materials: ["barrel-wood"] },
        { level: 1, path: "lod1.glb", switchDistanceM: 25, triangles: 48, vertices: 45, materials: ["barrel-wood"] },
      ],
    } as CandidateManifest;
    const rows = validateCounts(candidate, [
      { level: 0, triangles: 192, vertices: 165, materials: ["barrel-wood"], bones: 0 },
      { level: 1, triangles: 50, vertices: 45, materials: ["barrel-wood"], bones: 0 },
    ]);
    expect(rows.map((row) => row.ok)).toEqual([true, false, true]);
  });

  test("a candidate is matched to the export's subject by asset key or figure bundle", () => {
    const exported = {
      subjects: [
        { id: "humanoid.player.ranger.male.standard", kind: "humanoid", presentation: { bundle: { bundle: "humanoid.ranger.male", clips: [], sockets: [] } } },
        { id: "prop.settlement.props.barrel", kind: "prop", asset: "settlement.props.barrel" },
      ],
    } as unknown as GeometryExport;
    expect(matchSubject({ logicalAssetId: "settlement.props.barrel" } as CandidateManifest, exported)?.kind).toBe("prop");
    expect(matchSubject({ logicalAssetId: "humanoid.ranger.male" } as CandidateManifest, exported)?.kind).toBe("humanoid");
    expect(matchSubject({ logicalAssetId: "fixture.static-crate" } as CandidateManifest, exported)).toBeNull();
    // A composite figure the export does not name is compared with the subject its review configuration names (#1436).
    const dressed = { logicalAssetId: "humanoid.ranger.male.dressed" } as CandidateManifest;
    expect(matchSubject(dressed, exported)).toBeNull();
    expect(matchSubject(dressed, exported, "humanoid.player.ranger.male.standard")?.kind).toBe("humanoid");
    expect(matchSubject(dressed, exported, "humanoid.player.nobody")).toBeNull();
    expect(parseGeometryExport('{"format":"other"}').problem).toContain("not mmorpg-gameplay-geometry");
  });
});

// The hosted review of the dressed male Ranger (#1536): a composite figure with no clips or socket nodes of its own,
// clip libraries among its sources and in the review configuration, and the export subject the configuration names.
describe("composite figure review (#1536)", () => {
  const ranger = {
    logicalAssetId: "humanoid.ranger.male.dressed",
    artifacts: [],
    lods: [],
    rig: { animations: [], joints: 65, skins: 12, sockets: ["Head", "hand_l", "hand_r", "spine_03"] },
    collision: { declaration: "none", reason: "The game owns the Ranger's movement and hit/hurt volumes" },
    sources: [
      { role: "body-gltf", sha256: "b0" },
      { role: "clip-library", sha256: "base" },
      { role: "clip-library", sha256: "strike" },
      { role: "clip-library", sha256: "bow" },
    ],
  } as unknown as CandidateManifest;
  const artifacts = [
    { name: "clips/humanoid.body.male.clips.base.glb", sha256: "base" },
    { name: "clips/humanoid.body.male.clips.bow.glb", sha256: "bow" },
    { name: "clips/humanoid.body.male.clips.dagger.glb", sha256: "dagger" },
    { name: "clips/humanoid.body.male.clips.strike.glb", sha256: "strike" },
    { name: "lod0.glb", sha256: "lod0" },
  ];
  const reviewConfig = { subject: "humanoid.player.ranger.male.standard", clip_libraries: ["clips/humanoid.body.male.clips.dagger.glb", "clips/humanoid.body.male.clips.base.glb"] };
  const strike = { apexFeetUnits: [0, 0, 0], facingRadians: 0, reachUnits: 150, halfWidthRadians: 1, bandUnits: [0, 180], contactTick: 135, ticksToContact: 0, slash: null };
  const sample = (id: string, tick: number, striking: boolean) => ({
    id, state: id.replace(/-\d+$/, ""), tick, seconds: tick / 60,
    simulation: {
      feetUnits: [0, 0, 0], centreUnits: [0, 90, 0], facingRadians: 0,
      movementCollider: { shape: "capsule", centreUnits: [0, 90, 0], halfSegmentUnits: 60, radiusUnits: 30, axis: "+Y" },
      hurtVolume: { shape: "aabb", centreUnits: [0, 90, 0], halfExtentsUnits: [30, 90, 30] },
      strike: striking ? strike : null,
    },
    presentation: null, camera: null,
  });
  const exported = {
    format: "mmorpg-gameplay-geometry", schemaVersion: 1, checks: { contactTick: 135 },
    subjects: [
      {
        id: "humanoid.player.ranger.male.standard", kind: "humanoid",
        presentation: { bundle: { bundle: "humanoid.ranger.male", clips: [], sockets: [{ id: "hand_r.weapon", joint: "hand_r", translation: [0, 0, 0], rotation: [0, 0, 0, 1] }] } },
        samples: [sample("idle-00", 11, false), sample("attack-00", 122, true), sample("attack-13", 135, true), sample("attack-14", 136, false)],
      },
      { id: "prop.settlement.props.barrel", kind: "prop", asset: "settlement.props.barrel" },
    ],
  } as unknown as GeometryExport;
  const drawn = { mesh: 12, wireframe: 12, rig: 1, sockets: 4, socketJoints: 4, "candidate-collision": 0, "game-sockets": 1, "game-proxy": 0, "game-collision": 1, combat: 3 };

  test("plays every clip library its sources name and its review configuration adds, once each", () => {
    expect(clipLibraries(ranger, artifacts, reviewConfig).map((each) => each.name)).toEqual([
      "clips/humanoid.body.male.clips.base.glb",
      "clips/humanoid.body.male.clips.strike.glb",
      "clips/humanoid.body.male.clips.bow.glb",
      "clips/humanoid.body.male.clips.dagger.glb",
    ]);
    // A library the candidate names but the revision did not submit is listed, without bytes to play.
    const missing = clipLibraries(ranger, artifacts.filter((a) => a.sha256 !== "bow"), {});
    expect(missing.map((each) => each.sha256)).toEqual(["base", "strike", null]);
  });

  test("binds the export subject the review configuration names", () => {
    expect(namedSubject(reviewConfig)).toBe("humanoid.player.ranger.male.standard");
    expect(namedSubject({})).toBeNull();
    expect(matchSubject(ranger, exported, namedSubject(reviewConfig))?.id).toBe("humanoid.player.ranger.male.standard");
  });

  test("every layer is drawn or says why not", () => {
    const subject = matchSubject(ranger, exported, namedSubject(reviewConfig));
    const states = Object.fromEntries(layerStates({ candidate: ranger, exported, exportProblem: null, subject, namedSubject: namedSubject(reviewConfig), counts: drawn }).map((s) => [s.id, s]));
    expect(Object.keys(states).sort()).toEqual(["candidate-collision", "combat", "game-collision", "game-proxy", "game-sockets", "ghost", "mesh", "rig", "sockets", "wireframe"]);
    for (const id of ["mesh", "wireframe", "rig", "sockets", "game-sockets", "game-collision", "combat"]) { expect(states[id].status).toBe("shown"); }
    expect(states.sockets.reason).toContain("declared socket joints");
    expect(states["candidate-collision"].status).toBe("absent");
    expect(states["candidate-collision"].reason).toContain("The game owns");
    expect(states["game-proxy"].status).toBe("not-applicable");
    // Combat names the strike's active window and contact, from the samples, not invented.
    expect(states.combat.reason).toContain("ticks 122–135");
    expect(states.combat.reason).toContain("tick 135");
  });

  test("an unbound subject marks the game layers absent or invalid, with the reason", () => {
    const unnamed = layerStates({ candidate: ranger, exported, exportProblem: null, subject: matchSubject(ranger, exported), namedSubject: null, counts: drawn });
    for (const state of unnamed.filter((s) => ["game-sockets", "game-proxy", "game-collision", "combat"].includes(s.id))) {
      expect(state.status).toBe("absent");
      expect(state.reason).toContain("name one in review_config.subject");
    }
    const wrong = layerStates({ candidate: ranger, exported, exportProblem: null, subject: matchSubject(ranger, exported, "humanoid.nobody"), namedSubject: "humanoid.nobody", counts: drawn });
    expect(wrong.find((s) => s.id === "combat")).toMatchObject({ status: "invalid" });
    const none = layerStates({ candidate: ranger, exported: null, exportProblem: "this revision names no game geometry export", subject: null, namedSubject: null, counts: drawn });
    expect(none.find((s) => s.id === "game-collision")?.reason).toBe("this revision names no game geometry export");
    // Declared socket joints the levels lack are invalid, not an empty checked overlay.
    const noJoints = layerStates({ candidate: ranger, exported, exportProblem: null, subject: null, namedSubject: null, counts: { ...drawn, sockets: 0, socketJoints: 0 } });
    expect(noJoints.find((s) => s.id === "sockets")?.status).toBe("invalid");
  });
});

describe("reference model ghost (#1622)", () => {
  const artifacts = [
    { name: "lod0.glb", sha256: "a".repeat(64), bytes: 10 },
    { name: "reference/humanoid.body.male.lod0.glb", sha256: "b".repeat(64), bytes: 20 },
  ];

  test("review_config.reference names a submitted artifact, as a string or an object", () => {
    expect(referenceModel({}, artifacts)).toBeNull();
    expect(referenceModel({ reference: "reference/humanoid.body.male.lod0.glb" }, artifacts)).toEqual({
      artifact: "reference/humanoid.body.male.lod0.glb", asset: null, note: null, ref: artifacts[1],
    });
    expect(referenceModel({ reference: { artifact: "reference/humanoid.body.male.lod0.glb", asset: "humanoid.body.male", note: "LOD 0" } }, artifacts)).toMatchObject({
      asset: "humanoid.body.male", note: "LOD 0", ref: { sha256: "b".repeat(64) },
    });
    // Named but not submitted: declared, without bytes to draw.
    expect(referenceModel({ reference: "missing.glb" }, artifacts)).toMatchObject({ artifact: "missing.glb", ref: null });
    expect(referenceModel({ reference: { asset: "humanoid.body.male" } }, artifacts)).toHaveProperty("problem");
    expect(referenceModel({ reference: 3 }, artifacts)).toHaveProperty("problem");
  });

  test("a garment's joints pose the ghost; a socket-attached piece's root joint places it", () => {
    const body = [
      { name: "Armature", parent: null }, { name: "root", parent: "Armature" }, { name: "neck_01", parent: "root" },
      { name: "Head", parent: "neck_01" }, { name: "hand_r", parent: "root" },
    ];
    // Trousers on the body's whole skeleton: every joint they share sits under the same parent.
    const garment = new Map<string, string | null>([["Armature", null], ["root", "Armature"], ["neck_01", "root"], ["Head", "neck_01"], ["Trousers", null]]);
    expect(ghostPairing(body, garment)).toEqual({ shared: ["Armature", "root", "neck_01", "Head"], anchors: [] });
    // A hairstyle: its own Head joint at the file's root, its chain below it.
    const hair = new Map<string, string | null>([["Hair_Long", null], ["Head", null], ["hair_back_01", "Head"]]);
    expect(ghostPairing(body, hair)).toEqual({ shared: [], anchors: ["Head"] });
    expect(ghostPairing(body, new Map([["crate", null]]))).toEqual({ shared: [], anchors: [] });
  });

  test("the ghost layer is on by default, absent without a reference and says why it is not drawn", () => {
    expect(defaultOverlays().ghost).toBe(true);
    const candidate = { logicalAssetId: "humanoid-clothing.ranger.trousers.male", lods: [] } as unknown as CandidateManifest;
    const base = { candidate, exported: null, exportProblem: null, subject: null, namedSubject: null, counts: {} };
    expect(layerStates(base).find((s) => s.id === "ghost")).toMatchObject({ status: "absent", reason: expect.stringContaining("review_config.reference") });
    expect(layerStates({ ...base, ghost: { status: "shown", reason: "humanoid.body.male" } }).find((s) => s.id === "ghost")?.status).toBe("shown");
    expect(layerStates({ ...base, ghost: { status: "invalid", reason: "not submitted" } }).find((s) => s.id === "ghost")).toMatchObject({ status: "invalid", reason: "not submitted" });
  });
});
