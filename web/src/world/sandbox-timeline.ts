import type { ProjectionView } from "../replication";
import { TICK_HZ } from "../replication";
import type { EntityRef } from "../entity-ref";
import { PLAYBACK_SPEEDS, SandboxPlayback, isSandboxRecording, type FightComparison, type ReplayHandle, type TimelineMarker } from "./sandbox-playback";
import type { HitboxView } from "../generated/mmorpg-wasm/mmorpg_wasm.js";
import { comparisonText, inspectorContent, overlayView, summaryContent } from "./sandbox-analysis";
import type { WorldSource } from "./world-source";
import type { ReviewCamera } from "./world-view";

/** Where saved recordings live in this browser, newest first, and how many it keeps. */
const SAVED_KEY = "mmorpg.sandbox-recordings.v1";
const MAX_SAVED = 8;
/** Timeline buckets: markers closer than one are drawn as one, the most telling kind. */
const BUCKETS = 480;

/** Timeline colours by marker kind; the order is how telling a kind is when markers share a bucket. */
export const MARKER_KINDS: readonly { kind: string; label: string; colour: string }[] = [
  { kind: "death", label: "death", colour: "#f4f4f4" },
  { kind: "hit", label: "hit", colour: "#e5484d" },
  { kind: "dodge", label: "dodge", colour: "#3dd68c" },
  { kind: "block", label: "block", colour: "#4aa8ff" },
  { kind: "guard-break", label: "guard break", colour: "#a78bfa" },
  { kind: "absorb", label: "absorb", colour: "#7dd3fc" },
  { kind: "clash", label: "clash", colour: "#fbbf24" },
  { kind: "interrupt", label: "interrupt", colour: "#f97316" },
  { kind: "miss", label: "miss", colour: "#9ca3af" },
  { kind: "status-on", label: "status on", colour: "#c084fc" },
  { kind: "status-off", label: "status off", colour: "#8b5cf6" },
  { kind: "heal", label: "heal", colour: "#86efac" },
  { kind: "cast-start", label: "cast", colour: "#facc15" },
  { kind: "cast", label: "ability", colour: "#eab308" },
  { kind: "flank", label: "flank", colour: "#fb7185" },
  { kind: "reward", label: "timing", colour: "#2dd4bf" },
  { kind: "attack", label: "attack", colour: "#6b7280" },
];
const RANK = new Map(MARKER_KINDS.map((entry, index) => [entry.kind, index]));
const COLOUR = new Map(MARKER_KINDS.map((entry) => [entry.kind, entry.colour]));

/** One bucket of the timeline: its markers, drawn as the most telling one. */
export type MarkerBucket = { bucket: number; markers: TimelineMarker[]; lead: TimelineMarker };

/** Markers of `kinds` between `start` and `end` grouped into `buckets` equal spans, most telling first in each. */
export function bucketMarkers(markers: readonly TimelineMarker[], start: number, end: number, buckets: number,
  kinds: ReadonlySet<string>): MarkerBucket[] {
  const span = Math.max(1, end - start);
  const grouped = new Map<number, TimelineMarker[]>();
  for (const marker of markers) {
    if (!kinds.has(marker.kind)) { continue; }
    const bucket = Math.min(buckets - 1, Math.floor(((marker.tick - start) / span) * buckets));
    const group = grouped.get(bucket);
    if (group) { group.push(marker); } else { grouped.set(bucket, [marker]); }
  }
  return [...grouped].map(([bucket, group]) => ({
    bucket, markers: group,
    lead: group.reduce((best, marker) => (RANK.get(marker.kind) ?? 99) < (RANK.get(best.kind) ?? 99) ? marker : best),
  }));
}

/** "hit · player:2 → player:1 · 12 crit · Sword First" */
export function describeMarker(marker: TimelineMarker): string {
  const units = marker.source && marker.target ? `${marker.source} → ${marker.target}` : marker.source ?? marker.target ?? "";
  const amount = marker.amount === undefined ? "" : `${marker.amount}${marker.critical ? " crit" : ""}`;
  const ability = marker.ability === undefined ? "" : `ability ${marker.ability}`;
  return [marker.kind, units, amount, ability, marker.detail ?? ""].filter((part) => part !== "").join(" · ");
}

