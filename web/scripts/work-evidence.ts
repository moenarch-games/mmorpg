/**
 * Work evidence for the browser operations of `.performance/contract.json` (#1120): `world-frame`, `scenery-frame`,
 * `static-batch-views`, `ambient-clips`, `sun-shadow-casters`, `entry-prebuild`, `paced-program-links`, `scene-matrix-frame`, `unit-held-items`, `stick-figure-frame`, `fresh-fighter-frame`, `unit-pose-frame`, `kit-rest-frames`, `ambient-skin-draws`, `grass-field-frame`, `projection-rules`, `page-frame`, `hud-texts`, `panel-views`, `walk-in-frame`, `scenery-decode` and `gpu-world-frame`. Each is measured by the same helper in `tests/support/work/` that its bun test
 * asserts through, at every scale point the contract declares, and written as `{ "operations": [...] }` to the path
 * given as the first argument; `scripts/operation-work.py` merges it with the Rust examples' samples. Counters only;
 * nothing is timed.
 *
 * A new browser operation adds a helper under `tests/support/work/`, calls it from its test and adds its id to
 * `MEASUREMENTS` below.
 *
 *   bun scripts/work-evidence.ts <out.json>
 */
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

// The test preload builds and instantiates `mmorpg-wasm` (bunfig.toml); the measurements import its generated bindings,
// so they load only after it has run.
await import("../tests/support/wasm");
const { shadowLodReady } = await import("../src/world/shadow-lod");
const { largestClipsSampledPerFrame } = await import("../tests/support/work/ambient-clips");
const { prebuildThenEnter } = await import("../tests/support/work/entry-prebuild");
const { earlyUseIssues, pacedProgramLinks } = await import("../tests/support/work/paced-links");
const { ingestedRuleReads } = await import("../tests/support/work/projection-rules");
const { pageFrameObjects } = await import("../tests/support/work/page-frame");
const { walkInFrames } = await import("../tests/support/work/walk-in-frame");
const { sceneMatrixFrames } = await import("../tests/support/work/scene-matrix-frame");
const { heldItemFrames } = await import("../tests/support/work/unit-held-items");
const { returningFiguresMade, unitPoseFrames } = await import("../tests/support/work/unit-pose");
const { stickFigureFrames } = await import("../tests/support/work/stick-figures");
const { freshFighterFrames } = await import("../tests/support/work/fresh-fighters");
const { kitRestFrames } = await import("../tests/support/work/kit-rest-frames");
const { skinDraws } = await import("../tests/support/work/skin-draws");
const { grassFieldFrames } = await import("../tests/support/work/grass-field");
const { gpuWorldFrames } = await import("../tests/support/work/gpu-world-frame");
const { hudTextReadsPerProjection } = await import("../tests/support/work/hud-texts");
const { panelViewReadsPerProjection } = await import("../tests/support/work/panel-views");
const { greyhavenScenery, warmSceneryFrames } = await import("../tests/support/work/scenery-frame");
const { staticBatchView } = await import("../tests/support/work/static-batch-views");
const { sceneryDecodeWork } = await import("../tests/support/work/scenery-decode");
const { largestFrameCascadeRedraws, largestFrameKitShadowCasterExtraPercent, unitShadowTrianglePercent } = await import("../tests/support/work/sun-shadow-casters");
const { largestSceneLightReply, warmActionBar, warmWorldFrames } = await import("../tests/support/work/world-frame");

type Point = Record<string, number>;
type Measure = (point: Point) => Record<string, number> | Promise<Record<string, number>>;

/** The point's value of `dimension`, which the contract must declare. */
function at(point: Point, dimension: string): number {
  const value = point[dimension];
  if (value === undefined) { throw new Error(`scale point ${JSON.stringify(point)} has no ${dimension}`); }
  return value;
}

await shadowLodReady;
const { scene } = await greyhavenScenery();
const [nearShadow, middleShadow, farShadow] = await unitShadowTrianglePercent();

