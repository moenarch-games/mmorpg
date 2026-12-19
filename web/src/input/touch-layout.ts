import type { Axis } from "../command-wire";
import type { EntityRef } from "../entity-ref";
import type { ProjectionView } from "../replication";
import type { InteractPress } from "../world/interaction";
import type { HeldIntent } from "../world/orbit-camera";
import { zoneConstants } from "../zone-constants";
import { isReleasedAction, type GameAction, type HoldPhase, type ReleasedAction } from "./game-controls";

/**
 * Touch controls (#434) are a presentation of the existing semantic actions: every button fires a
 * `GameAction` that the keyboard and gamepad already resolve to, so the zone receives the same
 * validated intents. Nothing here decides a gameplay outcome.
 */

/** Face buttons in hotbar order: face 1 (bottom), 2 (right), 3 (left), 4 (top), like A/B/X/Y. */
export const FACE_BUTTONS = ["south", "east", "west", "north"] as const;
export type FaceButton = (typeof FACE_BUTTONS)[number];

/**
 * The 2-tap chord pages: a single face tap fires page 0; the modifier, then a face tap, fires
 * page 1. Together they reach all eight hotbar slots (modifier, then face 2, fires ability 6).
 */
export const TOUCH_CHORD_PAGES: readonly (readonly [GameAction, GameAction, GameAction, GameAction])[] = [
  ["ability.slot1", "ability.slot2", "ability.slot3", "ability.slot4"],
  ["ability.slot5", "ability.slot6", "ability.slot7", "ability.slot8"],
];

/** An armed modifier that sees no face tap lapses after this long. */
export const CHORD_TIMEOUT_MS = 2500;

/** The modifier-then-face chord: which page the next face tap fires. */
export class ChordState {
  #armedAt: number | null = null;

  /** The page the next face tap fires at `now`. */
  page(now: number): number {
    if (this.#armedAt !== null && now - this.#armedAt > CHORD_TIMEOUT_MS) {
      this.#armedAt = null;
    }
    return this.#armedAt === null ? 0 : 1;
  }

  /** A modifier tap arms the next page; tapping it again disarms. */
  toggleModifier(now: number): void {
    this.#armedAt = this.page(now) === 0 ? now : null;
  }

  /** A face tap fires the current page's action and returns to the first page. */
  press(face: number, now: number): GameAction | null {
    const action = TOUCH_CHORD_PAGES[this.page(now)]?.[face] ?? null;
    this.#armedAt = null;
    return action;
  }

  reset(): void {
    this.#armedAt = null;
  }
}

/** A held face's release, as the keyboard's slot key-up reports it (#414, #485). */
export type FaceRelease = { action: ReleasedAction; phase: Exclude<HoldPhase, "press"> };

/**
 * The ability slot each finger holds on a face button (#485): a lifted finger is a deliberate
 * `release`; a cancelled pointer or any retirement (blur, Settings, leaving the world) is a
 * `cancel`, so a held charge never acts on it.
 */
export class HeldFaces {
  readonly #held = new Map<number, ReleasedAction>();

  /** A face tap by `pointerId` fired `action`; only ability slots report a release. */
  press(pointerId: number, action: GameAction): void {
    if (isReleasedAction(action)) {
      this.#held.set(pointerId, action);
    }
  }

  /** The finger lifted (`release`) or its pointer was cancelled (`cancel`). */
  lift(pointerId: number, phase: Exclude<HoldPhase, "press">): FaceRelease | null {
    const action = this.#held.get(pointerId);
    this.#held.delete(pointerId);
    return action ? { action, phase } : null;
  }

