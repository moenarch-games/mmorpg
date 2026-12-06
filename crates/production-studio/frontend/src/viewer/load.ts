// What the 3D review reads through the studio's API, each file verified against its digest before
// it is drawn (#1435): a revision's candidate levels and clip libraries, and for compose and try-on
// (#1541) the other parts of a look, released files named by the game's catalogue and the catalogue
// itself, and the reference model a revision declares for the ghost layer (#1622). Nothing here writes.

import { api, ApiError, type ArtifactRef, type Revision } from "../api";
import { catalogueClip, catalogueOf, rewriteUris, type Catalogue, type CatalogueFile, type CatalogueSource, type Release } from "./compose";
import { clipLibraries, parseGeometryExport, referenceModel, type CandidateManifest, type GeometryExport } from "./review";

/** A revision the 3D review has nothing to draw for: said plainly, not raised as an error. */
export class Unsupported extends Error {}

export type Integrity = { name: string; expected: string; actual: string | null; ok: boolean; note: string };

export async function sha256(bytes: ArrayBuffer): Promise<string> {
  const digest = await crypto.subtle.digest("SHA-256", bytes);
  return [...new Uint8Array(digest)].map((b) => b.toString(16).padStart(2, "0")).join("");
}

/** Fetches a referenced file and checks its bytes against the manifest's digest. */
export async function verified(token: string, project: string, ref: ArtifactRef, integrity: Integrity[], also?: { sha256: string; byteLength: number }) {
  const bytes = await (await api.blob(token, project, ref.sha256)).arrayBuffer();
  const actual = await sha256(bytes);
  const problems = [];
  if (actual !== ref.sha256) { problems.push("bytes do not hash to the studio manifest's digest"); }
  if (bytes.byteLength !== ref.bytes) { problems.push(`${bytes.byteLength} bytes, ${ref.bytes} declared`); }
  if (also && also.sha256 !== actual) { problems.push("the candidate manifest names other bytes"); }
  if (also && also.byteLength !== bytes.byteLength) { problems.push("the candidate manifest declares another length"); }
  integrity.push({ name: ref.name, expected: ref.sha256, actual, ok: problems.length === 0, note: problems.join("; ") || (also ? "matches the studio and candidate manifests" : "matches the studio manifest") });
  return { bytes, ok: problems.length === 0 };
}

export type Levels = { level: number; bytes: ArrayBuffer }[];

/**
 * A revision's candidate manifest, its verified levels and the clip libraries it plays. A library the candidate names by
 * digest that the revision did not submit is played from the game's catalogue when it lists the same digest (#1541).
 */
export async function loadRevision(token: string, project: string, revision: Revision, integrity: Integrity[], catalogue: Catalogue | null = null) {
  const manifest = revision.manifest;
  const { bytes, ok } = await verified(token, project, manifest.candidate, integrity);
  if (!ok) { throw new Error(`candidate manifest ${manifest.candidate.name} failed verification`); }
  let candidate: CandidateManifest;
  try { candidate = JSON.parse(new TextDecoder().decode(bytes)); } catch { throw new Error("the candidate manifest is not JSON"); }
  if (candidate.kind !== "asset-tooling.production-candidate" || !Array.isArray(candidate.lods)) {
    throw new Unsupported("The candidate manifest is not asset-tooling's production-candidate-v1, so there is nothing to draw in 3D. Compare the artifacts by hash above.");
  }
  const levels: Levels = [];
  for (const lod of candidate.lods) {
    const ref = manifest.artifacts.find((artifact) => artifact.name === lod.path);
    const declared = candidate.artifacts.find((artifact) => artifact.path === lod.path);
    if (!ref) {
      integrity.push({ name: lod.path, expected: declared?.sha256 ?? "—", actual: null, ok: false, note: "the candidate names this level; the revision did not submit it" });
      continue;
    }
    const level = await verified(token, project, ref, integrity, declared);
    if (level.ok) { levels.push({ level: lod.level, bytes: level.bytes }); }
  }
  // A figure without clips of its own (asset-tooling#896's Ranger) names the clip libraries it was built for among its
  // sources; the revision submits them by the same digest, and every level plays them by joint name (#1436). The
  // review configuration may add the game's own (`clip_libraries`, artifact names), such as the clip a game sample plays.
  const clips: ArrayBuffer[] = [];
  for (const library of clipLibraries(candidate, manifest.artifacts, manifest.review_config)) {
    const ref = manifest.artifacts.find((artifact) => artifact.sha256 === library.sha256);
    const shared = ref ? null : catalogueClip(catalogue, library.source);
    if (shared) {
      try {
        clips.push(await verifiedFile(token, project, shared));
        integrity.push({ name: `clip library ${shared.path}`, expected: shared.sha256, actual: shared.sha256, ok: true, note: "named by the candidate, not submitted by the revision: the game catalogue's file of the same digest" });
      } catch (error) {
        integrity.push({ name: `clip library ${shared.path}`, expected: shared.sha256, actual: null, ok: false, note: `named by the candidate, not submitted by the revision, and the catalogue's file could not be read: ${(error as Error).message}` });
      }
      continue;
    }
    if (!ref) {
      integrity.push({ name: `clip library ${library.source.slice(0, 40)}`, expected: library.source, actual: null, ok: false, note: "a clip library the candidate names; the revision did not submit it, so its clips are not played" });
      continue;
    }
    const verifiedLibrary = await verified(token, project, ref, integrity);
    if (verifiedLibrary.ok) { clips.push(verifiedLibrary.bytes); }
  }
  return { candidate, levels, clips };
}

