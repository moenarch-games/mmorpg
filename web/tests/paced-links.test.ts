import { describe, expect, test } from "bun:test";
import { createProgram, DEPTH, earlyUseIssues, LIT, pacedLinks, pacedProgramLinks } from "./support/work/paced-links";

// The `paced-program-links` budget (#855, `.performance/contract.json`): a selection prebuild prepare's programs reach
// the GPU process about 10 ms of work after each frame instead of in one ~350 ms block, and any use of a held program
// issues it alone first, so the frame that draws with it is unchanged and waits for no other program (#1919).
// `support/work/paced-links.ts` measures it.
const COMPLETION_STATUS_KHR = 0x91b1;

describe("paced-program-links", () => {
  // A lit program fills a frame's budget alone; two depth programs share one.
  test.each([[8, 6], [32, 22], [128, 86]])("%i programs: none during the prepare, then within the budget each frame", (programs, frames) => {
    expect(pacedProgramLinks(programs)).toEqual({
      held: programs, pacedFrames: frames, largestFrameIssued: 2, framesOverBudget: 0, issuedEarly: 0, dropped: 0, heldBack: 0,
      callsDuringPrepare: 0, completeBeforeLink: 0, overridesLeft: 0,
    });
  });

  test("a frame issues its programs' compiles and links in creation order, then flushes", () => {
    const { gl, context, frames, links } = pacedLinks();
    links.hold(() => { createProgram(context, LIT); createProgram(context); createProgram(context); });
    frames.step();
    expect(gl.calls).toEqual(["compile s1", "compile s2", "link p0", "flush"]);
    frames.step();
    expect(gl.calls.slice(4)).toEqual(["compile s4", "compile s5", "link p3", "compile s7", "compile s8", "link p6", "flush"]);
    expect(frames.step()).toBe(false);
  });

  test.each([8, 32, 128])("%i programs held: using the last early issues one program", (programs) => {
    expect(earlyUseIssues(programs)).toBe(1);
  });

  test("using a held program issues it alone first, and the rest keep their turns", () => {
    const { gl, context, frames, links } = pacedLinks();
    const programs = links.hold(() => [createProgram(context), createProgram(context), createProgram(context)]);
    expect(context.getProgramParameter(programs[1]!, COMPLETION_STATUS_KHR)).toBe(false);
    context.useProgram(programs[1]!);
    // #1919: not every program held before it, which a status query would then wait for too.
    expect(gl.calls).toEqual(["compile s4", "compile s5", "link p3", "use p3"]);
    expect(links.pending).toBe(2);
    expect(links.work.issuedEarly).toBe(1);
    // Its first use by three (link status and info log) answers from the real link.
    expect(context.getProgramParameter(programs[1]!, COMPLETION_STATUS_KHR)).toBe(true);
    while (frames.step()) { /* paced */ }
    expect(gl.calls.filter((call) => call.startsWith("link"))).toEqual(["link p3", "link p0", "link p6"]);
  });

  test("a batch waits until the GPU process has passed the earlier ones its pace allows ahead (#1919)", () => {
    const { gl, context, frames, links } = pacedLinks();
    const fences: { signaled: boolean; deleted: boolean }[] = [];
    Object.assign(gl, {
      fenceSync: () => { const fence = { signaled: false, deleted: false }; fences.push(fence); return fence; },
      getSyncParameter: (fence: { signaled: boolean }) => (fence.signaled ? 0x9119 : 0x9118),
      deleteSync: (fence: { deleted: boolean }) => { fence.deleted = true; },
    });
    links.hold(() => { for (let i = 0; i < 3; i += 1) { createProgram(context, LIT); } });
    frames.step();
    expect(gl.calls.filter((call) => call.startsWith("link"))).toEqual(["link p0"]);
    // The GPU process has not reached the first batch: the next step issues nothing.
    frames.step();
    expect(gl.calls.filter((call) => call.startsWith("link"))).toEqual(["link p0"]);
    expect(links.work.heldBack).toBe(1);
    fences[0]!.signaled = true;
    frames.step();
    expect(gl.calls.filter((call) => call.startsWith("link"))).toEqual(["link p0", "link p3"]);
    expect(fences[0]!.deleted).toBe(true);
    // Enter World's pace keeps two batches before it.
    links.pace = { budget: 80_000, scheduler: frames, inFlight: 2 };
    frames.step();
    expect(gl.calls.filter((call) => call.startsWith("link"))).toEqual(["link p0", "link p3", "link p6"]);
    // The last batch needs no fence, and the earlier ones go with the overrides.
    expect(fences).toHaveLength(2);
    expect(fences.every((fence) => fence.deleted)).toBe(true);
  });

  test("reading a held shader's source issues nothing (the load graph's program log, #1812)", () => {
    const { gl, context, links } = pacedLinks();
    links.hold(() => createProgram(context));
    expect(Object.hasOwn(context, "getShaderSource")).toBe(false);
    expect(gl.calls).toEqual([]);
    expect(links.pending).toBe(1);
  });

  test("issueAll issues everything and puts the context's own methods back", () => {
    const { gl, context, frames, links } = pacedLinks();
    links.hold(() => { createProgram(context, LIT); createProgram(context, LIT); createProgram(context, DEPTH); });
    links.issueAll();
    expect(gl.calls.filter((call) => call.startsWith("link"))).toEqual(["link p0", "link p3", "link p6"]);
    expect(links.pending).toBe(0);
    expect(Object.getOwnPropertyNames(gl).filter((name) => name === "linkProgram" || name === "useProgram")).toEqual([]);
    frames.step();
    expect(gl.calls.filter((call) => call.startsWith("link"))).toHaveLength(3);
  });

  test("a hidden page, producing no frames, issues everything at the next step", () => {
    const { gl, context, frames, links } = pacedLinks();
    links.hold(() => { for (let i = 0; i < 5; i += 1) { createProgram(context, LIT); } });
    frames.visible = false;
    frames.step();
    expect(gl.calls.filter((call) => call.startsWith("link"))).toHaveLength(5);
  });

  test("a held program deleted before its turn is never issued and releases nothing", () => {
    const { gl, context, frames, links } = pacedLinks();
    const programs = links.hold(() => [createProgram(context, LIT), createProgram(context, LIT), createProgram(context, LIT)]);
    context.deleteProgram(programs[1]!);
    expect(gl.calls).toEqual(["delete p3"]);
    while (frames.step()) { /* paced */ }
    expect(gl.calls.filter((call) => call.startsWith("link"))).toEqual(["link p0", "link p6"]);
    expect(links.work.dropped).toBe(1);
  });

  test("programs created outside a hold go straight to the context", () => {
    const { gl, context, links } = pacedLinks();
    links.hold(() => createProgram(context));
    createProgram(context);
    expect(gl.calls).toEqual(["compile s4", "compile s5", "link p3"]);
    expect(links.pending).toBe(1);
  });
});
