/**
 * The browser HUD's arrangement and **Edit HUD** (#1650, Atlas 5.2.i1650).
 *
 * Each HUD panel keeps its markup and its CSS Grid/Flexbox contents. A panel at its default
 * anchor and scale keeps the stylesheet's responsive placement; a moved or scaled one becomes a
 * fixed, positioned outer container at the place the shared rule (`hud-layout.ts`) gives,
 * clamped inside the viewport. Window resizes and panels that change size re-place it.
 *
 * Edit HUD lays a full-window layer over the world and HUD, so a drag never reaches the canvas,
 * the camera or an ability button: labelled handles over every panel (placeholders for the
 * target frame and party), keyboard nudging on a focused handle, and a toolbar with visibility,
 * scales, opacity, Save, Cancel and Reset HUD to defaults. Edits are a draft until saved; the
 * world keeps running.
 */
import {
  defaultLayout, effectiveScale, HUD_PANEL_SELECTORS, hudWidgets, layoutFromValues, moveTo, panelPosition, placementOf, shown,
  withPlacement, type HudLayout, type HudWidgetId, type HudWidgetInfo,
} from "./hud-layout";
import type { SettingValue } from "@moritzbrantner/settings-browser";
import { wasm } from "../wasm";

export type HudEditorHost = {
  /** Stores `layout` as User preferences; returns why it could not be saved, or `null`. */
  save(layout: HudLayout): string | null;
  /** Edit HUD opened or closed: while open it owns pointer and keyboard. */
  onEditingChange(editing: boolean): void;
};

/** The inline properties a placed panel sets, cleared before measuring its stylesheet place. */
const PLACED = ["position", "left", "top", "right", "bottom", "margin", "transform", "transform-origin"] as const;

function viewport(): { width: number; height: number } {
  return { width: document.documentElement.clientWidth, height: document.documentElement.clientHeight };
}

export class HudArrangement {
  readonly #host: HudEditorHost;
  readonly #observer: ResizeObserver;
  readonly #sizes = new Map<Element, string>();
  #values: Readonly<Record<string, SettingValue>> = {};
  #saved: HudLayout | null = null;
  #enabled = false;
  #editor: HudEditor | null = null;

