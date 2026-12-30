/**
 * Battle Royale protocol 3, schema 2, ruleset 3 (battle-royale #33; protocol 3, battle-royale #54,
 * widens build item ids to u32 like the zone's). The arena's content
 * revision is the shared fortress's (#552), read from `ArenaPresentation.contentRevision()`, or its
 * hit-rewind variant's (`hitRewindContentRevision()`, #680) in a match the host runs with rewind.
 * The host sends zone sheets until a character command acknowledges them, as a zone host does
 * (#544), so projections decode through the session's `ProjectionDecoder`.
 */
import type { WorldCommand } from "../../command-wire";
import type { ProjectionDecoder, ProjectionView } from "../../replication";
import { classChoiceCodes, type JoinCharacter } from "../world-source";

export const ARENA_PROTOCOL = 3;
export const ARENA_ZONE_ID = 100;
const PHASES = ["waiting", "drop", "combat", "finished"] as const;
const CAUSES = [null, "storm", "session-expired", "combat"] as const;
export type MatchPhase = (typeof PHASES)[number];
export type MatchPlayer = {
  id: number;
  alive: boolean;
  eliminationTick: bigint | null;
  cause: (typeof CAUSES)[number];
};
export type MatchProjection = {
  matchId: bigint;
  tick: bigint;
  phase: MatchPhase;
  phaseStartedTick: bigint;
  combatStartedTick: bigint | null;
  lobbyReadyTick: bigint | null;
  storm: { x: number; z: number; radius: number; active: boolean };
  winner: number | null;
  acknowledgedSequence: number;
  players: readonly MatchPlayer[];
  zone: ProjectionView;
};
/** Main hand, off hand, head, chest, legs, feet. IDs are validated by the host catalog. */
export type ArenaEquipment = readonly [number | null, number | null, number | null, number | null, number | null, number | null];

