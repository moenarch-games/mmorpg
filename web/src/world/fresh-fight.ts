import { wasm } from "../wasm";
import type * as THREE from "three";
import type { HoldPhase } from "../input/game-controls";
import type { WorldCommand } from "../command-wire";
import type { EntityKind, FightWeapon } from "../generated/mmorpg-wasm/mmorpg_wasm.js";
import type { ProjectionView } from "../replication";
import type { FightView, SandboxHost } from "./sandbox";

/** The four class slots' default keys (Atlas 5.2.i1896-11) and the labels the bar shows for them. */
const SLOT_LABELS = ["R", "F", "E", "Q"] as const;
/**
 * The number keys arm the fighter with a shortcut kit (#1908), in the demo's order: 1–9 the first nine, 0 the tenth.
 * A fighter fights with what it has equipped, so a key equips the kit's items and the fight starts again.
 */
const KIT_KEY = /^Digit([0-9])$/;
const TICK_HZ = 60;
/** The wire codes `LocalZone.fightAim` takes (`mmorpg_core::FightInput::code`): the basic attack, the charge, a slot's use. */
const AIM_CODE = { basic: 0, hold: 1, slot: 4 };

type FightInput = Extract<WorldCommand, { kind: "fight" }>["input"];

/** Selection is available for friendly players only. The zone validates it again. */
function isAlly(projection: ProjectionView | null, id: number): boolean {
  if (!projection) { return false; }
  const index = projection.units.find("player", id);
  return index >= 0 && !projection.units.has(index, "attackable") && !projection.units.has(index, "hostile");
}

export function earlierFightCommand(command: WorldCommand, projection: ProjectionView | null = null): boolean {
  switch (command.kind) {
    case "swing":
    case "directed-strike":
    case "guard":
    case "use-ability":
    case "release-ability":
    case "command-minions":
    case "cancel-cast":
      return true;
    case "select-target":
      return command.target !== null && command.target.kind !== "npc" && (command.target.kind !== "player" || !isAlly(projection, command.target.id));
    default:
      return false;
  }
}

export type FreshFightDeps = {
  canvas: HTMLCanvasElement;
  camera: THREE.PerspectiveCamera;
  /** Queues a command for the zone. */
  send(command: WorldCommand): void;
  /** Whether a window, the game menu or Settings holds the keys. */
  blocked(): boolean;
  /** The fight weapons in index order (`fightWeapons()`): the bar names the one the equipped items give. */
  weapons(): readonly FightWeapon[];
  placementPreview?(yaw: number, pitch: number): Int32Array | undefined;
  /** How many shortcut kits the sandbox offers (`sandboxFightItems().kits`), and arming the fighter with one. */
  kits(): number;
  arm(kit: number): void;
};

function node<K extends keyof HTMLElementTagNameMap>(tag: K, className: string, ...children: (Node | string)[]): HTMLElementTagNameMap[K] {
  const made = document.createElement(tag);
  made.className = className;
  made.append(...children);
  return made;
}

/**
 * Controls and bar for the projected fighter (#1896, #1897, #1904).
 * The page sends only edges and the zone's fighter decides what they do. Left mouse down and up are the basic
 * attack pressed and let go (held, the zone keeps chaining), right mouse down and up the charge held and released (a
 * press also calls a held ring off), Shift asks for a roll and Space, through the ordinary jump, for a jump. R, F, E, Q
 * are the four class slots: a placed slot's key holds its ring while down and casts on release, any other slot is used
 * on the press. No enemy is selected: every input carries where the centred reticle points, as the zone's own aim rule
 * reads it, and the zone resolves what the move reaches.
 *
 * The weapon is no input (#1908): a fighter fights with what it has equipped. The number keys are sandbox shortcuts that
 * equip a kit's items for the fight (`arm`), which starts it again; hands without a fight weapon begin no move, and the
 * zone says so.
 *
 * The page owns nothing but the input and what it draws: the bar, the charge, the weapon in hand, the reticle's pick
 * and the ring are read from the zone each frame.
 */
export class FreshFight {
  readonly #deps: FreshFightDeps;
  readonly #root = node("div", "fresh-fight");
  readonly #chargeBar = node("div", "fresh-fight-charge", node("b", ""));
  readonly #slots: HTMLElement[] = [];
  readonly #pick = node("span", "fresh-fight-pick");
  readonly #ring = node("span", "fresh-fight-ring");
  readonly #note = node("p", "fresh-fight-note");
  readonly #weapon = node("p", "fresh-fight-weapon");
  #host: SandboxHost | null = null;
  #player = 0;
  #view: FightView | null = null;
  #projection: ProjectionView | null = null;
  /** Pointer buttons whose press this took, so their release is taken too. */
  readonly #buttons = new Set<number>();
  /** The placed slot whose key is down: its release casts, unless the ring was called off meanwhile. */
  #placing: number | null = null;

