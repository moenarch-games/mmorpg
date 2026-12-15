import { PacedLinks, type PacedLinkScheduler, type PacedLinkWork } from "../../../src/world/paced-links";

// The `paced-program-links` measurement (#855): `web/tests/paced-links.test.ts` asserts its bounds and
// `web/scripts/work-evidence.ts` emits it as work evidence. A prepare creates `programs` programs the way three's
// WebGLProgram does (two shaders given their source and compiled, attached, then the program linked) inside
// `PacedLinks.hold`, over a stand-in WebGL context that records which calls reach it; frames are then produced one at
// a time until nothing is held. The programs mix like a prebuild prepare's: a lit program (13k and 40k
// characters of vertex and fragment source, as measured) then two shadow-depth ones (2k and 6k).

const COMPLETION_STATUS_KHR = 0x91b1;
const LINK_STATUS = 0x8b82;
export const LIT: [number, number] = [13_000, 40_000];
export const DEPTH: [number, number] = [2_000, 6_000];

/** A WebGL context stand-in: records the compiles, links and uses that reach it, in order. */
export class RecordingContext {
  readonly calls: string[] = [];
  readonly linked = new Set<object>();
  #names = new Map<object, string>();
  #next = 0;
  createShader(): object { return this.#named({}, "s"); }
  createProgram(): object { return this.#named({}, "p"); }
  shaderSource(): void {}
  compileShader(shader: object): void { this.calls.push(`compile ${this.name(shader)}`); }
  attachShader(): void {}
  bindAttribLocation(): void {}
  linkProgram(program: object): void {
    this.calls.push(`link ${this.name(program)}`);
    this.linked.add(program);
  }
  getProgramParameter(program: object, parameter: number): boolean {
    if (parameter === COMPLETION_STATUS_KHR || parameter === LINK_STATUS) { return this.linked.has(program); }
    return true;
  }
  getProgramInfoLog(): string { return ""; }
  useProgram(program: object): void { this.calls.push(`use ${this.name(program)}`); }
  deleteProgram(program: object): void { this.calls.push(`delete ${this.name(program)}`); }
  flush(): void { this.calls.push("flush"); }
  name(object: object): string { return this.#names.get(object) ?? "?"; }
  #named(object: object, prefix: string): object {
    this.#names.set(object, `${prefix}${this.#next++}`);
    return object;
  }
}

/** A program created like three's WebGLProgram: two shaders given `sources` characters and compiled, then the link. */
export function createProgram(gl: WebGL2RenderingContext, sources: [number, number] = DEPTH): WebGLProgram {
  const program = gl.createProgram();
  for (const [type, length] of [[gl.VERTEX_SHADER, sources[0]], [gl.FRAGMENT_SHADER, sources[1]]] as const) {
    const shader = gl.createShader(type)!;
    gl.shaderSource(shader, " ".repeat(length));
    gl.compileShader(shader);
    gl.attachShader(program, shader);
  }
  gl.bindAttribLocation(program, 0, "position");
  gl.linkProgram(program);
  return program;
}

/** Frames produced by hand: `step` runs the pending after-frame step, if any. */
export class ManualFrames implements PacedLinkScheduler {
  visible = true;
  #pending: (() => void) | null = null;
  afterFrame(step: () => void): void { this.#pending = step; }
  producing(): boolean { return this.visible; }
  step(): boolean {
    const pending = this.#pending;
    this.#pending = null;
    pending?.();
    return pending !== null;
  }
}

export function pacedLinks(): { gl: RecordingContext; context: WebGL2RenderingContext; frames: ManualFrames; links: PacedLinks } {
  const gl = new RecordingContext();
  const context = gl as unknown as WebGL2RenderingContext;
  const frames = new ManualFrames();
  return { gl, context, frames, links: new PacedLinks(context, frames) };
}

/**
 * A prepare creating `programs` programs (a lit one, then two depth ones, in turn), then frames until all are issued: the compiles and
 * links that reached the context during the prepare, held programs reported complete before their link, the context's
 * own methods left overridden afterwards, and `PacedLinks`' own counters.
 */
export function pacedProgramLinks(programs: number): PacedLinkWork & { callsDuringPrepare: number; completeBeforeLink: number; overridesLeft: number } {
  const { gl, context, frames, links } = pacedLinks();
  const created = links.hold(() => Array.from({ length: programs }, (_, index) => createProgram(context, index % 3 === 0 ? LIT : DEPTH)));
  const callsDuringPrepare = gl.calls.length;
  let completeBeforeLink = 0;
  do {
    for (const program of created) {
      if (context.getProgramParameter(program, COMPLETION_STATUS_KHR) && !gl.linked.has(program)) { completeBeforeLink += 1; }
    }
  } while (frames.step());
  const overridesLeft = Object.getOwnPropertyNames(gl).filter((name) => typeof (gl as unknown as Record<string, unknown>)[name] === "function").length;
  return { ...links.work, callsDuringPrepare, completeBeforeLink, overridesLeft };
}

/**
 * Programs reaching the context when one held program is used before its turn (#1919): a prepare holds `programs`
 * programs, then the last of them is used. It issues alone; before, every program held before it went too.
 */
export function earlyUseIssues(programs: number): number {
  const { gl, context, links } = pacedLinks();
  const created = links.hold(() => Array.from({ length: programs }, (_, index) => createProgram(context, index % 3 === 0 ? LIT : DEPTH)));
  context.useProgram(created.at(-1)!);
  return gl.calls.filter((call) => call.startsWith("link")).length;
}
