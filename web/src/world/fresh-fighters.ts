import * as THREE from "three";
import { clone as cloneSkinned } from "three/examples/jsm/utils/SkeletonUtils.js";
import type { FightSkeleton, FightWeapon, FoeSkeleton } from "../generated/mmorpg-wasm/mmorpg_wasm.js";
import { litMaterial } from "./lighting";
import { Batch, COLOURS } from "./stick-figures";
import type { EquipmentModel, EquipmentSource } from "./units/equipment-models";

/**
 * The weapon, sweep and debug drawer under the fresh fighting rules (#1904, Atlas 5.2.i1896): everything it shows of a fighter
 * is the zone's own skeleton of this tick (`LocalZone.fightSkeletons`), the same capsules the zone is struck on and the
 * same weapon line it strikes with. The debug body uses the ten capsules as solid limbs, and a cut leaves a ribbon
 * between the lines the zone swept, fading in a fraction of a second. Hands that hold no fight weapon (#1908: empty,
 * or an item without moves) are drawn empty.
 *
 * What the hands hold is the equipped item's own model (#1910, Atlas 5.2.i1910), which the skeleton names
 * (`weaponModel`, `shieldModel`: the item data's `model`): one rigid copy of that `humanoid-equipment` item with its
 * grip in the hand and its length along the zone's weapon line, a pair one in each hand, a bow along its stave, a
 * shield on the shield's disc. The skeleton stays the truth for reach: the model is scaled so its tip meets the line's
 * tip ({@link FreshFighters.held} says by how much). Where the item names no model, or while it loads, the weapon is
 * the plain shape it was before: a rod on its line (a blade with its guard, an axe or a mace with its head, a wand
 * with its tip, a bow as its stave) and the shield its disc.
 *
 * A fitted character uses these same endpoints through FightRig. Draw the capsules only in the debug view
 * or while a compatible figure is unavailable. The skeleton gives a weapon a line and no turn
 * about it, so that one turn is the drawer's: a model's edge or head faces the way the zone's own swept lines say the
 * weapon cuts, and keeps that between cuts.
 *
 * The creatures that fight on a skeleton (#1916, `FoeSkeleton`) are drawn here too and from nothing else: a bandit's
 * and a brute's ten capsules with its club on the zone's line, a wolf's body, the ribbon of a club's cut and a heavy
 * blow's ring on the ground filling as the blow winds up, in the approved demo's colours. A fitted wolf hides these capsules until stick view is selected.
 */
const CAPACITY = { rods: 512, balls: 1_024, discs: 64, quads: 480 };
/** How long a piece of a cut's ribbon stays, in seconds, and how bright it starts. */
const RIBBON_SECONDS = 0.2;
const RIBBON_STRENGTH = 0.5;
/** A cut goes on across a tick the page did not see (two ticks in one frame), never across a longer gap. */
const RIBBON_GAP_TICKS = 2;
const STEEL = new THREE.Color("#cfd6dd");
const WOOD = new THREE.Color("#a9794a");
const IRON = new THREE.Color("#8794a3");
const ARCANE = new THREE.Color("#8d7bd0");
/** Each fight weapon's ribbon, by its name; another weapon's is white. */
const RIBBON_TINTS: Readonly<Record<string, THREE.Color>> = {
  sword: new THREE.Color("#dfe6ee"), bow: new THREE.Color("#f2d79a"), staff: new THREE.Color("#e8d9a8"), wand: new THREE.Color("#b9a4ff"),
  daggers: new THREE.Color("#bfe8d4"), greatsword: new THREE.Color("#f0e6d2"), axes: new THREE.Color("#f2b98a"),
  dagger: new THREE.Color("#bfe8d4"), mace: new THREE.Color("#d9c27a"),
};
const WHITE = new THREE.Color("#ffffff");
/** Each foe's body, by its name, the demo's; another foe is a creature's red. A foe's cut leaves the demo's red ribbon. */
const FOE_COLOURS: Readonly<Record<string, THREE.Color>> = {
  bandit: new THREE.Color("#e5584d"), brute: new THREE.Color("#b8382c"), wolf: new THREE.Color("#c98f58"),
};
const FOE_RIBBON = new THREE.Color("#ff6a55");
/** A heavy blow's ring: its rim and the fill that grows as the blow winds up, a little over the ground. */
const RING_COLOUR = "#e2604a";
const RING_LIFT = 0.06;
/** A club's radius on a body of the reference height, as the demo draws it. */
const CLUB_RADIUS = 0.05;
/** Length of the hip-to-chest line on the reference humanoid (sim_fight::figure). */
const REFERENCE_SPINE = 0.29 * 1.8;
/** A mace head's radius, in metres: about the thickness its blows strike with. */
const MACE_HEAD = 0.085;
const UP = new THREE.Vector3(0, 1, 0);
const IDENTITY = new THREE.Quaternion();

