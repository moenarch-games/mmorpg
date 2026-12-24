import type { AbilityRecord, ContentCatalog } from "../catalog";
import { bundleUrl, presentationAssets } from "../presentation-assets";

/**
 * Presentation facts the exported catalog does not carry: a one-line description and an icon.
 * They describe abilities for a reader and never decide an outcome; the zone validates range,
 * resource and cooldowns. The range line comes from the catalog (`rangeLabel`, #1013) and spell
 * effects and caster poses from the shared Rust presentation. `local-zone-wasm.test.ts` holds this
 * table to the exported catalog so a catalog change cannot leave an ability undescribed, and
 * `core-facts.test.ts` holds each description to the core's definition (`abilityFacts`, #1159):
 * every distance, duration, share and count it states, and whether it knocks back, is stopped by
 * walls or raised shields, needs sight or meets forced-move immunity.
 */
export type AbilityPresentation = {
  description: string;
  /** SVG path data in a 24 × 24 box, filled with the slot's accent colour: shown when the ability's artwork is missing. */
  glyph: string;
  accent: `#${string}`;
};

const SWORD = "M12 2 14 4 14 14 17 14 17 16 14 16 14 19 16 21 16 22 8 22 8 21 10 19 10 16 7 16 7 14 10 14 10 4Z";
const SHIELD = "M12 2 20 5 20 12C20 17 16 20 12 22 8 20 4 17 4 12L4 5Z";
const HEART = "M12 21 4 13C1 10 3 4 8 4 10 4 11 5 12 7 13 5 14 4 16 4 21 4 23 10 20 13Z";
const CLEAVE = "M3 3 7 3 21 17 21 21 17 21 3 7ZM15 3 21 3 21 9Z";
const ARROW = "M3 19 15 7 13 5 21 3 19 11 17 9 5 21Z";
const SNAKE = "M6 4C12 2 18 5 16 9 14 13 8 11 8 15 8 18 14 17 18 20L19 22C12 22 5 20 6 15 7 10 14 12 13 9 12 7 8 8 6 7Z";
const FOOT = "M5 12C5 8 8 6 12 6L19 6 19 18 12 18C8 18 5 16 5 12ZM19 8 22 8 22 16 19 16Z";
const BOLT = "M13 2 5 13 11 13 9 22 19 9 13 9Z";
const FLAME = "M12 2C14 7 19 9 19 15 19 19 16 22 12 22 8 22 5 19 5 15 5 12 7 10 8 8 9 10 10 11 11 10L12 8 11 5Z";
const FLAKE = "M11 2 13 2 13 10 19 6 20 8 14 12 20 16 19 18 13 14 13 22 11 22 11 14 5 18 4 16 10 12 4 8 5 6 11 10Z";
const ORB = "M12 2C18 2 22 6 22 12 22 18 18 22 12 22 6 22 2 18 2 12 2 6 6 2 12 2ZM12 6C9 6 6 9 6 12 6 15 9 18 12 18 15 18 18 15 18 12 18 9 15 6 12 6Z";
const SHARDS = "M4 2 8 10 3 12ZM11 2 15 12 9 14ZM18 2 22 10 17 14ZM7 15 11 22 4 20ZM15 16 19 22 12 22Z";
const BANDAGE = "M3 9 15 3 21 15 9 21ZM10 10 14 12 12 16 8 14Z";
const CLOUD = "M7 18C4.2 18 2 15.8 2 13.2 2 10.8 3.9 8.8 6.3 8.6 7.2 5.9 9.8 4 12.8 4 16.6 4 19.7 7 19.9 10.8 21.7 11.5 23 13.2 23 15.1 23 16.7 21.7 18 20.1 18Z";
const SPLAT = "M12 3L15 3 17 6 20 7 22 10 19 13 19 16 17 19 14 18 12 21 9 19 6 20 5 16 3 13 4 10 6 8 8 5 10 4Z";
const SKULL = "M12 2C17 2 20 5 20 10 20 13 18 15 17 16L17 19 15 19 15 21 13 21 13 19 11 19 11 21 9 21 9 19 7 19 7 16C6 15 4 13 4 10 4 5 7 2 12 2ZM9 9C8 9 7 10 7 11 7 12 8 13 9 13 10 13 11 12 11 11 11 10 10 9 9 9ZM15 9C14 9 13 10 13 11 13 12 14 13 15 13 16 13 17 12 17 11 17 10 16 9 15 9Z";
const PAW = "M12 13C15 13 18 16 18 19 18 21 16 22 12 21 8 22 6 21 6 19 6 16 9 13 12 13ZM5 8C6.7 8 8 9.6 8 11.5 8 13 7 14 5.8 14 4.2 14 3 12.4 3 10.5 3 9 3.9 8 5 8ZM19 8C20.1 8 21 9 21 10.5 21 12.4 19.8 14 18.2 14 17 14 16 13 16 11.5 16 9.6 17.3 8 19 8ZM9 3C10.7 3 12 4.6 12 6.5 12 8.4 10.9 10 9.4 10 7.9 10 7 8.6 7 6.8 7 4.7 7.9 3 9 3ZM15 3C16.1 3 17 4.7 17 6.8 17 8.6 16.1 10 14.6 10 13.1 10 12 8.4 12 6.5 12 4.6 13.3 3 15 3Z";

