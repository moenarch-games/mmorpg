import type { TrainingControl } from "../generated/mmorpg-wasm/mmorpg_wasm.js";
import type { ProjectionView } from "../replication";
import type { ContentCatalog } from "./catalog";
import {
  describeOpponent, describePartner, withOpponent, withoutOpponent,
  type SandboxBehaviour, type SandboxFight, type SandboxFightItems, type SandboxGear, type SandboxHost, type SandboxTemplate,
} from "./sandbox";

/**
 * What the panel's picker arms a fighter with under the fresh rules (#1908): the catalog items that have a fight weapon,
 * the shields and the ten shortcut kits (`sandboxFightItems()`). A fighter fights with what it has equipped, so the
 * picker chooses items; the fight carries them.
 */
export type SandboxWeapons = {
  items(): SandboxFightItems;
  /** The named skills a bot can fight with (#1906, `sandboxBotSkills()`), weakest first; none offers no bots. */
  skills?(): readonly string[];
};

/** The skill a bot fights with until another is picked. */
const DEFAULT_SKILL = "average";

/**
 * `fight` as the panel sets it: the items in the trainee's and its partner's hands are the fight's own (#1908) and
 * stay under either rules, so spawning, clearing or resetting never takes a picked weapon away; a fight by the earlier
 * rules has no bot (#1906), for the trainee or its partner, since only the fresh rules have them.
 */
export function fightToSet(fight: SandboxFight): SandboxFight {
  if (fight.fresh) { return fight; }
  const { bot: _bot, authored: _authored, partner, ...rest } = fight;
  if (!partner) { return { ...rest, partner }; }
  const { skill: _skill, ...plain } = partner;
  return { ...rest, partner: plain };
}

/** `fight` with shortcut kit `kit`'s items in the trainee's hands (#1908): its main-hand item, and its shield or an empty off hand. */
export function withKit(fight: SandboxFight, kit: { mainHand: number; offHand: number }): SandboxFight {
  return { ...fight, mainHand: kit.mainHand, offHand: kit.offHand };
}

/**
 * `fight` with `hand` holding catalog item `item`; "" keeps what the trainee entered with, "0" empties the selected hand. A
 * main-hand item that takes both hands (`bothHands` lists them) leaves no hand for a named off-hand item, which is let go.
 */
export function withHand(fight: SandboxFight, hand: "mainHand" | "offHand", item: string, bothHands: readonly number[] = []): SandboxFight {
  const { [hand]: _held, ...rest } = fight;
  const next: SandboxFight = item === "" ? rest : { ...rest, [hand]: Number(item) };
  if (next.mainHand !== undefined && bothHands.includes(next.mainHand) && next.offHand) {
    const { offHand: _off, ...alone } = next;
    return alone;
  }
  return next;
}

