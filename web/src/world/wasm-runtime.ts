import * as generated from "../generated/mmorpg-wasm/mmorpg_wasm.js";
import { fetchRelease, readDerived, writeDerived } from "../asset-cache/derived";
import { loadWasm } from "../wasm";
import { LocalCharacters } from "./local-characters";
import { encodeCommand } from "../command-wire";
import { createLocalWorld, type LocalWorld } from "./local-world";
import { decodeCatalog, type ContentCatalog } from "./catalog";
import { createSceneryProvider, derivePlacements } from "./scenery";
import { nextIdle } from "./paced-links";
import { ScenarioSource, type ScenarioChoice, type ScenarioZoneHandle } from "./scenario-source";
import { markStartup } from "../startup-marks";
import { loadGraph } from "../load-graph/load-graph";
import { deriveWorld, shareSceneSkeleton, shareTerrainGrids, type DerivedWorld } from "./derived-world";
import type { LabKit, LabOptions, LabSetup } from "./action-lab";
import type { FigureChain } from "./units/figure-lods";
import type { EntryPreview } from "./entry-prebuild";
import type { ConfigCheck, LabComparison, LabConfig, LabNetwork, LabRuleFiles, LabRun, LabScenario } from "./lab-experiment";
import type { ZoneWorld } from "./world-source";
import { DEFAULT_ZONE, fetchDressing, type StartZone } from "./start-zone";

/** The derived-cache name of Greyhaven's terrain grids; another start zone's end in its name (`terrain-grids-isendale`). */
const TERRAIN_GRIDS = "terrain-grids";
/** The derived-cache name of the zone content's base parts (`LocalZone.hostedContentSeed`, #855). */
const CONTENT_SEED = "content-seed";

/** Settles after the page has run its queued tasks, such as starting the next request of a chained download. */
function nextTask(): Promise<void> {
  return new Promise((resolve) => { setTimeout(resolve, 0); });
}

/** Cached bytes as the content seed's 32-bit numbers, or null when they cannot be one. */
function contentSeed(bytes: Uint8Array | null): Int32Array | null {
  if (!bytes || bytes.byteLength === 0 || bytes.byteLength % 4 !== 0 || bytes.byteOffset % 4 !== 0) { return null; }
  return new Int32Array(bytes.buffer, bytes.byteOffset, bytes.byteLength / 4);
}

/**
 * Fetches and instantiates the generated `mmorpg-wasm` module, then builds the
 * local world of `zone` over this browser's character storage. The world build on the page waits
 * for `figureFirst` (#1331, owner decision: the selected character loads and shows before any of the world does); the
 * scenery worker starts as soon as the world module is ready and fetches nothing itself.
 *
 * The page presents `zone` for the whole visit (#2117). With `online` it can also join a zone host, whose worlds begin
 * in Greyhaven, so Greyhaven's placements come along when `zone` is another one. `seedRenderer` gets Greyhaven's data
 * for the WebGPU world, which draws no other zone.
 */
