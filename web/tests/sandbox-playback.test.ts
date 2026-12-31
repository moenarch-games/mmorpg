import { describe, expect, test } from "bun:test";
import { wasm } from "../src/wasm";
import { sandboxHost } from "../src/world/sandbox";
import { SandboxPlayback, isSandboxRecording, topDownHeight, type TimelineMarker } from "../src/world/sandbox-playback";
import { bucketMarkers, describeMarker, MARKER_KINDS } from "../src/world/sandbox-timeline";
import { comparisonText, overlayView } from "../src/world/sandbox-analysis";

/** The sparring review fought for `ticks`, and its recording. */
function sparred(ticks: number): string {
  const zone = wasm.LocalZone.forScenario("sandbox-spar", 0n);
  try {
    for (let tick = 0; tick < ticks; tick += 1) { zone.tick(); }
    return sandboxHost(zone)!.recording()!;
  } finally {
    zone.free();
  }
}

describe("combat sandbox playback (#1784)", () => {
  test("a sparring fight is recorded, plays back, steps back and slows down at every tick it reproduces", () => {
    const json = sparred(700);
    expect(isSandboxRecording(json)).toBe(true);
    const recording = JSON.parse(json) as { endTick: number; markers: TimelineMarker[]; ending: string };
    expect(recording.ending).toBe("live");
    expect(recording.endTick).toBe(700);
    expect(recording.markers.some((marker) => marker.kind === "hit")).toBe(true);
    let clock = 0;
    const playback = new SandboxPlayback(new wasm.SandboxReplay(json), json, () => clock);
    try {
      expect(playback.tick).toBe(0);
      expect(playback.latestProjection()?.zoneId).toBe(wasm.sandboxZoneId());
      // A marker jumps there; the replay re-simulates up to it within the frame budget (the test's clock never moves).
      const hit = playback.nextMarker(1, new Set(["hit"]))!;
      playback.seek(hit.tick);
      playback.advance(0);
      expect(playback.tick).toBe(hit.tick);
      expect(playback.hitboxDebug().bodies.length).toBeGreaterThan(1);
      // Back one tick: restored from the last restore point, re-simulated forward.
      playback.step(-1);
      playback.advance(0);
      expect(playback.tick).toBe(hit.tick - 1);
      // A tenth of normal speed moves a sixth of a tick in a 60th of a second.
      playback.setSpeed(0.1);
      playback.play();
      clock += 1;
      playback.advance(1 / 60);
      expect(playback.playhead).toBeCloseTo(hit.tick - 1 + 0.1, 5);
      expect(playback.tick).toBe(hit.tick);
      expect(playback.shown()).toMatchObject({ kind: "interpolated" });
      // To the end and back to the start: every tick still reproduces.
      playback.seek(playback.end);
      playback.advance(0);
      expect(playback.tick).toBe(700);
      playback.seek(5);
      playback.advance(0);
      expect(playback.tick).toBe(5);
      expect(playback.mismatch()).toBeNull();
    } finally {
      playback.dispose();
    }
  }, 60_000);

  test("retained blade contacts survive seeks and do not leak from the future", () => {
    const json = sparred(700);
    const playback = new SandboxPlayback(new wasm.SandboxReplay(json), json, () => 0);
    try {
      expect(JSON.parse(playback.hitContacts())).toEqual([]);
      playback.seek(playback.end);
      playback.advance(0);
      const end = JSON.parse(playback.hitContacts()) as unknown[];
      expect(end.length).toBeGreaterThan(0);
      playback.seek(playback.start);
      playback.advance(0);
      expect(JSON.parse(playback.hitContacts())).toEqual([]);
      playback.seek(playback.end);
      playback.advance(0);
      expect(JSON.parse(playback.hitContacts())).toEqual(end);
    } finally {
      playback.dispose();
    }
  }, 60_000);

  test("a recording that no longer reproduces stops before the tick and says why", () => {
    const json = sparred(200);
    const recording = JSON.parse(json) as { digests: string };
    const at = 120 * 16;
    recording.digests = recording.digests.slice(0, at) + (recording.digests[at] === "0" ? "1" : "0") + recording.digests.slice(at + 1);
    const tampered = JSON.stringify(recording);
    const playback = new SandboxPlayback(new wasm.SandboxReplay(tampered), tampered, () => 0);
    try {
      playback.seek(playback.end);
      playback.advance(0);
      expect(playback.mismatch()?.tick).toBe(120);
      expect(playback.limit).toBe(119);
      expect(playback.tick).toBe(119);
      expect(playback.playhead).toBe(119);
    } finally {
      playback.dispose();
    }
  }, 60_000);

  test("markers share a timeline bucket as the most telling one and read as one line", () => {
    const markers: TimelineMarker[] = [
      { tick: 10, kind: "attack", source: "player:2" },
      { tick: 11, kind: "hit", source: "player:2", target: "player:1", amount: 12, critical: true },
      { tick: 90, kind: "miss", source: "player:1", target: "player:2" },
    ];
    const all = new Set(MARKER_KINDS.map((entry) => entry.kind));
    const buckets = bucketMarkers(markers, 0, 100, 10, all);
    expect(buckets).toHaveLength(2);
    expect(buckets[0]!.lead.kind).toBe("hit");
    expect(buckets[0]!.markers).toHaveLength(2);
    expect(bucketMarkers(markers, 0, 100, 10, new Set(["miss"]))).toHaveLength(1);
    expect(describeMarker(markers[1]!)).toBe("hit · player:2 → player:1 · 12 crit");
  });
});

