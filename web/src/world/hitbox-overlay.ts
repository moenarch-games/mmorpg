import * as THREE from "three";
import { fightJoints } from "./units/fight-rig";
import type { FightSkeleton, FoeSkeleton, HitboxView } from "../generated/mmorpg-wasm/mmorpg_wasm.js";

/**
 * The hitbox debug overlay (#1311), `?hitboxes`: the browser's local zone's own hit geometry
 * (`LocalZone.hitboxDebug`, read from what the hit tests read), drawn as lines over the world.
 *
 * - **Bodies.** Each unit's hurt volumes (#1539), the head, torso and limb capsules every attack
 *   lands on, turned to its facing and posed: players cyan, creatures green; and its collision box,
 *   which only moves it, faint.
 * - **Strikes.** A winding basic strike's slash (#1315): the blade's swept ribbon the zone tests at
 *   its contact (a body within the slash's thickness of it is struck; the outer edge marks the
 *   thickness past the tips), aimed at the nearest unit ahead. It follows the cut tick by tick
 *   (#1603): the frames the blade has passed bright, the rest of the cut still ahead of it dim, so
 *   the ribbon grows with the drawn weapon toward the contact. A jumping strike's slam instead: a sector from the striker's feet out to
 *   its reach, its arc either side of the facing, from the feet to the top of its height band:
 *   yellow while it winds, red for a moment once it resolves.
 * - **Creature reach.** The front half-circle within which a creature begins its attack at its target's
 *   centre (#1313), and the ball of its striking part at its attack's contact pose (#1539), which
 *   lands if it meets a volume: grey while it only fights, orange while an attack winds, red for a
 *   moment at its contact.
 *
 * Within [`RANGE_METRES`] of the viewer only. Drawn over everything, so a box inside a model
 * stays visible.
 */
const RANGE_METRES = 40;
const FLASH_MS = 350;
const ARC_SEGMENTS = 24;
const CIRCLE_SEGMENTS = 40;
const RING_SEGMENTS = 12;
const MAX_VERTICES = 60_000;

const COLOURS = {
  player: new THREE.Color("#34d4ff"),
  creature: new THREE.Color("#4cff6a"),
  resident: new THREE.Color("#48f1dd"),
  joint: new THREE.Color("#ffbb38"),
  other: new THREE.Color("#c0c0c0"),
  winding: new THREE.Color("#ffe14a"),
  ahead: new THREE.Color("#6e5f22"),
  contact: new THREE.Color("#ff3030"),
  reach: new THREE.Color("#8a8a8a"),
  bite: new THREE.Color("#ff9a2a"),
  collision: new THREE.Color("#3d4a52"),
};

type Flash = { key: string; until: number; draw: (lines: LineBuffer, colour: THREE.Color) => void };

class LineBuffer {
  readonly positions = new Float32Array(MAX_VERTICES * 3);
  readonly colours = new Float32Array(MAX_VERTICES * 3);
  count = 0;

  segment(a: readonly number[], b: readonly number[], colour: THREE.Color): void {
    if (this.count + 2 > MAX_VERTICES) return;
    for (const point of [a, b]) {
      this.positions.set(point.slice(0, 3), this.count * 3);
      this.colours.set([colour.r, colour.g, colour.b], this.count * 3);
      this.count += 1;
    }
  }
}

const rigJoints = new WeakMap<THREE.Object3D, THREE.Object3D[]>();

/** Compare the dressed rig (amber) with the zone's volumes (teal). Use the
 * actual bone hierarchy, skipping twist bones and clothing attachments. */
function skeleton(lines: LineBuffer, model: THREE.Object3D): void {
  model.updateWorldMatrix(true, true);
  const points = new Map<THREE.Object3D, number[]>();
  let joints = rigJoints.get(model);
  if (!joints) {
    joints = fightJoints.map(name => model.getObjectByName(name)).filter(node => node !== undefined);
    rigJoints.set(model, joints);
  }
  for (const joint of joints) {
    points.set(joint, new THREE.Vector3().setFromMatrixPosition(joint.matrixWorld).toArray());
  }
  for (const [joint, p] of points) {
    let parent = joint.parent;
    while (parent && !points.has(parent)) parent = parent.parent;
    if (parent) lines.segment(points.get(parent)!, p, COLOURS.joint);
    for (let axis = 0; axis < 3; axis++) {
      const a = [...p], b = [...p];
      a[axis] = p[axis]! - 0.025;
      b[axis] = p[axis]! + 0.025;
      lines.segment(a, b, COLOURS.joint);
    }
  }
}