const MEASUREMENTS: Record<string, Measure> = {
  "world-frame": (point) => {
    const frames = at(point, "frames");
    const { largestFrameStageCalls, panelRenders, rootRebuilds } = warmWorldFrames(frames);
    return {
      largest_frame_stage_calls: largestFrameStageCalls,
      panel_renders: panelRenders,
      root_rebuilds: rootRebuilds,
      action_bar_decodes: warmActionBar(frames).bar.decodes,
      largest_scene_light_reply: largestSceneLightReply(frames),
    };
  },
  "scenery-frame": (point) => {
    const { built, reused } = warmSceneryFrames(scene, at(point, "frames"));
    if (!reused) { throw new Error("scenery-frame: a warm frame handed out a batch the first frame did not"); }
    return { instance_batch_views_built: built };
  },
  "static-batch-views": (point) => {
    const { subDraws, calls } = staticBatchView(at(point, "region_metres"));
    return { view_sub_draws: subDraws, view_calls: calls };
  },
  "ambient-clips": (point) => ({
    largest_clips_sampled_per_frame: largestClipsSampledPerFrame(at(point, "placed"), at(point, "visible_near"), at(point, "visible_middle")),
  }),
  "sun-shadow-casters": (point) => ({
    largest_frame_cascade_redraws: largestFrameCascadeRedraws(at(point, "frames")),
    unit_near_shadow_triangle_percent: nearShadow!,
    // The contract bounds the middle and far cascades together.
    unit_far_shadow_triangle_percent: Math.max(middleShadow!, farShadow!),
    // At the sun's 10° sweep floor, the longest shadow sweep (#1038).
    kit_shadow_caster_extra_percent: largestFrameKitShadowCasterExtraPercent(at(point, "frames"), 10),
  }),
  "scene-matrix-frame": (point) => {
    const { recomputed, skeletonUpdates, walks, skeletonsPerAnimal } = sceneMatrixFrames(at(point, "placed"), at(point, "posed"), 32);
    return {
      largest_frame_subtrees_recomputed: recomputed,
      largest_frame_skeleton_updates: skeletonUpdates,
      largest_frame_scene_walks: walks,
      skeletons_per_animal: skeletonsPerAnimal,
    };
  },
  "unit-held-items": (point) => {
    const { recomputed, hidden } = heldItemFrames(at(point, "carried"), at(point, "shown"), 16);
    return { largest_frame_item_nodes_recomputed: recomputed, largest_frame_hidden_item_nodes_recomputed: hidden };
  },
  "stick-figure-frame": (point) => {
    const { instances, items, measured } = stickFigureFrames(at(point, "players"), 12);
    return { largest_frame_instances: instances, largest_frame_item_boxes: items, warm_frame_items_measured: measured };
  },
  "fresh-fighter-frame": (point) => {
    const { instances, ribbon, repeated, models, built, vertices } = freshFighterFrames(at(point, "fighters"), 24);
    return {
      combat_overlay_vertices: vertices, largest_frame_instances: instances, largest_frame_ribbon_pieces: ribbon, repeated_tick_ribbon_pieces: repeated,
      largest_frame_models_placed: models, warm_frame_models_copied: built,
    };
  },
  "unit-pose-frame": (point) => {
    const { lookups, matrices, poses } = unitPoseFrames(at(point, "still"), at(point, "moving"), 12);
    return { largest_frame_name_lookups: lookups, largest_frame_matrix_allocations: matrices, largest_frame_poses: poses,
      returning_figures_made: returningFiguresMade(Math.min(12, at(point, "still") + at(point, "moving"))) };
  },
  "kit-rest-frames": (point) => {
    const { emptyMeshes, drawnMeshes } = kitRestFrames(at(point, "levels"), 16);
    return { largest_rest_frame_empty_meshes: emptyMeshes, largest_rest_frame_drawn_meshes: drawnMeshes };
  },
  "ambient-skin-draws": (point) => {
    const { meshesPerAnimal, materialsPerSpecies, skeletonsPerAnimal } = skinDraws(at(point, "materials"));
    return { meshes_per_animal: meshesPerAnimal, materials_per_species: materialsPerSpecies, skeletons_per_animal: skeletonsPerAnimal };
  },
  "grass-field-frame": (point) => {
    const { squares, added, removed } = grassFieldFrames(at(point, "tiles"));
    return { largest_frame_squares: squares, rest_frame_tiles_added: added, rest_frame_tiles_removed: removed };
  },
  "projection-rules": (point) => ({ view_deserialisations: ingestedRuleReads(at(point, "ticks")).deserialisations }),
  "page-frame": (point) => {
    const { pageObjects, completeObjects, unitWords } = pageFrameObjects(at(point, "entities"));
    return { largest_view_objects: pageObjects, unit_record_bytes: unitWords * 4, complete_projection_objects: completeObjects };
  },
  "walk-in-frame": async (point) => ({ largest_frame_presenter_calls: (await walkInFrames(at(point, "frames"))).largestFrameCalls }),
  "entry-prebuild": async (point) => {
    const { staticParts, staticPieces, prepares, warmSteps, frameStaticBuilds } = await prebuildThenEnter(at(point, "entries"));
    return { frame_static_builds: frameStaticBuilds, static_parts: staticParts, static_pieces: staticPieces, prepares, warm_steps: warmSteps };
  },
  "paced-program-links": (point) => {
    const { callsDuringPrepare, largestFrameIssued, framesOverBudget, pacedFrames, completeBeforeLink } = pacedProgramLinks(at(point, "programs"));
    return {
      prepare_compiles_and_links: callsDuringPrepare, largest_frame_programs: largestFrameIssued,
      frames_over_budget: framesOverBudget, paced_frames: pacedFrames, complete_before_link: completeBeforeLink,
      early_use_programs: earlyUseIssues(at(point, "programs")),
    };
  },
  "hud-texts": (point) =>({ largest_projection_text_reads: hudTextReadsPerProjection(at(point, "frames")) }),
  "panel-views": (point) => ({ largest_projection_panel_reads: panelViewReadsPerProjection(at(point, "frames")) }),
  "gpu-world-frame": (point) => {
    const { previewUpdates, largestFrameModuleCalls, largestProjectionEncodes, largestFrameUnitDraws, largestFrameOwnBodyScalars } = gpuWorldFrames(at(point, "frames"));
    return { unchanged_preview_updates: previewUpdates, largest_frame_module_calls: largestFrameModuleCalls, largest_projection_encodes: largestProjectionEncodes, largest_frame_unit_draws: largestFrameUnitDraws, largest_frame_own_body_scalars: largestFrameOwnBodyScalars };
  },
  "scenery-decode": (point) => {
    const { decodedObjects, objectsPerTerrainSample, terrainSampleCopies, exportReads } = sceneryDecodeWork(at(point, "terrain_samples"));
    return { decoded_objects: decodedObjects, objects_per_terrain_sample: objectsPerTerrainSample, terrain_sample_copies: terrainSampleCopies, export_reads: exportReads };
  },
};

const out = process.argv[2];
if (!out) { throw new Error("usage: bun scripts/work-evidence.ts <out.json>"); }
const contract = JSON.parse(readFileSync(join(import.meta.dir, "..", "..", ".performance", "contract.json"), "utf8")) as {
  operations: { id: string; scalePoints: Point[] }[];
};
const operations = [];
for (const [id, measure] of Object.entries(MEASUREMENTS)) {
  const declared = contract.operations.find((operation) => operation.id === id);
  if (!declared) { throw new Error(`.performance/contract.json no longer declares ${id}`); }
  const samples = [];
  for (const point of declared.scalePoints) { samples.push({ dimensions: point, metrics: await measure(point) }); }
  operations.push({ id, samples });
}
writeFileSync(out, `${JSON.stringify({ operations })}\n`);
