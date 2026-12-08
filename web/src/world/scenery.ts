import type { CompositionKitSource } from "./composition-kit";
import type { KitBundle, KitLodsHandle, PlacedKitSource } from "./placed-kit";
import type { LayeredSurface } from "./layered-surface";
import type { KitSurfaceDetail } from "./surface-detail";
import type { DrawnKits, StaticSceneContent } from "./scenery-nodes";
import type { UnitPresenterHandle } from "./unit-presenter";
import { prepSpots, type RaidPrepSpots } from "./raid-prep";
import { raidSites, type RaidSiteSpots } from "./raid-aid";
/**
 * Presentation scenery from the WASM `scenery()` export (format
 * `mmorpg.scenery`), which maps the Rust `mmorpg-scenery` value the native
 * client draws: a terrain grid and a coarse far ring of the same relief,
 * props as compact records (kind, feet anchor, yaw, scale, body box) with the
 * exact collider box of every structure, roads, water, named areas and the
 * shared minimap vectors in metres. The
 * export is a `SceneryExport` handle (#1085): small metadata as JSON and every
 * bulk field as a typed array, which the decoded terrain keeps as it is, so
 * decoding creates no JS object or string per terrain sample. The render loop
 * consumes only the decoded `Scenery`. Relief and area lookups call back into
 * Rust so both clients share one owner for them.
 */
export type Color = `#${string}`;
export type XZ = readonly [number, number];
export type XYZ = readonly [number, number, number];

export type TerrainGrid = {
  /** Units at sample (0, 0); sample (column, row) lies at origin + step × (column, row). */
  originXz: XZ;
  step: number;
  columns: number;
  rows: number;
  /** Row-major (Z outer) presentation heights in units. */
  heights: Int32Array;
  /** Row-major biome IDs. */
  biomes: Uint8Array;
};

/**
 * The scenery export's parts, each read once from the WASM `SceneryExport` handle (#1085) or handed over by the page's
 * derivation worker (#855): every field but the bulk arrays as JSON (each grid's shape in place of its samples), each
 * grid's heights and biomes, the prop records (`[kind, x, feetY, z, yaw, scalePermille, halfX, halfY, halfZ]` each) and
 * the structures (`[prop, colliderId, centreX, centreY, centreZ, halfX, halfY, halfZ]` each).
 */
export type SceneryExportParts = {
  metadata: string;
  terrainHeights: Int32Array;
  terrainBiomes: Uint8Array;
  farTerrainHeights: Int32Array;
  farTerrainBiomes: Uint8Array;
  props: Int32Array;
  structures: Int32Array;
};

/** The WASM `SceneryExport` handle (`mmorpg-wasm`, #1085). */
export type SceneryExportHandle = {
  metadata(): string;
  terrainHeights(): Int32Array;
  terrainBiomes(): Uint8Array;
  farTerrainHeights(): Int32Array;
  farTerrainBiomes(): Uint8Array;
  props(): Int32Array;
  structures(): Int32Array;
  free(): void;
};

/** Reads every part of `handle` once, then frees it. */
export function sceneryExportParts(handle: SceneryExportHandle): SceneryExportParts {
  try {
    return {
      metadata: handle.metadata(),
      terrainHeights: handle.terrainHeights(),
      terrainBiomes: handle.terrainBiomes(),
      farTerrainHeights: handle.farTerrainHeights(),
      farTerrainBiomes: handle.farTerrainBiomes(),
      props: handle.props(),
      structures: handle.structures(),
    };
  } finally {
    handle.free();
  }
}

export type Biome = { id: number; name: string; color: Color };

/** Every prop kind the browser draws, by its `mmorpg-scenery` name. */
export const PROP_KINDS = [
  "keep", "inn", "house", "smithy", "barn", "farmhouse", "windmill", "well", "palisade", "gate-post",
  "waystone", "gravestone", "tree-oak", "tree-pine", "tree-birch", "bush", "rock-small", "rock-medium",
  "rock-large", "cliff", "grass-tuft", "flowers", "reeds", "fence", "tent", "campfire", "crate", "barrel",
  "cart", "signpost", "lamp", "mine-entrance", "crop-row", "dock", "cave-roof", "ramp", "loading-dock",
  "shrine-kit", "ladder", "rope", "graybox-wall", "graybox-tower", "graybox-walkway", "graybox-ramp",
] as const;
export type PropKind = (typeof PROP_KINDS)[number];

/** The exact core collider box a structure visualises, in units. */
export type ColliderBox = { id: number; center: XYZ; halfExtents: XYZ };

