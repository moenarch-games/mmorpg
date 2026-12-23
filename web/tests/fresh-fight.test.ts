import { describe, expect, test } from "bun:test";
import { encodeCommand, type WorldCommand } from "../src/command-wire";
import type { FightSkeleton } from "../src/generated/mmorpg-wasm/mmorpg_wasm.js";
import { wasm } from "../src/wasm";
import { decodeSnapshot, ingestedProjection, ProjectionDecoder } from "../src/replication";
import { earlierFightCommand } from "../src/world/fresh-fight";
import { OwnBodyPrediction } from "../src/world/own-body-prediction";
import { FreshFighters } from "../src/world/fresh-fighters";
import { sandboxHost, type SandboxFightItems, type SandboxTemplate } from "../src/world/sandbox";
import { swordDuel, withHand, withKit } from "../src/world/sandbox-panel";
import { SandboxPlayback } from "../src/world/sandbox-playback";
import { StickFigures } from "../src/world/stick-figures";
import { SharedUnits } from "../src/world/unit-presenter";
import { interpolated } from "../src/world/world-source";
import { freshFighterFrames } from "./support/work/fresh-fighters";
import { playerView } from "./support/work/stick-figures";

type FightInput = Extract<WorldCommand, { kind: "fight" }>["input"];
type Zone = InstanceType<typeof wasm.LocalZone>;

/** The reticle's aim as the zone reads it: a camera behind `player`, looking where it faces. */
function aimAhead(zone: Zone, player: number): [number, number] {
  const self = decodeSnapshot(zone.projection(player));
  const own = self.entities.find((entity) => entity.kind === "player" && entity.entityId === player)!;
  const [x, y, z] = own.position;
  const facing = (own.facing / 65_536) * Math.PI * 2;
  const ahead = [Math.sin(facing), Math.cos(facing)] as const;
  const eye = [x / 100 - ahead[0] * 3.5, y / 100 + 0.7, z / 100 - ahead[1] * 3.5];
  const toward = [x / 100 + ahead[0] * 6, y / 100 + 0.2, z / 100 + ahead[1] * 6];
  const aim = sandboxHost(zone)!.fightReticle(player, eye, toward)!;
  expect(aim).toHaveLength(2);
  // The aim points along the facing, within a few degrees.
  const off = ((aim[0] - own.facing + 98_304) % 65_536) - 32_768;
  expect(Math.abs(off)).toBeLessThan(1_500);
  return aim;
}

/** Sends fighting inputs for `player` along `aim`, each under the next sequence. */
function fighting(zone: Zone, player: number, aim: readonly [number, number]) {
  let sequence = 100;
  return (input: FightInput) => zone.submit(player, ++sequence, encodeCommand({ kind: "fight", input, yaw: aim[0], pitch: aim[1] }));
}

const ticks = (zone: Zone, count: number) => { for (let tick = 0; tick < count; tick += 1) { zone.tick(); } };
const apart = (a: readonly number[], b: readonly number[]) => Math.hypot(a[0]! - b[0]!, a[1]! - b[1]!, a[2]! - b[2]!);
const fighterOf = (zone: Zone, player: number): FightSkeleton => zone.fightSkeletons()!.fighters.find((fighter) => fighter.player === player)!;

// Compare what the renderer sees with the rounded volumes that attacks actually test.
// The zone rounds the body's centre and then each endpoint to centimetres.
function expectCombatBody(zone: Zone, kind: "player" | "creature", id: number, lines: readonly number[][]) {
  const body = zone.hitboxDebug().bodies.find(b => b.kind === kind && b.id === id)!;
  expect(body.volumes).toHaveLength(lines.length);
  for (const [i, { ends, radius }] of body.volumes.entries()) {
    const line = lines[i]!;
    expect(apart(ends[0], line)).toBeLessThan(0.018);
    expect(apart(ends[1], line.slice(3))).toBeLessThan(0.018);
    expect(Math.abs(radius - line[6]!)).toBeLessThan(0.0051);
  }
  return body.volumes.map(v => v.part);
}

