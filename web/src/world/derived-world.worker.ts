import init, * as generated from "../generated/mmorpg-wasm/mmorpg_wasm.js";
import type { DerivedWorldMessage, DerivedWorldRequest } from "./derived-world";
import { sceneryExportParts } from "./scenery";

/**
 * Derives the presented world's scenery, static scene and grass away from the page (#855), in this worker's own
 * instance of the same `mmorpg-wasm` build, so every value equals the page's own derivation. The page sends the compiled
 * module first, then what its release-keyed derived-data cache held (terrain grids and the zone content's base parts, or
 * nulls). Answers five times: the zone content's costly base parts and compiled definitions first (`hostedContentSeed`,
 * which the page seeds instead of building them; null when this worker seeded the cached ones too), then the terrain
 * grids and scenery
 * export, then the static scene's layout, buffers and skeleton (with the terrain's overlay weights), then the terrain
 * tiles' far levels (which the page's tiles then skip), then the grass's seed. The page ends the worker after the fifth.
 */
const scope = self as unknown as {
  onmessage: ((event: MessageEvent<DerivedWorldRequest>) => void) | null;
  postMessage(message: DerivedWorldMessage, transfer?: Transferable[]): void;
};

type Cached = { grids: Uint8Array | null; content: Int32Array | null };
let supplyCached: (cached: Cached) => void = () => {};
const cached = new Promise<Cached>((resolve) => { supplyCached = resolve; });
let supplyNature: (bytes: Uint8Array) => void = () => {};
const nature = new Promise<Uint8Array>((resolve) => { supplyNature = resolve; });

scope.onmessage = ({ data }) => {
  if (data.kind === "cached") {
    supplyCached({ grids: data.grids, content: data.content });
    return;
  }
  if (data.kind === "nature") {
    supplyNature(data.bytes);
    return;
  }
  void derive(data.module).catch((error: unknown) => {
    scope.postMessage({ kind: "failed", message: error instanceof Error ? error.message : String(error) });
  });
};

async function derive(module: WebAssembly.Module): Promise<void> {
  await init({ module_or_path: module });
  // `bun run dev` only (#1591): this instance derives from the same edited content as the page's.
  if (import.meta.env.DEV) { await (await import("../dev-content")).installEditedContent(generated, true); }
  // The whole derivation's heap in one grow, not thousands (#855).
  generated.reserveDerivationHeap();
  const { grids, content: cachedContent } = await cached;
  // A cached seed of this release spares the content's costliest build here too; a damaged one is built as before.
  if (cachedContent && generated.LocalZone.seedHostedContent(cachedContent)) {
    scope.postMessage({ kind: "content", seed: null });
  } else {
    const content = generated.LocalZone.hostedContentSeed();
    scope.postMessage({ kind: "content", seed: content }, [content.buffer]);
  }
  generated.seedNatureDressing(await nature);
  // The rest of the content, then the presentation scenery without its grids.
  generated.reliefAt(0, 0);
  if (grids) { generated.seedTerrainGrids(grids); }
  const terrain = generated.terrainGridCache();
  const scenery = sceneryExportParts(generated.scenery());
  scope.postMessage({ kind: "scenery", grids: terrain, scenery }, [
    terrain.buffer, scenery.terrainHeights.buffer, scenery.terrainBiomes.buffer, scenery.farTerrainHeights.buffer,
    scenery.farTerrainBiomes.buffer, scenery.props.buffer, scenery.structures.buffer,
  ]);
  const vertices = generated.staticSceneVertices();
  const indices = generated.staticSceneIndices();
  const models = generated.staticSceneModels();
  const skeleton = generated.staticSceneSkeleton();
  const layout = generated.staticSceneLayout();
  scope.postMessage(
    { kind: "scene", layout, vertices, indices, models, skeleton },
    [layout.buffer, vertices.buffer, indices.buffer, models.buffer, skeleton.buffer],
  );
  const levels = generated.terrainFarLevels();
  scope.postMessage({ kind: "far", prefix: generated.staticScenePrefix(), levels }, [levels.buffer]);
  const grass = generated.grassSeed();
  scope.postMessage({ kind: "grass", grass }, [grass.buffer]);
}
