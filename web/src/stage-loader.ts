import { errorMessage, requireElement } from "./page-shell";

/** How long the download may bring nothing before the page says it has stalled. */
const STALL_MS = 15_000;
/** How long the character may take after the download before the page says that it is still working. */
const SLOW_MS = 45_000;

const LOADING = "Loading the game…";
const PREPARING = "Preparing your character…";
const SLOW = "Still preparing your character. On a slow connection or computer this can take a few minutes.";
const STALLED = "The download has stalled. Check your internet connection. It goes on by itself, or you can reload the page.";

/** What a failed start tells the player: what to try first, then the browser's own words for a report. */
export function loadFailureText(error: unknown): string {
  return `The game could not load. Check your internet connection, then reload the page. (${errorMessage(error)})`;
}

/**
 * The loader over the character stage: what is loading and how far, a stalled download, and a failure with its reload
 * button. `data-state` (loading, revealed, failed) and `data-stalled` decide in CSS what shows.
 */
export class StageLoader {
  readonly #root = requireElement<HTMLElement>("#character-stage-loader");
  readonly #text = requireElement<HTMLElement>("#character-stage-loader-text");
  readonly #progress = requireElement<HTMLElement>("#character-stage-loader-progress");
  readonly #bar = requireElement<HTMLProgressElement>("#character-stage-loader-bar");
  readonly #percent = requireElement<HTMLElement>("#character-stage-loader-percent");
  readonly #changed: () => void;
  #timer = 0;

  /** `changed` is called when the text changes: the entry button repeats it. */
  constructor(changed: () => void) {
    this.#changed = changed;
    requireElement<HTMLButtonElement>("#character-stage-loader-reload").addEventListener("click", () => { location.reload(); });
  }

  get state(): string { return this.#root.dataset.state ?? "loading"; }
  /** The loader's text, short enough for the entry button. */
  get note(): string {
    if (this.#root.dataset.stalled) { return "The download has stalled."; }
    return this.#text.textContent === LOADING ? LOADING : PREPARING;
  }

  /** The game's module: `fraction` of it downloaded, null while nothing has arrived, 1 once it is here. */
  downloading(fraction: number | null): void {
    if (this.state !== "loading") { return; }
    window.clearTimeout(this.#timer);
    delete this.#root.dataset.stalled;
    if (fraction === 1) {
      this.#progress.hidden = true;
      this.#say(PREPARING);
      this.#timer = window.setTimeout(() => { if (this.state === "loading") { this.#say(SLOW); } }, SLOW_MS);
      return;
    }
    if (fraction !== null) {
      this.#bar.value = fraction;
      this.#percent.textContent = `${Math.round(fraction * 100)} %`;
    }
    this.#say(LOADING);
    this.#timer = window.setTimeout(() => {
      if (this.state !== "loading") { return; }
      this.#root.dataset.stalled = "true";
      this.#say(STALLED);
    }, STALL_MS);
  }

  /** `lasting`: only a reload can help, so choosing another character does not try again. */
  fail(text: string, lasting: boolean): void {
    window.clearTimeout(this.#timer);
    this.#root.hidden = false;
    this.#root.dataset.state = "failed";
    this.#root.dataset.lasting = String(lasting);
    this.#root.setAttribute("aria-busy", "false");
    this.#say(text);
  }

  /** The character stands on the stage: the veil fades out (CSS), then leaves so it never takes a pointer. */
  reveal(): void {
    window.clearTimeout(this.#timer);
    this.#root.dataset.state = "revealed";
    this.#root.setAttribute("aria-busy", "false");
    this.#text.textContent = "Character ready";
    window.setTimeout(() => { if (this.state === "revealed") { this.#root.hidden = true; } }, 600);
  }

  #say(text: string): void {
    if (this.#text.textContent === text) { return; }
    this.#text.textContent = text;
    this.#changed();
  }
}