type Line = readonly [readonly number[], readonly number[]];
/** One piece of a ribbon: the weapon's line at one sample and at the next, and when it was swept. */
type Quad = { from: Line; to: Line; at: number; tint: THREE.Color };
/** What is kept of a fighter between frames: the tick last read and the lines its cut ended that tick on. */
type Kept = { tick: number; weapon: number | null; last: Line[] | null };
/** Where a fighter holds a model: on its weapon's line, its second weapon's, or its shield's disc. */
const SLOTS = ["weapon", "weapon2", "shield"] as const;
type Slot = 0 | 1 | 2;
/**
 * One item's model on a fighter: the copy drawn, of which item, how far it was scaled to its line and the update that
 * placed it; and for a weapon the way its edge faces about its line, with the tick it was last turned at (null before
 * its first placing).
 */
type Held = { key: string; holder: THREE.Group; scale: number; update: number; edge: THREE.Vector3; tick: number | null };
/** A cut turns a weapon's edge into its way by at most this much a tick, in radians: a wrist's turn, not a snap. */
const ROLL_STEP = Math.PI / 3;
/** A line that travelled less than this across itself in a tick, in metres, thrust: it turns no edge. */
const CUT_TRAVEL = 0.02;
/** One held model as {@link FreshFighters.held} reports it. */
export type HeldModel = { player: number; slot: (typeof SLOTS)[number]; model: string; scale: number };

export class FreshFighters {
  readonly root = new THREE.Group();
  readonly #weapons: () => readonly FightWeapon[];
  readonly #source: EquipmentSource | null;
  /** The item models by key: loaded, still loading, or not to be had (the plain weapon stays). */
  readonly #models = new Map<string, EquipmentModel | "loading" | "failed">();
  /** Held copies by slot. Positive IDs are players, negative IDs are creatures. */
  readonly #held = new Map<number, (Held | null)[]>();
  #update = 0;
  #placed = 0;
  #built = 0;
  // A rod's rim and a ball's equator share their sixteen corners, and a capsule's balls turn with its rod: a limb is
  // one smooth rounded shape, without a seam at its ends.
  readonly #rods = new Batch(new THREE.CylinderGeometry(1, 1, 1, 16, 1, true), CAPACITY.rods);
  readonly #balls = new Batch(new THREE.SphereGeometry(1, 16, 8), CAPACITY.balls);
  readonly #discs = new Batch(new THREE.CylinderGeometry(1, 1, 1, 22), CAPACITY.discs);
  readonly #batches = [this.#rods, this.#balls, this.#discs];
  readonly #ribbon: THREE.Mesh<THREE.BufferGeometry, THREE.MeshBasicMaterial>;
  readonly #quads: Quad[] = [];
  readonly #kept = new Map<number, Kept>();
  /** The players drawn by the last update: the fresh fighters, whom nothing else draws. */
  readonly #players = new Set<number>();
  /** The creatures drawn by the last update: the foes (#1916), whom nothing else draws. */
  readonly #creatures = new Set<number>();
  readonly #foeKept = new Map<number, Kept>();
  readonly #rings = new Map<number, { group: THREE.Group; fill: THREE.Mesh }>();
  #ribbonDrawn = 0;
  readonly #a = new THREE.Vector3();
  readonly #b = new THREE.Vector3();
  readonly #c = new THREE.Vector3();
  readonly #d = new THREE.Vector3();
  readonly #along = new THREE.Vector3();
  readonly #side = new THREE.Vector3();
  readonly #axis = new THREE.Vector3();
  readonly #centre = new THREE.Vector3();
  readonly #scale = new THREE.Vector3();
  readonly #turn = new THREE.Quaternion();
  readonly #x = new THREE.Vector3();
  readonly #z = new THREE.Vector3();
  readonly #place = new THREE.Matrix4();

