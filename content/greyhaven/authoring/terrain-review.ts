/** MMORPG's producer adapter. Run with Bun; generation and physics stay in their owners.
 * See docs/TERRAIN_REVIEW.md. This adapter cannot make a reviewer decision or adopt content.
 */
import { createHash } from "node:crypto";
import { mkdir, readFile, readdir, writeFile } from "node:fs/promises";
import { dirname, join, relative, resolve } from "node:path";
import { spawnSync } from "node:child_process";
import { parseArgs } from "node:util";

import type { ArtifactRef, Manifest, Task } from "../../../crates/production-studio/frontend/src/api";
import { approvedStages, STAGES, TERRAIN_SCHEMA, terrainReview, type Stage, type TerrainReview } from "../../../crates/production-studio/frontend/src/terrain/review";

const ROOT = resolve(import.meta.dir, "../../..");
export const digest = (data: Uint8Array | string) => createHash("sha256").update(data).digest("hex");
const json = (value: unknown) => JSON.stringify(value, null, 2) + "\n";
const readJson = async (path: string) => JSON.parse(await readFile(path, "utf8"));
function mediaType(name: string): string {
  if (name.endsWith(".png")) { return "image/png"; }
  if (name.endsWith(".jpg")) { return "image/jpeg"; }
  if (name.endsWith(".json")) { return "application/json"; }
  return "application/octet-stream";
}

/** Hash the complete reviewed snapshot, excluding only the stage and approval-chain pointer. */
export function snapshotOf(manifest: Manifest): string {
  const copy = structuredClone(manifest);
  const terrain = terrainReview(copy)!;
  const { stage: _stage, parent: _parent, snapshot: _snapshot, ...inputs } = terrain;
  copy.review_config.terrain = inputs;
  copy.artifacts.sort((a, b) => a.name.localeCompare(b.name));
  copy.technical.sort((a, b) => a.name.localeCompare(b.name));
  const canonical = (value: any): any => {
    if (Array.isArray(value)) { return value.map(canonical); }
    if (value !== null && typeof value === "object") { return Object.fromEntries(Object.keys(value).sort().map((key) => [key, canonical(value[key])])); }
    return value;
  };
  return digest(JSON.stringify(canonical(copy)));
}

async function filesIn(root: string, prefix = ""): Promise<string[]> {
  const entries = await readdir(join(root, prefix), { withFileTypes: true });
  const files: string[] = [];
  for (const entry of entries.sort((a, b) => a.name.localeCompare(b.name))) {
    const name = join(prefix, entry.name);
    if (entry.isSymbolicLink()) { throw new Error(`Evidence must not be a symlink: ${name}`); }
    if (entry.isDirectory()) { files.push(...await filesIn(root, name)); }
    if (entry.isFile()) { files.push(name.replaceAll("\\", "/")); }
  }
  return files;
}

