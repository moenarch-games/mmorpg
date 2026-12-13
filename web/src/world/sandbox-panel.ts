import type { FightWeapon, TrainingControl } from "../generated/mmorpg-wasm/mmorpg_wasm.js";
import type { ProjectionView } from "../replication";
import type { ContentCatalog } from "./catalog";
import {
  describeOpponent, describePartner, withOpponent, withoutOpponent,
  type FightView, type SandboxBehaviour, type SandboxFight, type SandboxGear, type SandboxHost, type SandboxTemplate,
} from "./sandbox";

/** The fresh rules' fight weapons for the panel's picker (#1904): their names in index order, and how one is taken in hand. */
export type SandboxWeapons = {
  weapons(): readonly FightWeapon[]; equip(weapon: number): void;
  /** The named skills a bot can fight with (#1906, `sandboxBotSkills()`), weakest first; none offers no bots. */
  skills?(): readonly string[];
};

/** The skill a bot fights with until another is picked. */
const DEFAULT_SKILL = "average";

/**
 * `fight` as the panel sets it: one by the fresh rules names the weapon in hand (`held`, else the one it named), so
 * setting it never takes the picked weapon away; one by the earlier rules names no fight weapon and no bot (#1906),
 * for the trainee or its partner, since only the fresh rules have them.
 */
export function fightToSet(fight: SandboxFight, held: string | undefined): SandboxFight {
  const { weapon: named, bot, partner, ...rest } = fight;
  if (fight.fresh) {
    const weapon = held ?? named;
    return { ...rest, partner, ...(weapon ? { weapon } : {}), ...(bot === undefined ? {} : { bot }) };
  }
  if (!partner) { return { ...rest, partner }; }
  const { weapon: _weapon, skill: _skill, ...plain } = partner;
  return { ...rest, partner: plain };
}

const GEARS: readonly SandboxGear[] = ["standard", "starter", "none"];
const BEHAVIOURS: readonly SandboxBehaviour[] = ["spar", "idle"];

function node<K extends keyof HTMLElementTagNameMap>(tag: K, props: Partial<HTMLElementTagNameMap[K]> = {}, ...children: (Node | string)[]):
  HTMLElementTagNameMap[K] {
  const made = Object.assign(document.createElement(tag), props);
  made.append(...children);
  return made;
}

function number(name: string, value: number, min: number, max: number, step = 1): HTMLInputElement {
  return node("input", { type: "number", name, value: String(value), min: String(min), max: String(max), step: String(step) });
}

/**
 * The combat sandbox's spawn panel (#1783), shown while the viewer stands in a page-hosted sandbox: spawn creature groups
 * (template, level, count, distance and bearing from the start), set a sparring partner, reset the same fight, clear it,
 * refill, leave, and draw every unit as a stick figure (on by default). The page only edits the fight; the local host
 * builds it and the zone runs it.
 */
export class SandboxPanel {
  readonly #root = node("aside", { className: "training-panel sandbox-panel", hidden: true });
  readonly #fightList = node("ul", { className: "sandbox-fight" });
  readonly #status = node("p", { className: "sandbox-status" });
  readonly #sticks = node("input", { type: "checkbox", checked: true });
  readonly #hits = node("input", { type: "checkbox", checked: true });
  /** Whether the fight plays by the fresh fighting rules (#1896). */
  readonly #fresh = node("input", { type: "checkbox" });
  /** The fresh rules are offered on once per visit, so the first fight is the new one. */
  #freshOffered = false;
  /** The fight weapon in hand under the fresh rules (#1904): picking one takes it in hand; the zone says which it is. */
  readonly #weapon = node("select", { name: "weapon", disabled: true });
  /** The viewer's fight as the zone gave it this frame; null outside the fresh rules. */
  #view: FightView | null = null;
  readonly #template = node("select", { name: "template" });
  readonly #level = number("level", 3, 1, 60);
  readonly #count = number("count", 1, 1, 8);
  readonly #distance = number("distance", 8, 1, 30, 0.5);
  readonly #bearing = number("bearing", 0, -180, 180, 5);
  readonly #partnerClass = node("select", { name: "class" });
  readonly #partnerLevel = number("partner-level", 6, 1, 10);
  readonly #partnerGear = node("select", { name: "gear" });
  /** A catalog main-hand item replacing the partner's gear weapon (#1839); empty keeps it. */
  readonly #partnerMainHand = node("select", { name: "main-hand" });
  /** The fight weapon and skill a sparring partner fights with under the fresh rules (#1906); empty keeps its own weapon. */
  readonly #partnerWeapon = node("select", { name: "partner-weapon" });
  readonly #partnerSkill = node("select", { name: "partner-skill" });
  /** Whether a bot plays the viewer's own fighter under the fresh rules (#1906), and how well. */
  readonly #bot = node("input", { type: "checkbox", name: "bot" });
  readonly #botSkill = node("select", { name: "bot-skill" });
  readonly #behaviour = node("select", { name: "behaviour" });
  readonly #partnerDistance = number("partner-distance", 5, 1, 30, 0.5);
  readonly #partnerBearing = number("partner-bearing", 0, -180, 180, 5);
  #templates = new Map<number, SandboxTemplate>();
  #catalog: ContentCatalog | null = null;
  #host: SandboxHost | null = null;
  #shownFight = "";

