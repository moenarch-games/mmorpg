import type { WorldCommand } from "../../command-wire";
import type { ProjectionView } from "../../replication";
import { wasm } from "../../wasm";
import type { AbilityRecord, ContentCatalog } from "../catalog";

/**
 * Ability input: slots 1–10 hold the viewer's class kit, the shared client model's
 * (`mmorpg-client-model`, #543). The zone validates class, level, cooldowns, resource, target and
 * range; this module only names the ability.
 */
export function abilitySlots(snapshot: ProjectionView, catalog: ContentCatalog): readonly AbilityRecord[] {
  const classId = snapshot.viewer.classChoice?.classId;
  if (classId === undefined) {
    return [];
  }
  return [...wasm.classKit(classId)].flatMap((id) => catalog.abilities.get(id) ?? []);
}

/**
 * The command for ability slot `slot` (1–20), or null without one. It carries the yaw the player
 * aimed along (#884), so the zone turns the character before the ability fires; `null` keeps the
 * zone's facing. The zone picks the unit: the selection when it lies in the ability's aim cone,
 * otherwise the nearest unit in front.
 */
export function useAbilitySlot(slot: number, snapshot: ProjectionView, catalog: ContentCatalog, facing: number | null = null): WorldCommand | null {
  const ability = abilitySlots(snapshot, catalog)[slot - 1];
  return ability ? { kind: "use-ability", ability: ability.id, target: null, facing } : null;
}

/** Cancels the viewer's own cast or channel; nothing to send without one. */
export function cancelCast(snapshot: ProjectionView): WorldCommand | null {
  return snapshot.viewer.cast ? { kind: "cancel-cast" } : null;
}
