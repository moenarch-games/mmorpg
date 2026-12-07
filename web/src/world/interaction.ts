import type { InteractPress, InteractPrompt } from "../generated/mmorpg-wasm/mmorpg_wasm.js";
import type { QuestSheet, ProjectionView } from "../replication";
import { wasm } from "../wasm";

export type { InteractPress, InteractPrompt };

/**
 * What a press of Interact does now for the viewer of `snapshot` with the active quests of `sheet` (#1252): the shared
 * client model's one ladder, which the native client reads too; the zone checks every intent again.
 */
export function interactPress(snapshot: ProjectionView, sheet: QuestSheet | null): InteractPress {
  return wasm.interactPress(snapshot, sheet);
}

/** What Interact would do with free hands (#1252), for a button that names it; never `sheathe-first`. */
export function nextInteraction(snapshot: ProjectionView, sheet: QuestSheet | null): InteractPress {
  return wasm.nextInteraction(snapshot, sheet);
}

/**
 * The Interact prompt (#1649) for the viewer of `snapshot` with the active quests of `sheet`: the shared client
 * model's line ("E — Talk to Hilda") with the given key labels and the cue words of the one object it names; `null`
 * with nothing to interact with. The same resolved action a press sends; a hint only.
 */
export function interactPrompt(snapshot: ProjectionView, sheet: QuestSheet | null, interactKey: string | undefined, sheatheKey: string | undefined): InteractPrompt | null {
  return wasm.interactPrompt(snapshot, sheet, interactKey, sheatheKey);
}
