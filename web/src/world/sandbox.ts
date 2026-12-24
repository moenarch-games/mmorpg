/**
 * The combat sandbox (#1783, Atlas 5.6.i1783): a private walled floor a trainee enters alone from the Outpost training
 * yard, to spawn any creature, or a sparring partner, and fight it. The fight is data (`mmorpg_local_host::sandbox::Fight`
 * and the world seed): the page only edits it; the local host builds and runs it in the shared zone simulation.
 */

/** One group of opponents: `count` creatures of `template` at `level`, `distance` cm from the start, `bearing` degrees to its right. */
export type SandboxOpponent = { template: number; level: number; count: number; distance: number; bearing: number };
export type SandboxGear = "starter" | "standard" | "none";
export type SandboxBehaviour = "idle" | "spar";
/**
 * How well a bot fights under the fresh rules (#1906): one of `sandboxBotSkills()` (novice, average, expert), or its own
 * values: milliseconds before it sees, tenths of a degree its aim wanders, the percent of blows it rolls out of,
 * milliseconds between decisions and the percent of times it picks the right ability.
 */
export type SandboxBotSkill = string | { reactMs: number; aimTenths: number; dodgePercent: number; thinkMs: number; witsPercent: number };
/**
 * A second player built like an Action Lab character, standing idle or sparring; `mainHand` a catalog item replacing its
 * gear's weapon (#1839) and `offHand` one replacing its off-hand item, 0 to empty either hand (#1908), absent keeping
 * the gear's. A main hand that takes both hands empties the off hand. Under the fresh rules the items in its hands are
 * what it fights with, and a sparring partner fights through the bot brain (#1906) at `skill` (absent average).
 */
export type SandboxPartner = {
  className: string; level: number; gear: SandboxGear; mainHand?: number; offHand?: number; skill?: SandboxBotSkill;
  behaviour: SandboxBehaviour; distance: number; bearing: number;
};
/**
 * `fresh` plays the fight by the fresh fighting rules (#1896); absent keeps the rules the world plays by. `mainHand` and
 * `offHand` are the catalog items the trainee fights the fight with (#1908), in place of the ones it entered with (0 an
 * empty hand); absent keeps those. Under the fresh rules a fighter fights with what it has equipped, so these pick
 * its weapon and shield (`sandboxFightItems()`). `bot` lets a bot of that skill play the trainee (#1906), so two bots can
 * be watched.
 */
export type SandboxFight = {
  opponents: SandboxOpponent[]; partner: SandboxPartner | null; fresh?: boolean; authored?: boolean; mainHand?: number; offHand?: number; bot?: SandboxBotSkill;
};
/**
 * `sandboxFightItems()` (#1908): what a sandbox fighter can be armed with under the fresh rules. `kits` are the ten
 * shortcuts (every fight weapon as its plainest catalog item, the sword with a shield and without; `offHand` 0 is an
 * empty off hand), `weapons` every catalog item that names a fight weapon, `shields` the off-hand items that are shields.
 */
export type SandboxFightItems = {
  kits: { name: string; weapon: string; mainHand: number; offHand: number }[];
  weapons: { id: number; name: string; weapon: string; bothHands: boolean; takesShield: boolean }[];
  shields: { id: number; name: string }[];
};
/** One class slot of a fighter under the fresh rules: ticks and class-bar points. */
export type FightSlot = {
  ability: number; name: string | null; empowered: number | null; empoweredName: string | null;
  cost: number; cooldown: number; cooldownTotal: number; placed: boolean;
};
/**
 * `LocalZone.fightView()`: a fighter's own view of the fresh rules (#1896, #1904). `weapon` is the fight weapon its
 * equipped items give by its index among `fightWeapons()`, including fists, or null for an item
 * without moves. `shield` says whether a shield is carried beside it,
 * `ring` the placed slot whose ring the zone holds, and a charge tier that is the weapon's own blow names no ability.
 */
export type FightView = {
  weapon: number | null; shield: boolean; ranged: boolean; chain: number; charge: number;
  tiers: { hold: number; ability: number | null; name: string | null }[];
  opening: number; openingTotal: number; bar: [number, number]; ring: number | null; slots: FightSlot[];
};
/** `LocalZone.fightAim()`: what an input would aim at: the unit a helped aim picks, or a placed slot's ground point (units) and radius. */
export type FightAimPreview = { unit: { kind: string; id: number } | null; ground: [number, number, number] | null; radius: number };
/** `LocalZone.sandboxFight()`: the fight, its seed (decimal) and whether a trainee is in the sandbox. */
export type SandboxState = { format: string; fight: SandboxFight; seed: string; active: boolean; partner: number | null };
/** `sandboxTemplates()`: a creature a fight may spawn and its spawnable levels. */
export type SandboxTemplate = { id: number; name: string; levels: [number, number] };

