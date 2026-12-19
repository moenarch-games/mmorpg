import { describe, expect, test } from "bun:test";
import * as THREE from "three";
import { encodeCommand, type WorldCommand } from "../src/command-wire";
import type { FightSkeleton } from "../src/generated/mmorpg-wasm/mmorpg_wasm.js";
import { wasm } from "../src/wasm";
import { FreshFighters } from "../src/world/fresh-fighters";
import { sandboxHost, type SandboxTemplate, type SandboxFightItems } from "../src/world/sandbox";
import { withKit } from "../src/world/sandbox-panel";
import type { EquipmentModel } from "../src/world/units/equipment-models";
import { fetchedEquipment, fetchedEquipmentIndex } from "./support/equipment";

type FightInput = Extract<WorldCommand, { kind: "fight" }>["input"];
type Zone = InstanceType<typeof wasm.LocalZone>;
type Kit = SandboxFightItems["kits"][number];

const point = (at: readonly number[]) => new THREE.Vector3(at[0]!, at[1]!, at[2]!);
const fighterOf = (zone: Zone, player: number): FightSkeleton => zone.fightSkeletons()!.fighters.find((fighter) => fighter.player === player)!;
const kits = (): Kit[] => (JSON.parse(wasm.sandboxFightItems()) as SandboxFightItems).kits;

/** The fresh Warden of the sandbox armed with `kit`, one tick on. */
function armed(kit: Kit): { zone: Zone; player: number } {
  const zone = wasm.LocalZone.forScenario("fresh-warden", 0n);
  const host = sandboxHost(zone)!;
  zone.tick();
  host.setFight(withKit(host.state().fight, kit));
  zone.tick();
  return { zone, player: zone.scenarioPlayer! };
}

/** The fetched models of every item `fighters` hold, by key. */
async function modelsOf(index: unknown, fighters: readonly FightSkeleton[], into = new Map<string, EquipmentModel>()): Promise<Map<string, EquipmentModel>> {
  for (const key of fighters.flatMap((fighter) => [fighter.weaponModel, fighter.shieldModel])) {
    if (key && !into.has(key)) { into.set(key, await fetchedEquipment(index, key)); }
  }
  return into;
}

/** The drawer's holder of `player`'s model on `slot`. */
const holder = (drawer: FreshFighters, player: number, slot: string) => drawer.root.getObjectByName(`fresh-fighter-${player}-${slot}`)!;

