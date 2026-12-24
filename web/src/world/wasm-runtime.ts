import * as generated from "../generated/mmorpg-wasm/mmorpg_wasm.js";
import { fetchRelease, readDerived, writeDerived } from "../asset-cache/derived";
import { loadWasm } from "../wasm";
import { LocalCharacters } from "./local-characters";
import { createLocalWorld, type LocalWorld } from "./local-world";
import { createSceneryProvider, type SceneryProvider } from "./scenery";
import { nextIdle } from "./paced-links";
import { ScenarioSource, type ScenarioChoice, type ScenarioZoneHandle } from "./scenario-source";
import { markStartup } from "../startup-marks";
import { loadGraph } from "../load-graph/load-graph";
import { deriveWorld, shareSceneSkeleton, shareTerrainGrids, type DerivedWorld } from "./derived-world";
import type { ActionGraph, LabOptions, LabSetup } from "./action-lab";
import type { FigureChain } from "./units/figure-lods";
import type { EntryPreview } from "./entry-prebuild";
import type { ConfigCheck, LabComparison, LabConfig, LabNetwork, LabRun, LabScenario } from "./lab-experiment";
import type { ZoneWorld } from "./world-source";

/** The derived-cache name of the presented scenery's terrain grids. */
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
 * local world over this browser's character storage. The world build on the page waits
 * for `figureFirst` (#1331, owner decision: the selected character loads and shows before any of the world does); the
 * scenery worker starts as soon as the world module is ready and fetches nothing itself.
 */
export async function loadLocalWorld(
  characters: LocalCharacters,
  figureFirst: Promise<unknown>,
  seedRenderer: (nature: Uint8Array, content: Int32Array | null) => void,
): Promise<LocalWorld> {
  markStartup("wasm-fetch");
  // The terrain grids and the zone content's base parts are the slowest pure derivations; a later visit reuses them per
  // release (#526, #855), here and in the worker. Read beside the module's download, so neither waits for the other.
  // Without a manifest or storage, or on a stale or damaged entry, they are derived as on a first visit.
  const storage = typeof caches === "undefined" ? undefined : caches;
  const reuse = fetchRelease(import.meta.env.BASE_URL).then(async (release) => {
    const [grids, content] = release
      ? await Promise.all([readDerived(storage, location.origin, release, TERRAIN_GRIDS), readDerived(storage, location.origin, release, CONTENT_SEED)])
      : [null, null];
    return { release, grids, content: contentSeed(content) };
  });
  const module = await loadWasm();
  markStartup("wasm-ready");
  // A worker derives the scenery export and the static scene meanwhile (#855); this instance seeds the scene and decodes
  // the export's parts as the worker read them (#1085).
  const derived = deriveWorld(module);
  derivedWorld = derived;
  // The load graph (#1810): the worker's derivations start now.
  for (const work of ["static-scene", "terrain-far", "grass-seed"]) { loadGraph.report(`derived:${work}`, "fetching"); }
  const { release, grids: cached, content: cachedSeed } = await reuse;
  derived.supplyCached(cached, cachedSeed);
  // The worker can build collision data while the figure loads. Both renderers and the worker
  // share one subsequent fetch of the presentation-only placements.
  await figureFirst;
  let nature: Uint8Array;
  try {
    const response = await fetch(new URL("../../../content/greyhaven/dressing/nature.json", import.meta.url));
    if (!response.ok) { throw new Error(`The Greyhaven nature placements could not load (HTTP ${response.status}).`); }
    nature = new Uint8Array(await response.arrayBuffer());
    generated.seedNatureDressing(nature);
    derived.supplyNature(nature);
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
  if (!(cachedSeed && generated.LocalZone.seedHostedContent(cachedSeed))) {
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
  seedRenderer(nature, sharedSeed);
  await nextTask();
  generated.catalog();
  await nextTask();
  // The presentation scenery in steps, a task each (#855): its base scatter, then its layout over the validated content.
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
  sceneDerived = derived.scene.then((scene) => {
    if (scene) { generated.seedStaticScene(scene.skeleton, scene.layout, scene.vertices, scene.indices, scene.models); }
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
  markStartup("world-create");
  loadGraph.report("derived:world-build", "fetching");
  const world = createLocalWorld(generated, characters, scenery?.scenery);
  markStartup("world-created");
  loadGraph.report("derived:world-build", "warmed");
  if (release && !reused) {
    void writeDerived(storage, location.origin, release, TERRAIN_GRIDS, seeded && scenery ? scenery.grids : generated.terrainGridCache());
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
 * zone's scenery. The page's worlds share the module's presentation, so earlier providers describe
 * it too from now on; call after the module loaded.
 */
export function presentZone(zoneId: number): SceneryProvider {
  generated.presentZone(zoneId);
  return createSceneryProvider(generated);
}

/** The rest clip imported unit model `kind` is measured in; call after the module loaded. */
export function importedRestClip(kind: string): string {
  const clip = generated.importedRestClip(kind);
  if (clip === undefined) { throw new Error(`No imported unit model ${kind}.`); }
  return clip;
}

/** The combat-sounds SoundManifest with mmorpg's cues added (#447); call after the module loaded. */
export function soundManifest(bundle: string): string {
  return generated.soundManifest(bundle);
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

/** Shared two-handed grip fit (#1718): the left arm on the haft after the provider mixes the clips. */
export function offhandArmPose(frames: Float64Array, point: Float64Array, trunk: Float64Array, weight: number): Float64Array {
  return generated.offhandArmPose(frames, point, trunk, weight);
}

let surfaceJointNames: { body: string[]; shell: string[] } | null = null;

/** The body surface's joints (#1718 slice 2b): the segments' ends and the joints whose vertices measure the clothes. */
export function surfaceJoints(): { body: string[]; shell: string[] } {
  surfaceJointNames ??= JSON.parse(generated.surfaceJoints()) as { body: string[]; shell: string[] };
  return surfaceJointNames;
}

/** Whether an item on `socket` rides the body's surface: the back, a hip or the belt (#1718 slice 2b). */
export function onBodySurface(socket: string): boolean {
  return generated.onBodySurface(socket);
}

/** How far a dressed figure's clothes reach over its body (#1718 slice 2b), from its rest joints and trunk vertices. */
export function garmentShell(joints: Float64Array, points: Float64Array): Float64Array {
  return generated.garmentShell(joints, points);
}

/** An item's place (a matrix in its joint's frame) seated on the body's surface at rest (#1718 slice 2b). */
export function seatPlace(place: Float64Array, joint: Float64Array, points: Float64Array, joints: Float64Array, shell: Float64Array,
  contact: Float64Array, diagonal: Float64Array): Float64Array {
  return generated.seatPlace(place, joint, points, joints, shell, contact, diagonal);
}

/** Shared clearing of a book on the relaxed left hand (#1718 slice 2b) after the provider mixes the clips. */
export function clearArmPose(frames: Float64Array, points: Float64Array, joints: Float64Array, shell: Float64Array, weight: number): Float64Array {
  return generated.clearArmPose(frames, points, joints, shell, weight);
}

/** The shared garment wardrobe (#1332, `mmorpg_wasm::garments::GarmentWardrobe`). */
export type GarmentWardrobeHandle = generated.GarmentWardrobe;

/**
 * The garment library's wardrobe over its `humanoid-clothing-descriptor` JSON (#1338 e): the shared resolver, merge
 * and cache both clients dress players through; call after the module loaded.
 */
export function garmentWardrobe(descriptor: string): GarmentWardrobeHandle {
  return new generated.GarmentWardrobe(descriptor);
}

/**
 * A generic body's levels of detail (#1735) from its `humanoid-body-lods-v1` descriptor, as the shared
 * `lod::body_lods` reads them (`mmorpg_wasm::garments::body_lod_chain`).
 */
export function bodyLodChain(descriptor: string): FigureChain {
  return JSON.parse(generated.bodyLodChain(descriptor)) as FigureChain;
}

/** The model scale every humanoid figure is drawn at for a collision height (#1332): one factor for all figures. */
export function figureScale(height: number): number {
  return generated.figureScale(height);
}

/**
 * A unit's own seeded variation of the preset `id` (asset-tooling #380) over `appearance`: the
 * same man the native client draws; call after the module loaded.
 */
export function varyPreset(appearance: unknown, id: string, seed: number): unknown {
  return JSON.parse(generated.varyPreset(JSON.stringify(appearance), id, seed));
}

/** The authored action graph and the lab's setup choices (#381); call after the module loaded. */
export function actionLabDefinitions(): { graph: ActionGraph; options: LabOptions } {
  return { graph: JSON.parse(generated.actionGraph()) as ActionGraph, options: JSON.parse(generated.actionLabOptions()) as LabOptions };
}

/** What the Action Lab's experiments (#382) run in the shared simulation; call after the module loaded. */
export type LabExperiments = {
  /** The production graph as an editable configuration. */
  baseline(): LabConfig;
  check(config: LabConfig): ConfigCheck;
  /** The rule values that differ from `from` to `to`, as `path: old → new` lines (#383). */
  changes(from: LabConfig, to: LabConfig): string[];
  /** Replays `scenario` under `config` across a simulated `network` (#415). */
  run(scenario: LabScenario, config: LabConfig, network: LabNetwork): LabRun;
  compare(scenario: LabScenario, a: LabConfig, b: LabConfig, network: LabNetwork): LabComparison;
  /** Fresh lab worlds of `setup` and `seed` under `config` (production rules for null). */
  zoneFactory(setup: LabSetup, seed: bigint, config: LabConfig | null): () => ScenarioZoneHandle;
  contentRevision(): string;
};

export const labExperiments: LabExperiments = {
  baseline: () => JSON.parse(generated.actionLabBaseline()) as LabConfig,
  check: (config) => JSON.parse(generated.actionLabCheck(JSON.stringify(config))) as ConfigCheck,
  changes: (from, to) => JSON.parse(generated.actionLabChanges(JSON.stringify(from), JSON.stringify(to))) as string[],
  run: (scenario, config, network) =>
    JSON.parse(generated.actionLabRun(JSON.stringify(scenario), JSON.stringify(config), JSON.stringify(network))) as LabRun,
  compare: (scenario, a, b, network) =>
    JSON.parse(generated.actionLabCompare(JSON.stringify(scenario), JSON.stringify(a), JSON.stringify(b), JSON.stringify(network))) as LabComparison,
  zoneFactory: (setup, seed, config) => () => generated.LocalZone.forActionLab(
    setup.className, setup.level, setup.gear, setup.mainHand, setup.resource ?? undefined, seed, config ? JSON.stringify(config) : undefined,
    setup.mastery || undefined),
  contentRevision: () => {
    const zone = new generated.LocalZone();
    try { return String(zone.contentRevision()); } finally { zone.free(); }
  },
};

/**
 * Where and when a local character's next entry is expected to start (#855): its feet in core units, its facing in
 * radians and the zone tick of its first projection, from its committed record and the browser's saved world. The
 * selection screen prepares that view; the zone still decides on entry.
 */
export function entryPreview(characters: LocalCharacters, characterId: string): EntryPreview {
  const [x, y, z, centreY, facing, tick] = generated.entryPreview(characters.entries, characterId, characters.loadWorld());
  return { feet: [x!, y!, z!], centreY: centreY!, facing: facing!, tick: BigInt(tick!) };
}

/** The world-build worker (#855), which answers entry projections until Enter World stops it (#1919). */
let derivedWorld: DerivedWorld | null = null;
/** How often the page stopped the worker; a projection asked for before a stop is not made on the page instead. */
let workerStops = 0;

/**
 * The page enters the world and needs no more entry projections from the world-build worker (#1919), which ends once it
 * has derived what the entry still waits for (#1964).
 */
export function stopWorldBuildWorker(): void {
  if (!derivedWorld) { return; }
  derivedWorld.stop();
  derivedWorld = null;
  workerStops += 1;
}

/**
 * The first player-scoped view of a read-only copy of the selected character's local world. The world-build worker makes
 * it (#1919: about 350 ms, in one task on the page); without one, or when it fails, the page makes it in a task of its
 * own. Rejects when neither can, or when the page entered the world while the worker made it.
 */
export async function entryProjection(characters: LocalCharacters, id: string, classId: number, sex: number, look?: Uint8Array, physique?: Uint16Array): Promise<Uint8Array> {
  const checkpoint = characters.loadWorld();
  const stops = workerStops;
  const answered = await derivedWorld?.projection({ character: id, entry: characters.entries.read(id), classId, sex, checkpoint, look, physique });
  if (answered) { return answered; }
  if (stops !== workerStops) { throw new Error("The page entered the world before the entry projection arrived."); }
  await nextTask();
  return generated.entryProjection(characters.entries, id, classId, sex, checkpoint, look, physique);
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
 * Triangles of the local zone's meshes one call of its physics prewarm prepares: a few milliseconds, so a slice's calls
 * end near its deadline.
 */
const PREWARM_TRIANGLES_PER_CALL = 4_000;

/**
 * Prepares the local zone's collision once, in idle moments before entry (#855, #1919): the terrain's heightfields,
 * then the meshes' and rocks' shapes, as many calls per idle slice as its deadline allows. Joining the local world
 * then admits them instead of preparing them on the way in (most of the join's 260–630 ms). Call after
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
      do { done = generated.LocalZone.prepareHostedPhysicsStep(PREWARM_TRIANGLES_PER_CALL); } while (!done && performance.now() - start < budget);
      if (done) { break; }
      budget = await nextIdle();
    }
    loadGraph.report("derived:physics-prewarm", "warmed");
  })().catch((error: unknown) => { console.warn("The local zone's physics prewarm failed.", error); });
}

/**
 * What a figure wears besides its loadout (`imported::dress`, #1059) as JSON: headwear and hair per choice, the
 * crossbow's bolt, the chore items and the signal horn; the table the native client dresses from too. Call after the
 * module loaded.
 */
export function equipmentTables(): string {
  return generated.equipmentTables();
}

/**
 * Where a loadout's items ride with the weapon drawn, sheathed or unknown (`weaponDrawn` undefined) and the bow in hand
 * or not (`imported::placements`, #1089), for a figure the shared presenter does not pose: the picker's. JSON
 * `[{ item, socket, mode, place }]`; call after the module loaded.
 */
export function carriedPlacements(loadout: string, weaponDrawn: boolean | undefined, bowInHand: boolean): string {
  return generated.carriedPlacements(loadout, weaponDrawn, bowInHand);
}