/** Prepare immutable evidence, reusing candidate.json, maps, masks and the game's own export. */
export async function prepare(folder: string, out: string, stage: Stage, historical = false): Promise<Manifest> {
  if (!["landscape", "erosion"].includes(stage)) { throw new Error("This producer has terrain/erosion evidence only; materials, vegetation and placement need their own layer outputs"); }
  const files = new Map<string, Uint8Array>();
  const add = async (name: string, path: string) => { files.set(name, await readFile(path)); };
  let source: any;
  if (historical) {
    const base = join(ROOT, "content/greyhaven/terrain-refinements/delving-heights");
    await add("adopted.json", `${base}.json`);
    await add("candidate.bin", `${base}.bin`);
    source = JSON.parse(new TextDecoder().decode(files.get("adopted.json")));
    if (digest(files.get("candidate.bin")!) !== source.sha256) { throw new Error("Adopted terrain bytes differ from the import record"); }
    const reviews = join(ROOT, "docs/reviews/delving-heights-terrain");
    for (const name of await filesIn(reviews)) { if (/\.(png|jpg|md)$/.test(name)) { await add(`history/${name}`, join(reviews, name)); } }
  } else {
    source = await readJson(join(folder, "candidate.json"));
    if (source.format !== "mmorpg.greyhaven.terrain-candidate" || source.version !== 1) { throw new Error("Unsupported terrain candidate"); }
    for (const name of await filesIn(folder)) {
      if (["candidate.json", "candidate.bin", "verify.json", "physics-review.json", "physics-review.log", "fixture/fixture.json"].includes(name)
        || /^(maps|shots)\/.*\.(png|jpg)$/.test(name) || /^eroded\/.*\.(png|json)$/.test(name)) {
        await add(name, join(folder, name));
      }
    }
    const body = files.get("candidate.bin");
    const fixture = files.get("fixture/fixture.json");
    if (!body || digest(body) !== source.output.candidateSha256 || body.byteLength !== source.output.candidateBytes) { throw new Error("candidate.bin differs from candidate.json"); }
    if (!fixture || digest(fixture) !== source.input.fixtureSha256) { throw new Error("The authoritative fixture differs from candidate.json"); }
  }
  const sourceName = historical ? "adopted.json" : "candidate.json";
  const pairs: TerrainReview["pairs"] = [];
  const pair = (label: string, baseline: string, candidate: string, note: string) => {
    if (files.has(baseline) && files.has(candidate)) { pairs.push({ label, baseline, candidate, note }); }
  };
  if (historical) {
    for (const [label, name] of [["Relief", "maps-relief.jpg"], ["Drainage", "maps-drainage.jpg"], ["Protection and slopes", "maps-overlays.jpg"], ["Native track valley", "native-track-valley.jpg"], ["Browser track valley", "browser-track-valley.jpg"]]) {
      pair(label, `history/${name}`, `history/${name}`, "Original comparison sheet from the completed review; there are no reconstructed baseline/candidate maps.");
    }
  } else {
    pair("Relief", "maps/relief-unmodified.png", "maps/relief-eroded.png", "Same extent and height colour scale; accepted ground and candidate.");
    pair("Slope", "maps/slope-unmodified.png", "maps/slope-eroded.png", "Slope classes: <15°, 15–30°, 30–45°, >45°. Physics walkability remains game-owned.");
    pair("Roads, water and sites", "maps/overlay-unmodified.png", "maps/overlay-eroded.png", "Existing region borders, roads, water and gameplay sites on both surfaces.");
    pair("Protection and height delta", "maps/masks.png", "maps/delta-eroded.png", "Left: exact red, blend amber, changed free ground blue. Right: height delta, ±6 m colour scale.");
    pair("Drainage", "eroded/flow-amplified.png", "eroded/flow-eroded.png", "Worldgen flow accumulation before/after erosion on the same lattice. Amplification retains the source samples; drainage is not recalculated here.");
    for (const name of [...files.keys()].filter((n) => n.startsWith("shots/") && n.includes("-live/"))) {
      pair(name.slice(6), name, name.replace("-live/", "-candidate/"), "Matched camera capture supplied by the existing native/browser review commands.");
    }
  }
  if (!pairs.length) { throw new Error("No inspectable terrain comparisons; include the existing maps/ output"); }
  const artifacts: ArtifactRef[] = [...files].sort(([a], [b]) => a.localeCompare(b)).map(([name, data]) => ({
    name, sha256: digest(data), bytes: data.byteLength,
    media_type: mediaType(name),
  }));
  const ref = (name: string) => artifacts.find((a) => a.name === name)!;
  const checks = source.checks;
  const technical: Manifest["technical"] = [];
  const check = (name: string, ok: boolean, detail: string) => technical.push({ name, status: ok ? "pass" : "fail", detail });
  if (historical) {
    check("historical-reference", false, "Already adopted through #1395. This reference must not be submitted for a new approval.");
  } else {
    check("protected-samples", checks.exactProtectedMoved === 0 && checks.windowEdgeMoved === 0, `${checks.exactProtectedSamples} exactly protected samples; ${checks.exactProtectedMoved} moved; ${checks.windowEdgeMoved} edge samples moved`);
    check("repeat-bake", source.output.repeatBakeIdentical === true, "From the existing candidate bake");
    check("committed-inputs", source.input.mmorpgDirty === false && source.input.worldgenDirty === false, "Candidate input checkout state");
    const evidence = files.get("physics-review.json");
    const physics = evidence ? JSON.parse(new TextDecoder().decode(evidence)) : null;
    check("authoritative-physics", !!physics && physics.candidateSha256 === source.output.candidateSha256 && physics.fixtureSha256 === source.input.fixtureSha256
      && physics.verifyExit === 0 && physics.routeExit === 0 && physics.logSha256 === digest(files.get("physics-review.log") ?? new Uint8Array()),
    "Run this adapter's check-physics command: existing candidate verification and the zone's Delving Heights traversal, bound to these bytes. Missing evidence is not a pass.");
  }
  const snapshot = digest(JSON.stringify(artifacts.map((a) => [a.name, a.sha256])));
  const terrain: TerrainReview = { schema: TERRAIN_SCHEMA, region: source.area.name, stage, historical, source: sourceName,
    settings: source.settings, seeds: source.seeds, inputs: source.input, checks: { terrain: checks, drainage: source.worldgenChecks ?? "See historical review" },
    conflicts: { conflicts: source.conflicts ?? [], keptDepressions: source.keptDepressions ?? [], sourceFindings: source.sourceFindings ?? [] }, pairs, snapshot, parent: null };
  const manifest: Manifest = { schema: "production-studio/candidate/1", asset: `terrain/greyhaven/${source.name}`, candidate: ref(sourceName),
    artifacts: artifacts.filter((a) => a.name !== sourceName), game_revision: `mmorpg@${source.input.mmorpgCommit}`,
    baseline: `content@${source.input.contentRevision}`, review_config: { terrain }, technical };
  if (!historical) { manifest.geometry_export = ref("fixture/fixture.json"); }
  terrain.snapshot = snapshotOf(manifest);
  await mkdir(join(out, "files"), { recursive: true });
  for (const [name, data] of files) { const path = join(out, "files", name); await mkdir(dirname(path), { recursive: true }); await writeFile(path, data); }
  await writeFile(join(out, "manifest.json"), json(manifest));
  return manifest;
}

