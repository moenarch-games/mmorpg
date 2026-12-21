import type { FightSkeleton, FightSkeletons, FoeSkeleton, HitboxView } from "../generated/mmorpg-wasm/mmorpg_wasm.js";
import { ProjectionDecoder, TICK_HZ, type ProjectionView } from "../replication";
import { interpolated, type ShownUnits } from "./world-source";

/**
 * Combat sandbox playback (#1784, Atlas 5.6.i1784): a recorded fight re-simulated by the local host's replay
 * (`mmorpg_local_host::sandbox_recording::Replay`, the wasm `SandboxReplay`) and drawn instead of the live world.
 * The replay checks every tick's canonical digest against the recording; a tick that does not reproduce it stops
 * playback before it and is reported, never drawn. Seeking backwards restores the replay's nearest five-second
 * restore point and re-simulates forward, a bounded number of ticks a frame.
 */

/** The subset of a wasm-bindgen `SandboxReplay` playback drives. */
export type ReplayHandle = {
  readonly viewer: number;
  readonly startTick: number;
  readonly endTick: number;
  readonly tick: number;
  readonly limit: number;
  mismatch(): string | undefined;
  markers(): string;
  seek(target: number, budget: number): boolean;
  projection(player: number): Uint8Array;
  hitboxDebug(): HitboxView;
  /** The fresh fighters at the tick it stands at (#1904); undefined in a fight by the earlier rules. */
  fightSkeletons?(): FightSkeletons | undefined;
  hitContacts(): string;
  inspect(tick: number, units: string): string;
  inspectedGeometry(): HitboxView;
  summary(): string;
  compare(other: never): string;
  /** The fight played again under an Action Lab configuration's JSON, as a second recording's JSON (#1785). */
  rerun(config: string): string;
  /** The Action Lab configuration it was played again under; undefined for the rules it was fought by. */
  readonly configuration?: string | undefined;
  free(): void;
};

/** One decision the zone made, as the inspector shows it (#1785). */
export type Decision = { source: string; target?: string; kind: string; title: string; lines: string[] };

/** Why the zone decided a marker's outcome: the decisions about its units at its tick, and what they tested. */
export type Inspection = { tick: number; marker: TimelineMarker; decisions: Decision[]; geometry: HitboxView };

/** A recording's fight summary (`mmorpg_local_host::sandbox_analysis::Summary`). */
export type FightSummary = {
  ticks: number;
  timeToKill?: number;
  downtime: number;
  units: { unit: string; dealt: number; taken: number; healed: number; hits: number; criticalHits: number; misses: number;
    evaded: number; blocked: number; actions: number }[];
  flows: { source: string; target: string; amount: number; hits: number }[];
  deaths: { unit: string; killer?: string; tick: number; timeToKill?: number }[];
};

/** Two recordings lined up by ticks from their starts (`sandbox_analysis::Comparison`). */
export type FightComparison = {
  ticks: [number, number];
  sameStart: boolean;
  firstDivergence?: number;
  firstMarkerDivergence?: number;
  firstCommandDivergence?: number;
};

/** One timeline marker: what happened at `tick` and between whom (`player:1`, `creature:4`, …). */
export type TimelineMarker = {
  tick: number; kind: string; source?: string; target?: string; amount?: number; critical?: boolean; ability?: number; detail?: string;
};

/** The first tick a replay did not reproduce, and why. */
export type ReplayMismatch = { tick: number; reason: string };

/** Playback speeds the timeline offers, slowest first. */
export const PLAYBACK_SPEEDS: readonly number[] = [0.1, 0.25, 0.5, 1, 2];
/** Re-simulated ticks per slice of a frame's seek; slices repeat until the frame's time budget is spent. */
const SEEK_SLICE = 30;
/** Wall-clock milliseconds a frame may spend re-simulating. */
const SEEK_BUDGET_MS = 12;

/** Metres of top-down height per metre of orbit distance: the orbit's 2–8 m zoom looks down from 4–16 m (#1800). */
const TOP_DOWN_HEIGHT_PER_DISTANCE = 2;

/**
 * How high the top-down review camera looks down from at the orbit's `distance` (#1784, #1800): in step with the zoom
 * over its whole range, starting near the fight (7 m at the orbit's 3.5 m start) rather than at a fixed 12 m floor.
 */
export function topDownHeight(distance: number): number {
  return distance * TOP_DOWN_HEIGHT_PER_DISTANCE;
}

