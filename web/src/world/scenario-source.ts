import type { FightSkeleton, FightSkeletons, FoeSkeleton, HitboxView } from "../generated/mmorpg-wasm/mmorpg_wasm.js";
import { encodeCommand, type WorldCommand } from "../command-wire";
import { FixedTickClock } from "../demo-clock";
import { ProjectionDecoder, ticksFromMs, type ProjectionView } from "../replication";
import { interpolated, type LinkState, type ShownUnits, type WorldSource } from "./world-source";
import { LAB_SCENARIO, labSetupFromQuery, type LabSetup } from "./action-lab";
import { hex, type LabCommand } from "./lab-experiment";
import { botOverrides, sandboxBotCommands, sandboxHost, type SandboxHost } from "./sandbox";
import type { SandboxPlayback } from "./sandbox-playback";

function bytesOf(text: string): Uint8Array {
  return Uint8Array.from(text.match(/../g) ?? [], (pair) => Number.parseInt(pair, 16));
}

/** The subset of a wasm-bindgen `LocalZone` made by `LocalZone.forScenario` that this source drives. */
export type ScenarioZoneHandle = {
  readonly scenarioPlayer: number | undefined;
  submit(player: number, sequence: number, command: Uint8Array): boolean;
  tick(): bigint;
  currentTick(): bigint;
  projection(player: number): Uint8Array;
  /** The Action Lab's read of the action graph after the last tick, as JSON (#381). */
  actionInspection?(player: number): string | undefined;
  /** The canonical-snapshot digest, for checking that a replay reproduces a recording (#382). */
  canonicalDigest?(): string;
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
  free(): void;
};

/** One recorded tick of a scenario: the projection and, in the Action Lab, the graph inspection JSON. */
export type ScenarioFrame = { tick: bigint; snapshot: ProjectionView; inspection: string | null };

/** Recorded ticks kept for stepping back and scrubbing: 30 s. */
export const SCENARIO_HISTORY_TICKS = ticksFromMs(30_000);

/**
 * A review scenario chosen by URL (#371): `?scenario=<name>&seed=<n>`. The Action Lab (#381) is
 * `?scenario=action-lab` with its character setup in further parameters.
 */
export type ScenarioChoice = { name: string; seed: bigint; lab: LabSetup | null };

/** The page's scenario choice, or null for ordinary entry. A malformed seed throws. */
export function scenarioChoice(search: string): ScenarioChoice | null {
  const query = new URLSearchParams(search);
  const name = query.get("scenario");
  if (!name) {
    return null;
  }
  const seed = query.get("seed") ?? "0";
  if (!/^\d{1,20}$/.test(seed) || BigInt(seed) > 0xffff_ffff_ffff_ffffn) {
    throw new Error(`Scenario seed "${seed}" is not an unsigned 64-bit integer.`);
  }
  return { name, seed: BigInt(seed), lab: name === LAB_SCENARIO ? labSetupFromQuery(search) : null };
}

/**
 * A local review scenario (#371): the shared zone simulation in WASM, started
 * fresh in a named situation with an ephemeral character. Like
 * `LocalZoneSource` it ticks at `TICK_HZ` and publishes only decoded projections,
 * but nothing is leased or stored, and `reset()` restarts the same scenario
 * and seed. It is never a network host's input.
 */
export class ScenarioSource implements WorldSource {
  #createZone: () => ScenarioZoneHandle;
  /** Every command applied since the fresh start, with the tick it was applied at (#382). */
  #log: LabCommand[] = [];
  /** A scenario being replayed: its commands are applied at their ticks and the player's are dropped. */
  #script: LabCommand[] | null = null;
  #scriptNext = 0;
  #zone: ScenarioZoneHandle | null = null;
  #player: number | null = null;
  readonly #clock = new FixedTickClock();
  #sequence = 0;
  #latest: ProjectionView | null = null;
  /** The joined session's projections, decoded once in WASM (#1009). */
  #projections: ProjectionDecoder | null = null;
  #frames: ScenarioFrame[] = [];
  #paused = false;
  #pendingSteps = 0;
  #scrub: bigint | null = null;
  /** A recorded sandbox fight played back instead of the live world (#1784). */
  #playback: SandboxPlayback | null = null;

  constructor(createZone: () => ScenarioZoneHandle) {
    this.#createZone = createZone;
  }

  /** The world the next join or reset starts: another lab setup or experimental configuration (#382). */
  setZoneFactory(createZone: () => ScenarioZoneHandle): void {
    this.#createZone = createZone;
  }

