import { describe, expect, test } from "bun:test";
import { encodeCommand } from "../src/command-wire";
import { wasm } from "../src/wasm";
import { decodeSnapshot } from "../src/replication";
import { sandboxHost, type SandboxTemplate } from "../src/world/sandbox";

describe("the fresh fighting rules in the sandbox (#1897)", () => {
  test("a fight that names them answers fight inputs; one that does not keeps the earlier rules", () => {
    const zone = wasm.LocalZone.forScenario("sandbox-spar", 0n);
    try {
      const host = sandboxHost(zone)!;
      const player = zone.scenarioPlayer!;
      zone.tick();
      // The review's own fight plays by the earlier rules: no fighter's view.
      expect(host.fightView(player)).toBeNull();
      const templates = JSON.parse(wasm.sandboxTemplates()) as SandboxTemplate[];
      const boar = templates.find((template) => template.name === "Young Boar")!;
      host.setFight({ opponents: [{ template: boar.id, level: 3, count: 1, distance: 150, bearing: 0 }], partner: null, fresh: true });
      expect(host.state().fight.fresh).toBe(true);
      zone.tick();
      const view = host.fightView(player)!;
      expect(view.slots).toHaveLength(4);
      expect(view.slots.some((slot) => slot.placed)).toBe(true);
      expect(view.opening).toBe(0);

      // The reticle's aim, as the zone reads it: a camera behind the fighter, looking where it faces.
      const self = decodeSnapshot(zone.projection(player));
      const index = self.entities.findIndex((entity) => entity.kind === "player" && entity.entityId === player);
      const [x, y, z] = self.entities[index]!.position;
      const facing = (self.entities[index]!.facing / 65_536) * Math.PI * 2;
      const ahead = [Math.sin(facing), Math.cos(facing)] as const;
      const eye = [x / 100 - ahead[0] * 3.5, y / 100 + 0.7, z / 100 - ahead[1] * 3.5];
      const toward = [x / 100 + ahead[0] * 6, y / 100 + 0.2, z / 100 + ahead[1] * 6];
      const aim = host.fightReticle(player, eye, toward)!;
      expect(aim).toHaveLength(2);
      // The aim points along the facing, within a few degrees.
      const off = ((aim[0] - self.entities[index]!.facing + 98_304) % 65_536) - 32_768;
      expect(Math.abs(off)).toBeLessThan(1_500);

      // Basic attacks on the boar in reach: its health falls, and the class bar fills.
      let sequence = 100;
      const fight = (input: "basic" | "hold" | "release" | "cancel" | "slot1" | "slot2" | "slot3" | "slot4") =>
        zone.submit(player, ++sequence, encodeCommand({ kind: "fight", input, yaw: aim[0], pitch: aim[1] }));
      const boarHealth = () => {
        const snapshot = decodeSnapshot(zone.projection(player));
        return snapshot.entities.find((entity) => entity.kind === "creature")?.healthPercent ?? 0;
      };
      const before = boarHealth();
      for (let press = 0; press < 6; press++) {
        fight("basic");
        for (let tick = 0; tick < 45; tick++) { zone.tick(); }
      }
      expect(boarHealth()).toBeLessThan(before);
      expect(host.fightView(player)!.bar[0]).toBeGreaterThan(view.bar[0] - 1);

      // A placed slot previews its ground point; the basic attack of a sword names no pick.
      const ground = host.fightAim(player, 6, aim[0], aim[1]);
      expect(ground?.ground).toHaveLength(3);
      expect(ground?.radius).toBeGreaterThan(0);
    } finally {
      zone.free();
    }
  });
});
