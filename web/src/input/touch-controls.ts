import type { HeldIntent } from "../world/orbit-camera";
import { isReleasedAction, type GameAction, type HoldPhase, type ReleasedAction } from "./game-controls";
import { ChordState, FACE_BUTTONS, HeldFaces, stickIntent, TOUCH_CHORD_PAGES, type TouchContext } from "./touch-layout";

/** One hotbar slot as the face buttons show it: its ability name and the action-bar button it mirrors. */
export type SlotFace = { name: string; source: HTMLElement };

/** The action-bar slot states a face button copies each frame (locked, cooldown, resource, range, …). */
const MIRRORED_DATA = ["data-state", "data-resource", "data-range", "data-gcd"] as const;

export type TouchControlsOptions = {
  /** Attack and Charge take the place of Attack and Target for a four-slot fighter. */
  fight?: () => { active: boolean; weapon(secondary: boolean, phase: HoldPhase): void } | null;
  /** Fires an existing semantic action, exactly as its key or gamepad button would. */
  onAction: (action: GameAction) => void;
  /** A face's ability slot let go (#485), exactly as its key-up (`release`) or a retirement (`cancel`). */
  onRelease?: (action: ReleasedAction, phase: Exclude<HoldPhase, "press">) => void;
  /** The context interact button: loot, trade, talk, or the Interact ladder's step (#1252). */
  onInteract: () => void;
  onSettings: () => void;
  /** Shows the list of controls. */
  onControls: () => void;
  onChat: () => void;
  /** The menu's reset entry: restarts a review scenario or the practice arena, like F9. */
  onReset: () => void;
  context: () => TouchContext;
  /** A key that changes whenever the hotbar does. */
  facesKey: () => string;
  /** Slots with fresh icon copies, `null` for an empty slot. */
  faces: () => readonly (SlotFace | null)[];
};

/** Stick travel in CSS pixels at full deflection. */
const STICK_RADIUS_PX = 48;

type MenuAction = GameAction | "settings" | "chat" | "reset" | "controls";

const MENU_ITEMS: readonly { label: string; action: MenuAction }[] = [
  { label: "Reset", action: "reset" },
  { label: "Bags", action: "ui.toggleBags" },
  { label: "Character", action: "ui.toggleCharacter" },
  { label: "Quests", action: "ui.toggleQuestLog" },
  { label: "Chat", action: "chat" },
  { label: "Controls", action: "controls" },
  { label: "Settings", action: "settings" },
  { label: "Characters", action: "ui.leaveWorld" },
];

/** How the entered world labels its menu: the reset entry (hidden when `null`), leaving, and whether bags and quests apply. */
export type TouchMenu = { reset: string | null; leave: string; inventory: boolean };

/**
 * The touch overlay (#434): a left virtual thumbstick, a jump button, four face buttons with a
 * modifier for 2-tap chords and a hint ring, context buttons (target, attack, interact, release)
 * and a compact menu. It only fires the existing semantic actions and samples held movement;
 * shown by CSS while the page is in touch input mode.
 */
export class TouchControls {
  readonly #options: TouchControlsOptions;
  readonly #chord = new ChordState();
  readonly #held = new HeldFaces();
  readonly #stick: { zone: HTMLElement; base: HTMLElement; knob: HTMLElement };
  readonly #faces: HTMLButtonElement[];
  readonly #hints: HTMLElement[];
  /** The action-bar buttons the four faces currently mirror. */
  readonly #sources: (HTMLElement | null)[] = [null, null, null, null];
  readonly #ring: HTMLElement;
  readonly #modifier: HTMLButtonElement;
  readonly #mode: HTMLButtonElement;
  readonly #menu: HTMLElement;
  readonly #menuItems = new Map<MenuAction, HTMLButtonElement>();
  readonly #attacks = new Map<number, boolean>();
  readonly #context: { target: HTMLButtonElement; attack: HTMLButtonElement; interact: HTMLButtonElement; release: HTMLButtonElement };
  #drag: { pointerId: number; x: number; y: number } | null = null;
  #vector = { x: 0, y: 0 };
  #jumpPointer: number | null = null;
  #shownKey = "";

