import { describe, expect, test } from "bun:test";
import { wasm } from "../src/wasm";
import { decodeSnapshot } from "../src/replication";
import {
  botOverrides, describeOpponent, describePartner, describeSkill, MAX_OPPONENTS, sandboxBotCommands, sandboxHost, withOpponent,
  withoutOpponent, type SandboxFight, type SandboxTemplate,
} from "../src/world/sandbox";
import { fightToSet, withHand, withKit } from "../src/world/sandbox-panel";

const boar = (count: number) => ({ template: 7, level: 3, count, distance: 800, bearing: -20 });

describe("combat sandbox fights (#1783)", () => {
  test("the new class scenarios start with their own four slots and sampled foes", () => {
    for (const [name, first] of Object.entries({
      cleric: "Smite", druid: "Wrath", necromancer: "Shadow Bolt", rogue: "Gouge",
    })) {
      const zone = wasm.LocalZone.forScenario(`fresh-${name}`, 0n);
      try {
        zone.tick();
        const host = sandboxHost(zone)!;
        const slots = host.fightView(zone.scenarioPlayer!)!.slots;
        expect(slots).toHaveLength(4);
        expect(slots[0]!.name).toBe(first);
        expect(zone.fightSkeletons()!.foes.some(foe => foe.foe === "wolf" && foe.pose)).toBe(true);
      } finally {
        zone.free();
      }
    }
  }, 60_000);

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
      const entered = decodeSnapshot(zone.projection(player));
      expect(entered.zoneId).toBe(wasm.sandboxZoneId());
      // Combat-ready from the start (#1838): weapon drawn, not in combat.
      expect(entered.viewer.weaponDrawn).toBe(true);
      expect(entered.viewer.inCombat).toBe(false);
      const drawn = () => decodeSnapshot(zone.projection(player)).viewer.weaponDrawn;
      const templates = JSON.parse(wasm.sandboxTemplates()) as SandboxTemplate[];
      const young = templates.find((template) => template.name === "Young Boar")!;
      host.setFight({ opponents: [{ ...boar(2), template: young.id }], partner: null });
      expect(host.state().fight.opponents).toHaveLength(1);
      expect(host.state().partner).toBeNull();
      expect(drawn()).toBe(true);
      // An opponent inside the floor's wall is refused, and the fight stays as it was.
      expect(() => host.setFight({ opponents: [{ ...boar(1), template: young.id, distance: 3_000, bearing: 180 }], partner: null })).toThrow();
      host.reset();
      expect(host.state().fight.opponents[0]?.count).toBe(2);
      expect(drawn()).toBe(true);
    } finally {
      zone.free();
    }
  });
});

