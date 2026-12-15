import type { FightSkeleton, FightSkeletons, FoeSkeleton, HitboxView } from "../generated/mmorpg-wasm/mmorpg_wasm.js";
import { encodeCommand, type WorldCommand } from "../command-wire";
import { FixedTickClock } from "../demo-clock";
import { ProjectionDecoder, ticksFromMs, type ProjectionView } from "../replication";
import type { CharacterEntries, LocalCharacters } from "./local-characters";
import { botOverrides, sandboxBotCommands, sandboxHost, type SandboxHost } from "./sandbox";
import type { SandboxPlayback } from "./sandbox-playback";
import { classChoiceCodes, DEFAULT_JOIN_CHARACTER, interpolated, type JoinCharacter, type LinkState, type ShownUnits, type WorldSource } from "./world-source";

/** The subset of the wasm-bindgen `LocalZone` this source drives. */
export type LocalZoneHandle = {
  /** Leases and spawns a stored character, creating it with the class choice if it was never stored. */
  enter(entries: CharacterEntries, characterId: string, classId: number, sex: number, zoneEpoch: bigint, physique?: Uint16Array, look?: Uint8Array): number;
  /** The one-time migration of the page's old look save into a stored character (#1371); whether it changed. */
  migrateSavedLook?(entries: CharacterEntries, characterId: string, look: Uint8Array, zoneEpoch: bigint): boolean;
  /** Commits the player's character. */
  save(entries: CharacterEntries, player: number): bigint;
  /** Commits and releases the player's character and removes its unit. */
  exit(entries: CharacterEntries, player: number): bigint;
  submit(player: number, sequence: number, command: Uint8Array): boolean;
  tick(): bigint;
  projection(player: number): Uint8Array;
  /** The world without its players, to save. */
  checkpoint(): Uint8Array;
  /** The zone's hit geometry for the hitbox debug overlay (#1311). */
  hitboxDebug?(): HitboxView;
  /** The zone's fresh fighters this tick (#1904); undefined outside a fight that plays by the fresh rules. */
  fightSkeletons?(): FightSkeletons | undefined;
  /** The combat sandbox's fight as JSON (#1783). */
  sandboxFight?(): string;
  setSandboxFight?(fight: string): void;
  resetSandbox?(): void;
  /** The sandbox fight's recording and the one before it (#1784), as JSON. */
  sandboxRecording?(): string | undefined;
  previousSandboxRecording?(): string | undefined;
  /** Whether a bot plays the trainee in the sandbox's fight, and its commands before the coming tick (#1906). */
  sandboxBotPlays?(): boolean;
  sandboxBotCommands?(): Uint8Array;
};

/**
 * A local zone resumed from a saved world checkpoint, or a fresh one without it; throws (or rejects) for an unusable
 * checkpoint. The page builds it in steps, each in a task of its own (#1919).
 */
export type LocalZoneFactory = (checkpoint: Uint8Array | undefined) => LocalZoneHandle | Promise<LocalZoneHandle>;

const MAX_SEQUENCE = 0xffff_ffff;
/** Ticks between commits of the played character (5 s). */
export const SAVE_INTERVAL_TICKS = ticksFromMs(5_000);

/**
 * A single-player world hosted in this page: the shared Rust zone simulation
 * compiled to WASM, advanced in fixed `TICK_HZ` ticks from a bounded accumulator.
 * Every tick's encoded player-scoped projection goes through the same decoder
 * a network source uses, and the unit presenter interpolates it like theirs;
 * canonical state never reaches here.
 *
 * The played character is durable: entry holds it for this tab and leases it
 * from the page's character storage, progress is committed every few seconds
 * and on `persist()`, and leaving commits and releases it. So is the world
 * (#40): entry holds the browser's one local world for this tab and resumes
 * it from its saved checkpoint, which is saved with every commit. A saved
 * world this build cannot resume (another version or content) is replaced by
 * a fresh one, and `worldNotice` says so.
 */
export class LocalZoneSource implements WorldSource {
  readonly #createZone: LocalZoneFactory;
  #zone: LocalZoneHandle | null = null;
  /** A recorded sandbox fight played back instead of the live world (#1784). */
  #playback: SandboxPlayback | null = null;
  readonly #characters: LocalCharacters;
  /** Why the saved world was replaced at the last entry, if it was. */
  worldNotice: string | null = null;
  readonly #clock = new FixedTickClock();
  #player: number | null = null;
  #release: (() => void) | null = null;
  #releaseWorld: (() => void) | null = null;
  /** The zone this page left and the checkpoint it saved then. */
  #idle: { zone: LocalZoneHandle; saved: Uint8Array } | null = null;
  #joining = false;
  #cancelled = false;
  #sequence = 0;
  #ticksSinceSave = 0;
  #latest: ProjectionView | null = null;
  /** The joined session's projections, decoded once in WASM (#1009). */
  #projections: ProjectionDecoder | null = null;

