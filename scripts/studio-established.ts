#!/usr/bin/env bun
// Review the assets the game already ships ("established"), not only new candidates (#1691, docs/PRODUCTION_STUDIO.md).
//
//   bun scripts/studio-established.ts list [--assets <glob,...>] [--url <studio> --token-file <file>]
//       Every shipped asset: each shared kit assets/kits pins, each model entry of it (the manifest of the build
//       scripts/fetch-kits.sh fetched), whether asset-tooling can build a review candidate of it and, with a studio,
//       its task there.
//   bun scripts/studio-established.ts submit --export <gameplay-geometry.json> [--assets <glob,...>]
//       [--url <studio> --token-file <file>] [--issues <file>] [--github-ref <owner/repo#n>] [--work <dir>] [--dry-run]
//       Submits the selected shipped assets that the studio does not hold yet, as established tasks: candidate and
//       baseline are the shipped release entry, with the game's geometry export (#1434). Repeating it is a no-op.
//
// asset-tooling builds and verifies the candidates and its submission module composes the studio manifest and talks to
// the studio (its docs/production-studio-submission.md); this script only chooses what the game ships, binds it to the
// game's export and marks it established. `--asset-tooling <dir>` (default ../asset-tooling, or ASSET_TOOLING_DIR) is a
// checkout of its main with `bun install` done; its CLI downloads the live releases with `gh`.
import path from "node:path";
import { spawnSync } from "node:child_process";
import { existsSync } from "node:fs";
import { mkdir, mkdtemp, readdir, readFile, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { createHash } from "node:crypto";

const ROOT = path.resolve(import.meta.dir, "..");
const PINS = path.join(ROOT, "assets/kits");
/** Per-asset GitHub issues decisions are posted to, and review subjects (#1691). */
export const ISSUES = path.join(ROOT, "scripts/studio-established.json");
const SUBMIT_SCRIPT = "scripts/production-studio-submit.ts";
export const EXPORT_NAME = "gameplay-geometry.json";

// ---------------------------------------------------------------------------------------------------------------
// The studio's shapes, as asset-tooling's submission module produces and reads them.

export type StudioRef = { name: string; sha256: string; bytes: number; media_type?: string };
export type StudioManifest = {
  schema: string;
  asset: string;
  candidate: StudioRef;
  artifacts: StudioRef[];
  game_revision: string;
  geometry_export?: StudioRef;
  review_config: Record<string, unknown>;
  baseline?: string;
  established?: boolean;
  technical: { name: string; status: "pass" | "fail"; detail?: string }[];
  github_ref?: string;
};
export type StudioTask = { id: number; asset: string; state: string; revision: number; established?: boolean; github_ref?: string };

// ---------------------------------------------------------------------------------------------------------------
// What the game ships

/** A shared kit's release and the directory, from the repository's root, its pin puts it in. */
type Kit = { release: string; into: string };

async function readKits(): Promise<Kit[]> {
  const pins = (await readdir(PINS)).filter((name) => name.endsWith(".pin.json")).sort();
  return Promise.all(pins.map(async (name) => JSON.parse(await readFile(path.join(PINS, name), "utf8")) as Kit));
}

/** The manifest of a fetched kit: beside its files, or in the tar of a kit published file by file (the figures). */
async function readManifest(kit: Kit): Promise<string> {
  const directory = path.join(ROOT, kit.into);
  const manifest = path.join(directory, "manifest.json");
  if (existsSync(manifest)) return readFile(manifest, "utf8");
  const tar = path.join(directory, `${path.basename(kit.into)}.tar`);
  const result = spawnSync("tar", ["-xOf", tar, "manifest.json"], { encoding: "utf8", maxBuffer: 64 * 1024 * 1024 });
  if (result.status !== 0) throw new Error(`${kit.release} is not fetched: run scripts/fetch-kits.sh`);
  return result.stdout;
}

/** `*`-globs, comma-separated: `greyhaven.wild.*,settlement.props.barrel`. No globs selects everything. */
export function selector(globs: string[]): (id: string) => boolean {
  if (!globs.length) return () => true;
  const patterns = globs.map((glob) => new RegExp(`^${glob.split("*").map((part) => part.replace(/[.+?^${}()|[\]\\]/g, "\\$&")).join(".*")}$`));
  return (id) => patterns.some((pattern) => pattern.test(id));
}

/** The issue mapping: per logical asset ID, the issue decisions go to and the export subject it is compared with. */
export type AssetLinks = Record<string, { github_ref?: string; subject?: string }>;

const GITHUB_REF = /^[A-Za-z0-9._-]{1,100}\/[A-Za-z0-9._-]{1,100}#[1-9][0-9]{0,15}$/;

export function checkLinks(data: unknown): AssetLinks {
  const assets = (data as { assets?: unknown })?.assets;
  if (typeof assets !== "object" || assets === null) throw new Error("the issue mapping needs an `assets` object");
  for (const key of Object.keys(data as object)) if (key !== "assets" && key !== "note") throw new Error(`the issue mapping has an unknown field '${key}'`);
  for (const [id, links] of Object.entries(assets as Record<string, Record<string, unknown>>)) {
    for (const [key, value] of Object.entries(links)) {
      if (key === "github_ref" && typeof value === "string" && GITHUB_REF.test(value)) continue;
      if (key === "subject" && typeof value === "string" && value !== "") continue;
      throw new Error(`the issue mapping's ${id}.${key} must be ${key === "github_ref" ? "owner/repository#number" : key === "subject" ? "an export subject ID" : "github_ref or subject"}`);
    }
  }
  return assets as AssetLinks;
}

// ---------------------------------------------------------------------------------------------------------------
// The established revision and where it goes

/** The shipped release entry and revision an established revision names as its baseline: `<release>:<key>:<variant>@<sha256>`. */
export function shippedBaseline(release: string, key: string, variant: string, sha256: string): string {
  return `${release}:${key}:${variant}@${sha256}`;
}

export type GameExport = { bytes: Uint8Array; revision: string };

/** Reads the game's geometry export and the game revision it was taken at. */
export async function readExport(file: string): Promise<GameExport> {
  const bytes = new Uint8Array(await readFile(file));
  const revision = (JSON.parse(new TextDecoder().decode(bytes)) as { game?: { revision?: unknown } }).game?.revision;
  if (typeof revision !== "string" || revision === "") throw new Error(`${file} names no game revision: export it from a checkout (or set MMORPG_GAME_REVISION)`);
  return { bytes, revision };
}

/**
 * Turns asset-tooling's studio manifest of a shipped entry into an established one: its baseline is the shipped entry
 * itself, it is bound to the game's geometry export and revision, and it names the issue decisions go to.
 */
export function establish(studio: StudioManifest, files: Map<string, Uint8Array>, baseline: string, game: GameExport, links: { github_ref?: string; subject?: string } = {}) {
  studio.established = true;
  studio.baseline = baseline;
  studio.game_revision = `mmorpg@${game.revision}`;
  studio.geometry_export = { name: EXPORT_NAME, sha256: createHash("sha256").update(game.bytes).digest("hex"), bytes: game.bytes.byteLength, media_type: "application/json" };
  files.set(EXPORT_NAME, game.bytes);
  if (links.subject) studio.review_config.subject = links.subject;
  if (links.github_ref) studio.github_ref = links.github_ref;
  return studio;
}

export type Decision =
  | { kind: "new-task" }
  | { kind: "revision"; task: number; basedOn: number }
  | { kind: "held"; task: number; revision: number; why: string };

const artifactKey = (artifacts: StudioRef[]) => JSON.stringify(artifacts.map(({ name, sha256 }) => [name, sha256]).sort());

/**
 * Where an established revision goes: nowhere when the asset's newest task already holds these bytes (in review or
 * reviewed) or a producer's candidate of it awaits a decision there; a revision of that task when it holds other bytes
 * and is decided; else a new task (also after a rejection, which takes no revision).
 */
export function decide(tasks: StudioTask[], asset: string, latest: StudioManifest | null, manifest: StudioManifest): Decision {
  const task = tasks.filter((entry) => entry.asset === asset && entry.state !== "rejected").sort((a, b) => b.id - a.id)[0];
  if (!task) return { kind: "new-task" };
  if (latest && artifactKey(latest.artifacts) === artifactKey(manifest.artifacts)) {
    return { kind: "held", task: task.id, revision: task.revision, why: `task ${task.id} r${task.revision} (${task.state}) holds these bytes` };
  }
  if (!latest?.established && (task.state === "pending" || task.state === "in_review")) {
    return { kind: "held", task: task.id, revision: task.revision, why: `a candidate awaits a decision in task ${task.id} r${task.revision}; review it there` };
  }
  return { kind: "revision", task: task.id, basedOn: task.revision };
}

// ---------------------------------------------------------------------------------------------------------------
// Running it

type Options = {
  assets: string[];
  url?: string;
  tokenFile?: string;
  project: string;
  tooling: string;
  issues: string;
  githubRef?: string;
  exportFile?: string;
  work?: string;
  dryRun: boolean;
};

export function parseArgs(args: string[]): Options {
  const options: Options = {
    assets: [],
    project: "mmorpg",
    tooling: process.env.ASSET_TOOLING_DIR || path.resolve(ROOT, "../asset-tooling"),
    issues: ISSUES,
    dryRun: false,
  };
  for (let i = 0; i < args.length; i += 1) {
    const flag = args[i]!;
    if (flag === "--dry-run") { options.dryRun = true; continue; }
    const value = args[i + 1];
    if (value === undefined) throw new Error(`${flag} needs a value`);
    i += 1;
    if (flag === "--assets") options.assets = value.split(",").map((glob) => glob.trim()).filter(Boolean);
    else if (flag === "--url") options.url = value;
    else if (flag === "--token-file") options.tokenFile = value;
    else if (flag === "--project") options.project = value;
    else if (flag === "--asset-tooling") options.tooling = path.resolve(value);
    else if (flag === "--issues") options.issues = path.resolve(value);
    else if (flag === "--export") options.exportFile = path.resolve(value);
    else if (flag === "--work") options.work = path.resolve(value);
    else if (flag === "--github-ref") {
      if (!GITHUB_REF.test(value)) throw new Error(`--github-ref must be owner/repository#number, not '${value}'`);
      options.githubRef = value;
    } else throw new Error(`unknown argument '${flag}'`);
  }
  if ((options.url === undefined) !== (options.tokenFile === undefined)) throw new Error("--url and --token-file go together");
  return options;
}

/** asset-tooling's CLI, without the studio's environment, so it only builds and verifies. */
function tooling(options: Options, args: string[]) {
  const env = { ...process.env };
  for (const name of ["PRODUCTION_STUDIO_URL", "PRODUCTION_STUDIO_TOKEN", "PRODUCTION_STUDIO_PROJECT"]) delete env[name];
  return spawnSync("bun", [path.join(options.tooling, SUBMIT_SCRIPT), ...args], { cwd: options.tooling, env, encoding: "utf8", maxBuffer: 64 * 1024 * 1024 });
}

type Shipped = { id: string; release: string; key: string; variant: string; sha256: string; plan: { action: string; reason?: string; reference?: unknown } };

/** The model entries of every shared kit the selection names, with asset-tooling's plan for each. */
async function shippedAssets(at: any, profiles: any, options: Options) {
  const chosen = selector(options.assets);
  const shipped: Shipped[] = [];
  const skipped: { release: string; reason: string }[] = [];
  for (const kit of await readKits()) {
    const profile = profiles.releases[kit.release];
    if (!profile || "unsupported" in profile) {
      skipped.push({ release: kit.release, reason: profile ? profile.unsupported : "no review profile in asset-tooling's review/production-studio/releases.json" });
      continue;
    }
    const assets = at.logicalAssets(JSON.parse(await readManifest(kit))).filter((asset: any) => chosen(asset.id));
    const plan = at.submissionPlan(kit.release, assets.map((asset: any) => ({ asset, status: "selected", previous: null })), profiles);
    for (const item of plan) {
      const asset = item.change.asset;
      if (item.action === "unsupported" && asset.kind !== "scene") continue; // sounds, descriptors: not models
      shipped.push({ id: asset.id, release: kit.release, key: asset.key, variant: asset.variant, sha256: asset.levels[0].sha256, plan: item });
    }
  }
  return { shipped, skipped };
}

async function studioTasks(options: Options, token: string | undefined): Promise<StudioTask[] | null> {
  if (!options.url || !token) return null;
  const response = await fetch(`${options.url.replace(/\/+$/, "")}/api/projects/${encodeURIComponent(options.project)}/tasks`, { headers: { authorization: `Bearer ${token}` } });
  if (!response.ok) throw new Error(`GET tasks: ${response.status} ${(await response.text()).slice(0, 200)}`);
  return ((await response.json()) as { tasks: StudioTask[] }).tasks;
}

async function main(argv: string[]): Promise<number> {
  const [command, ...rest] = argv;
  if (command !== "list" && command !== "submit") {
    console.error("Usage: bun scripts/studio-established.ts list|submit [--assets <glob,...>] [--url <studio> --token-file <file>] [--project mmorpg] [--asset-tooling <dir>] [--issues <file>] [--github-ref <owner/repo#n>] [--export <gameplay-geometry.json>] [--work <dir>] [--dry-run]");
    return 2;
  }
  const options = parseArgs(rest);
  const script = path.join(options.tooling, SUBMIT_SCRIPT);
  if (!existsSync(script)) throw new Error(`${script} is missing: pass --asset-tooling <a checkout of asset-tooling's main>`);
  const at = await import(script);
  const profiles = await at.readProfiles(options.tooling);
  const token = options.tokenFile ? (await readFile(options.tokenFile, "utf8")).trim() : undefined;
  const work = options.work ?? (await mkdtemp(path.join(tmpdir(), "studio-established-")));
  await mkdir(work, { recursive: true });
  try {
    const { shipped, skipped } = await shippedAssets(at, profiles, options, work);
    const tasks = await studioTasks(options, token);
    const newest = (id: string) => tasks?.filter((task) => task.asset === id && task.state !== "rejected").sort((a, b) => b.id - a.id)[0];
    if (command === "list") {
      for (const { release, reason } of skipped) console.log(`${release}: not reviewable here: ${reason}`);
      for (const asset of shipped) {
        const task = newest(asset.id);
        const studio = tasks === null ? "" : task ? ` · task ${task.id} r${task.revision} ${task.state}${task.established ? " (established)" : ""}` : " · not in the studio";
        console.log(`${asset.id} (${asset.release})${asset.plan.action === "candidate" ? "" : ` · not reviewable: ${asset.plan.reason}`}${studio}`);
      }
      return 0;
    }
    return await submit(at, options, token, work, shipped, tasks);
  } finally {
    if (!options.work) await rm(work, { recursive: true, force: true });
  }
}

async function submit(at: any, options: Options, token: string | undefined, work: string, shipped: Shipped[], tasks: StudioTask[] | null): Promise<number> {
  if (!options.exportFile) throw new Error("submit needs --export <gameplay-geometry.json> (cargo run -p mmorpg-presentation --example export-gameplay-geometry -- --out DIR)");
  if (!options.dryRun && !token) throw new Error("submit needs --url and --token-file (or --dry-run)");
  const game = await readExport(options.exportFile);
  const links = checkLinks(JSON.parse(await readFile(options.issues, "utf8")));
  const client = options.url && token ? new (await import(path.join(options.tooling, SUBMIT_SCRIPT))).StudioClient(options.url, token, options.project) : null;
  let failures = 0;
  const report = (id: string, result: string) => console.log(`${id}: ${result}`);
  const byRelease = new Map<string, Shipped[]>();
  for (const asset of shipped) {
    if (asset.plan.action !== "candidate") { report(asset.id, `not reviewable: ${asset.plan.reason}`); continue; }
    // A shipped entry the studio already holds as an established task needs no candidate built.
    const held = tasks?.filter((task) => task.asset === asset.id && task.state !== "rejected").sort((a, b) => b.id - a.id)[0];
    if (held?.established && (await client.latestManifest(held.id))?.baseline === shippedBaseline(asset.release, asset.key, asset.variant, asset.sha256)) {
      const link = links[asset.id]?.github_ref ?? options.githubRef;
      let linked = "";
      if (link && held.github_ref !== link) {
        if (!options.dryRun) await client.linkGithub(held.id, link);
        linked = `; ${options.dryRun ? "would link" : "linked"} it to ${link}`;
      }
      report(asset.id, `already established in task ${held.id} r${held.revision} (${held.state})${linked}`);
      continue;
    }
    byRelease.set(asset.release, [...(byRelease.get(asset.release) ?? []), asset]);
  }
  for (const [release, assets] of byRelease) {
    const dir = path.join(work, release);
    // asset-tooling builds and verifies each entry's candidate from the live release (the shipped one, unless
    // the pin in assets/kits is still at an older build), uploading nothing.
    const built = tooling(options, ["submit", release, "--entries", assets.map((asset) => asset.id).join(","), "--work", dir, "--dry-run"]);
    if (built.status !== 0) console.error(`${release}: asset-tooling: ${(built.stderr || built.stdout).trim()}`);
    for (const asset of assets) {
      try {
        const candidateDir = path.join(dir, "candidates", asset.id);
        const candidate = JSON.parse(await readFile(path.join(candidateDir, "candidate.json"), "utf8"));
        // The candidate must be of the entry this checkout fetched: a newer live release is not what it ships yet.
        const source = candidate.sources?.find((entry: { role: string }) => entry.role === "release-entry")?.sha256;
        if (source !== asset.sha256) throw new Error(`the live ${release} release's entry (${source}) differs from the fetched one (${asset.sha256}): run scripts/fetch-kits.sh once its pin in assets/kits has moved`);
        const { studio, files } = await at.studioManifest(release, candidateDir, candidate, null, asset.plan.reference ?? null);
        const assetLinks = { ...(options.githubRef ? { github_ref: options.githubRef } : {}), ...links[asset.id] };
        establish(studio, files, shippedBaseline(release, asset.key, asset.variant, asset.sha256), game, assetLinks);
        report(asset.id, await deliver(client, options, tasks, studio, files));
      } catch (error) {
        failures += 1;
        report(asset.id, `failed: ${(error as Error).message.split("\n")[0]}`);
      }
    }
  }
  return failures ? 1 : 0;
}

async function deliver(client: any, options: Options, tasks: StudioTask[] | null, studio: StudioManifest, files: Map<string, Uint8Array>): Promise<string> {
  if (!client || tasks === null) return `would submit an established task (studio not queried; baseline ${studio.baseline})`;
  const open = tasks.filter((task) => task.asset === studio.asset && task.state !== "rejected").sort((a, b) => b.id - a.id)[0];
  const decision = decide(tasks, studio.asset, open ? await client.latestManifest(open.id) : null, studio);
  if (decision.kind === "held") {
    if (studio.github_ref && open && open.github_ref !== studio.github_ref) {
      if (options.dryRun) return `${decision.why}; would link it to ${studio.github_ref}`;
      await client.linkGithub(decision.task, studio.github_ref);
      return `${decision.why}; linked it to ${studio.github_ref}`;
    }
    return decision.why;
  }
  if (options.dryRun) return decision.kind === "new-task" ? "would create an established task" : `would revise task ${decision.task} (based on r${decision.basedOn})`;
  for (const bytes of files.values()) await client.putBlob(bytes);
  const answer = decision.kind === "new-task" ? await client.submit(studio) : await client.revise(decision.task, decision.basedOn, studio);
  const what = answer.duplicate ? "duplicate of" : decision.kind === "new-task" ? "new established task" : "established revision of";
  return `${what} task ${answer.task} r${answer.revision}: ${options.url!.replace(/\/+$/, "")}/#/${options.project}/tasks/${answer.task}/r/${answer.revision}`;
}

if (import.meta.main) {
  try {
    process.exitCode = await main(process.argv.slice(2));
  } catch (error) {
    console.error(error instanceof Error ? error.message : String(error));
    process.exitCode = 1;
  }
}
