import { CHARACTER_NAME_MAX_LENGTH, isCharacterNamePrefix } from "./character-selection";

/**
 * The on-screen keyboard a gamepad types a character's name with (#1331, owner decision 2026-11-29): the d-pad or the
 * stick moves over the keys, A presses one, B deletes and Done (or Start) creates. A physical keyboard keeps typing
 * into the name field as before. Every key types only what the shared character-name policy accepts (Unicode letters
 * and marks, spaces, apostrophes and hyphens; `character-selection.ts`), and a key whose result could never become a
 * valid name is refused with the reason, so the pad never produces a name the policy rejects on Create.
 */
export type NameKey =
  | { kind: "char"; value: string }
  | { kind: "shift" }
  | { kind: "page" }
  | { kind: "space" }
  | { kind: "delete" }
  | { kind: "done" };

/** The letter page, then the accented page; both lowercase, shifted on display and when typed. */
const PAGES: readonly (readonly string[])[] = [
  ["qwertyuiop", "asdfghjkl'", "zxcvbnm-"],
  ["àáâäãåæç", "èéêëìíîï", "ñòóôöøœß", "ùúûüýþðÿ"],
];
const CONTROLS: readonly NameKey[] = [{ kind: "shift" }, { kind: "page" }, { kind: "space" }, { kind: "delete" }, { kind: "done" }];

export type NameKeyResult = { text: string; done: boolean; refused: string | null };

/** The shifted form of a lowercase key, or the key itself where uppercase is not one character (ß). */
function shifted(value: string): string {
  const upper = value.toUpperCase();
  return Array.from(upper).length === 1 ? upper : value;
}

export class NameKeyboard {
  #page = 0;
  #row = 0;
  #column = 0;
  /** Capitals for the next letter: on for a name's first letter and after a space or hyphen. */
  #shift = true;

  /** The keys of the shown page, row by row; the last row is the controls. */
  rows(): NameKey[][] {
    return [
      ...PAGES[this.#page]!.map((row) => Array.from(row, (value): NameKey => ({ kind: "char", value: this.#shift ? shifted(value) : value }))),
      [...CONTROLS],
    ];
  }

  get cursor(): { row: number; column: number } { return { row: this.#row, column: this.#column }; }
  get shift(): boolean { return this.#shift; }
  /** 0 for the letters, 1 for the accented letters. */
  get page(): number { return this.#page; }

  /** The key under the cursor. */
  current(): NameKey {
    return this.rows()[this.#row]![this.#column]!;
  }

  /** Moves the cursor, wrapping at each edge; a shorter row keeps the cursor's column as far as it reaches. */
  move(columns: number, rows: number): void {
    const keys = this.rows();
    this.#row = (this.#row + rows + keys.length) % keys.length;
    const length = keys[this.#row]!.length;
    this.#column = rows !== 0 ? Math.min(this.#column, length - 1) : (this.#column + columns + length) % length;
  }

  /** Puts the cursor on a key, as a pointer pressing it does. */
  point(row: number, column: number): void {
    const keys = this.rows();
    if (row < 0 || row >= keys.length || column < 0 || column >= keys[row]!.length) { return; }
    this.#row = row;
    this.#column = column;
  }

  /** Presses the key under the cursor on `text`, the name so far. */
  press(text: string): NameKeyResult {
    const key = this.current();
    switch (key.kind) {
      case "char":
        return this.#type(text, key.value);
      case "space":
        return text === "" || text.endsWith(" ") ? { text, done: false, refused: "A space goes between words." } : this.#type(text, " ");
      case "delete":
        return this.delete(text);
      case "shift":
        this.#shift = !this.#shift;
        return { text, done: false, refused: null };
      case "page":
        this.#page = (this.#page + 1) % PAGES.length;
        this.#row = this.rows().length - 1;
        return { text, done: false, refused: null };
      case "done":
        return { text, done: true, refused: null };
    }
  }

  /** Deletes the last character (B, or the delete key). */
  delete(text: string): NameKeyResult {
    const next = Array.from(text).slice(0, -1).join("");
    this.#shift = next === "" || next.endsWith(" ") || next.endsWith("-");
    return { text: next, done: false, refused: null };
  }

  /** Re-reads capitals from a name typed elsewhere (the physical keyboard), and puts the cursor home. */
  reset(text: string): void {
    this.#page = 0;
    this.#row = 0;
    this.#column = 0;
    this.#shift = text === "" || text.endsWith(" ") || text.endsWith("-");
  }

  #type(text: string, value: string): NameKeyResult {
    const next = text + value;
    if (Array.from(next).length > CHARACTER_NAME_MAX_LENGTH) {
      return { text, done: false, refused: `A name has at most ${CHARACTER_NAME_MAX_LENGTH} characters.` };
    }
    if (!isCharacterNamePrefix(next)) {
      return { text, done: false, refused: "A name starts with a letter." };
    }
    this.#shift = value === " " || value === "-";
    return { text: next, done: false, refused: null };
  }
}

/** A key's face: its letter, or the control's name. */
export function nameKeyLabel(key: NameKey, page: number): string {
  switch (key.kind) {
    case "char": return key.value;
    case "shift": return "Shift";
    case "page": return page === 0 ? "ÀÉÑ" : "ABC";
    case "space": return "Space";
    case "delete": return "Delete";
    case "done": return "Done";
  }
}

/**
 * The keyboard's buttons in `root`, redrawn from the model on every change: the cursor's key is marked, and a pointer
 * presses a key like A does (`onPress` gets the key's row and column).
 */
export class NameKeyboardView {
  readonly #root: HTMLElement;
  readonly #keyboard: NameKeyboard;
  readonly #onPress: (row: number, column: number) => void;

  constructor(root: HTMLElement, keyboard: NameKeyboard, onPress: (row: number, column: number) => void) {
    this.#root = root;
    this.#keyboard = keyboard;
    this.#onPress = onPress;
  }

  render(): void {
    const { row: cursorRow, column: cursorColumn } = this.#keyboard.cursor;
    const rows = this.#keyboard.rows().map((keys, row) => {
      const line = document.createElement("div");
      line.className = row === this.#keyboard.rows().length - 1 ? "name-keyboard-row name-keyboard-controls" : "name-keyboard-row";
      line.append(...keys.map((key, column) => {
        const button = document.createElement("button");
        button.type = "button";
        // The pad moves the cursor; Tab skips the keys, which a keyboard user types directly.
        button.tabIndex = -1;
        button.className = `name-key name-key--${key.kind}`;
        button.textContent = nameKeyLabel(key, this.#keyboard.page);
        button.dataset.key = key.kind === "char" ? key.value : key.kind;
        const focused = row === cursorRow && column === cursorColumn;
        button.classList.toggle("is-focused", focused);
        if (key.kind === "shift") { button.setAttribute("aria-pressed", String(this.#keyboard.shift)); }
        if (focused) { button.setAttribute("aria-current", "true"); }
        // Pressing must not move focus off the name field.
        button.addEventListener("pointerdown", (event) => { event.preventDefault(); });
        button.addEventListener("click", () => { this.#onPress(row, column); });
        return button;
      }));
      return line;
    });
    this.#root.replaceChildren(...rows);
  }
}