export type Prop = {
  kind: PropKind;
  /** Feet anchor in units, standing on the presentation relief. */
  position: XYZ;
  /** u16 yaw: 0 faces +Z, increasing toward +X. */
  yaw: number;
  /** Size relative to the kind's base size (1 is the base size). */
  scale: number;
  /** Ground-level body box half extents in units, before yaw. */
  halfExtents: XYZ;
  collider: ColliderBox | null;
};

export type Road = { name: string; halfWidth: number; points: readonly XZ[] };
export type Water = { centerXz: XZ; radiiXz: XZ; surfaceY: number };
export type Area = { id: number; name: string; minXz: XZ; maxXz: XZ };

/** Static map geometry built in mmorpg-presentation, in metres. */
export type MinimapGeometry = {
  min: XZ;
  max: XZ;
  roads: { points: readonly XZ[]; width: number }[];
  water: { center: XZ; radii: XZ }[];
  streams: { points: readonly XZ[]; indices: readonly number[] }[];
  buildings: { kind: string; corners: readonly XZ[] }[];
  trees: { kind: string; center: XZ; radius: number }[];
};

export type Scenery = {
  source: string;
  contentRevision: bigint;
  /** Core-independent presentation identity supplied by shared scenery. */
  presentationFingerprint: string;
  unitsPerMetre: number;
  playerHalfExtents: XYZ;
  terrain: TerrainGrid;
  /** The same relief sampled coarsely over a wider square, for distant mountains. */
  farTerrain: TerrainGrid;
  biomes: readonly Biome[];
  props: readonly Prop[];
  roads: readonly Road[];
  water: readonly Water[];
  areas: readonly Area[];
  minimap: MinimapGeometry;
};

/** What the WASM module exposes about static zone content. */
export type SceneryContent = StaticSceneContent & {
  scenery(): SceneryExportHandle;
  /** The shared unit presenter (#184) of one joined player. */
  UnitPresenter: new (player: number) => UnitPresenterHandle;
  /** The shared walk-in building presenters (#158, #1286): door swings and interior looks of every building at once. */
  WalkInSet: new () => WalkInSetHandle;
  /** The walk-in cottages' roof parts among the Outpost kit placements: index, then house collider (#843). */
  cottageRoofs(): Uint32Array;
  /**
   * The one kit API (#1085): a kit's bundle entries, per placement its entry, 16 model floats and building wear, and for
   * the placed kits the shared level selection. Kits are Greyhaven's trees, rocks and bushes (`nature`, #49), its
   * ladders, ropes and ivy (`climbing`, #621), crags (`crag`), ore veins (`gather`), every ordinary placed kit, the
   * Outpost kit buildings (`outpost`, #420, entries `<key>` or `<key>/<variant>`, wear blended from the kit's wear
   * masks), the market square's settlement props (`settlement`, #421) and the ambient animals at rest (`ambient`, #419).
   */
  kitEntries(kit: string): string[];
  kitKeys(kit: string): string[];
  settlementTrainingTargets(): Uint32Array;
  kitModels(kit: string): Float32Array;
  kitWear(kit: string): Float32Array;
  /** Per placement its base-colour multiplier (#1675): a placed kit's colour variation, 1 for the other kits. */
  kitTints(kit: string): Float32Array;
  KitLods: new (kit: string, descriptor: string) => KitLodsHandle;
  /** The ordinary placed kits of the shared inventory (#683) as JSON: per kit its name, bundle directory, descriptor and label. */
  placedKits(): string;
  /** A placed kit descriptor's layered surface (#732) as JSON at Greyhaven's weathering, or undefined for a baked kit. */
  kitSurface(descriptor: string): string | undefined;
  /** A placed kit descriptor's surface detail (#1745) as JSON, or undefined without a `surfaceDetail` block. */
  kitSurfaceDetail(descriptor: string): string | undefined;
  /** Greyhaven's ambient animals (#419) in `kitKeys("ambient")` order: clip names and per animal 16 model floats, clip index and clip time. */
  ambientAnimalClips(): string[];
  ambientAnimalFrame(seconds: number, animate: boolean): Float32Array;
  /** The farm animal entry the zone's livestock (#1019) is drawn with. */
  livestockSpecies(): string;
  /** The rest clip an imported unit model is measured in. */
  importedRestClip(kind: string): string | undefined;
  areaAt(x: number, z: number): number | undefined;
  /** Each raid site's disturbance circle (#530, #1019): `[x, z, radius]` units per site, the night raid target first. */
  raidArea(): Int32Array;
  /** Each raid site's aftermath aid tasks (#531, #1019): `[site, x, z, npc]` units per task, npc 0 for a breach. */
  raidAid(): Int32Array;
  /** The ore veins (#917) as `[x, z]` units each, in wire order. */
  gatherNodes(): Int32Array;
  /** Each ore vein's `gather` kit placements, `[full, spent]` per vein in wire order (#917). */
  veinSlots(): Uint32Array;
  /** The night raid target's forewarning spots (#532): tracks `[x, z]`, lookout NPC, then `[x, z]` per brace; empty without one. */
  raidPrep(): Int32Array;
  reliefAt(x: number, z: number): number;
  /** Per area, the imported unit models its creatures use (#240), as JSON. */
  regionModels(): string;
};

