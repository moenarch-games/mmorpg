import { describe, expect, test } from "bun:test";
import * as THREE from "three";

import {
  attachMatrix, catalogueClip, catalogueOf, dressedChoices, figureFor, fits, heldScale, hiddenRegions, inverseRigid, looksWith, multiply, partLevel, partSources,
  preferredLook, rewriteUris, socketChoices, sourceLabel, trs,
  type Catalogue, type CatalogueItem, type FigureEntry, type Look, type TaskRow,
} from "./compose";

// A catalogue shaped as export-gameplay-geometry writes it (#1541): the Ranger's look on the male body, two sockets and
// a few items, one with a grip frame off its origin.
const release = (gltf: string) => ({ bundle: "humanoid.clothing", release: "humanoid-clothing@1", gltf, files: [{ uri: "male.gltf", path: gltf, sha256: "a".repeat(64), bytes: 10 }] });
const ranger: Look = {
  id: "class.ranger.male",
  label: "Ranger starter outfit (male)",
  class: "Ranger",
  figure: "male",
  parts: [
    { asset: "humanoid.body.male", kind: "body", release: release("humanoid.body.male.default.gltf") },
    { asset: "humanoid-clothing.ranger.tunic.male", kind: "garment", slot: "chest", hides: ["body.torso", "body.upperarms"], release: release("tunic") },
    { asset: "humanoid-clothing.ranger.belts.male", kind: "garment", slot: "belt", hides: [], release: release("belts") },
    { asset: "humanoid-clothing.ranger.boots.male", kind: "garment", slot: "boots", hides: ["body.feet"], release: null },
  ],
  dressed: [{ item: "equipment.bow.long", socket: "back.bow.stowed" }, { item: "equipment.quiver.back", socket: "back.quiver" }],
};
const warden: Look = { ...ranger, id: "class.warden.male", label: "Warden", class: "Warden", parts: [ranger.parts[0]], dressed: [] };
const socket = (id: string, joint: string, accepts: string[], translation: [number, number, number] = [0, 0, 0], rotation: [number, number, number, number] = [0, 0, 0, 1]) =>
  ({ id, joint, accepts, translation, rotation, attachFrame: "grip" });
const male: FigureEntry = {
  figure: "male",
  body: "humanoid.body.male",
  heldItemScale: 1,
  sockets: [
    socket("hand_r.weapon", "hand_r", ["one-hand-weapon", "flask"], [-0.0365, 0.0839, -0.0043], [0.415728, 0.576917, 0.446029, 0.543503]),
    socket("back.bow.stowed", "spine_03", ["bow"]),
    socket("back.quiver", "spine_03", ["quiver"]),
    socket("head.armor", "Head", ["armor"]),
    socket("head.hair", "Head", ["hair"]),
    socket("tail.weapon", "tail", ["one-hand-weapon"]),
  ],
};
const female: FigureEntry = { ...male, figure: "female", body: "humanoid.body.female", heldItemScale: 0.93 };
const item = (id: string, roles: string[], grip: { translation: [number, number, number]; rotation: [number, number, number, number] } = { translation: [0, 0, 0], rotation: [0, 0, 0, 1] }): CatalogueItem =>
  ({ item: id, roles, frames: [{ name: "grip", ...grip }], release: release(id) });
const catalogue: Catalogue = {
  figures: [male, female],
  looks: [warden, ranger],
  items: [
    item("equipment.sword.arming", ["one-hand-weapon"], { translation: [0, 0.05, 0], rotation: [0, 0, Math.SQRT1_2, Math.SQRT1_2] }),
    item("equipment.dagger.blackened", ["one-hand-weapon"]),
    item("equipment.bow.long", ["bow"]),
    item("equipment.quiver.back", ["quiver"]),
    item("equipment.helm.ironcrest", ["armor"]),
  ],
};

