import * as generated from "../generated/mmorpg-wasm/mmorpg_wasm.js";
import { fetchRelease, readDerived, writeDerived } from "../asset-cache/derived";
import { loadWasm } from "../wasm";
import { LocalCharacters } from "./local-characters";
import { createLocalWorld, type LocalWorld } from "./local-world";
import { createSceneryProvider, type SceneryProvider } from "./scenery";
import { ScenarioSource, type ScenarioChoice, type ScenarioZoneHandle } from "./scenario-source";
import { markStartup } from "../startup-marks";
import { deriveWorld, shareSceneSkeleton, shareTerrainGrids } from "./derived-world";
import type { ActionGraph, LabOptions, LabSetup } from "./action-lab";
import type { EntryPreview } from "./entry-prebuild";
import type { ConfigCheck, LabComparison, LabConfig, LabNetwork, LabRun, LabScenario } from "./lab-experiment";
import type { ZoneWorld } from "./world-source";
import type { PhysiqueModel } from "../physique";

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
 * local world over this browser's character storage. `wasmReady` runs as soon as the module is
 * usable, before the world build, so the player figure can start downloading (#855). The world build on the page waits
 * for `figureFirst` (#1331, owner decision: the selected character loads and shows before any of the world does); the
 * worker that derives the scenery starts at once, off the page's thread, and fetches nothing.
 */
export async function loadLocalWorld(
  characters: LocalCharacters,
  wasmReady: () => void,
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
  wasmReady();
  // A worker derives the scenery export and the static scene meanwhile (#855); this instance seeds the scene and decodes
  // the export's parts as the worker read them (#1085).
  const derived = deriveWorld(module);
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
  // The zone content (built once, the catalog's source): its costly base parts are seeded, from the cache or from the
  // worker, before the rest is built; then yield to the page once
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
  seedRenderer(nature, sharedSeed);
  generated.catalog();
  await nextTask();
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
  });
  farDerived = derived.far.then((far) => {
    if (far) { generated.seedTerrainFarLevels(far.prefix, far.levels); }
    markStartup("far-derived");
  });
  grassDerived = derived.grass.then((grass) => {
    if (grass) { generated.seedGrass(grass); }
    markStartup("grass-derived");
  });
  markStartup("world-create");
  const world = createLocalWorld(generated, characters, scenery?.scenery);
  markStartup("world-created");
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

/** Shared bounded right-arm fit after the provider mixes a timed sword's authored clips. */
export function swordArmPose(name: string, progress: number, weight: number, frames: Float64Array, height: number, floor: number): Float64Array {
  return generated.swordArmPose(name, progress, weight, frames, height, floor);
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

/** The area id of a stored local character's committed location, or null (#240). */
export function committedArea(characters: LocalCharacters, characterId: string): number | null {
  return generated.committedArea(characters.entries, characterId) ?? null;
}

/**
 * Where and when a local character's next entry is expected to start (#855): its feet in core units, its facing in
 * radians and the zone tick of its first projection, from its committed record and the browser's saved world. The
 * selection screen prepares that view; the zone still decides on entry.
 */
export function entryPreview(characters: LocalCharacters, characterId: string): EntryPreview {
  const [x, y, z, centreY, facing, tick] = generated.entryPreview(characters.entries, characterId, characters.loadWorld());
  return { feet: [x!, y!, z!], centreY: centreY!, facing: facing!, tick: BigInt(tick!) };
}

/** The first player-scoped view of a read-only copy of the selected character's local world. */
export function entryProjection(characters: LocalCharacters, id: string, classId: number, sex: number, look?: Uint8Array, physique?: Uint16Array): Uint8Array {
  return generated.entryProjection(characters.entries, id, classId, sex, characters.loadWorld(), look, physique);
}

/** The committed level of a stored local character, or null if it was never played. */
export function committedLevel(characters: LocalCharacters, characterId: string): number | null {
  return generated.committedLevel(characters.entries, characterId) ?? null;
}

/** `mmorpg-core`'s physique layout (#634, #1370): the values and which are cosmetic; call after the module loaded. */
export function physiqueModel(): PhysiqueModel {
  return JSON.parse(generated.physiqueModel()) as PhysiqueModel;
}

/** The committed physique of a stored local character, or null if it was never played. */
export function committedPhysique(characters: LocalCharacters, characterId: string): number[] | null {
  const values = generated.committedPhysique(characters.entries, characterId);
  return values ? Array.from(values) : null;
}

/**
 * Saves `values` to a stored local character under its lease while this tab holds it; rejects
 * while another tab plays it. Resolves false, changing nothing, for a character never stored.
 */
export async function customizePhysique(characters: LocalCharacters, characterId: string, values: readonly number[]): Promise<boolean> {
  const release = await characters.hold(characterId);
  try {
    return generated.customizePhysique(characters.entries, characterId, Uint16Array.from(values), characters.nextZoneEpoch());
  } finally {
    release();
  }
}

/**
 * A character's look (#1371) as the appearance bytes every look call takes: the save's hairstyle, hair colour and face
 * with the fixed-point `physique`, and its facial hair with that hair's own colour (`hair` follows the hair, #1373).
 * Ids the catalogue does not know read as that part's default.
 */
export function appearanceFromSave(hair: string, hairColor: string, face: Readonly<Record<string, string>>, physique: readonly number[],
  facialHair = "clean-shaven", facialHairColor = "hair", detail: FaceDetailSave | null = null): Uint8Array {
  return generated.appearanceFromSave(hair, hairColor, JSON.stringify(face), Uint16Array.from(physique), facialHair,
    facialHairColor === "hair" ? undefined : facialHairColor, detail === null ? undefined : JSON.stringify(detail));
}

/**
 * A saved face detail (#1372, `mmorpg-wasm`'s `face_detail`): the skin tone in [0, 1], the iris and age keys, each
 * face control's value in [0, 1] (0.5 neutral) and each mark's strength in [0, 1]. Missing values are their defaults.
 */
export type FaceDetailSave = {
  skinTone?: number; iris?: string; age?: string;
  controls?: Readonly<Record<string, number>>; marks?: Readonly<Record<string, number>>;
};

/** One face editor option (#1372): a stable key and the descriptor's label (marks also their overlay group). */
export type FaceEditorOption = { id: string; label: string; group?: string };
/**
 * What a player body's face offers the editor (#1372, `units::face::editor_options`, shared with the native editor of
 * #1374): its controls, the skin tone's stops, irises, ages, marks and authored presets. A capability it lacks is absent.
 */
export type FaceEditorOptions = {
  controls: FaceEditorOption[];
  skinTone: { stops: { id: string; label: string; factor: number[] }[]; default: number } | null;
  irises: FaceEditorOption[]; ages: FaceEditorOption[]; marks: FaceEditorOption[];
  presets: { id: string; label: string; controls: Record<string, number>; features: Record<string, string> | null }[];
};

/** The face editor's options of a body's `humanoid-appearance`; call after the module loaded. */
export function faceEditorOptions(appearance: unknown): FaceEditorOptions {
  return JSON.parse(generated.faceEditorOptions(JSON.stringify(appearance))) as FaceEditorOptions;
}

/**
 * What a player body draws for a saved face detail (#1372, `units::face`, as the native client draws it): control and
 * age morph weights, the painted skin's age, the complexion overlays over the head material, the skin tone and the iris.
 * `appearance` is the body's `humanoid-appearance` JSON text.
 */
export type FaceDetailLook = {
  morphs: Record<string, number>; ageSkin: string;
  overlays: { material: string; weight: number }[]; overlayMaterial: string | null; neutral: number | null;
  tone: { factor: [number, number, number]; materials: string[] } | null;
  iris: { material: string; option: string } | null;
};
export function faceLook(appearance: string, detail: FaceDetailSave): FaceDetailLook {
  return JSON.parse(generated.faceLook(appearance, JSON.stringify(detail))) as FaceDetailLook;
}

/** How the preview frames a creator group (#1374): the whole figure, or a close-up of the head. */
export type CreatorFraming = "full-body" | "face";
/**
 * The creator's shared layout (#1374, `mmorpg_client_model::creator::layout`, the native editor's too): the six groups
 * in order with their headings, hints and framing, and the group id of each part, face feature and descriptor control
 * group.
 */
export type CreatorModel = {
  groups: { id: string; label: string; hint: string; framing: CreatorFraming }[];
  parts: Record<string, string>; features: Record<string, string>; controlGroups: Record<string, string>;
};
export function creatorModel(): CreatorModel {
  return JSON.parse(generated.creatorModel()) as CreatorModel;
}

/** A random look in the page's save shape (#1374, the shared `units::creator::random_look`). */
export type RandomLook = {
  hair: string; hairColor: string; face: Record<string, string>; facialHair: string; facialHairColor: string;
  detail: FaceDetailSave; physique: number[];
};
/** A random look for the player body `body` (`humanoid.body.female`) from its `humanoid-appearance` `descriptor`. */
export function randomAppearance(body: string, descriptor: unknown, seed: number): RandomLook {
  return JSON.parse(generated.randomAppearance(body, JSON.stringify(descriptor), seed >>> 0)) as RandomLook;
}

/** One editor option of the shared appearance capability metadata (#1373, `units::hair::editor_options`). */
export type AppearanceOption = { id: string; label: string; swatch?: string };
/** What a player body offers the appearance editor (#1373), shared with the native editor of #1374. */
export type AppearanceOptions = {
  figure: string; hair: AppearanceOption[]; defaultHair: string; hairColours: AppearanceOption[];
  facialHair: AppearanceOption[]; facialHairColours: AppearanceOption[];
};

/** The appearance editor's options for the player body `body` (`humanoid.body.male`); call after the module loaded. */
export function appearanceOptions(body: string): AppearanceOptions {
  return JSON.parse(generated.appearanceOptions(body)) as AppearanceOptions;
}

/**
 * Saves the look `look` (appearance bytes) to a stored local character under its lease while this tab holds it (#1371);
 * rejects while another tab plays it. Resolves false, changing nothing, for a character never stored.
 */
export async function customizeAppearance(characters: LocalCharacters, characterId: string, look: Uint8Array): Promise<boolean> {
  const release = await characters.hold(characterId);
  try {
    return generated.customizeAppearance(characters.entries, characterId, look, characters.nextZoneEpoch());
  } finally {
    release();
  }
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
 * Prepares the local zone's terrain physics once, in an idle moment before entry (#855), so joining the local world
 * reuses it instead of preparing it on the way in; call after `loadLocalWorld`.
 */
export function prewarmLocalZone(): void {
  if (physicsPrewarmed) { return; }
  physicsPrewarmed = true;
  const prepare = () => { generated.LocalZone.prepareHostedPhysics(); };
  if (typeof requestIdleCallback === "function") { requestIdleCallback(prepare, { timeout: 2_000 }); }
  else { setTimeout(prepare, 0); }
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
