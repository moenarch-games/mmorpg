import { TICK_HZ } from "../replication";
import { decodeCatalog, type ContentCatalog } from "./catalog";
import type { LocalCharacters } from "./local-characters";
import { LocalZoneSource, type LocalZoneHandle } from "./local-zone-source";
import { nextTask, PREPARE_STEP_MS } from "./paced-links";
import { createSceneryProvider, type SceneryContent, type SceneryExportParts, type SceneryProvider } from "./scenery";

/** The initialised wasm-bindgen module surface the local world needs. */
export type LocalZoneModule = SceneryContent & {
  LocalZone: {
    /** A fresh world whose rolls also derive from the page's secret `worldSeed` (#1111). */
    withWorldSeed(worldSeed: bigint): LocalZoneHandle;
    fromCheckpoint(checkpoint: Uint8Array): LocalZoneHandle;
    /** The content revision a fresh zone hosts, without building one (#855). */
    hostedContentRevision(): bigint;
  };
  /** The same zones built in steps (#1919). */
  LocalZoneBuild: {
    withWorldSeed(worldSeed: bigint): LocalZoneBuildHandle;
    fromCheckpoint(checkpoint: Uint8Array): LocalZoneBuildHandle;
  };
  /** The versioned content catalog export. */
  catalog(): string;
  /** The rate the local host advances at (`mmorpg_core::TICK_HZ`). */
  tickHz(): number;
};

export type LocalWorld = { source: LocalZoneSource; scenery: SceneryProvider; catalog: ContentCatalog };

/**
 * The page's local zone source (resuming the browser's saved world on entry)
 * plus the scenery and content catalog of the same content revision.
 * Mismatched content stops entry instead of drawing or naming a different world. `scenery` is the scenery export's parts
 * when the page's derivation worker already read them (#855, #1085).
 */
export function createLocalWorld(module: LocalZoneModule, characters: LocalCharacters, scenery?: SceneryExportParts): LocalWorld {
  if (module.tickHz() !== TICK_HZ) {
    throw new Error(`The local zone runs at ${module.tickHz()} Hz, not the browser's ${TICK_HZ} Hz.`);
  }
  const provider = createSceneryProvider(module, scenery);
  const catalog = decodeCatalog(module.catalog());
  const revision = module.LocalZone.hostedContentRevision();
  for (const [name, found] of [["Scenery", provider.scenery.contentRevision], ["Catalog", catalog.contentRevision]] as const) {
    if (found !== revision) {
      throw new Error(`${name} content revision ${found} does not match zone revision ${revision}.`);
    }
  }
  const createZone = (checkpoint: Uint8Array | undefined) =>
    builtZone(checkpoint ? module.LocalZoneBuild.fromCheckpoint(checkpoint) : module.LocalZoneBuild.withWorldSeed(freshWorldSeed()));
| undefined) =>
    checkpoint ? module.LocalZone.fromCheckpoint(checkpoint) : module.LocalZone.withWorldSeed(freshWorldSeed());
  return { source: new LocalZoneSource(createZone, characters), scenery: provider, catalog };
}

/** The wasm-bindgen `LocalZoneBuild`: a local zone built a part at a time (#1919). */
export type LocalZoneBuildHandle = {
  /** Adds up to `colliders` more of the static world; true when only `finish` is left. */
  step(colliders: number): boolean;
  /** The built zone; consumes the build. */
  finish(): LocalZoneHandle;
  free(): void;
};

/**
 * Authored colliders one call of a build's step adds: a few milliseconds of the zone's 15,000 colliders when their
 * shapes are prepared (`prewarmLocalZone`), so a task's steps end near its budget.
 */
export const BUILD_COLLIDERS_PER_CALL = 1_000;

/**
 * The zone `build` makes, built in tasks of their own of about `PREPARE_STEP_MS` each (#1919: one task of 260–630 ms
 * before). The rest of the static world and the finish take a task each.
 */
export async function builtZone(build: LocalZoneBuildHandle): Promise<LocalZoneHandle> {
  try {
    for (let done = false; !done;) {
      await nextTask();
      const start = performance.now();
      do { done = build.step(BUILD_COLLIDERS_PER_CALL); } while (!done && performance.now() - start < PREPARE_STEP_MS);
    }
    await nextTask();
  } catch (error) {
    build.free();
    throw error;
  }
  return build.finish();
}

/**
 * A new world's own seed from the browser's randomness (#1111); the saved world keeps it.
 * Never 0, which would mean the content's public seed alone.
 */
export function freshWorldSeed(): bigint {
  for (;;) {
    const seed = crypto.getRandomValues(new BigUint64Array(1))[0] ?? 0n;
    if (seed !== 0n) { return seed; }
  }
}
