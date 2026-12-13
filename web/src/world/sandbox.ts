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
 * A second player built like an Action Lab character, standing idle or sparring; `mainHand` a catalog item replacing its
 * gear's weapon (#1839), absent keeping it.
 */
export type SandboxPartner = {
  className: string; level: number; gear: SandboxGear; mainHand?: number; behaviour: SandboxBehaviour; distance: number; bearing: number;
};
/**
 * `fresh` plays the fight by the fresh fighting rules (#1896); absent keeps the rules the world plays by. `weapon` names
 * the fight weapon the trainee starts a fresh fight with (#1904, one of `fightWeapons()`); absent keeps the one its
 * main hand or its class gives.
 */
export type SandboxFight = { opponents: SandboxOpponent[]; partner: SandboxPartner | null; fresh?: boolean; weapon?: string };
/** One class slot of a fighter under the fresh rules: ticks and class-bar points. */
export type FightSlot = {
  ability: number; name: string | null; empowered: number | null; empoweredName: string | null;
  cost: number; cooldown: number; cooldownTotal: number; placed: boolean;
};
/**
 * `LocalZone.fightView()`: a fighter's own view of the fresh rules (#1896, #1904). `weapon` is the fight weapon in hand
 * by its index among `fightWeapons()`, `ring` the placed slot whose ring the zone holds, and a charge tier that is the
 * weapon's own blow names no ability.
 */
export type FightView = {
  weapon: number; ranged: boolean; chain: number; charge: number; tiers: { hold: number; ability: number | null; name: string | null }[];
  opening: number; openingTotal: number; bar: [number, number]; ring: number | null; slots: FightSlot[];
};
/** `LocalZone.fightAim()`: what an input would aim at: the unit a helped aim picks, or a placed slot's ground point (units) and radius. */
export type FightAimPreview = { unit: { kind: string; id: number } | null; ground: [number, number, number] | null; radius: number };
/** `LocalZone.sandboxFight()`: the fight, its seed (decimal) and whether a trainee is in the sandbox. */
export type SandboxState = { format: string; fight: SandboxFight; seed: string; active: boolean; partner: number | null };
/** `sandboxTemplates()`: a creature a fight may spawn and its spawnable levels. */
export type SandboxTemplate = { id: number; name: string; levels: [number, number] };

/** What a page-hosted zone offers the sandbox panel. */
export type SandboxHost = {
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
  /** The fighter's view of the fresh rules (#1896); null outside a fight that plays by them. */
  fightView(player: number): FightView | null;
  /** The aim `[yaw, pitch]` an input carries for a camera at `eye` looking toward `toward` (metres); null outside the fresh rules. */
  fightReticle(player: number, eye: readonly number[], toward: readonly number[]): [number, number] | null;
  /** What input `code` (`mmorpg_core::FightInput::code`: 0 basic, 1 hold, 4–7 a slot's use) would aim at along that aim. */
  fightAim(player: number, code: number, yaw: number, pitch: number): FightAimPreview | null;
};

/** The sandbox calls of a wasm-bindgen `LocalZone`. */
export type SandboxZone = {
  sandboxFight?(): string; setSandboxFight?(fight: string): void; resetSandbox?(): void;
  sandboxRecording?(): string | undefined; previousSandboxRecording?(): string | undefined;
  fightView?(player: number): string | undefined;
  fightReticle?(player: number, eye: Float64Array, toward: Float64Array): Int32Array | undefined;
  fightAim?(player: number, input: number, yaw: number, pitch: number): string | undefined;
};

/** The sandbox host of a page-hosted `zone`, or null without one. */
export function sandboxHost(zone: SandboxZone | null): SandboxHost | null {
  const { sandboxFight, setSandboxFight, resetSandbox, sandboxRecording, previousSandboxRecording } = zone ?? {};
  if (!zone || !sandboxFight || !setSandboxFight || !resetSandbox) return null;
  return {
    state: () => JSON.parse(sandboxFight.call(zone)) as SandboxState,
    setFight: (fight) => setSandboxFight.call(zone, JSON.stringify(fight)),
    reset: () => resetSandbox.call(zone),
    recording: (previous = false) => (previous ? previousSandboxRecording : sandboxRecording)?.call(zone) ?? null,
    fightView: (player) => {
      const view = zone.fightView?.(player);
      return view ? JSON.parse(view) as FightView : null;
    },
    fightReticle: (player, eye, toward) => {
      const aim = zone.fightReticle?.(player, Float64Array.from(eye), Float64Array.from(toward));
      return aim && aim.length === 2 ? [aim[0]!, aim[1]!] : null;
    },
    fightAim: (player, code, yaw, pitch) => {
      const preview = zone.fightAim?.(player, code, yaw, pitch);
      return preview ? JSON.parse(preview) as FightAimPreview : null;
    },
  };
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

/** "sparring Warden 6 (standard) at 5 m, ahead", with "holding <item>" for a chosen main hand (`items` names it). */
export function describePartner(partner: SandboxPartner, items: ReadonlyMap<number, string> = new Map()): string {
  const name = partner.className.charAt(0).toUpperCase() + partner.className.slice(1);
  const held = partner.mainHand ? `, holding ${items.get(partner.mainHand) ?? `item ${partner.mainHand}`}` : "";
  return `${partner.behaviour === "spar" ? "sparring" : "idle"} ${name} ${partner.level} (${partner.gear}${held}) at ${placement(partner)}`;
}

function placement({ distance, bearing }: { distance: number; bearing: number }): string {
  const metres = `${(distance / 100).toLocaleString("en", { maximumFractionDigits: 1 })} m`;
  const side = bearing === 0 ? "ahead" : `${Math.abs(bearing)}° ${bearing > 0 ? "right" : "left"}`;
  return `${metres}, ${side}`;
}