describe("sandbox bots under the fresh rules (#1906)", () => {
  test("a partner's items and skill are described, the fight keeps its fighters' items, and only a fresh fight keeps its bots", () => {
    const partner = {
      className: "ranger", level: 6, gear: "standard" as const, mainHand: 63, offHand: 0, skill: "expert", behaviour: "spar" as const,
      distance: 800, bearing: 0,
    };
    const items = new Map([[63, "Worn Shortbow"], [66, "Worn Buckler"]]);
    expect(describePartner(partner, items))
      .toBe("sparring Ranger 6 (standard, holding Worn Shortbow with nothing in the off hand) at 8 m, ahead, fighting as an expert");
    expect(describePartner({ ...partner, mainHand: undefined, offHand: 66, skill: undefined }, items))
      .toBe("sparring Ranger 6 (standard, with Worn Buckler) at 8 m, ahead");
    expect(describeSkill("novice")).toBe("a novice");
    expect(describeSkill({ reactMs: 300, aimTenths: 40, dodgePercent: 50, thinkMs: 200, witsPercent: 70 })).toBe("a custom bot");
    const fresh: SandboxFight = { opponents: [], partner, fresh: true, mainHand: 62, offHand: 66, bot: "average" };
    // A fresh fight is set as it is: its items and its bots stay.
    expect(fightToSet(fresh)).toEqual(fresh);
    // A fight by the earlier rules keeps the items in its fighters' hands and has no bots.
    const { skill: _skill, ...plain } = partner;
    expect(fightToSet({ ...fresh, fresh: false })).toEqual({ opponents: [], partner: plain, fresh: false, mainHand: 62, offHand: 66 });
  });

  test("the picker sets the items in the trainee's hands: a kit, one hand, or what it entered with (#1908)", () => {
    const fight: SandboxFight = { opponents: [], partner: null, fresh: true };
    // A kit names both hands: its weapon, and its shield or an empty off hand.
    expect(withKit(fight, { mainHand: 62, offHand: 66 })).toEqual({ ...fight, mainHand: 62, offHand: 66 });
    expect(withKit({ ...fight, mainHand: 62, offHand: 66 }, { mainHand: 64, offHand: 0 })).toEqual({ ...fight, mainHand: 64, offHand: 0 });
    // One hand at a time; "" gives back what the trainee entered with.
    expect(withHand(fight, "mainHand", "64")).toEqual({ ...fight, mainHand: 64 });
    expect(withHand({ ...fight, mainHand: 64 }, "offHand", "0")).toEqual({ ...fight, mainHand: 64, offHand: 0 });
    expect(withHand({ ...fight, mainHand: 64, offHand: 66 }, "mainHand", "")).toEqual({ ...fight, offHand: 66 });
    // A weapon that takes both hands lets a named shield go; an empty off hand stays named.
    expect(withHand({ ...fight, mainHand: 62, offHand: 66 }, "mainHand", "68", [68, 69])).toEqual({ ...fight, mainHand: 68 });
    expect(withHand({ ...fight, mainHand: 62, offHand: 0 }, "mainHand", "68", [68, 69])).toEqual({ ...fight, mainHand: 68, offHand: 0 });
  });

  test("the player's movement and fighting are dropped while a bot plays the trainee", () => {
    const playing = { sandboxBotPlays: () => true };
    expect(botOverrides(playing, { kind: "move" })).toBe(true);
    expect(botOverrides(playing, { kind: "fight" })).toBe(true);
    expect(botOverrides(playing, { kind: "roll" })).toBe(true);
    expect(botOverrides(playing, { kind: "training" })).toBe(false);
    expect(botOverrides({ sandboxBotPlays: () => false }, { kind: "move" })).toBe(false);
    expect(botOverrides(null, { kind: "move" })).toBe(false);
    // The bot's commands arrive each behind a byte of its length.
    expect(sandboxBotCommands({ sandboxBotCommands: () => Uint8Array.of(2, 7, 8, 1, 9) })).toEqual([Uint8Array.of(7, 8), Uint8Array.of(9)]);
    expect(sandboxBotCommands({})).toEqual([]);
  });

  test("two bots fight in the zone: the page passes the trainee's bot's commands on until one is down", () => {
    expect(JSON.parse(wasm.sandboxBotSkills())).toEqual(["novice", "average", "expert"]);
    const zone = wasm.LocalZone.forScenario("fresh-warden", 5n);
    try {
      const host = sandboxHost(zone)!;
      const player = zone.scenarioPlayer!;
      expect(zone.sandboxBotPlays()).toBe(false);
      expect(sandboxBotCommands(zone)).toEqual([]);
      // The trainee keeps its starter sword and buckler; the partner holds the pair of Worn Hand Axes (item 69).
      host.setFight({
        opponents: [], fresh: true, bot: "expert",
        partner: { className: "warden", level: 6, gear: "standard", mainHand: 69, skill: "novice", behaviour: "spar", distance: 800, bearing: 0 },
      });
      expect(zone.sandboxBotPlays()).toBe(true);
      const partner = host.state().partner!;
      const weapons = wasm.fightWeapons().weapons.map((weapon) => weapon.name);
      expect(weapons[host.fightView(partner)!.weapon!]).toBe("axes");
      expect(weapons[host.fightView(player)!.weapon!]).toBe("sword");
      let sequence = decodeSnapshot(zone.projection(player)).acknowledgedSequence;
      const health = () => {
        const view = decodeSnapshot(zone.projection(player));
        const other = view.entities.find((unit) => unit.kind === "player" && unit.entityId === partner);
        return {
          own: view.viewer.health, dead: view.viewer.dead, partner: other?.healthPercent ?? 0, partnerDead: other?.flags.dead ?? true,
        };
      };
      const start = health();
      let now = start;
      let ticks = 0;
      while (!now.dead && !now.partnerDead && ticks < 90 * 60) {
        for (const command of sandboxBotCommands(zone)) {
          sequence += 1;
          expect(zone.submit(player, sequence, command)).toBe(true);
        }
        zone.tick();
        ticks += 1;
        if (ticks % 30 === 0) { now = health(); }
      }
      now = health();
      expect(now.dead || now.partnerDead).toBe(true);
      // Both landed blows: neither is at the health it started with.
      expect(now.own).toBeLessThan(start.own);
      expect(now.partner).toBeLessThan(start.partner);
    } finally {
      zone.free();
    }
  });
});
