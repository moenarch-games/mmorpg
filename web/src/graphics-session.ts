import { NoGraphicsBackendError, type Attempt } from "@moritzbrantner/three-lighting/backend";
import { backendFailureText, rendererPreference, startBackend, type RendererPreference } from "./render-backend";
import { GpuWorld, type GpuWorldReport, type GpuWorldState } from "./world/gpu-world";
import type { WorldInput, WorldView } from "./world/world-view";
import type { ZoneWorld } from "./world/world-source";

/** What the session asks of the page it runs in. */
export type GraphicsHost = {
  /** The page's canvas: WebGL 2 draws on it, and the WebGPU canvas goes behind it. */
  canvas: HTMLCanvasElement;
  /** The site's base address, which the bundle files are fetched under. */
  base: string;
  worldView: WorldView;
  /** The page draws only with the three.js client, whatever its address asks for (a review scenario, the Action Lab). */
  webgl2Only: boolean;
  /** The world the view shows or would enter, and whether the viewer is in it. */
  current(): { world: ZoneWorld | null; entered: boolean };
  /** The zone the page would enter and the selected character's class and sex as the wire codes them, for the warm-up. */
  expectedEntry(): { zone: number; classId: number; sex: number };
  input(): WorldInput;
  /** Something the entry button reads changed: bundle progress, or which backend draws. */
  changed(): void;
};

/** How long a lost WebGL context may take to come back before the page says so and offers a reload. */
const CONTEXT_RESTORE_MS = 8_000;
/** How long a notice that needs no answer stays. */
const NOTICE_MS = 8_000;

/** A line about the graphics over the page, with the buttons that answer it; one at a time. */
class GraphicsNotice {
  readonly #root = document.createElement("div");
  readonly #text = document.createElement("p");
  readonly #actions = document.createElement("div");
  #timer = 0;

