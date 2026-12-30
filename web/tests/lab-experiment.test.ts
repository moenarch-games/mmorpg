import { describe, expect, test } from "bun:test";
import { PROTOCOL_ID } from "./support/wire";
import { encodeCommand, type WorldCommand } from "../src/command-wire";
import { TICK_HZ } from "../src/replication";
import {
  arrivalText, copyConfig, editedValue, exportBundle, importFile, insertCopy, isMovement, LabLibrary, LOCAL_NETWORK, moveCommand, NETWORK_PRESETS,
  PROMOTION_FORMAT, promotionFileName, promotionRequest, RECORD_FORMAT, removeCommand, ruleFields, SCENARIO_FORMAT, setEdit,
  type ConfigCheck, type LabComparison, type LabConfig, type LabRun, type LabScenario,
} from "../src/world/lab-experiment";
import { ScenarioSource } from "../src/world/scenario-source";
import { wasm } from "../src/wasm";
import { MemoryStorage } from "./support/local-characters";

const TICK_SECONDS = 1 / TICK_HZ;
const SETUP = { className: "warden", level: 6, gear: "standard" as const, mainHand: 0, resource: 60 };
const SWORD = "fight/weapons/sword.json";
const TUNING = "fight/tuning.json";
const AIM = { yaw: 49_152, pitch: 0 };

const zone = (config: LabConfig | null) => () => wasm.LocalZone.forActionLab("warden", 6, "standard", 0, 60, 0n, config ? JSON.stringify(config) : undefined);
const baseline = () => JSON.parse(wasm.actionLabBaseline()) as LabConfig;
const check = (config: LabConfig) => JSON.parse(wasm.actionLabCheck(JSON.stringify(config))) as ConfigCheck;
const ruleFile = (path: string) => JSON.parse((JSON.parse(wasm.actionLabRuleFiles()) as Record<string, string>)[path]!) as unknown;
const run = (scenario: LabScenario, config = baseline(), network = LOCAL_NETWORK) =>
  JSON.parse(wasm.actionLabRun(JSON.stringify(scenario), JSON.stringify(config), JSON.stringify(network))) as LabRun;
const compare = (scenario: LabScenario, a: LabConfig, b: LabConfig) =>
  JSON.parse(wasm.actionLabCompare(JSON.stringify(scenario), JSON.stringify(a), JSON.stringify(b), JSON.stringify(LOCAL_NETWORK))) as LabComparison;

/** What `ticks` ticks of the real lab under `config` record, with `commands` sent before theirs. */
function play(config: LabConfig | null, ticks: number, commands: Readonly<Record<number, WorldCommand>>) {
  const source = new ScenarioSource(zone(config));
  void source.join();
  for (let tick = 0; tick < ticks; tick += 1) {
    if (commands[tick]) { source.sendCommand(commands[tick]); }
    source.advance(TICK_SECONDS);
  }
  const recording = source.recording();
  source.leave();
  return recording;
}

/** Plays a cut and then a jump in the real lab and keeps them as a scenario. */
function record(): LabScenario {
  const recording = play(null, 90, {
    3: { kind: "fight", input: "basic", aim: AIM }, 4: { kind: "fight", input: "basic-up", aim: AIM }, 80: { kind: "jump" },
  });
  const revision = new wasm.LocalZone();
  const contentRevision = String(revision.contentRevision());
  revision.free();
  return {
    format: SCENARIO_FORMAT, name: "cut and jump", setup: SETUP, seed: "0", contentRevision, protocolId: PROTOCOL_ID,
    ticks: recording.ticks, commands: [...recording.commands],
    recorded: { config: check(baseline()).identity!, digest: recording.digest! },
  };
}