function box(lines: LineBuffer, centre: readonly number[], half: readonly number[], colour: THREE.Color): void {
  const [cx, cy, cz] = centre as [number, number, number];
  const [hx, hy, hz] = half as [number, number, number];
  const corner = (i: number) => [cx + (i & 1 ? hx : -hx), cy + (i & 2 ? hy : -hy), cz + (i & 4 ? hz : -hz)];
  for (const [a, b] of [[0, 1], [2, 3], [4, 5], [6, 7], [0, 2], [1, 3], [4, 6], [5, 7], [0, 4], [1, 5], [2, 6], [3, 7]]) {
    lines.segment(corner(a!), corner(b!), colour);
  }
}

/** A sector at height `y` from `apex`: its facing `facing` (0 toward +Z, a quarter toward +X), `reach` and `half` arc. */
function sector(lines: LineBuffer, apex: readonly number[], y: number, facing: number, reach: number, half: number, colour: THREE.Color): void {
  const point = (angle: number) => [apex[0]! + Math.sin(angle) * reach, y, apex[2]! + Math.cos(angle) * reach];
  const start = [apex[0]!, y, apex[2]!];
  if (half >= Math.PI - 1e-3) {
    circle(lines, start, reach, colour);
    return;
  }
  lines.segment(start, point(facing - half), colour);
  lines.segment(start, point(facing + half), colour);
  for (let i = 0; i < ARC_SEGMENTS; i += 1) {
    const a = facing - half + (2 * half * i) / ARC_SEGMENTS;
    const b = facing - half + (2 * half * (i + 1)) / ARC_SEGMENTS;
    lines.segment(point(a), point(b), colour);
  }
}

/**
 * A slash (#1315): the blade's segment each frame, joined grip to grip and tip to tip into the
 * swept ribbon, with its reach past the tips (the slash's thickness) as an outer edge.
 */
function slash(lines: LineBuffer, segments: readonly (readonly number[])[], radius: number, colour: THREE.Color): void {
  let previous: { grip: number[]; tip: number[]; edge: number[] } | null = null;
  segments.forEach((segment, index) => {
    const grip = segment.slice(0, 3), tip = segment.slice(3, 6);
    const along = tip.map((value, axis) => value - grip[axis]!);
    const length = Math.hypot(...along) || 1;
    const edge = tip.map((value, axis) => value + (along[axis]! / length) * radius);
    if (index % 2 === 0 || index === segments.length - 1) lines.segment(grip, tip, colour);
    if (previous) {
      lines.segment(previous.grip, grip, colour);
      lines.segment(previous.tip, tip, colour);
      lines.segment(previous.edge, edge, colour);
    }
    previous = { grip, tip, edge };
  });
}


/** A ring of `radius` about `centre` in the plane spanned by unit vectors `u` and `v`. */
function ring(lines: LineBuffer, centre: readonly number[], u: readonly number[], v: readonly number[], radius: number, colour: THREE.Color): void {
  const point = (angle: number) => centre.map((value, axis) => value + (Math.cos(angle) * u[axis]! + Math.sin(angle) * v[axis]!) * radius);
  for (let i = 0; i < RING_SEGMENTS; i += 1) {
    lines.segment(point((Math.PI * 2 * i) / RING_SEGMENTS), point((Math.PI * 2 * (i + 1)) / RING_SEGMENTS), colour);
  }
}

/** Two unit vectors perpendicular to `axis` and each other. */
function across(axis: readonly number[]): [number[], number[]] {
  const length = Math.hypot(...axis);
  if (length < 1e-6) return [[1, 0, 0], [0, 0, 1]];
  const w = axis.map((value) => value / length);
  const helper = Math.abs(w[1]!) < 0.9 ? [0, 1, 0] : [1, 0, 0];
  const cross = (a: readonly number[], b: readonly number[]) => [a[1]! * b[2]! - a[2]! * b[1]!, a[2]! * b[0]! - a[0]! * b[2]!, a[0]! * b[1]! - a[1]! * b[0]!];
  const u = cross(w, helper);
  const ul = Math.hypot(...u);
  const un = u.map((value) => value / ul);
  return [un, cross(w, un)];
}

/** A ball: three rings about its centre. */
function ball(lines: LineBuffer, centre: readonly number[], radius: number, colour: THREE.Color): void {
  ring(lines, centre, [1, 0, 0], [0, 0, 1], radius, colour);
  ring(lines, centre, [1, 0, 0], [0, 1, 0], radius, colour);
  ring(lines, centre, [0, 1, 0], [0, 0, 1], radius, colour);
}

/**
 * A hurt volume (#1539): a capsule between `a` and `b` of `radius`, drawn as a ring at each end
 * and its middle with four lines along it; a ball where its ends meet.
 */
