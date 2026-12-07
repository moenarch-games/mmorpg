// bun test scripts/studio-established.test.ts
import { expect, test } from "bun:test";
import { readFile } from "node:fs/promises";
import { ISSUES, checkLinks, decide, establish, selector, shippedBaseline, type StudioManifest, type StudioTask } from "./studio-established";

const ref = (name: string, sha: string) => ({ name, sha256: sha.repeat(64), bytes: 1 });
const manifest = (sha: string, established = false): StudioManifest => ({
  schema: "production-studio/candidate/1",
  asset: "greyhaven.wild.bear",
  candidate: ref("candidate.json", "c"),
  artifacts: [ref("lod0.glb", sha)],
  game_revision: "unbound: no game geometry export",
  review_config: { cameras: ["orbit"] },
  technical: [],
  ...(established ? { established: true, baseline: "b" } : {}),
});
const task = (id: number, state: string): StudioTask => ({ id, asset: "greyhaven.wild.bear", state, revision: 2 });

test("an established revision is the shipped entry, bound to the game's export and issue", () => {
  const files = new Map<string, Uint8Array>();
  const bytes = new TextEncoder().encode("{}");
  const studio = establish(manifest("a"), files, shippedBaseline("greyhaven-wildlife", "greyhaven.wild.bear", "default", "0".repeat(64)), { bytes, revision: "abc123" }, { github_ref: "moritzbrantner/asset-tooling#961" });
  expect(studio.established).toBe(true);
  expect(studio.baseline).toBe(`greyhaven-wildlife:greyhaven.wild.bear:default@${"0".repeat(64)}`);
  expect(studio.game_revision).toBe("mmorpg@abc123");
  expect(studio.geometry_export).toEqual({ name: "gameplay-geometry.json", sha256: "44136fa355b3678a1146ad16f7e8649e94fb4fc21fe77e8310c060f61caaff8a", bytes: 2, media_type: "application/json" });
  expect(files.get("gameplay-geometry.json")).toBe(bytes);
  expect(studio.github_ref).toBe("moritzbrantner/asset-tooling#961");
});

test("only shipped bytes the studio does not hold yet are submitted", () => {
  const shipped = manifest("a", true);
  expect(decide([], "greyhaven.wild.bear", null, shipped)).toEqual({ kind: "new-task" });
  expect(decide([task(1, "rejected")], "greyhaven.wild.bear", null, shipped)).toEqual({ kind: "new-task" });
  // The same bytes, reviewed or in review, as a candidate or established: nothing to do.
  expect(decide([task(1, "approved")], "greyhaven.wild.bear", manifest("a"), shipped).kind).toBe("held");
  expect(decide([task(1, "pending")], "greyhaven.wild.bear", manifest("a", true), shipped).kind).toBe("held");
  // A producer's candidate of other bytes awaiting a decision keeps its place.
  expect(decide([task(1, "pending")], "greyhaven.wild.bear", manifest("b"), shipped).kind).toBe("held");
  // Decided other bytes, or an older established revision: the shipped bytes become a revision.
  expect(decide([task(1, "approved")], "greyhaven.wild.bear", manifest("b"), shipped)).toEqual({ kind: "revision", task: 1, basedOn: 2 });
  expect(decide([task(1, "pending")], "greyhaven.wild.bear", manifest("b", true), shipped)).toEqual({ kind: "revision", task: 1, basedOn: 2 });
});

test("assets are chosen by globs and linked by the committed mapping", async () => {
  const chosen = selector(["greyhaven.wild.b*", "settlement.props.barrel"]);
  expect(["greyhaven.wild.bear", "greyhaven.wild.boar", "greyhaven.wild.wolf", "settlement.props.barrel", "settlement_props_barrel"].filter(chosen))
    .toEqual(["greyhaven.wild.bear", "greyhaven.wild.boar", "settlement.props.barrel"]);
  expect(selector([])("anything")).toBe(true);
  const links = checkLinks(JSON.parse(await readFile(ISSUES, "utf8")));
  expect(links["greyhaven.wild.bear"]?.github_ref).toBe("moritzbrantner/asset-tooling#961");
  expect(links["greyhaven.wild.boar"]?.github_ref).toBe("moritzbrantner/asset-tooling#961");
  expect(() => checkLinks({ assets: { x: { github_ref: "961" } } })).toThrow("owner/repository#number");
  expect(() => checkLinks({ assets: { x: { issue: "a/b#1" } } })).toThrow("github_ref or subject");
  expect(() => checkLinks({ assets: {}, extra: 1 })).toThrow("unknown field");
});
