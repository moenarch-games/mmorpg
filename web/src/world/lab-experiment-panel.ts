/**
 * The Action Lab's experiments section (#382): record the arena's inputs as a named scenario, edit
 * its command timeline tick by tick, edit two experimental rule configurations (A and B), replay
 * the scenario in the arena under either, and compare both runs side by side with the tick their
 * canonical state diverges at. Every run is the shared simulation's (`LabExperiments`); nothing
 * here decides an outcome, and nothing reaches production rules or stored characters.
 */
import { ticksFromMs, wireCatalog } from "../replication";
import { node as element } from "../dom";
import type { LabKit, LabSetup } from "./action-lab";
import {
  arrivalText, copyConfig, editedValue, exportBundle, importFile, insertCopy, isMovement, LOCAL_NETWORK, moveCommand, NETWORK_PRESETS,
  promoteCommand, promotionFileName, promotionRequest, removeCommand, ruleFields, SCENARIO_FORMAT, setDuration, setEdit, shortLabel,
  type ConfigCheck, type LabComparison, type LabConfig, type LabConfigVersion, type LabFinding, type LabLibrary, type LabNetwork,
  type LabRuleFiles, type LabRun, type LabScenario,
} from "./lab-experiment";
import type { LabExperiments } from "./wasm-runtime";

export type ExperimentControls = {
  /** What the arena recorded since its fresh start. */
  recording(): { commands: readonly { tick: number; bytes: string }[]; ticks: number; digest: string | null };
  /** The recording's size, cheaply. */
  recordingStatus(): { commands: number; ticks: number };
  replaying(): boolean;
  /** Restarts the arena fresh with `setup` under `config`, the player in control. */
  playLive(setup: LabSetup, config: LabConfig): Promise<void>;
  /** Restarts the arena replaying `scenario` under `config`, pausing at `pauseAt` when given. */
  replay(scenario: LabScenario, config: LabConfig, pauseAt: number | null): Promise<void>;
  /** Ends a replay: the player takes over where it is. */
  takeOver(): void;
};

type Slot = "a" | "b";
const MOTIONS = "fight/motions.json";

/** `/chain/0/strike/damage_percent` as `chain 1 strike damage percent`. */
const fieldLabel = (path: string) => path.split("/").slice(1)
  .map((part) => /^\d+$/.test(part) ? String(Number(part) + 1) : part.replaceAll("_", " ")).join(" ");

const versionKey = (version: LabConfigVersion) => `${version.name}\u0000${version.version}`;

const FINDING_TITLES: Record<LabFinding["kind"], string> = {
  refusedInput: "Refused input",
  lostInput: "Lost input",
  inputLag: "Input-to-action lag",
  whiff: "Whiff",
  moveRegression: "Move regression",
};

function download(name: string, text: string): void {
  const link = element("a", { href: URL.createObjectURL(new Blob([text], { type: "application/json" })), download: name });
  link.click();
  URL.revokeObjectURL(link.href);
}

export class ExperimentPanel {
  readonly root = element("div", { className: "lab-experiments" });
  readonly #runtime: LabExperiments;
  readonly #library: LabLibrary;
  readonly #controls: ExperimentControls;
  readonly #seed: bigint;
  readonly #recordingStatus = element("p", { className: "lab-muted" });
  readonly #scenarioBox = element("div");
  readonly #configBox = element("div");
  readonly #compareBox = element("div", { className: "lab-compare" });
  readonly #promoteBox = element("div", { className: "lab-promote" });
  /** The saved version explicitly chosen for promotion (`versionKey`), or "". */
  #promoting = "";
  #promotionNote = "";
  #setup: LabSetup;
  /** The kit of the lab character, and the rule files its fight is played by. */
  #kit: LabKit;
  readonly #files: LabRuleFiles;
  /** The rule file the editor shows. */
  #file: string;
  #scenario: LabScenario | null = null;
  #configs: Record<Slot, LabConfig>;
  #checks: Record<Slot, ConfigCheck>;
  #editing: Slot = "b";
  /** Whether the timeline lists movement commands; hidden by default (#382), always replayed. */
  #showMovement = false;
  /** The configuration the arena runs now. */
  #live: Slot | null = null;
  #comparison: LabComparison | null = null;
  /** The simulated network the comparison runs across (#415). */
  #network: LabNetwork = LOCAL_NETWORK;
  #error: string | null = null;
  #refreshTimer: ReturnType<typeof setTimeout> | null = null;