function capsule(lines: LineBuffer, a: readonly number[], b: readonly number[], radius: number, colour: THREE.Color): void {
  const axis = b.map((value, index) => value - a[index]!);
  if (Math.hypot(...axis) < 1e-3) {
    ball(lines, a, radius, colour);
    return;
  }
  const [u, v] = across(axis);
  const middle = a.map((value, index) => (value + b[index]!) / 2);
  for (const centre of [a, middle, b]) ring(lines, centre, u, v, radius, colour);
  for (const [s, t] of [[1, 0], [0, 1], [-1, 0], [0, -1]] as const) {
    const offset = u.map((value, index) => (value * s + v[index]! * t) * radius);
    lines.segment(a.map((value, index) => value + offset[index]!), b.map((value, index) => value + offset[index]!), colour);
  }
  // The caps' outlines along the axis.
  const w = axis.map((value) => value / Math.hypot(...axis));
  for (const [end, sign] of [[a, -1], [b, 1]] as const) {
    lines.segment(end.map((value, index) => value + u[index]! * radius), end.map((value, index) => value + w[index]! * sign * radius), colour);
    lines.segment(end.map((value, index) => value - u[index]! * radius), end.map((value, index) => value + w[index]! * sign * radius), colour);
  }
}

function circle(lines: LineBuffer, centre: readonly number[], radius: number, colour: THREE.Color): void {
  for (let i = 0; i < CIRCLE_SEGMENTS; i += 1) {
    const a = (Math.PI * 2 * i) / CIRCLE_SEGMENTS;
    const b = (Math.PI * 2 * (i + 1)) / CIRCLE_SEGMENTS;
    lines.segment(
      [centre[0]! + Math.sin(a) * radius, centre[1]!, centre[2]! + Math.cos(a) * radius],
      [centre[0]! + Math.sin(b) * radius, centre[1]!, centre[2]! + Math.cos(b) * radius],
      colour,
    );
  }
}

export class HitboxOverlay {
  readonly root = new THREE.Group();
  readonly #lines = new LineBuffer();
  readonly #geometry = new THREE.BufferGeometry();
  readonly #mesh: THREE.LineSegments;
  /** The shapes drawn last frame, to flash a strike or bite once it resolves. */
  #previous = new Map<string, Flash>();
  #flashes: Flash[] = [];