class Reader {
  readonly #bytes: Uint8Array;
  readonly #view: DataView;
  #offset = 0;
  constructor(bytes: Uint8Array) {
    this.#bytes = bytes;
    this.#view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  }
  #take(size: number): number {
    if (this.#offset + size > this.#bytes.byteLength) {
      throw new Error("Truncated Battle Royale projection.");
    }
    const offset = this.#offset;
    this.#offset += size;
    return offset;
  }
  u8(): number { return this.#view.getUint8(this.#take(1)); }
  u16(): number { return this.#view.getUint16(this.#take(2), true); }
  u32(): number { return this.#view.getUint32(this.#take(4), true); }
  i32(): number { return this.#view.getInt32(this.#take(4), true); }
  u64(): bigint { return this.#view.getBigUint64(this.#take(8), true); }
  bool(): boolean {
    const value = this.u8();
    if (value > 1) { throw new Error("Invalid Battle Royale boolean."); }
    return value === 1;
  }
  optionalTick(): bigint | null { return this.bool() ? this.u64() : null; }
  optionalPlayer(): number | null { return this.bool() ? this.u32() : null; }
  bytes(size: number): Uint8Array {
    const offset = this.#take(size);
    return this.#bytes.subarray(offset, offset + size);
  }
  finish(): void {
    if (this.#offset !== this.#bytes.byteLength) { throw new Error("Trailing Battle Royale projection bytes."); }
  }
}

/**
 * `contentRevisions` are the fortress contents the client can run, one of which the host must
 * run (a match may rewind hits, #680); `sheets` is the session's decoder, holding the sheets the
 * host sent earlier.
 */
export function decodeMatchProjection(bytes: Uint8Array, contentRevisions: readonly bigint[], sheets: ProjectionDecoder): MatchProjection {
  const reader = new Reader(bytes);
  if (new TextDecoder().decode(reader.bytes(4)) !== "BRPL" || reader.u16() !== ARENA_PROTOCOL || reader.u16() !== 2 || reader.u64() !== 3n) {
    throw new Error("Unsupported Battle Royale projection version.");
  }
  const matchId = reader.u64();
  const tick = reader.u64();
  const phase = PHASES[reader.u8()];
  if (phase === undefined) { throw new Error("Unknown Battle Royale phase."); }
  const phaseStartedTick = reader.u64();
  const combatStartedTick = reader.optionalTick();
  const lobbyReadyTick = reader.optionalTick();
  const storm = { x: reader.i32(), z: reader.i32(), radius: reader.i32(), active: reader.bool() };
  const winner = reader.optionalPlayer();
  const acknowledgedSequence = reader.u32();
  const count = reader.u16();
  if (count > 100 || phaseStartedTick > tick || storm.radius < 0) { throw new Error("Invalid Battle Royale match state."); }
  const players: MatchPlayer[] = [];
  for (let index = 0; index < count; index += 1) {
    const id = reader.u32();
    const alive = reader.bool();
    const eliminationTick = reader.optionalTick();
    const cause = CAUSES[reader.u8()];
    if (cause === undefined || alive !== (eliminationTick === null) || (cause === null) !== alive ||
      (eliminationTick !== null && eliminationTick > tick) || (index > 0 && id <= players[index - 1]!.id)) {
      throw new Error("Invalid Battle Royale roster.");
    }
    players.push({ id, alive, eliminationTick, cause });
  }
  const zoneBytes = reader.u32();
  if (zoneBytes > 1024 * 1024) { throw new Error("Battle Royale zone projection is too large."); }
  const zone = sheets.decode(reader.bytes(zoneBytes));
  reader.finish();
  const viewer = players.find((player) => player.id === zone.viewerId);
  if (zone.zoneId !== ARENA_ZONE_ID || !contentRevisions.includes(zone.contentRevision) || !viewer ||
    viewer.alive === zone.viewer.dead || zone.tick > tick || (phase !== "finished" && zone.tick !== tick)) {
    throw new Error("Battle Royale roster, content or clock disagrees with its character projection.");
  }
  return { matchId, tick, phase, phaseStartedTick, combatStartedTick, lobbyReadyTick, storm, winner,
    acknowledgedSequence, players, zone };
}

/** A character command echoing the sheet revisions `sheets` holds, so the host stops resending them. */
export function encodeCharacterCommand(command: Uint8Array, sheets: ProjectionDecoder): Uint8Array {
  const inner = sheets.acknowledge(command);
  const bytes = new Uint8Array(3 + inner.byteLength);
  bytes.set([ARENA_PROTOCOL & 0xff, ARENA_PROTOCOL >> 8, 3]);
  bytes.set(inner, 3);
  return bytes;
}

export function encodeBuild(character: JoinCharacter, equipment: ArenaEquipment): Uint8Array {
  const { classId, sex } = classChoiceCodes(character);
  const bytes = new Uint8Array(5 + equipment.length * 4);
  bytes.set([ARENA_PROTOCOL & 0xff, ARENA_PROTOCOL >> 8, 2, classId, sex]);
  const view = new DataView(bytes.buffer);
  equipment.forEach((id, slot) => {
    if (id !== null && (!Number.isInteger(id) || id < 1 || id > 0xffff_ffff)) {
      throw new Error("Equipment IDs must be catalog item IDs.");
    }
    view.setUint32(5 + slot * 4, id ?? 0, true);
  });
  return bytes;
}

/**
 * What the match host takes in `phase`; anything else it refuses.
 * The mode refuses progression, gear changes and revival throughout an admitted life.
 */
export function canSendCharacterCommand(command: WorldCommand, phase: MatchPhase): boolean {
  if (phase === "finished") { return false; }
  switch (command.kind) {
    case "move":
    case "jump":
    case "roll":
    case "select-target":
    case "set-weapon-drawn":
    case "chat":
    case "emote":
      return true;
    case "swing":
    case "use-ability":
    // A release only ends a hold (#414), and a hold starts in combat.
    case "release-ability":
    case "directed-strike":
    case "guard":
    case "cancel-cast":
      return phase === "combat";
    // The arena has no water to rise in, fights by the earlier rules and takes no minion orders.
    case "rise":
    case "fight":
    case "command-minions":
    case "customize-appearance":
    case "training":
    case "loot":
    case "release-spirit":
    // Reset Character (#1525) is a Greyhaven recovery; a match has its own way back.
    case "reset-character":
    case "move-item":
    case "choose-class":
    case "equip-item":
    case "unequip-item":
    case "buy-item":
    case "sell-item":
    case "accept-quest":
    case "complete-quest":
    case "abandon-quest":
    case "use-door":
    case "sit":
    case "use-waystone":
    case "repair":
    case "raid-aid":
    case "raid-prepare":
    case "gather":
    case "inspect":
    case "quest-action":
    case "decide":
    case "operate":
    case "lift":
    case "set-down":
    case "skin":
    case "roll-depths-drop":
    case "claim-depths-drop":
      return false;
  }
}
