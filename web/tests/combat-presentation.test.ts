import { describe, expect, test } from "bun:test";
import { TICK_HZ, type EntityState, type ZoneEvent, type ZoneSnapshot } from "../src/replication";
import { decodeCatalog } from "../src/world/catalog";
import { abilitySlots, cancelCast, useAbilitySlot } from "../src/world/units/abilities";
import { CombatHud, FEEDBACK_MS } from "../src/world/units/combat-hud";
import { hudTexts } from "../src/world/units/hud-texts";
import { CLICK_SLOP_PIXELS, TOUCH_CLICK_SLOP_PIXELS, PointerClick, SecondaryClick, combatFocus, nextTabTarget } from "../src/world/units/targeting";
import { catalogJson } from "./support/catalog";
import { HEALTHY_VIEWER, NO_FLAGS, playerEntity, testSnapshot, pageView } from "./support/snapshots";

const catalog = decodeCatalog(JSON.stringify(catalogJson()));
const WOLF = { kind: "creature", id: 108 } as const;
/** The combat HUD's status line and one event's line, from the shared texts (#1278). */
const status = (snapshot: ZoneSnapshot) => hudTexts(pageView(snapshot)).status;
const line = (event: ZoneEvent, snapshot: ZoneSnapshot) => hudTexts(pageView({ ...snapshot, events: [event] })).feedback;

function creature(entityId: number, x: number, z: number, flags: Partial<EntityState["flags"]> = {}): EntityState {
  return {
    kind: "creature", entityId, appearance: 1, position: [x, 45, z], velocity: [0, 0, 0], facing: 0, level: 2,
    healthPercent: flags.dead ? 0 : 60, flags: { ...NO_FLAGS, hostile: true, attackable: !flags.dead, ...flags },
  };
}

function view(entities: EntityState[], viewer: Partial<ZoneSnapshot["viewer"]> = {}, events: ZoneEvent[] = []): ZoneSnapshot {
  return pageView(testSnapshot({
    zoneId: 1, tick: 5n, contentRevision: 3n, acknowledgedSequence: 1, viewerId: 7,
    entities: [playerEntity(7, [0, 90, 0]), ...entities], viewer: { ...HEALTHY_VIEWER, ...viewer }, events,
  }));
}

