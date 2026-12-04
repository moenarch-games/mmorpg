import { expect, test } from "bun:test";
import { parseSessionRoute } from "../src/session/route";
import { wasm } from "../src/wasm";
import { WorldSession, type SessionTarget } from "../src/world/active-session";
import { ScenarioSource } from "../src/world/scenario-source";
import { DEFAULT_JOIN_CHARACTER, type WorldSource, type ZoneWorld } from "../src/world/world-source";

function page(overrides: Partial<ConstructorParameters<typeof WorldSession>[0]> = {}) {
  const events: string[] = [];
  const session = new WorldSession({
    start: () => {},
    initializeView: async () => {},
    prepare: async () => {},
    showWorld: () => events.push("entered"),
    leaveView: () => events.push("left view"),
    resumeView: () => events.push("resumed"),
    showSelection: () => events.push("selected"),
    changed: () => {},
    ...overrides,
  });
  return { session, events };
}

function worldWith(source: WorldSource): ZoneWorld {
  return {
    source,
    get scenery(): never { throw new Error("The session never reads scenery."); },
    get catalog(): never { throw new Error("The session never reads the catalog."); },
  };
}

function onlineWith(overrides: Pick<WorldSource, "join" | "leave">): SessionTarget {
  const route = parseSessionRoute("https://example.test/game/matches/zone-1");
  return {
    kind: "online",
    server: { route, label: "Example", certificateHash: null },
    account: null,
    world: worldWith({
      sendCommand: () => null,
      advance: () => [],
      latestProjection: () => null,
      shown: () => ({ kind: "interpolated", elapsedTicks: 0, ownBody: null }),
      linkState: () => "connected",
      ...overrides,
    }),
  };
}

test("cancelling while the view loads never starts a source join", async () => {
  const view = Promise.withResolvers<void>();
  const { session, events } = page({ initializeView: () => view.promise });
  const source = {
    join: async () => { events.push("joined"); return 1; },
    leave: () => events.push("left source"),
  };
  const entry = session.enter(onlineWith(source), DEFAULT_JOIN_CHARACTER);
  session.cancel();
  expect(session.state).toEqual({ phase: "selection", failure: "Entry was cancelled." });
  view.resolve();
  await entry;
  expect(events).toEqual([]);
  expect(session.state).toEqual({ phase: "selection", failure: "Entry was cancelled." });
});

test("cancelled admission releases once before another entry on the same source", async () => {
  const joining = Promise.withResolvers<number>();
  const started = Promise.withResolvers<void>();
  const { session, events } = page();
  const source = {
    join: () => { started.resolve(); return joining.promise; },
    leave: () => events.push("left source"),
  };
  const target = onlineWith(source);
  const entry = session.enter(target, DEFAULT_JOIN_CHARACTER);
  await started.promise;
  session.cancel();
  session.cancel();
  await session.enter(target, DEFAULT_JOIN_CHARACTER);
  expect(events).toEqual(["left source"]);

  // A result already in flight cannot put the cancelled attempt on screen.
  joining.resolve(1);
  await entry;
  expect(session.state).toEqual({ phase: "selection", failure: "Entry was cancelled." });
  expect(events).toEqual(["left source"]);

  await session.enter(target, DEFAULT_JOIN_CHARACTER);
  expect(session.active).toBe(target);
  expect(events).toEqual(["left source", "entered"]);
});

test("a fresh entry can finish while cancelled preparation unwinds", async () => {
  const preparing = Promise.withResolvers<void>();
  const started = Promise.withResolvers<AbortSignal>();
  const { session, events } = page({
    prepare: (_target, signal) => {
      if (events.includes("left source")) { return Promise.resolve(); }
      started.resolve(signal);
      return preparing.promise;
    },
  });
  const source = { join: async () => 1, leave: () => events.push("left source") };
  const target = onlineWith(source);
  const first = session.enter(target, DEFAULT_JOIN_CHARACTER);
  const signal = await started.promise;
  session.cancel();
  expect(signal.aborted).toBe(true);

  await session.enter(target, DEFAULT_JOIN_CHARACTER);
  preparing.reject(new Error("Late renderer failure"));
  await first;
  expect(session.active).toBe(target);
  expect(events).toEqual(["left source", "left view", "selected", "entered"]);
});

test("leaving during a practice reset never reattaches the old view", async () => {
  const resetting = Promise.withResolvers<number>();
  const { session, events } = page();
  const source = new ScenarioSource(() => wasm.LocalZone.forScenario("ogre-combat", 7n));
  const target: SessionTarget = { kind: "practice", world: worldWith(source), source };
  await session.enter(target, DEFAULT_JOIN_CHARACTER);
  expect(source.latestProjection()).not.toBeNull();
  const reset = session.restart(() => resetting.promise);
  session.leave();
  resetting.resolve(2);
  await reset;
  expect(source.latestProjection()).toBeNull();
  expect(session.active).toBeNull();
  expect(events).toEqual(["entered", "left view", "selected"]);
});
