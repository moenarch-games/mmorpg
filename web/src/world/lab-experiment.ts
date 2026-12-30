/**
 * Action Lab experiments (#382, Atlas 5.6.2/5.6.4): recorded input scenarios, their tick-by-tick
 * edits, experimental fight rules and the replay/compare results `mmorpg-wasm` returns.
 *
 * The page owns no rules here. A configuration is a list of edits to the rule files under
 * `content/fight/` (#1896), checked by the zone's own loader (`actionLabCheck`); a scenario is the
 * command-wire bytes the player sent with the tick each was applied at. Replays and comparisons run
 * in the shared simulation (`actionLabRun`, `actionLabCompare`). Saved scenarios and configurations
 * live in this browser's storage only, apart from characters, and never change production rules.
 */
import { isMovementCommand } from "../command-wire";
import type { LabSetup } from "./action-lab";

export const CONFIG_FORMAT = "mmorpg-fight-lab-config";
export const SCENARIO_FORMAT = "mmorpg-action-lab-scenario";
export const BUNDLE_FORMAT = "mmorpg-fight-lab-bundle";

/** One value of a rule file replaced: the file under `content/` and the value's JSON pointer in it. */
export type LabEdit = { file: string; path: string; value: unknown };

/** An experiment: the shipped rules with edits, none for the shipped rules themselves. */
export type LabConfig = { format: typeof CONFIG_FORMAT; name: string; edits: LabEdit[] };

/** The shipped rule files, path under `content/` to parsed JSON. */
export type LabRuleFiles = ReadonlyMap<string, unknown>;

/** A number or switch of a rule file: its JSON pointer and shipped value. */
export type LabField = { path: string; value: number | boolean };

/**
 * The numbers and switches of a rule file, in file order. A motion's poses (`keys`) are left to the
 * JSON: they are drawn, not tuned one angle at a time. `motions` limits the motion file to those a
 * kit plays.
 */
export function ruleFields(file: unknown, motions: ReadonlySet<string> | null = null): LabField[] {
  const fields: LabField[] = [];
  const walk = (value: unknown, path: string) => {
    if (typeof value === "number" || typeof value === "boolean") { fields.push({ path, value }); return; }
    if (typeof value !== "object" || value === null) { return; }
    for (const [key, entry] of Object.entries(value)) {
      if (key === "note" || key === "keys" || (path === "" && (key === "version" || key === "stances"))) { continue; }
      if (path === "/motions" && motions && !motions.has(key)) { continue; }
      walk(entry, `${path}/${key.replaceAll("~", "~0").replaceAll("/", "~1")}`);
    }
  };
  walk(file, "");
  return fields;
}

/** The value `config` gives `path` of `file`: its edit's, else `shipped`. */
export function editedValue(config: LabConfig, file: string, path: string, shipped: unknown): unknown {
  return config.edits.find((edit) => edit.file === file && edit.path === path)?.value ?? shipped;
}

/** Edits `path` of `file` to `value`; giving back the `shipped` value removes the edit. */
export function setEdit(config: LabConfig, file: string, path: string, value: unknown, shipped: unknown): LabConfig {
  const edits = config.edits.filter((edit) => !(edit.file === file && edit.path === path));
  return { ...config, edits: value === shipped ? edits : [...edits, { file, path, value }] };
}

/** `actionLabCheck`: the configuration's identity, whether it equals production, or why it is invalid. */
export type ConfigCheck = {
  identity: string | null; baseline: boolean; error: string | null;
  /** Whether the sword's basic chain still plays its sampled take; an edit to its timing plays it posed. */
  sampledSword: boolean;
};

/** One recorded command: its command-wire bytes in hex, applied before tick `tick + 1`. */
export type LabCommand = { tick: number; bytes: string };

/**
 * Whether a recorded command is movement (Move or Rise). A recorded combo holds hundreds of them,
 * so the timeline hides them unless asked (#382); they are still replayed.
 */
export function isMovement(command: LabCommand): boolean {
  const bytes = (command.bytes.match(/../g) ?? []).map((pair) => parseInt(pair, 16));
  return isMovementCommand(Uint8Array.from(bytes));
}

/** A named, exportable lab scenario. */
export type LabScenario = {
  format: typeof SCENARIO_FORMAT;
  name: string;
  setup: LabSetup;
  seed: string;
  contentRevision: string;
  protocolId: number;
  ticks: number;
  commands: LabCommand[];
  /** The rules the recording ran and its final canonical digest, to check a replay reproduces it. */
  recorded: { config: string; digest: string } | null;
};

