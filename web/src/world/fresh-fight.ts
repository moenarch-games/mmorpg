import type * as THREE from "three";
import type { WorldCommand } from "../command-wire";
import type { EntityKind } from "../generated/mmorpg-wasm/mmorpg_wasm.js";
import type { ProjectionView } from "../replication";
import type { FightView, SandboxHost } from "./sandbox";

/** The four class slots' default keys (Atlas 5.2.i1896-11) and the labels the bar shows for them. */
const SLOT_KEYS = ["KeyR", "KeyF", "KeyE", "KeyQ"] as const;
const SLOT_LABELS = ["R", "F", "E", "Q"] as const;
const SLOT_INPUTS = ["slot1", "slot2", "slot3", "slot4"] as const;
/** The earlier rules' fighting keys, which do nothing while the fresh rules own the fight. */
const SWALLOWED = new Set([
  "KeyG", "KeyZ", "Digit1", "Digit2", "Digit3", "Digit4", "Digit5", "Digit6", "Digit7", "Digit8", "Digit9", "Digit0",
]);
/** A held left mouse presses the basic attack again this often; the zone keeps one press waiting. */
const REPEAT_SECONDS = 0.12;
const TICK_HZ = 60;

type FightInput = Extract<WorldCommand, { kind: "fight" }>["input"];

export type FreshFightDeps = {
  canvas: HTMLCanvasElement;
  camera: THREE.PerspectiveCamera;
  /** Queues a command for the zone. */
  send(command: WorldCommand): void;
  /** Counts one dodge-roll press, as the roll key does. */
  roll(): void;
  /** Whether a window, the game menu or Settings holds the keys. */
  blocked(): boolean;
};

function node<K extends keyof HTMLElementTagNameMap>(tag: K, className: string, ...children: (Node | string)[]): HTMLElementTagNameMap[K] {
  const made = document.createElement(tag);
  made.className = className;
  made.append(...children);
  return made;
}

/**
 * The fresh fighting rules' controls and bar (#1896, #1897) while the viewer fights a sandbox fight that plays by them:
 * left mouse is the weapon's basic chain (held, it keeps chaining), right mouse charges and its release strikes, Shift
 * rolls, and R, F, E, Q are the four class slots; a placed slot shows its ring while its key is held and casts on
 * release. No enemy is selected: every input carries where the centred reticle points, as the zone's own aim rule
 * reads it, and the zone resolves what the move reaches. The page owns nothing but the input and what it draws: the
 * bar, the charge, the reticle's pick and the ring are read from the zone each frame.
 */
export class FreshFight {
  readonly #deps: FreshFightDeps;
  readonly #root = node("div", "fresh-fight");
  readonly #chargeBar = node("div", "fresh-fight-charge", node("b", ""));
  readonly #slots: HTMLElement[] = [];
  readonly #pick = node("span", "fresh-fight-pick");
  readonly #ring = node("span", "fresh-fight-ring");
  readonly #note = node("p", "fresh-fight-note");
  #host: SandboxHost | null = null;
  #player = 0;
  #view: FightView | null = null;
  #projection: ProjectionView | null = null;
  /** Pointer buttons whose press this took, so their release is taken too. */
  readonly #buttons = new Set<number>();
  #basicHeld = false;
  #lastBasic = 0;
  #charging = false;
  /** The placed slot whose key is held, showing its ring. */
  #placing: number | null = null;
  #now = 0;

