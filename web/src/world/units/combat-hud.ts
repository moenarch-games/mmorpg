import type { ProjectionView } from "../../replication";
import { hudTexts } from "./hud-texts";

/**
 * Plain-text combat HUD lines beside the class HUD's frames, cast bars and combat text
 * (`class-hud.ts`). Their words (status, event lines, refusals and unit names) come from
 * `mmorpg-client-model`'s `texts` (#1278), the native client's rules, once per projection.
 */

/** How long a feedback line stays up, in milliseconds. */
export const FEEDBACK_MS = 3_000;

/** A HUD line the combat HUD writes; an `HTMLElement` in the page. */
export type HudLine = { textContent: string | null };

/**
 * The two combat HUD lines: the viewer's status, and the latest feedback
 * event, which fades after `FEEDBACK_MS`. Lines are written only when their
 * text changes.
 */
export class CombatHud {
  readonly #status: HudLine;
  readonly #feedback: HudLine;
  #latest: { text: string; until: number } | null = null;
  #tick = -1n;

  constructor(status: HudLine, feedback: HudLine) {
    this.#status = status;
    this.#feedback = feedback;
  }

  /** Clears both lines for a new session. */
  reset(): void {
    this.#latest = null;
    this.#tick = -1n;
    this.#status.textContent = "";
    this.#feedback.textContent = "";
  }

  /**
   * Reads one received projection's feedback line once: every projection a frame received, not only the newest, so a
   * blow in the first of two ticks a frame showed still has its words (#1852).
   */
  receive(snapshot: ProjectionView, now: number): void {
    if (snapshot.tick === this.#tick) { return; }
    this.#read(snapshot.tick, hudTexts(snapshot).feedback, now);
  }

  /** Writes the status from the newest projection and the feedback line until it fades. */
  update(snapshot: ProjectionView, now: number): void {
    const texts = hudTexts(snapshot);
    write(this.#status, texts.status);
    if (snapshot.tick !== this.#tick) { this.#read(snapshot.tick, texts.feedback, now); }
    write(this.#feedback, this.#latest && this.#latest.until > now ? this.#latest.text : "");
  }

  #read(tick: bigint, feedback: string | null, now: number): void {
    this.#tick = tick;
    if (feedback !== null) {
      this.#latest = { text: feedback, until: now + FEEDBACK_MS };
    }
  }
}

function write(line: HudLine, text: string): void {
  if (line.textContent !== text) {
    line.textContent = text;
  }
}
