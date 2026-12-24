import type { FightSkeleton, FoeSkeleton, HitboxView } from "../generated/mmorpg-wasm/mmorpg_wasm.js";
import type { WorldCommand } from "../command-wire";
import type { PartyRequestInput } from "../generated/mmorpg-wasm/mmorpg_wasm.js";
import type { ProjectionView, UnitRecords } from "../replication";
import type { ContentCatalog } from "./catalog";
import type { SceneryProvider } from "./scenery";
import type { FightHost, SandboxHost } from "./sandbox";
import type { PredictionHandle } from "./own-body-prediction";
import type { SandboxPlayback } from "./sandbox-playback";

/**
 * Whether a joined source's projections are live, it is restoring a lost
 * connection to its zone host while the last known scene stays visible, or it
 * is following its character to another zone's host (#145).
 */
export type LinkState = "connected" | "reconnecting" | "travelling";

/**
 * Which units a frame draws (#1058). Usually the shared snapshot interpolation in the unit
 * presenter, which keeps the pushed projections and draws units 2 ticks behind the newest:
 * `elapsedTicks` is how far past the newest projection the frame is (time since it arrived, or the
 * local clock's fraction of a tick; `Infinity` shows the newest exactly), and `ownBody` the viewer's
 * predicted body over it, `[x, y, z, facing, vx, vy, vz, airborne]` (#1527), while the source predicts it. A scrubbed
 * recording shows exactly its `units` instead.
 */
export type ShownUnits =
  | { kind: "interpolated"; elapsedTicks: number; ownBody: Float64Array | null }
  | { kind: "exact"; units: UnitRecords };

/** The interpolated frame `elapsedTicks` past the newest projection, without prediction. */
export function interpolated(elapsedTicks: number, ownBody: Float64Array | null = null): ShownUnits {
  return { kind: "interpolated", elapsedTicks, ownBody };
}

/** The class and sex a new player chooses on entry; the zone takes the choice once. */
/**
 * The character to enter as. `id` names the durable character; a local zone
 * leases and resumes it. Online clients resolve a persistent alias for the
 * roster slot and claim the host's durable record when character storage is enabled.
 * `physique` holds the fixed-point sliders a never-stored local character is
 * created with (#634); a stored one keeps its own.
 */
export type JoinCharacter = {
  /** On an account world, null creates and a server-issued ID selects an existing character. */
  accountCharacter?: string | null;
  name?: string; id: string; classId: "warden" | "ranger" | "arcanist" | "necromancer" | "rogue" | "cleric" | "druid"; sex: "female" | "male"; physique?: readonly number[];
  /**
   * The page's saved look as appearance bytes (`appearanceFromSave`, #1371): a never-stored local character is created
   * with it and a stored one saved before the durable look migrates it once; online it goes out as the session's edit
   * when it changed since it last reached a host. Absent: the record's own look stands.
   */
  look?: Uint8Array | null;
};

/** The default entry character: a male Warden, like the native client. */
export const DEFAULT_JOIN_CHARACTER: JoinCharacter = { id: "default-warden", classId: "warden", sex: "male" };

/** Wire values of a class choice (0 Warden, 1 Ranger, 2 Arcanist, 3 Necromancer, 4 Rogue, 5 Cleric, 6 Druid; 0 female, 1 male). */
export function classChoiceCodes(character: JoinCharacter): { classId: number; sex: number } {
  return {
    classId: ["warden", "ranger", "arcanist", "necromancer", "rogue", "cleric", "druid"].indexOf(character.classId),
    sex: character.sex === "female" ? 0 : 1,
  };
}

/**
 * Where the presentation layer gets its world. A source admits one local
 * player, carries that player's intent to an authoritative zone, and hands
 * back only decoded player-scoped projections. `LocalZoneSource` runs the
 * shared zone simulation in WASM; `OnlineZoneSource` talks to a zone host
 * over WebTransport. Both implement this contract, so presentation cannot
 * tell them apart.
 */