describe("Action Lab experiments (#382)", () => {
  test("the timeline tells movement commands from actions so it can hide them", () => {
    const recorded = (bytes: Uint8Array) => ({ tick: 0, bytes: Buffer.from(bytes).toString("hex") });
    expect(isMovement(recorded(encodeCommand({ kind: "move", forward: 1, strafe: 0, facing: 0 })))).toBe(true);
    expect(isMovement(recorded(encodeCommand({ kind: "rise", rise: 1 })))).toBe(true);
    expect(isMovement(recorded(encodeCommand({ kind: "jump" })))).toBe(false);
    expect(isMovement(recorded(encodeCommand({ kind: "fight", input: "basic", aim: AIM })))).toBe(false);
  });

  test("a recorded scenario replays deterministically and reproduces its recording", async () => {
    const scenario = record();
    expect(scenario.commands.map((command) => command.tick)).toEqual([3, 4, 80]);
    const played = run(scenario);
    expect(played.baseline).toBe(true);
    expect(played.ticks).toHaveLength(90);
    expect(played.reproducesRecording).toBe(true);
    expect(played.commands.map((command) => command.began)).toEqual(["chain 1", null, "jump"]);
    expect(played.moves).toMatchObject([{ name: "chain 1", cuts: true }]);
    // The arena replay reaches the same canonical state as the headless run.
    const source = new ScenarioSource(zone(null));
    await source.replay(scenario.commands);
    expect(source.sendCommand({ kind: "jump" })).toBeNull();
    for (let tick = 0; tick < 90; tick += 1) { source.advance(TICK_SECONDS); }
    expect(source.recording().digest).toBe(played.summary.finalDigest);
    source.leave();
  }, 30_000);

  test("edits move, copy and remove commands, and equal rules never diverge", () => {
    const scenario = record();
    const moved = moveCommand(scenario, 0, 8);
    expect(moved.commands.map((command) => command.tick)).toEqual([4, 8, 80]);
    expect(moved.recorded).toBeNull();
    expect(insertCopy(scenario, 2, 99).commands.map((command) => command.tick)).toEqual([3, 4, 80, 89]);
    expect(removeCommand(scenario, 0).commands).toHaveLength(2);
    expect(compare(scenario, baseline(), baseline()).divergesAt).toBeNull();
    expect(run(scenario).summary.finalDigest).not.toBe(run(moved).summary.finalDigest);
  }, 30_000);

  test("a latency preset delays every input one round trip and traces its arrival (#415)", () => {
    const scenario = record();
    const preset = NETWORK_PRESETS.find((entry) => entry.roundTripMs === 100)!;
    const late = run(scenario, baseline(), { roundTripMs: preset.roundTripMs, jitterMs: 0 });
    const rtt = Math.round((preset.roundTripMs * TICK_HZ) / 1_000);
    expect(late.commands.map((command) => command.arrivedTick)).toEqual(scenario.commands.map((command) => command.tick + rtt));
    expect(arrivalText(late.commands[0]!)).toBe(`+${rtt} t · began chain 1`);
    const local = run(scenario);
    expect(arrivalText(local.commands[0]!)).toStartWith("on time");
    expect(late.summary.finalDigest).not.toBe(local.summary.finalDigest);
  }, 30_000);

  test("the editor lists a rule file's numbers and switches; an edit back to the shipped value is none", () => {
    const fields = ruleFields(ruleFile(SWORD));
    expect(fields).toContainEqual({ path: "/chain/2/strike/damage_percent", value: 160 });
    expect(fields).toContainEqual({ path: "/chain/2/opens", value: true });
    expect(fields.some((field) => field.path === "/version")).toBe(false);
    // Only the kit's motions, without their poses.
    const motions = ruleFields(ruleFile("fight/motions.json"), new Set(["sword-lunge"])).map((field) => field.path);
    expect(motions).toContain("/motions/sword-lunge/cut/from_ms");
    expect(motions.every((path) => path.startsWith("/motions/sword-lunge/") && !path.includes("/keys/"))).toBe(true);

    const production = baseline();
    const heavier = setEdit(production, SWORD, "/chain/2/strike/damage_percent", 200, 160);
    expect(editedValue(heavier, SWORD, "/chain/2/strike/damage_percent", 160)).toBe(200);
    expect(production.edits).toEqual([]);
    expect(setEdit(heavier, SWORD, "/chain/2/strike/damage_percent", 160, 160)).toEqual(production);
  });

  test("experimental rules are checked by the loader, isolated and exportable", () => {
    const production = baseline();
    expect(check(production)).toMatchObject({ baseline: true, error: null, sampledSword: true });
    const quicker = setEdit(copyConfig(production, "Quicker fight"), TUNING, "/feel/pace_percent", 100, 170);
    const result = check(quicker);
    expect(result).toMatchObject({ baseline: false, error: null });
    expect(result.identity).not.toBe(check(production).identity);
    const broken = setEdit(copyConfig(production, "Broken"), SWORD, "/chain/0/motion", "no-such-motion", "sword-cut-1");
    expect(check(broken).error).toContain("no-such-motion");
    expect(() => zone(broken)()).toThrow();
    // A lab world under the experiment plays the edited kit; production keeps its own.
    const lunge = (config: LabConfig | null) => {
      const lab = zone(config)();
      const kit = JSON.parse(lab.actionKit(lab.scenarioPlayer!)!) as { moves: { id: string; ticks: number }[] };
      lab.free();
      return kit.moves.find((move) => move.id === "running")!.ticks;
    };
    const shipped = lunge(null);
    expect(lunge(quicker)).toBeLessThan(shipped);
    expect(lunge(null)).toBe(shipped);
    // The sword's chain carries its take's own timing until an edit to that timing plays it posed.
    expect(check(setEdit(production, SWORD, "/chain/0/recovery_ms", 200, 330))).toMatchObject({ error: null, sampledSword: false });
    const imported = importFile(exportBundle({ scenario: null, a: production, b: quicker }));
    expect(imported.b).toEqual(quicker);
    expect(() => importFile("{\"format\":\"other\"}")).toThrow();
  }, 30_000);
});