  constructor(runtime: LabExperiments, library: LabLibrary, setup: LabSetup, seed: bigint, controls: ExperimentControls) {
    this.#runtime = runtime;
    this.#library = library;
    this.#setup = setup;
    this.#kit = runtime.kit(setup, null);
    this.#files = runtime.ruleFiles();
    this.#file = this.#kit.files[0] ?? "fight/tuning.json";
    this.#seed = seed;
    this.#controls = controls;
    const baseline = runtime.baseline();
    this.#configs = { a: baseline, b: copyConfig(baseline, "Experiment B") };
    this.#checks = { a: runtime.check(this.#configs.a), b: runtime.check(this.#configs.b) };
    this.root.append(this.#recordingBar(), this.#scenarioBox, this.#configBox, this.#compareBox, this.#promoteBox);
    this.#render();
  }

  /** Refreshes the live recording line; cheap enough for every frame. */
  update(): void {
    const recording = this.#controls.recordingStatus();
    const live = this.#live === null ? "production rules" : `${this.#live.toUpperCase()} (${this.#configs[this.#live].name})`;
    const text = this.#controls.replaying()
      ? `Replaying under ${live} · tick ${recording.ticks}`
      : `Recording ${recording.commands} commands over ${recording.ticks} ticks under ${live}`;
    if (this.#recordingStatus.textContent !== text) { this.#recordingStatus.textContent = text; }
  }

  #recordingBar(): HTMLElement {
    const name = element("input", { type: "text", value: "Combo", title: "Scenario name", className: "lab-name" });
    const save = element("button", { type: "button", title: "Keep the arena's inputs since its fresh start as the scenario" }, "Save recording");
    const restart = element("button", { type: "button", title: "Restart the arena fresh: a new recording" }, "Record anew");
    const takeOver = element("button", { type: "button", title: "Stop replaying and play on from here" }, "Take over");
    save.addEventListener("click", () => {
      const recording = this.#controls.recording();
      const config = this.#live === null ? null : this.#checks[this.#live];
      const identity = config?.identity ?? this.#runtime.check(this.#runtime.baseline()).identity;
      this.#setScenario({
        format: SCENARIO_FORMAT, name: name.value.trim() || "Scenario", setup: this.#setup, seed: String(this.#seed),
        contentRevision: this.#runtime.contentRevision(), protocolId: wireCatalog().protocolId, ticks: Math.max(recording.ticks, 1),
        commands: [...recording.commands],
        recorded: recording.digest && identity ? { config: identity, digest: recording.digest } : null,
      });
      this.#library.saveScenario(this.#scenario!);
    });
    restart.addEventListener("click", () => void this.#playLive(this.#live ?? "a"));
    takeOver.addEventListener("click", () => this.#controls.takeOver());
    return element("div", {}, element("div", { className: "lab-playback" }, name, save, restart, takeOver), this.#recordingStatus);
  }

  async #playLive(slot: Slot): Promise<void> {
    if (!this.#valid(slot)) { return; }
    this.#live = slot;
    await this.#controls.playLive(this.#setup, this.#configs[slot]);
    this.#render();
  }

  async #replay(slot: Slot, pauseAt: number | null): Promise<void> {
    const scenario = this.#scenario;
    if (!scenario || !this.#valid(slot)) { return; }
    this.#live = slot;
    this.#setup = scenario.setup;
    this.#kit = this.#runtime.kit(scenario.setup, null);
    await this.#controls.replay(scenario, this.#configs[slot], pauseAt);
    this.#render();
  }

  #valid(slot: Slot): boolean {
    const check = this.#checks[slot];
    if (check.error) { this.#error = `${slot.toUpperCase()}: ${check.error}`; this.#render(); }
    return check.error === null;
  }

  #setScenario(scenario: LabScenario | null): void {
    this.#scenario = scenario;
    this.#scheduleCompare();
  }

  #setConfig(slot: Slot, config: LabConfig): void {
    this.#configs[slot] = config;
    this.#checks[slot] = this.#runtime.check(config);
    this.#scheduleCompare();
  }

