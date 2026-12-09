import { findEntity, type ResourceKind, type StrikeAim, type StrikeHeight, type StrikeSide, type ProjectionView } from "../../replication";
import type { ContentCatalog } from "../catalog";
import { artworkOf, glyphOf } from "./ability-presentation";
import { ActionBarCache, resourceName, sweepDegrees, tooltipText, type SlotState } from "./ability-state";
import { panelViews, type AuraRow, type AuraRows } from "./panel-views";
import { BlowClock, castBarView, predictedStart, type PredictedStart } from "./cast-bar";
import { HEROIC_STRIKE_ABILITY } from "./directed-strike";
import { CombatTextFeed, INTERRUPT_FLASH_MS, combatTextMs, maxFloatingTexts, viewerInterrupted } from "./combat-text";
import { hudTexts } from "./hud-texts";

/** The aim and guard grids' layout, built before the WASM module loads: high row first, left column first. */
const AIM_ROWS: readonly StrikeHeight[] = ["high", "middle", "low"];
const AIM_COLUMNS: readonly StrikeSide[] = ["left", "centre", "right"];

/**
 * The class kit's DOM: action bar, player and target frames with auras, both cast bars and the
 * floating combat text. Every value comes from the decoded projection and the exported catalog;
 * the only output is `onUse` / `onCancel` intent, which the zone validates. Elements are written
 * only when their value changes.
 */
export type ClassHudCallbacks = { onUse: (slot: number) => void };

const SVG = "http://www.w3.org/2000/svg";
const LONG_PRESS_MS = 450;
const TOOLTIP_MARGIN_PX = 8;
/** Slots 1–10, then the Shift row 11–20 (#294). */
const KEYBIND_LABELS = ["1", "2", "3", "4", "5", "6", "7", "8", "9", "0", "⇧1", "⇧2", "⇧3", "⇧4", "⇧5", "⇧6", "⇧7", "⇧8", "⇧9", "⇧0"] as const;

function part<T extends HTMLElement>(root: HTMLElement, name: string): T {
  const element = root.querySelector<T>(`[data-part="${name}"]`);
  if (!element) {
    throw new Error(`The class HUD is missing ${name}`);
  }
  return element;
}

function setText(element: HTMLElement, text: string): void {
  if (element.textContent !== text) {
    element.textContent = text;
  }
}

function setStyle(element: HTMLElement, name: string, value: string): void {
  if (element.style.getPropertyValue(name) !== value) {
    element.style.setProperty(name, value);
  }
}

function setData(element: HTMLElement, name: string, value: string | null): void {
  if (value === null) {
    if (element.hasAttribute(`data-${name}`)) {
      element.removeAttribute(`data-${name}`);
    }
  } else if (element.getAttribute(`data-${name}`) !== value) {
    element.setAttribute(`data-${name}`, value);
  }
}

function glyphElement(glyph: string, accent: string): SVGSVGElement {
  const svg = document.createElementNS(SVG, "svg");
  svg.setAttribute("viewBox", "0 0 24 24");
  svg.setAttribute("aria-hidden", "true");
  svg.setAttribute("focusable", "false");
  const path = document.createElementNS(SVG, "path");
  path.setAttribute("d", glyph);
  path.setAttribute("fill", accent);
  path.setAttribute("fill-rule", "evenodd");
  svg.append(path);
  return svg;
}

type SlotElements = {
  button: HTMLButtonElement;
  keybind: HTMLElement;
  /** The directed-strike binding hint on the Heroic Strike slot (Atlas 5.2.57). */
  alt: HTMLElement | null;
  timer: HTMLElement;
  unlock: HTMLElement;
};

const RESOURCE_CLASS: Record<ResourceKind, string> = { rage: "rage", focus: "focus", mana: "mana", faith: "faith" };

