/**
 * Paced program links (#855): the shader compiles and program links a selection prebuild prepare issues, held on the
 * WebGL context and issued a few after each animation frame instead of all at once.
 *
 * Measured on the character creator (Chromium 159, ANGLE on GL, RTX 3060 Ti): each prebuild prepare creates every
 * program the entry view draws with (about 70, then about 15 for a second prepare) in one synchronous call. Their
 * compiles and links reach the GPU process together, whose main thread translates each shader (about 0.13 ms per
 * thousand characters of source, 5–7 ms for a lit fragment shader) and links each program (2–4 ms), about 350–450 ms
 * in one block while the page's main thread idles; the turntable's frames wait behind it. Held, the GPU process gets
 * about `FRAME_BUDGET` worth of them after each frame, and always at least one program.
 *
 * Three's programs are fully asynchronous under `KHR_parallel_shader_compile`: a program is ready once
 * `COMPLETION_STATUS_KHR` says so, and three reads nothing else of it before its first use. A held program reports
 * itself incomplete. Any other call on a held program or shader (its first use, a status or log query, a draw) first
 * issues that program alone, so a frame that draws with one is exactly the frame it would have been and waits for that
 * one link only, not for every program held before it (#1919: the load graph's program log once issued all 160 of a
 * prepare in one turntable frame, and a status query then waited 10.7 s for them). Reading a held shader's source
 * issues nothing: it is set at once. A held program deleted before its turn is never issued. `issueAll` issues
 * everything at once (Enter World). Without the extension nothing is held: there the first use waits on a link anyway.
 *
 * The overrides are own properties of the context, present only while something is held, so every other frame calls
 * WebGL directly.
 */

/** A program's link costs the GPU process about as much as translating this many characters of shader source. */
export const LINK_COST = 20_000;
/**
 * Shader source characters (plus `LINK_COST` per program) issued after each frame: about 10 ms of the GPU process's
 * main thread on the measured machine, which leaves the turntable's own frame (about 2 ms there) room within 16.7 ms.
 */
export const FRAME_BUDGET = 80_000;
/**
 * What Enter World issues per batch (#1919), with two batches at most before the GPU process (`ENTRY_PACE`): about
 * 35 ms of its main thread each, where no turntable needs its frames. Issued all at once, the world's programs kept the
 * GPU process busy for seconds, and every link-status query the lighting's prepare polls with waited behind all of them
 * on the page's main thread (1.3 s on ANGLE's GL backend); paced, a query waits for two batches at most, and the GPU
 * process always has the next one.
 */
export const ENTRY_FRAME_BUDGET = 300_000;

const COMPLETION_STATUS_KHR = 0x91b1;

/**
 * Context methods whose first argument may be a program or shader: a held one is issued before the call. Not
 * `getShaderSource`, whose answer `shaderSource` set before the compile was held (the load graph reads it, #1812).
 */
const USES = [
  "attachShader", "bindAttribLocation", "compileShader", "deleteProgram", "deleteShader", "detachShader",
  "getActiveAttrib", "getActiveUniform", "getActiveUniformBlockName", "getActiveUniformBlockParameter",
  "getActiveUniforms", "getAttachedShaders", "getAttribLocation", "getFragDataLocation", "getProgramInfoLog",
  "getProgramParameter", "getShaderInfoLog", "getShaderParameter", "getTransformFeedbackVarying",
  "getUniform", "getUniformBlockIndex", "getUniformIndices", "getUniformLocation", "linkProgram", "shaderSource",
  "transformFeedbackVaryings", "uniformBlockBinding", "useProgram", "validateProgram",
] as const;

type Method = (...args: unknown[]) => unknown;
/** One held program: its shaders' compiles, then its link, and what they cost (`LINK_COST` plus their source). */
type Held = { shaders: WebGLShader[]; program: WebGLProgram | null; cost: number };

/** What pacing did, for the `paced-program-links` work contract and `?debug`. */
export type PacedLinkWork = {
  /** Programs held. */
  held: number;
  /** Animation frames that issued held programs. */
  pacedFrames: number;
  /** The most programs any one frame issued. */
  largestFrameIssued: number;
  /** Frames that issued more than `FRAME_BUDGET` beyond their first program. */
  framesOverBudget: number;
  /** Programs issued early: used before their turn, or by `issueAll`. */
  issuedEarly: number;
  /** Held programs deleted before their turn, never issued. */
  dropped: number;
  /** Steps that issued nothing because the GPU process had not reached the earlier batches yet (#1919). */
  heldBack: number;
};