  /** Re-runs the comparison shortly after an edit (and renders now). */
  #scheduleCompare(): void {
    this.#render();
    if (this.#refreshTimer !== null) { clearTimeout(this.#refreshTimer); }
    this.#refreshTimer = setTimeout(() => {
      this.#refreshTimer = null;
      this.#compare();
    }, 120);
  }

  #compare(): void {
    this.#comparison = null;
    this.#error = null;
    const scenario = this.#scenario;
    if (scenario && !this.#checks.a.error && !this.#checks.b.error) {
      try {
        this.#comparison = this.#runtime.compare(scenario, this.#configs.a, this.#configs.b, this.#network);
      } catch (error) {
        this.#error = error instanceof Error ? error.message : String(error);
      }
    }
    this.#render();
  }

  #render(): void {
    this.#renderScenario();
    this.#renderConfig();
    this.#renderComparison();
    this.#renderPromotion();
  }

  #renderScenario(): void {
    const saved = element("select", { title: "Saved scenarios" });
    saved.append(element("option", { value: "" }, "saved scenarios…"));
    for (const entry of this.#library.scenarios) { saved.append(element("option", { value: entry.name }, entry.name)); }
    saved.addEventListener("change", () => {
      const found = this.#library.scenarios.find((entry) => entry.name === saved.value);
      if (found) { this.#setScenario(found); }
    });
    const exportButton = element("button", { type: "button" }, "Export");
    exportButton.addEventListener("click", () => download(`${this.#scenario?.name ?? "action-lab"}.json`,
      exportBundle({ scenario: this.#scenario, a: this.#configs.a, b: this.#configs.b })));
    const file = element("input", { type: "file", accept: "application/json,.json", title: "Import a scenario or configuration" });
    file.addEventListener("change", () => void file.files?.[0]?.text().then((text) => {
      try {
        const imported = importFile(text);
        if (imported.a) { this.#setConfig("a", imported.a); }
        if (imported.b) { this.#setConfig("b", imported.b); }
        if (imported.scenario !== undefined) { this.#setScenario(imported.scenario); }
      } catch (error) {
        this.#error = error instanceof Error ? error.message : String(error);
        this.#render();
      }
    }));
    const bar = element("div", { className: "lab-playback" }, saved, exportButton, element("label", { className: "lab-import" }, "Import ", file));
    const scenario = this.#scenario;
    if (!scenario) {
      this.#scenarioBox.replaceChildren(bar, element("p", { className: "lab-muted" }, "Play a combo in the arena, then Save recording."));
      return;
    }
    const duration = element("input", { type: "number", min: "1", step: "1", value: String(scenario.ticks), title: "Ticks the scenario lasts" });
    duration.addEventListener("change", () => this.#setScenario(setDuration(scenario, Number(duration.value))));
    const results = this.#comparison?.a.commands ?? [];
    const delaysB = new Map((this.#comparison?.b.commands ?? []).map((command) => [command.index, command]));
    const rows = scenario.commands.flatMap((command, index) => {
      if (!this.#showMovement && isMovement(command)) { return []; }
      const result = results.find((entry) => entry.index === index);
      const other = delaysB.get(index);
      const tick = element("input", { type: "number", min: "0", step: "1", value: String(command.tick), title: "Applied before this tick + 1" });
      tick.addEventListener("change", () => this.#setScenario(moveCommand(scenario, index, Number(tick.value))));
      const button = (text: string, title: string, action: () => LabScenario) => {
        const node = element("button", { type: "button", title }, text);
        node.addEventListener("click", () => this.#setScenario(action()));
        return node;
      };
      const delay = (entry: typeof result) => entry?.delayTicks === null || !entry ? "—" : `${entry.delayTicks} t`;
      return [element("tr", {},
        element("td", {}, tick),
        element("td", { className: "lab-actions" },
          button("−", "One tick earlier", () => moveCommand(scenario, index, command.tick - 1)),
          button("+", "One tick later", () => moveCommand(scenario, index, command.tick + 1)),
          button("⧉", "Insert a copy one tick later", () => insertCopy(scenario, index, command.tick + 1)),
          button("✕", "Remove", () => removeCommand(scenario, index))),
        element("td", { className: "lab-label", title: result?.label ?? command.bytes }, shortLabel(result?.label ?? command.bytes)),
        element("td", { title: "Input-to-effect delay under A / B" }, `${delay(result)} / ${delay(other)}`),
        element("td", { title: "Arrival at the zone under A and the simulated network, and what the press began" }, result ? arrivalText(result) : "—"),
        element("td", { className: result?.refused.length ? "lab-refused" : "" }, result?.refused.length ? `refused ${result.refused.join(", ")}` : "ok"))];
    });
    const recorded = scenario.recorded
      ? `recorded under ${scenario.recorded.config}`
      : "edited (no longer the recording)";
    const movement = scenario.commands.filter(isMovement).length;
    const showMovement = element("input", { type: "checkbox", checked: this.#showMovement, title: "Movement commands are always replayed" });
    showMovement.addEventListener("change", () => { this.#showMovement = showMovement.checked; this.#render(); });
    this.#scenarioBox.replaceChildren(bar,
      element("p", { className: "lab-muted" },
        `${scenario.name}: ${scenario.setup.className} ${scenario.setup.level}, seed ${scenario.seed}, content ${scenario.contentRevision}, ${recorded}.`),
      element("label", {}, "Duration (ticks) ", duration),
      element("label", {}, " ", showMovement, ` Show movement (${movement})`),
      element("div", { className: "lab-scroll" }, element("table", { className: "lab-table" },
        element("thead", {}, element("tr", {}, ...["Tick", "Edit", "Command", "Delay A/B", "Arrival A", "Result A"].map((text) => element("th", {}, text)))),
        element("tbody", {}, ...rows))));
  }

  #renderConfig(): void {
    const slot = this.#editing;
    const config = this.#configs[slot];
    const check = this.#checks[slot];
    const tabs = (["a", "b"] as const).map((entry) => {
      const node = element("button", { type: "button", className: entry === slot ? "selected" : "" }, `${entry.toUpperCase()}: ${this.#configs[entry].name}`);
      node.addEventListener("click", () => { this.#editing = entry; this.#render(); });
      return node;
    });
    const name = element("input", { type: "text", value: config.name, className: "lab-name", title: "Configuration name" });
    name.addEventListener("change", () => this.#setConfig(slot, { ...config, name: name.value }));
    const action = (text: string, title: string, run: () => void) => {
      const node = element("button", { type: "button", title }, text);
      node.addEventListener("click", run);
      return node;
    };
    const savedConfigs = element("select", { title: "Saved configurations" });
    savedConfigs.append(element("option", { value: "" }, "saved configurations…"));
    for (const entry of this.#library.configs) {
      savedConfigs.append(element("option", { value: versionKey(entry) }, `${entry.name} v${entry.version} · ${entry.identity}`));
    }
    savedConfigs.addEventListener("change", () => {
      const found = this.#library.configs.find((entry) => versionKey(entry) === savedConfigs.value);
      if (found) { this.#setConfig(slot, { ...structuredClone(found.config), name: found.name }); }
    });
    const status = check.error
      ? element("p", { className: "lab-refused" }, `Invalid: ${check.error}`)
      : element("p", { className: "lab-muted" }, `${check.identity}${check.baseline ? " · equals production" : " · experimental, lab only"}`);
    const posed = check.error || check.sampledSword ? [] : [element("p", { className: "lab-muted" },
      "The sword's basic chain ships as a sampled take with its own timing. This configuration edits that timing, so the lab plays the chain from the posed motions; it cannot be promoted as is.")];
    const raw = element("textarea", { className: "lab-json", rows: 6, spellcheck: false, value: JSON.stringify(config, null, 1) });
    this.#configBox.replaceChildren(
      element("h3", {}, "Configurations"),
      element("div", { className: "lab-playback" }, ...tabs),
      element("div", { className: "lab-playback" }, name,
        action("Production", "Reset this configuration to the production rules", () => this.#setConfig(slot, copyConfig(this.#runtime.baseline(), config.name))),
        action(slot === "a" ? "Copy to B" : "Copy to A", "Copy this configuration to the other slot", () => {
          const other = slot === "a" ? "b" : "a";
          this.#setConfig(other, copyConfig(config, `${config.name} copy`));
        }),
        action("Save version", "Save these validated rules as the next version of this name, in this browser", () => {
          if (check.error || !check.identity) { this.#error = `${slot.toUpperCase()}: only a valid configuration is saved`; this.#render(); return; }
          this.#library.saveConfig(config, check.identity);
          this.#render();
        }),
        savedConfigs),
      status, ...posed, this.#ruleEditor(slot),
      element("details", {}, element("summary", {}, `JSON (${config.edits.length} edits)`), raw,
        action("Apply JSON", "Replace this configuration with the JSON", () => {
          try { this.#setConfig(slot, JSON.parse(raw.value) as LabConfig); } catch (error) { this.#error = String(error); this.#render(); }
        })),
      element("div", { className: "lab-playback" },
        action(`Play live with ${slot.toUpperCase()}`, "Restart the arena under this configuration", () => void this.#playLive(slot))));
  }

  /** The numbers and switches of one rule file, each edited in place; the zone's loader checks the whole. */
  #ruleEditor(slot: Slot): HTMLElement {
    const config = this.#configs[slot];
    const file = element("select", { title: "The rule file under content/ to edit" });
    for (const path of this.#files.keys()) {
      const edits = config.edits.filter((edit) => edit.file === path).length;
      const plays = this.#kit.files.includes(path) ? " · this kit" : "";
      file.append(element("option", { value: path, selected: path === this.#file }, `${path}${plays}${edits ? ` · ${edits} edited` : ""}`));
    }
    file.addEventListener("change", () => { this.#file = file.value; this.#render(); });
    const motions = this.#file === MOTIONS ? new Set(this.#kit.moves.map((move) => move.motion)) : null;
    const rows = ruleFields(this.#files.get(this.#file), motions).map(({ path, value: shipped }) => {
      const value = editedValue(config, this.#file, path, shipped);
      const set = (next: unknown) => this.#setConfig(slot, setEdit(config, this.#file, path, next, shipped));
      const label = fieldLabel(path);
      const edited = value !== shipped;
      const input = typeof shipped === "boolean"
        ? element("input", { type: "checkbox", checked: value === true })
        : element("input", { type: "number", step: "any", value: String(value) });
      input.addEventListener("change", () => {
        if (typeof shipped === "boolean") { set(input.checked); } else if (input.value !== "") { set(Number(input.value)); } else { this.#render(); }
      });
      const ticks = path.endsWith("_ms") && typeof value === "number" ? ` (${ticksFromMs(value)} t)` : "";
      const reset = element("button", { type: "button", title: "Back to the shipped value" }, `↺ ${shipped}`);
      reset.addEventListener("click", () => set(shipped));
      return element("tr", { className: edited ? "lab-differs" : "", title: path },
        element("td", {}, `${label}${ticks}`), element("td", {}, input), element("td", { className: "lab-actions" }, ...(edited ? [reset] : [])));
    });
    return element("div", { className: "lab-config" }, element("label", {}, "Rule file ", file),
      ...(motions ? [element("p", { className: "lab-muted" }, "The motions this kit plays. Poses are edited in the JSON.")] : []),
      element("div", { className: "lab-scroll" }, element("table", { className: "lab-table" }, element("tbody", {}, ...rows))));
  }

  /** The simulated network both runs cross (#415): a latency/jitter preset. */
  #networkControls(): HTMLElement[] {
    const preset = element("select", { title: "Simulated round trip and jitter between the player and the zone (illustrative presets)" });
    for (const [index, entry] of NETWORK_PRESETS.entries()) {
      const option = element("option", { value: String(index) }, entry.name);
      option.selected = entry.roundTripMs === this.#network.roundTripMs && entry.jitterMs === this.#network.jitterMs;
      preset.append(option);
    }
    preset.addEventListener("change", () => {
      const chosen = NETWORK_PRESETS[Number(preset.value)] ?? NETWORK_PRESETS[0]!;
      this.#network = { roundTripMs: chosen.roundTripMs, jitterMs: chosen.jitterMs };
      this.#compare();
    });
    return [element("label", {}, "Network ", preset)];
  }

  #renderComparison(): void {
    const action = (text: string, run: () => void, title = "") => {
      const node = element("button", { type: "button", title }, text);
      node.addEventListener("click", run);
      return node;
    };
    const scenario = this.#scenario;
    const header = element("div", { className: "lab-playback" },
      action("Replay A", () => void this.#replay("a", null), "Replay the scenario in the arena under A"),
      action("Replay B", () => void this.#replay("b", null), "Replay the scenario in the arena under B"),
      action("Compare", () => this.#compare(), "Run the scenario under A and B"),
      ...this.#networkControls());
    const error = this.#error ? [element("p", { className: "lab-refused" }, this.#error)] : [];
    const comparison = this.#comparison;
    if (!scenario || !comparison) {
      this.#compareBox.replaceChildren(element("h3", {}, "Compare A / B"), header, ...error,
        element("p", { className: "lab-muted" }, scenario ? "Fix the configurations to compare." : "Save or import a scenario to compare."));
      return;
    }
    const { a, b } = comparison;
    const row = (name: string, left: string, right: string) =>
      element("tr", { className: left === right ? "" : "lab-differs" }, element("th", {}, name), element("td", {}, left), element("td", {}, right));
    const averageDelay = (run: LabRun) => {
      const values = run.commands.flatMap((command) => command.delayTicks === null ? [] : [command.delayTicks]);
      return values.length ? `${(values.reduce((sum, value) => sum + value, 0) / values.length).toFixed(1)} t` : "—";
    };
    const reproduces = (run: LabRun) => run.reproducesRecording === null ? "other rules" : run.reproducesRecording ? "yes" : "NO";
    const summary = element("table", { className: "lab-table" },
      element("thead", {}, element("tr", {}, element("th", {}, ""), element("th", {}, `A: ${a.configName}`), element("th", {}, `B: ${b.configName}`))),
      element("tbody", {},
        row("Rules", `${a.config}${a.baseline ? " (production)" : ""}`, `${b.config}${b.baseline ? " (production)" : ""}`),
        row("Damage dealt", String(a.summary.damageDealt), String(b.summary.damageDealt)),
        row("Damage taken", String(a.summary.damageTaken), String(b.summary.damageTaken)),
        row("Kills", String(a.summary.kills), String(b.summary.kills)),
        row("Refusals", String(a.summary.refusals), String(b.summary.refusals)),
        row("Resource at end", String(a.summary.finalResource ?? "—"), String(b.summary.finalResource ?? "—")),
        row("Health at end", String(a.summary.finalHealth), String(b.summary.finalHealth)),
        row("Mean input→effect", averageDelay(a), averageDelay(b)),
        row("Reproduces recording", reproduces(a), reproduces(b))));
    const diverges = comparison.divergesAt === null
      ? "The runs never diverge: identical canonical state every tick."
      : `Canonical state diverges at tick ${comparison.divergesAt}.`;
    const content = a.contentChanged ? [element("p", { className: "lab-refused" }, `Content changed since recording (now ${a.contentRevision}).`)] : [];
    const differences = comparison.differences.map((difference) => {
      const cell = (tick: typeof difference.a, slot: Slot) => {
        const node = element("td", { title: [...tick.regions, ...tick.events].join("\n") },
          [tick.regions.filter(Boolean).join(" · "), ...tick.events.map(shortLabel)].filter(Boolean).join(" | ") || "idle",
          ` · hp ${tick.health}${tick.resource === null ? "" : ` · res ${tick.resource}`} · at ${tick.position.join(", ")} cm · ${tick.speed} cm/s`);
        node.addEventListener("click", () => void this.#replay(slot, difference.tick));
        return node;
      };
      return element("tr", {}, element("th", {}, String(difference.tick)), cell(difference.a, "a"), cell(difference.b, "b"));
    });
    this.#compareBox.replaceChildren(element("h3", {}, "Compare A / B"), header, ...error, ...content,
      element("p", { className: comparison.divergesAt === null ? "lab-muted" : "lab-diverges" }, diverges), summary,
      this.#diagnostics(comparison),
      element("p", { className: "lab-muted" }, `${comparison.differences.length} ticks differ in actions, events, health, resource or position. Click a side to replay it paused there.`),
      element("div", { className: "lab-scroll" }, element("table", { className: "lab-table lab-diff" },
        element("thead", {}, element("tr", {}, element("th", {}, "Tick"), element("th", {}, "A"), element("th", {}, "B"))),
        element("tbody", {}, ...differences))));
  }

  /** The explained diagnostics of both runs and the moves B lost (#383, Atlas 5.6.6). */
  #diagnostics(comparison: LabComparison): HTMLElement {
    const entries: [string, Slot, LabFinding][] = [
      ...comparison.regressions.map((finding) => ["A→B", "b", finding] as [string, Slot, LabFinding]),
      ...comparison.a.findings.map((finding) => ["A", "a", finding] as [string, Slot, LabFinding]),
      ...comparison.b.findings.map((finding) => ["B", "b", finding] as [string, Slot, LabFinding]),
    ];
    // Warnings first, then by tick.
    entries.sort(([, , left], [, , right]) => Number(left.severity === "note") - Number(right.severity === "note") || left.tick - right.tick);
    const warnings = entries.filter(([, , finding]) => finding.severity === "warning").length;
    const items = entries.map(([run, slot, finding]) => {
      const { trace } = finding;
      const line = (name: string, value: string) => element("tr", {}, element("th", {}, name), element("td", {}, value));
      const replay = element("button", { type: "button", title: `Replay ${slot.toUpperCase()} paused at this tick` }, "Replay here");
      replay.addEventListener("click", () => void this.#replay(slot, trace.tick));
      return element("details", { className: `lab-finding lab-${finding.severity}` },
        element("summary", {}, `${run} · ${FINDING_TITLES[finding.kind]} · tick ${finding.tick}: ${shortLabel(finding.summary)}`),
        element("table", { className: "lab-table lab-trace" }, element("tbody", {},
          line("Active state", trace.regions.filter(Boolean).join(" · ") || "idle"),
          line("Events", trace.events.map(shortLabel).join("; ") || "none"),
          line("First diverging tick", String(trace.divergesAt ?? comparison.divergesAt ?? "none")))),
        replay);
    });
    return element("div", { className: "lab-findings" },
      element("h4", {}, `Diagnostics: ${warnings} warning${warnings === 1 ? "" : "s"}, ${entries.length - warnings} notes`),
      element("p", { className: "lab-muted" }, "Explained from the authoritative ticks of this scenario. Diagnostics, not a ranking: faster or harder-hitting rules are not automatically better."),
      ...items);
  }

  /** Explicit promotion of a saved version as a reviewable change (#383, Atlas 5.6.7). */
  #renderPromotion(): void {
    const versions = this.#library.configs;
    const chosen = versions.find((entry) => versionKey(entry) === this.#promoting) ?? null;
    const select = element("select", { title: "The saved configuration version to promote" });
    select.append(element("option", { value: "" }, "choose a saved version…"));
    for (const entry of versions) {
      select.append(element("option", { value: versionKey(entry), selected: versionKey(entry) === this.#promoting },
        `${entry.name} v${entry.version} · ${entry.identity}`));
    }
    select.addEventListener("change", () => { this.#promoting = select.value; this.#render(); });
    const intro = element("p", { className: "lab-muted" },
      "Promotion never changes rules here. It exports a request; in a checkout, the command below writes the edits into the rule files, "
      + "a promotion record and a pull request description. Only the reviewed, merged pull request changes gameplay.");
    const parts: HTMLElement[] = [element("h3", {}, "Promote"), intro, element("div", { className: "lab-playback" }, select)];
    if (!chosen) {
      parts.push(element("p", { className: "lab-muted" }, versions.length ? "Choose the saved version to promote." : "Save a configuration version first."));
      this.#promoteBox.replaceChildren(...parts);
      return;
    }
    const baseline = this.#runtime.baseline();
    const production = this.#runtime.check(baseline).identity ?? "";
    const changes = this.#runtime.changes(chosen.config);
    const scenario = this.#scenario;
    parts.push(changes.length
      ? element("ul", { className: "lab-changes" }, ...changes.map((change) => element("li", {}, element("code", {}, change))))
      : element("p", { className: "lab-refused" }, "This version equals production: nothing to promote."));
    parts.push(element("p", { className: scenario ? "lab-muted" : "lab-refused" }, scenario
      ? `Evidence: scenario “${scenario.name}” (${scenario.ticks} ticks, ${scenario.commands.length} commands), replayed again by the command.`
      : "Save or import the scenario that is this promotion's evidence."));
    const note = element("textarea", { className: "lab-json", rows: 2, placeholder: "Why this should become gameplay (for the pull request)", value: this.#promotionNote });
    note.addEventListener("input", () => { this.#promotionNote = note.value; });
    const ready = scenario !== null && changes.length > 0;
    const exportButton = element("button", { type: "button", disabled: !ready, title: "Download the promotion request for the checkout command" },
      `Export promotion of ${chosen.name} v${chosen.version}`);
    const file = promotionFileName(chosen);
    exportButton.addEventListener("click", () => {
      if (!scenario) { return; }
      download(file, JSON.stringify(promotionRequest(chosen, production, scenario, this.#promotionNote), null, 2));
    });
    parts.push(note, element("div", { className: "lab-playback" }, exportButton),
      element("p", { className: "lab-muted" }, "Then, in a checkout:"),
      element("pre", { className: "lab-command" }, promoteCommand(`path/to/${file}`)));
    this.#promoteBox.replaceChildren(...parts);
  }
}
