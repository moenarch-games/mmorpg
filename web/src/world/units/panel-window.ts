/** A side panel's window: its toggle and close buttons, Escape, and where the focus goes. */
export class PanelWindow {
  readonly #window: { panel: HTMLElement; toggle: HTMLButtonElement; close: HTMLButtonElement };
  readonly #opening: () => void;

  /** `opening` runs before the panel shows. */
  constructor(window: { panel: HTMLElement; toggle: HTMLButtonElement; close: HTMLButtonElement }, opening: () => void = () => {}) {
    this.#window = window;
    this.#opening = opening;
    window.toggle.addEventListener("click", () => this.toggle());
    window.close.addEventListener("click", () => this.close());
    window.panel.addEventListener("keydown", (event) => {
      if (event.key === "Escape") {
        event.preventDefault();
        event.stopPropagation();
        this.close();
      }
    });
  }

  get open(): boolean { return !this.#window.panel.hidden; }

  toggle(): void {
    if (this.close()) { return; }
    this.#opening();
    this.#window.panel.hidden = false;
    this.#window.toggle.setAttribute("aria-expanded", "true");
    this.#window.close.focus();
  }

  /** Whether it was open. */
  close(returnFocus = true): boolean {
    if (!this.open) { return false; }
    this.#window.panel.hidden = true;
    this.#window.toggle.setAttribute("aria-expanded", "false");
    if (returnFocus) { this.#window.toggle.focus(); }
    return true;
  }
}