describe("content catalog", () => {
  test("decodes names by ID and refuses malformed exports", () => {
    expect(catalog.contentRevision).toBe(3n);
    expect(catalog.creatureTemplates.get(1)?.name).toBe("Timber Wolf");
    expect(catalog.creatureTemplates.get(2)?.behaviour).toBe("neutral");
    expect(catalog.npcs.get(6)?.role).toBe("guard");
    expect(catalog.areas.get(1)).toBe("Greyhaven Outpost");
    expect([...catalog.items.values()].slice(0, 2)).toEqual([
      { id: 1, name: "Torn Fur", maxStack: 20, slot: null, stats: { stamina: 0, strength: 0, agility: 0, intellect: 0 }, find: null, detail: "" },
      { id: 2, name: "Worn Dagger", maxStack: 1, slot: "mainHand", stats: { stamina: 0, strength: 2, agility: 2, intellect: 0 }, find: null, detail: "+2 Strength, +2 Agility" },
    ]);
    expect(catalog.quests.get(2)).toEqual({
      id: 2, name: "Pelts for the Tanner", text: "Bring me five wolf pelts.", giver: 2, ender: 2, prerequisite: 1,
      objectives: [{ kind: "collect", target: 10, source: 1, count: 5 }], experience: 200, copper: 15, choices: [9, 2],
      requires: [], decision: [],
    });
    expect(catalog.quests.get(1)?.objectives).toEqual([{ kind: "kill", target: 1, count: 6 }]);
    expect([...catalog.vendors.values()]).toEqual([{ npc: 3, offers: [{ item: 2, price: 9, materials: [], text: "Worn Dagger · 9 copper (+2 Strength, +2 Agility)" }] }]);
    expect(catalog.equipmentSlots[5]).toBe("Feet");
    expect(catalog.attributeNames).toEqual(["Stamina", "Strength", "Agility", "Intellect"]);
    const broken = (mutate: (json: Record<string, unknown>) => void) => {
      const json = catalogJson();
      mutate(json);
      return () => decodeCatalog(JSON.stringify(json));
    };
    expect(broken((json) => { json.format = "other"; })).toThrow("unsupported format");
    expect(broken((json) => { json.extra = true; })).toThrow("exactly");
    expect(broken((json) => { (json.npcs as Record<string, unknown>[])[0]!.role = "wizard"; })).toThrow("role");
    expect(broken((json) => {
      const templates = json.creatureTemplates as Record<string, unknown>[];
      templates[1]!.id = 1;
    })).toThrow("unique");
    expect(broken((json) => { (json.creatureTemplates as Record<string, unknown>[])[0]!.halfExtents = [40, 45]; })).toThrow("three");
    expect(broken((json) => { (json.items as Record<string, unknown>[])[1]!.slot = "ring"; })).toThrow("slot");
    expect(broken((json) => { (json.items as Record<string, unknown>[])[1]!.stats = { stamina: 0 }; })).toThrow("stats");
    expect(broken((json) => {
      (json.items as Record<string, unknown>[])[1]!.stats = { stamina: 256, strength: 0, agility: 0, intellect: 0 };
    })).toThrow("stamina");
    expect(broken((json) => { (json.items as Record<string, unknown>[])[0]!.maxStack = 0; })).toThrow("stack limit");
    expect(broken((json) => { (json.items as Record<string, unknown>[])[1]!.id = 1; })).toThrow("unique");
    expect(broken((json) => { (json.items as Record<string, unknown>[])[0]!.id = 0; })).toThrow("item 0 id");
    const quests = (json: Record<string, unknown>) => json.quests as Record<string, unknown>[];
    expect(broken((json) => { quests(json)[0]!.giver = 3; })).toThrow("quest giver");
    expect(broken((json) => { quests(json)[0]!.id = 0; })).toThrow("quest 0 id");
    expect(broken((json) => { quests(json)[1]!.id = 1; })).toThrow("unique");
    expect(broken((json) => { quests(json)[0]!.objectives = []; })).toThrow("needs an objective");
    expect(broken((json) => { quests(json)[0]!.objectives = [{ kind: "fish", target: 1, source: null, count: 1 }]; })).toThrow("kind");
    expect(broken((json) => { quests(json)[0]!.objectives = [{ kind: "kill", target: 1, source: 1, count: 1 }]; })).toThrow("source");
    expect(broken((json) => { quests(json)[1]!.objectives = [{ kind: "collect", target: 99, source: 1, count: 1 }]; })).toThrow("unknown item");
    expect(broken((json) => { quests(json)[1]!.choices = [99]; })).toThrow("unknown item");
    expect(broken((json) => { quests(json)[0]!.text = ""; })).toThrow("text");
    const vendors = (json: Record<string, unknown>) => json.vendors as { npc: number; offers: { item: number; price: number }[] }[];
    expect(broken((json) => { vendors(json)[0]!.npc = 6; })).toThrow("vendor npc");
    expect(broken((json) => { vendors(json)[0]!.offers = []; })).toThrow("at least one");
    expect(broken((json) => { vendors(json)[0]!.offers[0]!.item = 99; })).toThrow("unknown item");
    expect(broken((json) => { vendors(json)[0]!.offers[0]!.price = 0; })).toThrow("price");
    expect(() => decodeCatalog("{")).toThrow("not JSON");
  });

  test("takes as many quests as content defines, with inspect objectives (#1019)", () => {
    const json = catalogJson();
    const [first] = json.quests as Record<string, unknown>[];
    // Forty quests, past the 32 the catalog once capped, each after the one before.
    json.quests = Array.from({ length: 40 }, (_, index) => ({
      ...first, id: index + 1, prerequisite: index === 0 ? null : index,
      objectives: [{ kind: "inspect", target: index + 1, source: null, count: 1 }],
    }));
    const decoded = decodeCatalog(JSON.stringify(json));
    expect(decoded.quests.size).toBe(40);
    expect(decoded.quests.get(40)?.prerequisite).toBe(39);
    expect(decoded.quests.get(33)?.objectives).toEqual([{ kind: "inspect", target: 33, count: 1 }]);
  });

  test("decodes the NPC actions and environmental credits of #1019 and checks what they name", () => {
    const json = catalogJson();
    const quests = json.quests as Record<string, unknown>[];
    quests[0]!.objectives = [
      { kind: "use_item", target: 10, source: 6, count: 1 },
      { kind: "escort", target: 6, source: 1, count: 1 },
      { kind: "crush", target: 1, source: null, count: 2 },
    ];
    quests[1]!.objectives = [
      { kind: "interview", target: 5, source: null, count: 1 },
      { kind: "defeat_with_loan", target: 1, source: null, count: 2 },
      { kind: "demolish", target: 1, source: null, count: 1 },
    ];
    const decoded = decodeCatalog(JSON.stringify(json));
    expect(decoded.quests.get(1)?.objectives).toEqual([
      { kind: "use_item", target: 10, source: 6, count: 1 },
      { kind: "escort", target: 6, source: 1, count: 1 },
      { kind: "crush", target: 1, count: 2 },
    ]);
    expect(decoded.quests.get(2)?.objectives.map((objective) => objective.kind)).toEqual([
      "interview", "defeat_with_loan", "demolish",
    ]);
    const broken = (objective: Record<string, unknown>) => {
      const copy = catalogJson();
      (copy.quests as Record<string, unknown>[])[0]!.objectives = [objective];
      return () => decodeCatalog(JSON.stringify(copy));
    };
    expect(broken({ kind: "use_item", target: 10, source: 99, count: 1 })).toThrow("unknown item or NPC");
    expect(broken({ kind: "escort", target: 6, source: 9, count: 1 })).toThrow("unknown NPC or area");
    expect(broken({ kind: "interview", target: 5, source: 1, count: 1 })).toThrow("has a source only");
  });

  test("takes delivery objectives: an NPC taking a load from a load source (#1077)", () => {
    const json = catalogJson();
    (json.quests as Record<string, unknown>[])[0]!.objectives = [{ kind: "deliver", target: 6, source: 1, count: 1 }];
    expect(decodeCatalog(JSON.stringify(json)).quests.get(1)?.objectives).toEqual([
      { kind: "deliver", target: 6, source: 1, count: 1 },
    ]);
    const broken = (objective: Record<string, unknown>) => {
      const copy = catalogJson();
      (copy.quests as Record<string, unknown>[])[0]!.objectives = [objective];
      return () => decodeCatalog(JSON.stringify(copy));
    };
    expect(broken({ kind: "deliver", target: 99, source: 1, count: 1 })).toThrow("unknown NPC");
    expect(broken({ kind: "deliver", target: 6, source: 0, count: 1 })).toThrow("load source");
  });
});

