import type { ContentCatalog, CreatureFamily } from "../catalog";
import type { UnitRecords } from "../../replication";
/** Where a unit stands in metres: its feet, raised by presentation relief. */
export type UnitPlacement = { x: number; feetY: number; z: number; yawRadians: number };

/** One unit of the current projection, as the `?debug` readout lists it. Positions are metres. */
export type ProjectedUnit = {
  readonly kind: string;
  readonly id: number;
  readonly family: CreatureFamily | null;
  readonly x: number;
  readonly z: number;
};

/** Families drawn as low-poly quadrupeds. */
export const ANIMAL_FAMILIES: readonly CreatureFamily[] = ["wolf", "boar", "vermin"];

/** Record `index` of `units` placed at `placement`. */
export function projectedUnit(units: UnitRecords, index: number, placement: Pick<UnitPlacement, "x" | "z">, catalog: ContentCatalog): ProjectedUnit {
  const kind = units.kind(index);
  const family = kind === "creature" ? (catalog.creatureTemplates.get(units.appearance(index))?.family ?? null) : null;
  return { kind, id: units.id(index), family, x: placement.x, z: placement.z };
}

/** The projected animal (wolf, boar or vermin) nearest to a point, or null when none is projected. */
export function nearestAnimal(units: readonly ProjectedUnit[], x: number, z: number): ProjectedUnit | null {
  let best: ProjectedUnit | null = null;
  let bestDistance = Infinity;
  for (const unit of units) {
    if (unit.kind !== "creature" || !unit.family || !ANIMAL_FAMILIES.includes(unit.family)) {
      continue;
    }
    const distance = Math.hypot(unit.x - x, unit.z - z);
    if (distance < bestDistance || (distance === bestDistance && best !== null && unit.id < best.id)) {
      best = unit;
      bestDistance = distance;
    }
  }
  return best;
}
