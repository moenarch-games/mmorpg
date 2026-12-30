/**
 * The Action Lab (#381, Atlas 5.6.1/5.6.3/5.6.5): a configurable ephemeral character in a fresh
 * local world, with its kit's moves, a tick timeline and an inspector synchronized to the
 * authoritative fighter (#1896) the zone reports through `LocalZone.actionInspection`.
 *
 * The page owns no rules here: it only shows what the zone reports, pauses, steps and scrubs the
 * recorded ticks of the scenario source, and restarts the lab with another validated setup.
 */
import { node as element } from "../dom";
import type { ContentCatalog } from "./catalog";
import type { ScenarioFrame } from "./scenario-source";
import { DEFAULT_BLEND, type AnimationBlend, type ViewerAnimation } from "./unit-presenter";

export type LabGear = "starter" | "standard" | "none";

/** A lab character setup, carried in the URL so a reset reproduces it. */
export type LabSetup = {
  className: string;
  level: number;
  gear: LabGear;
  /** A main-hand catalog item replacing the gear's weapon, or 0 to keep it. */
  mainHand: number;
  /** The class resource at the start, or null for the level's usual start. */
  resource: number | null;
  /** The sword's and spear's mastery level (#915), to try their techniques at once; 0 untrained. */
  mastery?: number;
};

export type LabOptions = { maxLevel: number; mainHand: readonly { id: number; name: string }[] };

/** One move of a kit with its timing: `cut` and `release` are ticks into its motion. */
export type LabMove = {
  id: string; motion: string; ability: string | null; ticks: number; ms: number;
  cut: readonly [number, number] | null; release: number | null;
  recoveryTicks: number; recoveryMs: number; reachCm: number; holdMs: number; opens: boolean;
  /** Plays a sampled take with its own timing. */
  sampled: boolean;
};

/** The kit a fighter plays by, from `actionKit()`: its weapon, class, rule files, moves and slots. */
export type LabKit = {
  tickHz: number; weapon: string | null; shield: boolean; class: string | null; files: readonly string[];
  moves: readonly LabMove[];
  slots: readonly { cost: number; cooldownMs: number; placed: boolean }[];
};

/** The rows the lab shows, in order: the body, the fighter's move, what waits or charges, what is done to it. */
export const LAB_REGIONS: readonly string[] = ["Movement", "Fight", "Held", "State"];

/** One tick's `actionInspection()`. */
export type Inspection = {
  tick: number;
  regions: readonly { region: string; action: string | null; phase: string | null }[];
  /** The running move, the tick it is in and how far the body leans after the aim. */
  act: { move: string; tick: number; ticks: number | null; leanDegrees: number; struck: number } | null;
  /** The chain move the next basic press plays, and the ticks left to continue the chain. */
  nextChain: number; chainWindow: number;
  /** Ticks of recovery left, of the opening left, and held charge. */
  recovery: number; opening: number; charge: number;
  queued: string | null;
  /** What a press of each slot would meet now. */
  slots: readonly string[];
  /** The body after the last physics step: centre (cm), horizontal and vertical speed (cm/s). */
  motion: { position: readonly number[]; speed: number; vertical: number } | null;
};

/** The body's speed in one line. */
export function explainMotion(motion: Inspection["motion"]): string {
  if (!motion) { return "—"; }
  const vertical = motion.vertical === 0 ? "" : `, ${motion.vertical > 0 ? "↑" : "↓"} ${Math.abs(motion.vertical)} cm/s`;
  return `${motion.speed} cm/s${vertical}`;
}

/** A move's timing in one line, e.g. `41 t (683 ms), cuts 10–19, recovers 34 t, reach 190 cm`. */
export function explainMove(move: LabMove): string {
  const strikes = move.cut ? `cuts ${move.cut[0]}–${move.cut[1]}` : move.release !== null ? `looses at ${move.release}` : null;
  return [
    ...(move.holdMs > 0 ? [`held ${move.holdMs} ms`] : []),
    `${move.ticks} t (${move.ms} ms)`, ...(strikes ? [strikes] : []), `recovers ${move.recoveryTicks} t`,
    ...(move.cut && move.reachCm > 0 ? [`reach ${move.reachCm} cm`] : []),
    ...(move.opens ? ["opens"] : []),
  ].join(", ");
}