describe("compose", () => {
  test("a part belongs to the looks that list it, the class it names first", () => {
    expect(catalogueOf({ catalogue })).toBe(catalogue);
    expect(catalogueOf({})).toBeNull();
    expect(looksWith(catalogue, "humanoid-clothing.ranger.belts.male").map((look) => look.id)).toEqual(["class.ranger.male"]);
    expect(looksWith(catalogue, "humanoid.body.male").map((look) => look.id)).toEqual(["class.warden.male", "class.ranger.male"]);
    expect(preferredLook(looksWith(catalogue, "humanoid.body.male"), "humanoid.body.male")?.id).toBe("class.ranger.male");
    expect(looksWith(catalogue, "humanoid.ranger.male.dressed")).toEqual([]);
  });

  test("other parts draw their own candidate, else the accepted release, else say why not", () => {
    const tasks: TaskRow[] = [
      { id: 4, asset: "humanoid-clothing.ranger.belts.male", state: "pending", revision: 1, updated_at: 10 },
      { id: 9, asset: "humanoid-clothing.ranger.belts.male", state: "changes_requested", revision: 2, updated_at: 20 },
      { id: 12, asset: "humanoid-clothing.ranger.tunic.male", state: "rejected", revision: 1, updated_at: 30 },
    ];
    const sources = partSources(ranger, "humanoid.body.male", tasks).map(({ part, source }) => [part.asset, source]);
    expect(sources).toEqual([
      ["humanoid.body.male", { kind: "self" }],
      // A rejected candidate is no part of the look: the release is drawn.
      ["humanoid-clothing.ranger.tunic.male", { kind: "release", release: ranger.parts[1].release! }],
      // The most recently updated task of the asset.
      ["humanoid-clothing.ranger.belts.male", { kind: "candidate", task: 9, revision: 2, state: "changes_requested" }],
      ["humanoid-clothing.ranger.boots.male", { kind: "missing", reason: "no task reviews humanoid-clothing.ranger.boots.male and the catalogue lists no release files for it" }],
    ]);
    expect(sourceLabel({ kind: "release", release: ranger.parts[1].release! })).toBe("accepted release humanoid-clothing@1");
    expect(sourceLabel({ kind: "candidate", task: 9, revision: 2, state: "changes_requested" })).toBe("candidate: task 9 r2 (changes requested)");
  });

  test("each part draws the pane's level, its nearest below, or its only one", () => {
    expect(partLevel([0, 1, 2], 1)).toBe(1);
    expect(partLevel([0, 1], 2)).toBe(1);
    expect(partLevel([0], 2)).toBe(0);
    expect(partLevel([1, 2], 0)).toBe(1);
    expect(partLevel([], 0)).toBeNull();
  });

  test("shown garments hide the body regions they cover; hidden garments hide nothing", () => {
    expect([...hiddenRegions(ranger, {})].sort()).toEqual(["body.feet", "body.torso", "body.upperarms"]);
    expect([...hiddenRegions(ranger, { "humanoid-clothing.ranger.tunic.male": false })]).toEqual(["body.feet"]);
    expect(hiddenRegions(null, {}).size).toBe(0);
  });
});