/** All stages use one task; approval is of the complete snapshot at that point. */
export function nextManifest(manifest: Manifest, task: Task | null): Manifest {
  const result = structuredClone(manifest);
  const current = terrainReview(result)!;
  if (current.snapshot !== snapshotOf(result)) { throw new Error("Review snapshot differs from its manifest"); }
  if (current.historical) { throw new Error("Delving Heights is already adopted; the historical fixture cannot be submitted"); }
  if (!task) {
    if (current.stage !== "landscape") { throw new Error("Review the overall landscape first"); }
    return result;
  }
  if (task.asset !== result.asset) { throw new Error("Task belongs to another region"); }
  const latest = task.revisions.at(-1)!;
  const earlier = terrainReview(latest.manifest);
  if (!earlier || earlier.historical || task.state === "rejected") { throw new Error("Task is not an active terrain review"); }
  if (earlier.snapshot !== snapshotOf(latest.manifest)) { throw new Error("Previous review snapshot is inconsistent"); }
  const advance = STAGES.indexOf(current.stage) - STAGES.indexOf(earlier.stage);
  if (advance > 0) {
    if (advance !== 1 || task.state !== "approved" || !task.decisions.some((d) => d.revision === latest.number && d.verdict === "approve")) { throw new Error("Approve the preceding layer before advancing one layer"); }
    if (current.snapshot !== earlier.snapshot || result.game_revision !== latest.manifest.game_revision) { throw new Error("Inputs changed: restart at landscape before reviewing downstream layers"); }
    current.parent = { revision: latest.number, identity: latest.identity };
  } else if (advance === 0 && current.snapshot === earlier.snapshot) {
    current.parent = earlier.parent;
  } else if (current.stage !== "landscape") {
    throw new Error("Changed upstream inputs require a new landscape review");
  }
  return result;
}