  /**
   * `beforeAction` runs before each of its actions: it ends a playback (#1784), so they act on the live fight. `fight`
   * gives the fresh rules' weapons for the picker (#1904); without it the picker stays empty.
   */
  constructor(parent: HTMLElement, private readonly templates: () => readonly SandboxTemplate[], private readonly send: (control: TrainingControl) => void,
    private readonly beforeAction: () => void = () => {}, private readonly fight: SandboxWeapons | null = null) {
    this.#root.setAttribute("aria-label", "Combat sandbox");
    const section = (name: string, ...children: HTMLElement[]) => {
      const details = node("details", { open: true }, node("summary", {}, name), ...children);
      this.#root.append(details);
    };
    const label = (text: string, input: HTMLElement) => node("label", {}, `${text} `, input);
    const button = (text: string, action: () => void) => {
      const made = node("button", { type: "button" }, text);
      made.addEventListener("click", () => this.#act(action));
      return made;
    };
    this.#root.append(node("h3", {}, "Combat sandbox"), this.#status);
    section("Fight", this.#fightList,
      // The fight starts again with the weapon in hand (#1904).
      button("Reset fight", () => this.#setFight(this.#requireHost().state().fight)),
      button("Clear all", () => this.#setFight({ ...this.#requireHost().state().fight, opponents: [], partner: null })),
      button("Refill", () => { this.send("refill-resource"); this.send("reset-cooldowns"); }),
      button("Leave sandbox", () => this.send("leave-sandbox")),
      label("Stick figures", this.#sticks),
      // What a stick figure draws (#1839): which parts are the zone's geometry and which are only presentation.
      node("p", { className: "sandbox-legend" },
        "Stick figures: solid capsules are the zone's hurt volumes; the gold rod is the zone's strike trace. ",
        "Grey boxes are only the bounds of the items the full model carries, where it carries them: not hit geometry. ",
        "A fighter under the new rules is always drawn as the zone's own skeleton, its weapon on the line it strikes with."),
      label("Hit marks", this.#hits),
      label("New fighting rules", this.#fresh),
      label("Weapon", this.#weapon),
      // Two bots to watch (#1906): a bot plays the viewer's fighter against a sparring partner or the creatures.
      label("A bot plays my fighter", this.#bot),
      label("Its skill", this.#botSkill),
      // The fresh rules' controls (#1896, #1904): what the keys do while the box is ticked.
      node("p", { className: "sandbox-legend" },
        "New rules: left mouse is the weapon's chain (hold to keep chaining), right mouse charges, Shift rolls, Space jumps, ",
        "R F E Q are the class abilities and 1–7 change weapon. Nothing is selected; hold a placed ability's key to show ",
        "its ring, release to cast, right mouse calls it off. Warden, Ranger and Arcanist have kits so far."));
    this.#fresh.addEventListener("change", () => this.#act(() => this.#setFight({ ...this.#requireHost().state().fight, fresh: this.#fresh.checked })));
    const setBot = () => this.#act(() => {
      const { bot: _, ...fight } = this.#requireHost().state().fight;
      this.#setFight(this.#bot.checked ? { ...fight, bot: this.#botSkill.value || DEFAULT_SKILL } : fight);
    });
    this.#bot.addEventListener("change", setBot);
    this.#botSkill.addEventListener("change", () => { if (this.#bot.checked) { setBot(); } });
    this.#weapon.addEventListener("change", () => {
      this.#act(() => this.fight?.equip(Number(this.#weapon.value)));
      // The keys go back to the fight.
      this.#weapon.blur();
    });
    section("Spawn creatures",
      label("Creature", this.#template), label("Level", this.#level), label("Count", this.#count),
      label("Distance (m)", this.#distance), label("Bearing (° right)", this.#bearing),
      button("Spawn", () => this.#spawn()));
    for (const gear of GEARS) { this.#partnerGear.append(node("option", { value: gear }, gear)); }
    for (const behaviour of BEHAVIOURS) { this.#behaviour.append(node("option", { value: behaviour }, behaviour)); }
    section("Sparring partner",
      label("Class", this.#partnerClass), label("Level", this.#partnerLevel), label("Gear", this.#partnerGear),
      label("Main hand", this.#partnerMainHand),
      // Under the new rules a sparring partner fights through the bot brain (#1906), with this weapon and skill.
      label("Fight weapon (new rules)", this.#partnerWeapon), label("Skill (new rules)", this.#partnerSkill),
      label("Behaviour", this.#behaviour), label("Distance (m)", this.#partnerDistance), label("Bearing (° right)", this.#partnerBearing),
      button("Set partner", () => this.#setPartner()),
      button("Remove partner", () => this.#setFight({ ...this.#requireHost().state().fight, partner: null })));
    this.#template.addEventListener("change", () => {
      const levels = this.#templates.get(Number(this.#template.value))?.levels;
      if (levels) { this.#level.value = String(Math.min(Math.max(Number(this.#level.value), levels[0]), levels[1])); }
    });
    parent.append(this.#root);
  }

  /** Whether every landed blow's contact stays marked on its target (#1817): only inside the sandbox. */
  get hitMarks(): boolean {
    return !this.#root.hidden && this.#hits.checked;
  }

  /** Whether stick-figure mode is on (#1783): only inside the sandbox. */
  get stickFigures(): boolean {
    return !this.#root.hidden && this.#sticks.checked;
  }

  /**
   * Shows the panel while `projection` stands in a page-hosted sandbox (`sandboxZone`), else hides it. With `offerFresh`
   * (the player's own world, not a review scenario) the first fight of a visit plays by the fresh fighting rules (#1896).
   * `view` is the viewer's fight under them as the zone gave it this frame (null otherwise): the picker shows its weapon.
   */
  update(projection: ProjectionView | null, host: SandboxHost | null, sandboxZone: number, catalog: ContentCatalog | null, offerFresh = false,
    view: FightView | null = null): void {
    const shown = projection !== null && host !== null && projection.zoneId === sandboxZone;
    this.#root.hidden = !shown;
    this.#host = shown ? host : null;
    this.#view = shown ? view : null;
    if (!shown) {
      this.#freshOffered = false;
      return;
    }
    this.#showWeapon();
    if (catalog && catalog !== this.#catalog) {
      this.#catalog = catalog;
      this.#partnerClass.replaceChildren(...[...catalog.classes.values()].map((record) => node("option", { value: record.name }, record.name)));
      const weapons = [...catalog.items.values()].filter((item) => item.slot === "mainHand");
      this.#partnerMainHand.replaceChildren(node("option", { value: "" }, "gear's own"),
        ...weapons.map((item) => node("option", { value: String(item.id) }, item.name)));
    }
    this.#fillTemplates(this.templates);
    let state = host.state();
    // The first fight of a visit plays by the fresh rules; the box turns them off.
    if (!this.#freshOffered) {
      this.#freshOffered = true;
      if (offerFresh && !state.fight.fresh) {
        host.setFight({ ...state.fight, fresh: true });
        state = host.state();
      }
    }
    this.#fresh.checked = state.fight.fresh === true;
    this.#showBots(state.fight);
    const key = JSON.stringify(state.fight);
    if (key !== this.#shownFight) {
      this.#shownFight = key;
      this.#showFight(state.fight);
      this.#status.textContent = `Seed ${state.seed}. Nothing here grants experience, loot or quest progress.`;
    }
  }

  #fillTemplates(templates: () => readonly SandboxTemplate[]): void {
    if (this.#templates.size > 0) { return; }
    const sorted = [...templates()].sort((left, right) => left.name.localeCompare(right.name));
    this.#templates = new Map(sorted.map((template) => [template.id, template]));
    this.#template.replaceChildren(...sorted.map((template) =>
      node("option", { value: String(template.id) }, `${template.name} (${template.levels[0]}–${template.levels[1]})`)));
    const boar = sorted.find((template) => template.name === "Young Boar");
    if (boar) { this.#template.value = String(boar.id); }
  }

  #showFight(fight: SandboxFight): void {
    const rows = fight.opponents.map((opponent, index) => {
      const remove = node("button", { type: "button", title: "Remove this group" }, "×");
      remove.addEventListener("click", () => this.#act(() => this.#setFight(withoutOpponent(this.#requireHost().state().fight, index))));
      return node("li", {}, describeOpponent(opponent, this.#templates), remove);
    });
    if (fight.partner) {
      const names = new Map([...(this.#catalog?.items.values() ?? [])].map((item) => [item.id, item.name]));
      rows.push(node("li", {}, describePartner(fight.partner, names)));
    }
    if (rows.length === 0) { rows.push(node("li", {}, "Nobody yet: spawn creatures or set a partner.")); }
    this.#fightList.replaceChildren(...rows);
  }

  #spawn(): void {
    const fight = withOpponent(this.#requireHost().state().fight, {
      template: Number(this.#template.value), level: Number(this.#level.value), count: Number(this.#count.value),
      distance: Math.round(Number(this.#distance.value) * 100), bearing: Number(this.#bearing.value),
    });
    if (typeof fight === "string") { throw new Error(fight); }
    this.#setFight(fight);
  }

  #setPartner(): void {
    this.#setFight({
      ...this.#requireHost().state().fight,
      partner: {
        className: this.#partnerClass.value || "warden", level: Number(this.#partnerLevel.value),
        gear: this.#partnerGear.value as SandboxGear,
        ...(this.#partnerMainHand.value ? { mainHand: Number(this.#partnerMainHand.value) } : {}),
        // Only a fight by the new rules names them; `#setFight` drops them from any other.
        ...(this.#partnerWeapon.value ? { weapon: this.#partnerWeapon.value } : {}),
        ...(this.#partnerSkill.value ? { skill: this.#partnerSkill.value } : {}),
        behaviour: this.#behaviour.value as SandboxBehaviour,
        distance: Math.round(Number(this.#partnerDistance.value) * 100), bearing: Number(this.#partnerBearing.value),
      },
    });
  }

  /**
   * The bots' controls (#1906): the partner's fight weapon and skill and the viewer's own bot, on only in a fight by
   * the fresh rules, the box and its skill as the zone's fight has them.
   */
  #showBots(fight: SandboxFight): void {
    const skills = this.fight?.skills?.() ?? [];
    const weapons = this.fight?.weapons() ?? [];
    const title = (name: string) => `${name.charAt(0).toUpperCase()}${name.slice(1)}`;
    if (this.#botSkill.options.length !== skills.length) {
      for (const select of [this.#botSkill, this.#partnerSkill]) {
        select.replaceChildren(...skills.map((skill) => node("option", { value: skill }, title(skill))));
        select.value = skills.includes(DEFAULT_SKILL) ? DEFAULT_SKILL : skills[0] ?? "";
      }
    }
    if (this.#partnerWeapon.options.length !== weapons.length + 1) {
      this.#partnerWeapon.replaceChildren(node("option", { value: "" }, "its own"),
        ...weapons.map((weapon) => node("option", { value: weapon.name }, title(weapon.name))));
    }
    const fresh = fight.fresh === true && skills.length > 0;
    for (const control of [this.#bot, this.#botSkill, this.#partnerWeapon, this.#partnerSkill]) { control.disabled = !fresh; }
    this.#bot.checked = fresh && fight.bot !== undefined;
    if (typeof fight.bot === "string" && document.activeElement !== this.#botSkill) { this.#botSkill.value = fight.bot; }
  }

  /** The picker: the fight weapons by name, the one the zone says is in hand chosen; off outside the fresh rules. */
  #showWeapon(): void {
    const weapons = this.fight?.weapons() ?? [];
    if (this.#weapon.options.length !== weapons.length) {
      this.#weapon.replaceChildren(...weapons.map((weapon, index) =>
        node("option", { value: String(index) }, `${index + 1} · ${weapon.name.charAt(0).toUpperCase()}${weapon.name.slice(1)}`)));
    }
    this.#weapon.disabled = this.#view === null;
    if (this.#view && document.activeElement !== this.#weapon) { this.#weapon.value = String(this.#view.weapon); }
  }

  /**
   * Sets the fight, which starts it again. A fight by the fresh rules names the weapon in hand (#1904), so spawning,
   * clearing or resetting never takes the picked weapon away; one by the earlier rules names none, and has no bot, bot
   * weapon or bot skill either (#1906).
   */
  #setFight(fight: SandboxFight): void {
    this.#requireHost().setFight(fightToSet(fight, this.#view ? this.fight?.weapons()[this.#view.weapon]?.name : undefined));
    this.#shownFight = "";
  }

  #act(action: () => void): void {
    try {
      this.beforeAction();
      action();
    } catch (error) {
      this.#status.textContent = error instanceof Error ? error.message : String(error);
      this.#shownFight = JSON.stringify(this.#host?.state().fight ?? null);
    }
  }

  #requireHost(): SandboxHost {
    if (!this.#host) { throw new Error("The sandbox is not open."); }
    return this.#host;
  }
}