  constructor() {
    this.root.name = "hitbox-debug";
    this.#geometry.setAttribute("position", new THREE.BufferAttribute(this.#lines.positions, 3).setUsage(THREE.DynamicDrawUsage));
    this.#geometry.setAttribute("color", new THREE.BufferAttribute(this.#lines.colours, 3).setUsage(THREE.DynamicDrawUsage));
    const material = new THREE.LineBasicMaterial({ vertexColors: true, depthTest: false, depthWrite: false, transparent: true });
    this.#mesh = new THREE.LineSegments(this.#geometry, material);
    this.#mesh.frustumCulled = false;
    this.#mesh.renderOrder = 10_000;
    this.root.add(this.#mesh);
    this.root.visible = false;
  }

  /** Hides the overlay (no view, or `?hitboxes` off). */
  hide(): void {
    this.root.visible = false;
  }

  /** Draws `view` round `viewer` (metres) at `now` (ms). */
  update(view: HitboxView, viewer: readonly number[], now: number, resident?: (id: number) => THREE.Object3D | null): void {
    const lines = this.#lines;
    lines.count = 0;
    const near = (point: readonly number[]) => Math.hypot(point[0]! - viewer[0]!, point[2]! - viewer[2]!) <= RANGE_METRES;
    for (const body of view.bodies) {
      if (!near(body.centre)) continue;
      const model = body.kind === "npc" ? resident?.(body.id) : null;
      if (body.kind === "npc" && resident && !model) continue;
      // The movement box only moves the unit: faint, trimmed by its posture (#1605) and narrowed
      // in wolf form (#1692). Its head, torso and limbs take the hits (#1539).
      const [below, above, side = 0] = body.trim;
      const centre = [body.centre[0]!, body.centre[1]! + (below - above) / 2, body.centre[2]!];
      const half = [body.half[0]! - side, body.half[1]! - (below + above) / 2, body.half[2]! - side];
      box(lines, centre, half, COLOURS.collision);
      const colour = body.kind === "player" ? COLOURS.player : body.kind === "creature" ? COLOURS.creature : COLOURS.other;
      for (const volume of body.volumes) capsule(lines, volume.ends[0], volume.ends[1], volume.radius, model ? COLOURS.resident : colour);
      if (model) skeleton(lines, model);
    }
    const current = new Map<string, Flash>();
    for (const strike of view.strikes) {
      if (!near(strike.feet)) continue;
      // A flash at the contact draws the whole cut it tested.
      const draw = (into: LineBuffer, colour: THREE.Color, swept = strike.slash.length) => {
        if (strike.slash.length > 0) {
          if (swept < strike.slash.length) slash(into, strike.slash, strike.slashRadius, COLOURS.ahead);
          if (swept > 0) slash(into, strike.slash.slice(0, swept), strike.slashRadius, colour);
          return;
        }
        // The band reaches below the feet (a crouched foe), but a sector under the ground reads as
        // displaced: draw it from the feet (or the band's bottom, if above them) up to its top,
        // joined at the apex and the arc's ends.
        const low = strike.feet[1]! + Math.max(strike.band[0]!, 0);
        const high = strike.feet[1]! + strike.band[1]!;
        sector(into, strike.feet, low, strike.facing, strike.reach, strike.halfWidth, colour);
        sector(into, strike.feet, high, strike.facing, strike.reach, strike.halfWidth, colour);
        if (strike.halfWidth < Math.PI - 1e-3) {
          for (const angle of [strike.facing - strike.halfWidth, 0, strike.facing + strike.halfWidth]) {
            const radius = angle === 0 ? 0 : strike.reach;
            const x = strike.feet[0]! + Math.sin(angle) * radius;
            const z = strike.feet[2]! + Math.cos(angle) * radius;
            into.segment([x, low, z], [x, high, z], colour);
          }
        }
      };
      draw(lines, COLOURS.winding, strike.sweptFrames);
      current.set(`strike-${strike.player}`, { key: `strike-${strike.player}`, until: 0, draw });
    }
    for (const bite of view.bites) {
      if (!near(bite.centre)) continue;
      const draw = (into: LineBuffer, colour: THREE.Color) => {
        sector(into, bite.centre, bite.centre[1]!, bite.facing, bite.reach, bite.halfArc, colour);
        // The striking part's ball at its contact pose (#1539): it lands where it meets a volume.
        if (bite.blowCentre) ball(into, bite.blowCentre, bite.blowRadius, colour);
      };
      draw(lines, bite.contactTicks === null ? COLOURS.reach : COLOURS.bite);
      if (bite.contactTicks !== null) {
        current.set(`bite-${bite.creature}`, { key: `bite-${bite.creature}`, until: 0, draw });
      }
    }
    // A strike or attack that wound up last frame and is gone now has resolved: flash it red.
    for (const [key, flash] of this.#previous) {
      if (!current.has(key)) this.#flashes.push({ ...flash, until: now + FLASH_MS });
    }
    this.#previous = current;
    this.#flashes = this.#flashes.filter((flash) => flash.until > now);
    for (const flash of this.#flashes) flash.draw(lines, COLOURS.contact);
    this.#publish();
  }

  /** The exact fresh fight sample, including the volume tested on the bite tick.
   * A seek replaces all lines so a previous tick can never leave a hit behind. */
  combat(fighters: readonly FightSkeleton[] | null, foes: readonly FoeSkeleton[] | null): number {
    const lines = this.#lines;
    lines.count = 0;
    const bone = (segment: readonly number[], colour: THREE.Color) => {
      const a = segment.slice(0, 3), b = segment.slice(3, 6);
      lines.segment(a, b, colour);
      capsule(lines, a, b, segment[6]!, colour);
    };
    for (const { parts, swept, sweepRadius } of fighters ?? []) {
      for (const segment of parts.capsules) bone(segment, COLOURS.player);
      if (parts.weapon) lines.segment(parts.weapon[0], parts.weapon[1], COLOURS.player);
      for (const [a, b] of swept) capsule(lines, a, b, sweepRadius, COLOURS.winding);
    }
    for (const foe of foes ?? []) {
      for (const segment of foe.capsules) bone(segment, COLOURS.creature);
      for (const [a, b] of foe.swept) lines.segment(a, b, COLOURS.winding);
      if (foe.bite) bone(foe.bite, COLOURS.contact);
    }
    this.#publish();
    return lines.count;
  }

  #publish(): void {
    const lines = this.#lines;
    const position = this.#geometry.getAttribute("position") as THREE.BufferAttribute;
    const colour = this.#geometry.getAttribute("color") as THREE.BufferAttribute;
    position.needsUpdate = true;
    colour.needsUpdate = true;
    position.clearUpdateRanges();
    position.addUpdateRange(0, lines.count * 3);
    colour.clearUpdateRanges();
    colour.addUpdateRange(0, lines.count * 3);
    this.#geometry.setDrawRange(0, lines.count);
    this.root.visible = true;
  }
}