/**
 * The WASM walk-in buildings (`mmorpg_presentation::buildings::WalkInSet`, #1286). Building facts are read once by index;
 * each per-frame question answers for every building in one call.
 */
export type WalkInSetHandle = {
  count(): number;
  /** Building `index`'s bundle directory under `buildings/`, its door and the door leaf's entry. */
  bundle(index: number): string;
  door(index: number): number;
  doorEntry(index: number): string;
  /** Building `index`'s bundle entries, in `frame` order. */
  entries(index: number): string[];
  /** The walk-in cottage building `index` is, by its house collider (#843), or 0. */
  cottage(index: number): number;
  /** Every building's entries, building by building: 16 column-major model floats then 1 shown / 0 hidden each; `open` lists open doors, `viewer` is feet in metres or empty. */
  frame(open: Uint32Array, viewer: Float64Array, dt: number, reducedMotion: boolean): Float32Array;
  /** The eye after every building's indoor boom. */
  camera(viewer: Float64Array, eye: Float64Array, target: Float64Array, dt: number, reduced: boolean): Float64Array;
  /** The strongest interior look at the viewer's feet. */
  lighting(viewer: Float64Array): number;
  /** The lit buildings' lamps, eight floats each. */
  pointLights(): Float64Array;
  /** The walk-in cottages whose room feet at `viewer` stand in. */
  cottagesInside(viewer: Float64Array): Uint32Array;
};

/** The shared presenter's ambient animal loops (`mmorpg_presentation::ambient`, #419). */
export type AmbientAnimalsSource = {
  entries: readonly string[];
  clips: readonly string[];
  /** Each animal's first waypoint, `[x, z]` in units. */
  anchors: readonly (readonly [number, number])[];
  /** Per animal 16 column-major model floats (metres), the clip index and the clip time. */
  frame(seconds: number, animate: boolean): Float32Array;
};

/** The zone's livestock (#1019): the farm animal entry its strays and flocks are drawn with and the clip names their frames index. */
export type LivestockSource = { species: string; clips: readonly string[] };