/**
 * What answers the viewer's fresh fight (#1896), its bar, reticle and picks: the zone this page hosts, or online the
 * page's prediction of the viewer's own fighter (#1945).
 */
export type FightHost = {
  /** The fighter's view of the fresh rules (#1896); null outside a fight that plays by them. */
  fightView(player: number): FightView | null;
  /** The aim `[yaw, pitch]` an input carries for a camera at `eye` looking toward `toward` (metres); null outside the fresh rules. */
  fightReticle(player: number, eye: readonly number[], toward: readonly number[]): [number, number] | null;
  /** What input `code` (`mmorpg_core::FightInput::code`: 0 basic, 1 hold, 4–7 a slot's use) would aim at along that aim. */
  fightAim(player: number, code: number, yaw: number, pitch: number): FightAimPreview | null;
};

/** What a page-hosted zone offers the sandbox panel. */
export type SandboxHost = FightHost & {
  state(): SandboxState;
  /** Sets the fight; a trainee in the sandbox starts it at once. Throws for a fight the sandbox refuses. */
  setFight(fight: SandboxFight): void;
  /** Starts the same fight again from the same seed. */
  reset(): void;
  /**
   * The recording of the fight being fought (#1784, `mmorpg-sandbox-recording` JSON), or of the one before it with
   * `previous`; null without one.
   */
  recording(previous?: boolean): string | null;
};

/** The sandbox calls of a wasm-bindgen `LocalZone`. */
export type SandboxZone = {
  sandboxFight?(): string; setSandboxFight?(fight: string): void; resetSandbox?(): void;
  sandboxRecording?(): string | undefined; previousSandboxRecording?(): string | undefined;
  fightView?(player: number): string | undefined;
  fightReticle?(player: number, eye: Float64Array, toward: Float64Array): Int32Array | undefined;
  fightAim?(player: number, input: number, yaw: number, pitch: number): string | undefined;
};

/** A fight host over the wasm bindings' own answers: JSON, typed arrays and undefined. */
export function fightHost(wasm: {
  view(player: number): string | undefined;
  reticle(player: number, eye: Float64Array, toward: Float64Array): Int32Array | undefined;
  aim(player: number, code: number, yaw: number, pitch: number): string | undefined;
}): FightHost {
  return {
    fightView: (player) => {
      const view = wasm.view(player);
      return view ? JSON.parse(view) as FightView : null;
    },
    fightReticle: (player, eye, toward) => {
      const aim = wasm.reticle(player, Float64Array.from(eye), Float64Array.from(toward));
      return aim && aim.length === 2 ? [aim[0]!, aim[1]!] : null;
    },
    fightAim: (player, code, yaw, pitch) => {
      const preview = wasm.aim(player, code, yaw, pitch);
      return preview ? JSON.parse(preview) as FightAimPreview : null;
    },
  };
}

/** The sandbox host of a page-hosted `zone`, or null without one. */
export function sandboxHost(zone: SandboxZone | null): SandboxHost | null {
  const { sandboxFight, setSandboxFight, resetSandbox, sandboxRecording, previousSandboxRecording } = zone ?? {};
  if (!zone || !sandboxFight || !setSandboxFight || !resetSandbox) return null;
  return {
    state: () => JSON.parse(sandboxFight.call(zone)) as SandboxState,
    setFight: (fight) => setSandboxFight.call(zone, JSON.stringify(fight)),
    reset: () => resetSandbox.call(zone),
    recording: (previous = false) => (previous ? previousSandboxRecording : sandboxRecording)?.call(zone) ?? null,
    ...fightHost({
      view: (player) => zone.fightView?.(player),
      reticle: (player, eye, toward) => zone.fightReticle?.(player, eye, toward),
      aim: (player, code, yaw, pitch) => zone.fightAim?.(player, code, yaw, pitch),
    }),
  };
}

/** The trainee's bot of a page-hosted zone (#1906). */
export type SandboxBotZone = {
  /** Whether a bot plays the trainee in the sandbox's fight. */
  sandboxBotPlays?(): boolean;
  /** The bot's commands before the coming tick: each behind one byte of its length. */
  sandboxBotCommands?(): Uint8Array;
};