export async function loadLocalWorld(
  zone: StartZone,
  online: boolean,
  characters: LocalCharacters,
  figureFirst: Promise<unknown>,
  seedRenderer: (nature: Uint8Array, content: Int32Array | null) => Promise<void>,
): Promise<LocalWorld> {
  markStartup("wasm-fetch");
  const greyhaven = zone.zone === DEFAULT_ZONE;
  const gridsName = greyhaven ? TERRAIN_GRIDS : `${TERRAIN_GRIDS}-${zone.name}`;
  // The terrain grids and the zone content's base parts are the slowest pure derivations; a later visit reuses them per
  // release (#526, #855), here and in the worker. Read beside the module's download, so neither waits for the other.
  // Without a manifest or storage, or on a stale or damaged entry, they are derived as on a first visit.
  const storage = typeof caches === "undefined" ? undefined : caches;
  const reuse = fetchRelease(import.meta.env.BASE_URL).then(async (release) => {
    const [grids, content] = release
      ? await Promise.all([
        readDerived(storage, location.origin, release, gridsName),
        greyhaven ? readDerived(storage, location.origin, release, CONTENT_SEED) : null,
      ])
      : [null, null];
    return { release, grids, content: contentSeed(content) };
  });
  const module = await loadWasm();
  markStartup("wasm-ready");
  generated.presentZone(zone.zone);
  // A worker derives the scenery export and the static scene meanwhile (#855); this instance seeds the scene and decodes
  // the export's parts as the worker read them (#1085).
  const derived = deriveWorld(module);
  derivedWorld = derived;
  // The load graph (#1810): the worker's derivations start now.
  for (const work of ["static-scene", "terrain-far", "grass-seed"]) { loadGraph.report(`derived:${work}`, "fetching"); }
  const { release, grids: cached, content: cachedSeed } = await reuse;
  derived.supplyCached(zone, cached, cachedSeed);
  // The worker can build collision data while the figure loads. Both renderers and the worker
  // share one subsequent fetch of the presentation-only placements.
  await figureFirst;
  let dressing: Uint8Array[];
  try {
    dressing = await fetchDressing(zone.name, generated.zoneDressingFiles(zone.name));
    for (const file of dressing) {
      generated.seedZoneDressing(zone.name, file);
      await nextTask();
    }
    derived.supplyDressing(dressing);
    if (online && !greyhaven) {
      for (const file of await fetchDressing("greyhaven", generated.zoneDressingFiles("greyhaven"))) { generated.seedZoneDressing("greyhaven", file); }
    }
  } catch (error) {
    derived.stop();
    throw error;
  }
  markStartup("world-build");
  loadGraph.report("derived:content-seed", "fetching");
  // The zone content (built once, the catalog's source): its costly base parts and compiled definitions are seeded,
  // from the cache or from the worker, before the rest is validated in a task of its own; then yield to the page once
  // before the scenery's turn.
  let sharedSeed = cachedSeed;
  if (greyhaven && !(cachedSeed && generated.LocalZone.seedHostedContent(cachedSeed))) {
    const content = await derived.content;
    sharedSeed = null;
    if (content && generated.LocalZone.seedHostedContent(content)) {
      sharedSeed = content;
      if (release) {
        void writeDerived(storage, location.origin, release, CONTENT_SEED, new Uint8Array(content.buffer, content.byteOffset, content.byteLength));
      }
    }
  }
  loadGraph.report("derived:content-seed", "warmed");
  await nextTask();
  if (greyhaven && dressing[0]) { await seedRenderer(dressing[0], sharedSeed); }
  await nextTask();
  // The fight rules the content is validated against, in a task before it (#1919).
  generated.loadFightRules();
  await nextTask();
  if (greyhaven) {
    generated.loadCollision();
    await nextTask();
  }
  generated.catalog();
  await nextTask();
  // The presentation scenery in steps, a task each (#855, #1919): its base zone, its scatter, then its layout over the validated content.
  loadGraph.report("derived:scenery-build", "fetching");
  while (!generated.advanceHostedScenery()) { await nextTask(); }
  loadGraph.report("derived:scenery-build", "warmed");
  const reused = cached !== null && generated.seedTerrainGrids(cached);
  // Without cached grids, build the presentation scenery itself (not its grids) while the worker derives.
  if (!reused) { generated.reliefAt(0, 0); }
  await nextTask();
  const scenery = await derived.scenery;
  const seeded = reused || (scenery !== null && generated.seedTerrainGrids(scenery.grids));
  shareSceneSkeleton(derived.scene);
  shareTerrainGrids(reused ? cached : scenery?.grids ?? null);
  sceneDerived = derived.scene.then(async (scene) => {
    if (scene) {
      // The vertices are about half of what is copied into the module: in a task of their own (#1919).
      generated.seedStaticSceneVertices(scene.vertices);
      await nextTask();
      generated.seedStaticScene(scene.skeleton, scene.layout, scene.indices, scene.models);
    }
    markStartup("scene-derived");
    loadGraph.report("derived:static-scene", scene ? "warmed" : "failed");
  });
  farDerived = derived.far.then((far) => {
    if (far) { generated.seedTerrainFarLevels(far.prefix, far.levels); }
    markStartup("far-derived");
    loadGraph.report("derived:terrain-far", far ? "warmed" : "failed");
  });
  grassDerived = derived.grass.then((grass) => {
    if (grass) { generated.seedGrass(grass); }
    markStartup("grass-derived");
    loadGraph.report("derived:grass-seed", grass ? "warmed" : "failed");
  });
  await derivePlacements(generated);
  await nextTask();
  markStartup("world-create");
  loadGraph.report("derived:world-build", "fetching");
  const world = { ...createLocalWorld(generated, characters, scenery?.scenery, zone.zone), name: zone.title };
  markStartup("world-created");
  loadGraph.report("derived:world-build", "warmed");
  if (release && !reused) {
    void writeDerived(storage, location.origin, release, gridsName, seeded && scenery ? scenery.grids : generated.terrainGridCache());
  }
  return world;
}

