import { expect, test } from "bun:test";
import { EntryPrebuild, MAX_COMPOSE_ROUNDS, MAX_PREPARES_PER_ENTRY } from "../src/world/entry-prebuild";
import { PART_PIECES, STATIC_PARTS, harness, prebuildThenEnter } from "./support/work/entry-prebuild";

// The `entry-prebuild` budget (#855, `.performance/contract.json`): the selection screen builds the static scene once,
// one part per idle slice, composes and prepares the selected character's entry view, and a world frame after that
// builds no static scene. Switching characters composes and prepares again without rebuilding the static scene. The
// measurement lives in `support/work/entry-prebuild.ts`, which `scripts/work-evidence.ts` emits as work evidence (#1120).

test("the contract's scale points: static parts stay constant, prepares and their warm steps follow the entries selected", async () => {
  for (const entries of [1, 2, 3]) {
    expect(await prebuildThenEnter(entries)).toEqual({
      staticParts: STATIC_PARTS, staticPieces: PART_PIECES.reduce((sum, pieces) => sum + pieces - 1, 0), prepares: entries, warmSteps: 2 * entries, frameStaticBuilds: 0,
    });
  }
});

test("the prebuild builds the static scene in slices, then composes and prepares the entry view", async () => {
  const { prebuild, idle, frame, counts } = harness();
  prebuild.request({ at: 1 }, "1", true);
  const slices = await idle();
  expect(counts.parts).toBe(STATIC_PARTS);
  expect(counts.composes).toBe(2);
  expect(counts.prepares).toBe(1);
  // One step per idle slice: the static parts, the compose rounds, the prepare.
  expect(slices).toBe(STATIC_PARTS + 2 + 1);
  expect(prebuild.settled).toBe(true);
  expect(prebuild.prepared).toBe(true);
  expect(prebuild.work).toEqual({ staticParts: STATIC_PARTS, staticPieces: 0, composeRounds: 2, prepares: 1, warmSteps: 0, slices: STATIC_PARTS + 3 });
  // Enter World: the world frame builds no static scene once the prebuild completed.
  frame();
  expect(counts.frameStaticBuilds).toBe(0);
});

test("what the prepare compiles besides the view is warmed in slices of its own before it (#1919)", async () => {
  const slices: (() => void)[] = [];
  const order: string[] = [];
  let warmLeft = 2;
  const prebuild = new EntryPrebuild<{ at: number }>({
    staticBuilt: () => true,
    staticPartReady: () => true,
    buildStaticPart: () => true,
    compose: () => { order.push("compose"); return true; },
    warm: () => { order.push("warm"); warmLeft -= 1; return warmLeft === 0; },
    prepareKey: () => "roots",
    prepare: () => { order.push("prepare"); return Promise.resolve(); },
  }, (slice) => slices.push(slice));
  prebuild.request({ at: 1 }, "1", true);
  for (let ran = 0; slices.length > 0 && ran < 10; ran += 1) {
    slices.shift()!();
    await Promise.resolve();
    await Promise.resolve();
  }
  expect(order).toEqual(["compose", "warm", "warm", "prepare"]);
  expect(prebuild.work).toEqual({ staticParts: 0, staticPieces: 0, composeRounds: 1, prepares: 1, warmSteps: 2, slices: 4 });
  expect(prebuild.prepared).toBe(true);
});

test("a static part's pieces each take a slice of their own and count as one part (#1919)", async () => {
  const { prebuild, idle, counts } = harness(2, true, 0, [3, 1, 2]);
  prebuild.request({ at: 1 }, "1", true);
  expect(await idle()).toBe(STATIC_PARTS + 3 + 2 + 1);
  expect(counts).toMatchObject({ parts: STATIC_PARTS, pieces: STATIC_PARTS + 3 });
  expect(prebuild.work).toMatchObject({ staticParts: STATIC_PARTS, staticPieces: 3 });
});

test("a warm step waiting for its input holds the prebuild unsettled until it resumes (#1919)", async () => {
  const slices: (() => void)[] = [];
  const order: string[] = [];
  let arrived = false;
  const prebuild = new EntryPrebuild<{ at: number }>({
    staticBuilt: () => true,
    staticPartReady: () => true,
    buildStaticPart: () => true,
    compose: () => true,
    warm: () => { order.push("warm"); return arrived ? true : "waiting"; },
    prepareKey: () => "roots",
    prepare: () => { order.push("prepare"); return Promise.resolve(); },
  }, (slice) => slices.push(slice));
  const run = async () => {
    for (let ran = 0; slices.length > 0 && ran < 10; ran += 1) {
      slices.shift()!();
      await Promise.resolve();
      await Promise.resolve();
    }
  };
  prebuild.request({ at: 1 }, "1", true);
  await run();
  expect(order).toEqual(["warm"]);
  expect(prebuild.settled).toBe(false);
  // Asking again while it waits schedules nothing.
  prebuild.request({ at: 1 }, "1", true);
  expect(slices.length).toBe(0);
  arrived = true;
  prebuild.resume();
  await run();
  expect(order).toEqual(["warm", "warm", "prepare"]);
  expect(prebuild.prepared).toBe(true);
});

