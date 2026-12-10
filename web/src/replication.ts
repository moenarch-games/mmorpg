/**
 * Player-visible projections only. Canonical recovery state never enters rendering.
 *
 * The wire belongs to Rust (#541): `mmorpg-wasm` decodes each projection with
 * `mmorpg_protocol::decode_snapshot` and hands it over in the shape below, whose types it
 * generates. Load the module (`loadWasm`) before decoding.
 */
import type { ItemStack, ProjectionPage, RedirectNotice, WireCatalog, ZoneSnapshot } from "./generated/mmorpg-wasm/mmorpg_wasm.js";
import type { EntityRef } from "./entity-ref";
import { UnitRecords } from "./unit-records";
import { wasm } from "./wasm";

export type {
  AuraKind, AuraState, CastState, ChatLine, ClassChoice, ClassId, ComboPhase, CooldownState, DebrisState, DoorState, EmoteName,
  EntityFlags, EntityKind, EntityRef, EntityState, ErrorCode, GuardState, ItemStack, LootView, MeleeStance, PieceStage, PieceState,
  ProjectileState, ProjectionPage, QuestEntry, QuestMarker, QuestMarkerKind, QuestSheet, RaidNotice, RaidSignal, RedirectNotice, ResourceKind,
  ResourceState, SetDownLoad, StatTotals, StrikeAim, StrikeHeight, StrikeSide, Traversal, Vector3, ViewerState, WireCatalog, ZoneEvent, ZoneSnapshot,
} from "./generated/mmorpg-wasm/mmorpg_wasm.js";
export { UnitRecords, type UnitFlag } from "./unit-records";

/**
 * The page's view of one ingested projection (#1009, #1084): the viewer's own state, its sheets and the events its
 * panels answer, with the units as packed records. Projectiles, debris, chat and the other events stay decoded in
 * the session's WASM store, where the presenters and client rules read them.
 */
export type ProjectionView = ProjectionPage & { readonly units: UnitRecords };

/** A bag slot: a stack, or null when empty. */
export type InventorySlot = ItemStack | null;

/**
 * The authoritative simulation rate (`mmorpg_core::TICK_HZ`): the online handshake refuses another
 * rate and `createLocalWorld` refuses a WASM host at another one.
 */
export const TICK_HZ = 60;
/** Whole ticks in `ms` milliseconds, rounded to the nearest tick like `mmorpg_core::ticks_from_ms`. */
export function ticksFromMs(ms: number): number {
  return Math.floor((ms * TICK_HZ + 500) / 1_000);
}

export const UNITS_PER_METRE = 100;

let catalog: WireCatalog | null = null;

/** The wire facts the HUD presents (breath, cooldown and guard limits, emotes, strike lanes), from the core. */
export function wireCatalog(): WireCatalog {
  catalog ??= wasm.wireCatalog();
  return catalog;
}

/** Whether `quest` is among a sheet's turned-in quest IDs. */
export function questCompleted(completed: readonly number[], quest: number): boolean {
  return completed.includes(quest);
}

/** Whether a session snapshot payload is a redirect notice rather than a player projection. */
export function isRedirectNotice(payload: Uint8Array): boolean {
  return wasm.isRedirectNotice(payload);
}

/**
 * What a departed character's session receives in place of its projection once the source zone
 * retired it (#145); strict like every Rust decoder.
 */
export function decodeRedirectNotice(payload: Uint8Array): RedirectNotice {
  return wasm.decodeRedirectNotice(payload);
}

/**
 * Decodes one player projection with the Rust decoder, without sheets received earlier; throws on
 * any malformed payload. A one-off read: a session's projections go through its
 * `ProjectionDecoder`, which the unit presenter reads from.
 */
export function decodeSnapshot(payload: Uint8Array): ZoneSnapshot {
  return wasm.decodeSnapshot(payload);
}

/** A local zone whose projections a session ingests: the WASM `LocalZone`, or a stand-in that only encodes them. */
export type ProjectingZone = { projection(player: number): Uint8Array };

/** Where a session's projection is kept decoded, for the shared unit presenter (#184, #1009). */
export type IngestedProjection = { readonly store: wasm.ProjectionStore; readonly id: number };

