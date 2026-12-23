import { ingestedProjection, type IngestedProjection, type ProjectionView } from "../replication";
import { fightHost, type FightHost } from "./sandbox";

/** The subset of the wasm `MovementPrediction` this source drives. */
export type PredictionHandle = {
  sent(sequence: number, command: Uint8Array): void;
  step(): void;
  acknowledge(tick: bigint, acknowledged: number): void;
  reconcile(tick: bigint, x: number, y: number, z: number, vx: number, vy: number, vz: number, facing: number): void;
  /** Reconciles from a decoded projection, the viewer's footing included (#1763), where the binding has it. */
  reconcileProjection?(store: IngestedProjection["store"], id: number): void;
  /** `[x, y, z, facing]`, and `airborne` (1 or 0, #1527) where the binding has it. */
  position(): Float32Array;
  observeCombat?(store: IngestedProjection["store"], id: number): Float64Array;
  combatOverlay?(): Float64Array;
  /** The own fighter under the fresh fighting rules (#1945), its aim among the units a decoded projection shows. */
  fightView?(): string | undefined;
  fightReticle?(store: IngestedProjection["store"], id: number, eye: Float64Array, toward: Float64Array): Int32Array | undefined;
  fightAim?(store: IngestedProjection["store"], id: number, input: number, yaw: number, pitch: number): string | undefined;
  free(): void;
};

const COMBAT_MATCHES = new WeakMap<ProjectionView, Float64Array>();
export function presentedCombat(projection: ProjectionView): Float64Array | undefined {
  return COMBAT_MATCHES.get(projection);
}

/**
 * The predicted own body (#680) a source drives: commands as it sends them, `step()` and
 * `record()` once per local tick, and every projection it receives, the newest restarting the
 * prediction from the zone's own answer. `ownBody` puts the own body where the prediction stands,
 * between its last two recorded ticks.
 */
export class OwnBodyPrediction {
  readonly #handle: PredictionHandle;
  #reconciled = false;
  /** The newest projection reconciled to: what the own fighter's aim meets. */
  #newest: IngestedProjection | null = null;
  readonly #fight: FightHost;
  readonly #soloCombat: boolean;
  /** The predicted own body after the previous and the latest local tick: `[x, y, z, facing, airborne]`. */
  #predicted: [Float32Array | null, Float32Array | null] = [null, null];
  readonly #body = new Float64Array(8);

  constructor(handle: PredictionHandle, soloCombat = false) {
    this.#handle = handle;
    this.#soloCombat = soloCombat;
    this.#fight = fightHost({
      view: () => handle.fightView?.(),
      reticle: (_, eye, toward) => this.#newest ? handle.fightReticle?.(this.#newest.store, this.#newest.id, eye, toward) : undefined,
      aim: (_, code, yaw, pitch) => this.#newest ? handle.fightAim?.(this.#newest.store, this.#newest.id, code, yaw, pitch) : undefined,
    });
  }

  /** `bytes` are the plain or observed zone command wire bytes sent under `sequence`. */
  sent(sequence: number, bytes: Uint8Array): void { this.#handle.sent(sequence, bytes); }

  /** One local tick of the prediction. */
  step(): void { this.#handle.step(); }

  /** Every projection received, in order: each acknowledges, the newest reconciles. */
  receive(snapshots: readonly ProjectionView[]): void {
    for (const snapshot of snapshots) {
      this.#handle.acknowledge(snapshot.tick, snapshot.acknowledgedSequence);
      const ingested = this.#soloCombat && this.#handle.observeCombat && ingestedProjection(snapshot);
      if (ingested) {
        const events = this.#handle.observeCombat?.(ingested.store, ingested.id);
        if (events?.length) { COMBAT_MATCHES.set(snapshot, events); }
      }
    }
    const newest = snapshots.at(-1);
    const own = newest ? newest.units.find("player", newest.viewerId) : -1;
    if (!newest || own < 0) { return; }
    const units = newest.units;
    const decoded = this.#handle.reconcileProjection && ingestedProjection(newest);
    if (decoded) {
      this.#handle.reconcileProjection?.(decoded.store, decoded.id);
      this.#newest = decoded;
    } else {
      this.#handle.reconcile(newest.tick, units.x(own), units.y(own), units.z(own), units.vx(own), units.vy(own), units.vz(own), units.facing(own));
    }
    this.#reconciled = true;
  }

  /** Remembers where the prediction stands after this local tick, once it was reconciled. */
  record(): void {
    if (!this.#reconciled) { return; }
    const position = this.#handle.position();
    this.#predicted = [this.#predicted[1], position.length >= 4 ? position : null];
  }

  /**
   * The viewer's own body where the prediction puts it, `alpha` into the tick, as the unit
   * presenter takes it (`[x, y, z, facing, vx, vy, vz, airborne]`, #1058, #1527); null before it reconciled.
   */
  ownBody(alpha: number): Float64Array | null {
    const [previous, current] = this.#predicted;
    if (!current) { return null; }
    const from = previous ?? current;
    const at = (axis: number) => from[axis]! + (current[axis]! - from[axis]!) * alpha;
    const body = this.#body;
    body[0] = at(0); body[1] = at(1); body[2] = at(2); body[3] = current[3]!;
    for (let axis = 0; axis < 3; axis += 1) { body[4 + axis] = current[axis]! - from[axis]!; }
    // The prediction's own ground contact, which the projection's flag trails by a round trip.
    body[7] = current[4] ?? 0;
    return body;
  }

  combatOverlay(): Float64Array | undefined { return this.#soloCombat ? this.#handle.combatOverlay?.() : undefined; }

  /** The own fresh fight (#1945) once a projection restored it; its view is null in a zone by the earlier rules. */
  get fight(): FightHost | null { return this.#newest ? this.#fight : null; }

  /** The wasm prediction once {@link fight} answers, for the presenter to draw the own fighter from. */
  get handle(): PredictionHandle | null { return this.#newest ? this.#handle : null; }

  free(): void { this.#handle.free(); }
}
