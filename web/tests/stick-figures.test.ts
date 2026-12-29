import { describe, expect, test } from "bun:test";
import * as THREE from "three";
import { encodeCommand } from "../src/command-wire";
import { decodeSnapshot, type ZoneSnapshot } from "../src/replication";
import { wasm } from "../src/wasm";
import { sandboxHost } from "../src/world/sandbox";
import { SandboxPlayback } from "../src/world/sandbox-playback";
import { StickFigures } from "../src/world/stick-figures";
import { carryingUnits, playerRequest, playerView, stickFigureFrames } from "./support/work/stick-figures";
import { viewer } from "./support/work/unit-pose";

/** The viewer's main-hand item in `projection`. */
const mainHand = (projection: Pick<ZoneSnapshot, "equipment">) => projection.equipment![0];

/** The centres of the item boxes `sticks` drew last. */
function itemCentres(sticks: StickFigures): THREE.Vector3[] {
  const mesh = sticks.root.children[3] as THREE.InstancedMesh;
  const matrix = new THREE.Matrix4();
  return Array.from({ length: mesh.count }, (_, index) => {
    mesh.getMatrixAt(index, matrix);
    return new THREE.Vector3().setFromMatrixPosition(matrix);
  });
}

describe("stick figures carry what the zone and the full model carry (#1839)", () => {
  test("a replay shows the hands of the replayed tick, not the current loadout", () => {
    const zone = wasm.LocalZone.forScenario("sandbox-spar", 0n);
    let json: string;
    let before: number | null;
    const player = zone.scenarioPlayer!;
    try {
      for (let tick = 0; tick < 20; tick += 1) { zone.tick(); }
      before = mainHand(decodeSnapshot(zone.projection(player)));
      const slot = decodeSnapshot(zone.projection(player)).inventory!.findIndex((stack) => stack?.itemId === 2);
      expect(zone.submit(player, 1, encodeCommand({ kind: "equip-item", bagSlot: slot }))).toBe(true);
      for (let tick = 0; tick < 20; tick += 1) { zone.tick(); }
      expect(mainHand(decodeSnapshot(zone.projection(player)))).toBe(2);
      json = sandboxHost(zone)!.recording()!;
    } finally {
      zone.free();
    }
    expect(before).not.toBe(2);
    const playback = new SandboxPlayback(new wasm.SandboxReplay(json), json, () => 0);
    try {
      playback.seek(10);
      playback.advance(0);
      expect(mainHand(playback.latestProjection()!)).toBe(before);
      playback.seek(playback.end);
      playback.advance(0);
      expect(mainHand(playback.latestProjection()!)).toBe(2);
    } finally {
      playback.dispose();
    }
  }, 60_000);

  test("items ride where the posed figure carries them, drawn or sheathed, on the zone's body", () => {
    const units = carryingUnits();
    const sticks = new StickFigures();
    const carried = (player: number) => units.carried(`unit-player-${player}`);
    // An odd frame is drawn: the sword in the right hand. An even one sheathes it on the right hip.
    units.update([playerRequest(0, 1)], viewer);
    const drawn = units.carried("unit-player-1")!;
    expect(drawn.items.map((item) => item.item).sort()).toEqual(["quiver", "shield", "sword"]);
    const sword = (figure: typeof drawn) => figure.items.find((item) => item.item === "sword")!.matrix.clone();
    const inHand = new THREE.Vector3().setFromMatrixPosition(sword(drawn));
    units.update([playerRequest(0, 2)], viewer);
    const sheathed = units.carried("unit-player-1")!;
    // Sheathing shows the chore bucket too (unit-pose's placements) and moves the sword off the hand.
    expect(sheathed.items.map((item) => item.item).sort()).toEqual(["bucket", "quiver", "shield", "sword"]);
    expect(new THREE.Vector3().setFromMatrixPosition(sword(sheathed)).distanceTo(inHand)).toBeGreaterThan(0.05);
    // Drawn on the zone's body: the presenter's figure stood 1 m away and turned, the boxes stand on the capsules.
    units.update([{ ...playerRequest(0, 10), feet: [3, 0, 4], yaw: 1 }], viewer);
    sticks.update(playerView(1), 1, carried);
    const centres = itemCentres(sticks);
    expect(centres).toHaveLength(units.carried("unit-player-1")!.items.length);
    for (const centre of centres) { expect(Math.hypot(centre.x, centre.z)).toBeLessThan(1.5); }
  });

  test("a player without a dressed figure draws no item, only its capsules and the strike trace", () => {
    const sticks = new StickFigures();
    sticks.update(playerView(1), 1);
    // Ten capsules (a rod and two balls each), the facing arrow and the strike trace's rod.
    expect(sticks.drawn).toEqual({ instances: 10 * 3 + 1 + 1, items: 0 });
  });

  test("a stick-figure frame measures no item and draws linearly in its players (stick-figure-frame)", () => {
    for (const players of [1, 8, 32]) {
      const work = stickFigureFrames(players, 6);
      expect(work.measured).toBe(0);
      expect(work.items).toBeLessThanOrEqual(4 * players);
      expect(work.instances).toBeLessThanOrEqual(35 * players + 1);
    }
  });
});
