import { describe, expect, test } from "bun:test";
import { wasm } from "../src/wasm";
import { TICK_HZ, type ZoneSnapshot } from "../src/replication";
import {
  linkTicks, NetcodeTrialSource, netcodeTrialFromQuery, type NetcodeOption, type TrialZoneHandle,
} from "../src/world/battle-royale/netcode-trial";

const TICK = 1 / TICK_HZ;
const WARDEN_STANDARD = new Uint16Array(6);

function trial(option: NetcodeOption, roundTripMs: number): NetcodeTrialSource {
  return new NetcodeTrialSource(
    () => wasm.LocalZone.forArenaTrial(0, 1, WARDEN_STANDARD, option === "rewind") as unknown as TrialZoneHandle,
    () => new wasm.MovementPrediction(),
    { option, roundTripMs },
  );
}

/**
 * The own body's Z as the view draws it: where the prediction puts it, else at the newest projection (the unit
 * presenter's interpolation draws it 2 ticks later still, #1058).
 */
function ownZ(source: NetcodeTrialSource, viewer: number): number {
  const shown = source.shown();
  if (shown.kind === "interpolated" && shown.ownBody) { return shown.ownBody[2]!; }
  const units = source.latestProjection()!.units;
  return units.z(units.find("player", viewer));
}

describe("arena netcode trial (#680)", () => {
  test("options and simulated delays come from the URL and split into whole ticks", () => {
    expect(netcodeTrialFromQuery("?netcode=rewind&delay=150")).toEqual({ option: "rewind", roundTripMs: 150 });
    expect(netcodeTrialFromQuery("?netcode=predicted")).toEqual({ option: "predicted", roundTripMs: 0 });
    expect(netcodeTrialFromQuery("?netcode=rollback&delay=50")).toBeNull();
    expect(linkTicks(50)).toEqual({ up: 1, down: 2 });
    expect(linkTicks(100)).toEqual({ up: 3, down: 3 });
    expect(linkTicks(150)).toEqual({ up: 4, down: 5 });
  });

  test.each([50, 100, 150])("prediction moves before the zone answers at %i ms round trip", async (delay) => {
    const results: Record<string, { acknowledgedAt: number; firstMove: number }> = {};
    for (const option of ["baseline", "predicted", "rewind"] as const) {
      const source = trial(option, delay);
      const viewer = await source.join();
      // Every option has the welcome projection at once; the page enters the world from it.
      expect(source.latestProjection()?.viewerId).toBe(viewer);
      for (let tick = 0; tick < 10; tick += 1) { source.advance(TICK); }
      const start = ownZ(source, viewer);
      const sequence = source.sendCommand({ kind: "move", forward: 1, strafe: 0, facing: 0 })!;
      let acknowledgedAt = -1;
      let firstMove = -1;
      for (let tick = 1; tick <= 60; tick += 1) {
        const received: readonly ZoneSnapshot[] = source.advance(TICK);
        if (acknowledgedAt < 0 && received.some((snapshot) => snapshot.acknowledgedSequence >= sequence)) { acknowledgedAt = tick; }
        if (firstMove < 0 && ownZ(source, viewer) > start + 1) { firstMove = tick; }
      }
      results[option] = { acknowledgedAt, firstMove };
      source.sendCommand({ kind: "move", forward: 0, strafe: 0, facing: 0 });
      for (let tick = 0; tick < 30; tick += 1) { source.advance(TICK); }
      // At rest the prediction and the zone's own answer agree.
      const latest = source.latestProjection()!;
      const zoneZ = latest.units.z(latest.units.find("player", viewer));
      expect(Math.abs(ownZ(source, viewer) - zoneZ)).toBeLessThanOrEqual(1);
      source.leave();
    }
    const ticks = linkTicks(delay);
    const acknowledgedAt = ticks.up + ticks.down + 1;
    for (const result of Object.values(results)) { expect(result.acknowledgedAt).toBe(acknowledgedAt); }
    expect(results.predicted!.firstMove).toBeGreaterThan(0);
    expect(results.predicted!.firstMove).toBeLessThan(acknowledgedAt);
    expect(results.rewind!.firstMove).toBe(results.predicted!.firstMove);
    expect(results.baseline!.firstMove).toBeGreaterThanOrEqual(acknowledgedAt);
  });

  test("a match with rewind admits a sparring partner that closes in", async () => {
    const source = trial("rewind", 150);
    const viewer = await source.join();
    const partnerDistance = () => {
      const units = source.latestProjection()!.units;
      const [own, partner] = [units.find("player", viewer), units.find("player", viewer + 1)];
      expect(Math.min(own, partner)).toBeGreaterThanOrEqual(0);
      return Math.hypot(units.x(own) - units.x(partner), units.z(own) - units.z(partner));
    };
    const before = partnerDistance();
    for (let tick = 0; tick < 120; tick += 1) { source.advance(TICK); }
    expect(partnerDistance()).toBeLessThan(Math.max(before - 50, 260));
    source.leave();
  });
});
