import { describe, expect, test } from "bun:test";
import { TICK_HZ, type AuraState, type CastState, type ViewerState, type ZoneEvent, type ErrorCode, type ZoneSnapshot } from "../src/replication";
import type { AbilityRecord, type ContentCatalog } from "../src/world/catalog";
import { undescribedAbilities } from "../src/world/units/ability-presentation";
import { actionBar, sweepDegrees, tooltipText } from "../src/world/units/ability-state";
import { panelViews } from "../src/world/units/panel-views";
import { hudTexts } from "../src/world/units/hud-texts";
import { castBarView } from "../src/world/units/cast-bar";
import { CombatTextFeed, viewerInterrupted } from "../src/world/units/combat-text";
import { wasm } from "../src/wasm";
import { HEALTHY_VIEWER, NO_FLAGS, playerEntity, testSnapshot } from "./support/snapshots";

/** The Ranger's Piercing Shot (#291). */
const PIERCING_SHOT_ABILITY = 19;

/** Ticks of the 30 Hz rate these cases were written against, at `TICK_HZ`. */
const t = (ticks: number) => (ticks * TICK_HZ) / 30;
const ABILITIES: AbilityRecord[] = [
  { id: 1, name: "Heroic Strike", user: "warden", level: 1, cost: 15, castTicks: t(0), channel: false, cooldown: t(0), rangeLabel: "Melee range", aura: null },
  { id: 2, name: "Shield Bash", user: "warden", level: 2, cost: 10, castTicks: t(0), channel: false, cooldown: t(360), rangeLabel: "Melee range", aura: 6 },
  { id: 9, name: "Firebolt", user: "arcanist", level: 1, cost: 25, castTicks: t(60), channel: false, cooldown: t(0), rangeLabel: "30 m range", aura: null },
  { id: 10, name: "Frost Nova", user: "arcanist", level: 2, cost: 30, castTicks: t(0), channel: false, cooldown: t(600), rangeLabel: "Self", aura: 4 },
  { id: 11, name: "Arcane Barrier", user: "arcanist", level: 4, cost: 40, castTicks: t(0), channel: false, cooldown: t(900), rangeLabel: "Self", aura: 3 },
  { id: 12, name: "Blizzard", user: "arcanist", level: 6, cost: 80, castTicks: t(180), channel: true, cooldown: t(0), rangeLabel: "30 m range", aura: null },
];
const catalog: ContentCatalog = {
  items: new Map(), contentRevision: 6n,
  creatureTemplates: new Map(), npcs: new Map(), areas: new Map(),
  classes: new Map([[0, { id: 0, name: "warden", resource: "rage" }], [2, { id: 2, name: "arcanist", resource: "mana" }]]),
  abilities: new Map(ABILITIES.map((ability) => [ability.id, ability])),
};
const [strike, bash, firebolt, nova, barrier, blizzard] = ABILITIES as [AbilityRecord, AbilityRecord, AbilityRecord, AbilityRecord, AbilityRecord, AbilityRecord];

const wolf = { kind: "creature", id: 108 } as const;
const me = { kind: "player", id: 1 } as const;

function viewer(fields: Partial<ViewerState> = {}): ViewerState {
  return { ...HEALTHY_VIEWER, level: 4, classChoice: { classId: "arcanist", sex: "male" }, resource: { kind: "mana", value: 100, max: 176 }, target: wolf, ...fields };
}

function snapshot(fields: Partial<Parameters<typeof testSnapshot>[0]> = {}, self: Partial<ViewerState> = {}, wolfAt = 1_000, facing = 16_384) {
  return testSnapshot({
    zoneId: 1, tick: 5n, contentRevision: 6n, acknowledgedSequence: 1, viewerId: 1, viewer: viewer(self),
    entities: [{ ...playerEntity(1, [0, 90, 0]), facing }, { ...playerEntity(108, [wolfAt, 90, 0]), kind: "creature", flags: { ...NO_FLAGS, attackable: true } }],
    ...fields,
  });
}