export class ClassHud {
  readonly #callbacks: ClassHudCallbacks;
  readonly #bar: HTMLElement;
  readonly #tooltip: HTMLElement;
  readonly #cast: { root: HTMLElement; fill: HTMLElement; name: HTMLElement; time: HTMLElement; mark: HTMLElement };
  readonly #player: { name: HTMLElement; health: HTMLElement; healthText: HTMLElement; resource: HTMLElement; resourceText: HTMLElement; buffs: HTMLElement; debuffs: HTMLElement };
  readonly #target: { root: HTMLElement; name: HTMLElement; health: HTMLElement; healthText: HTMLElement; buffs: HTMLElement; debuffs: HTMLElement; cast: HTMLElement; castFill: HTMLElement; castName: HTMLElement };
  readonly #text: HTMLElement;
  readonly #floating: { element: HTMLElement; until: number }[] = [];
  readonly #auraSignatures = new Map<HTMLElement, string>();
  #slots: SlotElements[] = [];
  #slotKey = "";
  /** The action bar of the projection and catalog the slots show (#1091). */
  readonly #barStates = new ActionBarCache();
  #barCatalog: ContentCatalog | null = null;
  #longPress: { slot: number; timer: ReturnType<typeof setTimeout> } | null = null;
  #suppressClick = false;
  #lastPointerType = "";
  #interruptUntil = 0;
  #tick = -1n;
  /** The shared combat-text rules (#1234), made with the first projection, once Wasm is loaded. */
  #feed: CombatTextFeed | null = null;
  /** When the target's pending blow lands (#1770), for the cast bar's timing mark. */
  #blows: BlowClock | null = null;
  #catalog: ContentCatalog | null = null;
  #latest: ProjectionView | null = null;
  /** Labels of the directed-strike action's working bindings; empty when unbound. */
  #directedLabels: readonly string[] = [];
  #tooltipIndex: number | null = null;
  /** Each slot's state in the projection the bar shows, which the open tooltip reads (#1647). */
  #slotStates: readonly SlotState[] = [];
  /** Whether a predicted start's global cooldown sweeps the ready slots (#1764). */
  #predictedSweep = false;
  /** The availability line and note the open tooltip shows, so a projection that changes them redraws it. */
  #tooltipLine = "";
  readonly #aim: { root: HTMLElement; cells: HTMLElement[] };
  readonly #guard: { root: HTMLElement; cells: HTMLElement[]; label: HTMLElement };