  /** The commands applied since the fresh start and the tick the world is at: a recording. */
  recording(): { commands: readonly LabCommand[]; ticks: number; digest: string | null } {
    const zone = this.#requireZone();
    return { commands: [...this.#log], ticks: Number(zone.currentTick()), digest: zone.canonicalDigest?.() ?? null };
  }

  /** How many commands the recording holds and the tick the world is at; cheap, for every frame. */
  recordingStatus(): { commands: number; ticks: number } {
    return { commands: this.#log.length, ticks: Number(this.#zone?.currentTick() ?? 0n) };
  }

  /** Whether a scenario is replaying (the player's commands are dropped). */
  get replaying(): boolean {
    return this.#script !== null;
  }

  /**
   * Restarts the world fresh and replays `commands` at their ticks. With `pauseAt`, runs straight to
   * that tick and pauses there; otherwise plays on at `TICK_HZ`.
   */
  async replay(commands: readonly LabCommand[], pauseAt: number | null = null): Promise<number> {
    const player = await this.reset();
    this.#script = [...commands].sort((left, right) => left.tick - right.tick);
    this.#scriptNext = 0;
    if (pauseAt === null) {
      this.setPaused(false);
    } else {
      while (Number(this.#requireZone().currentTick()) < pauseAt) { this.#tickOnce(player); }
      this.setPaused(true);
    }
    return player;
  }

  /** Ends a replay: the player takes over the world where it is, and the recording goes on. */
  stopReplay(): void {
    this.#script = null;
  }

  /** Whether the world is paused: no ticks run except explicit steps. */
  get paused(): boolean {
    return this.#paused;
  }

  /** Pauses or resumes the world; resuming returns the view to the live tick. */
  setPaused(paused: boolean): void {
    this.#paused = paused;
    if (!paused) {
      this.#scrub = null;
      this.#pendingSteps = 0;
      this.#clock.reset();
    }
  }

  /** Pauses and runs exactly one tick at the next advance; the view returns to the live tick. */
  step(): void {
    this.#paused = true;
    this.#scrub = null;
    this.#pendingSteps += 1;
  }

  /** The recorded ticks, oldest first. */
  get frames(): readonly ScenarioFrame[] {
    return this.#frames;
  }

  /** The tick the view shows: a scrubbed past tick, or null for live. */
  get scrubTick(): bigint | null {
    return this.#scrub;
  }

  /**
   * Shows recorded tick `tick` (clamped to the history) while paused, or the live tick for null.
   * Scrubbing pauses; the world never rewinds, only the view does.
   */
  scrubTo(tick: bigint | null): void {
    if (tick === null || this.#frames.length === 0) {
      this.#scrub = null;
      return;
    }
    const first = this.#frames[0]!.tick;
    const last = this.#frames.at(-1)!.tick;
    this.#paused = true;
    this.#scrub = tick >= last ? null : tick < first ? first : tick;
  }

  /** The recorded tick the view shows: the scrubbed one, or the latest. */
  shownFrame(): ScenarioFrame | null {
    const scrub = this.#scrub;
    if (scrub === null) {
      return this.#frames.at(-1) ?? null;
    }
    return this.#frames.find((frame) => frame.tick === scrub) ?? null;
  }

  async join(): Promise<number> {
    if (this.#player !== null) {
      throw new Error("Already in the scenario; leave before joining again.");
    }
    const zone = this.#createZone();
    const player = zone.scenarioPlayer;
    if (player === undefined) {
      zone.free();
      throw new Error("The scenario zone has no scenario character.");
    }
    this.#zone = zone;
    this.#clock.reset();
    this.#projections = new ProjectionDecoder();
    this.#frames = [];
    this.#scrub = null;
    this.#pendingSteps = 0;
    this.#sequence = 0;
    this.#log = [];
    this.#script = null;
    this.#publish(player);
    this.#player = player;
    return player;
  }

  /** Discards the running world and starts the scenario again from its seed. */
  async reset(): Promise<number> {
    this.leave();
    return this.join();
  }

  leave(): void {
    this.setPlayback(null);
    this.#zone?.free();
    this.#zone = null;
    this.#player = null;
    this.#latest = null;
    this.#clock.reset();
  }

  sendCommand(command: WorldCommand): number | null {
    this.#requirePlayer();
    if (this.#script !== null || this.#playback) {
      return null;
    }
    // A bot plays the trainee (#1906): its commands steer the body, the player's own do not.
    if (botOverrides(this.#zone, command)) {
      return null;
    }
    return this.#submit(encodeCommand(command));
  }

  #submit(bytes: Uint8Array): number {
    const player = this.#requirePlayer();
    const zone = this.#requireZone();
    this.#sequence += 1;
    if (!zone.submit(player, this.#sequence, bytes)) {
      throw new Error(`The scenario zone ignored fresh sequence ${this.#sequence}.`);
    }
    this.#log.push({ tick: Number(zone.currentTick()), bytes: hex(bytes) });
    return this.#sequence;
  }

  /** Applies the replayed commands due before the next tick, runs it and publishes it. */
  #tickOnce(player: number): ProjectionView {
    const script = this.#script;
    if (script !== null) {
      const now = Number(this.#requireZone().currentTick());
      while (this.#scriptNext < script.length && script[this.#scriptNext]!.tick <= now) {
        this.#submit(bytesOf(script[this.#scriptNext]!.bytes));
        this.#scriptNext += 1;
      }
    } else {
      // A bot that plays the trainee (#1906) sends its commands as the player's; a replay already holds them.
      for (const bytes of sandboxBotCommands(this.#requireZone())) {
        this.#submit(bytes);
      }
    }
    this.#requireZone().tick();
    return this.#publish(player);
  }

  advance(deltaSeconds: number): readonly ProjectionView[] {
    if (this.#playback) {
      // The live world holds still while a recorded fight plays back; its projections are the latest ones.
      this.#playback.advance(deltaSeconds);
      return [];
    }
    const player = this.#player;
    let due: number;
    if (this.#paused) {
      due = this.#pendingSteps;
      this.#pendingSteps = 0;
    } else {
      due = this.#clock.advance(deltaSeconds);
    }
    if (player === null) {
      return [];
    }
    const received: ProjectionView[] = [];
    for (let tick = 0; tick < due; tick += 1) {
      received.push(this.#tickOnce(player));
    }
    return received;
  }

  /**
   * The hit geometry of the tick the view shows (#1311, #1784): a played-back fight's, the live zone's, or none while
   * scrubbed back through the Action Lab's frames, which keep no hit geometry: never the live tick's over a past one.
   */
  hitboxDebug(): HitboxView | null {
    if (this.#playback) return this.#playback.hitboxDebug();
    if (this.#scrub !== null) return null;
    return this.#zone?.hitboxDebug?.() ?? null;
  }

  /**
   * The zone's fresh fighters at the tick the view shows (#1904): a played-back fight's, the live zone's, or none while
   * scrubbed back through recorded frames, which keep no skeleton.
   */
  fightSkeletons(): readonly FightSkeleton[] | null {
    if (this.#playback) return this.#playback.fightSkeletons();
    if (this.#scrub !== null) return null;
    return this.#zone?.fightSkeletons?.()?.fighters ?? null;
  }

  /** The creatures that fight on a skeleton this tick (#1916), as {@link fightSkeletons} reads the fighters. */
  foeSkeletons(): readonly FoeSkeleton[] | null {
    if (this.#playback) return this.#playback.foeSkeletons();
    if (this.#scrub !== null) return null;
    return this.#zone?.fightSkeletons?.()?.foes ?? null;
  }

  /** The combat sandbox's fight in this scenario's zone (#1783). */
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
    const latest = this.#latest;
    if (latest && this.#scrub !== null) {
      return { kind: "exact", units: this.shownFrame()?.snapshot.units ?? latest.units };
    }
    // A paused or stepped world shows exactly its last tick.
    return interpolated(this.#paused ? Number.POSITIVE_INFINITY : this.#clock.fraction);
  }

  #requireZone(): ScenarioZoneHandle {
    if (!this.#zone) {
      throw new Error("Join the scenario before using its zone.");
    }
    return this.#zone;
  }

  #requirePlayer(): number {
    if (this.#player === null) {
      throw new Error("Join the scenario before sending commands.");
    }
    return this.#player;
  }

  #publish(player: number): ProjectionView {
    this.#projections ??= new ProjectionDecoder();
    const snapshot = this.#projections.local(this.#requireZone(), player);
    if (snapshot.viewerId !== player) {
      throw new Error("The scenario zone addressed a projection to another player.");
    }
    this.#latest = snapshot;
    const inspection = this.#requireZone().actionInspection?.(player) ?? null;
    this.#frames.push({ tick: snapshot.tick, snapshot, inspection });
    if (this.#frames.length > SCENARIO_HISTORY_TICKS) {
      this.#frames.shift();
    }
    return snapshot;
  }
}