/** What the fighter is doing and what comes next, as named lines. */
export function explainFighter(inspection: Inspection): [string, string][] {
  const { act } = inspection;
  return [
    ["Move", act ? `${act.move}, tick ${act.tick}${act.ticks === null ? "" : ` of ${act.ticks}`}${act.leanDegrees ? `, leaning ${act.leanDegrees}°` : ""}` : "none"],
    ...(act ? [["Struck", String(act.struck)] as [string, string]] : []),
    ["Recovery", inspection.recovery > 0 ? `${inspection.recovery} t left` : "free"],
    ["Next press", `chain ${inspection.nextChain}${inspection.chainWindow > 0 ? `, for ${inspection.chainWindow} t` : ""}`],
    ["Waiting", inspection.queued ?? "nothing"],
    ["Charge", inspection.charge > 0 ? `${inspection.charge} t` : "none"],
    ["Opening", inspection.opening > 0 ? `${inspection.opening} t left` : "none"],
    ...inspection.slots.map((verdict, index) => [`Slot ${index + 1}`, verdict] as [string, string]),
    ["Speed", explainMotion(inspection.motion)],
  ];
}

export const LAB_SCENARIO = "action-lab";

/** Ready-made setups (Atlas 5.6.3); each restarts the lab reproducibly. */
export const LAB_PRESETS: readonly { name: string; setup: LabSetup }[] = [
  { name: "Warden combo", setup: { className: "warden", level: 6, gear: "standard", mainHand: 0, resource: 60 } },
  { name: "Fresh Warden", setup: { className: "warden", level: 1, gear: "starter", mainHand: 0, resource: null } },
  // A spear master (#915): the Militia Spear and mastery 1, for the Running Thrust.
  { name: "Spear master", setup: { className: "warden", level: 6, gear: "standard", mainHand: 23, resource: 60, mastery: 1 } },
  { name: "Ranger", setup: { className: "ranger", level: 6, gear: "standard", mainHand: 0, resource: null } },
  { name: "Arcanist", setup: { className: "arcanist", level: 8, gear: "standard", mainHand: 0, resource: null } },
];

const DEFAULT_SETUP = LAB_PRESETS[0]!.setup;
const GEARS: readonly LabGear[] = ["starter", "standard", "none"];

function integer(value: string | null, name: string, fallback: number): number {
  if (value === null || value === "") { return fallback; }
  if (!/^\d{1,5}$/.test(value)) { throw new Error(`Action Lab ${name} "${value}" is not a whole number.`); }
  return Number(value);
}

/** The lab setup in `?scenario=action-lab&class=…&level=…&gear=…&weapon=…&resource=…`. */
export function labSetupFromQuery(search: string): LabSetup {
  const query = new URLSearchParams(search);
  const gear = query.get("gear") ?? DEFAULT_SETUP.gear;
  if (!GEARS.includes(gear as LabGear)) { throw new Error(`Action Lab gear "${gear}" is not one of ${GEARS.join(", ")}.`); }
  const resource = query.get("resource");
  const mastery = integer(query.get("mastery"), "mastery", 0);
  return {
    className: query.get("class") ?? DEFAULT_SETUP.className,
    level: integer(query.get("level"), "level", DEFAULT_SETUP.level),
    gear: gear as LabGear,
    mainHand: integer(query.get("weapon"), "weapon", 0),
    resource: resource === null || resource === "" ? null : integer(resource, "resource", 0),
    // Only a trained setup names its mastery (#915), so an untrained one stays as it was.
    ...(mastery ? { mastery } : {}),
  };
}

/** The page query that restarts the lab with `setup` and `seed`. */
export function labQuery(setup: LabSetup, seed: bigint): string {
  const query = new URLSearchParams({ scenario: LAB_SCENARIO, class: setup.className, level: String(setup.level), gear: setup.gear });
  if (setup.mainHand !== 0) { query.set("weapon", String(setup.mainHand)); }
  if (setup.resource !== null) { query.set("resource", String(setup.resource)); }
  if (setup.mastery) { query.set("mastery", String(setup.mastery)); }
  if (seed !== 0n) { query.set("seed", String(seed)); }
  return `?${query}`;
}

