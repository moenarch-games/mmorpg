import type { WorldCommand } from "../../command-wire";
import type { QuestMarkerKind, RaidSignal, ProjectionView } from "../../replication";
import type { ContentCatalog, QuestRecord } from "../catalog";
import { wasm } from "../../wasm";
import { aftermathOpen } from "../raid-aid";
import { forewarningLine } from "../raid-prep";
import { minimapRules } from "./panel-views";
import {
  defenceStatus,
  dialogNpc,
  dialogView,
  mechanismInReach,
  objectiveViews,
  questViews,
  QuestState,
  shrineStatus,
  type QuestNpc,
  type QuestView,
} from "./quest-state";
import { TrackedQuests } from "./quest-pins";

export type QuestElements = {
  /** The NPC dialog: quests offered, ready to turn in and in progress at one quest NPC. */
  dialog: HTMLElement;
  dialogToggle: HTMLButtonElement;
  dialogClose: HTMLButtonElement;
  dialogTitle: HTMLElement;
  dialogStatus: HTMLElement;
  dialogQuests: HTMLElement;
  dialogFeedback: HTMLElement;
  /** The quest log: every active quest with its objectives and Abandon. */
  log: HTMLElement;
  logToggle: HTMLButtonElement;
  logClose: HTMLButtonElement;
  logQuests: HTMLElement;
  logFeedback: HTMLElement;
  /** The always-visible objective tracker. */
  tracker: HTMLElement;
  /** A small, non-interactive notice for confirmed objective and quest completion. */
  notice: HTMLElement;
  /** Absolutely positioned `!` and `?` markers over quest NPCs. */
  markers: HTMLElement;
};

/** A quest NPC's marker anchor on screen, in CSS pixels, or not on screen. */
export type MarkerPoint = { npc: number; x: number; y: number; onScreen: boolean };

const MARKER_LABEL: Record<QuestMarkerKind, string> = {
  available: "Quest available",
  complete: "Quest ready to turn in",
  "in-progress": "Quest in progress",
};

function element<K extends keyof HTMLElementTagNameMap>(tag: K, text?: string, className?: string): HTMLElementTagNameMap[K] {
  const node = document.createElement(tag);
  if (text !== undefined) {
    node.textContent = text;
  }
  if (className) {
    node.className = className;
  }
  return node;
}

function setText(node: HTMLElement, text: string): void {
  if (node.textContent !== text) {
    node.textContent = text;
  }
}

function rewardsText(quest: QuestRecord): string {
  const parts = [`${quest.experience} XP`];
  if (quest.copper > 0) {
    parts.push(`${quest.copper} copper`);
  }
  const techniques = wasm.questTechniqueRewards(quest.id);
  if (techniques) parts.push(`Learn ${techniques}`);
  return `Rewards: ${parts.join(" · ")}`;
}

function objectiveList(view: QuestView | null, quest: QuestRecord): HTMLUListElement {
  const list = element("ul", undefined, "quest-objectives");
  const objectives = view?.objectives ?? objectiveViews(quest.id, [0, 0, 0]);
  for (const objective of objectives) {
    const item = element("li", objective.text);
    item.dataset.done = String(objective.done);
    list.append(item);
  }
  return list;
}

/**
 * The NPC dialog, quest log, objective tracker and NPC markers over the received quest sheet. The
 * zone accepts, completes and abandons; nothing here changes quest state.
 */
export class QuestPanel {
  readonly #state = new QuestState();
  /** The quests pinned to the HUD tracker (#1648), a local preference. */
  readonly #tracked = new TrackedQuests();
  readonly #elements: QuestElements;
  readonly #send: (command: WorldCommand) => void;
  readonly #onOpen: () => void;
  readonly #choices = new Map<number, number>();
  readonly #markerNodes = new Map<number, HTMLElement>();
  #markedSheet: QuestState["sheet"] = null;
  #marked: readonly number[] = [];
  #catalog: ContentCatalog | null = null;
  #npc: QuestNpc | null = null;
  #dialogKey = "";
  /** What had focus when the dialog opened, to return to on close if still visible. */
  #dialogReturn: HTMLElement | null = null;
  #logKey = "";
  #trackerKey = "";