/**
 * The reference model a revision declares for the ghost layer (#1622), verified against the studio manifest's digest. It
 * is context only: its result is the ghost's, never a row of the candidate's byte checks.
 */
export type LoadedReference = { label: string; bytes: ArrayBuffer | null; problem: string | null };

export async function loadReference(token: string, project: string, revision: Revision): Promise<LoadedReference | null> {
  const declared = referenceModel(revision.manifest.review_config, revision.manifest.artifacts);
  if (!declared) { return null; }
  if ("problem" in declared) { return { label: "reference", bytes: null, problem: declared.problem }; }
  const label = declared.asset ?? declared.artifact;
  if (!declared.ref) { return { label, bytes: null, problem: `review_config.reference names ${declared.artifact}, which the revision did not submit` }; }
  try {
    const { bytes, ok } = await verified(token, project, declared.ref, []);
    return ok ? { label, bytes, problem: null } : { label, bytes: null, problem: `${declared.artifact}'s bytes do not match the studio manifest's digest` };
  } catch (error) {
    return { label, bytes: null, problem: `${declared.artifact} could not be read: ${(error as Error).message}` };
  }
}

/** The project reference the game's catalogue export is published under (#1541). */
export const CATALOGUE_REFERENCE = "gameplay-geometry";

/**
 * The game's catalogue: the revision's own geometry export when it carries one, else the export the project publishes as
 * its `gameplay-geometry` reference, which is context for compose and try-on only and never part of the review.
 */
export async function loadCatalogue(token: string, project: string, exported: GeometryExport | null): Promise<CatalogueSource> {
  const own = catalogueOf(exported as { catalogue?: unknown } | null);
  if (own && exported) { return { catalogue: own, revision: exported.game.revision, origin: "revision" }; }
  let references;
  try { references = await api.references(token, project); } catch (error) {
    return { catalogue: null, reason: `the project's references could not be read: ${(error as Error).message}` };
  }
  const reference = references.find((each) => each.name === CATALOGUE_REFERENCE);
  if (!reference) {
    return { catalogue: null, reason: `${exported ? "this revision's geometry export has no catalogue" : "this revision names no geometry export"} and the project publishes no ${CATALOGUE_REFERENCE} reference (scripts/publish-studio-catalogue.py)` };
  }
  const { bytes, ok } = await verified(token, project, { name: reference.name, sha256: reference.sha256, bytes: reference.bytes }, []);
  if (!ok) { return { catalogue: null, reason: `the ${CATALOGUE_REFERENCE} reference's bytes failed verification` }; }
  const parsed = parseGeometryExport(new TextDecoder().decode(bytes));
  const catalogue = parsed.export ? catalogueOf(parsed.export as unknown as { catalogue?: unknown }) : null;
  if (!catalogue || !parsed.export) {
    return { catalogue: null, reason: parsed.problem ?? `the ${CATALOGUE_REFERENCE} reference's export has no catalogue` };
  }
  return { catalogue, revision: parsed.export.game.revision, origin: "reference" };
}

/** A released glTF or item: its JSON with every URI pointing at verified bytes, and URLs to release once parsed. */
export type ReleasedGltf = { text: string; urls: string[] };

/** The release's files, each fetched and verified; refuses with the reason a file is missing or altered. */
export async function loadRelease(token: string, project: string, release: Release): Promise<ReleasedGltf> {
  const fetched = new Map<string, ArrayBuffer>();
  for (const file of release.files) { fetched.set(file.uri, await verifiedFile(token, project, file)); }
  const main = release.files[0];
  const gltf = JSON.parse(new TextDecoder().decode(fetched.get(main.uri)!));
  const urls = new Map<string, string>();
  for (const file of release.files.slice(1)) {
    urls.set(file.uri, URL.createObjectURL(new Blob([fetched.get(file.uri)!], { type: mediaType(file.uri) })));
  }
  const { text, unresolved } = rewriteUris(gltf, urls);
  if (unresolved.length) {
    for (const url of urls.values()) { URL.revokeObjectURL(url); }
    throw new Error(`${main.path} names files the catalogue does not list: ${unresolved.join(", ")}`);
  }
  return { text, urls: [...urls.values()] };
}

async function verifiedFile(token: string, project: string, file: CatalogueFile): Promise<ArrayBuffer> {
  let bytes: ArrayBuffer;
  try {
    bytes = await (await api.blob(token, project, file.sha256)).arrayBuffer();
  } catch (error) {
    if (error instanceof ApiError && error.status === 404) {
      throw new Error(`${file.path} is not in the studio's store: the catalogue's files are not published (scripts/publish-studio-catalogue.py)`);
    }
    throw error;
  }
  if (bytes.byteLength !== file.bytes || await sha256(bytes) !== file.sha256) { throw new Error(`${file.path}'s bytes do not match the catalogue's digest`); }
  return bytes;
}

function mediaType(uri: string): string {
  if (uri.endsWith(".ktx2")) { return "image/ktx2"; }
  if (uri.endsWith(".png")) { return "image/png"; }
  if (uri.endsWith(".jpg") || uri.endsWith(".jpeg")) { return "image/jpeg"; }
  return "application/octet-stream";
}

export type { Catalogue };