  /**
   * `weapons` are the fight weapons in index order (`fightWeapons()`), read when the first fighter is drawn. `models`
   * loads an item's model by its key (the art figures' own loader, {@link EquipmentSource}); without it every weapon
   * keeps its plain shape. `loaded` hands over models already loaded, by key: stand-ins for the work check.
   */
  constructor(weapons: () => readonly FightWeapon[], models: EquipmentSource | null = null, loaded: Iterable<[string, EquipmentModel]> = []) {
    let known: readonly FightWeapon[] | null = null;
    this.#weapons = () => (known ??= weapons());
    this.#source = models;
    for (const [key, model] of loaded) { this.#models.set(key, model); }
    this.root.name = "fresh-fighters";
    for (const batch of this.#batches) this.root.add(batch.mesh);
    const geometry = new THREE.BufferGeometry();
    geometry.setAttribute("position", new THREE.BufferAttribute(new Float32Array(CAPACITY.quads * 18), 3).setUsage(THREE.DynamicDrawUsage));
    geometry.setAttribute("color", new THREE.BufferAttribute(new Float32Array(CAPACITY.quads * 18), 3).setUsage(THREE.DynamicDrawUsage));
    geometry.setDrawRange(0, 0);
    this.#ribbon = new THREE.Mesh(geometry, new THREE.MeshBasicMaterial({
      vertexColors: true, transparent: true, blending: THREE.AdditiveBlending, side: THREE.DoubleSide, depthWrite: false,
    }));
    this.#ribbon.name = "fresh-fighter-ribbon";
    this.#ribbon.frustumCulled = false;
    this.root.add(this.#ribbon);
    this.root.visible = false;
  }

  /** The players the last update drew: the zone's fresh fighters. */
  get players(): ReadonlySet<number> {
    return this.#players;
  }

  /** The creatures the last update drew: the zone's foes (#1916). */
  get creatures(): ReadonlySet<number> {
    return this.#creatures;
  }

