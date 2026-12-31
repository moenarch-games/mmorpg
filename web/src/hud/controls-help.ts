import type { Profile } from "@moritzbrantner/input-bindings";
import { actionBindingLabels } from "../input/binding-labels";
import type { GameAction } from "../input/game-controls";
import { requireElement } from "../page-shell";

/** One line of the controls list: the keys (or the touch control) and what they do. */
export type ControlLine = { keys: string[]; text: string };

/** Which world the list is for: the arena has no bags, quests, map or people to talk to. */
export type ControlsPlace = "world" | "arena" | "practice";

/** How long the card shown on entering stays when nobody closes it. */
const CARD_MS = 45_000;
const SEEN_KEY = "mmorpg.controls-seen.v1";

const PAD = /^Pad /;
/** What the ability keys do, and the combination the fresh rules are built round (`opens` in content/fight). */
const OPENING = "Abilities. The last blow of a chain or a charged attack makes the next one stronger";

/**
 * The controls a player needs first, with the keys the character's profile gives them; an unbound action has no line.
 * `fight`: the viewer plays by the fresh combat rules (`FreshFight`).
 */
export function keyboardLines(profile: Profile, place: ControlsPlace, fight: boolean): ControlLine[] {
  const keys = (action: GameAction) => actionBindingLabels(action, profile, fight).filter((label) => !PAD.test(label));
  const first = (...actions: GameAction[]) => actions.flatMap((action) => keys(action).slice(0, 1));
  const lines: ControlLine[] = [
    { keys: first("move.forward", "move.strafeLeft", "move.back", "move.strafeRight"), text: "Move" },
    { keys: ["Mouse"], text: "Look around, after a click on the world" },
    ...(fight ? [
      { keys: ["Left button"], text: "Attack; hold it for a chain of blows" },
      { keys: ["Right button"], text: "Hold to charge a heavy attack, let go to strike" },
      { keys: keys("move.roll"), text: "Dodge roll" },
      { keys: first("ability.slot1", "ability.slot2", "ability.slot3", "ability.slot4"), text: OPENING },
      { keys: keys("move.jump"), text: "Jump" },
      { keys: keys("combat.toggleWeapon"), text: "Draw or put away the weapon" },
    ] : [
      { keys: ["Click"], text: "Select what you point at" },
      { keys: keys("combat.toggleWeapon"), text: "Draw or put away the weapon" },
      { keys: keys("combat.swing"), text: "Attack with the drawn weapon" },
      { keys: first("ability.slot1", "ability.slot2", "ability.slot3"), text: "Abilities, in the order of the bar" },
      { keys: keys("move.jump"), text: "Jump" },
      { keys: keys("move.roll"), text: "Dodge roll" },
    ]),
  ];
  if (place === "world") {
    lines.push(
      { keys: keys("ui.talk"), text: "Talk, or open a door" },
      { keys: keys("ui.toggleBags"), text: "Bags" },
      { keys: keys("ui.toggleQuestLog"), text: "Quests" },
      { keys: keys("ui.toggleWorldMap"), text: "Map" },
    );
  }
  if (place === "practice") { lines.push({ keys: ["F9"], text: "Start the practice again" }); }
  lines.push({ keys: keys("ui.gameMenu"), text: "Free the mouse and open the game menu" });
  return lines.filter((line) => line.keys.length > 0);
}

/** The same for a phone, whose buttons are on the screen (`input/touch-controls.ts`). */
export const touchLines = (fight: boolean): ControlLine[] => [
  { keys: ["Left thumb"], text: "Hold and push to move" },
  { keys: ["Right side"], text: "Drag to look around" },
  ...(fight ? [
    { keys: ["Attack"], text: "Hold it for a chain of blows" },
    { keys: ["Charge"], text: "Hold to charge a heavy attack, let go to strike" },
    { keys: ["Round buttons"], text: OPENING },
  ] : [
    { keys: ["Draw"], text: "Draw the weapon; Attack appears above Target" },
    { keys: ["Target"], text: "Select the next target" },
    { keys: ["Round buttons"], text: "Abilities; ⇧ shows the next four" },
  ]),
  { keys: ["Menu"], text: "Settings, controls and the way out" },
];

/** What to do in the place just entered. */
const GOALS: Readonly<Record<ControlsPlace, { title: string; text: string }>> = {
  world: { title: "Greyhaven", text: "People with a ! over their heads have work for you." },
  practice: { title: "Practice arena", text: "Fight the training targets ahead of you. They break, and stand again after 30 seconds. Nothing is saved." },
  arena: { title: "Battle Royale", text: "Fight the other players. The last one standing wins." },
};

function drawLines(list: HTMLElement, lines: readonly ControlLine[]): void {
  list.replaceChildren(...lines.flatMap((line) => {
    const term = document.createElement("dt");
    term.append(...line.keys.map((key) => {
      const cap = document.createElement("kbd");
      cap.textContent = key;
      return cap;
    }));
    const text = document.createElement("dd");
    text.textContent = line.text;
    return [term, text];
  }));
}

/**
 * The controls list: in the game menu, and on a card beside the world when a player enters one. The card takes no
 * clicks but its button's, leaves by itself, and once closed by the player does not come back in this browser.
 */
export class ControlsHelp {
  readonly #card = requireElement<HTMLElement>("#entry-help");
  readonly #profile: () => Profile;
  readonly #storage: Storage | null;
  #timer = 0;
  /** Once per page: a practice started again does not bring it back. */
  #shown = false;

  constructor(profile: () => Profile, storage: Storage | null) {
    this.#profile = profile;
    this.#storage = storage;
    requireElement<HTMLButtonElement>("#entry-help-close").addEventListener("click", () => {
      this.hideCard();
      try { this.#storage?.setItem(SEEN_KEY, "true"); } catch { /* shows again on the next visit */ }
    });
  }

  /** Fills the game menu's list for `place`. */
  drawMenu(place: ControlsPlace, fight: boolean): void {
    drawLines(requireElement<HTMLElement>("#controls-list"), this.#lines(place, fight));
  }

  /** The card for a player who just entered `place`. */
  showCard(place: ControlsPlace, fight: boolean): void {
    if (this.#shown || this.#seen()) { return; }
    this.#shown = true;
    this.#card.dataset.place = place;
    const goal = GOALS[place];
    requireElement<HTMLElement>("#entry-help-title").textContent = goal.title;
    requireElement<HTMLElement>("#entry-help-goal").textContent = goal.text;
    // The card names what gets a player going; the game menu has the whole list.
    drawLines(requireElement<HTMLElement>("#entry-help-list"), this.#lines(place, fight).slice(0, 6));
    this.#card.hidden = false;
    this.#timer = window.setTimeout(() => this.hideCard(), CARD_MS);
  }

  hideCard(): void {
    window.clearTimeout(this.#timer);
    this.#card.hidden = true;
  }

  #lines(place: ControlsPlace, fight: boolean): readonly ControlLine[] {
    return document.documentElement.dataset.input === "touch" ? touchLines(fight) : keyboardLines(this.#profile(), place, fight);
  }

  #seen(): boolean {
    try {
      return this.#storage?.getItem(SEEN_KEY) === "true";
    } catch {
      return false;
    }
  }
}