/** Player abilities 1–12 and 16–17, creature abilities 13–15 and 18, by catalog ID. Shots (5–7, 15) fly as the zone's own projectiles (#286). */
export const ABILITY_PRESENTATION: ReadonlyMap<number, AbilityPresentation> = new Map<number, AbilityPresentation>([
  [1, { description: "A heavy weapon blow at your target.", glyph: SWORD, accent: "#e0a15c" }],
  [2, { description: "Slams your shield into the target: interrupts its cast, stuns it and knocks it back.", glyph: SHIELD, accent: "#9fb4c8" }],
  [3, { description: "Rallies your spirit and heals you over time.", glyph: HEART, accent: "#7fd08a" }],
  [4, { description: "A sweeping blow that also hits creatures near your target.", glyph: CLEAVE, accent: "#d9a066" }],
  [5, { description: "A carefully placed shot at your target.", glyph: ARROW, accent: "#c9b36a" }],
  [6, { description: "A poisoned shot that damages the target over time.", glyph: SNAKE, accent: "#7fc05a" }],
  [7, { description: "A stunning shot that slows the target's movement.", glyph: FOOT, accent: "#b0a58c" }],
  [8, { description: "Quickens your attacks for a short time.", glyph: BOLT, accent: "#f2c14e" }],
  [9, { description: "Hurls a bolt of fire at your target after a short cast.", glyph: FLAME, accent: "#ff8a3d" }],
  [10, { description: "A burst of frost around you that damages and roots nearby creatures.", glyph: FLAKE, accent: "#8fd8ff" }],
  [11, { description: "A shield of arcane force that absorbs damage.", glyph: ORB, accent: "#b69cff" }],
  [12, { description: "Channel a storm of ice shards onto the area around your target.", glyph: SHARDS, accent: "#a8e4ff" }],
  [13, { description: "A bolt of muck flung at its target.", glyph: SPLAT, accent: "#7d9a4a" }],
  [14, { description: "Binds wounds when badly hurt.", glyph: BANDAGE, accent: "#e7dcc0" }],
  [15, { description: "A crossbow bolt at its target; walls and raised shields stop it.", glyph: ARROW, accent: "#8a6a4a" }],
  [16, { description: "An explosion at your target that burns and hurls back every creature nearby; walls shield those behind them.", glyph: FLAME, accent: "#ff5a2a" }],
  [17, { description: "Rush at your target and knock it back on arrival; walls stop the charge.", glyph: FOOT, accent: "#c98a4a" }],
  [18, { description: "A ground-shaking stomp that hurts and hurls back every player nearby; walls shield those behind them.", glyph: FOOT, accent: "#8a7a5a" }],
  [19, { description: "Looses an arrow along your facing that pierces up to three enemies in a line, each hit weaker. Walls and raised shields stop it.", glyph: ARROW, accent: "#d8c27a" }],
  [21, { description: "Breathes frost in a cone ahead of you: damages and slows every enemy within 8 m you can see.", glyph: FLAKE, accent: "#9fdcff" }],
  [22, { description: "Channel a lightning beam along your facing for 2 s: it strikes every enemy on its line until a wall or raised shield. Turn to steer it.", glyph: BOLT, accent: "#c8dcff" }],
  [23, { description: "Lightning strikes your target, then jumps twice to the nearest enemies within 8 m it can see.", glyph: BOLT, accent: "#b9a8ff" }],
  [20, { description: "Looses an arrow along your facing that bounces off walls up to twice before striking the first enemy it meets.", glyph: ARROW, accent: "#a8c87a" }],
  [24, { description: "Garrick winds up for 1.5 s, then whirls his blade around him: step out of the 4 m ring or be hurt and thrown back.", glyph: CLEAVE, accent: "#d8452c" }],
  [25, { description: "A Redbrand Brute raises its weapon for 2 s without turning, then smashes the 3.5 m arc ahead of it: step aside or behind it, or be hurt and knocked back.", glyph: SWORD, accent: "#a8452c" }],
  [26, { description: "Hurls a bolt of shadow at your target after a short cast.", glyph: SKULL, accent: "#8a4dff" }],
  [27, { description: "A shadow missile that curses your target, damaging it over time.", glyph: SNAKE, accent: "#7dff8a" }],
  [28, { description: "Channel for 3 s to drain your target's life: each pulse damages it and heals you for the health it lost. Breaks if the target leaves sight or range.", glyph: HEART, accent: "#6fe07a" }],
  [29, { description: "A ward of bone that absorbs damage.", glyph: SHIELD, accent: "#e6dfc8" }],
  [30, { description: "A quick dagger strike at your target.", glyph: SWORD, accent: "#c4c9cc" }],
  [31, { description: "A poisoned cut that damages your target over time.", glyph: SNAKE, accent: "#8fd14f" }],
  [32, { description: "Gouges your target: interrupts its cast and stuns it without knocking it back.", glyph: SWORD, accent: "#d9b26a" }],
  [33, { description: "Quickens your attacks for a short time.", glyph: BOLT, accent: "#f2d24e" }],
  // The Cleric (#303): Renew and Divine Shield land on a selected friendly player, otherwise on you.
  [34, { description: "Hurls a bolt of holy light at your target after a short cast. Costs no faith: dealing damage and healing build it.", glyph: ORB, accent: "#ffd65a" }],
  [35, { description: "Heals over time: your selected friendly player, or yourself without one.", glyph: HEART, accent: "#d8f0a0" }],
  [36, { description: "Channel a beam of holy light along your facing for 2 s: it strikes every enemy on its line until a wall or raised shield. Turn to steer it.", glyph: BOLT, accent: "#ffe9a0" }],
  [37, { description: "A holy ward that absorbs damage: on your selected friendly player, or yourself without one.", glyph: SHIELD, accent: "#fff3c8" }],
  // The Druid (#304): Rejuvenation lands on a selected friendly player, otherwise on you.
  [38, { description: "Hurls a bolt of nature magic at your target after a short cast.", glyph: ORB, accent: "#7fd65a" }],
  [39, { description: "Roots your target in place with grasping vines; damage breaks them after a moment.", glyph: SNAKE, accent: "#6b8a3a" }],
  [40, { description: "Heals over time: your selected friendly player, or yourself without one.", glyph: HEART, accent: "#9ee07a" }],
  [41, { description: "Your skin hardens into bark that absorbs damage.", glyph: SHIELD, accent: "#a07a4a" }],
  // The Rogue's thrown weapons (#290): the zone's own knives, flasks and bombs fly.
  [42, { description: "Throws a knife at your target, or along your facing without one; walls and raised shields stop it.", glyph: SWORD, accent: "#c4c9cc" }],
  [43, { description: "Lobs a venom flask along your facing that shatters on what it meets, poisoning every enemy within 3 m it can see.", glyph: SPLAT, accent: "#8fe05a" }],
  [44, { description: "Lobs a bomb along your facing that bounces and rolls, then bursts when an enemy touches it or after 2.5 s, hurting and hurling back every enemy within 4 m it can see.", glyph: FLAME, accent: "#ffa23a" }],
  // The Necromancer's summoned minions (#295): Y attacks the target, U defends here, I follows, O retreats.
  [45, { description: "Raises a skeleton that follows you and fights for a minute; up to four stand at once. Y sends them at your target, U holds this spot, I follows, O retreats.", glyph: SKULL, accent: "#e6dfc8" }],
  // The Druid's pet companion (#296): the same Y/U/I/O orders as minions.
  [47, { description: "Captain Thorn winds up for 2 s, then sweeps his blade around him: step out of the 4.5 m ring or be hurt and thrown back.", glyph: CLEAVE, accent: "#d8452c" }],
  [48, { description: "Thorn's last-phase command against a larger party: after 2.5 s a wider blow hurls back everything within 7 m.", glyph: CLEAVE, accent: "#a8282c" }],
  [46, { description: "Calls your wolf companion to your side. It follows you, fights what fights you and stays until it is slain; calling it again brings it back with the health it has. Y sends it at your target, U holds this spot, I follows, O retreats.", glyph: PAW, accent: "#7fc46a" }],
  // Summoned terrain (#293): obstacles the zone raises 4 m along the caster's facing.
  [49, { description: "Raises a sheet of ice 4 m ahead that blocks movement, sight and shots until it is broken or melts.", glyph: FLAKE, accent: "#b5e6ff" }],
  [50, { description: "Raises a pillar of rock 4 m ahead that blocks movement, sight and shots until it is broken or crumbles.", glyph: SHIELD, accent: "#a07c55" }],
  // The movement kit (#294): the second action-bar row (Shift) as a kit grows.
  [51, { description: "Leap 8 m along your facing and land with an impact that hurts and hurls back every enemy within 4 m, weaker toward the edge.", glyph: FOOT, accent: "#c98a4a" }],
  [52, { description: "Hook your selected target and pull it to melee reach; walls stop it and a just-moved target is immune.", glyph: ARROW, accent: "#d8c27a" }],
  [53, { description: "Teleport up to 10 m along your facing, as far as the way is free; walls and summoned terrain end it short of them.", glyph: ORB, accent: "#b69cff" }],
  // The Necromancer's corpse payoffs (#935): a victim dying under your Corruption leaves a fresh corpse for 10 s.
  [54, { description: "Spends your fresh corpse (a victim that died under your Corruption, within 30 m) to raise one undead helper for 20 s. Only one stands at a time; Y/U/I/O order it like skeletons.", glyph: SKULL, accent: "#9be08a" }],
  [55, { description: "Spends your fresh corpse (a victim that died under your Corruption, within 30 m): it bursts, hurting every enemy within 6 m of it.", glyph: SPLAT, accent: "#b07dff" }],
  // The Cleric's reckoning (#936): it returns the harm only this enemy dealt you and nearby allies this encounter.
  [56, { description: "Return 70% of the harm your target dealt you and nearby allies this fight as a holy strike, consuming only its stored harm. Heals never lower it; it ends when the fight does.", glyph: BOLT, accent: "#ffcf4a" }],
  // The Redbrand signaler's call for help (#952): a creature ability; interrupt it or kill the caller first.
  [57, { description: "A Redbrand raises a signal horn and calls a nearby ally into the fight; interrupt the call or bring the caller down first.", glyph: ORB, accent: "#c94a3a" }],
  [58, { description: "Take the wolf's shape: you run 40% faster and can Savage Bite, but cast no spells until you use Wolf Form again to return.", glyph: PAW, accent: "#9a8a6a" }],
  [59, { description: "Wolf form only: a savage bite at the enemy in front of you for twice your weapon damage.", glyph: PAW, accent: "#c9563a" }],
  // The bog toad's spit (#1000): a creature ability whose glob flies to its target.
  [60, { description: "A glob of bog slime spat at its target; it hurts where it lands, and walls and raised shields stop it.", glyph: SPLAT, accent: "#6f9a3a" }],
  // The Rogue's Smoke Bomb (#949): the cloud hides only you, and only from enemies inside it.
  [61, { description: "Lobs a smoke bomb that bursts into a 3 m cloud for 4 s: enemies inside it lose you as their target and stand blind until they leave it, it fades or you strike them.", glyph: CLOUD, accent: "#b4b2ae" }],
  // The shared statuses class combos leave (#1771): any class may pay them off.
  [62, { description: "Chilled for 6 s: moves 30% slower, and a creature's attacks wind up 30% longer. Fire Blast shatters it.", glyph: FLAKE, accent: "#8cd2ff" }],
  [63, { description: "Exposed for 4 s: takes 15% more damage from everyone.", glyph: SWORD, accent: "#ffa03c" }],
  [64, { description: "Judged for 6 s: Holy Beam strikes it harder and heals the Cleric.", glyph: ORB, accent: "#ffe178" }],
  [65, { description: "Bleeding for 6 s from a Savage Bite on a rooted target.", glyph: SPLAT, accent: "#c8323c" }],
  // The fresh fighting rules' moves (#1896): weapon basics, charged moves and the stronger versions an opening gives.
  [66, { description: "A quick arrow where the reticle points: the bow's basic shot.", glyph: ARROW, accent: "#c9b36a" }],
  [67, { description: "Three arrows loosed in a fan: the bow chain's finisher, and its shot in the air.", glyph: ARROW, accent: "#e0c878" }],
  [68, { description: "One heavier arrow loosed on the run.", glyph: ARROW, accent: "#c9b36a" }],
  [69, { description: "An arrow loosed while backing off that stops what follows and knocks it back.", glyph: ARROW, accent: "#d8c27a" }],
  [70, { description: "A bolt of force where the reticle points: the staff's basic shot.", glyph: BOLT, accent: "#b9a4ff" }],
  [71, { description: "A bolt that bursts around what it hits and knocks it back: the staff chain's finisher.", glyph: BOLT, accent: "#cdbcff" }],
  [72, { description: "A bolt loosed while backing off that stops what follows and knocks it back.", glyph: BOLT, accent: "#b9a4ff" }],
  [73, { description: "A short wave of flame ahead, loosed on the run; it slows what it burns.", glyph: FLAME, accent: "#ff9a4a" }],
  [74, { description: "A heavy bolt loosed in the air that bursts wide and knocks it back.", glyph: FLAME, accent: "#ff8a3d" }],
  [75, { description: "The staff's full charge: an orb that bursts wide where it hits and knocks it back.", glyph: ORB, accent: "#ff8a3d" }],
  [76, { description: "The sword's full charge: carves through everything around the struck enemy.", glyph: CLEAVE, accent: "#dfe6ee" }],
  [77, { description: "Shield Bash in an opening: a longer stun, and it knocks it back further.", glyph: SHIELD, accent: "#ffd27a" }],
  [78, { description: "Heroic Strike in an opening: a line of force along the ground that slows what it strikes.", glyph: SWORD, accent: "#ffd27a" }],
  [79, { description: "Concussive Shot in an opening: roots instead of slowing.", glyph: ARROW, accent: "#ffd27a" }],
  [80, { description: "A heavy arrow, harder on a slowed or rooted enemy.", glyph: ARROW, accent: "#d8c27a" }],
  [81, { description: "Impaling Shot in an opening: heavier still.", glyph: ARROW, accent: "#ffd27a" }],
  [82, { description: "A firepot lobbed onto the ring: it bursts where it lands and knocks it back.", glyph: FLAME, accent: "#ffa23a" }],
  [83, { description: "Fire Blast in an opening: a larger burst that knocks it back and shatters Chilled enemies.", glyph: FLAME, accent: "#ffd27a" }],
  [84, { description: "Fire that bursts on the ring at once and knocks it back.", glyph: FLAME, accent: "#ff8a3d" }],
]);

