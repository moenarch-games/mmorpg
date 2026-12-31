import { afterAll, expect, test } from "bun:test";
import * as THREE from "three";
import { encodeCommand, type WorldCommand } from "../src/command-wire";
import { ProjectionDecoder } from "../src/replication";
import { wasm } from "../src/wasm";
import { FreshFight } from "../src/world/fresh-fight";
import { MovementOutbox } from "../src/world/movement-outbox";
import { sandboxHost, type SandboxFightItems, type SandboxTemplate } from "../src/world/sandbox";

// The least of a page `FreshFight` needs: it draws a bar and listens; the test calls its controls itself.
class Node {
  hidden = false; className = ""; textContent = ""; dataset = {}; style = {}; children: Node[] = []; firstElementChild: Node | null = null;
  append(...made: Node[]) { this.children.push(...made); this.firstElementChild = this.children[0] ?? null; }
  setAttribute() {} toggleAttribute() {} addEventListener() {}
  getBoundingClientRect() { return { left: 0, top: 0, width: 1280, height: 720 }; }
}
const page = globalThis as Record<string, unknown>;
const held = { document: page.document, window: page.window };
page.window = new Node();
page.document = Object.assign(new Node(), { createElement: () => new Node(), body: new Node(), documentElement: new Node(), pointerLockElement: null });
afterAll(() => { Object.assign(page, held); });

/** The camera stands this far right of the character, above its middle and behind, in metres. */
const SHOULDER = 0.65, ABOVE = 0.6, BEHIND = 4;

/** Degrees between two yaws. */
const yawOff = (a: number, b: number) => Math.abs(((a - b + 98_304) % 65_536) - 32_768) / 182;

/**
 * A Ranger holds the attack at an enemy walking up to them from eight metres as the page drives it, camera beside the shoulder and reticle on the
 * enemy, walking sideways round it. `local` is the page-hosted sandbox; without it the reticle is read from the projection,
 * as online.
 */
function heldAttack(local: boolean) {
  const zone = wasm.LocalZone.forScenario("fresh-warden", 0n), decoder = new ProjectionDecoder();
  const camera = new THREE.PerspectiveCamera(60, 16 / 9, 0.1, 500);
  let sequence = 100, blocked = false;
  const player = zone.scenarioPlayer!, sent: WorldCommand[] = [];
  const send = (command: WorldCommand) => {
    sent.push(command);
    zone.submit(player, ++sequence, encodeCommand(command));
  };
  try {
    const host = sandboxHost(zone)!;
    zone.tick();
    const scout = (JSON.parse(wasm.sandboxTemplates()) as SandboxTemplate[]).find((entry) => entry.name === "Redbrand Horn Scout")!;
    const bow = (JSON.parse(wasm.sandboxFightItems()) as SandboxFightItems).kits.find((kit) => kit.weapon === "bow")!;
    host.setFight({ opponents: [{ template: scout.id, level: 4, count: 1, distance: 800, bearing: 0 }], partner: null, fresh: true,
      mainHand: bow.mainHand, offHand: bow.offHand });
    zone.tick();
    const canvas = new Node() as unknown as HTMLCanvasElement;
    const fight = new FreshFight({ canvas, camera, send, blocked: () => blocked, weapons: () => wasm.fightWeapons().weapons, kits: () => 0, arm: () => {} });
    const outbox = new MovementOutbox({ forward: 0, strafe: 0, facing: 0, jumps: 0 });
    let now = 0, facing = 0, health = 100;
    const frame = (strafe: -1 | 0 | 1) => {
      const projection = decoder.local(zone, player), units = projection.units;
      const at = (index: number) => new THREE.Vector3(units.x(index), units.y(index), units.z(index)).divideScalar(100);
      const me = at(units.find("player", player)), foe = at(units.find("creature", 1));
      let yaw = Math.atan2(foe.x - me.x, foe.z - me.z);
      const pivot = new THREE.Vector3();
      for (let step = 0; step < 50; step += 1) {
        pivot.set(me.x - Math.cos(yaw) * SHOULDER, me.y + ABOVE, me.z + Math.sin(yaw) * SHOULDER);
        yaw = Math.atan2(foe.x - pivot.x, foe.z - pivot.z);
      }
      camera.position.copy(pivot).addScaledVector(foe.clone().sub(pivot).normalize(), -BEHIND);
      camera.lookAt(foe);
      camera.updateMatrixWorld();
      facing = Math.round((yaw / (2 * Math.PI)) * 65_536) & 65_535;
      // The page's order: the view is read after the last frame, and its aim goes out with the next movement.
      fight.update(local ? host : null, projection);
      for (const command of outbox.update({ forward: 0, strafe, facing, jumps: 0, aim: fight.aim }, now += 17)) { send(command); }
      zone.tick();
      health = units.healthPercent(units.find("creature", 1));
      return { bearing: Math.round((Math.atan2(foe.x - me.x, foe.z - me.z) / (2 * Math.PI)) * 65_536) & 65_535 };
    };
    for (let tick = 0; tick < 10; tick += 1) { frame(0); }
    const idle = sent.filter((command) => command.kind === "fight").length;
    fight.weapon(false, "press");
    sent.length = 0;
    const off: number[] = [];
    const steps = 110, apart: number[] = [];
    for (let tick = 0; tick < steps; tick += 1) {
      const { bearing } = frame(1);
      apart.push(yawOff(facing, bearing));
      const last = sent.findLast((command) => command.kind === "fight");
      if (last?.kind === "fight") { off.push(yawOff(last.yaw, bearing)); }
    }
    const aims = sent.filter((command) => command.kind === "fight" && command.input === "aim").length;
    // A window over the world stops it: nothing is aimed behind one.
    blocked = true;
    frame(0);
    return { idle, aims, steps, health, off: Math.max(...off), camera: Math.max(...apart), behind: fight.aim };
  } finally { zone.free(); }
}

test.each([["in the local sandbox", true], ["from the projection, as online", false]])("a held attack keeps the reticle's aim current %s (#2098)", (_, local) => {
  const run = heldAttack(local);
  expect(run.idle).toBe(0);
  // One aim a frame while the reticle moves round the enemy, each on the enemy and not along the camera.
  expect(run.aims).toBeGreaterThan(run.steps * 0.9);
  expect(run.off).toBeLessThan(2);
  expect(run.camera).toBeGreaterThan(5);
  expect(run.health).toBeLessThan(100);
  expect(run.behind).toBeNull();
}, 60_000);