describe("the fresh fighting rules in the sandbox (#1897, #1904)", () => {
  test("the original sword combo and the wolf both land hits in the preset", () => {
    const zone = wasm.LocalZone.forScenario("fresh-warden", 0n);
    try {
      zone.tick();
      const host = sandboxHost(zone)!;
      const player = zone.scenarioPlayer!;
      const items = JSON.parse(wasm.sandboxFightItems()) as SandboxFightItems;
      const duel = swordDuel(items, JSON.parse(wasm.sandboxTemplates()));
      host.setFight(duel);
      zone.tick();
      const fight = fighting(zone, player, aimAhead(zone, player));
      const health = () => {
        const { entities } = decodeSnapshot(zone.projection(player));
        return {
          wolf: entities.find(e => e.kind === "creature")?.healthPercent ?? 0,
          player: entities.find(e => e.kind === "player")!.healthPercent,
        };
      };
      const before = health();
      expect(zone.fightSkeletons()!.foes[0]!.foe).toBe("wolf");
      const clips = new Set<string>();
      expectCombatBody(zone, "player", player, fighterOf(zone, player).parts.capsules);
      let attempts = 0;
      for (let tick = 0; tick < 50; tick++) {
        zone.tick();
        const wolf = zone.fightSkeletons()!.foes[0]!;
        if (!clips.has(wolf.pose!.clip)) {
          const lines = wolf.capsules;
          expect(wolf.parts).toEqual(["torso", "head", ...Array(8).fill("leg"), "tail", "tail", "head"]);
          expect(expectCombatBody(zone, "creature", wolf.creature, lines)).toEqual(wolf.parts);
          for (const index of [2, 4, 6, 8, 10]) {
            const first = lines[index]!, second = lines[index + 1]!;
            expect(first.slice(3, 6)).toEqual(second.slice(0, 3));
            // An animated bend, not just two halves of the previous straight line.
            const path = apart(first, second) + apart(second, second.slice(3));
            expect(path).toBeGreaterThan(apart(first, second.slice(3)) + 0.00001);
          }
        }
        clips.add(wolf.pose!.clip);
        if (!wolf.bite) continue;
        attempts++;
        expect(wolf.pose!.clip).toBe("Attack_A");
        const jaw = wolf.bite;
        expect(apart(jaw, jaw.slice(3))).toBeLessThan(0.12);
        expect(jaw[6]).toBeLessThan(wolf.capsules[1]![6]);
        expect(jaw[2]).toBeGreaterThan(wolf.capsules[1]![5]);
      }
      expect(attempts).toBeGreaterThan(0);
      expect(health().player).toBeLessThan(before.player);
      fight("basic");
      let cuts = 0, cutting = false;
      for (let tick = 0; tick < 180; tick++) {
        zone.tick();
        const sample = zone.fightSkeletons()!;
        const wolf = sample.foes[0]!;
        clips.add(wolf.pose!.clip);
        expect(wolf.bite).toBeUndefined();
        expect(wolf.pose!.feet[2]).toBeLessThanOrEqual(9);
        const { parts, swept, sweepRadius } = sample.fighters[0]!;
        if (swept.length) expect(sweepRadius).toBeGreaterThan(0);
        if (swept.length && !cutting) cuts++;
        cutting = swept.length > 0;
        if (cutting) {
          expect(parts.turns).toHaveLength(74);
          expect(apart(parts.weapon![0], parts.hand)).toBeLessThan(1e-5);
        }
      }
      expect(cuts).toBe(3);
      expect(health().wolf).toBeLessThan(before.wolf);
      expect(health().player).toBeLessThan(before.player);
      expect(clips).toEqual(new Set(["Idle", "Run", "Attack_A", "Hit"]));
      ticks(zone, 25);
      expect(zone.fightSkeletons()!.foes[0]!.pose!.clip).toBe("Death");
      const replay = new wasm.SandboxReplay(host.recording()!);
      try {
        expect(replay.seek(replay.endTick, 300)).toBe(true);
        expect(replay.mismatch()).toBeUndefined();
        expect(replay.fightSkeletons()!.foes).toEqual(zone.fightSkeletons()!.foes);
      } finally {
        replay.free();
      }
      host.setFight(withKit(duel, items.kits.find(k => k.weapon === "wand")!));
      zone.tick();
      fight("basic");
      zone.tick();
      expect(fighterOf(zone, player).parts.turns).toBeFalsy();
    } finally {
      zone.free();
    }
  }, 60_000);

  test("a fight that names them answers fight inputs; one that does not keeps the earlier rules", () => {
    const zone = wasm.LocalZone.forScenario("sandbox-spar", 0n);
    try {
      const host = sandboxHost(zone)!;
      const player = zone.scenarioPlayer!;
      zone.tick();
      // The review's own fight plays by the earlier rules: no fighter's view and no skeleton.
      expect(host.fightView(player)).toBeNull();
      expect(zone.fightSkeletons()).toBeUndefined();
      const templates = JSON.parse(wasm.sandboxTemplates()) as SandboxTemplate[];
      const boar = templates.find((template) => template.name === "Young Boar")!;
      host.setFight({ opponents: [{ template: boar.id, level: 3, count: 1, distance: 150, bearing: 0 }], partner: null, fresh: true });
      expect(host.state().fight.fresh).toBe(true);
      zone.tick();
      const view = host.fightView(player)!;
      expect(view.slots).toHaveLength(4);
      expect(view.slots.some((slot) => slot.placed)).toBe(true);
      expect(view.opening).toBe(0);
      expect(view.ring).toBeNull();
      const aim = aimAhead(zone, player);
      const fight = fighting(zone, player, aim);

      // The basic attack held on the boar in reach keeps chaining until it is let go: its health falls.
      const boarHealth = () => {
        const snapshot = decodeSnapshot(zone.projection(player));
        return snapshot.entities.find((entity) => entity.kind === "creature")?.healthPercent ?? 0;
      };
      const before = boarHealth();
      fight("basic");
      ticks(zone, 240);
      fight("basic-up");
      ticks(zone, 60);
      expect(boarHealth()).toBeLessThan(before);
      expect(host.fightView(player)!.bar[0]).toBeGreaterThan(view.bar[0] - 1);

      // A placed slot previews its ground point; its key held holds the ring, and the secondary input calls it off.
      const placed = view.slots.findIndex((slot) => slot.placed);
      const ground = host.fightAim(player, 4 + placed, aim[0], aim[1]);
      expect(ground?.ground).toHaveLength(3);
      expect(ground?.radius).toBeGreaterThan(0);
      fight({ place: placed });
      zone.tick();
      expect(host.fightView(player)!.ring).toBe(placed);
      fight("hold");
      zone.tick();
      expect(host.fightView(player)!.ring).toBeNull();
      fight("release");
      zone.tick();
    } finally {
      zone.free();
    }
  }, 60_000);

  test("a fighter fights with the items it has equipped: the fight names them, and no input takes a weapon in hand (#1908)", () => {
    const names = wasm.fightWeapons().weapons.map((weapon) => weapon.name);
    expect(names).toEqual(["axes", "bow", "dagger", "daggers", "fists", "greatsword", "mace", "staff", "sword", "wand"]);
    const items = JSON.parse(wasm.sandboxFightItems()) as SandboxFightItems;
    expect(items.kits.map((kit) => kit.name)).toEqual([
      "Sword and shield", "Bow", "Staff", "Wand", "Daggers", "Greatsword", "Axes", "Sword", "Dagger", "Mace",
    ]);
    const item = (name: string) => items.weapons.find((weapon) => weapon.name === name)!.id;
    const zone = wasm.LocalZone.forScenario("fresh-warden", 0n);
    try {
      const host = sandboxHost(zone)!;
      const player = zone.scenarioPlayer!;
      zone.tick();
      const held = () => {
        const view = host.fightView(player)!;
        return [view.weapon === null ? null : names[view.weapon], view.shield];
      };
      // The Warden's starters: its sword in the main hand and its buckler on the off arm.
      expect(held()).toEqual(["sword", true]);
      expect(host.fightView(player)!.slots[0]!.name).toBe("Shield Bash");
      // A pair of daggers is one item in both hands: a second weapon's line from the off hand, and no shield.
      host.setFight(withKit(host.state().fight, items.kits[4]!));
      zone.tick();
      expect(held()).toEqual(["daggers", false]);
      const daggers = fighterOf(zone, player);
      expect(names[daggers.weapon!]).toBe("daggers");
      expect(apart(daggers.parts.weapon2![0], daggers.parts.off)).toBeLessThan(1e-3);
      expect(daggers.parts.shield).toBeNull();
      // The sword without its buckler bashes with the pommel; the mace is a kit of its own.
      host.setFight(withKit(host.state().fight, items.kits[7]!));
      zone.tick();
      expect(held()).toEqual(["sword", false]);
      expect(host.fightView(player)!.slots[0]!.name).toBe("Pommel Strike");
      host.setFight(withKit(host.state().fight, items.kits[9]!));
      zone.tick();
      expect(held()).toEqual(["mace", false]);
      expect(host.fightView(player)!.slots[0]!.name).toBe("Ram");
      // A melee charge tier names no ability.
      host.setFight(withHand(host.state().fight, "mainHand", String(item("Outpost Greatsword"))));
      zone.tick();
      const greatsword = host.fightView(player)!;
      expect(names[greatsword.weapon!]).toBe("greatsword");
      expect(greatsword.tiers).toHaveLength(2);
      for (const tier of greatsword.tiers) {
        expect(tier.hold).toBeGreaterThan(0);
        expect(tier).toMatchObject({ ability: null, name: null });
      }
      host.setFight(withHand(host.state().fight, "mainHand", "0"));
      zone.tick();
      expect(held()).toEqual(["fists", false]);
      expect(fighterOf(zone, player).parts).toMatchObject({ weapon: null, weapon2: null, shield: null });
      expect(host.fightView(player)!.slots).toEqual([]);
      // "As I entered" gives the starters back.
      host.setFight(withHand(withHand(host.state().fight, "mainHand", ""), "offHand", ""));
      zone.tick();
      expect(held()).toEqual(["sword", true]);
    } finally {
      zone.free();
    }
  }, 60_000);

  test("hands without a fight weapon hold nothing, begin no move and are told so (#1908)", () => {
    const zone = wasm.LocalZone.forScenario("fresh-warden", 0n);
    try {
      const host = sandboxHost(zone)!;
      const player = zone.scenarioPlayer!;
      zone.tick();
      // The Militia Spear (item 23) has no moves yet.
      host.setFight({ ...host.state().fight, mainHand: 23 });
      zone.tick();
      const view = host.fightView(player)!;
      expect(view).toMatchObject({ weapon: null, shield: false, slots: [], tiers: [] });
      const spear = fighterOf(zone, player);
      expect(spear.weapon).toBeNull();
      expect(spear.parts.weapon).toBeNull();
      expect(spear.parts.shield).toBeNull();
      expect(spear.parts.capsules).toHaveLength(10);
      // Its one drawer draws the body alone: ten capsules, no rod.
      const drawer = new FreshFighters(() => wasm.fightWeapons().weapons);
      drawer.update(zone.fightSkeletons()!.fighters, player, 1, 0);
      expect(drawer.drawn).toEqual({ instances: 10 * 3, ribbon: 0 });
      // A press is refused with the notice, and nothing begins.
      const fight = fighting(zone, player, aimAhead(zone, player));
      fight("basic");
      zone.tick();
      const refused = decodeSnapshot(zone.projection(player)).events.filter((event) => event.kind === "error");
      expect(refused).toEqual([{ kind: "error", code: "no-fight-weapon", target: null }]);
      ticks(zone, 20);
      expect(fighterOf(zone, player).swept).toHaveLength(0);
    } finally {
      zone.free();
    }
  }, 60_000);

  test("a mace is drawn as a haft with its head (#1908)", () => {
    const weapons = wasm.fightWeapons().weapons;
    expect(weapons.find((weapon) => weapon.name === "mace")?.kind).toBe("mace");
    const zone = wasm.LocalZone.forScenario("fresh-warden", 0n);
    try {
      const host = sandboxHost(zone)!;
      const player = zone.scenarioPlayer!;
      // The Worn Mace (item 64) beside the Warden's buckler.
      host.setFight({ ...host.state().fight, mainHand: 64 });
      zone.tick();
      const drawer = new FreshFighters(() => weapons);
      drawer.update(zone.fightSkeletons()!.fighters, player, 1, 0);
      // Ten capsules, the haft and its head (a rod and two balls each) and the shield's disc.
      expect(drawer.drawn).toEqual({ instances: 10 * 3 + 3 + 3 + 1, ribbon: 0 });
    } finally {
      zone.free();
    }
  }, 60_000);

  test("the sandbox's fresh Warden is exported as its skeleton: ten capsules, the sword in its hand, its cut's path", () => {
    const zone = wasm.LocalZone.forScenario("fresh-warden", 0n);
    try {
      const player = zone.scenarioPlayer!;
      zone.tick();
      const fighters = zone.fightSkeletons()!.fighters;
      expect(fighters.map((fighter) => fighter.player)).toEqual([player]);
      const { parts, swept } = fighters[0]!;
      expect(parts.capsules).toHaveLength(10);
      for (const capsule of parts.capsules) {
        expect(capsule).toHaveLength(7);
        expect(capsule[6]).toBeGreaterThan(0);
      }
      // The sword's line begins at the main hand and is a metre long; the shield rides the off arm.
      expect(apart(parts.weapon![0], parts.hand)).toBeLessThan(1e-3);
      expect(apart(parts.weapon![0], parts.weapon![1])).toBeCloseTo(1, 1);
      expect(parts.weapon2).toBeNull();
      expect(parts.shield?.radius).toBeGreaterThan(0.1);
      expect(swept).toHaveLength(0);
      // The body stands where the projection puts it, in metres.
      const own = decodeSnapshot(zone.projection(player)).entities.find((entity) => entity.kind === "player")!;
      expect(Math.hypot(parts.capsules[1]![0]! - own.position[0] / 100, parts.capsules[1]![2]! - own.position[2] / 100)).toBeLessThan(0.6);

      // A basic attack: while it cuts, each tick gives the lines the blade swept, and every tick the sword stays in the hand.
      const fight = fighting(zone, player, aimAhead(zone, player));
      fight("basic");
      let cutTicks = 0;
      for (let tick = 0; tick < 90; tick += 1) {
        zone.tick();
        const now = fighterOf(zone, player);
        expect(apart(now.parts.weapon![0], now.parts.hand)).toBeLessThan(1e-3);
        if (now.swept.length > 0) {
          cutTicks += 1;
          expect(now.sweptLines).toBe(1);
          // The last line swept is where the blade is drawn this tick, but for the step the body took after the cut.
          expect(apart(now.swept.at(-1)![1], now.parts.weapon![1])).toBeLessThan(0.2);
        }
        if (tick === 2) { fight("basic-up"); }
      }
      expect(cutTicks).toBeGreaterThan(1);
    } finally {
      zone.free();
    }
  }, 60_000);

  test("an online page has the same bodies, bar and reticle from its projections alone (#1945)", () => {
    const zone = wasm.LocalZone.forScenario("fresh-warden", 0n);
    // The presenter shows the zone the page presents, as entering it online does.
    wasm.presentZone(910);
    const units = new SharedUnits(new wasm.UnitPresenter(zone.scenarioPlayer!));
    const own = new OwnBodyPrediction(wasm.MovementPrediction.forZone(910));
    const look = { classId: "warden", sex: "male", headwear: null } as const;
    try {
      const player = zone.scenarioPlayer!;
      const decoder = new ProjectionDecoder();
      zone.tick();
      const fight = fighting(zone, player, aimAhead(zone, player));
      fight("basic");
      expect(own.fight).toBeNull();
      let cuts = 0;
      for (let tick = 0; tick < 60; tick += 1) {
        zone.tick();
        const view = decoder.decode(zone.projection(player));
        units.push(ingestedProjection(view)!, tick / 60);
        own.receive([view]);
        // Units are drawn two ticks behind the newest projection, so two ticks on is where that has them.
        units.frame(interpolated(2), view, { seconds: tick / 60, dt: 1 / 60, reducedMotion: false, barYaw: 0, look, standOnly: true });
        const zoneBody = fighterOf(zone, player);
        for (const seen of [units.fightSkeletons(null)!, units.fightSkeletons(own.handle)!]) {
          const body = seen.fighters.find((fighter) => fighter.player === player)!;
          expect(body.weaponModel).toBe(zoneBody.weaponModel);
          expect(body.swept).toHaveLength(zoneBody.swept.length);
          expect(apart(body.parts.hand, zoneBody.parts.hand)).toBeLessThan(0.02);
        }
        cuts += zoneBody.swept.length;
      }
      expect(cuts).toBeGreaterThan(0);
      const host = sandboxHost(zone)!;
      expect(own.fight!.fightView(player)).toEqual(host.fightView(player));
      const [eye, toward] = [[0, 2, 14], [0, 1, 0]];
      expect(own.fight!.fightReticle(player, eye, toward)).toEqual(host.fightReticle(player, eye, toward));
    } finally {
      own.free();
      units.dispose();
      wasm.presentZone(1);
      zone.free();
    }
  }, 60_000);

  test("a fresh fighter is drawn once, from the zone's skeleton: body, weapon, shield, and a ribbon that fades", () => {
    const weapons = wasm.fightWeapons().weapons;
    const zone = wasm.LocalZone.forScenario("fresh-warden", 0n);
    try {
      const player = zone.scenarioPlayer!;
      zone.tick();
      const drawer = new FreshFighters(() => weapons);
      drawer.update(zone.fightSkeletons()!.fighters, player, 1, 0);
      expect([...drawer.players]).toEqual([player]);
      // Ten capsules, the sword and its guard (a rod and two balls each) and the shield's disc; nothing cut yet.
      expect(drawer.drawn).toEqual({ instances: 10 * 3 + 3 + 3 + 1, ribbon: 0 });
      expect(drawer.root.visible).toBe(true);

      const fight = fighting(zone, player, aimAhead(zone, player));
      fight("basic");
      let seconds = 0;
      let most = 0;
      for (let tick = 2; tick < 62; tick += 1) {
        zone.tick();
        seconds += 1 / 60;
        if (tick === 4) { fight("basic-up"); }
        const fighters = zone.fightSkeletons()!.fighters;
        drawer.update(fighters, player, tick, seconds);
        const { ribbon } = drawer.drawn;
        // A frame that shows the same tick again adds nothing to the ribbon.
        drawer.update(fighters, player, tick, seconds);
        expect(drawer.drawn.ribbon).toBe(ribbon);
        most = Math.max(most, ribbon);
      }
      expect(most).toBeGreaterThan(6);
      // A fraction of a second after the cut nothing is left of it; without a fighter nothing is drawn.
      expect(drawer.drawn.ribbon).toBe(0);
      drawer.update(null, player, 63, seconds);
      expect(drawer.drawn).toEqual({ instances: 0, ribbon: 0 });
      expect(drawer.root.visible).toBe(false);
    } finally {
      zone.free();
    }
  }, 60_000);

  test("a played-back fresh fight gives the skeleton of the tick it shows", () => {
    const names = wasm.fightWeapons().weapons.map((weapon) => weapon.name);
    const zone = wasm.LocalZone.forScenario("fresh-warden", 0n);
    let json: string;
    const player = zone.scenarioPlayer!;
    let cut = 0;
    try {
      // The fight names the Outpost Greatsword (item 35): the recording replays with the items it was fought with.
      const host = sandboxHost(zone)!;
      host.setFight({ ...host.state().fight, mainHand: 35 });
      ticks(zone, 5);
      const fight = fighting(zone, player, aimAhead(zone, player));
      fight("basic");
      for (let tick = 0; tick < 60; tick += 1) {
        zone.tick();
        if (tick === 2) { fight("basic-up"); }
        if (fighterOf(zone, player).swept.length > 0) { cut += 1; }
      }
      json = host.recording()!;
    } finally {
      zone.free();
    }
    expect(cut).toBeGreaterThan(1);
    const playback = new SandboxPlayback(new wasm.SandboxReplay(json), json, () => 0);
    try {
      // The replayed fighter holds the two-handed sword from the first tick to the last, and its cut is replayed.
      playback.seek(playback.start + 2);
      playback.advance(0);
      const early = playback.fightSkeletons()!.find((fighter) => fighter.player === player)!;
      expect(early.parts.capsules).toHaveLength(10);
      expect(names[early.weapon!]).toBe("greatsword");
      let replayed = 0;
      for (let tick = playback.start + 2; tick <= playback.end; tick += 1) {
        playback.seek(tick);
        playback.advance(0);
        if (playback.fightSkeletons()!.find((fighter) => fighter.player === player)!.swept.length > 0) { replayed += 1; }
      }
      expect(replayed).toBe(cut);
      expect(names[playback.fightSkeletons()!.find((fighter) => fighter.player === player)!.weapon!]).toBe("greatsword");
    } finally {
      playback.dispose();
    }
  }, 60_000);

  test("the stick figures leave a fresh fighter to its one drawer", () => {
    const sticks = new StickFigures();
    sticks.update(playerView(2), 1, undefined, new Set([1]));
    // Only the other player's ten capsules and arrow, and the earlier rules' strike trace.
    expect(sticks.drawn).toEqual({ instances: 10 * 3 + 1 + 1, items: 0 });
  });

  test("a fresh fight sends none of the earlier rules' fighting commands", () => {
    const refused: WorldCommand[] = [
      { kind: "swing", facing: 0 },
      { kind: "directed-strike", ability: 1, facing: 0, aim: { height: "high", side: "left" } } as WorldCommand,
      { kind: "guard", lane: null },
      { kind: "use-ability", ability: 1, target: null, facing: null },
      { kind: "release-ability", ability: 1, retired: false },
      { kind: "cancel-cast" },
      { kind: "select-target", target: { kind: "creature", id: 4 } },
    ];
    for (const command of refused) { expect(earlierFightCommand(command)).toBe(true); }
    const kept: WorldCommand[] = [
      { kind: "fight", input: "basic", yaw: 0, pitch: 0 },
      { kind: "fight", input: { place: 2 }, yaw: 0, pitch: 0 },
      { kind: "select-target", target: null },
      { kind: "jump" },
      { kind: "roll" },
      { kind: "move", forward: 1, strafe: 0, facing: 0 } as WorldCommand,
    ];
    for (const command of kept) { expect(earlierFightCommand(command)).toBe(false); }
  });

  test("a fresh-fighter frame draws linearly in its fighters and keeps a bounded ribbon (fresh-fighter-frame)", () => {
    for (const fighters of [1, 8, 32]) {
      const work = freshFighterFrames(fighters, 24);
      expect(work.vertices).toBeGreaterThan(0);
      expect(work.vertices).toBeLessThanOrEqual(60_000);
      expect(work.instances).toBeLessThanOrEqual(43 * fighters);
      expect(work.ribbon).toBeLessThanOrEqual(480);
      expect(work.repeated).toBe(0);
      // With their items' models (#1910): one placed on each weapon line and the shield, none copied after the first frame.
      expect(work.models).toBe(3 * fighters);
      expect(work.built).toBe(0);
    }
  });
});