export type SceneryProvider = {
  readonly scenery: Scenery;
  /** The shared static world both clients draw (#184), straight from the WASM owner. */
  readonly staticScene: StaticSceneContent;
  /** The graybox props a drawn composition kit dresses, sorted (arena only, #526). */
  readonly dressedProps?: () => Uint32Array;
  /** A fresh shared unit presenter for `player`. */
  unitPresenter(player: number): UnitPresenterHandle;
  /** The walk-in buildings' presenters, or null where there are none. */
  readonly buildings: { set(): WalkInSetHandle | null };
  /** The Outpost kit buildings' entries and placed modules (#420), column-major matrices in metres. */
  readonly outpost: { entries: readonly string[]; placements: readonly { key: string; matrix: Float32Array; wear?: number; cottage?: number }[] };
  /** The market square's settlement-prop entries and placed props (#421), column-major matrices in metres. */
  readonly settlement: { entries: readonly string[]; placements: readonly { key: string; matrix: Float32Array; trainingTarget?: number }[] };
  /** A composition kit drawn over the zone's graybox (the Battle Royale fortress kit, #591), if the zone has one. */
  readonly fortress: CompositionKitSource | null;
  /** Greyhaven's trees, rocks and bushes from the `greyhaven-nature` bundle (#49). */
  readonly nature: PlacedKitSource;
  /** Greyhaven's ladders, ropes and ivy from the `climbing-kit` bundle (#621). */
  readonly climbing: PlacedKitSource;
  /** Greyhaven's highland crags dressed with the `crag-kit` rock modules (#668). */
  readonly crag: PlacedKitSource;
  /** The basin's ore veins, from the `gatherables` bundle (#917). */
  readonly gather: PlacedKitSource;
  /** The ore veins (#917) in wire order: centre in units and their full and spent `gather` placements. */
  readonly veins: readonly { x: number; z: number; full: number; spent: number }[];
  /**
   * Every ordinary placed kit of the shared inventory (#683): the limestone blocks Greyhaven's rocks are drawn as
   * (their `standIn` the procedural rocks, #1011), the stones along its watercourses, the meadow's ground details, the
   * Wolfrun Den (#963), the optional discoveries (#913) and any kit registered after them, drawn alike.
   */
  readonly kits: readonly PlacedKitSource[];
  /** Greyhaven's cosmetic ambient animals (#419). */
  readonly ambient: AmbientAnimalsSource;
  readonly livestock: LivestockSource;
  importedRestClip(kind: string): string;
  /** The named core area at `(x, z)` in units, if any. */
  areaAt(x: number, z: number): Area | null;
  /**
   * The raid sites (#530, #1019), the night raid target first: each one's approximate disturbance circle and its aftermath
   * aid task spots in units (#531), in task order; `npc` is the injured guard or wounded civilian to tend, 0 for a breach
   * to mend. A player sees the signal of the site nearest it.
   */
  readonly raidSites: readonly RaidSiteSpots[];
  /** The night raid target's forewarning spots in units (#532): the tracks, the lookout guard and the brace spots. */
  readonly raidPrep: RaidPrepSpots | null;
  /** Presentation relief at `(x, z)` in units; units are drawn raised by it. */
  reliefAt(x: number, z: number): number;
  /** The imported unit models the creatures of area `id` use (#240). */
  regionModels(id: number): readonly string[];
};

const FORMAT = "mmorpg.scenery";
const MAX_TERRAIN_SAMPLES = 1 << 20;
const MAX_PROPS = 1 << 16;
const MAX_AREAS = 64;
const MAX_ROADS = 64;
const MAX_ROAD_POINTS = 256;
/** `[kind, x, feetY, z, yaw, scalePermille, halfX, halfY, halfZ]` per prop and `[prop, colliderId, centre, halfExtents]` per structure. */
const PROP_RECORD_FIELDS = 9;
const STRUCTURE_RECORD_FIELDS = 8;
const KNOWN_KINDS: ReadonlySet<string> = new Set(PROP_KINDS);

type Json = Record<string, unknown>;

function fail(message: string): never {
  throw new Error(`Invalid scenery: ${message}.`);
}

function object(value: unknown, keys: readonly string[], name: string): Json {
  if (typeof value !== "object" || value === null || Array.isArray(value)) {
    fail(`${name} must be an object`);
  }
  const record = value as Json;
  const actual = Object.keys(record);
  if (actual.length !== keys.length || keys.some((key) => !Object.hasOwn(record, key))) {
    fail(`${name} must have exactly ${keys.join(", ")}`);
  }
  return record;
}

function int(value: unknown, name: string, min = -(2 ** 31), max = 2 ** 31 - 1): number {
  if (typeof value !== "number" || !Number.isInteger(value) || value < min || value > max) {
    fail(`${name} must be an integer in [${min}, ${max}]`);
  }
  return value;
}

function list(value: unknown, name: string, maximum: number): readonly unknown[] {
  if (!Array.isArray(value) || value.length > maximum) {
    fail(`${name} must be an array of at most ${maximum} entries`);
  }
  return value;
}

function integers(value: unknown, length: number, name: string, min?: number): number[] {
  const entries = list(value, name, length);
  if (entries.length !== length) {
    fail(`${name} must have ${length} entries`);
  }
  return entries.map((entry, index) => int(entry, `${name}[${index}]`, min));
}

function xz(value: unknown, name: string, min?: number): XZ {
  const [x = 0, z = 0] = integers(value, 2, name, min);
  return [x, z];
}

function xyz(value: unknown, name: string, min?: number): XYZ {
  const [x = 0, y = 0, z = 0] = integers(value, 3, name, min);
  return [x, y, z];
}

function text(value: unknown, name: string): string {
  if (typeof value !== "string" || value.trim().length === 0 || value.length > 64) {
    fail(`${name} must be non-empty text`);
  }
  return value;
}

function color(value: unknown, name: string): Color {
  if (typeof value !== "string" || !/^#[0-9a-f]{6}$/i.test(value)) {
    fail(`${name} must be a #rrggbb colour`);
  }
  return value as Color;
}