describe("ability input and HUD text", () => {
  const caster = (cast: ZoneSnapshot["viewer"]["cast"] = null) => view([], {
    classChoice: { classId: "warden", sex: "male" },
    resource: { kind: "rage", value: 20, max: 100 },
    cast,
  });

  test("slots 1–4 name the class abilities in catalog order; Escape cancels only a cast", () => {
    expect(abilitySlots(caster(), catalog).map((ability) => ability.id)).toEqual([1, 2]);
    expect(useAbilitySlot(2, caster(), catalog)).toEqual({ kind: "use-ability", ability: 2, target: null, facing: null });
    expect(useAbilitySlot(3, caster(), catalog)).toBeNull();
    expect(useAbilitySlot(1, view([]), catalog)).toBeNull();
    expect(cancelCast(caster())).toBeNull();
    expect(cancelCast(caster({ ability: 9, elapsed: 3, total: 60, channel: false }))).toEqual({ kind: "cancel-cast" });
  });

  test("the status line shows the resource and cast progress", () => {
    expect(status(caster({ ability: 9, elapsed: 3, total: 60, channel: false })))
      .toBe("Health 50/50 · Rage 20/100 · Level 1 · Casting Firebolt 3/60");
    const snapshot = caster();
    const bolt = { kind: "cast-started", source: WOLF, target: { kind: "player", id: 1 }, ability: 13, ticks: 45 } as const;
    expect(line(bolt, snapshot)).toBe("A creature begins Muck Bolt.");
    expect(line({ kind: "error", code: "not-ready", target: null }, snapshot)).toBe("That ability is not ready yet.");
  });
});

