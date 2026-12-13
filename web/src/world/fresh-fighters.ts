import * as THREE from "three";
import type { FightSkeleton, FightWeapon } from "../generated/mmorpg-wasm/mmorpg_wasm.js";
import { Batch, COLOURS } from "./stick-figures";

/**
 * The one drawer of a fighter under the fresh fighting rules (#1904, Atlas 5.2.i1896): everything it shows of a fighter
 * is the zone's own skeleton of this tick (`LocalZone.fightSkeletons`), the same capsules the zone is struck on and the
 * same weapon line it strikes with. The body is its ten capsules as solid rounded limbs, the weapon a rod on its line
 * through the hand (a blade with its guard, an axe or a mace with its head, a wand with its tip, a bow as its stave),
 * the shield its disc, and a cut leaves a ribbon between the lines the zone swept, fading in a fraction of a second.
 * Hands that hold no fight weapon (#1908: empty, or an item without moves) are drawn empty.
 *
 * Nothing here is timed, posed or placed by the page: no art model, clip, socket or item stands beside it (the world
 * view leaves those out for a fresh fighter, and the stick figures skip it), so the body, the weapon and the cut's
 * path cannot disagree. The look is the approved stick-figure demo's.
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
/** A mace head's radius, in metres: about the thickness its blows strike with. */
const MACE_HEAD = 0.085;
const UP = new THREE.Vector3(0, 1, 0);
const IDENTITY = new THREE.Quaternion();

type Line = readonly [readonly number[], readonly number[]];
/** One piece of a ribbon: the weapon's line at one sample and at the next, and when it was swept. */
type Quad = { from: Line; to: Line; at: number; tint: THREE.Color };
/** What is kept of a fighter between frames: the tick last read and the lines its cut ended that tick on. */
type Kept = { tick: number; weapon: number | null; last: Line[] | null };

export class FreshFighters {
  readonly root = new THREE.Group();
  readonly #weapons: () => readonly FightWeapon[];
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

  /** `weapons` are the fight weapons in index order (`fightWeapons()`), read when the first fighter is drawn. */
  constructor(weapons: () => readonly FightWeapon[]) {
    let known: readonly FightWeapon[] | null = null;
    this.#weapons = () => (known ??= weapons());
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

  /** Instances and ribbon pieces drawn by the last update: the `fresh-fighter-frame` work counters. */
  get drawn(): { instances: number; ribbon: number } {
    let instances = 0;
    for (const batch of this.#batches) instances += batch.count;
    return { instances, ribbon: this.#ribbonDrawn };
  }

  /**
   * Draws `fighters` as the zone has them at `tick` (metres), or nothing for null; `viewer` is the viewing player's ID
   * and `seconds` the world's clock, which a ribbon fades by. A tick is taken into the ribbons once, however many
   * frames show it.
   */
  update(fighters: readonly FightSkeleton[] | null, viewer: number, tick: number, seconds: number): void {
    for (const batch of this.#batches) batch.count = 0;
    this.#players.clear();
    for (const fighter of fighters ?? []) {
      this.#players.add(fighter.player);
      const weapon = fighter.weapon === null ? undefined : this.#weapons()[fighter.weapon];
      this.#body(fighter, fighter.player === viewer ? COLOURS.viewer : COLOURS.player, weapon);
      this.#sweep(fighter, tick, seconds, RIBBON_TINTS[weapon?.name ?? ""] ?? WHITE);
    }
    for (const player of this.#kept.keys()) {
      if (!this.#players.has(player)) this.#kept.delete(player);
    }
    for (const batch of this.#batches) batch.finish();
    this.#drawRibbon(seconds);
    this.root.visible = this.#players.size > 0 || this.#ribbonDrawn > 0;
  }

  #body({ parts }: FightSkeleton, colour: THREE.Color, weapon: FightWeapon | undefined): void {
    for (const [ax, ay, az, bx, by, bz, radius] of parts.capsules as readonly number[][]) {
      this.#capsule(this.#a.set(ax!, ay!, az!), this.#b.set(bx!, by!, bz!), radius!, colour);
    }
    const kind = weapon?.kind ?? "blade";
    // Hands without a fight weapon have no weapon line: nothing is drawn in them.
    if (parts.weapon) this.#weapon(parts.weapon, kind === "bow" ? null : parts.hand, kind);
    if (parts.weapon2) this.#weapon(parts.weapon2, parts.off, kind);
    if (parts.shield) {
      const { centre, normal, radius } = parts.shield;
      this.#turn.setFromUnitVectors(UP, this.#axis.set(normal[0]!, normal[1]!, normal[2]!).normalize());
      this.#discs.add(this.#a.set(centre[0]!, centre[1]!, centre[2]!), this.#turn, this.#scale.set(radius, 0.04, radius), IRON);
    }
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

  /** Takes this tick's swept lines into the ribbon: each line joins the same weapon's line of the sample before. */
  #sweep({ player, weapon, swept, sweptLines }: FightSkeleton, tick: number, seconds: number, tint: THREE.Color): void {
    let kept = this.#kept.get(player);
    if (!kept) {
      kept = { tick, weapon, last: null };
      this.#kept.set(player, kept);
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