/**
 * A grid's shape from the metadata over its sample arrays, kept as they are: every sample's biome is checked against
 * the export's biome table (`known`, 1 per listed ID) without creating anything per sample (#1085).
 */
function decodeTerrain(value: unknown, heights: Int32Array, biomes: Uint8Array, known: Uint8Array, name: string): TerrainGrid {
  const terrain = object(value, ["originXz", "step", "columns", "rows"], name);
  const columns = int(terrain.columns, `${name} columns`, 2, 4096);
  const rows = int(terrain.rows, `${name} rows`, 2, 4096);
  const samples = columns * rows;
  if (samples > MAX_TERRAIN_SAMPLES) {
    fail(`${name} has too many samples`);
  }
  if (!(heights instanceof Int32Array) || !(biomes instanceof Uint8Array) || heights.length !== samples || biomes.length !== samples) {
    fail(`${name} arrays must hold columns × rows samples`);
  }
  for (let index = 0; index < samples; index += 1) {
    if (known[biomes[index]!] !== 1) {
      fail(`${name} sample ${index} uses unknown biome ${biomes[index]}`);
    }
  }
  return { originXz: xz(terrain.originXz, `${name} origin`), step: int(terrain.step, `${name} step`, 1), columns, rows, heights, biomes };
}

function decodePropKinds(value: unknown): PropKind[] {
  const kinds = list(value, "prop kinds", 256).map((entry, index) => {
    const name = text(entry, `prop kind ${index}`);
    if (!KNOWN_KINDS.has(name)) {
      fail(`prop kind ${index} is unknown: ${name}`);
    }
    return name as PropKind;
  });
  if (new Set(kinds).size !== kinds.length) {
    fail("prop kinds must be unique");
  }
  return kinds;
}

/** Whether every one of `count` record fields from `at` is at least `min`. */
function atLeast(records: Int32Array, at: number, count: number, min: number): boolean {
  for (let field = at; field < at + count; field += 1) {
    if (records[field]! < min) { return false; }
  }
  return true;
}

/** The prop records, `PROP_RECORD_FIELDS` numbers each. */
function decodeProps(records: Int32Array, kinds: readonly PropKind[]): Prop[] {
  if (!(records instanceof Int32Array) || records.length % PROP_RECORD_FIELDS !== 0 || records.length / PROP_RECORD_FIELDS > MAX_PROPS) {
    fail(`props must be whole records of ${PROP_RECORD_FIELDS} numbers, at most ${MAX_PROPS}`);
  }
  const props: Prop[] = [];
  for (let at = 0; at < records.length; at += PROP_RECORD_FIELDS) {
    const index = at / PROP_RECORD_FIELDS;
    const kind = kinds[records[at]!];
    if (kind === undefined) {
      fail(`prop ${index} has no kind ${records[at]}`);
    }
    const yaw = records[at + 4]!;
    const scale = records[at + 5]!;
    if (yaw < 0 || yaw > 65_535) {
      fail(`prop ${index} yaw must be a u16`);
    }
    if (scale < 1 || scale > 65_535) {
      fail(`prop ${index} scale must be in [1, 65535] permille`);
    }
    if (!atLeast(records, at + 6, 3, 1)) {
      fail(`prop ${index} half extents must be positive`);
    }
    props.push({
      kind,
      position: [records[at + 1]!, records[at + 2]!, records[at + 3]!],
      yaw,
      scale: scale / 1_000,
      halfExtents: [records[at + 6]!, records[at + 7]!, records[at + 8]!],
      collider: null,
    });
  }
  return props;
}

/** Attaches every structure's exact collider box to its prop; each prop and collider appears once. */
function attachStructures(records: Int32Array, props: Prop[]): void {
  if (!(records instanceof Int32Array) || records.length % STRUCTURE_RECORD_FIELDS !== 0) {
    fail(`structures must be whole records of ${STRUCTURE_RECORD_FIELDS} numbers`);
  }
  const colliders = new Set<number>();
  for (let at = 0; at < records.length; at += STRUCTURE_RECORD_FIELDS) {
    const index = at / STRUCTURE_RECORD_FIELDS;
    const propIndex = records[at]!;
    const prop = propIndex >= 0 ? props[propIndex] : undefined;
    if (!prop) {
      fail(`structure ${index} names missing prop ${propIndex}`);
    }
    if (prop.collider) {
      fail(`prop ${propIndex} has two structures`);
    }
    const id = records[at + 1]!;
    if (id < 0 || colliders.has(id)) {
      fail(`collider ${id} has two structures or is negative`);
    }
    if (!atLeast(records, at + 5, 3, 1)) {
      fail(`structure ${index} half extents must be positive`);
    }
    colliders.add(id);
    props[propIndex] = {
      ...prop,
      collider: {
        id,
        center: [records[at + 2]!, records[at + 3]!, records[at + 4]!],
        halfExtents: [records[at + 5]!, records[at + 6]!, records[at + 7]!],
      },
    };
  }
}