/** "12.35 s" */
export function seconds(ticks: number): string {
  return `${(ticks / TICK_HZ).toFixed(2)} s`;
}

type Saved = { name: string; json: string };

function node<K extends keyof HTMLElementTagNameMap>(tag: K, props: Partial<HTMLElementTagNameMap[K]> = {}, ...children: (Node | string)[]):
  HTMLElementTagNameMap[K] {
  const made = Object.assign(document.createElement(tag), props);
  made.append(...children);
  return made;
}

function download(name: string, text: string): void {
  const link = node("a", { href: URL.createObjectURL(new Blob([text], { type: "application/json" })), download: name });
  link.click();
  URL.revokeObjectURL(link.href);
}

/** What the timeline asks of the page. */
export type TimelineHost = {
  /** A replay of a recording's JSON (`new SandboxReplay(json)`); throws for one this build cannot play. */
  createReplay(json: string): ReplayHandle;
  /** The world view's free camera and unit history. */
  setReviewCamera(camera: ReviewCamera | null): void;
  restartUnits(): void;
  storage?: Storage;
};

/**
 * The combat sandbox's recording and playback bar (#1784): while the viewer fights in a page-hosted sandbox it shows
 * that the fight is being recorded and opens it (or the previous fight, a saved or a loaded one) for playback; while
 * one plays back it is the timeline: play/pause, step ±1 tick, jump between markers, speed 0.1×–2×, the free camera,
 * the event markers (click to jump), save, export and back to live. A replay that stops reproducing the recording
 * says where and why.
 *
 * Keys while playing back: Space play/pause, `,` `.` step a tick, `[` `]` previous/next marker.
 */