describe("Action Lab diagnostics and promotion (#383)", () => {
  test("runs carry explained findings, and only an explicitly chosen saved version is promoted", () => {
    const scenario = record();
    const production = baseline();
    const comparison = compare(scenario, production, production);
    // The cut at the empty air touches nobody: it says so, without calling it a regression.
    const whiff = comparison.a.findings.find((finding) => finding.kind === "whiff");
    expect(whiff).toMatchObject({ severity: "note", summary: "chain 1 touched nobody" });
    expect(comparison.regressions).toEqual([]);

    const library = new LabLibrary(new MemoryStorage() as unknown as Storage);
    const damage = (percent: number) => setEdit(copyConfig(production, "Heavier chop"), SWORD, "/chain/2/strike/damage_percent", percent, 160);
    const first = library.saveConfig(damage(200), check(damage(200)).identity!);
    expect(library.saveConfig(damage(200), check(damage(200)).identity!)).toEqual(first);
    const second = library.saveConfig(damage(220), check(damage(220)).identity!);
    expect([first.version, second.version]).toEqual([1, 2]);
    expect(library.configs.map((entry) => entry.config.edits[0]!.value)).toEqual([200, 220]);

    const request = promotionRequest(first, check(production).identity!, scenario, "a final blow");
    expect(request).toMatchObject({ format: PROMOTION_FORMAT, version: 1, config: { edits: [{ value: 200 }] } });
    expect(promotionFileName(first)).toBe("promote-heavier-chop-v1.json");
    expect(JSON.parse(wasm.actionLabChanges(JSON.stringify(first.config))) as string[])
      .toEqual([`${SWORD} /chain/2/strike/damage_percent: 160 → 200`]);
    // A checked-in record imports as A (replaced) / B (promoted) for comparison and rollback.
    const imported = importFile(JSON.stringify({
      format: RECORD_FORMAT, name: first.name, version: 1, identity: first.identity, note: "", previous: production,
      promoted: first.config, scenario, divergesAt: null,
    }));
    expect(imported.a).toEqual(production);
    expect(imported.b).toEqual(first.config);
  }, 30_000);
});