function decodeRoad(value: unknown, index: number): Road {
  const road = object(value, ["name", "halfWidth", "points"], `road ${index}`);
  const points = list(road.points, `road ${index} points`, MAX_ROAD_POINTS)
    .map((point, pointIndex) => xz(point, `road ${index} point ${pointIndex}`));
  if (points.length < 2) {
    fail(`road ${index} needs at least two points`);
  }
  return { name: text(road.name, `road ${index} name`), halfWidth: int(road.halfWidth, `road ${index} half width`, 1), points };
}

function finite(value: unknown, name: string, min = -Infinity): number {
  if (typeof value !== "number" || !Number.isFinite(value) || value < min) {
    fail(`${name} must be a finite number in range`);
  }
  return value;
}

function mapPoint(value: unknown, name: string, min?: number): XZ {
  const point = list(value, name, 2);
  if (point.length !== 2) {
    fail(`${name} must have two coordinates`);
  }
  return [finite(point[0], name, min), finite(point[1], name, min)];
}

function decodeMinimap(value: unknown): MinimapGeometry {
  const map = object(value, ["min", "max", "roads", "water", "streams", "buildings", "trees"], "minimap");
  const min = mapPoint(map.min, "minimap min");
  const max = mapPoint(map.max, "minimap max");
  if (min[0] >= max[0] || min[1] >= max[1]) { fail("minimap bounds are inverted or empty"); }
  return {
    min, max,
    roads: list(map.roads, "minimap roads", MAX_ROADS).map((value) => {
      const road = object(value, ["points", "width"], "minimap road");
      const points = list(road.points, "minimap road points", MAX_ROAD_POINTS);
      if (points.length < 2) { fail("minimap road needs at least two points"); }
      return { points: points.map((point) => mapPoint(point, "minimap road point")), width: finite(road.width, "minimap road width", 0) };
    }),
    water: list(map.water, "minimap water", 64).map((value) => {
      const water = object(value, ["center", "radii"], "minimap lake");
      return { center: mapPoint(water.center, "minimap lake center"), radii: mapPoint(water.radii, "minimap lake radii", 0) };
    }),
    streams: list(map.streams, "minimap streams", 8).map((value) => {
      const stream = object(value, ["points", "indices"], "minimap stream");
      const points = list(stream.points, "minimap stream points", 4096)
        .map((point) => mapPoint(point, "minimap stream point"));
      const rawIndices = list(stream.indices, "minimap stream indices", 8192);
      const indices = integers(rawIndices, rawIndices.length, "minimap stream indices", 0);
      if (indices.length % 3 !== 0 || indices.some((index) => index >= points.length)) {
        fail("minimap stream indices must form triangles over its points");
      }
      return { points, indices };
    }),
    buildings: list(map.buildings, "minimap buildings", MAX_PROPS).map((value) => {
      const building = object(value, ["kind", "corners"], "minimap building");
      const corners = list(building.corners, "minimap building corners", 4);
      if (corners.length !== 4) { fail("minimap building needs four corners"); }
      return {
        kind: text(building.kind, "minimap building kind"),
        corners: corners.map((corner) => mapPoint(corner, "minimap building corner")),
      };
    }),
    trees: list(map.trees, "minimap trees", MAX_PROPS).map((value) => {
      const tree = object(value, ["kind", "center", "radius"], "minimap tree");
      return { kind: text(tree.kind, "minimap tree kind"), center: mapPoint(tree.center, "minimap tree center"), radius: finite(tree.radius, "minimap tree radius", 0) };
    }),
  };
}

/**
 * Strictly decodes the export at the WASM boundary; unknown shapes fail closed. The metadata is checked field by field,
 * the bulk arrays by length and range only, and the terrain arrays become the grids as they are (#1085).
 */