/** Read-only adoption handoff: the exact latest final review, never merely a landscape pass. */
export function approvedCandidate(manifest: Manifest, task: Task) {
  const current = terrainReview(manifest)!;
  const latest = task.revisions.at(-1)!;
  const remote = terrainReview(latest.manifest);
  const approved = approvedStages(task, latest.number);
  if (current.historical || current.stage !== "erosion" || task.asset !== manifest.asset || task.state !== "approved"
    || !remote || remote.stage !== "erosion" || remote.snapshot !== snapshotOf(latest.manifest) || remote.snapshot !== snapshotOf(manifest)
    || current.snapshot !== remote.snapshot || !approved.has("landscape") || !approved.has("erosion")) {
    throw new Error("This package does not have the latest complete landscape and erosion approval");
  }
  return { task: task.id, revision: latest.number, identity: latest.identity, candidateSha256: referenceHash(manifest, "candidate.bin") };
}

function referenceHash(manifest: Manifest, name: string) {
  const ref = manifest.artifacts.find((a) => a.name === name);
  if (!ref) { throw new Error(`Missing ${name}`); }
  return ref.sha256;
}

/** Runs existing MMORPG authority; records failures as failures, never invents movement checks. */
async function checkPhysics(folder: string) {
  const source = await readJson(join(folder, "candidate.json"));
  if (source.area?.area !== 25 || source.area?.name !== "Delving Heights") { throw new Error("No authoritative route configured for this region; the current integration fixture is Delving Heights"); }
  if (digest(await readFile(join(folder, "candidate.bin"))) !== source.output.candidateSha256) { throw new Error("Terrain bytes changed"); }
  const env = { ...process.env, MMORPG_TERRAIN_CANDIDATE: resolve(folder, "candidate.bin"), CARGO_TARGET_DIR: join(ROOT, "target/terrain-candidate") };
  const verify = spawnSync("uv", ["run", join(ROOT, "content/greyhaven/authoring/terrain_candidate.py"), "--verify", resolve(folder)], { cwd: ROOT, env, timeout: 3_600_000, encoding: "utf8", maxBuffer: 32 << 20 });
  const route = spawnSync("cargo", ["test", "-p", "mmorpg-core", "--test", "world", "--locked", "delving_heights"], { cwd: ROOT, env, timeout: 3_600_000, encoding: "utf8", maxBuffer: 32 << 20 });
  const log = `${verify.stdout ?? ""}\n${verify.stderr ?? ""}\n${verify.error ?? ""}\n${route.stdout ?? ""}\n${route.stderr ?? ""}\n${route.error ?? ""}`;
  await writeFile(join(folder, "physics-review.log"), log);
  await writeFile(join(folder, "physics-review.json"), json({ candidateSha256: source.output.candidateSha256, fixtureSha256: source.input.fixtureSha256, verifyExit: verify.status, routeExit: route.status, logSha256: digest(log) }));
  if (verify.status !== 0 || route.status !== 0) { throw new Error("Existing physics checks failed; see physics-review.log"); }
}