export type PacedLinkScheduler = {
  /** Runs `step` at the next chance to issue: after the next animation frame was produced, or after a short timer. */
  afterFrame(step: () => void): void;
  /** Whether frames are being produced at all (a hidden page produces none). */
  producing(): boolean;
};

/** After the frame: `requestAnimationFrame`, then a task, so the GPU process draws the frame first. */
export const browserScheduler: PacedLinkScheduler = {
  afterFrame(step) { requestAnimationFrame(() => { setTimeout(step, 0); }); },
  producing: () => typeof document === "undefined" || document.visibilityState !== "hidden",
};

/** Enter World's (#1919): no turntable to keep smooth, so the next batch goes as soon as the GPU process reached the last. */
export const entryScheduler: PacedLinkScheduler = {
  afterFrame(step) { setTimeout(step, 4); },
  producing: browserScheduler.producing,
};

/** How `PacedLinks` issues: what, when, and how many batches the GPU process may have before it at once. */
export type PacedLinkPace = { budget: number; scheduler: PacedLinkScheduler; inFlight: number };

/** The selection screen's pace: `FRAME_BUDGET` after each frame, one batch before the GPU process. */
export const SELECTION_PACE: PacedLinkPace = { budget: FRAME_BUDGET, scheduler: browserScheduler, inFlight: 1 };
/** Enter World's pace (#1919). */
export const ENTRY_PACE: PacedLinkPace = { budget: ENTRY_FRAME_BUDGET, scheduler: entryScheduler, inFlight: 2 };

const SYNC_GPU_COMMANDS_COMPLETE = 0x9117;
const SYNC_STATUS = 0x9114;
const SIGNALED = 0x9119;

type Capture = { source(shader: WebGLShader, length: number): void; compile(shader: WebGLShader): void; link(program: WebGLProgram): void };

export class PacedLinks {
  readonly gl: WebGL2RenderingContext;
  #scheduler: PacedLinkScheduler;
  #budget: number;
  #inFlight = 1;
  /**
   * A fence after each issued batch, oldest first, while the GPU process has not passed it (#1919). A batch waits until
   * fewer than `inFlight` are ahead of it: a link-status query then waits for those alone. Its status is read without
   * waiting (`getSyncParameter`); a context without fences (the tests' stand-in) issues as before.
   */
  readonly #fences: WebGLSync[] = [];
  /** The context's methods as they were before the overrides. */
  readonly #direct = new Map<string, Method>();
  /** Methods the context already had as its own properties (another wrapper), put back when the overrides go. */
  readonly #own = new Map<string, PropertyDescriptor>();
  readonly #queue: Held[] = [];
  /** The held entry each held program or shader belongs to. */
  readonly #entries = new Map<WebGLProgram | WebGLShader, Held>();
  #capture: Capture | null = null;
  #installed = false;
  #scheduled = false;
  readonly #work: PacedLinkWork = { held: 0, pacedFrames: 0, largestFrameIssued: 0, framesOverBudget: 0, issuedEarly: 0, dropped: 0, heldBack: 0 };

  constructor(gl: WebGL2RenderingContext, scheduler: PacedLinkScheduler = browserScheduler, budget = FRAME_BUDGET) {
    this.gl = gl;
    this.#scheduler = scheduler;
    this.#budget = budget;
  }