  /** Instances and ribbon pieces drawn by the last update: the `fresh-fighter-frame` work counters. */
  get drawn(): { instances: number; ribbon: number } {
    let instances = 0;
    for (const batch of this.#batches) instances += batch.count;
    return { instances, ribbon: this.#ribbonDrawn };
  }

  /**
   * Item models the last update placed, and copies it made: the other `fresh-fighter-frame` work counters. A copy is
   * made when a fighter first holds an item, never again while it holds it.
   */
  get models(): { placed: number; built: number } {
    return { placed: this.#placed, built: this.#built };
  }

  /**
   * The models the last update placed (#1910): on which fighter and line, which item's, and the factor it was scaled
   * by so its tip meets the line's tip (a shield keeps its own size: 1). A factor far from 1 says the item's model and
   * the fight weapon's length disagree.
   */
  get held(): HeldModel[] {
    const held: HeldModel[] = [];
    for (const [player, slots] of this.#held) {
      slots.forEach((slot, index) => {
        if (slot?.update === this.#update) { held.push({ player, slot: SLOTS[index]!, model: slot.key, scale: slot.scale }); }
      });
    }
    return held;
  }

  /**
   * Draws `fighters` as the zone has them at `tick` (metres), or nothing for null; `viewer` is the viewing player's ID
   * and `seconds` the world's clock, which a ribbon fades by. A tick is taken into the ribbons once, however many
   * frames show it.
   */
  update(
    fighters: readonly FightSkeleton[] | null, viewer: number, tick: number, seconds: number,
    foes: readonly FoeSkeleton[] | null = null, fitted: ReadonlySet<FoeSkeleton["capsules"]> | null = null,
    freeHands?: ReadonlySet<FightSkeleton["parts"]["capsules"]>,
  ): void {
    for (const batch of this.#batches) batch.count = 0;
    this.#players.clear();
    this.#creatures.clear();
    this.#update += 1;
    this.#placed = 0;
    this.#built = 0;
    for (const fighter of fighters ?? []) {
      this.#players.add(fighter.player);
      const weapon = fighter.weapon === null ? undefined : this.#weapons()[fighter.weapon];
      const dressed = fitted?.has(fighter.parts.capsules);
      if (!dressed || !freeHands?.has(fighter.parts.capsules)) {
        this.#body(fighter, tick, fighter.player === viewer ? COLOURS.viewer : COLOURS.player, weapon, !dressed);
      }
      const { player, swept, sweptLines } = fighter;
      this.#sweep(this.#kept, player, fighter.weapon, swept, sweptLines, tick, seconds, RIBBON_TINTS[weapon?.name ?? ""] ?? WHITE);
    }
    for (const foe of foes ?? []) {
      this.#creatures.add(foe.creature);
      this.#foe(foe, tick, !fitted?.has(foe.capsules));
      this.#sweep(this.#foeKept, foe.creature, null, foe.swept, 1, tick, seconds, FOE_RIBBON);
    }
    for (const player of this.#kept.keys()) {
      if (!this.#players.has(player)) this.#kept.delete(player);
    }
    for (const creature of this.#foeKept.keys()) {
      if (!this.#creatures.has(creature)) this.#foeKept.delete(creature);
    }
    for (const [creature, ring] of this.#rings) {
      if (!this.#creatures.has(creature)) {
        this.root.remove(ring.group);
        this.#rings.delete(creature);
      }
    }
    // A copy this update did not place is no longer held: the item changed, its hand emptied or its fighter left.
    for (const [player, slots] of this.#held) {
      for (let slot = 0; slot < slots.length; slot += 1) {
        const held = slots[slot];
        if (held && held.update !== this.#update) {
          this.root.remove(held.holder);
          slots[slot] = null;
        }
      }
      if (slots.every((slot) => !slot)) this.#held.delete(player);
    }
    for (const batch of this.#batches) batch.finish();
    this.#drawRibbon(seconds);
    this.root.visible = this.#players.size > 0 || this.#creatures.size > 0 || this.#ribbonDrawn > 0;
  }

  /**
   * One foe as the zone has it (#1916): its capsules in its colour, a humanoid's club on the zone's line (as thick as
   * the demo draws it on a body of its size) and a heavy blow's ring.
   */
  #foe(foe: FoeSkeleton, tick: number, showBones: boolean): void {
    const colour = FOE_COLOURS[foe.foe] ?? COLOURS.creature;
    const capsules = foe.capsules as readonly number[][];
    if (showBones) this.#bones(capsules, colour);
    if (foe.weapon && !this.#lineModel(foe, tick, 0, foe.weapon, foe.weapon[0], null)) {
      const [x, y, z, endX, endY, endZ] = foe.capsules[1]!;
      const size = Math.hypot(endX - x, endY - y, endZ - z) / REFERENCE_SPINE;
      const [base, tip] = foe.weapon;
      this.#capsule(this.#a.set(base[0]!, base[1]!, base[2]!), this.#b.set(tip[0]!, tip[1]!, tip[2]!), CLUB_RADIUS * size, WOOD);
    }
    let ring = this.#rings.get(foe.creature);
    if (!foe.ring) {
      if (ring) ring.group.visible = false;
      return;
    }
    if (!ring) {
      const flat = (opacity: number) => new THREE.MeshBasicMaterial({
        color: RING_COLOUR, transparent: true, opacity, side: THREE.DoubleSide, depthWrite: false,
      });
      const rim = new THREE.Mesh(new THREE.RingGeometry(0.94, 1, 48), flat(0.9));
      const fill = new THREE.Mesh(new THREE.CircleGeometry(1, 48), flat(0.22));
      rim.rotation.x = fill.rotation.x = -Math.PI / 2;
      const group = new THREE.Group();
      group.name = `fresh-foe-${foe.creature}-ring`;
      group.add(rim, fill);
      this.root.add(group);
      this.#rings.set(foe.creature, ring = { group, fill });
    }
    const { centre, radius, fill } = foe.ring;
    ring.group.visible = true;
    ring.group.position.set(centre[0]!, centre[1]! + RING_LIFT, centre[2]!);
    ring.group.scale.setScalar(radius);
    ring.fill.scale.setScalar(Math.max(0.01, fill));
  }

  #bones(capsules: readonly number[][], colour: THREE.Color): void {
    for (const [ax, ay, az, bx, by, bz, radius] of capsules) {
      this.#capsule(this.#a.set(ax!, ay!, az!), this.#b.set(bx!, by!, bz!), radius!, colour);
    }
  }

  #body(fighter: FightSkeleton, tick: number, colour: THREE.Color, weapon: FightWeapon | undefined, showBones: boolean): void {
    const { player, parts, shieldModel } = fighter;
    if (showBones) this.#bones(parts.capsules, colour);
    const kind = weapon?.kind ?? "blade";
    const bow = kind === "bow";
    // Hands without a fight weapon have no weapon line: nothing is drawn in them. A bow is held in the off hand.
    if (parts.weapon && !this.#lineModel(fighter, tick, 0, parts.weapon, bow ? parts.off : parts.hand, bow ? parts.offArm : null)) {
      this.#weapon(parts.weapon, bow ? null : parts.hand, kind);
    }
    if (parts.weapon2 && !this.#lineModel(fighter, tick, 1, parts.weapon2, parts.off, null)) {
      this.#weapon(parts.weapon2, parts.off, kind);
    }
    if (parts.shield && !this.#shieldModel(player, shieldModel, parts.shield, parts.offArm)) {
      const { centre, normal, radius } = parts.shield;
      this.#turn.setFromUnitVectors(UP, this.#axis.set(normal[0]!, normal[1]!, normal[2]!).normalize());
      this.#discs.add(this.#a.set(centre[0]!, centre[1]!, centre[2]!), this.#turn, this.#scale.set(radius, 0.04, radius), IRON);
    }
  }

  /** The loaded model of item `key`, or null while it loads or when it is not to be had; the first ask starts loading it. */
  #model(key: string): EquipmentModel | null {
    const known = this.#models.get(key);
    if (known === undefined) {
      if (!this.#source) {
        this.#models.set(key, "failed");
        return null;
      }
      this.#models.set(key, "loading");
      this.#source(key).then((model) => { this.#models.set(key, model); }, (error: unknown) => {
        this.#models.set(key, "failed");
        console.info(`The fresh fighters draw ${key} as a plain weapon: its model did not load.`, error);
      });
      return null;
    }
    return typeof known === "string" ? null : known;
  }

  /** `player`'s copy of `model` (item `key`) in `slot`, made when the fighter first holds that item there. */
  #hold(player: number, slot: Slot, key: string, model: EquipmentModel): Held {
    let slots = this.#held.get(player);
    if (!slots) this.#held.set(player, slots = [null, null, null]);
    let held = slots[slot] ?? null;
    if (held?.key !== key) {
      if (held) this.root.remove(held.holder);
      const holder = new THREE.Group();
      holder.name = `fresh-fighter-${player}-${SLOTS[slot]}`;
      holder.matrixAutoUpdate = false;
      const copy = model.skinned ? cloneSkinned(model.scene) : model.scene.clone();
      copy.traverse((object) => {
        // Its own bounds are the item's at rest; it is few triangles and always beside its fighter.
        object.frustumCulled = false;
        // Lit as the world's other models are (#600): one lit material per material of the item, shared by its copies.
        if (object instanceof THREE.Mesh) {
          object.material = Array.isArray(object.material) ? object.material.map(litMaterial) : litMaterial(object.material);
        }
      });
      holder.add(copy);
      this.root.add(holder);
      slots[slot] = held = { key, holder, scale: 1, update: 0, edge: new THREE.Vector3(), tick: null };
      this.#built += 1;
    }
    return held;
  }

  /** The plain weapon's side for its head: up from the line `along`. */
  #upFrom(along: THREE.Vector3, out: THREE.Vector3): THREE.Vector3 {
    const side = this.#side.copy(along).cross(UP);
    if (side.lengthSq() < 1e-4) side.set(1, 0, 0);
    return out.copy(side.normalize()).cross(along).normalize();
  }

