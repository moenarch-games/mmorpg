// Display contract for a terrain review. Producers own the terrain, checks and maps; the
// studio only verifies and displays the immutable evidence. No terrain/physics algorithm here.
import type { ArtifactRef, Manifest, Task } from "../api";

export const TERRAIN_SCHEMA = "production-studio/terrain-review/1";
export const STAGES = ["landscape", "erosion", "materials", "vegetation", "placement"] as const;
export type Stage = typeof STAGES[number];
export type MapPair = { label: string; baseline: string; candidate: string; note: string };
export type TerrainReview = {
  schema: typeof TERRAIN_SCHEMA;
  region: string;
  stage: Stage;
  historical: boolean;
  source: string;
  settings: unknown;
  seeds: unknown;
  inputs: unknown;
  conflicts: unknown;
  checks: unknown;
  pairs: MapPair[];
  // Cumulative reviewed inputs. Changing any hash resets the downstream review sequence.
  snapshot: string;
  parent: { revision: number; identity: string } | null;
};

export function terrainReview(manifest: Manifest): TerrainReview | null {
  const value = manifest.review_config.terrain as Partial<TerrainReview> | undefined;
  if (!value || value.schema !== TERRAIN_SCHEMA) { return null; }
  if (typeof value.region !== "string" || !STAGES.includes(value.stage as Stage)
    || typeof value.source !== "string" || typeof value.snapshot !== "string"
    || typeof value.historical !== "boolean" || !Array.isArray(value.pairs)
    || !value.pairs.every((p) => p && [p.label, p.baseline, p.candidate, p.note].every((v) => typeof v === "string"))
    || (value.parent !== null && (!value.parent || !Number.isSafeInteger(value.parent.revision) || typeof value.parent.identity !== "string"))) {
    throw new Error("Invalid terrain review configuration");
  }
  const names = new Set([manifest.candidate, ...manifest.artifacts].map((a) => a.name));
  if (!names.has(value.source) || value.pairs.some((p) => !names.has(p.baseline) || !names.has(p.candidate))) {
    throw new Error("Terrain review names evidence missing from this revision");
  }
  return value as TerrainReview;
}

export function reference(manifest: Manifest, name: string): ArtifactRef {
  const found = [manifest.candidate, ...manifest.artifacts].find((a) => a.name === name);
  if (!found) { throw new Error(`Missing terrain evidence: ${name}`); }
  return found;
}

/** Approval chain in this task, never another region or project. Old decisions stay history. */
export function approvedStages(task: Task, revision: number): Set<Stage> {
  const approved = new Set<Stage>();
  const seen = new Set<number>();
  let number: number | null = revision;
  let snapshot: string | null = null;
  while (number !== null && !seen.has(number)) {
    seen.add(number);
    const r = task.revisions.find((item) => item.number === number);
    if (!r) { break; }
    let terrain: TerrainReview | null;
    try { terrain = terrainReview(r.manifest); } catch { break; }
    if (!terrain || terrain.historical || (snapshot !== null && terrain.snapshot !== snapshot)) { break; }
    snapshot = terrain.snapshot;
    if (task.decisions.some((d) => d.revision === number && d.verdict === "approve")) { approved.add(terrain.stage); }
    const parent: TerrainReview["parent"] = terrain.parent;
    if (!parent || parent.revision >= number || task.revisions.find((item) => item.number === parent.revision)?.identity !== parent.identity) { break; }
    number = parent.revision;
  }
  return approved;
}

export async function sha256(bytes: ArrayBuffer): Promise<string> {
  const digest = await crypto.subtle.digest("SHA-256", bytes);
  return [...new Uint8Array(digest)].map((b) => b.toString(16).padStart(2, "0")).join("");
}

export async function verifiedBytes(ref: ArtifactRef, blob: Blob): Promise<ArrayBuffer> {
  const bytes = await blob.arrayBuffer();
  if (await sha256(bytes) !== ref.sha256 || bytes.byteLength !== ref.bytes) { throw new Error(`${ref.name}: evidence does not match the reviewed bytes`); }
  return bytes;
}