describe("try on", () => {
  const joints = new Set(["hand_r", "spine_03", "Head"]);

  test("every socket offers every item with a role it accepts, or says why it offers none", () => {
    const choices = socketChoices(catalogue, figureFor(catalogue, "humanoid.body.male", null), joints);
    const byId = Object.fromEntries(choices.map((choice) => [choice.socket.id, choice]));
    expect(byId["hand_r.weapon"].status).toBe("offered");
    expect(byId["hand_r.weapon"].items.map((each) => each.item)).toEqual(["equipment.dagger.blackened", "equipment.sword.arming"]);
    expect(byId["head.armor"].items.map((each) => each.item)).toEqual(["equipment.helm.ironcrest"]);
    expect(byId["head.hair"]).toMatchObject({ status: "absent", reason: "no catalogue item has a role this socket accepts (hair)" });
    expect(byId["tail.weapon"]).toMatchObject({ status: "unsupported", reason: "the candidate's levels have no joint tail" });
    expect(fits(catalogue.items[2], male.sockets[0])).toBe(false);
    expect(socketChoices(catalogue, null, joints)).toEqual([]);
  });

  test("a figure's sockets come from the look that includes the part", () => {
    expect(figureFor(catalogue, "humanoid-clothing.ranger.belts.male", null)?.body).toBe("humanoid.body.male");
    expect(figureFor(catalogue, "humanoid.ranger.male.dressed", null)).toBeNull();
  });

  test("held items take the figure's held scale; headwear and hair follow the body", () => {
    expect(heldScale(female, female.sockets[0])).toBe(0.93);
    expect(heldScale(female, female.sockets[3])).toBe(1);
    expect(heldScale(male, male.sockets[0])).toBe(1);
  });

  test("an item rides its socket by its grip, exactly as joint · socket · scale · grip⁻¹", () => {
    const sword = catalogue.items[0];
    const s = female.sockets[0];
    const expected = new THREE.Matrix4()
      .compose(new THREE.Vector3(...s.translation), new THREE.Quaternion(...s.rotation), new THREE.Vector3(0.93, 0.93, 0.93))
      .multiply(new THREE.Matrix4().compose(new THREE.Vector3(0, 0.05, 0), new THREE.Quaternion(0, 0, Math.SQRT1_2, Math.SQRT1_2), new THREE.Vector3(1, 1, 1)).invert());
    const got = attachMatrix(female, s, sword);
    got.forEach((value, i) => expect(value).toBeCloseTo(expected.elements[i], 9));
    // The grip lands on the socket: the grip frame's origin maps to the socket's translation.
    const grip = new THREE.Vector3(0, 0.05, 0).applyMatrix4(new THREE.Matrix4().fromArray(got));
    expect(grip.toArray().map((v) => Number(v.toFixed(9)))).toEqual(s.translation.map((v) => Number(v.toFixed(9))));
    // An identity grip is the socket itself.
    expect(attachMatrix(male, male.sockets[0], catalogue.items[1]).map((v) => Number(v.toFixed(9)))).toEqual(trs(male.sockets[0].translation, male.sockets[0].rotation).map((v) => Number(v.toFixed(9))));
    const round = multiply(trs([1, 2, 3], [0, Math.SQRT1_2, 0, Math.SQRT1_2]), inverseRigid([1, 2, 3], [0, Math.SQRT1_2, 0, Math.SQRT1_2]));
    round.forEach((value, i) => expect(value).toBeCloseTo(i % 5 === 0 ? 1 : 0, 9));
  });

  test("the class loadout dresses its items where the figure offers them", () => {
    const choices = socketChoices(catalogue, male, joints);
    expect(dressedChoices(ranger, choices)).toEqual({ "back.bow.stowed": "equipment.bow.long", "back.quiver": "equipment.quiver.back" });
    expect(dressedChoices(ranger, socketChoices(catalogue, male, new Set(["hand_r"])))).toEqual({});
  });

  test("a released glTF is drawn from verified bytes only", () => {
    const gltf = { buffers: [{ uri: "../../resources/a.bin" }, { uri: "data:application/octet-stream;base64,AA==" }], images: [{ uri: "tex-1.ktx2" }] };
    const { text, unresolved } = rewriteUris(gltf, new Map([["../../resources/a.bin", "blob:a"]]));
    expect(JSON.parse(text).buffers.map((b: { uri: string }) => b.uri)).toEqual(["blob:a", "data:application/octet-stream;base64,AA=="]);
    expect(unresolved).toEqual(["tex-1.ktx2"]);
    expect(gltf.buffers[0].uri).toBe("../../resources/a.bin");
  });
});

describe("shared clips", () => {
  test("a clip library a part names by digest but did not submit is the catalogue's file of that digest", () => {
    const base = { uri: "humanoid.body.male.clips.base.glb", path: "humanoid.body.male/humanoid.body.male.clips.base.glb", sha256: "5".repeat(64), bytes: 9 };
    const withClips: Catalogue = { ...catalogue, figures: [{ ...male, clipLibraries: [base] }, female] };
    expect(catalogueClip(withClips, "5".repeat(64))).toEqual(base);
    expect(catalogueClip(withClips, "6".repeat(64))).toBeNull();
    expect(catalogueClip(null, "5".repeat(64))).toBeNull();
  });
});