describe("combat sandbox analysis (#1785)", () => {
  test("a hit is inspected at its tick, the fight sums up, and a recording lines up with itself", () => {
    const json = sparred(700);
    const playback = new SandboxPlayback(new wasm.SandboxReplay(json), json, () => 0);
    const same = new SandboxPlayback(new wasm.SandboxReplay(json), json, () => 0);
    try {
      const hit = playback.markers.find((marker) => marker.kind === "hit")!;
      const inspection = playback.inspect(hit);
      expect(inspection.tick).toBe(hit.tick);
      expect(playback.tick).toBe(hit.tick);
      expect(playback.inspection()).toBe(inspection);
      const kinds = inspection.decisions.map((decision) => decision.kind);
      expect(kinds).toContain("sweep");
      expect(kinds).toContain("weapon-damage");
      expect(inspection.geometry.strikes[0]?.slash).toHaveLength(1);
      expect(kinds).toContain("damage");
      expect(inspection.geometry.bodies.length).toBeGreaterThan(0);
      // Inspecting ran the tick exactly: the replay still reproduces every digest.
      playback.seek(playback.end);
      playback.advance(0);
      expect(playback.mismatch()).toBeNull();
      expect(playback.inspection()).toBeNull();

      const summary = playback.summary();
      expect(summary.ticks).toBe(700);
      expect(summary.units.find((unit) => unit.unit === `player:${playback.viewer}`)!.taken).toBeGreaterThan(0);

      const comparison = playback.compare(same);
      expect(comparison.sameStart).toBe(true);
      expect(comparison.firstDivergence).toBeUndefined();
      expect(comparisonText(comparison)).toContain("the zone at never");
      same.follow(300);
      expect(same.tick).toBe(300);
      const ghost = overlayView(null, same.hitboxDebug())!;
      expect(ghost.bodies.every((body) => body.kind === "ghost")).toBe(true);
    } finally {
      playback.dispose();
      same.dispose();
    }
  }, 60_000);
});

describe("combat sandbox playback camera (#1800)", () => {
  test("the top-down camera follows the zoom over the orbit's whole range, starting near the fight", () => {
    const heights = [2, 3.5, 4.8, 8].map(topDownHeight);
    for (let index = 1; index < heights.length; index += 1) { expect(heights[index]!).toBeGreaterThan(heights[index - 1]!); }
    // At the orbit's 3.5 m start it looks down from well under the old 12 m floor, yet above a 1.8 m figure.
    expect(topDownHeight(3.5)).toBeLessThan(10);
    expect(topDownHeight(2)).toBeGreaterThan(1.8 * 2);
  });
});