  constructor(deps: FreshFightDeps) {
    this.#deps = deps;
    this.#root.hidden = true;
    this.#root.setAttribute("aria-label", "Class abilities");
    for (const label of SLOT_LABELS) {
      const slot = node("div", "fresh-fight-slot", node("kbd", "", label), node("span", "fresh-fight-name"), node("small", ""));
      this.#slots.push(slot);
    }
    const bar = node("div", "fresh-fight-bar", ...this.#slots);
    this.#root.append(this.#note, bar);
    for (const overlay of [this.#chargeBar, this.#pick, this.#ring]) {
      overlay.hidden = true;
      overlay.setAttribute("aria-hidden", "true");
    }
    (deps.canvas.parentElement ?? document.body).append(this.#root, this.#chargeBar, this.#pick, this.#ring);
    // Capture, so the earlier rules' handlers (select on click, Q swings, F rolls) never see what this takes.
    window.addEventListener("pointerdown", (event) => this.#pointerDown(event), { capture: true });
    window.addEventListener("pointerup", (event) => this.#pointerUp(event), { capture: true });
    window.addEventListener("keydown", (event) => this.#keyDown(event), { capture: true });
    window.addEventListener("keyup", (event) => this.#keyUp(event), { capture: true });
    window.addEventListener("blur", () => this.#letGo());
    document.addEventListener("pointerlockchange", () => {
      if (document.pointerLockElement !== deps.canvas) { this.#letGo(); }
    });
  }

  /** Whether the fresh rules own the fight's controls right now. */
  get active(): boolean {
    return this.#view !== null;
  }

  /**
   * Once a frame: `host` is the page-hosted sandbox (null elsewhere or during a playback), `projection` the viewer's.
   * Reads the fighter's view from the zone, repeats a held basic attack and redraws the bar, the pick and the ring.
   */
  update(host: SandboxHost | null, projection: ProjectionView | null, seconds: number): void {
    this.#now = seconds;
    this.#projection = projection;
    this.#host = host;
    this.#player = projection?.viewerId ?? 0;
    const view = host && projection ? host.fightView(this.#player) : null;
    if (!view && this.#view) { this.#letGo(); }
    // Entering a fight that plays by the fresh rules lets go of an enemy selected before it.
    if (view && !this.#view && projection?.viewer.target) { this.#deps.send({ kind: "select-target", target: null }); }
    this.#view = view;
    this.#root.hidden = view === null;
    document.documentElement.toggleAttribute("data-fresh-fight", view !== null);
    if (!view) {
      for (const overlay of [this.#chargeBar, this.#pick, this.#ring]) { overlay.hidden = true; }
      return;
    }
    if (this.#basicHeld && !this.#charging && seconds - this.#lastBasic >= REPEAT_SECONDS) { this.#basic(); }
    this.#paint(view);
  }

  #engaged(): boolean {
    return this.#view !== null && !this.#deps.blocked() && document.pointerLockElement === this.#deps.canvas;
  }

  /** Where the centred reticle points, as the zone reads it from the fighter: `[yaw, pitch]`. */
  #aim(): [number, number] | null {
    const camera = this.#deps.camera;
    // The camera is a root object: its position is its world position.
    const eye = camera.position.clone();
    const toward = camera.getWorldDirection(eye.clone()).multiplyScalar(10).add(eye);
    return this.#host?.fightReticle(this.#player, eye.toArray(), toward.toArray()) ?? null;
  }

  #send(input: FightInput): void {
    const aim = this.#aim();
    if (!aim) { return; }
    this.#deps.send({ kind: "fight", input, yaw: aim[0], pitch: aim[1] });
  }

  #basic(): void {
    this.#lastBasic = this.#now;
    this.#send("basic");
  }

  #pointerDown(event: PointerEvent): void {
    if (event.target !== this.#deps.canvas || this.#view === null || this.#deps.blocked()) { return; }
    if (event.button !== 0 && event.button !== 2) { return; }
    // A click on the world while the mouse is free takes the mouse for the fight: under the fresh rules it never
    // selects an enemy (Atlas 5.2.i1896-2).
    if (document.pointerLockElement !== this.#deps.canvas) {
      event.preventDefault();
      event.stopImmediatePropagation();
      this.#deps.canvas.focus();
      Promise.resolve(this.#deps.canvas.requestPointerLock()).catch(() => { /* The browser refused; the next click asks again. */ });
      return;
    }
    event.preventDefault();
    event.stopImmediatePropagation();
    this.#buttons.add(event.button);
    if (event.button === 0) {
      this.#basicHeld = true;
      this.#basic();
    } else if (this.#placing !== null) {
      // Right mouse lets a ring go without casting.
      this.#placing = null;
    } else if ((this.#view?.tiers.length ?? 0) > 0) {
      this.#charging = true;
      this.#send("hold");
    }
  }

  #pointerUp(event: PointerEvent): void {
    if (!this.#buttons.delete(event.button)) { return; }
    event.preventDefault();
    event.stopImmediatePropagation();
    if (event.button === 0) {
      this.#basicHeld = false;
    } else if (this.#charging) {
      this.#charging = false;
      this.#send("release");
    }
  }

  #typing(event: KeyboardEvent): boolean {
    const target = event.target;
    return target instanceof HTMLElement && (target.isContentEditable || /^(INPUT|TEXTAREA|SELECT)$/.test(target.tagName));
  }

  #keyDown(event: KeyboardEvent): void {
    if (this.#view === null || this.#deps.blocked() || this.#typing(event) || event.ctrlKey || event.altKey || event.metaKey) { return; }
    const slot = SLOT_KEYS.indexOf(event.code as typeof SLOT_KEYS[number]);
    const roll = event.code === "ShiftLeft" || event.code === "ShiftRight";
    if (slot < 0 && !roll && !SWALLOWED.has(event.code)) { return; }
    event.preventDefault();
    event.stopImmediatePropagation();
    if (event.repeat) { return; }
    if (roll) {
      this.#deps.roll();
    } else if (slot >= 0) {
      if (this.#view.slots[slot]?.placed) {
        this.#placing = slot;
      } else {
        this.#send(SLOT_INPUTS[slot]!);
      }
    }
  }

  #keyUp(event: KeyboardEvent): void {
    if (this.#view === null) { return; }
    const slot = SLOT_KEYS.indexOf(event.code as typeof SLOT_KEYS[number]);
    if (slot < 0) { return; }
    event.stopImmediatePropagation();
    if (this.#placing === slot) {
      this.#placing = null;
      this.#send(SLOT_INPUTS[slot]!);
    }
  }

  /** Drops everything held without striking: focus or pointer lock was lost, or the fight ended. */
  #letGo(): void {
    this.#basicHeld = false;
    this.#placing = null;
    this.#buttons.clear();
    if (this.#charging) {
      this.#charging = false;
      const aim = this.#aim();
      this.#deps.send({ kind: "fight", input: "cancel", yaw: aim?.[0] ?? 0, pitch: aim?.[1] ?? 0 });
    }
  }

  #screen(x: number, y: number, z: number): { left: number; top: number; shown: boolean } {
    const point = this.#deps.camera.position.clone().set(x / 100, y / 100, z / 100).project(this.#deps.camera);
    const rect = this.#deps.canvas.getBoundingClientRect();
    return { left: rect.left + ((point.x + 1) / 2) * rect.width, top: rect.top + ((1 - point.y) / 2) * rect.height, shown: point.z <= 1 };
  }

  #paint(view: FightView): void {
    const open = view.opening > 0;
    const [bar] = view.bar;
    this.#note.textContent = view.slots.length === 0 ? "This class has no kit under the new rules yet: its weapon's moves work." : "";
    this.#slots.forEach((element, index) => {
      const slot = view.slots[index];
      element.hidden = slot === undefined;
      if (!slot) { return; }
      const empowered = open && slot.empoweredName !== null;
      const short = bar < slot.cost;
      element.dataset.state = slot.cooldown > 0 ? "cooldown" : short ? "short" : empowered ? "empowered" : "ready";
      element.toggleAttribute("data-placing", this.#placing === index);
      element.children[1]!.textContent = (empowered ? slot.empoweredName : slot.name) ?? `Ability ${slot.ability}`;
      element.children[2]!.textContent = slot.cooldown > 0 ? `${(slot.cooldown / TICK_HZ).toFixed(1)} s` : `${slot.cost}`;
    });
    // The charge: how far the hold is toward the weapon's last tier.
    const full = view.tiers.at(-1)?.hold ?? 0;
    this.#chargeBar.hidden = view.charge === 0 || full === 0;
    if (!this.#chargeBar.hidden) {
      const reached = view.tiers.filter((tier) => view.charge > tier.hold).length;
      this.#chargeBar.dataset.tier = String(reached);
      (this.#chargeBar.firstElementChild as HTMLElement).style.width = `${Math.min(100, (view.charge / full) * 100)}%`;
    }
    const engaged = this.#engaged();
    const aim = engaged ? this.#aim() : null;
    const code = this.#placing !== null ? 4 + this.#placing : this.#charging ? 1 : 0;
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
    const ground = this.#placing !== null ? preview?.ground ?? null : null;
    this.#ring.hidden = ground === null;
    if (ground) {
      const [x, y, z] = ground;
      const centre = this.#screen(x, y, z);
      const radius = Math.max(preview?.radius ?? 0, 60);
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
