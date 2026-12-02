import { afterEach, expect, test } from "bun:test";
import { mkdtemp, mkdir, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";

import { approvedCandidate, digest, nextManifest, prepare, snapshotOf } from "../../../../../content/greyhaven/authoring/terrain-review";
import type { Manifest, Task } from "../api";
import { approvedStages, reference, terrainReview, verifiedBytes } from "./review";

const temporary: string[] = [];
afterEach(async () => { await Promise.all(temporary.splice(0).map((p) => rm(p, { recursive: true, force: true }))); });
async function temp() { const path = await mkdtemp(join(tmpdir(), "terrain-review-")); temporary.push(path); return path; }
function task(manifest: Manifest): Task {
  return { id: 1, asset: manifest.asset, state: "approved", reviewer: "human", created_at: 0, updated_at: 0,
    revisions: [{ number: 1, identity: "landscape-identity", based_on: null, submitted_by: "producer", submitted_at: 0, manifest }],
    decisions: [{ revision: 1, verdict: "approve", reviewer: "human", at: 0 }], comments: [], integrations: [] };
}
async function candidate() {
  const folder = await temp();
  const record = JSON.parse(await readFile(new URL("../../../../../content/greyhaven/terrain-refinements/delving-heights.json", import.meta.url), "utf8"));
  const body = await readFile(new URL("../../../../../content/greyhaven/terrain-refinements/delving-heights.bin", import.meta.url));
  const fixture = new TextEncoder().encode(JSON.stringify({ protection: "authoritative fixture test" }));
  await mkdir(join(folder, "fixture")); await mkdir(join(folder, "maps"));
  await writeFile(join(folder, "candidate.bin"), body);
  await writeFile(join(folder, "fixture/fixture.json"), fixture);
  await writeFile(join(folder, "candidate.json"), JSON.stringify({ ...record, format: "mmorpg.greyhaven.terrain-candidate", input: { ...record.input, fixtureSha256: digest(fixture) },
    output: { candidateSha256: digest(body), candidateBytes: body.byteLength, repeatBakeIdentical: true } }));
  await writeFile(join(folder, "maps/relief-unmodified.png"), "baseline test image");
  await writeFile(join(folder, "maps/relief-eroded.png"), "candidate test image");
  return { folder, manifest: await prepare(folder, join(folder, "package"), "landscape") };
}

test("the adopted Delving Heights fixture preserves exact identity and cannot reopen adoption", async () => {
  const out = await temp();
  const manifest = await prepare("", out, "landscape", true);
  const review = terrainReview(manifest)!;
  expect(review.historical).toBe(true);
  expect(review.region).toBe("Delving Heights");
  expect(reference(manifest, "candidate.bin").sha256).toBe("dd0b14a812d83f7540b08594aa65360561788683df69c357e6118aeb40ba24f0");
  expect(manifest.technical[0].status).toBe("fail");
  expect(() => nextManifest(manifest, null)).toThrow("already adopted");
});

test("packaging uses exact candidate bytes and missing physics evidence blocks approval", async () => {
  const { folder, manifest } = await candidate();
  expect(manifest.technical.find((c) => c.name === "authoritative-physics")?.status).toBe("fail");
  const ref = reference(manifest, "candidate.bin");
  const bytes = await readFile(join(folder, "package/files/candidate.bin"));
  expect((await verifiedBytes(ref, new Blob([bytes]))).byteLength).toBe(302616);
  await expect(verifiedBytes(ref, new Blob(["tampered"]))).rejects.toThrow("does not match");
  await writeFile(join(folder, "candidate.bin"), "tampered");
  await expect(prepare(folder, join(folder, "other"), "landscape")).rejects.toThrow("differs");
});

test("landscape precedes erosion; advancing binds the authenticated decision identity", async () => {
  const { manifest } = await candidate();
  const earlier = task(manifest);
  const erosion = structuredClone(manifest);
  terrainReview(erosion)!.stage = "erosion";
  expect(() => nextManifest(erosion, null)).toThrow("landscape first");
  earlier.state = "pending";
  expect(() => nextManifest(erosion, earlier)).toThrow("preceding layer");
  earlier.state = "approved";
  const next = nextManifest(erosion, earlier);
  expect(terrainReview(next)!.parent).toEqual({ revision: 1, identity: "landscape-identity" });
  earlier.revisions.push({ number: 2, identity: "erosion-identity", based_on: 1, submitted_by: "producer", submitted_at: 1, manifest: next });
  expect([...approvedStages(earlier, 2)]).toEqual(["landscape"]);
  earlier.decisions.push({ revision: 2, verdict: "approve", reviewer: "human", at: 2 });
  expect([...approvedStages(earlier, 2)]).toEqual(["erosion", "landscape"]);
  expect(approvedCandidate(erosion, earlier).identity).toBe("erosion-identity");
  earlier.state = "pending";
  expect(() => approvedCandidate(erosion, earlier)).toThrow("latest complete");
  earlier.state = "approved";
  terrainReview(next)!.parent!.identity = "another-project-or-region";
  expect([...approvedStages(earlier, 2)]).toEqual(["erosion"]);
  expect(() => approvedCandidate(erosion, earlier)).toThrow("latest complete");
});

test("upstream inputs and review settings invalidate the downstream approval chain", async () => {
  const { manifest } = await candidate();
  const earlier = task(manifest);
  const changed = structuredClone(manifest);
  terrainReview(changed)!.stage = "erosion";
  terrainReview(changed)!.pairs[0].note = "changed review configuration";
  expect(() => nextManifest(changed, earlier)).toThrow("snapshot differs");
  terrainReview(changed)!.snapshot = snapshotOf(changed);
  expect(() => nextManifest(changed, earlier)).toThrow("Inputs changed");
  terrainReview(changed)!.stage = "landscape";
  const restarted = nextManifest(changed, earlier);
  expect(terrainReview(restarted)!.parent).toBeNull();
});

test("a display contract cannot reference unsubmitted terrain maps", async () => {
  const { manifest } = await candidate();
  terrainReview(manifest)!.pairs[0].candidate = "https://unreviewed.example/map.png";
  expect(() => terrainReview(manifest)).toThrow("missing from this revision");
});