export class SandboxTimeline {
  readonly #root = node("section", { className: "sandbox-timeline", hidden: true });
  readonly #idle = node("div", { className: "sandbox-timeline-row" });
  readonly #idleStatus = node("span", { className: "sandbox-timeline-status" });
  readonly #saved = node("select", { title: "Saved recordings" });
  readonly #file = node("input", { type: "file", accept: "application/json,.json", title: "Load a recording" });
  readonly #controls = node("div", { className: "sandbox-timeline-row" });
  readonly #play = node("button", { type: "button", title: "Play or pause (Space)" }, "▶");
  readonly #speed = node("select", { title: "Playback speed" });
  readonly #geometry = node("input", { type: "checkbox" });
  readonly #clock = node("span", { className: "sandbox-timeline-clock" });
  readonly #camera = node("select", { title: "Camera" });
  readonly #unit = node("select", { title: "Unit the camera orbits or looks down on" });
  readonly #track = node("div", { className: "sandbox-timeline-track" });
  readonly #limitShade = node("div", { className: "sandbox-timeline-limit" });
  readonly #head = node("div", { className: "sandbox-timeline-head" });
  readonly #marks = node("div", { className: "sandbox-timeline-marks" });
  readonly #legend = node("div", { className: "sandbox-timeline-legend" });
  readonly #detail = node("p", { className: "sandbox-timeline-detail" });
  readonly #problem = node("p", { className: "sandbox-timeline-problem", hidden: true });
  readonly #kinds = new Set(MARKER_KINDS.map((entry) => entry.kind).filter((kind) => kind !== "attack"));
  /** #1785: why the zone decided the selected marker, the fight summary, a second recording on this timeline. */
  readonly #inspector = node("section", { className: "sandbox-inspector", hidden: true });
  readonly #summary = node("section", { className: "sandbox-summary", hidden: true });
  readonly #compareRow = node("div", { className: "sandbox-timeline-row sandbox-compare" });
  readonly #compareWith = node("select", { title: "Line another recording up with this one" });
  readonly #compareFile = node("input", { type: "file", accept: "application/json,.json", title: "Load a recording to compare" });
  /** #1785: this fight played again under an Action Lab configuration, lined up as the second recording. */
  readonly #compareConfig = node("input", { type: "file", accept: "application/json,.json",
    title: "Play this fight again under an Action Lab configuration and compare" });
  readonly #compareText = node("span", { className: "sandbox-compare-text" });
  readonly #otherMarks = node("div", { className: "sandbox-timeline-marks sandbox-timeline-other" });
  readonly #divergence = node("div", { className: "sandbox-timeline-divergence", hidden: true });
  #other: SandboxPlayback | null = null;
  #comparison: FightComparison | null = null;
  #shownInspection: object | null = null;
  #source: WorldSource | null = null;
  #playback: SandboxPlayback | null = null;
  #drawn = { start: -1, end: -1, limit: -1, kinds: "" };
  #shownHead = Number.NaN;
  #shownUnits = "";
  #shownProblem = "";
  /** The last action's failure, shown until the next action. */
  #error: string | null = null;

  constructor(parent: HTMLElement, private readonly host: TimelineHost) {
    this.#root.setAttribute("aria-label", "Fight recording");
    const button = (text: string, title: string, action: () => void) => {
      const made = node("button", { type: "button", title }, text);
      made.addEventListener("click", () => this.#act(action));
      return made;
    };
    this.#idle.append(this.#idleStatus,
      button("Play back", "Play this fight back from its start", () => this.#open(this.#host().recording())),
      button("Previous fight", "Play back the fight before this one", () => this.#open(this.#host().recording(true))),
      this.#saved, node("label", { className: "sandbox-timeline-load" }, "Load ", this.#file));
    this.#saved.addEventListener("change", () => this.#act(() => {
      const found = this.#savedList().find((entry) => entry.name === this.#saved.value);
      this.#saved.value = "";
      if (found) { this.#open(found.json); }
    }));
    this.#file.addEventListener("change", () => void this.#file.files?.[0]?.text().then((text) => {
      this.#file.value = "";
      this.#act(() => {
        if (!isSandboxRecording(text)) { throw new Error("That file is not a sandbox recording."); }
        this.#open(text);
      });
    }));
    this.#play.addEventListener("click", () => this.#act(() => this.#requirePlayback().toggle()));
    for (const speed of PLAYBACK_SPEEDS) { this.#speed.append(node("option", { value: String(speed), selected: speed === 1 }, `${speed}×`)); }
    this.#speed.addEventListener("change", () => this.#playback?.setSpeed(Number(this.#speed.value)));
    for (const [value, label] of [["follow", "Follow me"], ["unit", "Orbit unit"], ["detached", "Detached (WASD)"], ["top-down", "Top-down"]]) {
      this.#camera.append(node("option", { value: value! }, label!));
    }
    this.#camera.addEventListener("change", () => this.#applyCamera());
    this.#unit.addEventListener("change", () => this.#applyCamera());
    this.#controls.append(
      button("⏮", "Previous marker ([)", () => this.#jump(-1)),
      button("◀", "Back one tick (,)", () => this.#requirePlayback().step(-1)),
      this.#play,
      button("▶|", "Forward one tick (.)", () => this.#requirePlayback().step(1)),
      button("⏭", "Next marker (])", () => this.#jump(1)),
      this.#speed, this.#clock, this.#camera, this.#unit,
      button("Save", "Keep this recording in this browser", () => this.#save()),
      button("Export", "Download this recording", () => download(`sandbox-fight-${Date.now()}.json`, this.#requirePlayback().recording)),
      button("Summary", "Time to kill, damage by source, downtime, deaths", () => this.#toggleSummary()),
      button("Back to live", "Close playback and fight on", () => this.close()));
    this.#compareRow.append(node("span", {}, "Compare with "), this.#compareWith,
      node("label", { className: "sandbox-timeline-load" }, "Load ", this.#compareFile),
      node("label", { className: "sandbox-timeline-load" }, "Under configuration ", this.#compareConfig),
      button("✕", "Stop comparing", () => this.#stopComparing()), this.#compareText);
    this.#compareConfig.addEventListener("change", () => void this.#compareConfig.files?.[0]?.text().then((text) => {
      this.#compareConfig.value = "";
      this.#act(() => this.#compare(this.#requirePlayback().rerun(text)));
    }));
    this.#compareWith.addEventListener("change", () => this.#act(() => {
      const choice = this.#compareWith.value;
      this.#compareWith.value = "";
      if (choice === "previous") { this.#compare(this.#host().recording(true)); return; }
      const found = this.#savedList().find((entry) => entry.name === choice);
      if (found) { this.#compare(found.json); }
    }));
    this.#compareFile.addEventListener("change", () => void this.#compareFile.files?.[0]?.text().then((text) => {
      this.#compareFile.value = "";
      this.#act(() => {
        if (!isSandboxRecording(text)) { throw new Error("That file is not a sandbox recording."); }
        this.#compare(text);
      });
    }));
    this.#track.append(this.#limitShade, this.#marks, this.#otherMarks, this.#divergence, this.#head);
    this.#track.addEventListener("click", (event) => this.#act(() => {
      const playback = this.#requirePlayback();
      const target = event.target as HTMLElement;
      const tick = target.dataset["tick"];
      const index = target.dataset["index"];
      if (index !== undefined && playback.markers[Number(index)]) {
        // Selecting a marker asks the zone why (#1785).
        playback.inspect(playback.markers[Number(index)]!);
        return;
      }
      if (tick !== undefined) {
        playback.seek(Number(tick));
        playback.pause();
        return;
      }
      const box = this.#track.getBoundingClientRect();
      playback.seek(playback.start + ((event.clientX - box.left) / Math.max(1, box.width)) * (playback.end - playback.start));
    }));
    for (const { kind, label, colour } of MARKER_KINDS) {
      const toggle = node("input", { type: "checkbox", checked: this.#kinds.has(kind) });
      toggle.addEventListener("change", () => {
        if (toggle.checked) { this.#kinds.add(kind); } else { this.#kinds.delete(kind); }
      });
      const swatch = node("span", { className: "sandbox-timeline-swatch" });
      swatch.style.background = colour;
      this.#legend.append(node("label", {}, toggle, swatch, label));
    }
    this.#detail.addEventListener("click", (event) => this.#act(() => {
      const index = (event.target as HTMLElement).dataset["index"];
      const marker = index === undefined ? undefined : this.#playback?.markers[Number(index)];
      if (marker) { this.#requirePlayback().inspect(marker); }
    }));
    const geometry = node("label", {}, this.#geometry, " Combat geometry");
    const key = node("span", { hidden: true }, " · Cyan player · Green foe · Yellow sweep · Red bite");
    this.#geometry.addEventListener("change", () => { key.hidden = !this.#geometry.checked; });
    this.#root.append(this.#idle, this.#controls, node("div", { className: "sandbox-timeline-row" }, geometry, key), this.#track, this.#compareRow, this.#problem, this.#detail,
      this.#inspector, this.#summary, node("details", {}, node("summary", {}, "Markers"), this.#legend));
    window.addEventListener("keydown", (event) => this.#key(event), { capture: true });
    parent.append(this.#root);
    this.#fillSaved();
  }

  /** Keep the playhead and the camera when toggling geometry, including while paused. */
  get combatGeometry(): boolean {
    return !this.#root.hidden && this.#geometry.checked;
  }

  /** The fight being played back, if any. */
  get playback(): SandboxPlayback | null {
    return this.#playback;
  }

  /**
   * Shows the bar while `projection` stands in a page-hosted sandbox of `source` (zone `sandboxZone`); else hides it
   * and ends any playback. Cheap enough for every frame: it touches the page only where something changed.
   */
  update(projection: ProjectionView | null, source: WorldSource | null, sandboxZone: number): void {
    const shown = projection !== null && source?.setPlayback !== undefined && (source.sandbox?.() ?? null) !== null
      && projection.zoneId === sandboxZone;
    if (!shown || source !== this.#source) { this.close(); }
    this.#source = shown ? source : null;
    this.#root.hidden = !shown;
    if (!shown) { return; }
    const playback = this.#playback;
    this.#root.classList.toggle("playing-back", playback !== null);
    this.#idle.hidden = playback !== null;
    this.#controls.hidden = this.#track.hidden = this.#compareRow.hidden = playback === null;
    if (!playback) {
      this.#idleStatus.textContent = `● Recording this fight · ${seconds(Number(projection.tick))}`;
      this.#showProblem(this.#error ?? "");
      this.#detail.textContent = "";
      return;
    }
    this.#play.textContent = playback.playing ? "❚❚" : "▶";
    this.#clock.textContent = `${seconds(playback.tick - playback.start)} · tick ${playback.tick} / ${playback.end}`;
    this.#drawTrack(playback);
    this.#fillUnits(projection);
    const mismatch = playback.mismatch();
    this.#showProblem(this.#error ?? (mismatch
      ? `Playback stops at tick ${mismatch.tick - 1}: tick ${mismatch.tick} does not reproduce the recording (${mismatch.reason}).`
      : ""));
    this.#showNear(playback);
    this.#showInspection(playback);
    // A second recording follows the first, ticks from its start (#1785).
    this.#other?.follow(playback.playhead - playback.start);
  }

  /**
   * What the overlay draws besides the live hit geometry (#1785): the selected marker's decisions (the slash and
   * frames tested, the bodies, a blow's ball) while playback stands at its tick, and a compared recording's units as
   * grey ghosts at the same ticks from its start. Null for nothing.
   */
  overlay(): HitboxView | null {
    const playback = this.#playback;
    if (!playback) { return null; }
    return overlayView(playback.inspection()?.geometry ?? null, this.#other?.hitboxDebug() ?? null);
  }

  /** The markers at the tick shown, each a button that asks the zone why. */
  #showNear(playback: SandboxPlayback): void {
    const near = playback.markers
      .map((marker, index) => ({ marker, index }))
      .filter(({ marker }) => marker.tick === playback.tick && this.#kinds.has(marker.kind));
    const key = `${playback.tick}:${near.map(({ index }) => index).join(",")}`;
    if (this.#detail.dataset["key"] === key) { return; }
    this.#detail.dataset["key"] = key;
    this.#detail.replaceChildren(...(near.length > 0 ? near.map(({ marker, index }) => {
      const why = node("button", { type: "button", className: "sandbox-why", title: "Why did the zone decide this?" },
        `${describeMarker(marker)} — why?`);
      why.dataset["index"] = String(index);
      return why;
    }) : [" "]));
  }

  #showInspection(playback: SandboxPlayback): void {
    const inspection = playback.inspection();
    if (inspection === this.#shownInspection) { return; }
    this.#shownInspection = inspection;
    this.#inspector.hidden = inspection === null;
    if (inspection) {
      const close = node("button", { type: "button", title: "Close the inspector" }, "✕");
      close.addEventListener("click", () => {
        this.#inspector.hidden = true;
      });
      this.#inspector.replaceChildren(node("h3", {}, "Why ", close), ...inspectorContent(inspection));
    }
  }

  #toggleSummary(): void {
    const playback = this.#requirePlayback();
    this.#summary.hidden = !this.#summary.hidden;
    if (!this.#summary.hidden) {
      this.#summary.replaceChildren(node("h3", {}, "Fight summary"), ...summaryContent(playback.summary(), `player:${playback.viewer}`));
    }
  }

  /** Lines `json` up with the recording playing back on this timeline. */
  #compare(json: string | null): void {
    const playback = this.#requirePlayback();
    if (!json) { throw new Error("There is no other recording to compare."); }
    const other = new SandboxPlayback(this.host.createReplay(json), json);
    this.#stopComparing();
    this.#other = other;
    this.#comparison = playback.compare(other);
    const under = other.configuration === undefined ? "" : `Under “${other.configuration}”: `;
    this.#compareText.textContent = under + comparisonText(this.#comparison);
    this.#drawn = { start: -1, end: -1, limit: -1, kinds: "" };
  }

  #stopComparing(): void {
    this.#other?.dispose();
    this.#other = null;
    this.#comparison = null;
    this.#compareText.textContent = "";
    this.#otherMarks.replaceChildren();
    this.#divergence.hidden = true;
  }

  /** Ends playback and returns to the live fight. */
  close(): void {
    if (!this.#playback) { return; }
    this.#stopComparing();
    this.#inspector.hidden = this.#summary.hidden = true;
    this.#shownInspection = null;
    this.#playback = null;
    this.#source?.setPlayback?.(null);
    this.host.setReviewCamera(null);
    this.host.restartUnits();
    this.#drawn = { start: -1, end: -1, limit: -1, kinds: "" };
    this.#shownUnits = "";
  }

  #showProblem(text: string): void {
    if (text === this.#shownProblem) { return; }
    this.#shownProblem = text;
    this.#problem.textContent = text;
    this.#problem.hidden = text === "";
  }

  /** Opens `json` for playback at its first tick, paused. */
  #open(json: string | null): void {
    const source = this.#source;
    if (!json || !source?.setPlayback) { throw new Error("There is no recording to play back yet."); }
    const playback = new SandboxPlayback(this.host.createReplay(json), json);
    this.close();
    source.setPlayback(playback);
    this.#playback = playback;
    this.host.restartUnits();
    this.#speed.value = "1";
    this.#applyCamera();
  }

  #applyCamera(): void {
    const mode = this.#camera.value as ReviewCamera["mode"];
    const [kind, id] = this.#unit.value.split(":");
    const unit = kind && id ? { kind, id: Number(id) } as EntityRef : null;
    this.host.setReviewCamera(this.#playback ? { mode, unit } : null);
  }

  #fillUnits(projection: ProjectionView): void {
    const units = projection.units;
    const entries: string[] = [];
    for (let index = 0; index < units.count; index += 1) {
      const kind = units.kind(index);
      if (kind === "player" || kind === "creature" || kind === "minion") { entries.push(`${kind}:${units.id(index)}`); }
    }
    const key = entries.join(",");
    if (key === this.#shownUnits) { return; }
    this.#shownUnits = key;
    const chosen = this.#unit.value;
    this.#unit.replaceChildren(...entries.map((entry) =>
      node("option", { value: entry }, entry === `player:${projection.viewerId}` ? `${entry} (trainee)` : entry)));
    this.#unit.value = entries.includes(chosen) ? chosen : entries[0] ?? "";
  }

  #drawTrack(playback: SandboxPlayback): void {
    const span = Math.max(1, playback.end - playback.start);
    const kinds = [...this.#kinds].sort().join(",");
    if (this.#drawn.start !== playback.start || this.#drawn.end !== playback.end || this.#drawn.kinds !== kinds
      || this.#drawn.limit !== playback.limit) {
      this.#drawn = { start: playback.start, end: playback.end, limit: playback.limit, kinds };
      this.#marks.replaceChildren(...bucketMarkers(playback.markers, playback.start, playback.end, BUCKETS, this.#kinds).map(({ bucket, markers, lead }) => {
        const mark = node("button", { type: "button", className: "sandbox-timeline-mark", title: markers.slice(0, 8).map((marker) =>
          `tick ${marker.tick}: ${describeMarker(marker)}`).join("\n") + (markers.length > 8 ? `\n… ${markers.length - 8} more` : "") });
        mark.dataset["tick"] = String(lead.tick);
        mark.dataset["index"] = String(playback.markers.indexOf(lead));
        mark.dataset["kind"] = lead.kind;
        mark.style.left = `${((bucket + 0.5) / BUCKETS) * 100}%`;
        mark.style.background = COLOUR.get(lead.kind) ?? "#ccc";
        return mark;
      }));
      this.#limitShade.style.left = `${((playback.limit - playback.start) / span) * 100}%`;
      // A compared recording's markers on a second lane, ticks from its start on this one's scale, and where the
      // two part (#1785).
      const other = this.#other;
      this.#otherMarks.replaceChildren(...(other ? bucketMarkers(other.markers, other.start, other.start + span, BUCKETS, this.#kinds)
        .map(({ bucket, markers, lead }) => {
          const mark = node("span", { className: "sandbox-timeline-mark", title: markers.slice(0, 8).map((marker) =>
            `other +${marker.tick - other.start}: ${describeMarker(marker)}`).join("\n") });
          mark.style.left = `${((bucket + 0.5) / BUCKETS) * 100}%`;
          mark.style.background = COLOUR.get(lead.kind) ?? "#ccc";
          return mark;
        }) : []));
      const parted = this.#comparison?.firstDivergence;
      this.#divergence.hidden = parted === undefined;
      if (parted !== undefined) {
        this.#divergence.style.left = `${(parted / span) * 100}%`;
        this.#divergence.title = `The zones part at +${parted} ticks`;
      }
    }
    const head = (playback.playhead - playback.start) / span;
    if (head !== this.#shownHead) {
      this.#shownHead = head;
      this.#head.style.left = `${head * 100}%`;
    }
  }

  #jump(direction: 1 | -1): void {
    const playback = this.#requirePlayback();
    const marker = playback.nextMarker(direction, this.#kinds);
    if (marker) {
      playback.seek(marker.tick);
      playback.pause();
    }
  }

  #key(event: KeyboardEvent): void {
    const playback = this.#playback;
    if (!playback || this.#root.hidden || event.target instanceof HTMLInputElement || event.target instanceof HTMLSelectElement
      || event.target instanceof HTMLTextAreaElement) { return; }
    const actions: Record<string, () => void> = {
      " ": () => playback.toggle(), ",": () => playback.step(-1), ".": () => playback.step(1),
      "[": () => this.#jump(-1), "]": () => this.#jump(1),
    };
    const action = actions[event.key];
    if (!action || event.repeat && event.key === " ") { return; }
    event.preventDefault();
    event.stopImmediatePropagation();
    this.#act(action);
  }

  #save(): void {
    const json = this.#requirePlayback().recording;
    const name = `Fight ${new Date().toLocaleString()}`;
    const list = [{ name, json }, ...this.#savedList()].slice(0, MAX_SAVED);
    try {
      this.host.storage?.setItem(SAVED_KEY, JSON.stringify(list));
    } catch {
      throw new Error("This browser has no room for another recording: export it instead.");
    }
    this.#fillSaved();
    this.#detail.textContent = `Saved as "${name}".`;
  }

  #savedList(): Saved[] {
    try {
      const parsed = JSON.parse(this.host.storage?.getItem(SAVED_KEY) ?? "[]") as unknown;
      return Array.isArray(parsed) ? parsed.filter((entry): entry is Saved =>
        typeof entry?.name === "string" && typeof entry?.json === "string") : [];
    } catch {
      return [];
    }
  }

  #fillSaved(): void {
    const saved = this.#savedList();
    const options = () => saved.map((entry) => node("option", { value: entry.name }, entry.name));
    this.#saved.replaceChildren(node("option", { value: "" }, saved.length > 0 ? "Saved recordings…" : "No saved recordings"),
      ...options());
    this.#compareWith.replaceChildren(node("option", { value: "" }, "Choose a fight…"),
      node("option", { value: "previous" }, "Previous fight"), ...options());
  }

  #host(): NonNullable<ReturnType<NonNullable<WorldSource["sandbox"]>>> {
    const host = this.#source?.sandbox?.();
    if (!host) { throw new Error("The sandbox is not open."); }
    return host;
  }

  #requirePlayback(): SandboxPlayback {
    if (!this.#playback) { throw new Error("No recording is playing back."); }
    return this.#playback;
  }

  #act(action: () => void): void {
    this.#error = null;
    try {
      action();
    } catch (error) {
      this.#error = error instanceof Error ? error.message : String(error);
    }
    this.#showProblem(this.#error ?? "");
  }
}