describe("the demo's enemies on their skeletons (#1916)", () => {
  test("a brute in a fresh fight is exported as its skeleton and drawn by the one drawer, its ring with it", () => {
    const templates = JSON.parse(wasm.sandboxTemplates()) as SandboxTemplate[];
    const brute = templates.find((template) => template.name === "Redbrand Brute")!;
    const zone = wasm.LocalZone.forScenario("fresh-warden", 0n);
    try {
      const host = sandboxHost(zone)!;
      const player = zone.scenarioPlayer!;
      host.setFight({
        ...host.state().fight,
        opponents: [{ template: brute.id, level: brute.levels[0], count: 1, distance: 400, bearing: 0 }],
        partner: null,
      });
      zone.tick();
      const foes = () => zone.fightSkeletons()!.foes;
      expect(foes().map((foe) => foe.foe)).toEqual(["brute"]);
      const first = foes()[0]!;
      expect(first.capsules).toHaveLength(10);
      expect(expectCombatBody(zone, "creature", first.creature, first.capsules)).toEqual(first.parts);
      expect(first.parts).toEqual(["head", "torso", "arm", "arm", "arm", "arm", "leg", "leg", "leg", "leg"]);
      expect(first.weapon).not.toBeNull();
      // The club is held in the hand: its line starts at the end of the main forearm.
      expect(apart(first.weapon![0], first.capsules[3]!.slice(3, 6))).toBeLessThan(1e-3);
      const drawer = new FreshFighters(() => wasm.fightWeapons().weapons);
      let ringed = false;
      let cut = false;
      for (let tick = 2; tick < 1_200 && !(ringed && cut); tick += 1) {
        zone.tick();
        drawer.update(zone.fightSkeletons()!.fighters, player, tick, tick / 60, foes());
        expect([...drawer.creatures]).toEqual([first.creature]);
        ringed ||= foes()[0]!.ring !== null;
        cut ||= foes()[0]!.swept.length > 0;
      }
      expect(ringed).toBe(true);
      expect(cut).toBe(true);
      expect(drawer.root.getObjectByName(`fresh-foe-${first.creature}-ring`)).toBeDefined();
      // The stick figures leave it to its drawer, as a fresh fighter.
      const sticks = new StickFigures();
      const view = zone.hitboxDebug();
      sticks.update(view, player, undefined, drawer.players, drawer.creatures);
      const all = new StickFigures();
      all.update(view, player);
      expect(sticks.drawn.instances).toBeLessThan(all.drawn.instances);
    } finally {
      zone.free();
    }
  }, 120_000);
});