describe("a fresh fighter holds the equipped item's own model (#1910)", () => {
  test("a marksman braces the crossbow for a bolt and returns to the club", async () => {
    const index = fetchedEquipmentIndex();
    if (!index) return;
    const zone = wasm.LocalZone.forScenario("fresh-warden", 0n);
    try {
      const host = sandboxHost(zone)!;
      const template = (JSON.parse(wasm.sandboxTemplates()) as SandboxTemplate[]).find((t) => t.name === "Redbrand Crossbowman")!;
      host.setFight({ ...host.state().fight, partner: null,
        opponents: [{ template: template.id, level: template.levels[0], count: 1, distance: 650, bearing: 0 }] });
      const models = new Map<string, EquipmentModel>();
      for (const key of ["equipment.crossbow", "equipment.mace.club"]) models.set(key, await fetchedEquipment(index, key));
      const drawer = new FreshFighters(() => wasm.fightWeapons().weapons, null, models);
      const changes: string[] = [];
      for (let tick = 1; tick <= 600; tick++) {
        zone.tick();
        const foe = zone.fightSkeletons()!.foes[0]!;
        drawer.update([], zone.scenarioPlayer!, tick, tick / 60, [foe]);
        const key = drawer.held[0]!.model;
        const changed = key !== changes.at(-1);
        expect(drawer.models).toEqual({ placed: 1, built: changed ? 1 : 0 });
        if (changed) changes.push(key);
        if (foe.crossbow) {
          const [trigger, support] = foe.weapon!;
          const stock = holder(drawer, -foe.creature, "weapon").matrix;
          expect(new THREE.Vector3().setFromMatrixPosition(stock).distanceTo(point(trigger))).toBeLessThan(0.001);
          expect(new THREE.Vector3(0,0,1).transformDirection(stock).dot(point(support).sub(point(trigger)).normalize())).toBeGreaterThan(0.999);
        }
        if (changes.length === 3) break;
      }
      expect(changes).toEqual(["equipment.mace.club", "equipment.crossbow", "equipment.mace.club"]);
    } finally { zone.free(); }
  }, 60_000);

  test("each of the fight kits holds its items' models, grip in the hand and tip on the weapon line's tip", async () => {
    const index = fetchedEquipmentIndex();
    if (!index) { return; }
    const weapons = wasm.fightWeapons().weapons;
    const table: string[] = [];
    for (const kit of kits()) {
      const { zone, player } = armed(kit);
      try {
        const fighter = fighterOf(zone, player);
        const { parts } = fighter;
        const kind = weapons[fighter.weapon!]!.kind;
        expect(fighter.weaponModel).toStartWith("equipment.");
        expect(fighter.shieldModel === null).toBe(parts.shield === null);
        const models = await modelsOf(index, [fighter]);
        const drawer = new FreshFighters(() => weapons, null, models);
        drawer.update([fighter], player, 1, 0);
        // The body's ten capsules alone: the models stand for the plain weapon, its second one and the shield's disc.
        expect(drawer.drawn).toEqual({ instances: 10 * 3, ribbon: 0 });
        const slots = ["weapon", ...(parts.weapon2 ? ["weapon2"] : []), ...(parts.shield ? ["shield"] : [])];
        expect(drawer.held.map((each) => each.slot)).toEqual(slots);
        expect(drawer.models).toEqual({ placed: slots.length, built: slots.length });
        const model = models.get(fighter.weaponModel!)!;
        for (const [slot, line, grip] of [
          ["weapon", parts.weapon!, kind === "bow" ? parts.off : parts.hand],
          ...(parts.weapon2 ? [["weapon2", parts.weapon2, parts.off]] : []),
        ] as [string, number[][], number[]][]) {
          const placed = holder(drawer, player, slot).matrix;
          // The grip is in the hand, the model's length runs along the line, and its tip is the line's tip.
          expect(new THREE.Vector3().applyMatrix4(placed).distanceTo(point(grip))).toBeLessThan(1e-4);
          expect(new THREE.Vector3(0, model.reach, 0).applyMatrix4(placed).distanceTo(point(line[1]!))).toBeLessThan(1e-3);
          const scale = drawer.held.find((each) => each.slot === slot)!.scale;
          expect(scale).toBeCloseTo(point(line[1]!).distanceTo(point(grip)) / model.reach, 4);
          expect(new THREE.Vector3().setFromMatrixScale(placed).toArray().every((axis) => Math.abs(axis - scale) < 1e-4)).toBe(true);
          expect(placed.determinant()).toBeGreaterThan(0);
        }
        if (parts.shield) {
          // The shield at its own size on the disc: its grip at the centre, its face along the disc's normal.
          const placed = holder(drawer, player, "shield").matrix;
          expect(new THREE.Vector3().applyMatrix4(placed).distanceTo(point(parts.shield.centre))).toBeLessThan(1e-4);
          expect(new THREE.Vector3(0, 0, 1).transformDirection(placed).distanceTo(point(parts.shield.normal))).toBeLessThan(1e-3);
          expect(drawer.held.find((each) => each.slot === "shield")!.scale).toBe(1);
        }
        const scale = drawer.held[0]!.scale;
        table.push(`${kit.name}: ${fighter.weaponModel} ×${scale.toFixed(2)} (model ${model.reach.toFixed(2)} m from grip to tip)` +
          (fighter.shieldModel ? `, ${fighter.shieldModel} at its own size (${(models.get(fighter.shieldModel)!.bounds.max.x).toFixed(2)} m against the disc's ${parts.shield!.radius.toFixed(2)} m)` : ""));
        // The skeleton stays the truth for reach, so a fit is never refused; one this far off would be a wrong model.
        expect(scale).toBeGreaterThan(0.4);
        expect(scale).toBeLessThan(2.5);
      } finally {
        zone.free();
      }
    }
    console.info(`Fresh fighters' models, fitted to the weapon line:\n  ${table.join("\n  ")}`);
  }, 120_000);

  test("every item with a fight weapon or a shield names a model the fetched release has", async () => {
    const index = fetchedEquipmentIndex();
    if (!index) { return; }
    const items = JSON.parse(wasm.sandboxFightItems()) as SandboxFightItems;
    const weapons = wasm.fightWeapons().weapons;
    const zone = wasm.LocalZone.forScenario("fresh-warden", 0n);
    const table: string[] = [];
    try {
      const host = sandboxHost(zone)!;
      const player = zone.scenarioPlayer!;
      zone.tick();
      for (const item of items.weapons) {
        host.setFight({ ...host.state().fight, mainHand: item.id, offHand: 0 });
        zone.tick();
        const fighter = fighterOf(zone, player);
        expect(fighter.weaponModel).toStartWith("equipment.");
        const model = await fetchedEquipment(index, fighter.weaponModel!);
        const grip = weapons[fighter.weapon!]!.kind === "bow" ? fighter.parts.off : fighter.parts.hand;
        table.push(`${item.name}: ${fighter.weaponModel} ×${(point(fighter.parts.weapon![1]).distanceTo(point(grip)) / model.reach).toFixed(2)}`);
      }
      for (const shield of items.shields) {
        host.setFight({ ...host.state().fight, mainHand: items.kits[0]!.mainHand, offHand: shield.id });
        zone.tick();
        const fighter = fighterOf(zone, player);
        expect(fighter.shieldModel).toStartWith("equipment.");
        const model = await fetchedEquipment(index, fighter.shieldModel!);
        table.push(`${shield.name}: ${fighter.shieldModel} at its own size, ${model.bounds.max.x.toFixed(2)} m against the disc's ${fighter.parts.shield!.radius.toFixed(2)} m`);
      }
    } finally {
      zone.free();
    }
    console.info(`Every fight item's model:\n  ${table.join("\n  ")}`);
  }, 120_000);

  test("a cut turns the edge into its way, a step a tick, and the model stays in the hand", async () => {
    const index = fetchedEquipmentIndex();
    if (!index) { return; }
    const weapons = wasm.fightWeapons().weapons;
    const { zone, player } = armed(kits().find((kit) => kit.name === "Axes")!);
    try {
      const first = fighterOf(zone, player);
      const drawer = new FreshFighters(() => weapons, null, await modelsOf(index, [first]));
      drawer.update([first], player, 1, 0);
      const edge = (slot: string) => new THREE.Vector3(1, 0, 0).transformDirection(holder(drawer, player, slot).matrix);
      const along = (line: number[][]) => point(line[1]!).sub(point(line[0]!)).normalize();
      // Before any cut the head is up from the line, as the plain weapon's head.
      expect(edge("weapon").y).toBeGreaterThan(0);
      let sequence = 100;
      const fight = (input: FightInput) => zone.submit(player, ++sequence, encodeCommand({ kind: "fight", input, yaw: 0, pitch: 0 }));
      fight("basic");
      let into = 0;
      let cuts = 0;
      let last = edge("weapon");
      let lastAlong = along(first.parts.weapon!);
      for (let tick = 2; tick < 200; tick += 1) {
        zone.tick();
        const now = fighterOf(zone, player);
        drawer.update([now], player, tick, tick / 60);
        const placed = holder(drawer, player, "weapon").matrix;
        expect(new THREE.Vector3().applyMatrix4(placed).distanceTo(point(now.parts.hand))).toBeLessThan(1e-4);
        const line = along(now.parts.weapon!);
        const head = edge("weapon");
        expect(Math.abs(head.dot(line))).toBeLessThan(1e-3);
        // The head turns about the line by a step a tick at most: the last head, carried with the line, against this one.
        const carried = last.clone().applyQuaternion(new THREE.Quaternion().setFromUnitVectors(lastAlong, line));
        expect(carried.angleTo(head)).toBeLessThan(Math.PI / 3 + 0.05);
        // A frame that shows the tick again turns nothing.
        drawer.update([now], player, tick, tick / 60);
        expect(edge("weapon").distanceTo(head)).toBeLessThan(1e-6);
        if (now.swept.length >= 2 * now.sweptLines && now.sweptLines === 2) {
          const travel = point(now.swept.at(-2)![1]).sub(point(now.swept[0]![1]));
          travel.addScaledVector(line, -travel.dot(line));
          if (travel.length() > 0.05) {
            into += head.dot(travel.normalize());
            cuts += 1;
          }
        }
        last = head;
        lastAlong = line;
        if (tick === 150) { fight("basic-up"); }
      }
      expect(cuts).toBeGreaterThan(10);
      // Over the chain the head leads the cut.
      expect(into / cuts).toBeGreaterThan(0.6);
    } finally {
      zone.free();
    }
  }, 120_000);

  test("an item's model is copied once, kept while it is held, and gone with the item", async () => {
    const index = fetchedEquipmentIndex();
    if (!index) { return; }
    const weapons = wasm.fightWeapons().weapons;
    const all = kits();
    const { zone, player } = armed(all[0]!);
    try {
      const host = sandboxHost(zone)!;
      const shielded = fighterOf(zone, player);
      host.setFight(withKit(host.state().fight, all.find((kit) => kit.name === "Daggers")!));
      zone.tick();
      const daggers = fighterOf(zone, player);
      const drawer = new FreshFighters(() => weapons, null, await modelsOf(index, [shielded, daggers]));
      drawer.update([shielded], player, 1, 0);
      expect(drawer.models).toEqual({ placed: 2, built: 2 });
      drawer.update([shielded], player, 2, 0);
      expect(drawer.models).toEqual({ placed: 2, built: 0 });
      const sword = holder(drawer, player, "weapon");
      // Other items in the hands: the sword and the buckler go, a dagger comes into each hand.
      drawer.update([daggers], player, 3, 0);
      expect(drawer.models).toEqual({ placed: 2, built: 2 });
      expect(drawer.held.map((each) => [each.slot, each.model])).toEqual([["weapon", daggers.weaponModel], ["weapon2", daggers.weaponModel]]);
      expect(sword.parent).toBeNull();
      expect(holder(drawer, player, "shield")).toBeUndefined();
      // A fighter that left takes its models with it.
      drawer.update([], player, 4, 0);
      expect(drawer.held).toEqual([]);
      expect(drawer.root.children.filter((child) => child.name.startsWith("fresh-fighter-") && child.name !== "fresh-fighter-ribbon")).toEqual([]);
      // An item whose model is not to be had keeps the plain weapon: both daggers with their guards.
      const plain = new FreshFighters(() => weapons);
      plain.update([daggers], player, 1, 0);
      expect(plain.models).toEqual({ placed: 0, built: 0 });
      expect(plain.drawn.instances).toBe(10 * 3 + 2 * (3 + 3));
    } finally {
      zone.free();
    }
  }, 120_000);
});