export function decodeScenery(parts: SceneryExportParts): Scenery {
  let parsed: unknown;
  try {
    parsed = JSON.parse(parts.metadata);
  } catch {
    fail("metadata is not JSON");
  }
  const root = object(parsed, [
    "format", "source", "contentRevision", "presentationFingerprint", "unitsPerMetre", "playerHalfExtents",
    "terrain", "farTerrain", "biomes", "propKinds", "roads", "water", "areas", "minimap",
  ], "export");
  if (root.format !== FORMAT) {
    fail(`unsupported format ${String(root.format)}`);
  }
  if (typeof root.contentRevision !== "string" || !/^(0|[1-9][0-9]{0,19})$/.test(root.contentRevision)) {
    fail("content revision must be a canonical decimal u64");
  }
  const contentRevision = BigInt(root.contentRevision);
  if (contentRevision > 0xffff_ffff_ffff_ffffn) {
    fail("content revision exceeds u64");
  }
  if (typeof root.presentationFingerprint !== "string" || !/^[0-9a-f]{16}$/.test(root.presentationFingerprint)) {
    fail("presentation fingerprint must be a canonical hexadecimal u64");
  }
  const biomes = list(root.biomes, "biomes", 256).map((value, index) => {
    const biome = object(value, ["id", "name", "color"], `biome ${index}`);
    return { id: int(biome.id, `biome ${index} id`, 0, 255), name: text(biome.name, `biome ${index} name`), color: color(biome.color, `biome ${index} colour`) };
  });
  const known = new Uint8Array(256);
  for (const biome of biomes) {
    if (known[biome.id] === 1) {
      fail("biome IDs must be unique");
    }
    known[biome.id] = 1;
  }
  const areas = list(root.areas, "areas", MAX_AREAS).map((value, index) => {
    const area = object(value, ["id", "name", "minXz", "maxXz"], `area ${index}`);
    const minXz = xz(area.minXz, `area ${index} min`);
    const maxXz = xz(area.maxXz, `area ${index} max`);
    if (minXz[0] > maxXz[0] || minXz[1] > maxXz[1]) {
      fail(`area ${index} bounds are inverted`);
    }
    return { id: int(area.id, `area ${index} id`, 0, 65_535), name: text(area.name, `area ${index} name`), minXz, maxXz };
  });
  if (new Set(areas.map((area) => area.id)).size !== areas.length) {
    fail("area IDs must be unique");
  }
  const props = decodeProps(parts.props, decodePropKinds(root.propKinds));
  attachStructures(parts.structures, props);
  return {
    source: text(root.source, "source"),
    contentRevision,
    presentationFingerprint: root.presentationFingerprint,
    unitsPerMetre: int(root.unitsPerMetre, "units per metre", 1),
    playerHalfExtents: xyz(root.playerHalfExtents, "player half extents", 1),
    terrain: decodeTerrain(root.terrain, parts.terrainHeights, parts.terrainBiomes, known, "terrain"),
    farTerrain: decodeTerrain(root.farTerrain, parts.farTerrainHeights, parts.farTerrainBiomes, known, "far terrain"),
    biomes,
    props,
    roads: list(root.roads, "roads", MAX_ROADS).map(decodeRoad),
    water: list(root.water, "water", 64).map((value, index) => {
      const water = object(value, ["centerXz", "radiiXz", "surfaceY"], `water ${index}`);
      return {
        centerXz: xz(water.centerXz, `water ${index} centre`),
        radiiXz: xz(water.radiiXz, `water ${index} radii`, 1),
        surfaceY: int(water.surfaceY, `water ${index} surface`),
      };
    }),
    areas,
    minimap: decodeMinimap(root.minimap),
  };
}

/** A kit's placements from the generic kit API (#1085): per placement its entry, column-major matrix in metres and tint (#1675). */
function kitPlacements(content: SceneryContent, kit: string): { key: string; matrix: Float32Array; tint: number }[] {
  const models = content.kitModels(kit);
  const tints = content.kitTints(kit);
  return content.kitKeys(kit).map((key, index) => ({ key, matrix: models.slice(index * 16, index * 16 + 16), tint: tints[index] ?? 1 }));
}

/** A bundle the shared presentation places (#49, #621): its entries, placements and level selection. */
function placedKit(content: SceneryContent, kit: string, bundle?: KitBundle): PlacedKitSource {
  return {
    kit,
    ...(bundle ? { bundle } : {}),
    entries: content.kitEntries(kit),
    placements: kitPlacements(content, kit),
    lods: (descriptor: string) => new content.KitLods(kit, descriptor),
    surface: (descriptor: string) => {
      const surface = content.kitSurface(descriptor);
      return surface === undefined ? null : JSON.parse(surface) as LayeredSurface;
    },
    surfaceDetail: (descriptor: string) => {
      const detail = content.kitSurfaceDetail(descriptor);
      return detail === undefined ? null : JSON.parse(detail) as KitSurfaceDetail;
    },
  };
}