export type LabTick = {
  tick: number;
  /** Per lab row, `action·Phase` or empty. */
  regions: string[];
  events: string[]; health: number; resource: number | null;
  /** Body centre in cm and horizontal speed in cm/s after the tick's physics step (#413). */
  position: [number, number, number]; speed: number;
  digest: string;
};
export type LabCommandResult = {
  index: number; tick: number; label: string; refused: string[]; effectTick: number | null; delayTicks: number | null;
  /** When the input reached the zone under the run's simulated network (#415). */
  arrivedTick: number | null;
  /** The move, jump or roll the press began. */
  began: string | null;
};
/** One move the fighter played, what it hit and whether it strikes with the weapon. */
export type LabMoveRecord = { name: string; tick: number; hits: number; damage: number; cuts: boolean };
/** An explained diagnostic (#383, Atlas 5.6.6): never a claim that a configuration is better. */
export type LabFinding = {
  kind: "refusedInput" | "lostInput" | "inputLag" | "whiff" | "moveRegression";
  severity: "warning" | "note";
  tick: number;
  summary: string;
  trace: { tick: number; regions: string[]; events: string[]; command: number | null; divergesAt: number | null };
};

/** A simulated network between the scenario's player and the lab world (#415). */
export type LabNetwork = { roundTripMs: number; jitterMs: number };

/** Illustrative latency presets, not production thresholds (Atlas 5.9.6). */
export const NETWORK_PRESETS: readonly { name: string; roundTripMs: number; jitterMs: number }[] = [
  { name: "Local (0 ms)", roundTripMs: 0, jitterMs: 0 },
  { name: "50 ms ±10", roundTripMs: 50, jitterMs: 10 },
  { name: "100 ms ±20", roundTripMs: 100, jitterMs: 20 },
  { name: "200 ms ±40", roundTripMs: 200, jitterMs: 40 },
];

export const LOCAL_NETWORK: LabNetwork = { roundTripMs: 0, jitterMs: 0 };

/** A command's arrival under its run's network and what it began, in one short line. */
export function arrivalText(result: LabCommandResult): string {
  if (result.arrivedTick === null) { return "never arrived"; }
  const travel = result.arrivedTick - result.tick;
  return [travel === 0 ? "on time" : `+${travel} t`, ...(result.began ? [`began ${result.began}`] : [])].join(" · ");
}
export type LabRun = {
  config: string; configName: string; baseline: boolean; contentRevision: string; contentChanged: boolean;
  reproducesRecording: boolean | null;
  ticks: LabTick[]; commands: LabCommandResult[]; moves: LabMoveRecord[];
  summary: {
    damageDealt: number; damageTaken: number; refusals: number; kills: number;
    finalHealth: number; finalResource: number | null; finalDigest: string;
  };
  findings: LabFinding[];
};
export type LabComparison = {
  a: LabRun; b: LabRun; divergesAt: number | null; differences: { tick: number; a: LabTick; b: LabTick }[];
  /** Moves that landed under A and miss or never begin under B. */
  regressions: LabFinding[];
};

export function hex(bytes: Uint8Array): string {
  return [...bytes].map((byte) => byte.toString(16).padStart(2, "0")).join("");
}

/** The commands in application order; commands of one tick keep their order. */
function ordered(commands: readonly LabCommand[]): LabCommand[] {
  return commands.map((command, index) => ({ command, index }))
    .sort((left, right) => left.command.tick - right.command.tick || left.index - right.index)
    .map(({ command }) => command);
}

function edited(scenario: LabScenario, commands: LabCommand[]): LabScenario {
  // An edited scenario no longer is the recording.
  return { ...scenario, commands: ordered(commands), recorded: null };
}

const clampTick = (scenario: LabScenario, tick: number) => Math.min(Math.max(Math.round(tick), 0), Math.max(scenario.ticks - 1, 0));

/** Moves command `index` to `tick` (clamped to the scenario). */
export function moveCommand(scenario: LabScenario, index: number, tick: number): LabScenario {
  return edited(scenario, scenario.commands.map((command, at) => at === index ? { ...command, tick: clampTick(scenario, tick) } : command));
}

/** Removes command `index`. */
export function removeCommand(scenario: LabScenario, index: number): LabScenario {
  return edited(scenario, scenario.commands.filter((_, at) => at !== index));
}

/** Inserts a copy of command `index` at `tick` (clamped to the scenario). */
export function insertCopy(scenario: LabScenario, index: number, tick: number): LabScenario {
  const source = scenario.commands[index];
  if (!source) { return scenario; }
  return edited(scenario, [...scenario.commands, { ...source, tick: clampTick(scenario, tick) }]);
}

/** Changes how long the scenario lasts; commands past the end move to its last tick. */
export function setDuration(scenario: LabScenario, ticks: number): LabScenario {
  const next = { ...scenario, ticks: Math.max(1, Math.round(ticks)) };
  return edited(next, next.commands.map((command) => ({ ...command, tick: clampTick(next, command.tick) })));
}

/** A deep copy of `config` named `name`. */
export function copyConfig(config: LabConfig, name: string): LabConfig {
  return { ...structuredClone(config), name };
}

/** A scenario, its A/B configurations and their names, as one exportable file. */
export type LabBundle = { format: typeof BUNDLE_FORMAT; scenario: LabScenario | null; a: LabConfig; b: LabConfig };

export function exportBundle(bundle: Omit<LabBundle, "format">): string {
  return JSON.stringify({ format: BUNDLE_FORMAT, ...bundle }, null, 2);
}