  constructor(elements: QuestElements, send: (command: WorldCommand) => void, onOpen: () => void) {
    this.#elements = elements;
    this.#send = send;
    this.#onOpen = onOpen;
    elements.dialogToggle.addEventListener("click", () => this.toggleDialog());
    elements.dialogClose.addEventListener("click", () => this.closeDialog());
    elements.logToggle.addEventListener("click", () => this.toggleLog());
    elements.logClose.addEventListener("click", () => this.closeLog());
    for (const [panel, close] of [[elements.dialog, () => this.closeDialog()], [elements.log, () => this.closeLog()]] as const) {
      panel.addEventListener("keydown", (event) => {
        if (event.key === "Escape") {
          event.preventDefault();
          event.stopPropagation();
          close();
        }
      });
    }
    this.reset();
  }

  get state(): QuestState { return this.#state; }

  /** The NPCs a quest marker hangs over (#1648), recomputed only when the sheet changes. */
  markedNpcs(): readonly number[] {
    const sheet = this.#state.sheet;
    if (sheet !== this.#markedSheet) {
      this.#markedSheet = sheet;
      this.#marked = sheet?.markers.map((marker) => marker.npc) ?? [];
    }
    return this.#marked;
  }
  get tracked(): TrackedQuests { return this.#tracked; }
  get dialogOpen(): boolean { return !this.#elements.dialog.hidden; }
  /** The NPC the open dialog faces (#619), or null. */
  get dialogNpc(): number | null { return this.dialogOpen ? (this.#npc?.npc ?? null) : null; }
  get logOpen(): boolean { return !this.#elements.log.hidden; }

  /** `raidLookout` is the guard who takes reports of a night raid's tracks (#532), if any. */
  load(catalog: ContentCatalog, raidLookout: number | null = null): void {
    this.#catalog = catalog;
    this.#raidLookout = raidLookout;
  }

  reset(snapshot: ProjectionView | null = null): void {
    this.#state.reset();
    this.#npc = null;
    this.#choices.clear();
    this.#dialogKey = "";
    this.#logKey = "";
    this.#trackerKey = "";
    for (const [panel, toggle] of [[this.#elements.dialog, this.#elements.dialogToggle], [this.#elements.log, this.#elements.logToggle]] as const) {
      panel.hidden = true;
      toggle.setAttribute("aria-expanded", "false");
    }
    this.#elements.dialogQuests.replaceChildren();
    this.#elements.logQuests.replaceChildren();
    this.#elements.markers.replaceChildren();
    this.#markerNodes.clear();
    if (snapshot) {
      this.update(snapshot);
    }
    this.#render();
  }

  toggleDialog(): void {
    if (this.dialogOpen) {
      this.closeDialog();
      return;
    }
    const active = document.activeElement;
    this.#dialogReturn = active instanceof HTMLElement && active !== document.body ? active : null;
    this.#onOpen();
    // The dialog takes the log's place; its Talk button opens it.
    this.closeLog(false);
    this.#elements.dialog.hidden = false;
    this.#elements.dialogToggle.setAttribute("aria-expanded", "true");
    this.#dialogKey = "";
    this.#render();
    this.#elements.dialogClose.focus();
  }

  closeDialog(returnFocus = true): boolean {
    const restore = this.#dialogReturn;
    this.#dialogReturn = null;
    // The Talk button lives in the log, which the dialog hid; return focus to the control that
    // opened the dialog when it is still shown, and otherwise release it to the world.
    const closed = this.#close(this.#elements.dialog, this.#elements.dialogToggle, false);
    if (closed && returnFocus) {
      if (restore?.isConnected && restore.getClientRects().length > 0) {
        restore.focus();
      } else if (this.#elements.dialog.contains(document.activeElement)) {
        (document.activeElement as HTMLElement).blur();
      }
    }
    return closed;
  }

  toggleLog(): void {
    if (this.logOpen) {
      this.closeLog();
      return;
    }
    this.#onOpen();
    // The log takes the dialog's place, as the dialog takes the log's.
    this.closeDialog(false);
    this.#elements.log.hidden = false;
    this.#elements.logToggle.setAttribute("aria-expanded", "true");
    this.#logKey = "";
    this.#render();
    this.#elements.logClose.focus();
  }

  closeLog(returnFocus = true): boolean {
    return this.#close(this.#elements.log, this.#elements.logToggle, returnFocus);
  }

  #close(panel: HTMLElement, toggle: HTMLButtonElement, returnFocus: boolean): boolean {
    if (panel.hidden) {
      return false;
    }
    panel.hidden = true;
    toggle.setAttribute("aria-expanded", "false");
    if (returnFocus) {
      toggle.focus();
    }
    return true;
  }

  /** Takes a newer projection: sheet, feedback and the NPC the dialog addresses. */
  /** Whether a night raid's assault runs near the viewer (#530), for residents' warnings. */
  #raidUnderway = false;
  /** Whether the running raid's target was prepared for it (#532). */
  #raidReady = false;
  /** Whether a lost night raid left aid tasks open nearby (#531), for residents' pleas. */
  #aftermath = false;
  /** The forewarning signal on an evening with raid signs nearby (#532), for rumours and the lookout's ask. */
  #forewarning: RaidSignal | null = null;
  #raidLookout: number | null = null;
  /** A running defence's status line nearby (#1019), or null. */
  #defence: string | null = null;
  /** The shrine's seal and ward lines (#1019), and the glyph Interact works here, if any. */
  #shrine: string[] = [];
  #glyph: string | null = null;
  /** Whether the zone clock reads night, when private-home residents only take turn-ins (#158). */
  #night = false;

  update(snapshot: ProjectionView): void {
    const catalog = this.#catalog;
    if (!catalog) {
      return;
    }
    this.#state.update(snapshot, catalog);
    if (this.#state.sheet) {
      this.#tracked.observe(this.#state.sheet);
    }
    this.#npc = dialogNpc(snapshot, catalog);
    // The viewer leads the records; its position (units) places the raid and the glyphs.
    const at = snapshot.units.count > 0 ? snapshot.units.position(0) : undefined;
    this.#defence = defenceStatus(snapshot.raid ?? null, at);
    this.#shrine = shrineStatus(snapshot);
    const glyph = at ? mechanismInReach(at) : null;
    this.#glyph = glyph ? `E: work ${glyph.name}` : null;
    this.#raidUnderway = (snapshot.raid?.phase ?? 0) > 0;
    this.#raidReady = snapshot.raid?.warned === true || (snapshot.raid?.braced.length ?? 0) > 0;
    this.#aftermath = aftermathOpen(snapshot.raid);
    this.#forewarning = snapshot.raid?.signs ? snapshot.raid : null;
    this.#night = wasm.isZoneNight(snapshot.tick);
    this.#render();
  }

  /** Places one marker per marked quest NPC on screen; NPCs off screen or out of view hide theirs. */
  placeMarkers(points: readonly MarkerPoint[]): void {
    const seen = new Set<number>();
    for (const point of points) {
      const marker = this.#state.marker(point.npc);
      if (marker === null || !point.onScreen) {
        continue;
      }
      seen.add(point.npc);
      let node = this.#markerNodes.get(point.npc);
      if (!node) {
        node = element("span", undefined, "quest-marker");
        node.setAttribute("role", "img");
        this.#markerNodes.set(point.npc, node);
        this.#elements.markers.append(node);
      }
      setText(node, minimapRules().markerGlyphs[marker]);
      node.dataset.marker = marker;
      node.dataset.fresh = String(this.#state.freshlyReady(point.npc));
      node.dataset.npc = String(point.npc);
      const name = this.#catalog?.npcs.get(point.npc)?.name ?? "NPC";
      node.setAttribute("aria-label", `${MARKER_LABEL[marker]}: ${name}`);
      node.style.transform = `translate(${point.x.toFixed(1)}px, ${point.y.toFixed(1)}px) translate(-50%, -100%)`;
    }
    for (const [npc, node] of this.#markerNodes) {
      if (!seen.has(npc)) {
        node.remove();
        this.#markerNodes.delete(npc);
      }
    }
  }

  #render(): void {
    const catalog = this.#catalog;
    const sheet = this.#state.sheet;
    this.#renderTracker(catalog, sheet);
    const notice = this.#state.notice;
    setText(this.#elements.notice, notice);
    this.#elements.notice.hidden = notice === "";
    setText(this.#elements.dialogFeedback, this.#state.feedback);
    setText(this.#elements.logFeedback, this.#state.feedback);
    if (!catalog || !sheet) {
      setText(this.#elements.dialogTitle, "Quests");
      setText(this.#elements.dialogStatus, "Waiting for your quest log…");
      return;
    }
    if (this.dialogOpen) {
      this.#renderDialog(catalog, sheet);
    }
    if (this.logOpen) {
      this.#renderLog(catalog, sheet);
    }
  }

  /** One row per quest and objective; objectives the zone just advanced are marked changed. */
  #renderTracker(catalog: ContentCatalog | null, sheet: QuestState["sheet"]): void {
    // Only the quests the player pinned (#1648), in their order, with unfinished objectives.
    const rows = catalog && sheet ? this.#tracked.rows(sheet) : [];
    const changed = rows.map((row) => row.objective !== null && this.#state.highlighted(row.quest, row.objective));
    const defence = this.#defence;
    const shrine = this.#glyph === null ? this.#shrine : [...this.#shrine, this.#glyph];
    const active = (sheet?.entries.length ?? 0) > 0;
    const key = JSON.stringify([rows, changed, defence, shrine, active]);
    if (key === this.#trackerKey) {
      return;
    }
    this.#trackerKey = key;
    // A running defence nearby (#1019), whoever started it, heads the tracker.
    const status = [
      ...(defence === null ? [] : [element("span", defence, "quest-line defence-status")]),
      // The shrine's seal and the warden's ward (#1019), and the glyph in reach.
      ...shrine.map((line) => element("span", line, "quest-line shrine-status")),
    ];
    if (rows.length === 0) {
      // Nothing tracked: a compact route back to the quest log (#1648).
      const route: (string | HTMLElement)[] = [wasm.QuestPins.emptyText(active)];
      if (active) {
        const open = element("button", "Open quest log", "quest-tracker-open");
        open.type = "button";
        open.addEventListener("click", () => { if (!this.logOpen) { this.toggleLog(); } });
        route.push(" ", open);
      }
      this.#elements.tracker.replaceChildren(...status, ...route);
      return;
    }
    this.#elements.tracker.replaceChildren(...status, ...rows.map((row, index) => {
      const line = element("span", row.text, "quest-line");
      line.dataset.quest = String(row.quest);
      if (row.objective !== null) {
        line.dataset.objective = String(row.objective);
      }
      line.dataset.changed = String(changed[index]);
      return line;
    }));
  }

  #renderDialog(catalog: ContentCatalog, sheet: NonNullable<QuestState["sheet"]>): void {
    const npc = this.#npc;
    setText(this.#elements.dialogTitle, npc?.name ?? "Quests");
    if (!npc) {
      setText(this.#elements.dialogStatus, "No quest giver nearby.");
      if (this.#dialogKey !== "none") {
        this.#dialogKey = "none";
        this.#elements.dialogQuests.replaceChildren();
      }
      return;
    }
    const view = dialogView(sheet, catalog, npc, this.#night);
    const empty = view.offered.length + view.ready.length + view.inProgress.length + view.replacements.length === 0 && view.decision === null;
    // During a night raid's assault nearby, whoever you talk to warns you of it first (#530).
    setText(this.#elements.dialogStatus, !npc.inReach
      ? `Move within 5 m of ${npc.name} to talk.`
      : this.#raidUnderway ? raidWarning(npc.name, this.#raidReady)
        : this.#aftermath ? aftermathPlea(npc.name)
        : this.#forewarning ? forewarningLine(npc.name, this.#forewarning, npc.npc === this.#raidLookout)
        : view.greeting ?? (empty ? `${npc.name} has nothing for you right now.` : ""));
    const key = JSON.stringify([npc, this.#state.busy, view.offered.map((quest) => quest.id),
      view.replacements.map((quest) => quest.id),
      view.ready.map((entry) => entry.quest.id), view.inProgress.map((entry) => [entry.quest.id, entry.objectives.map((o) => o.current)]),
      view.decision?.quest.id ?? null]);
    if (key === this.#dialogKey) {
      return;
    }
    this.#dialogKey = key;
    const cards: HTMLElement[] = [];
    for (const quest of view.offered) {
      cards.push(this.#card(quest, null, catalog, "Accept", () => this.#state.accept(this.#npc, quest.id),
        npc.inReach && !this.#state.busy));
    }
    for (const entry of view.ready) {
      const card = this.#card(entry.quest, entry, catalog, "Complete quest", () =>
        this.#state.complete(this.#npc, entry.quest.id, this.#choices.get(entry.quest.id) ?? 0),
        npc.inReach && !this.#state.busy);
      card.dataset.state = "complete";
      cards.push(card);
    }
    for (const entry of view.inProgress) {
      const card = this.#card(entry.quest, entry, catalog, null, null, false);
      card.dataset.state = "in-progress";
      cards.push(card);
    }
    for (const quest of view.replacements) {
      let card = cards.find((candidate) => candidate.dataset.quest === String(quest.id));
      if (!card) {
        card = element("li", undefined, "quest-card");
        card.dataset.quest = String(quest.id);
        card.append(element("h3", quest.name));
        cards.push(card);
      }
      const button = element("button", "Replace missing quest supplies");
      button.type = "button";
      button.disabled = !npc.inReach || this.#state.busy;
      button.setAttribute("aria-label", `Replace missing quest supplies: ${quest.name}`);
      button.addEventListener("click", () => {
        const command = this.#state.replaceSupplies(this.#npc, quest.id);
        if (command) {
          this.#send(command);
        }
        setText(this.#elements.dialogFeedback, this.#state.feedback);
      });
      card.append(button);
    }
    // The decision this NPC awaits (#1019): one button per option; the zone keeps the choice.
    if (view.decision) {
      const { quest, options } = view.decision;
      const card = element("li", undefined, "quest-card");
      card.dataset.quest = String(quest.id);
      card.dataset.state = "decision";
      card.append(element("h3", `${quest.name}: decide`));
      options.forEach((option, index) => {
        const button = element("button", option);
        button.type = "button";
        button.disabled = !npc.inReach;
        button.addEventListener("click", () => this.#send({ kind: "decide", npcId: npc.npc, option: index + 1 }));
        card.append(button);
      });
      cards.push(card);
    }
    this.#elements.dialogQuests.replaceChildren(...cards);
  }

  #renderLog(catalog: ContentCatalog, sheet: NonNullable<QuestState["sheet"]>): void {
    const views = questViews(sheet, catalog);
    const tracked = this.#tracked.tracked;
    const key = JSON.stringify([this.#state.busy, views.map((view) => [view.quest.id, view.objectives.map((objective) => objective.current)]),
      tracked, this.#tracked.notice]);
    if (key === this.#logKey) {
      return;
    }
    this.#logKey = key;
    if (views.length === 0) {
      this.#elements.logQuests.replaceChildren(element("li", "Your quest log is empty.", "quest-empty"));
      return;
    }
    const cards = views.map((view) => {
      const card = this.#card(view.quest, view, catalog, "Abandon", () => this.#state.abandon(view.quest.id), !this.#state.busy);
      // Track/Untrack (#1648): the HUD tracker shows up to three quests, in the order tracked.
      const label = this.#tracked.label(view.quest.id);
      const track = element("button", label, "quest-track");
      track.type = "button";
      track.setAttribute("aria-label", `${label}: ${view.quest.name}`);
      track.setAttribute("aria-pressed", String(tracked.includes(view.quest.id)));
      track.addEventListener("click", () => {
        this.#tracked.toggle(view.quest.id);
        this.#render();
        this.#elements.logQuests.querySelector<HTMLButtonElement>(`[data-quest="${view.quest.id}"] .quest-track`)?.focus();
      });
      card.dataset.tracked = String(tracked.includes(view.quest.id));
      card.querySelector("h3")?.after(track);
      return card;
    });
    const summary = element("li", `${tracked.length} of ${wasm.QuestPins.maxTracked()} quests tracked on the HUD.`, "quest-tracked-summary");
    if (this.#tracked.notice) {
      const notice = element("p", this.#tracked.notice, "quest-track-limit");
      notice.setAttribute("role", "status");
      summary.append(notice);
    }
    this.#elements.logQuests.replaceChildren(summary, ...cards);
  }

  /** One quest: name, text, objectives, rewards with any item choice, and an optional action. */
  #card(
    quest: QuestRecord,
    view: QuestView | null,
    catalog: ContentCatalog,
    action: string | null,
    command: (() => WorldCommand | null) | null,
    enabled: boolean,
  ): HTMLElement {
    const card = element("li", undefined, "quest-card");
    card.dataset.quest = String(quest.id);
    const heading = element("h3", view?.complete ? `${quest.name} (complete)` : quest.name);
    card.append(heading, element("p", quest.text, "quest-text"), objectiveList(view, quest));
    card.append(element("p", rewardsText(quest), "quest-rewards"));
    if (quest.choices.length > 0) {
      const group = element("fieldset", undefined, "quest-choices");
      group.append(element("legend", "Choose one reward"));
      const chosen = this.#choices.get(quest.id) ?? 0;
      quest.choices.forEach((itemId, index) => {
        const label = element("label");
        const input = element("input");
        input.type = "radio";
        input.name = `quest-${quest.id}-choice`;
        input.value = String(index);
        input.checked = index === chosen;
        input.disabled = view === null || !view.complete;
        input.addEventListener("change", () => this.#choices.set(quest.id, index));
        label.append(input, ` ${catalog.items.get(itemId)?.name ?? "Item"}`);
        group.append(label);
      });
      card.append(group);
    }
    if (action && command) {
      const button = element("button", action);
      button.type = "button";
      button.disabled = !enabled;
      button.setAttribute("aria-label", `${action}: ${quest.name}`);
      button.addEventListener("click", () => {
        const next = command();
        if (next) {
          this.#send(next);
        }
        setText(this.#elements.dialogFeedback, this.#state.feedback);
        setText(this.#elements.logFeedback, this.#state.feedback);
      });
      card.append(button);
    }
    return card;
  }
}

/**
 * A resident's short warning while a night raid's assault runs nearby (#530, Atlas 5.1.53); with
 * `ready`, the guards were warned before it began (#532).
 */
export function raidWarning(name: string, ready = false): string {
  if (ready) {
    return `${name}: "Raiders are at the Millbrook barn! We were warned and the watch is ready; help us drive them off."`;
  }
  return `${name}: "Raiders are at the Millbrook barn! Drive them off before they bring it down."`;
}

/** A resident's plea while a lost night raid's aftermath lasts nearby (#531, Atlas 5.1.51). */
export function aftermathPlea(name: string): string {
  return `${name}: "The raiders broke into the barn and hurt the gate guards. Help mend the barn's walls, or tend the wounded by the farmhouse."`;
}