/** Use catalog gear and a real opponent so changing hands or resetting uses the normal sandbox path. */
export function swordDuel(items: SandboxFightItems, templates: readonly SandboxTemplate[]): SandboxFight {
  const kit = items.kits.find(entry => entry.weapon === "sword" && entry.offHand !== 0);
  const wolf = templates.find(entry => entry.name === "Timber Wolf");
  if (!kit || !wolf) throw Error("The sword and buckler or Timber Wolf is missing");
  return withKit({ fresh: true, authored: true, partner: null,
    opponents: [{ template: wolf.id, level: wolf.levels[0], count: 1, distance: 300, bearing: 0 }] }, kit);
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
  /**
   * The items the viewer's fighter fights with under the fresh rules (#1908): a catalog weapon that has fight moves, and
   * a shield or none beside it. Picking one sets the fight, which starts it again with the item equipped.
   */
  readonly #authored = node("input", { type: "checkbox", name: "authored" });
  readonly #weapon = node("select", { name: "weapon", disabled: true });
  readonly #shield = node("select", { name: "shield", disabled: true });
  readonly #template = node("select", { name: "template" });
  readonly #level = number("level", 3, 1, 60);
  readonly #count = number("count", 1, 1, 8);
  readonly #distance = number("distance", 8, 1, 30, 0.5);
  readonly #bearing = number("bearing", 0, -180, 180, 5);
  readonly #partnerClass = node("select", { name: "class" });
  readonly #partnerLevel = number("partner-level", 6, 1, 10);
  readonly #partnerGear = node("select", { name: "gear" });
  /** A catalog main-hand item replacing the partner's gear weapon (#1839), and an off-hand one or none (#1908); empty keeps the gear's. */
  readonly #partnerMainHand = node("select", { name: "main-hand" });
  readonly #partnerOffHand = node("select", { name: "off-hand" });
  /** The skill a sparring partner fights with under the fresh rules (#1906). */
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
   * gives the items a fighter can be armed with for the picker (#1908); without it the picker stays empty.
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
      // The fight starts again with the same items in hand (#1908).
      button("Sword vs wolf", () => {
        if (!this.fight) return;
        this.#sticks.checked = false;
        this.#setFight(swordDuel(this.fight.items(), this.templates()));
      }),
      button("Reset fight", () => this.#setFight(this.#requireHost().state().fight)),
      button("Clear all", () => this.#setFight({ ...this.#requireHost().state().fight, opponents: [], partner: null })),
      button("Refill", () => { this.send("refill-resource"); this.send("reset-cooldowns"); }),
      button("Leave sandbox", () => this.send("leave-sandbox")),
      label("Stick figures", this.#sticks),
      // What a stick figure draws (#1839): which parts are the zone's geometry and which are only presentation.
      node("p", { className: "sandbox-legend" },
        "Stick figures: solid capsules are the zone's hurt volumes; the gold rod is the zone's strike trace. ",
        "Grey boxes are only the bounds of the items the full model carries, where it carries them: not hit geometry. ",
        "Under the new rules the same joints drive the dressed character and the stick figure. The weapon follows its strike line."),
      label("Hit marks", this.#hits),
      label("New fighting rules", this.#fresh),
      label("Original sword and wolf animations", this.#authored),
      // A fighter fights with what it has equipped (#1908): the picker equips catalog items for the fight.
      label("Weapon", this.#weapon),
      label("Shield", this.#shield),
      // Two bots to watch (#1906): a bot plays the viewer's fighter against a sparring partner or the creatures.
      label("A bot plays my fighter", this.#bot),
      label("Its skill", this.#botSkill),
      // The fresh rules' controls (#1896, #1904): what the keys do while the box is ticked.
      node("p", { className: "sandbox-legend" },
        "New rules: left mouse is the weapon's chain (hold to keep chaining), right mouse charges, Shift rolls, Space jumps ",
        "and R F E Q are the class abilities. You fight with the items you have equipped: the pickers above, or 1–9 and 0, ",
        "equip a weapon and start the fight again; hands without a weapon that has moves cannot attack. Nothing is ",
        "selected; hold a placed ability's key to show its ring, release to cast, right mouse calls it off. Warden, Ranger ",
        "and Arcanist have kits so far."));
    this.#authored.addEventListener("change", () => this.#act(() =>
      this.#setFight({ ...this.#requireHost().state().fight, authored: this.#authored.checked })));
    this.#fresh.addEventListener("change", () => this.#act(() => this.#setFight({ ...this.#requireHost().state().fight, fresh: this.#fresh.checked })));
    const setBot = () => this.#act(() => {
      const { bot: _, ...fight } = this.#requireHost().state().fight;
      this.#setFight(this.#bot.checked ? { ...fight, bot: this.#botSkill.value || DEFAULT_SKILL } : fight);
    });
    this.#bot.addEventListener("change", setBot);
    this.#botSkill.addEventListener("change", () => { if (this.#bot.checked) { setBot(); } });
    for (const [select, hand] of [[this.#weapon, "mainHand"], [this.#shield, "offHand"]] as const) {
      select.addEventListener("change", () => {
        const bothHands = (this.fight?.items().weapons ?? []).filter((item) => item.bothHands).map((item) => item.id);
        this.#act(() => this.#setFight(withHand(this.#requireHost().state().fight, hand, select.value, bothHands)));
        // The keys go back to the fight.
        select.blur();
      });
    }
    section("Spawn creatures",
      label("Creature", this.#template), label("Level", this.#level), label("Count", this.#count),
      label("Distance (m)", this.#distance), label("Bearing (° right)", this.#bearing),
      button("Spawn", () => this.#spawn()));
    for (const gear of GEARS) { this.#partnerGear.append(node("option", { value: gear }, gear)); }
    for (const behaviour of BEHAVIOURS) { this.#behaviour.append(node("option", { value: behaviour }, behaviour)); }
    section("Sparring partner",
      label("Class", this.#partnerClass), label("Level", this.#partnerLevel), label("Gear", this.#partnerGear),
      label("Main hand", this.#partnerMainHand), label("Off hand", this.#partnerOffHand),
      // Under the new rules a sparring partner fights with the items in its hands, through the bot brain (#1906), at this skill.
      label("Skill (new rules)", this.#partnerSkill),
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

  /**
   * Arms the viewer's fighter with shortcut kit `kit` (#1908, `sandboxFightItems().kits`): its plain weapon and, where
   * the kit has one, its shield, equipped as the fight starts again. Nothing outside a fresh fight or for a kit that
   * does not exist: the fight's number keys call this.
   */
  arm(kit: number): void {
    const items = this.fight?.items().kits[kit];
    if (!items || !this.#host || this.#host.state().fight.fresh !== true) { return; }
    this.#act(() => this.#setFight(withKit(this.#requireHost().state().fight, items)));
  }

  /** Whether stick-figure mode is on (#1783): only inside the sandbox. */
  get stickFigures(): boolean {
    return !this.#root.hidden && this.#sticks.checked;
  }

  /**
   * Shows the panel while `projection` stands in a page-hosted sandbox (`sandboxZone`), else hides it. With `offerFresh`
   * (the player's own world, not a review scenario) the first fight of a visit plays by the fresh fighting rules (#1896).
   */
  update(projection: ProjectionView | null, host: SandboxHost | null, sandboxZone: number, catalog: ContentCatalog | null, offerFresh = false): void {
    const shown = projection !== null && host !== null && projection.zoneId === sandboxZone;
    this.#root.hidden = !shown;
    this.#host = shown ? host : null;
    if (!shown) {
      this.#freshOffered = false;
      return;
    }
    if (catalog && catalog !== this.#catalog) {
      this.#catalog = catalog;
      this.#partnerClass.replaceChildren(...[...catalog.classes.values()].map((record) => node("option", { value: record.name }, record.name)));
      const held = (slot: string) => [...catalog.items.values()].filter((item) => item.slot === slot)
        .map((item) => node("option", { value: String(item.id) }, item.name));
      this.#partnerMainHand.replaceChildren(node("option", { value: "" }, "gear's own"), node("option", { value: "0" }, "nothing"), ...held("mainHand"));
      this.#partnerOffHand.replaceChildren(node("option", { value: "" }, "gear's own"), node("option", { value: "0" }, "nothing"), ...held("offHand"));
    }
    this.#fillTemplates(this.templates);
    let state = host.state();
    // The first fight of a visit plays by the fresh rules; the box turns them off.
    if (!this.#freshOffered) {
      this.#freshOffered = true;
      this.#sticks.checked = !offerFresh && !state.fight.fresh;
      if (offerFresh && !state.fight.fresh) {
        host.setFight({ ...state.fight, fresh: true });
        state = host.state();
      }
    }
    this.#fresh.checked = state.fight.fresh === true;
    this.#authored.disabled = !this.#fresh.checked;
    this.#authored.checked = state.fight.authored === true;
    this.#showWeapon(state.fight);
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
        ...(this.#partnerOffHand.value ? { offHand: Number(this.#partnerOffHand.value) } : {}),
        // Only a fight by the new rules has a bot's skill; `#setFight` drops it from any other.
        ...(this.#partnerSkill.value ? { skill: this.#partnerSkill.value } : {}),
        behaviour: this.#behaviour.value as SandboxBehaviour,
        distance: Math.round(Number(this.#partnerDistance.value) * 100), bearing: Number(this.#partnerBearing.value),
      },
    });
  }

  /**
   * The bots' controls (#1906): the partner's skill and the viewer's own bot, on only in a fight by the fresh rules, the
   * box and its skill as the zone's fight has them.
   */
  #showBots(fight: SandboxFight): void {
    const skills = this.fight?.skills?.() ?? [];
    const title = (name: string) => `${name.charAt(0).toUpperCase()}${name.slice(1)}`;
    if (this.#botSkill.options.length !== skills.length) {
      for (const select of [this.#botSkill, this.#partnerSkill]) {
        select.replaceChildren(...skills.map((skill) => node("option", { value: skill }, title(skill))));
        select.value = skills.includes(DEFAULT_SKILL) ? DEFAULT_SKILL : skills[0] ?? "";
      }
    }
    const fresh = fight.fresh === true && skills.length > 0;
    for (const control of [this.#bot, this.#botSkill, this.#partnerSkill]) { control.disabled = !fresh; }
    this.#bot.checked = fresh && fight.bot !== undefined;
    if (typeof fight.bot === "string" && document.activeElement !== this.#botSkill) { this.#botSkill.value = fight.bot; }
  }

  /**
   * The pickers (#1908): every catalog item that has a fight weapon, with the key of the shortcut kit it is the weapon
   * of, and the shields; each shows what the fight names for that hand, "as I entered" when it names nothing. Off outside
   * the fresh rules. The shield picker is off beside a weapon that takes none.
   */
  #showWeapon(fight: SandboxFight): void {
    const items = this.fight?.items();
    if (items && this.#weapon.options.length !== items.weapons.length + 1) {
      // A kit's key: 1–9, then 0 for the tenth. A weapon in two kits (the sword, with a shield and without) shows both.
      const keys = (id: number) => items.kits.flatMap((kit, index) => (kit.mainHand === id && index < 10 ? [String((index + 1) % 10)] : []));
      this.#weapon.replaceChildren(node("option", { value: "" }, "as I entered"), node("option", { value: "0" }, "Fists"), ...items.weapons.map((item) => {
        const shortcut = keys(item.id);
        return node("option", { value: String(item.id) }, `${item.name} (${item.weapon})${shortcut.length > 0 ? ` · ${shortcut.join(", ")}` : ""}`);
      }));
      this.#shield.replaceChildren(node("option", { value: "" }, "as I entered"), node("option", { value: "0" }, "none"),
        ...items.shields.map((item) => node("option", { value: String(item.id) }, item.name)));
    }
    const fresh = fight.fresh === true && items !== undefined;
    this.#weapon.disabled = !fresh;
    const held = items?.weapons.find((item) => item.id === fight.mainHand);
    this.#shield.disabled = !fresh || fight.mainHand === 0 || (held !== undefined && !held.takesShield);
    if (document.activeElement !== this.#weapon) { this.#weapon.value = fight.mainHand === undefined ? "" : String(fight.mainHand); }
    if (document.activeElement !== this.#shield) { this.#shield.value = fight.offHand === undefined ? "" : String(fight.offHand); }
  }

  /**
   * Sets the fight, which starts it again. The items in the fighters' hands are the fight's own (#1908), so spawning,
   * clearing or resetting never takes a picked weapon away; a fight by the earlier rules has no bot or bot skill (#1906).
   */
  #setFight(fight: SandboxFight): void {
    this.#requireHost().setFight(fightToSet(fight));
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