  constructor(createZone: LocalZoneFactory, characters: LocalCharacters) {
    this.#createZone = createZone;
    this.#characters = characters;
  }

  /**
   * The saved world, or a fresh one when it cannot be resumed. The zone this
   * page left is reused while the saved world is still the one it saved, so its
   * session player IDs keep increasing.
   */
  async #openWorld(): Promise<LocalZoneHandle> {
    const saved = this.#characters.loadWorld();
    const idle = this.#idle;
    this.#idle = null;
    if (idle && saved && sameBytes(saved, idle.saved)) {
      return idle.zone;
    }
    if (saved) {
      try {
        return await this.#createZone(saved);
      } catch (error) {
        console.warn("The saved local world cannot be resumed; starting a fresh one.", error);
        this.worldNotice = "The saved world is from another version and was reset.";
      }
    }
    return await this.#createZone(undefined);
  }

  async join(character: JoinCharacter = DEFAULT_JOIN_CHARACTER): Promise<number> {
    if (this.#player !== null || this.#joining) {
      throw new Error("Already in the world; leave before joining again.");
    }
    this.#joining = true;
    this.#cancelled = false;
    this.worldNotice = null;
    try {
      const releaseWorld = await this.#characters.holdWorld();
      let release: () => void;
      try {
        release = await this.#characters.hold(character.id);
      } catch (error) {
        releaseWorld();
        throw error;
      }
      const releaseBoth = () => {
        release();
        releaseWorld();
      };
      let zone: LocalZoneHandle;
      let player: number;
      try {
        if (this.#cancelled) {
          throw new Error("Entry was cancelled.");
        }
        zone = await this.#openWorld();
        if (this.#cancelled) {
          (zone as { free?(): void }).free?.();
          throw new Error("Entry was cancelled.");
        }
        const choice = classChoiceCodes(character);
        const physique = character.physique ? Uint16Array.from(character.physique) : undefined;
        const look = character.look ?? undefined;
        // A character stored before the durable look (#1371) takes the page's old save's hair and face once.
        if (look) { zone.migrateSavedLook?.(this.#characters.entries, character.id, look, this.#characters.nextZoneEpoch()); }
        player = zone.enter(this.#characters.entries, character.id, choice.classId, choice.sex, this.#characters.nextZoneEpoch(), physique, look);
      } catch (error) {
        releaseBoth();
        throw error;
      }
      this.#zone = zone;
      this.#clock.reset();
      this.#latest = null;
      this.#projections = new ProjectionDecoder();
      try {
        this.#publish(player);
      } catch (error) {
        // Entry is all or nothing: a rejected first projection hands the character back.
        try {
          zone.exit(this.#characters.entries, player);
        } finally {
          this.#zone = null;
          releaseBoth();
        }
        throw error;
      }
      this.#player = player;
      this.#release = release;
      this.#releaseWorld = releaseWorld;
      this.#sequence = 0;
      this.#ticksSinceSave = 0;
      return player;
    } finally {
      this.#joining = false;
    }
  }

  /** Commits the played character and saves the world now, e.g. before the page goes away. */
  persist(): void {
    const zone = this.#zone;
    if (this.#player !== null && zone) {
      zone.save(this.#characters.entries, this.#player);
      this.#characters.saveWorld(zone.checkpoint());
      this.#ticksSinceSave = 0;
    }
  }

  leave(): void {
    const player = this.#player;
    if (player === null) {
      this.#cancelled = this.#joining;
      return;
    }
    const release = this.#release;
    const releaseWorld = this.#releaseWorld;
    const zone = this.#zone;
    this.#player = null;
    this.#release = null;
    this.#releaseWorld = null;
    this.setPlayback(null);
    this.#zone = null;
    this.#latest = null;
    this.#projections = null;
    this.#clock.reset();
    try {
      if (zone) {
        zone.exit(this.#characters.entries, player);
        const saved = zone.checkpoint();
        this.#characters.saveWorld(saved);
        this.#idle = { zone, saved };
      }
    } finally {
      release?.();
      releaseWorld?.();
    }
  }

  sendCommand(command: WorldCommand): number | null {
    const player = this.#requirePlayer();
    if (this.#playback) return null;
    // A bot plays the trainee (#1906): its commands steer the body, the player's own do not.
    if (botOverrides(this.#zone, command)) return null;
    const payload = encodeCommand(command);
    if (command.kind !== "move" && this.#projections?.practiceCommand(payload)) return null;
    return this.#submit(player, payload);
  }

  /** Submits an encoded command under the player's next sequence number. */
  #submit(player: number, payload: Uint8Array): number {
    if (this.#sequence >= MAX_SEQUENCE) {
      throw new Error("Command sequences are exhausted for this player.");
    }
    this.#sequence += 1;
    if (!this.#requireZone().submit(player, this.#sequence, payload)) {
      throw new Error(`The local zone ignored fresh sequence ${this.#sequence}.`);
    }
    return this.#sequence;
  }

  advance(deltaSeconds: number): readonly ProjectionView[] {
    if (this.#playback) {
      // The live world holds still while a recorded fight plays back; its projections are the latest ones.
      this.#playback.advance(deltaSeconds);
      return [];
    }
    const player = this.#player;
    const due = this.#clock.advance(deltaSeconds);
    if (player === null) {
      return [];
    }
    const received: ProjectionView[] = [];
    for (let tick = 0; tick < due; tick += 1) {
      // A bot that plays the sandbox's trainee (#1906) sends its commands as the player's.
      for (const bytes of sandboxBotCommands(this.#requireZone())) {
        this.#submit(player, bytes);
      }
      this.#requireZone().tick();
      received.push(this.#publish(player));
      this.#ticksSinceSave += 1;
      if (this.#ticksSinceSave >= SAVE_INTERVAL_TICKS) {
        this.persist();
      }
    }
    return received;
  }

  /** The zone's own hit geometry for the hitbox debug overlay (#1311). */
  hitboxDebug(): HitboxView | null {
    if (this.#playback) return this.#playback.hitboxDebug();
    return this.#zone?.hitboxDebug?.() ?? null;
  }

  /** The zone's fresh fighters at the tick shown (#1904): the live zone's, or a played-back fight's. */
  fightSkeletons(): readonly FightSkeleton[] | null {
    if (this.#playback) return this.#playback.fightSkeletons();
    return this.#zone?.fightSkeletons?.()?.fighters ?? null;
  }

  /** The creatures that fight on a skeleton at the tick shown (#1916): the live zone's, or a played-back fight's. */
  foeSkeletons(): readonly FoeSkeleton[] | null {
    if (this.#playback) return this.#playback.foeSkeletons();
    return this.#zone?.fightSkeletons?.()?.foes ?? null;
  }

  /** The combat sandbox's fight in this page's zone host (#1783). */
  sandbox(): SandboxHost | null {
    return sandboxHost(this.#zone);
  }

  /** Plays a recorded sandbox fight back instead of the live world (#1784), or returns to it for null. */
  setPlayback(playback: SandboxPlayback | null): void {
    if (playback === this.#playback) return;
    this.#playback?.dispose();
    this.#playback = playback;
    this.#clock.reset();
  }

  playback(): SandboxPlayback | null {
    return this.#playback;
  }

  latestProjection(): ProjectionView | null {
    return this.#playback?.latestProjection() ?? this.#latest;
  }

  linkState(): LinkState {
    return "connected";
  }

  shown(): ShownUnits {
    if (this.#playback) return this.#playback.shown();
    // The fraction of a tick the clock accumulated since the latest local tick.
    return interpolated(this.#clock.fraction);
  }

  #requireZone(): LocalZoneHandle {
    if (!this.#zone) {
      throw new Error("Join the world before using the local zone.");
    }
    return this.#zone;
  }

  #requirePlayer(): number {
    if (this.#player === null) {
      throw new Error("Join the world before sending commands.");
    }
    return this.#player;
  }

  #publish(player: number): ProjectionView {
    this.#projections ??= new ProjectionDecoder();
    const snapshot = this.#projections.local(this.#requireZone(), player);
    if (snapshot.viewerId !== player) {
      throw new Error("The local zone addressed a projection to another player.");
    }
    this.#latest = snapshot;
    return snapshot;
  }
}

function sameBytes(left: Uint8Array, right: Uint8Array): boolean {
  return left.length === right.length && left.every((byte, index) => byte === right[index]);
}