/** A run of ticks one region spent in one action and phase. */
export type TimelineSegment = { action: string; phase: string | null; from: number; to: number };

/** Per region, the runs of active actions over `frames` (ticks without inspection are skipped). */
export function timelineSegments(frames: readonly { tick: number; inspection: Inspection }[], regions: readonly string[]):
  Map<string, TimelineSegment[]> {
  const rows = new Map<string, TimelineSegment[]>(regions.map((region) => [region, []]));
  for (const { tick, inspection } of frames) {
    for (const report of inspection.regions) {
      const row = rows.get(report.region);
      if (!row || report.action === null) { continue; }
      const last = row.at(-1);
      if (last && last.action === report.action && last.phase === report.phase && last.to === tick - 1) {
        last.to = tick;
      } else {
        row.push({ action: report.action, phase: report.phase, from: tick, to: tick });
      }
    }
  }
  return rows;
}

const REGION_NAMES: Readonly<Record<string, string>> = { all: "body", upper: "upper body", lower: "legs", fingers_l: "left fingers", fingers_r: "right fingers" };

/**
 * The posed layers by body region with their weights (#384), e.g.
 * `legs Jump_Land 0.62 + Jump_Loop 0.38 · upper body Sword_Attack 1.00`.
 */
export function describeAnimation(animation: ViewerAnimation | null): string {
  if (!animation) { return "procedural"; }
  const regions = new Map<string, string[]>();
  for (const layer of animation.layers) {
    const name = REGION_NAMES[layer.mask] ?? layer.mask;
    regions.set(name, [...(regions.get(name) ?? []), `${layer.clip} ${layer.weight.toFixed(2)}`]);
  }
  return [...regions].map(([name, layers]) => `${name} ${layers.join(" + ")}`).join(" · ") || "rest pose";
}

/** A blend from the lab's four inputs, or null while one is not a number in 0–1. */
export function parseBlend(values: readonly [string, string, string, string]): AnimationBlend | null {
  const numbers = values.map((value) => (value.trim() === "" ? Number.NaN : Number(value)));
  if (numbers.some((value) => !Number.isFinite(value) || value < 0 || value > 1)) { return null; }
  const [lowerSeconds, upperSeconds, lowerWeight, upperWeight] = numbers as [number, number, number, number];
  return { lowerSeconds, upperSeconds, lowerWeight, upperWeight };
}

/** What the presenter showed at one recorded tick: each region's target clip and the layers as text. */
type AnimationRecord = { upper: string; lower: string; text: string };

/** Runs of ticks one region's target clip held over `records` (ordered by tick); a frame spanning a few ticks records only its last, so short gaps join. */
function clipSegments(records: readonly (readonly [number, string])[]): TimelineSegment[] {
  const segments: TimelineSegment[] = [];
  for (const [tick, clip] of records) {
    const last = segments.at(-1);
    if (last && last.action === clip && tick - last.to <= 4) {
      last.to = tick;
    } else {
      if (last && tick - last.to <= 4) { last.to = tick - 1; }
      segments.push({ action: clip, phase: null, from: tick, to: tick });
    }
  }
  return segments;
}

export type LabControls = {
  togglePause(): void;
  step(): void;
  /** A recorded tick to show, or null for live. */
  scrub(tick: number | null): void;
  apply(setup: LabSetup): void;
  /** Tunes the visual blend only (#384); the zone's timeline and eligibility stay as they are. */
  blend(blend: AnimationBlend): void;
};

/** The viewer facts the inspector shows besides the fighter. */
export type LabViewer = { level: number; health: number; maxHealth: number; resource: string | null; clip: string | null;
  /** The layered animation the shared presenter chose (#384), null when procedural. */
  animation: ViewerAnimation | null };

const TIMELINE_TICKS = 150;

export function section(title: string, body: HTMLElement): HTMLDetailsElement {
  const details = element("details", { open: true });
  details.append(element("summary", {}, title), body);
  return details;
}