export const PROMOTION_FORMAT = "mmorpg-fight-lab-promotion";
export const RECORD_FORMAT = "mmorpg-fight-lab-promotion-record";

/** A saved, validated configuration version: the `version`-th distinct rules saved under `name`. */
export type LabConfigVersion = { name: string; version: number; identity: string; config: LabConfig };

/**
 * What `cargo run -p mmorpg-wasm --example action-lab -- promote` turns into a reviewable change (#383, Atlas 5.6.7): an
 * explicitly chosen saved version, the production identity it was compared against and its evidence.
 */
export type LabPromotion = {
  format: typeof PROMOTION_FORMAT; version: number; production: string; config: LabConfig; scenario: LabScenario; note: string;
};

/** A checked-in promotion record: the replaced and the promoted values and their scenario. */
export type LabPromotionRecord = {
  format: typeof RECORD_FORMAT; name: string; version: number; identity: string; note: string;
  previous: LabConfig; promoted: LabConfig; scenario: LabScenario; divergesAt: number | null;
};

export function promotionRequest(version: LabConfigVersion, production: string, scenario: LabScenario, note: string): LabPromotion {
  return { format: PROMOTION_FORMAT, version: version.version, production, config: { ...version.config, name: version.name }, scenario, note };
}

/** The checkout command that turns an exported promotion into a branch-ready change. */
export function promoteCommand(file: string): string {
  return `cargo run -p mmorpg-wasm --locked --example action-lab -- promote ${file}`;
}

export function promotionFileName(version: LabConfigVersion): string {
  const slug = version.name.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "");
  return `promote-${slug}-v${version.version}.json`;
}

/** Reads an exported bundle, a promotion record (previous as A, promoted as B), a lone scenario or configuration. */
export function importFile(text: string): Partial<Omit<LabBundle, "format">> {
  const value = JSON.parse(text) as { format?: string };
  switch (value.format) {
    case BUNDLE_FORMAT: {
      const bundle = value as LabBundle;
      return { scenario: bundle.scenario, a: bundle.a, b: bundle.b };
    }
    case RECORD_FORMAT: {
      const record = value as LabPromotionRecord;
      return { scenario: record.scenario, a: record.previous, b: record.promoted };
    }
    case SCENARIO_FORMAT: return { scenario: value as LabScenario };
    case CONFIG_FORMAT: return { b: value as LabConfig };
    default: throw new Error(`"${value.format}" is not an Action Lab scenario or configuration.`);
  }
}

/** Named scenarios and configurations saved in this browser (never characters or production rules). */
export class LabLibrary {
  static readonly KEY = "mmorpg.action-lab.library.v2";
  readonly #storage: Storage | null;

  constructor(storage: Storage | null) {
    this.#storage = storage;
  }

  #read(): { scenarios: LabScenario[]; configs: LabConfigVersion[] } {
    try {
      const text = this.#storage?.getItem(LabLibrary.KEY);
      if (text) {
        return JSON.parse(text) as { scenarios: LabScenario[]; configs: LabConfigVersion[] };
      }
    } catch {
      // Unreadable storage: an empty library.
    }
    return { scenarios: [], configs: [] };
  }

  #write(library: { scenarios: LabScenario[]; configs: LabConfigVersion[] }): void {
    try { this.#storage?.setItem(LabLibrary.KEY, JSON.stringify(library)); } catch { /* storage denied: kept for the visit only */ }
  }

  get scenarios(): LabScenario[] { return this.#read().scenarios; }
  /** Every saved configuration version, by name and then version. */
  get configs(): LabConfigVersion[] {
    return this.#read().configs.sort((left, right) => left.name.localeCompare(right.name) || left.version - right.version);
  }

  /** Saves (or replaces by name) a scenario. */
  saveScenario(scenario: LabScenario): void {
    const library = this.#read();
    library.scenarios = [...library.scenarios.filter((entry) => entry.name !== scenario.name), scenario];
    this.#write(library);
  }

  /**
   * Saves a validated configuration (its `identity` from `actionLabCheck`) as the next version of its name.
   * Saving the rules of the name's latest version again keeps that version. Versions are never replaced.
   */
  saveConfig(config: LabConfig, identity: string): LabConfigVersion {
    const library = this.#read();
    const versions = library.configs.filter((entry) => entry.name === config.name);
    const latest = versions.reduce<LabConfigVersion | null>((found, entry) => !found || entry.version > found.version ? entry : found, null);
    if (latest?.identity === identity) { return latest; }
    const saved = { name: config.name, version: (latest?.version ?? 0) + 1, identity, config: structuredClone(config) };
    library.configs = [...library.configs, saved];
    this.#write(library);
    return saved;
  }
}

/** A short form of an event's or command's `Debug` text for tables. */
export function shortLabel(text: string): string {
  return text.replace(/\b(Player|Creature|Npc|Minion)\((?:\w+\()?(\d+)\)?\)/g, "$1 $2").replace(/\s+/g, " ");
}
