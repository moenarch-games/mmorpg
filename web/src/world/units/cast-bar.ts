import { TICK_HZ, type CastState } from "../../replication";
import { wasm } from "../../wasm";
import type { ContentCatalog } from "../catalog";

export type CastBarView = {
  name: string;
  /** Filled share, 0–1. A cast fills; a channel drains backwards as it runs out. */
  fill: number;
  /** Seconds left with one decimal, e.g. `1.4`. */
  remaining: string;
  channel: boolean;
};

/** The cast bar for `cast`: the shared client model's fill (`mmorpg-client-model`, #543), named and timed. */
export function castBarView(cast: CastState, catalog: ContentCatalog): CastBarView {
  const bar = wasm.castBar(cast);
  return {
    name: catalog.abilities.get(cast.ability)?.name ?? `ability ${cast.ability}`,
    fill: bar.fill,
    remaining: (bar.remaining / TICK_HZ).toFixed(1),
    channel: bar.channel,
  };
}

/** When the viewer's target strikes next (#1770): the shared client model's `blow_clock`, fed each projection once. */
export const BlowClock = wasm.BlowClock;
export type BlowClock = InstanceType<typeof wasm.BlowClock>;

/**
 * A pressed ability's predicted start (#1764) in the combat overlay `mmorpg-client-model` packs
 * (`CombatOverlay::components`): its cast while one would still run, and the global cooldown it
 * began. The HUD shows them until the projection shows the zone's own.
 */
export type PredictedStart = { cast: CastState | null; cooldown: { remaining: number; total: number } | null };

/** The predicted start in `overlay`, or null without one. */
export function predictedStart(overlay: Float64Array | undefined): PredictedStart | null {
  if (!overlay || overlay.length < 19 || overlay[12]! < 0) {
    return null;
  }
  const [ability, total, elapsed, channel, cooldown] = [overlay[13]!, overlay[14]!, overlay[15]!, overlay[16]!, overlay[17]!];
  return {
    cast: total > 0 && elapsed < total ? { ability, elapsed, total, channel: channel > 0 } : null,
    cooldown: elapsed < cooldown ? { remaining: cooldown - elapsed, total: cooldown } : null,
  };
}