  /**
   * The way the zone swept `fighter`'s weapon line `slot` through this tick's cut, square to the line `along` (the
   * line now, `line`), into `out`; false in a tick without a cut of that weapon, or when it only thrust along itself.
   */
  #cut(fighter: FightSkeleton | FoeSkeleton, slot: 0 | 1, line: Line, along: THREE.Vector3, out: THREE.Vector3): boolean {
    const { swept } = fighter;
    const lines = "sweptLines" in fighter ? Math.max(1, fighter.sweptLines) : 1;
    const samples = Math.floor(swept.length / lines);
    if (samples < 2) return false;
    let index: number = slot;
    if (lines === 1) {
      // One limb cut: this weapon, the other one, or the off arm. It is this weapon when the last line swept lies
      // along it, and nearer to it than to the other weapon.
      const [base, tip] = swept[samples - 1]!;
      const apart = (other: Line) => Math.hypot(base[0]! - other[0][0]!, base[1]! - other[0][1]!, base[2]! - other[0][2]!);
      const direction = this.#d.set(tip[0]! - base[0]!, tip[1]! - base[1]!, tip[2]! - base[2]!).normalize();
      const other = "player" in fighter ? (slot === 0 ? fighter.parts.weapon2 : fighter.parts.weapon) : null;
      if (direction.dot(along) < 0.98 || apart(line) > 0.3 || (other && apart(other) < apart(line))) return false;
      index = 0;
    } else if (slot >= lines) {
      return false;
    }
    const first = swept[index]![1];
    const last = swept[(samples - 1) * lines + index]![1];
    out.set(last[0]! - first[0]!, last[1]! - first[1]!, last[2]! - first[2]!);
    out.addScaledVector(along, -out.dot(along));
    if (out.lengthSq() < CUT_TRAVEL * CUT_TRAVEL) return false;
    out.normalize();
    return true;
  }

  /**
   * Which way `held`'s edge or head (+X) faces about its line `along`, into `x`: up from the line, as the plain
   * weapon's head, until the fighter cuts; a cut turns it into the way the zone sweeps the line (`cut`), a step each
   * tick; between cuts it stays as the last cut left it, carried with the line.
   */
  #roll(held: Held, along: THREE.Vector3, cut: THREE.Vector3 | null, tick: number, x: THREE.Vector3): void {
    const edge = held.edge;
    edge.addScaledVector(along, -edge.dot(along));
    if (held.tick === null || edge.lengthSq() < 1e-6) this.#upFrom(along, edge);
    else edge.normalize();
    if (cut && held.tick !== tick) {
      const angle = edge.angleTo(cut);
      if (angle <= ROLL_STEP) edge.copy(cut);
      else edge.applyAxisAngle(along, Math.sign(x.copy(edge).cross(cut).dot(along)) * ROLL_STEP || ROLL_STEP).normalize();
    }
    held.tick = tick;
    x.copy(edge);
  }

  /**
   * Places `held` with its grip at `grip`, its +X, +Y and +Z along the unit axes `x`, `y` and `z`, scaled by `scale`
   * about the grip.
   */
  #fit(held: Held, model: EquipmentModel, grip: THREE.Vector3, x: THREE.Vector3, y: THREE.Vector3, z: THREE.Vector3, scale: number): void {
    this.#place.makeBasis(x, y, z).scale(this.#scale.setScalar(scale)).setPosition(grip);
    held.holder.matrix.multiplyMatrices(this.#place, model.gripInverse);
    held.holder.matrixWorldNeedsUpdate = true;
    held.scale = scale;
    held.update = this.#update;
    this.#placed += 1;
  }

  /**
   * `fighter`'s weapon item's own model on the zone's weapon `line` (#1910), held at `grip` (the hand on that line):
   * its +Y along the line from base to tip, scaled about the grip so its tip meets the line's tip, and turned about
   * the line so its edge or head (+X) faces the way it cuts ({@link FreshFighters.#roll}). A bow (`offArm` given)
   * turns its back (+Z) along the forearm that holds it out, so its string is toward the fighter. False when the item
   * names no model or its model is not loaded: the plain weapon is drawn instead.
   */
  #lineModel(fighter: FightSkeleton | FoeSkeleton, tick: number, slot: 0 | 1, line: Line, grip: readonly number[], offArm: Line | null): boolean {
    const player = "player" in fighter ? fighter.player : -fighter.creature;
    const key = fighter.weaponModel;
    const model = key ? this.#model(key) : null;
    if (!key || !model) return false;
    const base = this.#a.set(line[0][0]!, line[0][1]!, line[0][2]!);
    const tip = this.#b.set(line[1][0]!, line[1][1]!, line[1][2]!);
    const along = this.#along.copy(tip).sub(base);
    const length = along.length();
    if (length < 1e-4) return false;
    along.divideScalar(length);
    const at = this.#c.set(grip[0]!, grip[1]!, grip[2]!);
    if ("crossbow" in fighter && fighter.crossbow) {
      // The stock runs along local +Z from the trigger hand toward the supporting hand.
      const x = this.#x.crossVectors(UP, along);
      if (x.lengthSq() < 1e-6) x.set(1, 0, 0);
      x.normalize();
      this.#fit(this.#hold(player, slot, key, model), model, at, x, this.#z.crossVectors(along, x), along, 1);
      return true;
    }
    const reach = this.#d.copy(tip).sub(at).dot(along);
    if (reach < 1e-4) return false;
    const held = this.#hold(player, slot, key, model);
    const x = this.#x;
    const z = this.#z;
    if (offArm) {
      // The forearm holds the bow out: square to the stave, the bow's back faces along it.
      z.set(offArm[1][0]! - offArm[0][0]!, offArm[1][1]! - offArm[0][1]!, offArm[1][2]! - offArm[0][2]!);
      z.addScaledVector(along, -z.dot(along));
      if (z.lengthSq() < 1e-6) z.copy(along).cross(UP);
      if (z.lengthSq() < 1e-6) z.set(0, 0, 1);
      z.normalize();
      x.copy(along).cross(z);
    } else {
      this.#roll(held, along, this.#cut(fighter, slot, line, along, z) ? z : null, tick, x);
      z.copy(x).cross(along);
    }
    this.#fit(held, model, at, x, along, z, reach / model.reach);
    return true;
  }

  /**
   * The item `key`'s own model on the zone's shield disc (#1910): its grip at the disc's centre, its face (+Z) along
   * the disc's normal and its top (+Y) up, or along the forearm for a shield held flat. It keeps its own size: no rule
   * reads the disc's radius. False when the item names no model or it is not loaded: the disc is drawn instead.
   */
  #shieldModel(player: number, key: string | null, shield: NonNullable<FightSkeleton["parts"]["shield"]>, offArm: Line): boolean {
    const model = key ? this.#model(key) : null;
    if (!key || !model) return false;
    const z = this.#z.set(shield.normal[0]!, shield.normal[1]!, shield.normal[2]!);
    if (z.lengthSq() < 1e-6) return false;
    z.normalize();
    const y = this.#along.copy(UP).addScaledVector(z, -z.y);
    if (y.lengthSq() < 0.05) {
      y.set(offArm[0][0]! - offArm[1][0]!, offArm[0][1]! - offArm[1][1]!, offArm[0][2]! - offArm[1][2]!);
      y.addScaledVector(z, -y.dot(z));
      if (y.lengthSq() < 1e-6) y.set(1, 0, 0).addScaledVector(z, -z.x);
    }
    y.normalize();
    const x = this.#x.copy(y).cross(z);
    this.#fit(this.#hold(player, 2, key, model), model, this.#c.set(shield.centre[0]!, shield.centre[1]!, shield.centre[2]!), x, y, z, 1);
    return true;
  }

  /**
   * One weapon as it is, on the zone's line from base to tip: a blade with its guard just past the `grip` hand, an axe
   * with its head, a mace as a haft with its heavy head at the end, a pole, a wand with its tip, a bow as its stave.
   */
  #weapon(line: Line, grip: readonly number[] | null, kind: string): void {
    const base = this.#a.set(line[0][0]!, line[0][1]!, line[0][2]!);
    const tip = this.#b.set(line[1][0]!, line[1][1]!, line[1][2]!);
    const along = this.#along.copy(tip).sub(base);
    const length = along.length();
    if (length < 1e-4) return;
    along.divideScalar(length);
    const side = this.#side.copy(along).cross(UP);
    if (side.lengthSq() < 1e-4) side.set(1, 0, 0);
    side.normalize();
    const colour = kind === "blade" ? STEEL : kind === "wand" ? ARCANE : WOOD;
    const radius = kind === "blade" ? (length > 1.2 ? 0.034 : 0.028) : kind === "wand" ? 0.018 : 0.026;
    this.#capsule(base, tip, radius, colour);
    if (kind === "wand") this.#balls.add(tip, IDENTITY, this.#scale.setScalar(0.045), ARCANE);
    if (kind === "blade" && grip) {
      const half = length > 1.2 ? 0.17 : length < 0.6 ? 0.07 : 0.11;
      const at = this.#c.set(grip[0]!, grip[1]!, grip[2]!).addScaledVector(along, 0.08);
      this.#capsule(this.#d.copy(at).addScaledVector(side, -half), at.addScaledVector(side, half), 0.02, IRON);
    }
    if (kind === "axe") {
      const edge = side.cross(along).normalize();
      const at = this.#c.copy(tip).addScaledVector(along, -0.1);
      this.#capsule(this.#d.copy(at).addScaledVector(edge, 0.03), at.addScaledVector(edge, 0.2), 0.065, STEEL);
    }
    if (kind === "mace") {
      // The head: a short thick iron piece round the end of the haft, ending at the tip.
      const head = MACE_HEAD;
      this.#capsule(this.#c.copy(tip).addScaledVector(along, -(0.04 + head)), this.#d.copy(tip).addScaledVector(along, -head), head, IRON);
    }
  }

  /**
   * Takes this tick's swept lines of a fighter or a foe (`id` in `keeping`) into the ribbon: each line joins the same
   * weapon's line of the sample before.
   */
  #sweep(
    keeping: Map<number, Kept>, id: number, weapon: number | null, swept: readonly unknown[], sweptLines: number,
    tick: number, seconds: number, tint: THREE.Color,
  ): void {
    let kept = keeping.get(id);
    if (!kept) {
      kept = { tick, weapon, last: null };
      keeping.set(id, kept);
    } else if (kept.tick === tick) {
      return;
    }
    const gap = tick - kept.tick;
    const lines = Math.max(1, sweptLines);
    let last = gap > 0 && gap <= RIBBON_GAP_TICKS && kept.weapon === weapon && kept.last?.length === lines ? kept.last : null;
    for (let sample = 0; sample + lines <= swept.length; sample += lines) {
      const now = swept.slice(sample, sample + lines) as unknown as Line[];
      if (last) {
        for (let index = 0; index < lines; index += 1) {
          this.#quads.push({ from: last[index]!, to: now[index]!, at: seconds, tint });
        }
      }
      last = now;
    }
    if (this.#quads.length > CAPACITY.quads) this.#quads.splice(0, this.#quads.length - CAPACITY.quads);
    kept.tick = tick;
    kept.weapon = weapon;
    kept.last = swept.length > 0 ? last : null;
  }

  #drawRibbon(seconds: number): void {
    const quads = this.#quads;
    // The ribbon's clock ran backwards (a playback sought back): what was swept after it is gone.
    let stale = 0;
    while (stale < quads.length && (seconds - quads[stale]!.at > RIBBON_SECONDS || quads[stale]!.at > seconds)) stale += 1;
    if (stale > 0) quads.splice(0, stale);
    const geometry = this.#ribbon.geometry;
    const position = geometry.getAttribute("position") as THREE.BufferAttribute;
    const colour = geometry.getAttribute("color") as THREE.BufferAttribute;
    const positions = position.array as Float32Array;
    const colours = colour.array as Float32Array;
    let at = 0;
    for (const quad of quads) {
      const strength = RIBBON_STRENGTH * Math.max(0, 1 - (seconds - quad.at) / RIBBON_SECONDS);
      const { from, to, tint } = quad;
      for (const corner of [from[0], from[1], to[1], from[0], to[1], to[0]]) {
        positions[at] = corner[0]!; positions[at + 1] = corner[1]!; positions[at + 2] = corner[2]!;
        colours[at] = tint.r * strength; colours[at + 1] = tint.g * strength; colours[at + 2] = tint.b * strength;
        at += 3;
      }
    }
    this.#ribbonDrawn = quads.length;
    geometry.setDrawRange(0, at / 3);
    if (at > 0) {
      position.needsUpdate = true;
      colour.needsUpdate = true;
    }
  }

  #capsule(a: THREE.Vector3, b: THREE.Vector3, radius: number, colour: THREE.Color): void {
    const axis = this.#axis.copy(b).sub(a);
    const length = axis.length();
    const turn = length >= 1e-4 ? this.#turn.setFromUnitVectors(UP, axis.divideScalar(length)) : IDENTITY;
    if (length >= 1e-4) {
      this.#rods.add(this.#centre.copy(a).add(b).multiplyScalar(0.5), turn, this.#scale.set(radius, length, radius), colour);
    }
    this.#balls.add(a, turn, this.#scale.setScalar(radius), colour);
    this.#balls.add(b, turn, this.#scale.setScalar(radius), colour);
  }
}