async function submit(folder: string, url: string, project: string, taskId?: string, approvalOnly = false) {
  const base = new URL(url);
  if (base.username || base.password || base.search || base.hash || base.pathname !== "/") { throw new Error("Studio URL must be an origin"); }
  if (base.protocol !== "https:" && !(base.protocol === "http:" && ["127.0.0.1", "localhost", "[::1]"].includes(base.hostname))) { throw new Error("Use HTTPS or loopback HTTP"); }
  const token = process.env.PRODUCTION_STUDIO_TOKEN;
  if (!token) { throw new Error("Set PRODUCTION_STUDIO_TOKEN to a producer token"); }
  const path = `/api/projects/${encodeURIComponent(project)}`;
  const call = async (method: string, suffix: string, data?: unknown | Uint8Array) => {
    const response = await fetch(new URL(path + suffix, base), { method, redirect: "error", signal: AbortSignal.timeout(60_000), headers: { authorization: `Bearer ${token}`, ...(data !== undefined ? { "content-type": "application/json" } : {}) }, body: data === undefined ? undefined : JSON.stringify(data) });
    if (!response.ok) { throw new Error(`Studio ${response.status}: ${await response.text()}`); }
    return response.json();
  };
  const original: Manifest = await readJson(join(folder, "manifest.json"));
  // Discover the region's existing task to keep idempotent resubmissions in one history.
  if (!taskId) {
    const queue = await call("GET", "/tasks");
    const matches = queue.tasks.filter((t: { asset: string }) => t.asset === original.asset);
    if (matches.length > 1) { throw new Error("Multiple region tasks; select --task explicitly"); }
    taskId = matches[0]?.id.toString();
  }
  if (taskId && !/^\d+$/.test(taskId)) { throw new Error("Invalid task ID"); }
  const task: Task | null = taskId ? await call("GET", `/tasks/${taskId}`) : null;
  if (approvalOnly && !task) { throw new Error("Region has no review task"); }
  const approval = approvalOnly ? approvedCandidate(original, task!) : null;
  const manifest = approvalOnly ? original : nextManifest(original, task);
  for (const ref of [manifest.candidate, ...manifest.artifacts]) {
    const file = resolve(folder, "files", ref.name);
    const within = relative(resolve(folder, "files"), file);
    if (within.startsWith("..") || within.startsWith("/")) { throw new Error("Evidence path escapes package"); }
    const bytes = await readFile(file);
    if (digest(bytes) !== ref.sha256 || bytes.byteLength !== ref.bytes) { throw new Error(`${ref.name}: package bytes changed`); }
    if (approvalOnly) { continue; }
    // Upload endpoint returns an empty body, unlike JSON API routes.
    const response = await fetch(new URL(`${path}/blobs/${ref.sha256}`, base), { method: "PUT", redirect: "error", signal: AbortSignal.timeout(60_000), headers: { authorization: `Bearer ${token}` }, body: bytes });
    if (!response.ok) { throw new Error(`Upload ${ref.name}: ${response.status}`); }
  }
  if (approval) { console.log(json(approval)); return; }
  const result = task ? await call("POST", `/tasks/${taskId}/revisions`, { based_on: task.revisions.at(-1)!.number, manifest }) : await call("POST", "/tasks", manifest);
  console.log(json(result));
}

if (import.meta.main) {
  try {
    const { values, positionals } = parseArgs({ args: Bun.argv.slice(2), allowPositionals: true, options: { candidate: { type: "string" }, out: { type: "string" }, package: { type: "string" }, stage: { type: "string", default: "landscape" }, url: { type: "string", default: "http://127.0.0.1:8738" }, project: { type: "string", default: "mmorpg" }, task: { type: "string" } } });
    const command = positionals[0];
    if (command === "prepare" || command === "fixture") {
      if (!values.out || (command === "prepare" && !values.candidate) || !STAGES.includes(values.stage as Stage)) { throw new Error("prepare --candidate DIR --out DIR [--stage landscape|erosion], or fixture --out DIR"); }
      const m = await prepare(resolve(values.candidate ?? "."), resolve(values.out), values.stage as Stage, command === "fixture");
      console.log(`${m.asset}: ${m.artifacts.length} artifacts; ${m.technical.filter((c) => c.status === "fail").length} failing checks; wrote ${values.out}`);
    } else if (command === "check-physics" && values.candidate) { await checkPhysics(resolve(values.candidate)); }
    else if ((command === "submit" || command === "approved") && values.package) { await submit(resolve(values.package), values.url!, values.project!, values.task, command === "approved"); }
    else { throw new Error("Commands: prepare --candidate DIR --out DIR; check-physics --candidate DIR; submit --package DIR; fixture --out DIR. See docs/TERRAIN_REVIEW.md"); }
  } catch (error) { console.error((error as Error).message); process.exitCode = 1; }
}
