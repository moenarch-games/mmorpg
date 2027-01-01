import init, * as generated from "../generated/mmorpg-wasm/mmorpg_wasm.js";
import type { DerivedWorldMessage, DerivedWorldRequest, EntryProjectionRequest, ZoneToDerive } from "./derived-world";
import { sceneryExportParts } from "./scenery";
import { DEFAULT_ZONE } from "./start-zone";

/**
 * Derives the presented world's scenery, static scene and grass away from the page (#855), in this worker's own
 * instance of the same `mmorpg-wasm` build, so every value equals the page's own derivation. The page sends the compiled
 * module first, then the start zone it hosts (#2117) with what its release-keyed derived-data cache held (terrain grids
 * and the zone content's base parts, or nulls). Answers five times: the zone content's costly base parts and compiled
 * definitions first (`hostedContentSeed`, which the page seeds instead of building them; null when this worker seeded
 * the cached ones too and for a zone other than Greyhaven, which has no seed), then the terrain
 * grids and scenery
 * export, then the static scene's layout, buffers and skeleton (with the terrain's overlay weights), then the terrain
 * tiles' far levels (which the page's tiles then skip), then the grass's seed. From when its content is in, it also
 * answers the page's entry projections (#1919, `entryProjection` over the one stored entry the page sent), between those
 * steps and after them, until the page ends it.
 */
const scope = self as unknown as {
  onmessage: ((event: MessageEvent<DerivedWorldRequest>) => void) | null;
  postMessage(message: DerivedWorldMessage, transfer?: Transferable[]): void;
};

type Cached = { zone: ZoneToDerive; grids: Uint8Array | null; content: Int32Array | null };
let supplyCached: (cached: Cached) => void = () => {};
const cached = new Promise<Cached>((resolve) => { supplyCached = resolve; });
let supplyDressing: (files: Uint8Array[]) => void = () => {};
const dressing = new Promise<Uint8Array[]>((resolve) => { supplyDressing = resolve; });
/**
 * Settles once the zone content and its dressing are in (false when the derivation failed before): entry
 * projections wait for them, then run between the derivation's later steps, which yield to them (#1919).
 */
let contentIn: (ready: boolean) => void = () => {};
const content = new Promise<boolean>((resolve) => { contentIn = resolve; });

scope.onmessage = ({ data }) => {
  if (data.kind === "projection") {
    void content.then((ready) => { answerProjection(data.id, ready ? data.request : null); });
    return;
  }
  if (data.kind === "cached") {
    supplyCached({ zone: data.zone, grids: data.grids, content: data.content });
    return;
  }
  if (data.kind === "dressing") {
    supplyDressing(data.files);
    return;
  }
  void derive(data.module).catch((error: unknown) => {
    contentIn(false);
    scope.postMessage({ kind: "failed", message: error instanceof Error ? error.message : String(error) });
  });
};

/**
 * The page's `entryProjection` in this instance, over a storage that holds only the selected character's entry (the
 * projection reads nothing else and writes nothing). Null when it fails: the page then makes it itself and reports why.
 */
function answerProjection(id: number, request: EntryProjectionRequest | null): void {
  let bytes: Uint8Array | null = null;
  if (request) {
    const { character, entry } = request;
    const entries = {
      read: (key: string) => key === character ? entry : undefined,
      write: () => { throw new Error("the entry projection writes nothing"); },
    };
    try {
      bytes = generated.entryProjection(entries, character, request.zone, request.classId, request.sex, request.checkpoint, request.look, request.physique);
    } catch {
      bytes = null;
    }
  }
  scope.postMessage({ kind: "projection", id, bytes }, bytes ? [bytes.buffer] : []);
}

/** Lets the page's queued entry projections run before the next step. */
function yieldToRequests(): Promise<void> {
  return new Promise((resolve) => { setTimeout(resolve, 0); });
}

async function derive(module: WebAssembly.Module): Promise<void> {
  await init({ module_or_path: module });
  // `bun run dev` only (#1591): this instance derives from the same edited content as the page's.
  if (import.meta.env.DEV) { await (await import("../dev-content")).installEditedContent(generated, true); }
  // The whole derivation's heap in one grow, not thousands (#855).
  generated.reserveDerivationHeap();
  const { zone: { zone, name }, grids, content: cachedContent } = await cached;
  generated.presentZone(zone);
  // A cached seed of this release spares the content's costliest build here too; a damaged one is built as before.
  if (zone !== DEFAULT_ZONE) {
    scope.postMessage({ kind: "content", seed: null });
  } else if (cachedContent && generated.LocalZone.seedHostedContent(cachedContent)) {
    scope.postMessage({ kind: "content", seed: null });
  } else {
    const content = generated.LocalZone.hostedContentSeed();
    scope.postMessage({ kind: "content", seed: content }, [content.buffer]);
  }
  for (const file of await dressing) { generated.seedZoneDressing(name, file); }
  // Entry projections asked for meanwhile run now, and between the later steps (#1919).
  contentIn(true);
  await yieldToRequests();
  // The rest of the content, then the presentation scenery without its grids.
  generated.reliefAt(0, 0);
  if (grids) { generated.seedTerrainGrids(grids); }
  const terrain = generated.terrainGridCache();
  const scenery = sceneryExportParts(generated.scenery());
  scope.postMessage({ kind: "scenery", grids: terrain, scenery }, [
    terrain.buffer, scenery.terrainHeights.buffer, scenery.terrainBiomes.buffer, scenery.farTerrainHeights.buffer,
    scenery.farTerrainBiomes.buffer, scenery.props.buffer, scenery.structures.buffer,
  ]);
  await yieldToRequests();
  const vertices = generated.staticSceneVertices();
  const indices = generated.staticSceneIndices();
  const models = generated.staticSceneModels();
  const skeleton = generated.staticSceneSkeleton();
  const layout = generated.staticSceneLayout();
  scope.postMessage(
    { kind: "scene", layout, vertices, indices, models, skeleton },
    [layout.buffer, vertices.buffer, indices.buffer, models.buffer, skeleton.buffer],
  );
  await yieldToRequests();
  const levels = generated.terrainFarLevels();
  scope.postMessage({ kind: "far", prefix: generated.staticScenePrefix(), levels }, [levels.buffer]);
  await yieldToRequests();
  const grass = generated.grassSeed();
  scope.postMessage({ kind: "grass", grass }, [grass.buffer]);
}