describe("targeting input", () => {
  test("camera focus requires a living projected opponent and never picks a replacement", () => {
    const first = creature(108, 100, 0);
    const second = creature(300, 200, 0);
    expect(combatFocus(pageView(view([first, second], { target: WOLF })))).toEqual(WOLF);
    expect(combatFocus(pageView(view([first, second], { target: { kind: "creature", id: 300 } })))).toEqual({ kind: "creature", id: 300 });
    expect(combatFocus(pageView(view([creature(108, 100, 0, { dead: true }), second], { target: WOLF })))).toBeNull();
    expect(combatFocus(pageView(view([second], { target: WOLF })))).toBeNull();
    expect(combatFocus(pageView(view([first], { target: WOLF, dead: true })))).toBeNull();
    expect(combatFocus(pageView(view([first], { target: { kind: "npc", id: 1 } })))).toBeNull();
  });
  test("Tab selects the nearest attackable creature, then cycles outward", () => {
    const entities = [
      creature(300, 900, 0),
      creature(108, 300, 400),
      creature(200, 100, 0, { dead: true }),
      { ...playerEntity(9, [50, 90, 0]) },
    ];
    expect(nextTabTarget(view(entities))).toEqual(WOLF);
    expect(nextTabTarget(view(entities, { target: WOLF }))).toEqual({ kind: "creature", id: 300 });
    expect(nextTabTarget(view(entities, { target: { kind: "creature", id: 300 } }))).toEqual(WOLF);
    expect(nextTabTarget(view([]))).toBeNull();
  });

  test("Tab includes arena opponents but excludes safe and dead players", () => {
    const opponent = { ...playerEntity(8, [50, 90, 0]), flags: { ...NO_FLAGS, hostile: true, attackable: true } };
    const safe = playerEntity(9, [1, 90, 0]);
    const dead = { ...opponent, entityId: 10, flags: { ...opponent.flags, dead: true } };
    expect(nextTabTarget(view([creature(108, 100, 0), opponent, safe, dead]))).toEqual({ kind: "player", id: 8 });
    expect(nextTabTarget(view([opponent, safe, dead], { target: { kind: "player", id: 8 } }))).toEqual({ kind: "player", id: 8 });
  });

  test("a right click (which selects, #517) is told apart from a right drag, a left click or a cancel", () => {
    const pointer = (type: string, button: number, clientX = 10, clientY = 10, pointerId = 1) =>
      ({ type, pointerId, button, clientX, clientY });
    const clicks = new SecondaryClick();
    clicks.down(pointer("pointerdown", 2));
    clicks.move(pointer("pointermove", 2, 10 + CLICK_SLOP_PIXELS, 10));
    expect(clicks.end(pointer("pointerup", 2, 10 + CLICK_SLOP_PIXELS, 10))).toBe(true);
    // The capture loss that follows the same release is not a second click.
    expect(clicks.end(pointer("lostpointercapture", 2))).toBe(false);

    clicks.down(pointer("pointerdown", 2));
    clicks.move(pointer("pointermove", 2, 11 + CLICK_SLOP_PIXELS, 10));
    expect(clicks.end(pointer("pointerup", 2))).toBe(false);

    clicks.down(pointer("pointerdown", 0));
    expect(clicks.end(pointer("pointerup", 0))).toBe(false);

    clicks.down(pointer("pointerdown", 2));
    expect(clicks.end(pointer("pointerup", 2, 10, 10, 2))).toBe(false);
    expect(clicks.end(pointer("pointercancel", 2))).toBe(false);
    expect(clicks.end(pointer("pointerup", 2))).toBe(false);

    clicks.down(pointer("pointerdown", 2));
    clicks.reset();
    expect(clicks.end(pointer("pointerup", 2))).toBe(false);
  });

  test("touch tap tolerates deliberate small movement but a touch drag does not click", () => {
    const clicks = new PointerClick(0);
    const pointer = (type: string, x: number) => ({
      type, pointerId: 1, button: 0, clientX: x, clientY: 20, pointerType: "touch",
    });
    clicks.down(pointer("pointerdown", 20));
    clicks.move(pointer("pointermove", 20 + TOUCH_CLICK_SLOP_PIXELS));
    expect(clicks.end(pointer("pointerup", 20 + TOUCH_CLICK_SLOP_PIXELS))).toBe(true);
    clicks.down(pointer("pointerdown", 20));
    clicks.move(pointer("pointermove", 21 + TOUCH_CLICK_SLOP_PIXELS));
    expect(clicks.end(pointer("pointerup", 20))).toBe(false);
    // A normal mouse still uses the smaller movement budget.
    clicks.down({ ...pointer("pointerdown", 20), pointerType: "mouse" });
    clicks.move(pointer("pointermove", 21 + CLICK_SLOP_PIXELS));
    expect(clicks.end(pointer("pointerup", 20))).toBe(false);
  });
});