  /** Programs held and not yet issued. */
  get pending(): number { return this.#queue.length; }

  /** Issues at `pace` from the next step on: Enter World's, or the selection screen's again. */
  set pace(pace: PacedLinkPace) {
    this.#budget = pace.budget;
    this.#scheduler = pace.scheduler;
    this.#inFlight = pace.inFlight;
  }

  /** What pacing did so far. */
  get work(): PacedLinkWork { return { ...this.#work }; }

  /** Runs `create`, holding the shader compiles and program links it issues; they are issued over the following frames. */
  hold<T>(create: () => T): T {
    if (this.#capture) { return create(); }
    this.#install();
    const lengths = new Map<WebGLShader, number>();
    const open: WebGLShader[] = [];
    this.#capture = {
      source: (shader, length) => { lengths.set(shader, length); },
      compile: (shader) => { open.push(shader); },
      link: (program) => {
        const shaders = open.splice(0);
        const held: Held = { shaders, program, cost: shaders.reduce<number>((sum, shader) => sum + (lengths.get(shader) ?? 0), LINK_COST) };
        for (const shader of shaders) { this.#entries.set(shader, held); }
        this.#entries.set(program, held);
        this.#queue.push(held);
        this.#work.held += 1;
      },
    };
    try {
      return create();
    } finally {
      this.#capture = null;
      // A compile no link followed (none from three) is issued now.
      if (open.length > 0) { this.#issue({ shaders: open.splice(0), program: null, cost: 0 }); }
      if (this.#queue.length > 0) { this.#schedule(); } else { this.#uninstall(); }
    }
  }

  /** Issues every held program now (Enter World: its first frame waits on them). */
  issueAll(): void {
    this.#work.issuedEarly += this.#queue.length;
    this.#issueThrough(this.#queue.length);
  }

  #schedule(): void {
    if (this.#scheduled) { return; }
    this.#scheduled = true;
    this.#scheduler.afterFrame(() => {
      this.#scheduled = false;
      if (this.#queue.length === 0) { return; }
      if (!this.#scheduler.producing()) {
        this.issueAll();
        return;
      }
      this.#retireFences();
      if (this.#fences.length >= this.#inFlight) {
        this.#work.heldBack += 1;
        this.#schedule();
        return;
      }
      let count = 0;
      let cost = 0;
      while (count < this.#queue.length && (count === 0 || cost + this.#queue[count]!.cost <= this.#budget)) {
        cost += this.#queue[count]!.cost;
        count += 1;
      }
      if (count > 1 && cost > this.#budget) { this.#work.framesOverBudget += 1; }
      this.#issueThrough(count);
      this.#work.pacedFrames += 1;
      this.#work.largestFrameIssued = Math.max(this.#work.largestFrameIssued, count);
      if (this.#queue.length > 0 && typeof this.gl.fenceSync === "function") {
        const fence = this.gl.fenceSync(SYNC_GPU_COMMANDS_COMPLETE, 0);
        if (fence) { this.#fences.push(fence); }
      }
      // Starts the GPU process on them now, not with the next frame's commands.
      this.gl.flush();
      if (this.#queue.length > 0) { this.#schedule(); }
    });
  }

  /** Forgets the fences the GPU process has passed (or every fence, `all`). */
  #retireFences(all = false): void {
    while (this.#fences.length > 0 && (all || this.gl.getSyncParameter(this.#fences[0]!, SYNC_STATUS) === SIGNALED)) {
      this.gl.deleteSync(this.#fences.shift()!);
    }
  }

  /** Issues the first `count` held programs, in order. */
  #issueThrough(count: number): void {
    for (const held of this.#queue.splice(0, count)) { this.#issue(held); }
    if (this.#queue.length === 0 && !this.#capture) { this.#uninstall(); }
  }

  #issue(held: Held): void {
    const compile = this.#direct.get("compileShader") ?? (this.gl.compileShader as Method);
    const link = this.#direct.get("linkProgram") ?? (this.gl.linkProgram as Method);
    for (const shader of held.shaders) {
      this.#entries.delete(shader);
      compile.call(this.gl, shader);
    }
    if (held.program) {
      this.#entries.delete(held.program);
      link.call(this.gl, held.program);
    }
  }

  /** Issues `object`'s held program alone, out of turn. */
  #release(object: unknown): void {
    const held = this.#entries.get(object as WebGLProgram);
    if (!held) { return; }
    this.#queue.splice(this.#queue.indexOf(held), 1);
    this.#work.issuedEarly += 1;
    this.#issue(held);
    if (this.#queue.length === 0 && !this.#capture) { this.#uninstall(); }
  }

  /** Forgets a deleted held program (with its uncompiled shaders) or shader. */
  #drop(object: unknown): void {
    const held = this.#entries.get(object as WebGLProgram);
    if (!held) { return; }
    this.#entries.delete(object as WebGLProgram);
    if (held.program === object) {
      for (const shader of held.shaders) { this.#entries.delete(shader); }
      this.#queue.splice(this.#queue.indexOf(held), 1);
      this.#work.dropped += 1;
      if (this.#queue.length === 0 && !this.#capture) { this.#uninstall(); }
    } else {
      held.shaders.splice(held.shaders.indexOf(object as WebGLShader), 1);
    }
  }

  #install(): void {
    if (this.#installed) { return; }
    this.#installed = true;
    const gl = this.gl as unknown as Record<string, Method>;
    for (const name of USES) {
      const direct = gl[name]!;
      this.#direct.set(name, direct);
      const own = Object.getOwnPropertyDescriptor(gl, name);
      if (own) { this.#own.set(name, own); }
      Object.defineProperty(gl, name, { value: this.#override(name, direct), configurable: true, writable: true });
    }
  }

  #override(name: (typeof USES)[number], direct: Method): Method {
    const gl = this.gl;
    switch (name) {
      case "shaderSource":
        return (shader, source) => {
          if (this.#capture) { this.#capture.source(shader as WebGLShader, (source as string).length); } else { this.#release(shader); }
          return direct.call(gl, shader, source);
        };
      case "compileShader":
        return (shader) => {
          if (this.#capture) { this.#capture.compile(shader as WebGLShader); return; }
          this.#release(shader);
          return direct.call(gl, shader);
        };
      case "linkProgram":
        return (program) => {
          if (this.#capture) { this.#capture.link(program as WebGLProgram); return; }
          this.#release(program);
          return direct.call(gl, program);
        };
      case "getProgramParameter":
        return (program, parameter) => {
          if (parameter === COMPLETION_STATUS_KHR && this.#entries.has(program as WebGLProgram)) { return false; }
          this.#release(program);
          return direct.call(gl, program, parameter);
        };
      case "deleteProgram":
      case "deleteShader":
        // A held program or shader deleted (its material disposed) never needs compiling: it leaves the queue.
        return (object) => {
          this.#drop(object);
          return direct.call(gl, object);
        };
      case "attachShader":
      case "detachShader":
      case "bindAttribLocation":
        // While a prepare creates its programs these come between the held compiles and links, which GL allows.
        return (...args) => {
          if (!this.#capture) { this.#release(args[0]); this.#release(args[1]); }
          return direct.apply(gl, args);
        };
      default:
        return (...args) => {
          this.#release(args[0]);
          return direct.apply(gl, args);
        };
    }
  }

  #uninstall(): void {
    if (!this.#installed) { return; }
    this.#installed = false;
    if (this.#fences.length > 0) { this.#retireFences(true); }
    const gl = this.gl as unknown as Record<string, Method>;
    for (const name of USES) {
      const own = this.#own.get(name);
      if (own) { Object.defineProperty(gl, name, own); } else { delete gl[name]; }
    }
    this.#direct.clear();
    this.#own.clear();
  }
}

/**
 * The most main-thread time one step of a stepped prepare takes (render-engine#580, #1919: no task over 100 ms): one
 * step of three-lighting's `prepareSteps`, and Enter World's figures made per task before its prepare.
 */
export const PREPARE_STEP_MS = 25;

/** The least an idle slice gives a step: an idle period this short still makes progress. */
const MIN_IDLE_STEP_MS = 4;

/** A port as Node and Bun have it: a listening port keeps their process alive unless unreferenced. */
type TaskPort = MessagePort & { ref?(): void; unref?(): void };

let taskChannel: MessageChannel | null | undefined;
const taskQueue: (() => void)[] = [];

/**
 * The channel steps take their tasks from, made on first use. Outside a browser its listening port holds the process
 * open only while a step waits (#1923: the work evidence ran to completion and then never exited).
 */
function stepChannel(): MessageChannel | null {
  if (taskChannel === undefined) {
    taskChannel = typeof MessageChannel === "function" ? new MessageChannel() : null;
    if (taskChannel) {
      const port = taskChannel.port1 as TaskPort;
      port.onmessage = () => {
        taskQueue.shift()?.();
        if (taskQueue.length === 0) { port.unref?.(); }
      };
      port.unref?.();
    }
  }
  return taskChannel;
}

/** Resolves in a task of its own, without a timer's clamping, with the step budget it allows. */
export function nextTask(): Promise<number> {
  return new Promise((resolve) => {
    const channel = stepChannel();
    if (!channel) { setTimeout(() => resolve(PREPARE_STEP_MS), 0); return; }
    taskQueue.push(() => resolve(PREPARE_STEP_MS));
    (channel.port1 as TaskPort).ref?.();
    channel.port2.postMessage(null);
  });
}

/**
 * The pace of work made in pieces (#1919): awaited between two pieces, it goes on at once until they took
 * `PREPARE_STEP_MS` together, then in a task of its own. The first piece counts from the call of `taskPacer`.
 */
export function taskPacer(): () => Promise<void> {
  let started = performance.now();
  return async () => {
    if (performance.now() - started < PREPARE_STEP_MS) { return; }
    await nextTask();
    started = performance.now();
  };
}

/** Resolves in the next idle period (a timer without idle callbacks), with what of it a step may take. */
export function nextIdle(): Promise<number> {
  return new Promise((resolve) => {
    if (typeof requestIdleCallback !== "function") { setTimeout(() => resolve(PREPARE_STEP_MS), 0); return; }
    requestIdleCallback((deadline) => {
      resolve(Math.min(PREPARE_STEP_MS, Math.max(MIN_IDLE_STEP_MS, deadline.timeRemaining())));
    }, { timeout: 1_000 });
  });
}