/**
 * Whether `json` is a sandbox recording (`mmorpg-sandbox-recording`) or a headless fight lab fight the replay records
 * as it opens it (`mmorpg-headless-fight`, `mmorpg-scenario fight-lab --record`, #1785), for loading a file.
 */
export function isSandboxRecording(json: string): boolean {
  try {
    const parsed = JSON.parse(json) as { format?: unknown };
    return parsed.format === "mmorpg-sandbox-recording" || parsed.format === "mmorpg-headless-fight";
  } catch {
    return false;
  }
}

/**
 * A recorded fight played back: a playhead in (fractional) ticks moved by play/pause, speed, seek and step, the
 * replay brought to it within a frame budget, and the viewer's projection at the replay's tick.
 */
export class SandboxPlayback {
  readonly markers: readonly TimelineMarker[];
  readonly #replay: ReplayHandle;
  readonly #decoder = new ProjectionDecoder();
  readonly #now: () => number;
  #playhead: number;
  #playing = false;
  #speed = 1;
  #latest: ProjectionView | null = null;
  #latestTick = -1;
  #hitboxes: { tick: number; view: HitboxView } | null = null;
  #fighters: { tick: number; fighters: readonly FightSkeleton[] | null; foes: readonly FoeSkeleton[] | null } | null = null;
  #inspection: Inspection | null = null;
  #summary: FightSummary | null = null;

  /** `recording` is the recording's JSON, kept for saving and exporting. */
  constructor(replay: ReplayHandle, readonly recording: string, now: () => number = () => performance.now()) {
    this.#replay = replay;
    this.#now = now;
    this.markers = (JSON.parse(replay.markers()) as TimelineMarker[]).sort((left, right) => left.tick - right.tick);
    this.#playhead = replay.startTick;
    this.#bring(this.#playhead, Number.POSITIVE_INFINITY);
  }