  constructor(root: HTMLElement, options: TouchControlsOptions) {
    this.#options = options;
    const zone = element("div", "touch-stick-zone");
    const base = element("div", "touch-stick");
    const knob = element("span", "touch-stick-knob");
    base.append(knob);
    base.hidden = true;
    zone.append(base);
    this.#stick = { zone, base, knob };
    zone.addEventListener("pointerdown", (event) => this.#stickDown(event));
    zone.addEventListener("pointermove", (event) => this.#stickMove(event));
    for (const name of ["pointerup", "pointercancel", "lostpointercapture"] as const) {
      zone.addEventListener(name, (event) => {
        if (this.#drag?.pointerId === event.pointerId) {
          this.#releaseStick();
        }
      });
    }

    const top = element("div", "touch-top");
    const chat = button("touch-pill", "Chat", () => this.#options.onChat());
    this.#mode = button("touch-pill", "Draw", () => this.#options.onAction("combat.toggleWeapon"));
    const menuToggle = button("touch-pill", "Menu", () => this.#toggleMenu());
    menuToggle.setAttribute("aria-haspopup", "menu");
    this.#menu = element("div", "touch-menu");
    this.#menu.setAttribute("role", "menu");
    this.#menu.hidden = true;
    for (const item of MENU_ITEMS) {
      const entry = button("touch-menu-item", item.label, () => {
        this.#menu.hidden = true;
        if (item.action === "settings") {
          this.#options.onSettings();
        } else if (item.action === "controls") {
          this.#options.onControls();
        } else if (item.action === "chat") {
          this.#options.onChat();
        } else if (item.action === "reset") {
          this.#options.onReset();
        } else {
          this.#options.onAction(item.action);
        }
      });
      entry.setAttribute("role", "menuitem");
      this.#menuItems.set(item.action, entry);
      this.#menu.append(entry);
    }
    this.setMenu({ reset: null, leave: "Characters", inventory: true });
    top.append(chat, this.#mode, menuToggle, this.#menu);

    const context = element("div", "touch-context");
    const weaponButton = (secondary: boolean) => {
      const entry = button("touch-pill", secondary ? "Target" : "Attack", (event) => {
        const fight = this.#options.fight?.();
        if (!fight?.active) {
          this.#options.onAction(secondary ? "target.next" : "combat.swing");
          return;
        }
        fight.weapon(secondary, "press");
        if (event) {
          entry.setPointerCapture?.(event.pointerId);
          this.#attacks.set(event.pointerId, secondary);
        } else {
          fight.weapon(secondary, "release");
        }
      });
      for (const name of ["pointerup", "pointercancel", "lostpointercapture"] as const) {
        entry.addEventListener(name, (event) => {
          if (this.#attacks.delete(event.pointerId)) {
            this.#options.fight?.()?.weapon(secondary, name === "pointerup" ? "release" : "cancel");
          }
        });
      }
      return entry;
    };
    this.#context = {
      target: weaponButton(true),
      attack: weaponButton(false),
      interact: button("touch-pill touch-interact", "Interact", () => this.#options.onInteract()),
      release: button("touch-pill", "Release spirit", () => this.#options.onAction("player.releaseSpirit")),
    };
    for (const entry of Object.values(this.#context)) {
      entry.hidden = true;
    }
    context.append(this.#context.target, this.#context.attack, this.#context.interact, this.#context.release);

    const cluster = element("div", "touch-faces");
    this.#ring = element("div", "touch-hint-ring");
    this.#ring.setAttribute("aria-hidden", "true");
    this.#hints = FACE_BUTTONS.map((face) => {
      const hint = element("span", "touch-hint");
      hint.dataset.face = face;
      this.#ring.append(hint);
      return hint;
    });
    this.#faces = FACE_BUTTONS.map((face, index) => {
      const entry = button("touch-face action-slot", "", (event) => {
        const action = this.#chord.press(index, performance.now());
        if (action) {
          this.#options.onAction(action);
          if (event) {
            // The finger owns its face until it lifts, also when it slides off the button.
            entry.setPointerCapture?.(event.pointerId);
            this.#held.press(event.pointerId, action);
          } else if (isReleasedAction(action)) {
            // Keyboard or assistive activation has no hold: it releases at once.
            this.#options.onRelease?.(action, "release");
          }
        }
        this.update();
      });
      entry.addEventListener("pointerup", (event) => this.#lift(event.pointerId, "release"));
      for (const name of ["pointercancel", "lostpointercapture"] as const) {
        entry.addEventListener(name, (event) => this.#lift(event.pointerId, "cancel"));
      }
      entry.dataset.face = face;
      return entry;
    });
    this.#modifier = button("touch-modifier", "⇧", () => {
      this.#chord.toggleModifier(performance.now());
      this.update();
    });
    this.#modifier.setAttribute("aria-label", "Next ability page");
    cluster.append(this.#ring, ...this.#faces, this.#modifier);

    const jump = element("button", "touch-jump") as HTMLButtonElement;
    jump.type = "button";
    jump.tabIndex = -1;
    jump.textContent = "Jump";
    // Held like Space: a press jumps (or swims up while held); the release stops rising.
    jump.addEventListener("pointerdown", (event) => {
      event.preventDefault();
      this.#jumpPointer = event.pointerId;
      this.#options.onAction("move.jump");
    });
    for (const name of ["pointerup", "pointercancel", "pointerleave"] as const) {
      jump.addEventListener(name, (event) => {
        if (this.#jumpPointer === event.pointerId) {
          this.#jumpPointer = null;
        }
      });
    }

    root.replaceChildren(zone, top, context, cluster, jump);
  }

  /** Held movement from the thumbstick and the jump button. */
  heldIntent(): HeldIntent {
    return stickIntent(this.#vector.x, this.#vector.y, this.#jumpPointer !== null);
  }

  /** Releases the stick, jump, held faces, chord and menu, e.g. on blur or leaving the world. */
  reset(): void {
    this.#releaseStick();
    for (const secondary of this.#attacks.values()) {
      this.#options.fight?.()?.weapon(secondary, "cancel");
    }
    this.#attacks.clear();
    this.#jumpPointer = null;
    for (const { action, phase } of this.#held.retire()) {
      this.#options.onRelease?.(action, phase);
    }
    this.#chord.reset();
    this.#menu.hidden = true;
    this.#shownKey = "";
  }

  /** Labels the menu for the entered world (a scenario or the practice arena offers its reset). */
  setMenu(menu: TouchMenu): void {
    const item = (action: MenuAction) => this.#menuItems.get(action)!;
    item("reset").hidden = menu.reset === null;
    item("reset").textContent = menu.reset ?? "Reset";
    item("ui.leaveWorld").textContent = menu.leave;
    item("ui.toggleBags").hidden = !menu.inventory;
    item("ui.toggleQuestLog").hidden = !menu.inventory;
  }

  /** Per frame: context buttons and the faces of the page the next tap fires. */
  update(): void {
    const now = performance.now();
    const context = this.#options.context();
    this.#mode.textContent = context.weaponDrawn ? "Sheathe" : "Draw";
    this.#mode.setAttribute("aria-label", context.weaponDrawn ? "Sheathe weapon" : "Draw weapon");
    this.#mode.disabled = context.dead;
    const fresh = this.#options.fight?.()?.active;
    const label = fresh ? "Charge" : "Target";
    if (this.#context.target.textContent !== label) { this.#context.target.textContent = label; }
    this.#context.target.hidden = fresh ? context.dead : !context.combat;
    this.#context.attack.hidden = fresh ? context.dead : !context.combat || !context.weaponDrawn;
    this.#context.release.hidden = !context.dead;
    this.#context.interact.hidden = context.interact === null;
    if (context.interact !== null && this.#context.interact.textContent !== context.label) {
      this.#context.interact.textContent = context.label;
    }
    this.#modifier.hidden = Boolean(fresh);
    if (fresh) { this.#chord.reset(); }
    const page = this.#chord.page(now);
    const key = `${page}:${this.#options.facesKey()}`;
    if (key !== this.#shownKey) {
      this.#shownKey = key;
      this.#showPage(page);
    }
    this.#mirrorSlots();
    this.#faces.forEach((entry, index) => { entry.disabled = context.dead || (!fresh && !context.weaponDrawn) || this.#sources[index] === null; });
  }

  /** Shows the slots the next tap fires: the action bar's own icon, cooldown sweep and timer, and the slot number. */
  #showPage(page: number): void {
    const faces = this.#options.faces();
    this.#ring.dataset.page = String(page);
    this.#modifier.setAttribute("aria-pressed", String(page === 1));
    TOUCH_CHORD_PAGES[page]?.forEach((action, index) => {
      const slot = Number(action.slice("ability.slot".length));
      const face = faces[slot - 1] ?? null;
      const entry = this.#faces[index];
      const hint = this.#hints[index];
      if (!entry || !hint) {
        return;
      }
      this.#sources[index] = face?.source ?? null;
      const number = element("kbd", "slot-key");
      number.textContent = String(slot);
      const parts = face
        ? [".slot-icon", ".slot-sweep", ".slot-timer"].flatMap((selector) => {
          const part = face.source.querySelector(selector);
          return part ? [part.cloneNode(true)] : [];
        })
        : [];
      entry.replaceChildren(...parts, number);
      entry.dataset.empty = String(face === null);
      for (const name of MIRRORED_DATA) {
        entry.removeAttribute(name);
      }
      entry.style.removeProperty("--sweep");
      entry.setAttribute("aria-label", face ? `${face.name} (ability ${slot})` : `Ability ${slot} (empty)`);
      // The hint ring names what the next tap on each face fires.
      hint.textContent = face?.name ?? "";
      hint.hidden = face === null;
    });
  }

  /** Copies each shown slot's live state (locked, cooldown sweep and seconds, resource, range). */
  #mirrorSlots(): void {
    this.#sources.forEach((source, index) => {
      const entry = this.#faces[index];
      if (!source || !entry) {
        return;
      }
      for (const name of MIRRORED_DATA) {
        const value = source.getAttribute(name);
        if (value === null) {
          entry.removeAttribute(name);
        } else if (entry.getAttribute(name) !== value) {
          entry.setAttribute(name, value);
        }
      }
      const sweep = source.style.getPropertyValue("--sweep");
      if (entry.style.getPropertyValue("--sweep") !== sweep) {
        entry.style.setProperty("--sweep", sweep);
      }
      const timer = source.querySelector(".slot-timer")?.textContent ?? "";
      const shown = entry.querySelector(".slot-timer");
      if (shown && shown.textContent !== timer) {
        shown.textContent = timer;
      }
    });
  }

  #toggleMenu(): void {
    this.#menu.hidden = !this.#menu.hidden;
  }

  #stickDown(event: PointerEvent): void {
    if (this.#drag) {
      return;
    }
    event.preventDefault();
    try {
      this.#stick.zone.setPointerCapture(event.pointerId);
    } catch {
      // A synthetic or already-ended pointer still steers while it stays over the zone.
    }
    const rect = this.#stick.zone.getBoundingClientRect();
    this.#drag = { pointerId: event.pointerId, x: event.clientX, y: event.clientY };
    this.#stick.base.hidden = false;
    this.#stick.base.style.left = `${event.clientX - rect.left}px`;
    this.#stick.base.style.top = `${event.clientY - rect.top}px`;
    this.#placeKnob(0, 0);
  }

  #stickMove(event: PointerEvent): void {
    const drag = this.#drag;
    if (drag?.pointerId !== event.pointerId) {
      return;
    }
    let dx = event.clientX - drag.x;
    let dy = event.clientY - drag.y;
    const length = Math.hypot(dx, dy);
    if (length > STICK_RADIUS_PX) {
      dx *= STICK_RADIUS_PX / length;
      dy *= STICK_RADIUS_PX / length;
    }
    this.#placeKnob(dx, dy);
  }

  #placeKnob(dx: number, dy: number): void {
    this.#vector = { x: dx / STICK_RADIUS_PX, y: dy / STICK_RADIUS_PX };
    this.#stick.knob.style.transform = `translate(calc(-50% + ${dx}px), calc(-50% + ${dy}px))`;
  }

