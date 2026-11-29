import { describe, expect, test } from "bun:test";
import { normalizeCharacterName } from "../src/character-selection";
import { NameKeyboard, nameKeyLabel } from "../src/name-keyboard";

/** Moves the cursor onto the key labelled `label` and presses it. */
function type(keyboard: NameKeyboard, text: string, label: string): ReturnType<NameKeyboard["press"]> {
  const rows = keyboard.rows();
  const row = rows.findIndex((keys) => keys.some((key) => nameKeyLabel(key, keyboard.page) === label));
  if (row < 0) { throw new Error(`No key ${label}`); }
  keyboard.point(row, rows[row]!.findIndex((key) => nameKeyLabel(key, keyboard.page) === label));
  return keyboard.press(text);
}

function typeAll(keyboard: NameKeyboard, labels: readonly string[]): string {
  let text = "";
  for (const label of labels) { text = type(keyboard, text, label).text; }
  return text;
}

describe("the on-screen name keyboard (#1331)", () => {
  test("types a capitalised name, a space and a second capitalised word", () => {
    const keyboard = new NameKeyboard();
    const text = typeAll(keyboard, ["A", "r", "i", "a", "Space", "S", "t", "o", "n", "e"]);
    expect(text).toBe("Aria Stone");
    expect(normalizeCharacterName(text)).toBe("Aria Stone");
  });

  test("delete removes the last character and capitals return at a word start", () => {
    const keyboard = new NameKeyboard();
    let text = typeAll(keyboard, ["E", "l"]);
    text = keyboard.delete(text).text;
    expect(text).toBe("E");
    expect(keyboard.shift).toBe(false);
    text = keyboard.delete(text).text;
    expect(text).toBe("");
    expect(keyboard.shift).toBe(true);
  });

  test("refuses what the name policy can never accept", () => {
    const keyboard = new NameKeyboard();
    expect(type(keyboard, "", "'").refused).toBe("A name starts with a letter.");
    expect(type(keyboard, "", "Space").refused).not.toBeNull();
    expect(type(keyboard, "Ab ", "Space").text).toBe("Ab ");
    const long = "A".repeat(24);
    expect(type(keyboard, long, "A").refused).toContain("24");
  });

  test("the accented page types letters the policy accepts, ß staying lowercase", () => {
    const keyboard = new NameKeyboard();
    let text = typeAll(keyboard, ["Z", "o", "ÀÉÑ"]);
    expect(keyboard.page).toBe(1);
    text = type(keyboard, text, "ë").text;
    text = type(keyboard, text, "ß").text;
    expect(text).toBe("Zoëß");
    expect(normalizeCharacterName(text)).toBe("Zoëß");
    expect(keyboard.rows().flat().some((key) => key.kind === "char" && key.value === "ß")).toBe(true);
  });

  test("the cursor wraps and keeps its column within a shorter row", () => {
    const keyboard = new NameKeyboard();
    keyboard.move(-1, 0);
    expect(keyboard.cursor).toEqual({ row: 0, column: 9 });
    keyboard.move(0, -1);
    // The controls row has five keys: the column stops at its last.
    expect(keyboard.cursor).toEqual({ row: 3, column: 4 });
    expect(keyboard.current().kind).toBe("done");
    expect(keyboard.press("Aria")).toEqual({ text: "Aria", done: true, refused: null });
    keyboard.move(0, 1);
    expect(keyboard.cursor.row).toBe(0);
  });
});