  constructor(root: HTMLElement, callbacks: ClassHudCallbacks) {
    this.#callbacks = callbacks;
    this.#bar = part(root, "action-bar");
    this.#tooltip = part(root, "tooltip");
    this.#cast = { root: part(root, "cast"), fill: part(root, "cast-fill"), name: part(root, "cast-name"), time: part(root, "cast-time"), mark: part(root, "cast-mark") };
    this.#player = {
      name: part(root, "player-name"), health: part(root, "player-health"), healthText: part(root, "player-health-text"),
      resource: part(root, "player-resource"), resourceText: part(root, "player-resource-text"),
      buffs: part(root, "player-buffs"), debuffs: part(root, "player-debuffs"),
    };
    this.#target = {
      root: part(root, "target"), name: part(root, "target-name"), health: part(root, "target-health"),
      healthText: part(root, "target-health-text"), buffs: part(root, "target-buffs"), debuffs: part(root, "target-debuffs"),
      cast: part(root, "target-cast"), castFill: part(root, "target-cast-fill"), castName: part(root, "target-cast-name"),
    };
    this.#text = part(root, "combat-text");
    // The held directed-strike aim: a 3 × 3 grid, high row first, left column first.
    const aimRoot = document.createElement("div");
    aimRoot.className = "strike-aim";
    aimRoot.dataset.part = "strike-aim";
    aimRoot.setAttribute("aria-hidden", "true");
    aimRoot.hidden = true;
    const cells = AIM_ROWS.flatMap((height) => AIM_COLUMNS.map((side) => {
      const cell = document.createElement("span");
      cell.dataset.aim = `${height}-${side}`;
      return cell;
    }));
    aimRoot.append(...cells);
    root.append(aimRoot);
    this.#aim = { root: aimRoot, cells };
    // The zone's guard (#156): high, middle and low lanes top to bottom, and its state in words.
    const guardRoot = document.createElement("div");
    guardRoot.className = "shield-guard";
    guardRoot.dataset.part = "shield-guard";
    guardRoot.setAttribute("role", "status");
    guardRoot.hidden = true;
    const guardCells = AIM_ROWS.map((height) => {
      const cell = document.createElement("span");
      cell.dataset.lane = height;
      return cell;
    });
    const guardLabel = document.createElement("em");
    guardRoot.append(...guardCells, guardLabel);
    root.append(guardRoot);
    this.#guard = { root: guardRoot, cells: guardCells, label: guardLabel };
    // The HUD itself ignores pointers, so a tap anywhere outside the action bar (the world canvas,
    // other controls) dismisses a touch tooltip through the document.
    root.ownerDocument.addEventListener("pointerdown", (event) => {
      if (!(event.target instanceof Element) || !this.#bar.contains(event.target)) {
        this.#hideTooltip();
      }
    }, true);
  }

  /**
   * The directed-strike action's current working bindings (from `input-bindings`); the Heroic
   * Strike slot's hint and tooltip show them, or say the action is unbound.
   */
  setDirectedBinding(labels: readonly string[]): void {
    if (labels.join("\u0000") === this.#directedLabels.join("\u0000")) {
      return;
    }
    this.#directedLabels = [...labels];
    for (const slot of this.#slots) {
      this.#paintDirectedHint(slot);
    }
    if (this.#tooltipIndex !== null) {
      this.#tooltipFor(this.#tooltipIndex);
    }
  }

  /** Shows the held aim, or hides it with null. */
  showStrikeAim(aim: StrikeAim | null): void {
    const key = aim ? `${aim.height}-${aim.side}` : null;
    this.#aim.root.hidden = key === null;
    for (const cell of this.#aim.cells) {
      setData(cell, "on", cell.dataset.aim === key ? "true" : null);
    }
  }

  #paintDirectedHint(slot: SlotElements): void {
    const index = this.#slots.indexOf(slot);
    const name = this.#catalog?.abilities.get(Number(slot.button.dataset.ability))?.name ?? "Ability";
    const directed = slot.alt === null
      ? ""
      : this.#directedLabels.length > 0
        ? `; hold ${this.#directedLabels[0]} and aim to strike directed`
        : "; directed strike unbound";
    slot.button.setAttribute("aria-label", `${name} (key ${KEYBIND_LABELS[index] ?? ""}${directed})`);
    if (slot.alt) {
      setText(slot.alt, this.#directedLabels[0] ?? "");
      slot.alt.hidden = this.#directedLabels.length === 0;
    }
  }

  /** Changes whenever the hotbar's abilities do, for mirrors such as the touch face buttons. */
  get slotKey(): string {
    return this.#slotKey;
  }

  /** Each hotbar slot's ability name and its action-bar button, which touch face buttons mirror (#434). */
  slotFaces(): { name: string; source: HTMLButtonElement }[] {
    return this.#slots.map((slot) => ({
      name: this.#catalog?.abilities.get(Number(slot.button.dataset.ability))?.name ?? "Ability",
      source: slot.button,
    }));
  }

  /** Clears everything for a new session. */
  reset(): void {
    this.#cancelLongPress();
    this.#hideTooltip();
    this.#bar.replaceChildren();
    this.#slots = [];
    this.#slotStates = [];
    this.#slotKey = "";
    this.#barStates.reset();
    this.#barCatalog = null;
    this.#interruptUntil = 0;
    this.#tick = -1n;
    this.#feed?.reset();
    this.#latest = null;
    this.#catalog = null;
    for (const entry of this.#floating.splice(0)) {
      entry.element.remove();
    }
    this.#auraSignatures.clear();
    for (const container of [this.#player.buffs, this.#player.debuffs, this.#target.buffs, this.#target.debuffs]) {
      container.replaceChildren();
    }
    this.#cast.root.hidden = true;
    this.#target.root.hidden = true;
  }

  /** Reads one received projection's events once, however many frames show it. */
  receive(snapshot: ProjectionView, now: number): void {
    if (snapshot.tick <= this.#tick) {
      return;
    }
    this.#tick = snapshot.tick;
    if (viewerInterrupted(snapshot)) {
      this.#interruptUntil = now + INTERRUPT_FLASH_MS;
    }
    this.#blows ??= new BlowClock();
    this.#blows.observe(snapshot);
    this.#feed ??= new CombatTextFeed();
    for (const text of this.#feed.observe(snapshot)) {
      this.#floatText(text.kind, text.text, now);
    }
  }

  /** Redraws the frames, bars and slots from the newest projection. */
  update(snapshot: ProjectionView, catalog: ContentCatalog, now: number, combat?: Float64Array): void {
    this.#catalog = catalog;
    this.#latest = snapshot;
    this.#updateBar(snapshot, catalog);
    const resource = combat?.[9] ?? -1;
    this.#updatePlayer(snapshot, resource >= 0 ? resource : undefined);
    const target = snapshot.viewer.target;
    const health = combat?.[8] ?? -1;
    this.#updateTarget(snapshot, catalog, target?.kind === "creature" && target.id === combat?.[6] && health >= 0
      ? health : undefined, combat?.[7] !== undefined && combat[7] >= 0 ? combat[7] : undefined);
    // A pressed ability shows its cast and the global cooldown before the zone answers (#1764).
    const predicted = predictedStart(combat);
    this.#paintPredictedCooldown(predicted);
    this.#updateCast(snapshot, catalog, now, predicted);
    this.#updateGuard(snapshot);
    this.#expireText(now);
  }

  /** Shows the lane the zone holds and whether it protects, is suspended (airborne, stunned) or broken. */
  #updateGuard(snapshot: ProjectionView): void {
    // The shared unit-frame guard rule (#1231), the native client's.
    const shown = hudTexts(snapshot).guard;
    this.#guard.root.hidden = shown === null;
    setData(this.#guard.root, "state", shown?.state ?? null);
    for (const cell of this.#guard.cells) {
      setData(cell, "on", cell.dataset.lane === shown?.lane ? "true" : null);
    }
    setText(this.#guard.label, shown?.label ?? "");
  }

  #updateBar(snapshot: ProjectionView, catalog: ContentCatalog): void {
    if (catalog !== this.#barCatalog) {
      this.#barCatalog = catalog;
      this.#barStates.reset();
    }
    // The slots already show this projection: nothing on the bar can differ (#1091).
    const states = this.#barStates.changed(snapshot);
    if (!states) {
      return;
    }
    const key = states.map((state) => state.ability).join(",");
    if (key !== this.#slotKey) {
      this.#slotKey = key;
      this.#buildSlots(states.map((state) => state.ability), catalog);
    }
    this.#slotStates = states;
    states.forEach((state, index) => {
      const slot = this.#slots[index];
      if (slot) {
        this.#paintSlot(slot, state);
      }
    });
    // An open tooltip follows cooldowns, resource and range as they change (#1647).
    const open = this.#tooltipIndex;
    if (open !== null && tooltipLineKey(states[open]) !== this.#tooltipLine) {
      this.#tooltipFor(open);
    }
  }

  /**
   * A predicted start's global cooldown (#1764) sweeps every slot the projection shows ready, as
   * `mmorpg-client-model`'s `ability_start::predict_cooldowns` does natively; once it ends the
   * slots show their projected state again.
   */
  #paintPredictedCooldown(predicted: PredictedStart | null): void {
    const cooldown = predicted?.cooldown ?? null;
    if (!cooldown && !this.#predictedSweep) {
      return;
    }
    this.#predictedSweep = cooldown !== null;
    this.#slotStates.forEach((state, index) => {
      const slot = this.#slots[index];
      if (!slot || state.cooldown) {
        return;
      }
      if (cooldown) {
        setData(slot.button, "gcd", "true");
        setStyle(slot.button, "--sweep", `${sweepDegrees(cooldown.remaining, cooldown.total).toFixed(1)}deg`);
      } else {
        this.#paintSlot(slot, state);
      }
    });
  }

  #buildSlots(ids: readonly number[], catalog: ContentCatalog): void {
    this.#cancelLongPress();
    this.#hideTooltip();
    this.#slots = ids.map((id, index) => {
      const ability = catalog.abilities.get(id);
      const { glyph, accent } = glyphOf(id);
      const button = document.createElement("button");
      button.type = "button";
      button.className = "action-slot";
      button.tabIndex = -1;
      button.dataset.slot = String(index + 1);
      button.dataset.ability = String(id);
      button.setAttribute("aria-label", `${ability?.name ?? "Ability"} (key ${KEYBIND_LABELS[index]})`);
      const icon = document.createElement("span");
      icon.className = "slot-icon";
      const artwork = artworkOf(id);
      if (artwork) {
        const image = document.createElement("img");
        image.src = artwork.regular;
        image.srcset = `${artwork.regular} 1x, ${artwork.highDpi} 2x`;
        image.alt = "";
        image.setAttribute("aria-hidden", "true");
        image.draggable = false;
        image.decoding = "async";
        image.width = 64;
        image.height = 64;
        icon.append(image);
      } else {
        icon.append(glyphElement(glyph, accent));
      }
      const sweep = document.createElement("span");
      sweep.className = "slot-sweep";
      const keybind = document.createElement("kbd");
      keybind.className = "slot-key";
      keybind.textContent = KEYBIND_LABELS[index] ?? "";
      const timer = document.createElement("span");
      timer.className = "slot-timer";
      const unlock = document.createElement("span");
      unlock.className = "slot-unlock";
      button.append(icon, sweep, keybind, timer, unlock);
      let alt: HTMLElement | null = null;
      if (id === HEROIC_STRIKE_ABILITY) {
        alt = document.createElement("kbd");
        alt.className = "slot-alt";
        alt.title = "Directed Heroic Strike: hold, aim with the pointer, release";
        button.append(alt);
      }
      // A pressed slot must not take focus: Space and Enter would then activate it instead of jumping.
      button.addEventListener("mousedown", (event) => event.preventDefault());
      button.addEventListener("click", () => {
        if (this.#suppressClick) {
          this.#suppressClick = false;
          return;
        }
        this.#callbacks.onUse(index + 1);
      });
      button.addEventListener("contextmenu", (event) => {
        event.preventDefault();
        if (this.#lastPointerType === "touch") {
          // A touch long press: keep (or open) the tooltip the long-press timer shows, and swallow
          // this gesture's click.
          this.#cancelLongPress();
          this.#suppressClick = true;
          this.#showTooltip(index);
          return;
        }
        // A mouse hover has usually opened it already; right-click keeps it open.
        this.#showTooltip(index);
      });
      button.addEventListener("pointerenter", (event) => {
        if (event.pointerType === "mouse") {
          this.#showTooltip(index);
        }
      });
      button.addEventListener("pointerleave", (event) => {
        if (event.pointerType === "mouse") {
          this.#hideTooltip();
        }
      });
      button.addEventListener("pointerdown", (event) => {
        // A new gesture: a click swallowed for an earlier long press (or never delivered) is over.
        this.#lastPointerType = event.pointerType;
        this.#suppressClick = false;
        if (event.pointerType === "touch") {
          this.#cancelLongPress();
          this.#longPress = {
            slot: index,
            timer: setTimeout(() => {
              this.#longPress = null;
              this.#suppressClick = true;
              this.#showTooltip(index);
            }, LONG_PRESS_MS),
          };
        }
      });
      for (const end of ["pointerup", "pointercancel", "pointerleave"] as const) {
        button.addEventListener(end, (event) => {
          if (event.pointerType === "touch") {
            this.#cancelLongPress();
          }
        });
      }
      return { button, keybind, timer, unlock, alt };
    });
    this.#bar.replaceChildren(...this.#slots.map((slot) => slot.button));
    for (const slot of this.#slots) {
      this.#paintDirectedHint(slot);
    }
  }

  #paintSlot(slot: SlotElements, state: SlotState): void {
    const { button } = slot;
    setData(button, "state", !state.learned ? "locked" : state.casting ? "casting" : state.cooldown?.kind === "cooldown" ? "cooldown" : "ready");
    setData(button, "resource", state.learned && state.resourceShort ? "short" : null);
    setData(button, "range", state.learned && state.outOfRange ? "out" : null);
    setData(button, "gcd", state.cooldown?.kind === "gcd" ? "true" : null);
    // A stagger or a fall holds every action (#1627).
    setData(button, "held", state.held ? "true" : null);
    // A combo whose condition holds on the target (#1771) rims the slot.
    setData(button, "combo", state.learned && state.comboReady ? "ready" : null);
    const degrees = state.cooldown ? sweepDegrees(state.cooldown.remaining, state.cooldown.total) : 0;
    setStyle(button, "--sweep", `${degrees.toFixed(1)}deg`);
    const seconds = state.cooldown?.seconds ?? null;
    setText(slot.timer, seconds === null ? "" : String(seconds));
    // The lesson and badge are the shared slot labels (#1231).
    setData(button, "lesson", state.lessonNote);
    setText(slot.unlock, state.badge);
  }

  #tooltipFor(index: number): void {
    const snapshot = this.#latest;
    const catalog = this.#catalog;
    const button = this.#slots[index]?.button;
    const id = Number(button?.dataset.ability);
    const ability = catalog?.abilities.get(id);
    if (!snapshot || !catalog || !button || !ability) {
      return;
    }
    const state = this.#slotStates[index] ?? null;
    this.#tooltipLine = tooltipLineKey(state);
    const tip = tooltipText(ability, catalog, state);
    const tooltip = this.#tooltip;
    tooltip.replaceChildren();
    const title = document.createElement("strong");
    title.textContent = tip.title;
    tooltip.append(title);
    for (const line of tip.lines) {
      const row = document.createElement("span");
      row.textContent = line;
      tooltip.append(row);
    }
    if (tip.description) {
      const description = document.createElement("p");
      description.textContent = tip.description;
      tooltip.append(description);
    }
    // Its combos (#1771), the shared lines `mmorpg-client-model` words.
    for (const line of tip.combos) {
      const combo = document.createElement("span");
      combo.className = "tooltip-combo";
      combo.textContent = line;
      tooltip.append(combo);
    }
    if (id === HEROIC_STRIKE_ABILITY) {
      // One ability, two inputs: the directed mode shares this slot's Rage, cooldowns and unlock.
      const directed = document.createElement("span");
      directed.className = "tooltip-directed";
      const key = this.#directedLabels[0];
      directed.textContent = key
        ? `Directed: hold ${key}, move the pointer left/right and up (high) or down (low), release to strike. Same Rage and cooldowns.`
        : "Directed strike: unbound. Assign it in Settings › Controls.";
      tooltip.append(directed);
    }
    // The shared availability line (#1647): trainer or unlock guidance, a cooldown, a short resource or the range.
    if (tip.availability) {
      const availability = document.createElement("em");
      availability.className = "tooltip-availability";
      availability.textContent = tip.availability;
      tooltip.append(availability);
    }
    if (tip.note) {
      const note = document.createElement("em");
      note.textContent = tip.note;
      tooltip.append(note);
    }
    tooltip.hidden = false;
    const barBox = this.#bar.getBoundingClientRect();
    const box = button.getBoundingClientRect();
    // Centred over the slot, but kept inside the viewport on narrow screens.
    const half = tooltip.offsetWidth / 2;
    const viewport = tooltip.ownerDocument.documentElement.clientWidth;
    const centre = Math.min(Math.max(box.left + box.width / 2, half + TOOLTIP_MARGIN_PX), viewport - half - TOOLTIP_MARGIN_PX);
    tooltip.style.left = `${centre - barBox.left}px`;
  }

  #showTooltip(index: number): void {
    this.#tooltipIndex = index;
    this.#tooltipFor(index);
  }

  #hideTooltip(): void {
    this.#tooltipIndex = null;
    this.#tooltip.hidden = true;
  }

  #cancelLongPress(): void {
    if (this.#longPress) {
      clearTimeout(this.#longPress.timer);
      this.#longPress = null;
    }
  }

  #updatePlayer(snapshot: ProjectionView, provisionalResource?: number): void {
    const viewer = snapshot.viewer;
    const className = viewer.classChoice?.classId;
    setText(this.#player.name, `${className ? className[0]!.toUpperCase() + className.slice(1) : "Adventurer"} · Lv ${viewer.level}`);
    this.#fillBar(this.#player.health, viewer.health, viewer.maxHealth);
    setText(this.#player.healthText, `${viewer.health} / ${viewer.maxHealth}`);
    const resource = viewer.resource;
    this.#player.resource.parentElement!.hidden = resource === null;
    if (resource) {
      setData(this.#player.resource.parentElement!, "resource", RESOURCE_CLASS[resource.kind]);
      this.#fillBar(this.#player.resource, provisionalResource ?? resource.value, resource.max);
      setText(this.#player.resourceText, `${resourceName(resource.kind)} ${provisionalResource === undefined ? resource.value : `≈${Math.round(provisionalResource)}`} / ${resource.max}`);
    }
    this.#renderAuras(this.#player.buffs, this.#player.debuffs, panelViews(snapshot).playerAuras);
  }

  #fillBar(fill: HTMLElement, value: number, max: number): void {
    const share = max > 0 ? Math.min(1, Math.max(0, value / max)) : 0;
    setStyle(fill, "--fill", `${(share * 100).toFixed(1)}%`);
    fill.parentElement?.setAttribute("aria-valuenow", String(value));
    fill.parentElement?.setAttribute("aria-valuemax", String(max));
  }

  #updateTarget(snapshot: ProjectionView, catalog: ContentCatalog, provisionalHealth?: number, provisionalDamage?: number): void {
    const target = snapshot.viewer.target;
    const units = snapshot.units;
    const record = findEntity(snapshot, target);
    const frame = this.#target;
    frame.root.hidden = target === null;
    if (target === null) {
      return;
    }
    // The heading and the out-of-sight / dead state are the shared unit-frame rules (#1231).
    const texts = hudTexts(snapshot);
    setText(frame.name, texts.targetTitle ?? "");
    const shown = texts.targetStatus === null && record >= 0;
    // The nameplates' colours (#1651): whose side the target is on, and whether another player claimed it.
    const kind = record >= 0 ? units.kind(record) : null;
    const tone = kind === null ? null : units.has(record, "hostile") ? "hostile"
      : kind === "npc" ? "npc" : kind === "player" ? "player" : "neutral";
    setData(frame.root, "tone", tone);
    setData(frame.root, "tapped", record >= 0 && units.has(record, "tappedByOther") ? "true" : null);
    const percent = shown ? units.healthPercent(record) : 0;
    setStyle(frame.health, "--fill", `${shown ? provisionalHealth ?? percent : percent}%`);
    frame.health.parentElement?.setAttribute("aria-valuenow", String(percent));
    const estimate = provisionalHealth === undefined ? `${percent}%`
      : `≈${Math.round(provisionalHealth)}%${provisionalDamage === undefined ? "" : ` (−${provisionalDamage} estimated)`}`;
    setText(frame.healthText, texts.targetStatus ?? estimate);
    this.#renderAuras(frame.buffs, frame.debuffs, panelViews(snapshot).targetAuras);
    const cast = snapshot.targetDetail.cast;
    frame.cast.hidden = cast === null;
    if (cast) {
      const view = castBarView(cast, catalog);
      setText(frame.castName, view.name);
      setStyle(frame.castFill, "--fill", `${(view.fill * 100).toFixed(1)}%`);
      setData(frame.cast, "channel", view.channel ? "true" : null);
    }
  }

  #updateCast(snapshot: ProjectionView, catalog: ContentCatalog, now: number, predicted: PredictedStart | null): void {
    const cast = snapshot.viewer.cast ?? predicted?.cast ?? null;
    const flashing = now < this.#interruptUntil;
    const view = this.#cast;
    view.root.hidden = cast === null && !flashing;
    setData(view.root, "interrupted", cast === null && flashing ? "true" : null);
    if (cast) {
      const bar = castBarView(cast, catalog);
      setData(view.root, "channel", bar.channel ? "true" : null);
      setText(view.name, bar.name);
      setText(view.time, `${bar.remaining}s`);
      setStyle(view.fill, "--fill", `${(bar.fill * 100).toFixed(1)}%`);
      // Whether the cast finishes in time to dodge the target's pending blow (#1770).
      const timing = this.#blows?.timing(snapshot) ?? null;
      view.mark.hidden = timing === null;
      setData(view.mark, "timing", timing?.kind ?? null);
      setStyle(view.mark, "--at", `${((timing?.kind === "blow" ? timing.at : 1) * 100).toFixed(1)}%`);
    } else if (flashing) {
      setText(view.name, "Interrupted");
      view.mark.hidden = true;
      setText(view.time, "");
      setStyle(view.fill, "--fill", "100%");
    }
  }

  /** A unit frame's auras as `mmorpg-client-model`'s `hud::aura_rows` orders and words them (#1280). */
  #renderAuras(buffs: HTMLElement, debuffs: HTMLElement, rows: AuraRows): void {
    this.#renderAuraRow(buffs, rows.buffs);
    this.#renderAuraRow(debuffs, rows.debuffs);
  }

  #renderAuraRow(container: HTMLElement, auras: readonly AuraRow[]): void {
    const signature = auras.map((aura) => `${aura.ability}:${aura.label}`).join("|");
    if (this.#auraSignatures.get(container) === signature) {
      return;
    }
    this.#auraSignatures.set(container, signature);
    container.replaceChildren(...auras.map((aura) => {
      const { glyph, accent } = glyphOf(aura.ability);
      const icon = document.createElement("span");
      icon.className = "aura-icon";
      icon.dataset.polarity = aura.polarity;
      icon.dataset.ability = String(aura.ability);
      icon.title = aura.label;
      icon.setAttribute("role", "img");
      icon.setAttribute("aria-label", aura.label);
      const timer = document.createElement("span");
      timer.className = "aura-timer";
      timer.textContent = aura.timer;
      icon.append(glyphElement(glyph, accent), timer);
      return icon;
    }));
  }

  #floatText(kind: string, text: string, now: number): void {
    const element = document.createElement("span");
    element.className = `combat-text-entry ct-${kind}`;
    element.textContent = text;
    element.style.setProperty("--drift", `${(this.#floating.length % 5 - 2) * 1.1}rem`);
    // The rise lasts the shared lifetime (mmorpg-client-model's COMBAT_TEXT_MS), not a CSS copy.
    element.style.animationDuration = `${combatTextMs()}ms`;
    this.#text.append(element);
    this.#floating.push({ element, until: now + combatTextMs() });
    while (this.#floating.length > maxFloatingTexts()) {
      this.#floating.shift()?.element.remove();
    }
  }

  #expireText(now: number): void {
    while (this.#floating[0] && this.#floating[0].until <= now) {
      this.#floating.shift()?.element.remove();
    }
  }
}

/** What an open tooltip's live lines depend on: the slot's availability line and practice note (#1647). */
function tooltipLineKey(state: SlotState | null | undefined): string {
  return `${state?.availability ?? ""}\u0000${state?.learned ? state.lessonNote ?? "" : ""}`;
}