let sceneDerived: Promise<void> = Promise.resolve();
let farDerived: Promise<void> = Promise.resolve();
let grassDerived: Promise<void> = Promise.resolve();

/**
 * Settles once the worker's static scene (#855) was seeded into this page's module, or failed, so building the scene
 * then costs only its terrain tiles' levels and the renderer's own work; call after `loadLocalWorld`. Everything of the
 * static scene but its grass can be built then.
 */
export function whenSceneDerived(): Promise<void> {
  return sceneDerived;
}

/**
 * Settles once the worker's terrain far levels (#855), packed after the static scene, were seeded into this page's
 * module, or failed, so the static scene's ground part hands them over instead of building them; call after
 * `loadLocalWorld`.
 */
export function whenFarDerived(): Promise<void> {
  return farDerived;
}

/**
 * Settles once the worker's grass (#855), derived after the static scene, was seeded into this page's module, or
 * failed, so the static scene's grass part can be built; call after `loadLocalWorld`.
 */
export function whenGrassDerived(): Promise<void> {
  return grassDerived;
}

/**
 * Presents zone `zoneId` (#145: an online character went to another zone's host) and returns that
 * zone's scenery, and the catalog of the terrain zone it belongs to (#2117). The page's worlds share
 * the module's presentation, so earlier providers describe it too from now on; call after the module loaded.
 */
export function presentZone(zoneId: number): Pick<ZoneWorld, "scenery" | "catalog"> {
  generated.presentZone(zoneId);
  return { scenery: createSceneryProvider(generated), catalog: homeCatalog(generated.catalog()) };
}

let decodedCatalog: { json: string; catalog: ContentCatalog } | null = null;

/** The decoded catalog `json`, kept while a visit to the depths or back leaves it the same. */
function homeCatalog(json: string): ContentCatalog {
  if (decodedCatalog?.json !== json) { decodedCatalog = { json, catalog: decodeCatalog(json) }; }
  return decodedCatalog.catalog;
}

/** The rest clip imported unit model `kind` is measured in; call after the module loaded. */
export function importedRestClip(kind: string): string {
  const clip = generated.importedRestClip(kind);
  if (clip === undefined) { throw new Error(`No imported unit model ${kind}.`); }
  return clip;
}

/**
 * The `humanoid-appearance` the Ranger figure `character` draws from (#39, #493): the bundle's
 * own, with the game's humanoid enemy presets beside the male figure's, shared with the native
 * client; call after the module loaded. `kit` is the Redbrand kit's descriptor when it was
 * fetched (#675): its outfit joins the male's and dresses the bandits. `hairKit` is the hair kit's
 * descriptor when it was fetched (#677): its pieces are the male's hair and beards. `textured` is the textured hair
 * kit's descriptor when it was fetched (#1373): its styles fitted to the figure's head join its hair.
 */
export function figureAppearance(character: string, appearance: unknown, kit: unknown = null, hairKit: unknown = null,
  textured: unknown = null): unknown {
  const optional = (value: unknown) => (value === null ? undefined : JSON.stringify(value));
  return JSON.parse(generated.figureAppearance(character, JSON.stringify(appearance), optional(kit), optional(hairKit),
    optional(textured)));
}

/**
 * The accessory-bone chains a figure's `humanoid-appearance` declares (Atlas 6.6.39, `sway::chains_of`):
 * shared with the native client; call after the module loaded.
 */
export function declaredChains(appearance: unknown): { joints: string[]; limit: number }[] {
  return JSON.parse(generated.declaredChains(JSON.stringify(appearance))) as { joints: string[]; limit: number }[];
}

/** The off hand's socket for an item the main hand holds on `socket` (#1718), or null for a one-handed socket. */
export function offhandSocket(socket: string): string | null {
  return generated.offhandSocket(socket) ?? null;
}

let surfaceJointNames: { body: string[]; shell: string[] } | null = null;

/** The body surface's joints (#1718 slice 2b): the segments' ends and the joints whose vertices measure the clothes. */
export function surfaceJoints(): { body: string[]; shell: string[] } {
  surfaceJointNames ??= JSON.parse(generated.surfaceJoints()) as { body: string[]; shell: string[] };
  return surfaceJointNames;
}

/**
 * A generic body's levels of detail (#1735) from its `humanoid-body-lods-v1` descriptor, as the shared
 * `lod::body_lods` reads them (`mmorpg_wasm::garments::body_lod_chain`).
 */