  constructor(deps: FreshFightDeps) {
    this.#deps = deps;
    this.#root.hidden = true;
    this.#root.setAttribute("aria-label", "Class abilities");
    for (const label of SLOT_LABELS) {
      const slot = node("div", "fresh-fight-slot", node("kbd", "", label), node("span", "fresh-fight-name"), node("small", ""));
      this.#slots.push(slot);
    }
    const bar = node("div", "fresh-fight-bar", ...this.#slots);
    this.#root.append(this.#note, this.#weapon, bar);
    for (const overlay of [this.#chargeBar, this.#pick, this.#ring]) {
      overlay.hidden = true;
      overlay.setAttribute("aria-hidden", "true");
    }
    (deps.canvas.parentElement ?? document.body).append(this.#root, this.#chargeBar, this.#pick, this.#ring);
    // Capture the fight pointer and sandbox kit shortcuts. Gameplay keys use the character profile.
    window.addEventListener("pointerdown", (event) => this.#pointerDown(event), { capture: true });
    window.addEventListener("pointerup", (event) => this.#pointerUp(event), { capture: true });
    window.addEventListener("keydown", (event) => this.#keyDown(event), { capture: true });
    window.addEventListener("blur", () => this.#letGo());
    document.addEventListener("pointerlockchange", () => {
      if (document.pointerLockElement !== deps.canvas) { this.#letGo(); }
    });
  }

  /** Whether the fresh rules own the fight's controls right now. */
  get active(): boolean {
    return this.#view !== null;
  }

  /** The viewer's view of its fight as the zone gave it this frame; null outside a fight by the fresh rules. */
  get view(): FightView | null {
    return this.#view;
  }

  /**
   * Once a frame: `host` is the page-hosted sandbox (null elsewhere or during a playback), `projection` the viewer's.
   * Reads the fighter's view from the zone and redraws the bar, the pick and the ring.
   */
  update(host: SandboxHost | null, projection: ProjectionView | null): void {
    this.#projection = projection;
    this.#host = host;
    this.#player = projection?.viewerId ?? 0;
    const projected = projection?.viewer.fight ? wasm.projectedFightView(projection) : undefined;
    const view: FightView | null = projected ? JSON.parse(projected) : null;
    if (!view && this.#view) { this.#letGo(); }
    // Entering a fight that plays by the fresh rules lets go of an enemy selected before it.
    const target = projection?.viewer.target;
    if (view && !this.#view && target && target.kind !== "npc" && (target.kind !== "player" || !isAlly(projection, target.id))) {
      this.#deps.send({ kind: "select-target", target: null });
    }
    this.#view = view;
    this.#root.hidden = view === null;
    document.documentElement.toggleAttribute("data-fresh-fight", view !== null);
    if (!view) {
      for (const overlay of [this.#chargeBar, this.#pick, this.#ring]) { overlay.hidden = true; }
      return;
    }
    this.#paint(view);
  }

  /** Whether the fight's keys and buttons are this fighter's to press: a living fighter, and no window over the world. */
  #fighting(): boolean {
    return this.#view !== null && !this.#deps.blocked() && !(this.#projection?.viewer.dead ?? false);
  }

  /** Where the centred reticle points, as the zone reads it from the fighter: `[yaw, pitch]`. */
  #aim(): [number, number] | null {
    const camera = this.#deps.camera;
    // The camera is a root object: its position is its world position.
    const eye = camera.position.clone();
    const direction = camera.getWorldDirection(eye.clone());
    const toward = direction.multiplyScalar(10).add(eye);
    if (!this.#host) {
      if (!this.#projection) { return null; }
      const aim = wasm.projectedFightReticle(this.#projection, Float32Array.from(eye.toArray()), Float32Array.from(toward.toArray()));
      return aim ? [aim[0]!, aim[1]!] : null;
    }
    return this.#host.fightReticle(this.#player, eye.toArray(), toward.toArray()) ?? null;
  }

  #send(input: FightInput): void {
    const aim = this.#aim();
    if (!aim) { return; }
    this.#deps.send({ kind: "fight", input, yaw: aim[0], pitch: aim[1] });
  }

  #pointerDown(event: PointerEvent): void {
    if (event.target !== this.#deps.canvas || !this.#fighting()) { return; }
    if (event.button !== 0 && event.button !== 2) { return; }
    event.preventDefault();
    event.stopImmediatePropagation();
    // A click on the world while the mouse is free takes the mouse for the fight: under the fresh rules it never
    // selects an enemy (Atlas 5.2.i1896-2).
    if (document.pointerLockElement !== this.#deps.canvas) {
      this.#deps.canvas.focus();
      Promise.resolve(this.#deps.canvas.requestPointerLock()).catch(() => { /* The browser refused; the next click asks again. */ });
      return;
    }
    this.#buttons.add(event.button);
    this.weapon(event.button === 2, "press");
  }

  #pointerUp(event: PointerEvent): void {
    if (!this.#buttons.delete(event.button)) { return; }
    event.preventDefault();
    event.stopImmediatePropagation();
    this.weapon(event.button === 2, "release");
  }

  #typing(event: KeyboardEvent): boolean {
    const target = event.target;
    return target instanceof HTMLElement && (target.isContentEditable || /^(INPUT|TEXTAREA|SELECT)$/.test(target.tagName));
  }

  #keyDown(event: KeyboardEvent): void {
    if (!this.#fighting() || this.#typing(event) || event.ctrlKey || event.altKey || event.metaKey) { return; }
    const digit = this.#host && this.#projection?.zoneId === wasm.sandboxZoneId() ? KIT_KEY.exec(event.code)?.[1] : undefined;
    // 1–9 are the first nine kits, 0 the tenth.
    const kit = digit === undefined ? -1 : (Number(digit) + 9) % 10;
    if (!(kit >= 0 && kit < this.#deps.kits())) { return; }
    event.preventDefault();
    event.stopImmediatePropagation();
    if (event.repeat) { return; }
    this.#deps.arm(kit);
  }

  #labels: readonly string[] = SLOT_LABELS;
  setSlotKeys(labels: readonly string[]): void {
    if (this.#labels === labels || labels.length !== this.#slots.length) { return; }
    this.#labels = labels;
    this.#slots.forEach((element, index) => { element.children[0]!.textContent = labels[index]!; });
  }

  /** The input runtime retires held controls on blur, disconnect or a changed profile. */
  weapon(secondary: boolean, phase: HoldPhase): void {
    if (!this.#view || (phase === "press" && !this.#fighting())) { return; }
    if (!secondary) {
      this.#send(phase === "press" ? "basic" : "basic-up");
    } else if (phase === "press") {
      this.#placing = null;
      this.#send("hold");
    } else {
      this.#send(phase === "release" && this.#fighting() ? "release" : "cancel");
    }
  }

  /** All devices address the same zero-based slots. A retired placement never casts. */
  slot(slot: number, phase: HoldPhase): void {
    const action = this.#view?.slots[slot];
    if (phase === "press") {
      if (!action || !this.#fighting()) { return; }
      if (action.placed) {
        this.#placing = slot;
        this.#send({ place: slot });
      } else {
        this.#send({ ability: slot });
      }
    } else if (this.#placing === slot) {
      this.#placing = null;
      this.#send(phase === "release" && this.#fighting() ? { ability: slot } : "cancel");
    }
  }

  cancel(): void {
    this.#buttons.delete(2);
    this.#placing = null;
    this.#send("cancel");
  }

  /** Lets go of everything held without striking: focus or pointer lock was lost, or the fight ended. */
  #letGo(): void {
    const basic = this.#buttons.has(0);
    const held = this.#buttons.has(2) || this.#placing !== null;
    this.#placing = null;
    this.#buttons.clear();
    if (basic) { this.#send("basic-up"); }
    // The charge and a held ring are dropped, never loosed.
    if (held) { this.#send("cancel"); }
  }

  #screen(x: number, y: number, z: number): { left: number; top: number; shown: boolean } {
    const point = this.#deps.camera.position.clone().set(x / 100, y / 100, z / 100).project(this.#deps.camera);
    const rect = this.#deps.canvas.getBoundingClientRect();
    return { left: rect.left + ((point.x + 1) / 2) * rect.width, top: rect.top + ((1 - point.y) / 2) * rect.height, shown: point.z <= 1 };
  }

  #paint(view: FightView): void {
    const open = view.opening > 0;
    const [bar] = view.bar;
    // An unsupported item has no moves. An empty main hand has the fist chain.
    const armed = view.weapon !== null;
    this.#note.textContent = !armed ? "You hold nothing you can fight with. Equip a weapon that has moves."
      : view.slots.length === 0 ? "Equip a supported weapon to use class abilities." : "";
    const name = armed ? this.#deps.weapons()[view.weapon!]?.name ?? "" : "";
    const keys = this.#host && this.#projection?.zoneId === wasm.sandboxZoneId() && this.#deps.kits() > 0 ? " · 1–9, 0 equip a weapon" : "";
    this.#weapon.textContent = !armed ? `No fight weapon${keys}`
      : name ? `${name.charAt(0).toUpperCase()}${name.slice(1)}${view.shield ? " and shield" : ""}${keys}` : "";
    this.#slots.forEach((element, index) => {
      const slot = view.slots[index];
      element.hidden = slot === undefined;
      if (!slot) { return; }
      const empowered = open && slot.empoweredName !== null;
      const short = bar < slot.cost;
      element.dataset.state = slot.cooldown > 0 ? "cooldown" : short ? "short" : empowered ? "empowered" : "ready";
      element.toggleAttribute("data-placing", view.ring === index);
      element.children[1]!.textContent = (empowered ? slot.empoweredName : slot.name) ?? `Ability ${slot.ability}`;
      element.children[2]!.textContent = slot.cooldown > 0 ? `${(slot.cooldown / TICK_HZ).toFixed(1)} s` : `${slot.cost}`;
    });
    // The charge: how far the hold is toward the weapon's last tier. A tier is a hold, whether it looses an ability or
    // is the weapon's own blow.
    const full = view.tiers.at(-1)?.hold ?? 0;
    this.#chargeBar.hidden = view.charge === 0 || full === 0;
    if (!this.#chargeBar.hidden) {
      const reached = view.tiers.filter((tier) => view.charge > tier.hold).length;
      this.#chargeBar.dataset.tier = String(reached);
      (this.#chargeBar.firstElementChild as HTMLElement).style.width = `${Math.min(100, (view.charge / full) * 100)}%`;
    }
    const placing = view.ring !== null;
    const engaged = placing || (this.#host && document.pointerLockElement === this.#deps.canvas);
    const aim = engaged && this.#fighting() ? this.#aim() : null;
    // What the zone holds decides what is previewed: its ring, its charge, else the basic attack.
    const code = view.ring !== null ? AIM_CODE.slot + view.ring : view.charge > 0 ? AIM_CODE.hold : AIM_CODE.basic;
    const preview = aim ? this.#host?.fightAim(this.#player, code, aim[0], aim[1]) ?? null : null;
    // The unit a helped aim picks: a ring at its middle.
    const units = this.#projection?.units;
    const index = preview?.unit && units ? units.find(preview.unit.kind as EntityKind, preview.unit.id) : -1;
    this.#pick.hidden = index < 0 || !units;
    if (units && index >= 0) {
      const at = this.#screen(units.x(index), units.y(index), units.z(index));
      this.#pick.style.left = `${at.left}px`;
      this.#pick.style.top = `${at.top}px`;
      this.#pick.hidden = !at.shown;
    }
    // A placed slot's ring on the ground, as wide on screen as its radius looks from here.
    const predicted = placing && aim && !this.#host ? this.#deps.placementPreview?.(aim[0], aim[1]) : undefined;
    const ground = placing ? preview?.ground ?? predicted ?? null : null;
    this.#ring.hidden = ground === null;
    if (ground) {
      const x = ground[0]!, y = ground[1]!, z = ground[2]!;
      const centre = this.#screen(x, y, z);
      const radius = Math.max(preview?.radius ?? predicted?.[3] ?? 0, 60);
      const right = this.#deps.camera.position.clone().setFromMatrixColumn(this.#deps.camera.matrixWorld, 0).multiplyScalar(radius);
      const edge = this.#screen(x + right.x, y + right.y, z + right.z);
      const size = 2 * Math.hypot(edge.left - centre.left, edge.top - centre.top);
      this.#ring.style.left = `${centre.left}px`;
      this.#ring.style.top = `${centre.top}px`;
      this.#ring.style.width = `${size}px`;
      // The ring lies on the ground: flattened by how steeply the camera looks down at it.
      const down = Math.abs(this.#deps.camera.getWorldDirection(this.#deps.camera.position.clone()).y);
      this.#ring.style.height = `${Math.max(size * Math.max(down, 0.12), 6)}px`;
      this.#ring.hidden = !centre.shown;
    }
  }
}