describe("combat HUD text", () => {
  test("shows health, combat state and the target, or how to release", () => {
    const wolf = creature(108, 300, 400, { inCombat: true, targetsViewer: true });
    expect(status(view([wolf], { health: 38, inCombat: true, target: WOLF })))
      .toBe("Health 38/50 · Level 1 · In combat · Target: Timber Wolf (level 2, 60%)");
    expect(status(view([], { target: WOLF }))).toBe("Health 50/50 · Level 1 · Target: a creature (out of sight)");
    expect(status(view([], { health: 0, dead: true }))).toContain("Press R to release");
    // A Warden's movement-dependent melee stance (#155) follows the level.
    expect(status(view([], { stance: "charging" }))).toBe("Health 50/50 · Level 1 · Charging: +20% melee damage");
    // An open sword → Shield Bash follow-up (#157) is announced.
    expect(status(view([], { combo: "open" }))).toBe("Health 50/50 · Level 1 · Combo: Shield Bash now");
    expect(status(view([], { combo: "cleave-open" }))).toBe("Health 50/50 · Level 1 · Combo: cleave! Swing again or Shield Bash now");
    // Sword mastery (#915) shows once practised.
    expect(status(view([], { swordMastery: 1, swordPractice: 12, swordPracticeToNext: 80 }))).toBe("Health 50/50 · Level 1 · Sword mastery 1 (12/80)");
    expect(status(view([], { spearMastery: 1, spearPractice: 5, spearPracticeToNext: 80 }))).toBe("Health 50/50 · Level 1 · Spear mastery 1 (5/80)");
    // Spent breath (#274) shows while it refills or runs down, and drowning at zero.
    expect(status(view([], { breath: 15 * TICK_HZ }))).toBe("Health 50/50 · Level 1 · Breath 15 s");
    expect(status(view([], { breath: 0 }))).toBe("Health 50/50 · Level 1 · Drowning!");
    expect(hudTexts(pageView(view([], { target: { kind: "npc", id: 5 } }))).targetName).toBe("Brother Aldous");
    expect(hudTexts(pageView(view([], { target: { kind: "player", id: 7 } }))).targetName).toBe("you");
  });

  test("describes every event from the viewer's side", () => {
    const snapshot = view([creature(108, 300, 400)]);
    const self = { kind: "player", id: 7 } as const;
    const MINION = { kind: "minion", id: 1 } as const;
    const lines = ([
      { kind: "damage-dealt", source: self, target: WOLF, amount: 7, critical: true },
      { kind: "damage-taken", source: WOLF, target: self, amount: 3, critical: false },
      { kind: "miss", source: self, target: WOLF },
      { kind: "miss", source: WOLF, target: self },
      { kind: "evade", source: self, target: WOLF },
      { kind: "died", entity: WOLF, killer: self },
      { kind: "died", entity: self, killer: WOLF },
      { kind: "error", code: "out-of-range", target: WOLF },
      { kind: "error", code: "too-many-intents", target: null },
      // A summoner hears of its minion's blows and wounds, and of its root (#934).
      { kind: "damage-dealt", source: MINION, target: WOLF, amount: 9, critical: false },
      { kind: "damage-taken", source: WOLF, target: MINION, amount: 4, critical: false },
      { kind: "miss", source: MINION, target: WOLF },
      { kind: "aura-applied", source: self, target: WOLF, ability: 39, ticks: 360 },
      { kind: "aura-removed", source: self, target: WOLF, ability: 39 },
    ] satisfies ZoneEvent[]).map((event) => line(event, snapshot));
    expect(lines).toEqual([
      "You critically hit Timber Wolf for 7.",
      "Timber Wolf hits you for 3.",
      "You miss Timber Wolf.",
      "Timber Wolf misses you.",
      "Timber Wolf evades.",
      "Timber Wolf dies.",
      "You died.",
      "Out of range.",
      "Too many actions at once.",
      "Skeleton hits Timber Wolf for 9.",
      "Timber Wolf hits Skeleton for 4.",
      "Skeleton misses Timber Wolf.",
      "Timber Wolf is rooted by Entangling Roots.",
      "Timber Wolf breaks free of Entangling Roots.",
    ]);
  });
});