/** The lab's dock beside the arena: setup, playback and timeline, the kit's moves and inspector. */
export class ActionLabPanel {
  readonly #root: HTMLElement;
  #kit: LabKit;
  readonly #controls: LabControls;
  readonly #status = element("p", { className: "lab-status" });
  readonly #pause = element("button", { type: "button" });
  readonly #tickInput = element("input", { type: "number", min: "0", step: "1", title: "Show tick" });
  readonly #slider = element("input", { type: "range", min: "0", max: "0", step: "1", title: "Scrub recorded ticks" });
  readonly #timeline = element("div", { className: "lab-timeline" });
  readonly #chart = element("div", { className: "lab-chart" });
  readonly #inspector = element("div", { className: "lab-inspector" });
  readonly #animation = element("p", { className: "lab-animation" });
  /** The presenter's animation at each live tick, so a scrubbed tick shows what was drawn then. */
  readonly #animationAt = new Map<number, AnimationRecord>();
  /** The kit's move the inspector shows beside the fighter. */
  #selection: string | null = null;
  #renderedKey = "";
  #shown: { tick: number; inspection: Inspection } | null = null;
  readonly #parsed = new WeakMap<ScenarioFrame, Inspection>();
  #first = 0;

  constructor(root: HTMLElement, kit: LabKit, options: LabOptions, catalog: ContentCatalog, setup: LabSetup, controls: LabControls) {
    this.#root = root;
    this.#kit = kit;
    this.#controls = controls;
    const collapse = element("button", { type: "button", title: "Collapse or expand the lab" }, "Hide");
    collapse.addEventListener("click", () => {
      const collapsed = root.classList.toggle("collapsed");
      collapse.textContent = collapsed ? "Show" : "Hide";
    });
    root.replaceChildren(
      element("header", { className: "lab-header" }, element("h2", {}, "Action Lab"), this.#status, collapse),
      section("Character", this.#setupForm(options, catalog, setup)),
      section("Timeline", this.#playback()),
      section("Animation", this.#blendForm()),
      section("Moves", this.#chart),
      section("Inspector", this.#inspector),
    );
  }

  /** Shows the moves of `kit`: the arena restarted under other rules or with another character. */
  setKit(kit: LabKit): void {
    this.#kit = kit;
    this.#select(null);
  }

  /** Adds a dock section after the timeline, such as the experiments (#382). */
  addSection(title: string, body: HTMLElement): void {
    this.#root.querySelector("details:nth-of-type(2)")?.after(section(title, body));
  }

  #setupForm(options: LabOptions, catalog: ContentCatalog, setup: LabSetup): HTMLElement {
    const form = element("form", { className: "lab-setup" });
    const classSelect = element("select", { name: "class" });
    for (const record of catalog.classes.values()) {
      classSelect.append(element("option", { value: record.name, selected: record.name === setup.className }, record.name));
    }
    const level = element("input", { type: "number", name: "level", min: "1", max: String(options.maxLevel), step: "1", value: String(setup.level) });
    const gear = element("select", { name: "gear" });
    for (const value of GEARS) { gear.append(element("option", { value, selected: value === setup.gear }, value)); }
    const weapon = element("select", { name: "weapon" });
    weapon.append(element("option", { value: "0", selected: setup.mainHand === 0 }, "gear's weapon"));
    for (const item of options.mainHand) {
      weapon.append(element("option", { value: String(item.id), selected: item.id === setup.mainHand }, item.name));
    }
    const resource = element("input", { type: "number", name: "resource", min: "0", step: "1", placeholder: "level start",
      value: setup.resource === null ? "" : String(setup.resource) });
    const abilities = element("p", { className: "lab-abilities" });
    const showAbilities = () => {
      const names = [...catalog.abilities.values()]
        .filter((ability) => ability.user === classSelect.value && ability.level <= Number(level.value))
        .map((ability) => ability.name);
      abilities.textContent = `Abilities: ${names.join(", ") || "none"}`;
    };
    classSelect.addEventListener("change", showAbilities);
    level.addEventListener("input", showAbilities);
    showAbilities();
    const presets = element("div", { className: "lab-presets" });
    for (const preset of LAB_PRESETS) {
      const button = element("button", { type: "button" }, preset.name);
      button.addEventListener("click", () => this.#controls.apply(preset.setup));
      presets.append(button);
    }
    const label = (text: string, input: HTMLElement) => element("label", {}, text, input);
    form.append(
      label("Class", classSelect), label("Level", level), label("Gear", gear), label("Main hand", weapon), label("Resource", resource),
      element("button", { type: "submit" }, "Apply & reset"), abilities, presets,
    );
    form.addEventListener("submit", (event) => {
      event.preventDefault();
      this.#controls.apply({
        className: classSelect.value,
        level: Number(level.value),
        gear: gear.value as LabGear,
        mainHand: Number(weapon.value),
        resource: resource.value === "" ? null : Number(resource.value),
      });
    });
    return form;
  }

  /**
   * The visual blend's exact numeric controls (Atlas 6.6.45): crossfade seconds for the legs and
   * the upper body and the weights of a leg overlay (landing, grounded strike) and an upper-body
   * action (strike, guard). They tune only what is drawn; eligibility stays the zone's.
   */
  #blendForm(): HTMLElement {
    const form = element("form", { className: "lab-blend" });
    const input = (name: string, value: number, title: string) =>
      element("input", { type: "number", name, min: "0", max: "1", step: "0.01", value: String(value), title });
    const inputs = [
      input("lower-seconds", DEFAULT_BLEND.lowerSeconds, "Seconds a legs and pelvis change crossfades over"),
      input("upper-seconds", DEFAULT_BLEND.upperSeconds, "Seconds a strike or guard blends in or out over"),
      input("lower-weight", DEFAULT_BLEND.lowerWeight, "Weight of a landing or grounded strike on the legs"),
      input("upper-weight", DEFAULT_BLEND.upperWeight, "Weight of a strike or guard on the upper body"),
    ] as const;
    const status = element("span", { className: "lab-muted" });
    const send = () => {
      const blend = parseBlend([inputs[0].value, inputs[1].value, inputs[2].value, inputs[3].value]);
      status.textContent = blend ? "" : "Each value is a number from 0 to 1.";
      if (blend) { this.#controls.blend(blend); }
    };
    form.addEventListener("input", send);
    const reset = element("button", { type: "button" }, "Default blend");
    reset.addEventListener("click", () => {
      inputs[0].value = String(DEFAULT_BLEND.lowerSeconds);
      inputs[1].value = String(DEFAULT_BLEND.upperSeconds);
      inputs[2].value = String(DEFAULT_BLEND.lowerWeight);
      inputs[3].value = String(DEFAULT_BLEND.upperWeight);
      send();
    });
    form.addEventListener("submit", (event) => { event.preventDefault(); });
    const label = (text: string, field: HTMLElement) => element("label", {}, text, field);
    form.append(
      label("Legs blend (s)", inputs[0]), label("Upper blend (s)", inputs[1]),
      label("Legs overlay weight", inputs[2]), label("Upper action weight", inputs[3]), reset, status,
    );
    return element("div", {}, this.#animation, form);
  }

  #playback(): HTMLElement {
    const step = element("button", { type: "button" }, "Step (F8)");
    const live = element("button", { type: "button" }, "Live");
    this.#pause.addEventListener("click", () => this.#controls.togglePause());
    step.addEventListener("click", () => this.#controls.step());
    live.addEventListener("click", () => this.#controls.scrub(null));
    this.#slider.addEventListener("input", () => this.#controls.scrub(Number(this.#slider.value)));
    this.#tickInput.addEventListener("change", () => this.#controls.scrub(Number(this.#tickInput.value)));
    this.#timeline.addEventListener("click", (event) => {
      const track = event.target instanceof Element ? event.target.closest(".lab-track") : null;
      if (!track) { return; }
      const box = track.getBoundingClientRect();
      const fraction = Math.min(Math.max((event.clientX - box.left) / box.width, 0), 1);
      this.#controls.scrub(this.#first + Math.round(fraction * (TIMELINE_TICKS - 1)));
    });
    const bar = element("div", { className: "lab-playback" }, this.#pause, step, live, element("label", {}, "Tick ", this.#tickInput));
    return element("div", {}, bar, this.#slider, this.#timeline);
  }

  /** Redraws for the source's recorded ticks, the shown one and the viewer; skips unchanged frames. */
  update(frames: readonly ScenarioFrame[], shown: ScenarioFrame | null, paused: boolean, viewer: LabViewer): void {
    const shownTick = shown ? Number(shown.tick) : null;
    const first = Number(frames[0]?.tick ?? 0n);
    const last = Number(frames.at(-1)?.tick ?? 0n);
    // The live animation is recorded against the latest tick; a scrubbed tick shows its record.
    const live = shownTick === null || shownTick >= last;
    const text = describeAnimation(viewer.animation);
    if (live) {
      this.#animationAt.set(last, { upper: viewer.animation?.upper[0] ?? "procedural", lower: viewer.animation?.lower[0] ?? "procedural", text });
      for (const tick of this.#animationAt.keys()) {
        if (tick >= first) { break; }
        this.#animationAt.delete(tick);
      }
    }
    const shownAnimation = live ? text : this.#animationAt.get(shownTick ?? last)?.text ?? "not recorded";
    const readout = `${live ? "Now" : `Tick ${shownTick}`}: ${shownAnimation}`;
    if (this.#animation.textContent !== readout) { this.#animation.textContent = readout; }
    const key = `${frames.at(-1)?.tick}|${shown?.tick}|${paused}|${this.#selection}|${viewer.clip}|${viewer.animation?.lower[0]}|${viewer.health}|${viewer.resource}`;
    if (key === this.#renderedKey) { return; }
    this.#renderedKey = key;
    // Only the timeline's window is parsed, once per recorded frame.
    const windowStart = Math.max(first, Math.min(Math.max((shownTick ?? last) + 10, TIMELINE_TICKS - 1), last) - TIMELINE_TICKS);
    const parsed = frames.flatMap((frame) => {
      if (frame.inspection === null || Number(frame.tick) < windowStart) { return []; }
      let inspection = this.#parsed.get(frame);
      if (!inspection) {
        inspection = JSON.parse(frame.inspection) as Inspection;
        this.#parsed.set(frame, inspection);
      }
      return [{ tick: Number(frame.tick), inspection }];
    });
    this.#shown = parsed.find((frame) => frame.tick === shownTick) ?? null;
    this.#pause.textContent = paused ? "Play (F7)" : "Pause (F7)";
    this.#slider.min = String(first);
    this.#slider.max = String(last);
    this.#slider.value = String(shownTick ?? last);
    this.#tickInput.value = String(shownTick ?? last);
    this.#status.textContent = `${paused ? "Paused" : "Live"} · tick ${shownTick ?? "—"}${shownTick !== null && shownTick < last ? ` of ${last}` : ""} · ${this.#kit.tickHz} Hz`;
    this.#renderTimeline(parsed, shownTick ?? last);
    this.#renderChart();
    this.#renderInspector(viewer, shownAnimation);
  }

  #select(selection: string | null): void {
    this.#selection = selection;
    this.#renderedKey = "";
  }

  #renderTimeline(parsed: readonly { tick: number; inspection: Inspection }[], shownTick: number): void {
    const end = Math.max(shownTick + 10, TIMELINE_TICKS - 1);
    const last = parsed.at(-1)?.tick ?? 0;
    this.#first = Math.max(0, Math.min(end, last) - (TIMELINE_TICKS - 1));
    const first = this.#first;
    const visible = parsed.filter((frame) => frame.tick >= first && frame.tick < first + TIMELINE_TICKS);
    const rows = timelineSegments(visible, LAB_REGIONS);
    const x = (tick: number) => ((tick - first) / TIMELINE_TICKS) * 100;
    const row = (name: string, blocks: HTMLElement[]) => {
      const head = element("span", { className: "lab-playhead" });
      head.style.left = `${x(shownTick)}%`;
      return element("div", { className: "lab-row" }, element("span", { className: "lab-row-name" }, name),
        element("div", { className: "lab-track" }, ...blocks, head));
    };
    const rowsHtml = [...rows].map(([region, segments]) => {
      const blocks = segments.map((segment) => element("span", {
        className: `lab-segment phase-${(segment.phase ?? "active").toLowerCase()}`,
        title: `${segment.action} ${segment.phase ?? ""} · ticks ${segment.from}–${segment.to}`,
        textContent: segment.action,
      }));
      blocks.forEach((block, index) => {
        const segment = segments[index]!;
        block.style.left = `${x(segment.from)}%`;
        block.style.width = `${Math.max(x(segment.to + 1) - x(segment.from), 0.6)}%`;
      });
      return row(region, blocks);
    });
    // What the presenter drew beside the zone's actions (#384): each region's target clip.
    const recorded = [...this.#animationAt].filter(([tick]) => tick >= first && tick < first + TIMELINE_TICKS);
    const clipRow = (name: string, region: "upper" | "lower") => row(name, clipSegments(recorded.map(([tick, record]) => [tick, record[region]]))
      .map((segment) => {
        const block = element("span", {
          className: "lab-segment phase-clip", title: `${segment.action} · ticks ${segment.from}–${segment.to}`, textContent: segment.action,
        });
        block.style.left = `${x(segment.from)}%`;
        block.style.width = `${Math.max(x(segment.to + 1) - x(segment.from), 0.6)}%`;
        return block;
      }));
    this.#timeline.replaceChildren(...rowsHtml, clipRow("Upper body", "upper"), clipRow("Legs", "lower"));
  }

  #renderChart(): void {
    const inspection = this.#shown?.inspection;
    const now = LAB_REGIONS.map((region) => {
      const report = inspection?.regions.find((entry) => entry.region === region);
      return element("div", { className: "lab-region" }, element("h3", {}, region),
        element("span", { className: report?.action ? "" : "lab-muted" }, report?.action ? `${report.action} · ${report.phase ?? "Active"}` : "—"));
    });
    const moves = this.#kit.moves.map((move) => {
      const act = inspection?.act?.move === move.id ? inspection.act : null;
      const button = element("button", {
        type: "button", title: explainMove(move),
        className: `lab-node${act ? " active" : ""}${this.#selection === move.id ? " selected" : ""}`,
        textContent: `${move.id} · ${move.ability ?? move.motion}${act ? ` · ${act.tick}t` : ""}`,
      });
      button.addEventListener("click", () => this.#select(this.#selection === move.id ? null : move.id));
      return button;
    });
    const kit = this.#kit;
    this.#chart.replaceChildren(
      element("div", { className: "lab-regions" }, ...now),
      element("p", { className: "lab-muted" }, `${kit.weapon ?? "unsupported weapon"}${kit.shield ? " and shield" : ""}, ${kit.class ?? "no class"}: choose a move to inspect it.`),
      element("div", { className: "lab-moves" }, ...moves));
  }

  #renderInspector(viewer: LabViewer, animation: string): void {
    const rows: [string, string][] = [];
    const inspection = this.#shown?.inspection;
    const move = this.#kit.moves.find((entry) => entry.id === this.#selection);
    if (move) {
      const slot = /^slot (\d)/.exec(move.id);
      const cost = slot ? this.#kit.slots[Number(slot[1]) - 1] : undefined;
      rows.push([move.id, explainMove(move)], ["Motion", `${move.motion}${move.sampled ? " (sampled take)" : ""}`]);
      if (move.ability) { rows.push(["Ability", move.ability]); }
      if (cost) { rows.push(["Cost", `${cost.cost} % of the bar`], ["Cooldown", `${cost.cooldownMs} ms`]); }
    }
    if (inspection) { rows.push(...explainFighter(inspection)); }
    rows.push(["Level", String(viewer.level)], ["Health", `${viewer.health} / ${viewer.maxHealth}`],
      ["Resource", viewer.resource ?? "—"], ["Clip", viewer.clip ?? "procedural"], ["Animation", animation]);
    const list = element("dl");
    for (const [name, value] of rows) { list.append(element("dt", {}, name), element("dd", {}, value)); }
    this.#inspector.replaceChildren(list);
  }
}