  /** A held face's finger lifted (`release`) or its pointer was cancelled (`cancel`). */
  #lift(pointerId: number, phase: Exclude<HoldPhase, "press">): void {
    const released = this.#held.lift(pointerId, phase);
    if (released) {
      this.#options.onRelease?.(released.action, released.phase);
    }
  }

  #releaseStick(): void {
    const drag = this.#drag;
    this.#drag = null;
    if (drag && this.#stick.zone.hasPointerCapture?.(drag.pointerId)) {
      this.#stick.zone.releasePointerCapture(drag.pointerId);
    }
    this.#vector = { x: 0, y: 0 };
    this.#stick.base.hidden = true;
  }
}

/**
 * Touch input mode: on while the last pointer was a finger (or the primary pointer is coarse),
 * off after a mouse press, so hybrid laptops keep the desktop layout with a mouse.
 */
export function trackInputMode(root: HTMLElement, target: Window): void {
  const coarse = typeof target.matchMedia === "function" && target.matchMedia("(pointer: coarse)").matches;
  root.dataset.input = coarse ? "touch" : "pointer";
  target.addEventListener("pointerdown", (event) => {
    if (event.pointerType === "touch") {
      root.dataset.input = "touch";
    } else if (event.pointerType === "mouse") {
      root.dataset.input = "pointer";
    }
  }, { capture: true });
}

function element(tag: string, className: string): HTMLElement {
  const node = document.createElement(tag);
  node.className = className;
  return node;
}

/**
 * Touch buttons act on press, never take focus and ignore the later synthetic click. `onPress`
 * gets the pressing pointer, or nothing for keyboard or assistive activation.
 */
function button(className: string, label: string, onPress: (event?: PointerEvent) => void): HTMLButtonElement {
  const node = element("button", className) as HTMLButtonElement;
  node.type = "button";
  node.tabIndex = -1;
  node.textContent = label;
  node.addEventListener("pointerdown", (event) => {
    event.preventDefault();
    if (!node.disabled) {
      onPress(event);
    }
  });
  // Keyboard or assistive activation (no pointer) still works.
  node.addEventListener("click", (event) => {
    if (event.detail === 0) {
      onPress();
    }
  });
  return node;
}