describe("combat HUD lines", () => {
  test("write the status every frame and show each tick's latest event until it fades", () => {
    const status = { textContent: "stale" as string | null };
    const feedback = { textContent: "stale" as string | null };
    const hud = new CombatHud(status, feedback);
    hud.reset();
    expect([status.textContent, feedback.textContent]).toEqual(["", ""]);

    const self = { kind: "player", id: 7 } as const;
    const hit: ZoneEvent = { kind: "damage-taken", source: WOLF, target: self, amount: 3, critical: false };
    const missed: ZoneEvent = { kind: "miss", source: self, target: WOLF };
    const tick = (value: bigint, events: ZoneEvent[], health = 50) =>
      ({ ...view([creature(108, 300, 400)], { health }, events), tick: value });
    hud.update(tick(5n, [missed, hit], 47), 1_000);
    expect(status.textContent).toBe("Health 47/50 · Level 1");
    expect(feedback.textContent).toBe("Timber Wolf hits you for 3.");
    // Frames that show the same tick again do not restart the fade.
    hud.update(tick(5n, [missed, hit], 47), 1_000 + FEEDBACK_MS - 1);
    expect(feedback.textContent).toBe("Timber Wolf hits you for 3.");
    hud.update(tick(6n, [], 47), 1_000 + FEEDBACK_MS);
    expect(feedback.textContent).toBe("");
    hud.update(tick(7n, [missed]), 5_000);
    expect([status.textContent, feedback.textContent]).toEqual(["Health 50/50 · Level 1", "You miss Timber Wolf."]);
    // A silent event after the blow (a wind-up; where a sword landed, #1817) keeps the blow's words (#1852).
    const contact: ZoneEvent = { kind: "strike-contact", source: WOLF, target: self, offset: [0, 1, 0], part: 0, yaw: 0, rise: 0 };
    hud.update(tick(8n, [hit, contact]), 6_000);
    expect(feedback.textContent).toBe("Timber Wolf hits you for 3.");
    // A frame that received two ticks keeps the first one's words when the newest has none (#1852).
    hud.update(tick(9n, [missed]), 7_000);
    hud.receive(tick(10n, [hit]), 7_100);
    hud.receive(tick(11n, []), 7_100);
    hud.update(tick(11n, []), 7_100);
    expect(feedback.textContent).toBe("Timber Wolf hits you for 3.");
  });
});
