/**
 * A projection's units as the page reads them (#1084): one `Int32Array` of fixed-stride records that
 * `mmorpg-wasm` packs once per ingested projection (`crates/mmorpg-wasm/src/page_frame.rs`, whose word
 * offsets and flag bits this mirrors). Readers index the records instead of walking unit objects, so a tick
 * materialises no JS object per projected unit; `record` builds one whole unit for the rare read that needs it.
 */
import type { EntityKind, EntityRef, EntityState, Vector3 } from "./generated/mmorpg-wasm/mmorpg_wasm.js";
import { wasm } from "./wasm";

/** Words in one unit record (`page_frame::UNIT_WORDS`). */
export const UNIT_WORDS = 15;

/** Word offsets within one record (`page_frame::word`). */
const WORD = {
  kind: 0, id: 1, appearance: 2, x: 3, y: 4, z: 5, vx: 6, vy: 7, vz: 8, facing: 9, level: 10, healthPercent: 11, flags: 12,
} as const;

/** The flag bits of a record (`page_frame::flag`). */
const FLAG = {
  dead: 1, inCombat: 1 << 1, weaponDrawn: 1 << 2, shapeshifted: 1 << 3, hostile: 1 << 4, attackable: 1 << 5,
  tappedByOther: 1 << 6, evading: 1 << 7, targetsViewer: 1 << 8, lootable: 1 << 9, airborne: 1 << 10, offHand: 1 << 11,
} as const;

/** A boolean flag of a projected unit. */
export type UnitFlag = keyof typeof FLAG;

/** Kind codes, the index in `EntityKind::ALL` (and the unit layout's `kind_code`). */
export const KIND_CODE: Readonly<Record<EntityKind, number>> = { player: 0, creature: 1, npc: 2, minion: 3 };
export const KINDS: readonly EntityKind[] = ["player", "creature", "npc", "minion"];

/** A projection's units in priority order: the viewer, its target, then nearest first. */
export class UnitRecords {
  readonly #words: Int32Array;
  /** How many units the projection carries. */
  readonly count: number;

  constructor(words: Int32Array) {
    if (words.length % UNIT_WORDS !== 0) { throw new Error(`unit records: ${words.length} words is not whole records`); }
    this.#words = words;
    this.count = words.length / UNIT_WORDS;
  }

  /** `records` packed as an ingest packs them: units no session ingested, such as a test's or a recording's. */
  static of(records: readonly EntityState[]): UnitRecords {
    return new UnitRecords(wasm.packUnits(records));
  }

  kindCode(index: number): number { return this.#words[index * UNIT_WORDS + WORD.kind]!; }
  kind(index: number): EntityKind { return KINDS[this.kindCode(index)]!; }
  id(index: number): number { return this.#words[index * UNIT_WORDS + WORD.id]! >>> 0; }
  appearance(index: number): number { return this.#words[index * UNIT_WORDS + WORD.appearance]! >>> 0; }
  /** Position in units. */
  x(index: number): number { return this.#words[index * UNIT_WORDS + WORD.x]!; }
  y(index: number): number { return this.#words[index * UNIT_WORDS + WORD.y]!; }
  z(index: number): number { return this.#words[index * UNIT_WORDS + WORD.z]!; }
  /** Presentation velocity in units per tick. */
  vx(index: number): number { return this.#words[index * UNIT_WORDS + WORD.vx]!; }
  vy(index: number): number { return this.#words[index * UNIT_WORDS + WORD.vy]!; }
  vz(index: number): number { return this.#words[index * UNIT_WORDS + WORD.vz]!; }
  /** u16 yaw: 65 536 steps per turn, 0 faces +Z. */
  facing(index: number): number { return this.#words[index * UNIT_WORDS + WORD.facing]!; }
  level(index: number): number { return this.#words[index * UNIT_WORDS + WORD.level]!; }
  healthPercent(index: number): number { return this.#words[index * UNIT_WORDS + WORD.healthPercent]!; }
  has(index: number, flag: UnitFlag): boolean { return (this.#words[index * UNIT_WORDS + WORD.flags]! & FLAG[flag]) !== 0; }

  /** Whether record `index` is unit `kind` `id`. */
  is(index: number, kind: EntityKind, id: number): boolean {
    return this.kindCode(index) === KIND_CODE[kind] && this.id(index) === id;
  }

  /** The record of unit `kind` `id`, or -1 when it is not projected. */
  find(kind: EntityKind, id: number): number {
    for (let index = 0; index < this.count; index += 1) {
      if (this.is(index, kind, id)) { return index; }
    }
    return -1;
  }

  /** The record of `entity`, or -1 when it is null or not projected. */
  indexOf(entity: EntityRef | null | undefined): number {
    return entity ? this.find(entity.kind, entity.id) : -1;
  }

  /** Record `index`'s position in units, as a new array. */
  position(index: number): Vector3 {
    return [this.x(index), this.y(index), this.z(index)];
  }

  /** Record `index` as one whole unit object: for a rare read, never a walk over every unit. */
  record(index: number): EntityState {
    if (index < 0 || index >= this.count) { throw new RangeError(`unit record ${index} of ${this.count}`); }
    return wasm.unitRecord(this.#words.subarray(index * UNIT_WORDS, (index + 1) * UNIT_WORDS));
  }
}