/**
 * The commands the trainee's bot sends before the coming tick (#1906), in order, for the page to submit as the
 * trainee's own: none when no bot plays it. The brain runs in the zone host; the page only passes its commands on under
 * the trainee's sequence numbers, so the zone applies and records them like the player's.
 */
export function sandboxBotCommands(zone: SandboxBotZone | null): Uint8Array[] {
  const bytes = zone?.sandboxBotCommands?.();
  const commands: Uint8Array[] = [];
  if (!bytes) return commands;
  for (let at = 0; at < bytes.length;) {
    const length = bytes[at]!;
    commands.push(bytes.slice(at + 1, at + 1 + length));
    at += 1 + length;
  }
  return commands;
}

/** The kinds of command that steer the fighter's body: while a bot plays the trainee, the player's own are dropped. */
const BODY_COMMANDS: ReadonlySet<string> = new Set(["move", "jump", "roll", "rise", "fight"]);

/**
 * Whether the player's `command` is dropped because a bot plays the trainee in `zone`'s sandbox fight (#1906): its
 * movement and fighting. The fight's items stay the player's to pick, in the panel: they arm the bot (#1908).
 */
export function botOverrides(zone: SandboxBotZone | null, command: { kind: string }): boolean {
  if (!BODY_COMMANDS.has(command.kind)) return false;
  return zone?.sandboxBotPlays?.() === true;
}

/** At most this many creatures stand in one fight (`mmorpg_core::sandbox::MAX_OPPONENTS`). */
export const MAX_OPPONENTS = 32;

/** The fight with `opponent` added, or an error when it would hold more than {@link MAX_OPPONENTS} creatures. */
export function withOpponent(fight: SandboxFight, opponent: SandboxOpponent): SandboxFight | string {
  const total = fight.opponents.reduce((sum, group) => sum + group.count, 0) + opponent.count;
  if (total > MAX_OPPONENTS) { return `A fight holds at most ${MAX_OPPONENTS} creatures.`; }
  return { ...fight, opponents: [...fight.opponents, opponent] };
}

/** The fight without opponent group `index`. */
export function withoutOpponent(fight: SandboxFight, index: number): SandboxFight {
  return { ...fight, opponents: fight.opponents.filter((_, at) => at !== index) };
}

/** "3 × Young Boar (level 3) at 8 m, 20° right". */
export function describeOpponent(opponent: SandboxOpponent, templates: ReadonlyMap<number, SandboxTemplate>): string {
  const name = templates.get(opponent.template)?.name ?? `creature ${opponent.template}`;
  return `${opponent.count} × ${name} (level ${opponent.level}) at ${placement(opponent)}`;
}

/**
 * "sparring Warden 6 (standard) at 5 m, ahead", with "holding <item>" for a chosen main hand, "and <item>" or "and
 * nothing in the off hand" for a chosen off hand (`items` names them), and "fighting as an expert" for a bot's skill.
 */
export function describePartner(partner: SandboxPartner, items: ReadonlyMap<number, string> = new Map()): string {
  const name = partner.className.charAt(0).toUpperCase() + partner.className.slice(1);
  const item = (id: number) => items.get(id) ?? `item ${id}`;
  const main = partner.mainHand === undefined ? "" : partner.mainHand ? `holding ${item(partner.mainHand)}` : "unarmed";
  const off = partner.offHand === undefined ? "" : partner.offHand ? `with ${item(partner.offHand)}` : "with nothing in the off hand";
  const held = main || off ? `, ${[main, off].filter(Boolean).join(" ")}` : "";
  const fights = partner.skill ? `, fighting as ${describeSkill(partner.skill)}` : "";
  return `${partner.behaviour === "spar" ? "sparring" : "idle"} ${name} ${partner.level} (${partner.gear}${held}) at ${placement(partner)}${fights}`;
}

/** "an expert" for a named skill, "a custom bot" for its own values. */
export function describeSkill(skill: SandboxBotSkill): string {
  if (typeof skill !== "string") return "a custom bot";
  return `${/^[aeiou]/.test(skill) ? "an" : "a"} ${skill}`;
}

function placement({ distance, bearing }: { distance: number; bearing: number }): string {
  const metres = `${(distance / 100).toLocaleString("en", { maximumFractionDigits: 1 })} m`;
  const side = bearing === 0 ? "ahead" : `${Math.abs(bearing)}° ${bearing > 0 ? "right" : "left"}`;
  return `${metres}, ${side}`;
}