describe("action bar", () => {
  test("the shared model fills the bar with the class kit and each slot's state", () => {
    const cast: CastState = { ability: 9, elapsed: t(10), total: t(60), channel: false };
    const cooling = snapshot({ cooldowns: [{ ability: 10, remaining: t(300) }] }, { globalCooldown: t(40), globalCooldownTotal: t(45), cast });
    const bar = actionBar(cooling);
    expect(bar.slice(0, 4).map((slot) => slot.ability)).toEqual([firebolt.id, nova.id, barrier.id, blizzard.id]);
    expect(bar[0]).toMatchObject({ learned: true, casting: true, outOfRange: false, cooldown: { kind: "gcd", remaining: t(40), total: t(45) } });
    expect(bar[1]?.cooldown).toEqual({ kind: "cooldown", remaining: t(300), total: t(600), seconds: 10 });
    expect(bar[3]).toMatchObject({ learned: false, unlockLevel: 6, cooldown: { kind: "gcd" } });
    expect(actionBar(snapshot({}, {}, 3_001))[0]?.outOfRange).toBe(true);
    // Facing away, the zone would aim elsewhere: the selection says nothing about range (#884).
    expect(actionBar(snapshot({}, {}, 3_001, 0))[0]?.outOfRange).toBe(false);
    expect(actionBar(snapshot({}, { classChoice: null }))).toEqual([]);
  });
});

describe("sweep and labels", () => {
  test("the sweep covers a full turn at the start and shrinks to nothing", () => {
    expect(sweepDegrees(600, 600)).toBe(360);
    expect(sweepDegrees(300, 600)).toBe(180);
    expect(sweepDegrees(150, 600)).toBe(90);
    expect(sweepDegrees(0, 600)).toBe(0);
    expect(sweepDegrees(10, 0)).toBe(0);
    expect(sweepDegrees(900, 600)).toBe(360);
  });
});

describe("tooltips", () => {
  test("a cast with a cost and range", () => {
    const tip = tooltipText(firebolt, catalog, null);
    expect(tip.title).toBe("Firebolt");
    expect(tip.lines).toEqual(["25 Mana", "30 m range", "2 sec cast"]);
    expect(tip.description.length).toBeGreaterThan(10);
    expect(tip.note).toBeNull();
  });

  test("an instant melee ability with a cooldown", () => {
    expect(tooltipText(bash, catalog, null).lines).toEqual(["10 Rage", "Melee range", "Instant", "12 sec cooldown"]);
    expect(tooltipText(strike, catalog, null).lines).toEqual(["15 Rage", "Melee range", "Instant"]);
  });

  test("a channel and a self-centred ability", () => {
    expect(tooltipText(blizzard, catalog, null).lines).toEqual(["80 Mana", "30 m range", "6 sec channel"]);
    expect(tooltipText(nova, catalog, null).lines).toEqual(["30 Mana", "Self", "Instant", "20 sec cooldown"]);
  });

  test("an unlearned ability names its unlock level", () => {
    const slot = actionBar(snapshot())[3]!;
    expect(tooltipText(blizzard, catalog, slot)).toMatchObject({ availability: "Unlocks at level 6", note: null });
  });

  // The shared availability line (#1647) follows each new projection.
  test("the availability line counts a cooldown down to ready", () => {
    const line = (remaining: number) => tooltipText(nova, catalog, actionBar(snapshot({ cooldowns: remaining > 0 ? [{ ability: nova.id, remaining }] : [] }))[1]!).availability;
    expect(line(3 * TICK_HZ)).toBe("Ready in 3 seconds");
    expect(line(1)).toBe("Ready in 1 second");
    expect(line(0)).toBeNull();
  });

  test("the availability line names a short resource until it recovers", () => {
    const line = (value: number) => tooltipText(firebolt, catalog, actionBar(snapshot({}, { resource: { kind: "mana", value, max: 176 } }))[0]!).availability;
    expect(line(firebolt.cost - 1)).toBe("Not enough Mana");
    expect(line(firebolt.cost)).toBeNull();
  });

  test("the availability line follows the target into range", () => {
    const line = (wolfAt: number) => tooltipText(firebolt, catalog, actionBar(snapshot({}, {}, wolfAt))[0]!).availability;
    expect(line(3_001)).toBe("Target out of range");
    expect(line(1_000)).toBeNull();
    // Without a selection the line says nothing about targets: the ability may aim forward.
    expect(tooltipText(firebolt, catalog, actionBar(snapshot({}, { target: null }, 3_001))[0]!).availability).toBeNull();
  });

  test("every catalog ability has presentation facts", () => {
    expect(undescribedAbilities(catalog)).toEqual([]);
  });
});