export type WorldSource = {
  /** The zone's own hit geometry for the hitbox debug overlay (#1311), where this page hosts the zone; else absent. */
  hitboxDebug?(): HitboxView | null;
  /**
   * The zone's fresh fighters at the tick the view shows (#1904), where this page hosts the zone: all the page draws of
   * a fighter under the fresh fighting rules. Null outside a fight that plays by them; absent on other sources, whose
   * fighters the unit presenter rebuilds from the projections (`UnitPresenter.fightSkeletons`, #1945).
   */
  fightSkeletons?(): readonly FightSkeleton[] | null;
  /** The creatures that fight on a skeleton this tick (#1916), drawn by the same drawer; null outside the fresh rules. */
  foeSkeletons?(): readonly FoeSkeleton[] | null;
  /**
   * Answers the viewer's own fresh fight (#1945) where another host runs the zone: the prediction the projections keep
   * true. Null without one, as while dead; absent where this page hosts the zone, whose {@link sandbox} answers.
   */
  fight?(): FightHost | null;
  /** The prediction {@link fight} answers from: the frame draws the viewer's own fighter from it. */
  prediction?(): PredictionHandle | null;
  /** The combat sandbox's fight (#1783), where this page hosts the zone; else absent. */
  sandbox?(): SandboxHost | null;
  /**
   * A recorded sandbox fight played back instead of the live world (#1784), where this page hosts the zone: while one
   * is set the live world holds still, commands are dropped, and projections, units and hit geometry are the replay's.
   * Setting another (or null) disposes of the last.
   */
  setPlayback?(playback: SandboxPlayback | null): void;
  playback?(): SandboxPlayback | null;
  /**
  /**
   * Enters the world as a new player and resolves to its ID once the first
   * projection addressed to it arrived. Rejects while joined. A join that
   * rejects leaves the source unjoined, so entry can be retried. The new player
   * chooses `character`'s class and sex before gameplay; a returning durable
   * character uses its leased server record.
   */
  join(character?: JoinCharacter): Promise<number>;
  /**
   * Leaves the world or cancels a pending join; the zone removes the unit (a
   * network host after its reconnect grace). Does nothing when not joined.
   */
  leave(): void;
  /**
   * Sends intent under the next strictly increasing sequence and returns that sequence, or `null`
   * when the source dropped the intent (a network source during an interruption or with a full
   * queue). A projection whose acknowledged sequence reaches it has resolved the intent. Throws when
   * not joined.
   */
  sendCommand(command: WorldCommand): number | null;
  /**
   * Progresses by elapsed wall-clock seconds and returns the projections received since the last
   * call in tick order; intermediate sheets/events are retained. Local catch-up is bounded to four
   * ticks. Throws, leaving the source unjoined, when the session failed closed since the last call.
   */
  advance(deltaSeconds: number): readonly ProjectionView[];
  /** The newest decoded projection addressed to the joined player, if any. */
  latestProjection(): ProjectionView | null;
  /** Provisional display values for the hosted viewer's current solo strike. */
  combatOverlay?(): Float64Array | undefined;
  /** Which units the frame draws now (#1058). */
  shown(): ShownUnits;
  /** `reconnecting` while the source restores its connection; always `connected` for a local zone. */
  linkState(): LinkState;
  /**
   * Asks the party service (#404) and resolves to why it refused, or `null` when accepted. Absent
   * on a local zone, which has no one to party with.
   */
  sendParty?(request: PartyRequestInput): Promise<string | null>;
};

/** A world the page can enter: a source and the scenery and catalog of the content revision it serves. */
export type ZoneWorld = {
  source: WorldSource;
  scenery: SceneryProvider;
  catalog: ContentCatalog;
  name?: string;
  /** A Battle Royale arena, hosted or practice (#551): the touch combat buttons always show. */
  arena?: boolean;
};
