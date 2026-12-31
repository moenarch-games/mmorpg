import { expect, test } from "bun:test";
import { pageTitle } from "../src/front-end";
import { keyboardLines } from "../src/hud/controls-help";
import { cameFrom } from "../src/page-shell";
import { defaultBindingProfile } from "../src/settings/binding-profiles";

const lines = (place: "world" | "arena" | "practice") =>
  Object.fromEntries(keyboardLines(defaultBindingProfile("test"), place, false).map((line) => [line.text, line.keys]));

test("the controls list names the keys the profile gives each action", () => {
  const practice = lines("practice");
  expect(practice["Move"]).toEqual(["W", "A", "S", "D"]);
  expect(practice["Attack with the drawn weapon"]).toEqual(["Q"]);
  expect(practice["Draw or put away the weapon"]).toEqual(["H"]);
  expect(practice["Free the mouse and open the game menu"]).toEqual(["Escape"]);
  expect(Object.values(practice).flat().some((key) => key.startsWith("Pad"))).toBe(false);
});

test("a fighter's list names the mouse buttons and its own keys first", () => {
  const world = keyboardLines(defaultBindingProfile("test"), "world", true);
  const named = (text: string) => world.find((line) => line.text.startsWith(text))?.keys;
  expect(named("Attack")).toEqual(["Left button"]);
  expect(named("Hold to charge")).toEqual(["Right button"]);
  expect(named("Abilities")).toEqual(["R", "F", "E", "Q"]);
  expect(named("Dodge roll")).toEqual(["Shift"]);
  expect(named("Talk")).toEqual(["G"]);
  expect(world.some((line) => line.text.startsWith("Select"))).toBe(false);
});

test("each place lists only what works there", () => {
  expect(lines("practice")["Bags"]).toBeUndefined();
  expect(lines("practice")["Start the practice again"]).toEqual(["F9"]);
  expect(lines("arena")["Start the practice again"]).toBeUndefined();
  expect(lines("world")["Bags"]).toEqual(["B"]);
});

test("the way back leads only to another page of the same site", () => {
  const here = new URL("https://games.example/mmorpg/?activity=battle-royale");
  expect(cameFrom("https://games.example/fantasy-arena/", here, "/mmorpg/")).toBe("https://games.example/fantasy-arena/");
  expect(cameFrom("https://games.example/mmorpg/", here, "/mmorpg/")).toBeNull();
  expect(cameFrom("https://search.example/", here, "/mmorpg/")).toBeNull();
  expect(cameFrom("", here, "/mmorpg/")).toBeNull();
});

test("the tab names the mode the visitor is in", () => {
  expect(pageTitle("battle-royale", null)).toBe("Pick your loadout · Battle Royale");
  expect(pageTitle("world", null)).toBe("Choose your character · Greyhaven MMORPG");
  expect(pageTitle("world", "practice")).toBe("Practice arena · Battle Royale");
});