describe("auras", () => {
  const aura = (ability: number, kind: AuraState["kind"], remaining: number, amount = 0): AuraState => ({ ability, kind, remaining, amount });

  // The order, polarity and wording are `mmorpg-client-model`'s `hud::aura_rows` (#1280), tested there; the page reads
  // them through the projection's panel views.
  test("the panel views split the viewer's and the target's auras into ordered, worded rows", () => {
    const views = panelViews(snapshot({
      auras: [aura(10, "root", 100), aura(11, "absorb", t(600), 60), aura(3, "heal-over-time", 200, 30)],
      targetDetail: { cast: null, auras: [aura(2, "snare", t(30), 50)] },
    }));
    expect(views.playerAuras.buffs.map((row) => row.ability)).toEqual([11, 3]);
    expect(views.playerAuras.buffs[0]).toEqual({ ability: 11, polarity: "buff", label: "Arcane Barrier: Absorbs 60 damage (20s)", timer: "20s" });
    expect(views.playerAuras.debuffs.map((row) => row.ability)).toEqual([10]);
    expect(views.targetAuras.debuffs[0]?.label).toBe("Shield Bash: Slowed by 50% (1s)");
  });
});

describe("cast bars", () => {
  test("a cast fills as it runs", () => {
    expect(castBarView({ ability: 9, elapsed: t(15), total: t(60), channel: false }, catalog)).toEqual({ name: "Firebolt", fill: 0.25, remaining: "1.5", channel: false });
  });

  test("a channel drains backwards", () => {
    expect(castBarView({ ability: 12, elapsed: t(45), total: t(180), channel: true }, catalog)).toEqual({ name: "Blizzard", fill: 0.75, remaining: "4.5", channel: true });
    expect(castBarView({ ability: 12, elapsed: t(0), total: t(180), channel: true }, catalog).fill).toBe(1);
  });
});