  /** Every held face, retired. */
  retire(): FaceRelease[] {
    const released = [...this.#held.values()].map((action) => ({ action, phase: "cancel" as const }));
    this.#held.clear();
    return released;
  }
}

/** A thumbstick direction counts once its component passes about sin 22.5°: eight sectors. */
const SECTOR = 0.38;
/** Inside this fraction of the stick radius it is centred. */
export const STICK_DEADZONE = 0.25;

/**
 * Held movement from the virtual thumbstick (x right, y down, in stick radii) and a held jump
 * button, which ascends while swimming like held Space. Axes stay the wire's −1/0/1.
 */
export function stickIntent(x: number, y: number, jumpHeld: boolean): HeldIntent {
  const length = Math.hypot(x, y);
  const centred = !(length > STICK_DEADZONE);
  const nx = centred ? 0 : x / length;
  const ny = centred ? 0 : y / length;
  const forward: Axis = ny < -SECTOR ? 1 : ny > SECTOR ? -1 : 0;
  const strafe: Axis = nx > SECTOR ? 1 : nx < -SECTOR ? -1 : 0;
  return { forward, strafe, steering: forward !== 0 || strafe !== 0, rise: jumpHeld ? 1 : 0 };
}

/** Keyboard/gamepad and touch held movement together; either device may steer. */
export function mergeHeld(keys: HeldIntent, touch: HeldIntent): HeldIntent {
  const pick = (left: Axis, right: Axis): Axis => (left !== 0 ? left : right);
  return {
    forward: pick(keys.forward, touch.forward),
    strafe: pick(keys.strafe, touch.strafe),
    steering: keys.steering || touch.steering,
    rise: pick(keys.rise ?? 0, touch.rise ?? 0),
  };
}

/** What the context interact button does here; `null` hides it. `use` is any other step of the Interact ladder. */
export type InteractKind = "loot" | "vendor" | "talk" | "use";

export type TouchContext = {
  /** A living attackable opponent is selected or near: show target and attack. */
  combat: boolean;
  dead: boolean;
  weaponDrawn: boolean;
  interact: InteractKind | null;
  /** The interact button's text: "Loot", "Trade", "Talk", or the ladder's verb ("Open", "Mine", "Skin"). */
  label: string;
  /** The NPC an interact talks to or trades with. */
  npc: EntityRef | null;
};

/** Opponents this close (30 m) bring up the combat buttons. */
export const COMBAT_NEAR_UNITS = 3_000;

export type TouchContextInputs = {
  /** NPC ids that are vendors. */
  isVendor: (npc: number) => boolean;
  /** What Interact would do here with free hands (#1252): the shared client model's ladder, null without one. */
  next: InteractPress | null;
  /** A Battle Royale arena (#551): every moment is a fight, so target and attack always show. */
  arena: boolean;
};

const INTERACT_LABELS: Readonly<Record<Exclude<InteractKind, "use">, string>> = {
  loot: "Loot",
  vendor: "Trade",
  talk: "Talk",
};

/**
 * Which context buttons to show from the received projection: loot before whatever the Interact ladder (#1252) does,
 * and combat whenever an opponent is selected, near, or the viewer is fighting, and always in an arena.
 */
export function touchContext(snapshot: ProjectionView | null, inputs: TouchContextInputs): TouchContext {
  const units = snapshot?.units;
  if (!snapshot || !units || units.count === 0) {
    return { combat: false, dead: false, weaponDrawn: false, interact: null, label: "", npc: null };
  }
  // The viewer leads the records; the others follow it.
  const distance = (index: number) => Math.hypot(units.x(index) - units.x(0), units.z(index) - units.z(0));
  const target = units.indexOf(snapshot.viewer.target);
  let combat = inputs.arena || snapshot.viewer.inCombat;
  let corpse = false;
  const lootReach = zoneConstants().lootReachUnits;
  for (let index = 1; index < units.count; index += 1) {
    if (units.has(index, "attackable") && !units.has(index, "dead")) {
      combat ||= index === target
        || ((units.has(index, "hostile") || units.has(index, "targetsViewer")) && distance(index) <= COMBAT_NEAR_UNITS);
    }
    // The zone's loot reach (#1159); the zone checks every intent.
    corpse ||= units.kind(index) === "creature" && units.has(index, "lootable") && !units.has(index, "tappedByOther")
      && distance(index) <= lootReach;
  }
  if (snapshot.viewer.dead) {
    return { combat: false, dead: true, weaponDrawn: snapshot.viewer.weaponDrawn, interact: null, label: "", npc: null };
  }
  const next = inputs.next;
  const talk = next?.kind === "talk" ? next.npc : null;
  const weaponDrawn = snapshot.viewer.weaponDrawn;
  if (snapshot.viewer.fight ? next?.kind === "loot" : corpse) {
    return { combat, dead: false, weaponDrawn, interact: "loot", label: INTERACT_LABELS.loot, npc: null };
  }
  if (talk !== null) {
    const interact = inputs.isVendor(talk) ? "vendor" : "talk";
    return { combat, dead: false, weaponDrawn, interact, label: INTERACT_LABELS[interact], npc: { kind: "npc", id: talk } };
  }
  return next?.kind === "command"
    ? { combat, dead: false, weaponDrawn, interact: "use", label: next.label, npc: null }
    : { combat, dead: false, weaponDrawn, interact: null, label: "", npc: null };
}
