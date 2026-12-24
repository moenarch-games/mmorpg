/** How long Enter World waits for the world behind the character screen; a slow computer may enter then, and waits there. */
export const PREPARE_LIMIT_MS = 30_000;
/** How often the page looks again meanwhile. */
const LOOK_AGAIN_MS = 250;

/** Runs `check` after `ms`; tests drive it. */
export type Later = (check: () => void, ms: number) => void;

/**
 * Whether the world has been prepared behind the character screen (#1964). Enter World stays disabled until then, so its
 * building, decoding and compiling happen while the player picks or creates a character, not after they clicked.
 *
 * Once ready it stays so: another character's entry needs only its own figure, and the button does not go dark again for
 * that. A preparation that never finishes opens the button after `PREPARE_LIMIT_MS`; entering then does what is left.
 */
export class EntryReadiness {
  #ready = false;
  #waitingSince: number | null = null;
  #looking = false;

  /** `changed` is called when it may have become ready: the page asks `ready` again then. */
  constructor(
    private readonly changed: () => void,
    private readonly now: () => number = () => performance.now(),
    private readonly later: Later = (check, ms) => { window.setTimeout(check, ms); },
  ) {}

  /** Asked once nothing else holds the button, so the limit counts from there. */
  ready(prepared: boolean): boolean {
    if (this.#ready) { return true; }
    this.#waitingSince ??= this.now();
    if (prepared || this.now() - this.#waitingSince >= PREPARE_LIMIT_MS) {
      this.#ready = true;
      return true;
    }
    if (!this.#looking) {
      this.#looking = true;
      this.later(() => {
        this.#looking = false;
        this.changed();
      }, LOOK_AGAIN_MS);
    }
    return false;
  }
}