  constructor() {
    this.#root.className = "graphics-notice";
    this.#root.hidden = true;
    this.#text.className = "graphics-notice-text";
    this.#actions.className = "graphics-notice-actions";
    this.#root.append(this.#text, this.#actions);
    document.body.append(this.#root);
  }

  /**
   * Shows `text`. With `actions` it is a dialog that stays until one is chosen; without, a status line that leaves by
   * itself when `passing`, or stays until hidden.
   */
  show(text: string, actions: readonly { label: string; run: () => void }[] = [], passing = false): void {
    window.clearTimeout(this.#timer);
    this.#text.textContent = text;
    this.#root.setAttribute("role", actions.length > 0 ? "alertdialog" : "status");
    this.#root.dataset.kind = actions.length > 0 ? "error" : "status";
    this.#actions.replaceChildren(...actions.map(({ label, run }) => {
      const button = document.createElement("button");
      button.type = "button";
      button.textContent = label;
      button.addEventListener("click", run);
      return button;
    }));
    this.#root.hidden = false;
    if (actions.length > 0) { (this.#actions.firstElementChild as HTMLButtonElement | null)?.focus(); }
    if (passing) { this.#timer = window.setTimeout(() => this.hide(), NOTICE_MS); }
  }

  hide(): void {
    window.clearTimeout(this.#timer);
    this.#root.hidden = true;
  }

  get shown(): string | null {
    return this.#root.hidden ? null : this.#text.textContent;
  }
}

const reasonOf = (error: unknown): string => (error instanceof Error ? error.message : String(error));

/**
 * Which backend draws the page's worlds, and what happens when it stops (#1382).
 *
 * The three.js client on WebGL 2 always starts: it draws the character screen, and every world the WebGPU world does
 * not carry. With `?renderer=auto` or `webgpu` the session also starts the WebGPU world (`GpuWorld`) through
 * render-engine's `selectBackend` and hands it to the world view, which then draws Greyhaven with it.
 *
 * - WebGPU cannot start: `auto` goes on with WebGL 2 and keeps the reasons; `webgpu` asks, with Retry and WebGL 2.
 * - The WebGPU device is lost in play: render-engine creates the next one and the world uploads again, with a status
 *   line meanwhile. When no device comes back, or a bundle file cannot be fetched, `auto` falls back to WebGL 2 in
 *   place and `webgpu` asks.
 * - The WebGL context is lost: three.js restores it; when it does not come back, the page says so and offers a reload.
 */
export class GraphicsSession {
  readonly preference: RendererPreference;
  readonly #host: GraphicsHost;
  readonly #notice = new GraphicsNotice();
  #gpu: GpuWorld | null = null;
  #attempts: readonly Attempt[] = [];
  #fallbackReason: string | null = null;
  #contextTimer = 0;
  #contextLosses = 0;
  /** The player is being asked what to do about a stopped WebGPU world. */
  #asking = false;
  /** Resolves once the backend that draws the first world is decided. */
  readonly started: Promise<void>;

  constructor(host: GraphicsHost, search: string) {
    this.#host = host;
    this.preference = host.webgl2Only ? "webgl2" : rendererPreference(search);
    host.worldView.onGpuState = (state) => this.#gpuStateChanged(state);
    host.canvas.addEventListener("webglcontextlost", () => this.#contextLost());
    host.canvas.addEventListener("webglcontextrestored", () => this.#contextRestored());
    this.started = this.#start();
  }

  /** WebGPU where the preference asks for it; resolves with WebGL 2 drawing when it cannot or must not start. */
  async #start(): Promise<void> {
    if (this.preference === "webgl2") { return; }
    for (;;) {
      try {
        const started = await startBackend(this.preference, {
          webgpu: () => GpuWorld.start(this.#host.canvas, this.#host.base),
          // WebGL 2 is already drawing the character screen; there is nothing more to start.
          webgl2: () => Promise.resolve(null),
        });
        this.#attempts = started.attempts;
        if (started.backend === "webgpu") {
          this.#attach(started.value);
        } else {
          this.#fallbackReason = started.attempts.map((attempt) => attempt.reason).join("; ");
          console.info(`WebGPU did not start (${this.#fallbackReason}); the world is drawn with WebGL 2.`);
        }
        return;
      } catch (error) {
        // Only a forced WebGPU ends here: say why, and let the player retry or take WebGL 2.
        this.#attempts = error instanceof NoGraphicsBackendError ? error.attempts : [{ backend: "webgpu", reason: reasonOf(error) }];
        if (!(await this.#ask(backendFailureText(this.preference, this.#attempts)))) {
          this.#fallbackReason = "chosen after WebGPU could not start";
          return;
        }
      }
    }
  }

  /** Asks with Retry and WebGL 2; resolves to whether the player retries. */
  #ask(text: string): Promise<boolean> {
    return new Promise((resolve) => {
      const answer = (retry: boolean) => () => {
        this.#notice.hide();
        resolve(retry);
      };
      this.#notice.show(text, [{ label: "Retry", run: answer(true) }, { label: "Play with WebGL 2", run: answer(false) }]);
    });
  }

  #attach(gpu: GpuWorld): void {
    this.#gpu = gpu;
    gpu.onBundleProgress = () => this.#host.changed();
    this.#host.worldView.setGpuWorld(gpu);
    gpu.bundles.catch((error: unknown) => { void this.#gpuStopped(reasonOf(error), false); });
  }

  #gpuStateChanged(state: GpuWorldState): void {
    if (state === "recovering") {
      this.#notice.show("The graphics device was lost. Restoring the world…");
    } else if (state === "failed") {
      void this.#gpuStopped("The WebGPU device was lost and no new one could be created, or the world could not be drawn.", true);
    } else if (this.#notice.shown?.startsWith("The graphics device was lost")) {
      this.#notice.hide();
    }
  }

  /**
   * The WebGPU world cannot go on. `auto` continues with WebGL 2 in place; a forced WebGPU asks, and Retry starts a new
   * renderer (`restartable`) or reloads the page when the bundle files are what failed.
   */
  async #gpuStopped(reason: string, restartable: boolean): Promise<void> {
    const gpu = this.#gpu;
    // One answer at a time: a second failure while the player is asked changes nothing they would answer differently.
    if (!gpu || this.#asking) { return; }
    if (this.preference === "auto") {
      this.#fallBack(reason);
      this.#notice.show("WebGPU graphics stopped. The world continues with WebGL 2.", [], true);
      return;
    }
    this.#asking = true;
    try {
      for (let text = reason; ;) {
        if (!(await this.#ask(`WebGPU graphics stopped. ${text} Retry, or play with WebGL 2.`))) {
          this.#fallBack(reason);
          return;
        }
        if (!restartable) {
          window.location.reload();
          return;
        }
        try {
          await gpu.restart();
          this.#host.worldView.retryGpu();
          return;
        } catch (error) {
          text = reasonOf(error);
        }
      }
    } finally {
      this.#asking = false;
    }
  }

  /** Hands the loaded world to WebGL 2, in the world when the viewer is in it. */
  #fallBack(reason: string): void {
    const gpu = this.#gpu;
    if (!gpu) { return; }
    this.#gpu = null;
    this.#fallbackReason = reason;
    const { worldView } = this.#host;
    const { world, entered } = this.#host.current();
    worldView.setGpuWorld(null);
    gpu.stop();
    if (world) {
      worldView.load(world);
      if (entered) { worldView.enter(this.#host.input(), world.source.latestProjection()); }
    }
    this.#host.changed();
  }

  #contextLost(): void {
    this.#contextLosses += 1;
    // While the WebGPU world draws, the idle WebGL context matters only once the viewer is back on the character screen.
    if (this.#host.worldView.gpuDrawn && this.#host.current().entered) { return; }
    this.#notice.show("The browser's graphics were interrupted. Restoring…");
    window.clearTimeout(this.#contextTimer);
    this.#contextTimer = window.setTimeout(() => {
      this.#notice.show("The browser's graphics stopped and did not come back. Reload the page to continue; your character is saved as usual.",
        [{ label: "Reload", run: () => window.location.reload() }]);
    }, CONTEXT_RESTORE_MS);
  }

  #contextRestored(): void {
    window.clearTimeout(this.#contextTimer);
    if (this.#notice.shown?.startsWith("The browser's graphics")) { this.#notice.hide(); }
  }

  /**
   * Enter World can be pressed. A world the WebGPU world draws is prepared from now on, while the character screen
   * shows (#1455): its scene, the figures around the spawn and their uploads, for the character selected now. Not
   * earlier: its pieces block the page for up to a second or two each, which would only delay this moment. Cheap to
   * call again.
   */
  entryReady(): void {
    if (!this.#gpu || !this.#host.worldView.gpuDrawn || this.#host.current().entered) { return; }
    const { zone, classId, sex } = this.#host.expectedEntry();
    this.#gpu.warm(zone, classId, sex);
  }

  /** The backend that draws the loaded world. */
  get backend(): "webgpu" | "webgl2" {
    return this.#gpu && this.#host.worldView.gpuDrawn ? "webgpu" : "webgl2";
  }

  /** For `?debug` and the acceptance scripts: what was asked for, what draws, and why not WebGPU when it does not. */
  report(): {
    preference: RendererPreference; backend: "webgpu" | "webgl2"; attempts: readonly Attempt[]; fallbackReason: string | null;
    notice: string | null; contextLosses: number; worldState: GpuWorldState; bundles: GpuWorld["bundleProgress"] | null; gpu: GpuWorldReport | null;
  } {
    return {
      preference: this.preference,
      backend: this.backend,
      attempts: this.#attempts,
      fallbackReason: this.#fallbackReason,
      notice: this.#notice.shown,
      contextLosses: this.#contextLosses,
      worldState: this.#host.worldView.gpuState,
      bundles: this.#gpu ? { ...this.#gpu.bundleProgress } : null,
      gpu: this.#gpu?.report() ?? null,
    };
  }

  /** The art files the WebGPU world read so far, as site paths (what its entries and frames needed); null without one. */
  filesRead(): string[] | null {
    return this.#gpu?.filesRead() ?? null;
  }

  /** Loses the WebGPU device as a GPU reset would (acceptance of the recovery); false without a WebGPU world. */
  loseDevice(): boolean {
    this.#gpu?.loseDevice();
    return this.#gpu !== null;
  }
}