/**
 * Decodes the export once and routes relief/area queries to the Rust owners. `exported` is the export's parts when the
 * page's derivation worker already read them (#855); otherwise they are read from `content`.
 */
export function createSceneryProvider(content: SceneryContent, exported?: SceneryExportParts): SceneryProvider {
  const scenery = decodeScenery(exported ?? sceneryExportParts(content.scenery()));
  const areasById = new Map(scenery.areas.map((area) => [area.id, area]));
  const regionModels = new Map((JSON.parse(content.regionModels()) as { area: number; models: string[] }[])
    .map((region) => [region.area, region.models]));
  return {
    regionModels: (id) => regionModels.get(id) ?? [],
    scenery,
    staticScene: content,
    unitPresenter: (player) => new content.UnitPresenter(player),
    buildings: {
      set: () => new content.WalkInSet(),
    },
    outpost: (() => {
      const wear = content.kitWear("outpost");
      // The walk-in cottages' roof parts (#843): placement index, then its cottage's house.
      const roofs = content.cottageRoofs();
      const cottage = new Map<number, number>();
      for (let at = 0; at + 1 < roofs.length; at += 2) { cottage.set(roofs[at]!, roofs[at + 1]!); }
      return {
        entries: content.kitEntries("outpost"),
        placements: kitPlacements(content, "outpost").map((placement, index) => ({ ...placement, wear: wear[index] ?? 0, ...(cottage.has(index) ? { cottage: cottage.get(index)! } : {}) })),
      };
    })(),
    settlement: (() => {
      const targets = content.settlementTrainingTargets();
      const placements = kitPlacements(content, "settlement").map((placement, index) => {
        const trainingTarget = targets[index];
        return trainingTarget ? { ...placement, trainingTarget } : placement;
      });
      return { entries: content.kitEntries("settlement"), placements };
    })(),
    fortress: null,
    nature: placedKit(content, "nature"),
    climbing: placedKit(content, "climbing"),
    crag: placedKit(content, "crag"),
    gather: placedKit(content, "gather"),
    veins: (() => {
      const nodes = content.gatherNodes();
      const slots = content.veinSlots();
      return Array.from({ length: Math.floor(nodes.length / 2) }, (_, index) => ({
        x: nodes[index * 2]!, z: nodes[index * 2 + 1]!, full: slots[index * 2] ?? 0, spent: slots[index * 2 + 1] ?? 0,
      }));
    })(),
    kits: (JSON.parse(content.placedKits()) as (KitBundle & { name: string; standIn: keyof DrawnKits | null })[])
      .map(({ name, bundle, descriptor, label, standIn }) => ({
        ...placedKit(content, name, { bundle, descriptor, label }),
        ...(standIn ? { standIn } : {}),
      })),
    ambient: (() => {
      // Each animal at rest on its first waypoint (`kitModels("ambient")`): the anchor is the model's translation in units.
      const models = content.kitModels("ambient");
      const anchor = (index: number, axis: number) => Math.round(models[index * 16 + axis]! * scenery.unitsPerMetre);
      return {
        entries: content.kitKeys("ambient"),
        clips: content.ambientAnimalClips(),
        anchors: Array.from({ length: models.length / 16 }, (_, index) => [anchor(index, 12), anchor(index, 14)] as const),
        frame: (seconds: number, animate: boolean) => content.ambientAnimalFrame(seconds, animate),
      };
    })(),
    livestock: { species: content.livestockSpecies(), clips: content.ambientAnimalClips() },
    importedRestClip(kind) {
      const clip = content.importedRestClip(kind);
      if (clip === undefined) {
        throw new Error(`No imported unit model ${kind}.`);
      }
      return clip;
    },
    raidSites: raidSites(content.raidArea(), content.raidAid()),
    raidPrep: prepSpots(content.raidPrep()),
    areaAt(x, z) {
      const id = content.areaAt(Math.round(x), Math.round(z));
      if (id === undefined) {
        return null;
      }
      const area = areasById.get(id);
      if (!area) {
        throw new Error(`Area ${id} is missing from the scenery export.`);
      }
      return area;
    },
    reliefAt(x, z) {
      return content.reliefAt(Math.round(x), Math.round(z));
    },
  };
}