export function bodyLodChain(descriptor: string): FigureChain {
  return JSON.parse(generated.bodyLodChain(descriptor)) as FigureChain;
}

/**
 * A unit's own seeded variation of the preset `id` (asset-tooling #380) over `appearance`: the
 * same man the native client draws; call after the module loaded.
 */
export function varyPreset(appearance: unknown, id: string, seed: number): unknown {
  return JSON.parse(generated.varyPreset(JSON.stringify(appearance), id, seed));
}

/** The lab's setup choices (#381); call after the module loaded. */
export function actionLabOptions(): LabOptions {
  return JSON.parse(generated.actionLabOptions()) as LabOptions;
}

/** What the Action Lab's experiments (#382) run in the shared simulation; call after the module loaded. */
export type LabExperiments = {
  /** The shipped rules as a configuration without edits. */
  baseline(): LabConfig;
  check(config: LabConfig): ConfigCheck;
  /** The values `config` changes, as `file path: old → new` lines (#383). */
  changes(config: LabConfig): string[];
  /** The shipped rule files an experiment edits. */
  ruleFiles(): LabRuleFiles;
  /** The kit a character of `setup` plays by under `config`. */
  kit(setup: LabSetup, config: LabConfig | null): LabKit;
  /** Replays `scenario` under `config` across a simulated `network` (#415). */
  run(scenario: LabScenario, config: LabConfig, network: LabNetwork): LabRun;
  compare(scenario: LabScenario, a: LabConfig, b: LabConfig, network: LabNetwork): LabComparison;
  /** Fresh lab worlds of `setup` and `seed` under `config` (production rules for null). */
  zoneFactory(setup: LabSetup, seed: bigint, config: LabConfig | null): () => ScenarioZoneHandle;
  contentRevision(): string;
};

/** A fresh lab world. */
const labZone = (setup: LabSetup, seed: bigint, config: LabConfig | null) => generated.LocalZone.forActionLab(
  setup.className, setup.level, setup.gear, setup.mainHand, setup.resource ?? undefined, seed, config ? JSON.stringify(config) : undefined,
  setup.mastery || undefined);

export const labExperiments: LabExperiments = {
  baseline: () => JSON.parse(generated.actionLabBaseline()) as LabConfig,
  check: (config) => JSON.parse(generated.actionLabCheck(JSON.stringify(config))) as ConfigCheck,
  changes: (config) => JSON.parse(generated.actionLabChanges(JSON.stringify(config))) as string[],
  ruleFiles: () => new Map(Object.entries(JSON.parse(generated.actionLabRuleFiles()) as Record<string, string>)
    .map(([path, text]) => [path, JSON.parse(text) as unknown])),
  kit: (setup, config) => {
    const zone = labZone(setup, 0n, config);
    try { return JSON.parse(zone.actionKit(zone.scenarioPlayer!)!) as LabKit; } finally { zone.free(); }
  },
  run: (scenario, config, network) =>
    JSON.parse(generated.actionLabRun(JSON.stringify(scenario), JSON.stringify(config), JSON.stringify(network))) as LabRun,
  compare: (scenario, a, b, network) =>
    JSON.parse(generated.actionLabCompare(JSON.stringify(scenario), JSON.stringify(a), JSON.stringify(b), JSON.stringify(network))) as LabComparison,
  zoneFactory: (setup, seed, config) => () => labZone(setup, seed, config),
  contentRevision: () => {
    const zone = new generated.LocalZone();
    try { return String(zone.contentRevision()); } finally { zone.free(); }
  },
};

/**
 * Where and when a local character's next entry is expected to start (#855): its feet in core units, its facing in
 * radians and the zone tick of its first projection, from its committed record and the browser's saved world of the
 * start zone `zone`. The selection screen prepares that view; the zone still decides on entry.
 */
export function entryPreview(characters: LocalCharacters, characterId: string, zone: number): EntryPreview {
  const [x, y, z, centreY, facing, tick] = generated.entryPreview(characters.entries, characterId, zone, characters.loadWorld(zone));
  return { feet: [x!, y!, z!], centreY: centreY!, facing: facing!, tick: BigInt(tick!) };
}

/** The world-build worker (#855), which answers entry projections (#1919) until the page is in the world. */
let derivedWorld: DerivedWorld | null = null;
/** How often the page entered the world; an entry projection asked for before an entry is no longer wanted after it. */
let entries = 0;