  get start(): number { return this.#replay.startTick; }
  get end(): number { return this.#replay.endTick; }
  /** The last tick playback may show: the end, or the tick before a mismatch. */
  get limit(): number { return this.#replay.limit; }
  get playhead(): number { return this.#playhead; }
  /** The replay's tick: the one drawn, which the playhead may still be on its way to. */
  get tick(): number { return this.#replay.tick; }
  get playing(): boolean { return this.#playing; }
  get speed(): number { return this.#speed; }
  get viewer(): number { return this.#replay.viewer; }

  /** The first tick that did not reproduce the recording, or null. */
  mismatch(): ReplayMismatch | null {
    const text = this.#replay.mismatch();
    return text ? JSON.parse(text) as ReplayMismatch : null;
  }

  play(): void {
    if (this.#playhead >= this.limit) { this.#playhead = this.start; }
    this.#playing = true;
  }

  pause(): void {
    this.#playing = false;
    this.#playhead = Math.round(this.#playhead);
  }

  toggle(): void {
    if (this.#playing) { this.pause(); } else { this.play(); }
  }

  /** Sets the speed, clamped to the offered range. */
  setSpeed(speed: number): void {
    this.#speed = Math.min(Math.max(speed, PLAYBACK_SPEEDS[0]!), PLAYBACK_SPEEDS.at(-1)!);
  }

  /** Moves the playhead to `tick` (clamped); playing goes on from there. */
  seek(tick: number): void {
    this.#playhead = Math.min(Math.max(Math.round(tick), this.start), this.limit);
  }

  /** Pauses and moves `ticks` (±1 for a step) from the tick shown. */
  step(ticks: number): void {
    this.#playing = false;
    this.seek(Math.round(this.#playhead) + ticks);
  }

  /** The marker after (`direction` 1) or before (-1) the playhead, if any. */
  nextMarker(direction: 1 | -1, kinds?: ReadonlySet<string>): TimelineMarker | null {
    const at = Math.round(this.#playhead);
    const shown = kinds ? this.markers.filter((marker) => kinds.has(marker.kind)) : this.markers;
    if (direction > 0) { return shown.find((marker) => marker.tick > at) ?? null; }
    return shown.filter((marker) => marker.tick < at).at(-1) ?? null;
  }

  /** Moves the playhead by the frame's `deltaSeconds` at the playback speed and brings the replay to it. */
  advance(deltaSeconds: number): void {
    if (this.#playing) {
      this.#playhead = Math.min(this.#playhead + deltaSeconds * TICK_HZ * this.#speed, this.limit);
      if (this.#playhead >= this.limit) { this.#playing = false; }
    }
    this.#bring(Math.ceil(this.#playhead - 1e-6), SEEK_BUDGET_MS);
  }

  /** The viewer's projection at the replay's tick. */
  latestProjection(): ProjectionView | null {
    return this.#latest;
  }

  /**
   * What the frame draws: between the tick before the replay's and its own while the playhead is between them (the
   * presenter samples two ticks behind the newest projection, `elapsedTicks` closer), else the replay's tick exactly.
   */
  shown(): ShownUnits {
    const behind = this.#replay.tick - this.#playhead;
    return interpolated(this.#playing && behind > 0 && behind < 1 ? 2 - behind : Number.POSITIVE_INFINITY);
  }

  /** Retained confirmed contacts at the verified replay tick, even if intermediate projections were skipped. */
  hitContacts(): string { return this.#replay.hitContacts(); }

  /** The hit geometry at the replay's tick, for the hitbox overlay and stick figures. */
  hitboxDebug(): HitboxView {
    const tick = this.#replay.tick;
    if (this.#hitboxes?.tick !== tick) { this.#hitboxes = { tick, view: this.#replay.hitboxDebug() }; }
    return this.#hitboxes.view;
  }

  /** The fresh fighters at the replay's tick (#1904), as the zone re-simulated them; null in a fight by the earlier rules. */
  fightSkeletons(): readonly FightSkeleton[] | null {
    return this.#skeletons().fighters;
  }

  /** The creatures that fight on a skeleton at the replay's tick (#1916); null in a fight by the earlier rules. */
  foeSkeletons(): readonly FoeSkeleton[] | null {
    return this.#skeletons().foes;
  }

  #skeletons(): { fighters: readonly FightSkeleton[] | null; foes: readonly FoeSkeleton[] | null } {
    const tick = this.#replay.tick;
    if (this.#fighters?.tick !== tick) {
      const skeletons = this.#replay.fightSkeletons?.();
      this.#fighters = { tick, fighters: skeletons?.fighters ?? null, foes: skeletons?.foes ?? null };
    }
    return this.#fighters;
  }

  /**
   * Why the zone decided `marker` (#1785): the replay runs the marker's tick again with the zone's decision log on,
   * and playback pauses there. The decisions are those about the marker's units; their geometry is what they tested.
   */
  inspect(marker: TimelineMarker): Inspection {
    this.#playing = false;
    const units = [marker.source, marker.target].filter((unit): unit is string => unit !== undefined);
    const { tick, decisions } = JSON.parse(this.#replay.inspect(marker.tick, JSON.stringify(units))) as
      { tick: number; decisions: Decision[] };
    this.#playhead = tick;
    this.#bring(tick, Number.POSITIVE_INFINITY);
    this.#inspection = { tick, marker, decisions, geometry: this.#replay.inspectedGeometry() };
    return this.#inspection;
  }

  /** The last inspection while the replay stands at its tick, else null. */
  inspection(): Inspection | null {
    return this.#inspection?.tick === this.#replay.tick ? this.#inspection : null;
  }

  /** The recording's fight summary. */
  summary(): FightSummary {
    this.#summary ??= JSON.parse(this.#replay.summary()) as FightSummary;
    return this.#summary;
  }

  /** This fight played again under an Action Lab configuration's JSON, as the second recording's JSON (#1785). */
  rerun(config: string): string {
    return this.#replay.rerun(config);
  }

  /** The Action Lab configuration this recording was played again under, if any. */
  get configuration(): string | undefined {
    return this.#replay.configuration;
  }

  /** This recording lined up with `other`'s by ticks from their starts. */
  compare(other: SandboxPlayback): FightComparison {
    return JSON.parse(this.#replay.compare(other.#replay as never)) as FightComparison;
  }

  /** Brings this playback to `offset` ticks from its start (clamped), for a second recording on one timeline. */
  follow(offset: number): void {
    this.#playing = false;
    this.seek(this.start + offset);
    this.#bring(Math.round(this.#playhead), SEEK_BUDGET_MS);
  }

  dispose(): void {
    this.#replay.free();
  }

  /** Re-simulates toward `target` for at most `budgetMs`, then decodes the viewer's projection if the tick moved. */
  #bring(target: number, budgetMs: number): void {
    const started = this.#now();
    while (!this.#replay.seek(target, SEEK_SLICE) && this.#now() - started < budgetMs) { /* the next slice */ }
    const tick = this.#replay.tick;
    if (tick !== this.#latestTick) {
      this.#latest = this.#decoder.local(this.#replay, this.#replay.viewer);
      this.#latestTick = tick;
    }
    // A mismatch found on the way keeps the playhead before it.
    if (this.#playhead > this.limit) {
      this.#playhead = this.limit;
      this.#playing = false;
    }
  }
}
