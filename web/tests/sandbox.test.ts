import { describe, expect, test } from "bun:test";
import { wasm } from "../src/wasm";
import { decodeSnapshot } from "../src/replication";
import {
  describeOpponent, describePartner, MAX_OPPONENTS, sandboxHost, withOpponent, withoutOpponent,
  type SandboxFight, type SandboxTemplate,
} from "../src/world/sandbox";

const boar = (count: number) => ({ template: 7, level: 3, count, distance: 800, bearing: -20 });

describe("combat sandbox fights (#1783)", () => {
  test("groups are added up to the creature cap and removed by index", () => {
    const empty: SandboxFight = { opponents: [], partner: null };
    const one = withOpponent(empty, boar(3));
    expect(typeof one).not.toBe("string");
    const fight = one as SandboxFight;
    expect(withOpponent(fight, boar(MAX_OPPONENTS))).toContain("at most");
    expect(withoutOpponent(fight, 0).opponents).toEqual([]);
    const templates = new Map<number, SandboxTemplate>([[7, { id: 7, name: "Young Boar", levels: [1, 10] }]]);
    expect(describeOpponent(boar(3), templates)).toBe("3 × Young Boar (level 3) at 8 m, 20° left");
    expect(describePartner({ className: "warden", level: 6, gear: "standard", behaviour: "spar", distance: 500, bearing: 0 }))
      .toBe("sparring Warden 6 (standard) at 5 m, ahead");
  });

  test("a sandbox review starts in the sandbox, and its fight is set and reset in the zone", () => {
    const zone = wasm.LocalZone.forScenario("sandbox-spar", 0n);
    try {
      const host = sandboxHost(zone)!;
      const state = host.state();
      expect(state.active).toBe(true);
      expect(state.fight.partner?.behaviour).toBe("spar");
      expect(state.partner).not.toBeNull();
      const player = zone.scenarioPlayer!;
      zone.tick();
      expect(decodeSnapshot(zone.projection(player)).zoneId).toBe(wasm.sandboxZoneId());
      const templates = JSON.parse(wasm.sandboxTemplates()) as SandboxTemplate[];
      const young = templates.find((template) => template.name === "Young Boar")!;
      host.setFight({ opponents: [{ ...boar(2), template: young.id }], partner: null });
      expect(host.state().fight.opponents).toHaveLength(1);
      expect(host.state().partner).toBeNull();
      // An opponent inside the floor's wall is refused, and the fight stays as it was.
      expect(() => host.setFight({ opponents: [{ ...boar(1), template: young.id, distance: 3_000, bearing: 180 }], partner: null })).toThrow();
      host.reset();
      expect(host.state().fight.opponents[0]?.count).toBe(2);
    } finally {
      zone.free();
    }
  });
});