export function presentationOf(ability: number): AbilityPresentation | undefined {
  return ABILITY_PRESENTATION.get(ability);
}


/** The fallback glyph for an ability ID, with a neutral fallback for IDs this build does not describe. */
export function glyphOf(ability: number): { glyph: string; accent: `#${string}` } {
  const entry = ABILITY_PRESENTATION.get(ability);
  return entry ?? { glyph: ORB, accent: "#9aa4ad" };
}

export type AbilityArtwork = { regular: string; highDpi: string };

/**
 * A Warden derivative in `web/assets/warden-icons/`, bundled by Vite; no runtime service. The template's `.png` keeps
 * Vite's glob to the images.
 */
const wardenIcon = (file: string) => new URL(`../../../assets/warden-icons/${file.replace(/\.png$/, "")}.png`, import.meta.url).href;
let wardenArtwork: ReadonlyMap<number, AbilityArtwork> | null = null;

/**
 * An ability's picture: the exact owner-approved Warden derivative (`mmorpg_presentation::assets::WARDEN_ICONS`) for the
 * four abilities that have one, the fetched `ability-icons` release's PNG (#1968) for every other ability described here,
 * and none for an ability this build does not describe.
 */
export function artworkOf(ability: number): AbilityArtwork | null {
  const { wardenIcons, abilityIconsBundle } = presentationAssets();
  wardenArtwork ??= new Map(wardenIcons.map((icon) =>
    [icon.ability, { regular: wardenIcon(icon.regular), highDpi: wardenIcon(icon.highDpi) }]));
  const painted = wardenArtwork.get(ability);
  if (painted) { return painted; }
  if (!ABILITY_PRESENTATION.has(ability)) { return null; }
  const icon = `${bundleUrl(abilityIconsBundle)}${ability}`;
  return { regular: `${icon}-64px.png`, highDpi: `${icon}-128px.png` };
}

/**
 * The catalog abilities this table does not describe (empty when complete). A move of the fresh fighting rules (`user`
 * `fight`, #1904) is never on the action bar: the fight's own bar names it (`FreshFight`), and its picture is the
 * fighter's skeleton, so it needs no entry here.
 */
export function undescribedAbilities(catalog: ContentCatalog): readonly AbilityRecord[] {
  return [...catalog.abilities.values()].filter((ability) => ability.user !== "fight" && !ABILITY_PRESENTATION.has(ability.id));
}