  constructor(host: HudEditorHost) {
    this.#host = host;
    // A panel whose contents grow (a longer party, a new quest line) is placed again.
    this.#observer = new ResizeObserver((entries) => {
      let changed = false;
      for (const entry of entries) {
        const size = `${entry.contentRect.width}x${entry.contentRect.height}`;
        if (this.#sizes.get(entry.target) !== size) { this.#sizes.set(entry.target, size); changed = true; }
      }
      if (changed) { this.apply(); }
    });
    window.addEventListener("resize", () => this.apply());
  }

  /** The stored `hud.*` values changed (Settings, an import, a save). */
  setValues(values: Readonly<Record<string, SettingValue>>): void {
    this.#values = values;
    this.#saved = null;
    this.apply();
  }

  /** The world UI shows (and `mmorpg-wasm` is loaded): arrange the HUD from now on. */
  enable(): void {
    this.#enabled = true;
    this.apply();
  }

  get editing(): boolean {
    return this.#editor !== null;
  }

  /** The arrangement drawn now: Edit HUD's draft while it is open. */
  layout(): HudLayout {
    if (this.#editor) { return this.#editor.draft; }
    this.#saved ??= layoutFromValues(this.#values);
    return this.#saved;
  }

  /** Places every panel for the current layout and window. */
  apply(): void {
    if (!this.#enabled) { return; }
    const layout = this.layout();
    document.documentElement.style.setProperty("--hud-panel-opacity", String(layout.panelOpacity));
    for (const widget of hudWidgets()) {
      const element = document.querySelector<HTMLElement>(HUD_PANEL_SELECTORS[widget.id]);
      if (!element) { continue; }
      element.toggleAttribute("data-hud-hidden", !shown(layout, widget));
      this.#place(element, widget.id, layout);
      this.#observer.observe(element);
    }
    this.#editor?.refresh();
  }

  #place(element: HTMLElement, id: HudWidgetId, layout: HudLayout): void {
    for (const property of PLACED) { element.style.removeProperty(property); }
    element.removeAttribute("data-hud-placed");
    const scale = effectiveScale(layout, id);
    const natural = element.getBoundingClientRect();
    const box = panelPosition(placementOf(layout, id), scale, natural, { width: element.offsetWidth, height: element.offsetHeight }, viewport());
    if (!box) { return; }
    element.setAttribute("data-hud-placed", "");
    element.style.setProperty("position", "fixed");
    element.style.setProperty("left", `${box.left}px`);
    element.style.setProperty("top", `${box.top}px`);
    element.style.setProperty("right", "auto");
    element.style.setProperty("bottom", "auto");
    element.style.setProperty("margin", "0");
    element.style.setProperty("transform", scale === 1 ? "none" : `scale(${scale})`);
    element.style.setProperty("transform-origin", "0 0");
  }

  /** Opens Edit HUD over the saved arrangement (game menu → Edit HUD). */
  beginEdit(): void {
    if (this.#editor || !this.#enabled) { return; }
    this.#editor = new HudEditor(this, this.layout());
    document.documentElement.toggleAttribute("data-hud-editing", true);
    this.#host.onEditingChange(true);
    this.apply();
    this.#editor.focus();
  }

  /** Closes Edit HUD, discarding its draft. */
  cancelEdit(): void {
    if (!this.#editor) { return; }
    this.#editor.dispose();
    this.#editor = null;
    document.documentElement.removeAttribute("data-hud-editing");
    this.apply();
    this.#host.onEditingChange(false);
  }

  /** Edit HUD's draft changed. */
  edited(): void {
    this.apply();
  }

  /** Save: the draft becomes User preferences; Edit HUD stays open if saving failed. */
  save(layout: HudLayout): string | null {
    const problem = this.#host.save(layout);
    if (problem === null) { this.cancelEdit(); }
    return problem;
  }
}

/** Edit HUD's layer: handles over the panels and the toolbar. */
class HudEditor {
  draft: HudLayout;
  #selected: HudWidgetId = "player_frame";
  readonly #arrangement: HudArrangement;
  readonly #layer: HTMLElement;
  readonly #handles = new Map<HudWidgetId, HTMLButtonElement>();
  readonly #toolbar: Toolbar;
  readonly #onKey = (event: KeyboardEvent) => {
    if (event.key !== "Escape") { return; }
    event.preventDefault();
    event.stopPropagation();
    // After this key is handled, so the world never sees an Escape with Edit HUD closed.
    setTimeout(() => this.#arrangement.cancelEdit(), 0);
  };

  constructor(arrangement: HudArrangement, layout: HudLayout) {
    this.#arrangement = arrangement;
    this.draft = layout;
    this.#layer = document.createElement("div");
    this.#layer.className = "hud-editor";
    this.#layer.setAttribute("role", "group");
    this.#layer.setAttribute("aria-label", "Edit HUD");
    for (const widget of hudWidgets()) {
      const handle = this.#handle(widget);
      this.#handles.set(widget.id, handle);
      this.#layer.append(handle);
    }
    this.#toolbar = new Toolbar(this);
    this.#layer.append(this.#toolbar.element);
    document.body.append(this.#layer);
    window.addEventListener("keydown", this.#onKey, { capture: true });
  }

  get selected(): HudWidgetId {
    return this.#selected;
  }

  focus(): void {
    this.#handles.get(this.#selected)?.focus({ preventScroll: true });
  }

  dispose(): void {
    window.removeEventListener("keydown", this.#onKey, { capture: true });
    this.#layer.remove();
  }

  select(id: HudWidgetId): void {
    this.#selected = id;
    this.refresh();
  }

  update(layout: HudLayout): void {
    this.draft = layout;
    this.#arrangement.edited();
  }

  cancel(): void {
    this.#arrangement.cancelEdit();
  }

  save(): string | null {
    return this.#arrangement.save(this.draft);
  }

  /** Handles follow their panels; the toolbar shows the draft. */
  refresh(): void {
    const [minWidth, minHeight] = wasm.hudLimits().minHandle;
    for (const [id, handle] of this.#handles) {
      const element = document.querySelector<HTMLElement>(HUD_PANEL_SELECTORS[id]);
      const rect = element?.getBoundingClientRect();
      handle.hidden = !rect || rect.width === 0 || rect.height === 0;
      if (rect && !handle.hidden) {
        handle.style.left = `${rect.left}px`;
        handle.style.top = `${rect.top}px`;
        handle.style.width = `${Math.max(rect.width, minWidth)}px`;
        handle.style.height = `${Math.max(rect.height, minHeight)}px`;
      }
      const selected = id === this.#selected;
      handle.classList.toggle("is-selected", selected);
      handle.setAttribute("aria-pressed", String(selected));
    }
    this.#toolbar.refresh();
  }

  /** Moves `id`'s panel so its top left is at (`left`, `top`). */
  #moveTo(id: HudWidgetId, left: number, top: number, size: { width: number; height: number }): void {
    this.update(withPlacement(this.draft, id, moveTo(placementOf(this.draft, id), left, top, size, viewport())));
  }

  #panelRect(id: HudWidgetId): DOMRect | undefined {
    return document.querySelector<HTMLElement>(HUD_PANEL_SELECTORS[id])?.getBoundingClientRect();
  }

  #handle(widget: HudWidgetInfo): HTMLButtonElement {
    const handle = document.createElement("button");
    handle.type = "button";
    handle.className = "hud-handle";
    handle.dataset.hudWidget = widget.id;
    handle.textContent = widget.contextual ? `${widget.label} (shown in context)` : widget.label;
    handle.setAttribute("aria-label", `Move ${widget.label}: drag, or arrow keys; plus and minus scale`);
    handle.addEventListener("focus", () => { if (this.#selected !== widget.id) this.select(widget.id); });
    handle.addEventListener("pointerdown", (event) => {
      if (event.button !== 0) { return; }
      event.preventDefault();
      this.select(widget.id);
      handle.focus({ preventScroll: true });
      const rect = this.#panelRect(widget.id);
      if (!rect) { return; }
      const start = { x: event.clientX, y: event.clientY };
      handle.setPointerCapture(event.pointerId);
      const move = (moved: PointerEvent) => {
        this.#moveTo(widget.id, rect.left + moved.clientX - start.x, rect.top + moved.clientY - start.y, rect);
      };
      const end = () => {
        handle.removeEventListener("pointermove", move);
        handle.removeEventListener("pointerup", end);
        handle.removeEventListener("pointercancel", end);
      };
      handle.addEventListener("pointermove", move);
      handle.addEventListener("pointerup", end);
      handle.addEventListener("pointercancel", end);
    });
    handle.addEventListener("keydown", (event) => {
      const limits = wasm.hudLimits();
      const step = event.shiftKey ? limits.nudgeFast : limits.nudge;
      const arrows: Record<string, [number, number]> = { ArrowLeft: [-step, 0], ArrowRight: [step, 0], ArrowUp: [0, -step], ArrowDown: [0, step] };
      const delta = arrows[event.key];
      const rect = this.#panelRect(widget.id);
      if (delta && rect) {
        event.preventDefault();
        this.#moveTo(widget.id, rect.left + delta[0], rect.top + delta[1], rect);
      } else if (event.key === "+" || event.key === "=" || event.key === "-") {
        event.preventDefault();
        const placement = placementOf(this.draft, widget.id);
        const [min, max] = limits.panelScale;
        const scale = Math.min(max, Math.max(min, placement.scale + (event.key === "-" ? -1 : 1) * limits.scaleStep));
        this.update(withPlacement(this.draft, widget.id, { ...placement, scale }));
      }
    });
    return handle;
  }
}

/** Edit HUD's toolbar: CSS Grid for the panel list, Flexbox for rows of controls. */
class Toolbar {
  readonly element: HTMLElement;
  readonly #editor: HudEditor;
  readonly #panels = new Map<HudWidgetId, { select: HTMLButtonElement; visible: HTMLInputElement | null }>();
  readonly #selectedName: HTMLElement;
  readonly #panelScale: HTMLInputElement;
  readonly #interfaceScale: HTMLInputElement;
  readonly #opacity: HTMLInputElement;
  readonly #status: HTMLElement;

  constructor(editor: HudEditor) {
    this.#editor = editor;
    const limits = wasm.hudLimits();
    const element = document.createElement("aside");
    element.className = "hud-edit-bar";
    element.setAttribute("aria-labelledby", "hud-edit-title");
    const title = document.createElement("h2");
    title.id = "hud-edit-title";
    title.textContent = "Edit HUD";
    const hint = document.createElement("p");
    hint.className = "hud-edit-hint";
    hint.textContent = "Drag a panel, or focus its handle and use the arrow keys (Shift: 10 px, + and −: scale). Escape cancels.";
    const panels = document.createElement("div");
    panels.className = "hud-edit-panels";
    panels.setAttribute("role", "group");
    panels.setAttribute("aria-label", "Panels");
    for (const widget of hudWidgets()) {
      const select = document.createElement("button");
      select.type = "button";
      select.textContent = widget.label;
      select.addEventListener("click", () => editor.select(widget.id));
      let visible: HTMLInputElement | null = null;
      const cell = document.createElement("label");
      if (widget.optional) {
        visible = document.createElement("input");
        visible.type = "checkbox";
        const input = visible;
        input.addEventListener("change", () => {
          editor.update(withPlacement(editor.draft, widget.id, { ...placementOf(editor.draft, widget.id), visible: input.checked }));
        });
        cell.append(visible, " Shown");
      } else {
        cell.className = "hud-edit-required";
        cell.textContent = "Always shown";
      }
      panels.append(select, cell);
      this.#panels.set(widget.id, { select, visible });
    }
    this.#selectedName = document.createElement("strong");
    this.#panelScale = range(limits.panelScale, limits.scaleStep, (value) => {
      const id = editor.selected;
      editor.update(withPlacement(editor.draft, id, { ...placementOf(editor.draft, id), scale: value }));
    });
    const defaultPlace = button("Default placement", () => {
      const id = editor.selected;
      const placement = placementOf(editor.draft, id);
      editor.update(withPlacement(editor.draft, id, { ...placementOf(defaultLayout(), id), visible: placement.visible }));
    });
    const selected = document.createElement("div");
    selected.className = "hud-edit-row";
    selected.append(this.#selectedName, labelled("Panel scale", this.#panelScale), defaultPlace);
    this.#interfaceScale = range(limits.interfaceScale, limits.scaleStep, (value) => editor.update({ ...editor.draft, uiScale: value }));
    this.#opacity = range(limits.opacity, 0.05, (value) => editor.update({ ...editor.draft, panelOpacity: value }));
    const shared = document.createElement("div");
    shared.className = "hud-edit-row";
    shared.append(labelled("Interface scale", this.#interfaceScale), labelled("Panel opacity", this.#opacity));
    this.#status = document.createElement("p");
    this.#status.className = "hud-edit-status";
    this.#status.setAttribute("role", "status");
    const save = button("Save", () => { this.#status.textContent = editor.save() ?? ""; });
    save.className = "primary";
    const actions = document.createElement("div");
    actions.className = "hud-edit-actions";
    actions.append(save, button("Cancel", () => editor.cancel()), button("Reset HUD to defaults", () => editor.update(defaultLayout())));
    element.append(title, hint, panels, selected, shared, this.#status, actions);
    this.element = element;
  }

  refresh(): void {
    const draft = this.#editor.draft;
    for (const widget of hudWidgets()) {
      const row = this.#panels.get(widget.id);
      if (!row) { continue; }
      row.select.setAttribute("aria-pressed", String(widget.id === this.#editor.selected));
      if (row.visible) { row.visible.checked = placementOf(draft, widget.id).visible; }
    }
    const selected = hudWidgets().find((widget) => widget.id === this.#editor.selected);
    this.#selectedName.textContent = selected?.label ?? "";
    this.#panelScale.value = String(placementOf(draft, this.#editor.selected).scale);
    this.#interfaceScale.value = String(draft.uiScale);
    this.#opacity.value = String(draft.panelOpacity);
  }
}

function range([min, max]: [number, number], step: number, onInput: (value: number) => void): HTMLInputElement {
  const input = document.createElement("input");
  input.type = "range";
  input.min = String(min);
  input.max = String(max);
  input.step = String(step);
  input.addEventListener("input", () => onInput(Number(input.value)));
  return input;
}

function labelled(text: string, control: HTMLElement): HTMLLabelElement {
  const label = document.createElement("label");
  label.append(text, control);
  return label;
}

function button(text: string, onClick: () => void): HTMLButtonElement {
  const element = document.createElement("button");
  element.type = "button";
  element.textContent = text;
  element.addEventListener("click", onClick);
  return element;
}