/** The page enters the world: entry projections the world-build worker still makes are dropped (#1919). */
export function dropEntryProjections(): void {
  entries += 1;
}

/**
 * Ends the world-build worker, once it has derived what an entry still waits for (#1964), and frees its heap. Giving
 * back a heap of that size holds up the page wherever it then touches memory (up to 120 ms on a busy machine), so this
 * waits until the world has been on screen for a while instead of falling into the entry (#1919).
 */
export function endWorldBuildWorker(): void {
  derivedWorld?.stop();
  derivedWorld = null;
}

/**
 * The first player-scoped view of a read-only copy of the selected character's world of `zone`. The world-build worker makes
 * it (#1919: about 350 ms, in one task on the page); without one, or when it fails, the page makes it in a task of its
 * own. Rejects when neither can, or when the page entered the world while the worker made it.
 */
export async function entryProjection(characters: LocalCharacters, id: string, zone: number, classId: number, sex: number, look?: Uint8Array, physique?: Uint16Array): Promise<Uint8Array> {
  const checkpoint = characters.loadWorld(zone);
  const before = entries;
  const answered = await derivedWorld?.projection({ character: id, zone, entry: characters.entries.read(id), classId, sex, checkpoint, look, physique });
  if (before !== entries) { throw new Error("The page entered the world before the entry projection arrived."); }
  if (answered) { return answered; }
  await nextTask();
  return generated.entryProjection(characters.entries, id, zone, classId, sex, checkpoint, look, physique);
}

/**
 * The review scenario world (#371) over the loaded local world's scenery and
 * catalog: a fresh scenario zone per join, nothing stored. Throws for an
 * unknown scenario name.
 */
export function createScenarioWorld(local: LocalWorld, choice: ScenarioChoice): { world: ZoneWorld; source: ScenarioSource; area: number | null } {
  const lab = choice.lab;
  if (lab) {
    const create = labExperiments.zoneFactory(lab, choice.seed, null);
    // Validate the setup now, so an illegal one is reported before entry.
    create().free();
    const source = new ScenarioSource(create);
    return { world: { ...local, source }, source, area: generated.actionLabArea() ?? null };
  }
  const area = generated.scenarioArea(choice.name);
  // Validate the name now, so a typo is reported before entry.
  generated.LocalZone.forScenario(choice.name, choice.seed).free();
  const source = new ScenarioSource(() => generated.LocalZone.forScenario(choice.name, choice.seed));
  return { world: { ...local, source }, source, area: area ?? null };
}

/**
 * Per shared loadout name, the bundle items it wears and the sockets they ride (`Loadout::attachments`, #1012): the
 * table the native client attaches from too; call after the module loaded.
 */
export function loadoutAttachments(): Record<string, { key: string; socket: string }[]> {
  return JSON.parse(generated.loadoutAttachments()) as Record<string, { key: string; socket: string }[]>;
}

let physicsPrewarmed = false;

/**
 * Triangles of the local zone's terrain and meshes one call of its physics prewarm prepares: a few milliseconds, so a slice's calls
 * end near its deadline.
 */
const PREWARM_TRIANGLES_PER_CALL = 4_000;

/**
 * Prepares the local zone's collision once, in idle moments before entry (#855, #1919): the terrain's heightfields,
 * then the meshes' and rocks' shapes, as many calls per idle slice as its deadline allows. Then the command encoder, which the
 * browser compiles on its first call (73 ms on a first visit, in the world's first frame). Joining the local world then
 * admits them instead of preparing them on the way in (most of the join's 260–630 ms). Call after
 * `loadLocalWorld`.
 */
export function prewarmLocalZone(): void {
  if (physicsPrewarmed) { return; }
  physicsPrewarmed = true;
  loadGraph.report("derived:physics-prewarm", "queued");
  void (async () => {
    let budget = await nextIdle();
    loadGraph.report("derived:physics-prewarm", "fetching");
    for (;;) {
      const start = performance.now();
      let done = false;
      do {
        done = generated.LocalZone.prepareHostedPhysicsStep(PREWARM_TRIANGLES_PER_CALL);
      } while (!done && performance.now() - start < budget);
      budget = await nextIdle();
      if (done) { break; }
    }
    encodeCommand({ kind: "move", forward: 0, strafe: 0, facing: 0 });
    loadGraph.report("derived:physics-prewarm", "warmed");
  })().catch((error: unknown) => { console.warn("The local zone's physics prewarm failed.", error); });
}