describe("combat text", () => {
  const dealt = (amount: number, critical = false): ZoneEvent => ({ kind: "damage-dealt", source: me, target: wolf, amount, critical });

  test("heals are green, absorbs say Absorb and interrupts are named", () => {
    const events: ZoneEvent[] = [
      { kind: "healed", source: me, target: me, ability: 3, amount: 9 },
      { kind: "absorbed", source: wolf, target: me, amount: 4 },
      { kind: "interrupted", source: wolf, target: me, ability: 9 },
      { kind: "interrupted", source: me, target: wolf, ability: 13 },
    ];
    expect(wasm.combatTexts(snapshot({ events }))).toEqual([
      { kind: "heal", text: "+9" }, { kind: "absorb", text: "Absorb" },
      { kind: "interrupt", text: "Interrupted" }, { kind: "interrupt", text: "Interrupt" },
    ]);
    expect(viewerInterrupted(snapshot({ events }))).toBe(true);
    // A target bandaging itself shows its heal; a creature that is not the target does not.
    const bandage: ZoneEvent = { kind: "healed", source: wolf, target: wolf, ability: 14, amount: 6 };
    expect(wasm.combatTexts(snapshot({ events: [bandage] }))).toEqual([{ kind: "heal", text: "+6" }]);
    expect(wasm.combatTexts(snapshot({ events: [bandage] }, { target: null }))).toEqual([]);
    expect(viewerInterrupted(snapshot({ events: events.slice(0, 2) }))).toBe(false);
  });

  test("damage over time and channel pulses are periodic; swings and spells are not", () => {
    const dot: AuraState = { ability: 6, kind: "damage-over-time", remaining: 300, amount: 30 };
    const used: ZoneEvent = { kind: "ability-used", source: me, target: wolf, ability: 9 };
    expect(wasm.combatTexts(snapshot({ events: [dealt(7)], targetDetail: { cast: null, auras: [dot] } }))).toEqual([{ kind: "periodic", text: "7" }]);
    expect(wasm.combatTexts(snapshot({ events: [used, dealt(12)], targetDetail: { cast: null, auras: [dot] } }))).toEqual([{ kind: "damage", text: "12" }]);
    // The viewer's own swing (#517) this tick makes the damage ordinary.
    const swung: ZoneEvent = { kind: "attack-performed", source: me, target: wolf };
    expect(wasm.combatTexts(snapshot({ events: [swung, dealt(7)], targetDetail: { cast: null, auras: [dot] } }))).toEqual([{ kind: "damage", text: "7" }]);
    const channel: CastState = { ability: 12, elapsed: 30, total: 180, channel: true };
    expect(wasm.combatTexts(snapshot({ events: [dealt(5)] }, { cast: channel }))).toEqual([{ kind: "periodic", text: "5" }]);
    // Events carry no provenance: a swing (even a whiff) during a channel is ambiguous.
    expect(wasm.combatTexts(snapshot({ events: [dealt(5), { kind: "attack-performed", source: me, target: null }] }, { cast: channel })))
      .toEqual([{ kind: "damage", text: "5" }]);
    expect(wasm.combatTexts(snapshot({ events: [dealt(20, true)] }))).toEqual([{ kind: "critical", text: "20!" }]);
  });

  test("damage taken and misses", () => {
    const events: ZoneEvent[] = [
      { kind: "damage-taken", source: wolf, target: me, amount: 6, critical: false },
      { kind: "miss", source: me, target: wolf },
      { kind: "miss", source: wolf, target: me },
    ];
    expect(wasm.combatTexts(snapshot({ events }))).toEqual([{ kind: "taken", text: "-6" }, { kind: "miss", text: "Miss" }]);
  });

  test("a Piercing Shot through two units floats Pierce ×2 once, until the viewer's next attack (#932)", () => {
    const loosed: ZoneEvent = { kind: "ability-used", source: me, target: null, ability: PIERCING_SHOT_ABILITY };
    const feed = new CombatTextFeed();
    const pierces = (tick: bigint, events: ZoneEvent[]) =>
      feed.observe(snapshot({ tick, events })).filter((text) => text.text.startsWith("Pierce"));
    expect(pierces(10n, [loosed])).toEqual([]);
    expect(pierces(13n, [dealt(20)])).toEqual([]);
    expect(pierces(16n, [dealt(14)])).toEqual([{ kind: "cleave", text: "Pierce ×2" }]);
    expect(pierces(16n, [dealt(14)])).toEqual([], "a tick is taken once");
    // The viewer's next swing or ability ends the count.
    expect(pierces(19n, [{ kind: "attack-performed", source: me, target: wolf }, dealt(5)])).toEqual([]);
    feed.free();
  });
});

describe("error messages", () => {
  // The shared refusal line (#1278) the combat HUD shows for an error event.
  const errorText = (code: ErrorCode, view: ZoneSnapshot) => hudTexts({ ...view, events: [{ kind: "error", code, target: null }] }).feedback;
  const codes = [
    "no-target", "out-of-range", "target-dead", "not-attackable", "you-are-dead", "not-dead", "invalid-target", "too-many-intents",
    "invalid-inventory-move", "inventory-full", "invalid-loot", "not-loot-owner", "empty-loot", "money-overflow",
    "no-class", "not-learned", "not-ready", "not-enough-resource", "stunned", "already-casting", "invalid-class",
  ] as const;

  test("every code reads as a sentence", () => {
    for (const code of codes) {
      expect(errorText(code, snapshot())).toMatch(/^[A-Z].*[.]$/);
    }
  });

  test("hands without a fight weapon are told so under the fresh rules (#1908)", () => {
    expect(errorText("no-fight-weapon", snapshot())).toBe("You hold nothing you can fight with. Equip a weapon that has moves.");
  });

  test("a reset on its cooldown says how long is left (#1588)", () => {
    expect(errorText("reset-not-ready", snapshot({}, { resetCooldown: 83 * 60 }))).toBe("Reset Character is ready again in 1:23.");
  });

  test("a resource shortage names the class resource", () => {
    expect(errorText("not-enough-resource", snapshot())).toBe("Not enough mana.");
    expect(errorText("not-enough-resource", snapshot({}, { resource: { kind: "rage", value: 0, max: 100 } }))).toBe("Not enough rage.");
    expect(errorText("not-enough-resource", snapshot({}, { resource: null }))).toBe("Not enough resource.");
  });
});
