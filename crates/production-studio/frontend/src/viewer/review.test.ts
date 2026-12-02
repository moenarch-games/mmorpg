import { describe, expect, test } from "bun:test";

import {
  advance, anchorFor, boxOf, candidateFrame, chooseLod, compareByDesign, compareClips, compareCoincide, defaultOverlays, FRAME_SECONDS,
  gameSequence, lodDistances, matchSubject, parseGeometryExport, requestFrom, sampleAt, scrub, step, timeline, toggle, toReviewFrame,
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
      layer: "rig,sockets,candidate-collision,game-collision,combat",
    });
    const request = requestFrom(anchor);
    expect(request.lod).toBe(1);
    expect(request.camera).toEqual({ kind: "orbit", distance: 12.3, fov: 50, azimuth: 30, elevation: 15 });
    expect(request.gameState).toBe("attack");
    expect(request.time).toBeCloseTo(0.233);
    expect(request.layers).toEqual(["rig", "sockets", "candidate-collision", "game-collision", "combat"]);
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

describe("textures the review cannot transcode", () => {
  test("a GLB with KTX2 textures keeps its geometry and drops its images and the extension", async () => {
    const { withoutKtx2 } = await import("./scene");
    const glb = (json: object) => {
      const text = new TextEncoder().encode(JSON.stringify(json));
      const padded = (text.byteLength + 3) & ~3;
      const out = new Uint8Array(20 + padded + 12);
      const view = new DataView(out.buffer);
      view.setUint32(0, 0x46546c67, true);
      view.setUint32(4, 2, true);
      view.setUint32(8, out.byteLength, true);
      view.setUint32(12, padded, true);
      view.setUint32(16, 0x4e4f534a, true);
      out.fill(0x20, 20, 20 + padded);
      out.set(text, 20);
      view.setUint32(20 + padded, 4, true);
      view.setUint32(24 + padded, 0x004e4942, true);
      return out.buffer;
    };
    const read = (bytes: ArrayBuffer) => JSON.parse(new TextDecoder().decode(new Uint8Array(bytes, 20, new DataView(bytes).getUint32(12, true))));
    const plain = glb({ asset: { version: "2.0" }, extensionsUsed: ["KHR_mesh_quantization"] });
    expect(withoutKtx2(plain)).toBe(plain);
    const textured = read(withoutKtx2(glb({
      asset: { version: "2.0" }, extensionsUsed: ["KHR_texture_basisu", "KHR_mesh_quantization"], extensionsRequired: ["KHR_texture_basisu"],
      images: [{ bufferView: 0, mimeType: "image/ktx2" }], textures: [{ extensions: { KHR_texture_basisu: { source: 0 } } }],
      materials: [{ name: "skin", pbrMetallicRoughness: { baseColorTexture: { index: 0 }, roughnessFactor: 0.5 }, normalTexture: { index: 0 } }],
      meshes: [{ primitives: [{ attributes: { POSITION: 0 } }] }],
    })));
    expect(textured.images).toBeUndefined();
    expect(textured.textures).toBeUndefined();
    expect(textured.extensionsUsed).toEqual(["KHR_mesh_quantization"]);
    expect(textured.extensionsRequired).toEqual([]);
    expect(textured.materials[0]).toEqual({ name: "skin", pbrMetallicRoughness: { roughnessFactor: 0.5 } });
    expect(textured.meshes).toEqual([{ primitives: [{ attributes: { POSITION: 0 } }] }]);
  });
});