test("the view is prepared only once entry art allows it, and asking again redoes nothing", async () => {
  const { prebuild, idle, counts } = harness();
  prebuild.request({ at: 1 }, "1", false);
  await idle();
  expect(counts.prepares).toBe(0);
  expect(prebuild.settled).toBe(true);
  prebuild.request({ at: 1 }, "1", true);
  await idle();
  expect(counts.prepares).toBe(1);
  for (let index = 0; index < 8; index += 1) { prebuild.request({ at: 1 }, "1", true); }
  expect(await idle()).toBe(0);
  expect(counts).toMatchObject({ parts: STATIC_PARTS, composes: 2, prepares: 1 });
});

test("switching characters composes and prepares again without rebuilding the static scene", async () => {
  const { prebuild, idle, counts } = harness();
  prebuild.request({ at: 1 }, "1", true);
  await idle();
  prebuild.request({ at: 2 }, "2", true);
  await idle();
  expect(counts.parts).toBe(STATIC_PARTS);
  expect(counts.composes).toBe(4);
  expect(counts.prepares).toBe(2);
  expect(counts.preparedAt).toEqual([1, 2]);
  // Back to the first character: its view is composed and prepared again, still without a static build.
  prebuild.request({ at: 1 }, "1", true);
  await idle();
  expect(counts.parts).toBe(STATIC_PARTS);
  expect(counts.prepares).toBe(3);
});

test("a compose settles within its round limit, and new roots re-prepare a bounded number of times", async () => {
  const { prebuild, idle, counts, addRoot } = harness(1_000);
  prebuild.request({ at: 1 }, "1", true);
  await idle();
  expect(counts.composes).toBe(MAX_COMPOSE_ROUNDS);
  expect(counts.prepares).toBe(1);
  for (let index = 0; index < 10; index += 1) {
    addRoot();
    prebuild.request({ at: 1 }, "1", true);
    await idle();
  }
  expect(counts.prepares).toBe(MAX_PREPARES_PER_ENTRY);
});

test("the static scene stops before its grass until the grass's seed arrives, unsettled, and finishes when asked again", async () => {
  const { prebuild, idle, counts, deriveGrass } = harness(2, false);
  prebuild.request({ at: 1 }, "1", true);
  expect(await idle()).toBe(STATIC_PARTS - 1);
  expect(counts).toMatchObject({ parts: STATIC_PARTS - 1, composes: 0, prepares: 0 });
  expect(prebuild.settled).toBe(false);
  // Asking again before the grass arrives builds nothing.
  prebuild.request({ at: 1 }, "1", true);
  expect(await idle()).toBe(0);
  deriveGrass();
  prebuild.request({ at: 1 }, "1", true);
  await idle();
  expect(counts).toMatchObject({ parts: STATIC_PARTS, composes: 2, prepares: 1 });
  expect(prebuild.settled).toBe(true);
  expect(prebuild.work.staticParts).toBe(STATIC_PARTS);
});

test("entering the world pauses the prebuild; a static scene left unfinished is built by the first frame", async () => {
  const { prebuild, idle, frame, counts, slices } = harness();
  prebuild.request(null, null, false);
  slices.shift()!();
  prebuild.pause();
  await idle();
  expect(counts.parts).toBe(1);
  frame();
  expect(counts.frameStaticBuilds).toBe(1);
});

test("a late prepare from a retired zone cannot settle the same entry in its replacement", async () => {
  const firstPrepare = Promise.withResolvers<void>();
  const slices: (() => void)[] = [];
  let prepares = 0;
  const prebuild = new EntryPrebuild({
    staticBuilt: () => true,
    staticPartReady: () => true,
    buildStaticPart: () => true,
    compose: () => true,
    prepareKey: () => "same-roots",
    prepare: () => ++prepares === 1 ? firstPrepare.promise : Promise.resolve(),
  }, (slice) => slices.push(slice));
  prebuild.request({ at: 1 }, "same-entry", true);
  slices.shift()!(); // compose
  slices.shift()!(); // start preparing the old zone

  prebuild.reset();
  prebuild.request({ at: 1 }, "same-entry", true);
  firstPrepare.resolve();
  await Bun.sleep(0);
  expect(prebuild.prepared).toBe(false);
  slices.shift()!(); // compose the replacement
  slices.shift()!(); // the replacement must prepare too
  await Bun.sleep(0);
  expect(prepares).toBe(2);
  expect(prebuild.prepared).toBe(true);
});