type BagSheet = Pick<ProjectionPage, "inventory" | "equipment" | "stats">;

/**
 * One session's projections (#544, #1009, #1084), decoded once into a WASM `ProjectionStore` that the
 * unit presenter reads by id. A zone host sends the bag, quest, loot and ability sheets only until
 * the client acknowledges them, so the store keeps the newest copy of each and every projection it
 * decodes is complete. The page's view carries the bag and quest sheets only when they changed;
 * this keeps the copy received last and shares it with the following views. Its units arrive as
 * one packed array. Every command the session sends goes through `acknowledge`, which echoes the
 * sheet revisions held.
 */
export class ProjectionDecoder {
  readonly #store = new wasm.ProjectionStore();
  #bag: BagSheet = { inventory: null, equipment: null, stats: null };
  #quests: ProjectionPage["quests"] = null;

  /** Decodes a received projection strictly; a malformed one leaves the held sheets as they were. */
  decode(payload: Uint8Array): ProjectionView {
    return this.#view(this.#store.ingest(payload));
  }

  /** A complete snapshot as a projection: the local host's expected entry the picker warms with (#1812). */
  decodeComplete(payload: Uint8Array): ProjectionView {
    return this.#view(this.#store.ingestComplete(payload));
  }

  /** The local zone's projection for `player`; a WASM zone's bytes never reach the page. */
  local(zone: ProjectingZone, player: number): ProjectionView {
    return this.#view(zone instanceof wasm.LocalZone ? this.#store.ingestLocal(zone, player) : this.#store.ingest(zone.projection(player)));
  }

  practiceCommand(command: Uint8Array): boolean {
    return this.#store.practiceCommand(command);
  }

  resetPractice(): void {
    this.#store.resetPractice();
  }

  /** Encoded command bytes wrapped with the sheet revisions held. */
  acknowledge(command: Uint8Array): Uint8Array {
    return this.#store.acknowledge(command);
  }

  #view({ id, bag, quests, snapshot, units }: wasm.IngestedProjection): ProjectionView {
    if (bag) {
      this.#bag = { inventory: snapshot.inventory, equipment: snapshot.equipment, stats: snapshot.stats };
    } else {
      Object.assign(snapshot, this.#bag);
    }
    if (quests) { this.#quests = snapshot.quests; } else { snapshot.quests = this.#quests; }
    const view = Object.assign(snapshot, { units: new UnitRecords(units) });
    INGESTED.set(view, { store: this.#store, id });
    return view;
  }
}

const INGESTED = new WeakMap<ProjectionView, IngestedProjection>();

/** Where `view` is kept decoded; undefined for a projection no session ingested. */
export function ingestedProjection(view: ProjectionView): IngestedProjection | undefined {
  return INGESTED.get(view);
}

/** The record index of `entity` in the projection, or -1 when it is not visible. */
export function findEntity(view: ProjectionView, entity: EntityRef | null): number {
  return view.units.indexOf(entity);
}

/** The record index of the viewer's own unit, or -1 before the projection carries it. */
export function viewerIndex(view: ProjectionView): number {
  return view.units.find("player", view.viewerId);
}

/**
 * The complete projection a view stands for (#1084): its units' whole records, its chat and every event, which the
 * view leaves in WASM. For tools and acceptance scripts, never a frame's hot path; a view of an ingested projection
 * reads it while its session's store retains it (two seconds of ticks).
 */
export function completeProjection(view: ProjectionView | ZoneSnapshot): ZoneSnapshot {
  return wasm.completeProjection(view);
}

const STAND_INS = new WeakMap<ZoneSnapshot, ProjectionView>();

/**
 * The page's view of a complete projection no session ingested, such as a fixture (#1084): its units packed as an
 * ingest packs them and its events as the panels' `feedback`. It carries no `frame`, so the client rules read the
 * complete projection it still is. The same projection always yields the same view.
 */
export function standInView(snapshot: ZoneSnapshot): ProjectionView {
  let view = STAND_INS.get(snapshot);
  if (!view) {
    view = { ...snapshot, feedback: snapshot.events, units: UnitRecords.of(snapshot.entities) } as unknown as ProjectionView;
    STAND_INS.set(snapshot, view);
  }
  return view;
}
