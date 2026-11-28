import * as THREE from "three";
import type { HitboxView } from "../generated/mmorpg-wasm/mmorpg_wasm.js";

/**
 * The hitbox debug overlay (#1311), `?hitboxes`: the browser's local zone's own hit geometry
 * (`LocalZone.hitboxDebug`, read from what the hit tests read), drawn as lines over the world.
 *
 * - **Bodies.** Each unit's collision box: players cyan, creatures green.
 * - **Strikes.** A winding basic strike's slash (#1315): the blade's swept ribbon the zone tests at
 *   its contact (a body within the slash's thickness of it is struck; the outer edge marks the
 *   thickness past the tips), aimed at the nearest unit ahead. A jumping strike's slam instead: a sector from the striker's feet out to
 *   its reach, its arc either side of the facing, from the feet to the top of its height band:
 *   yellow while it winds, red for a moment once it resolves.
 * - **Creature reach.** The front half-circle a creature's attack reaches its target's centre within (#1313):
 *   grey while it only fights, orange while an attack winds, red for a moment at its contact.
 *
 * Within [`RANGE_METRES`] of the viewer only. Drawn over everything, so a box inside a model
 * stays visible.
 */
const RANGE_METRES = 40;
const FLASH_MS = 350;
const ARC_SEGMENTS = 24;
const CIRCLE_SEGMENTS = 40;
const MAX_VERTICES = 60_000;

const COLOURS = {
  player: new THREE.Color("#34d4ff"),
  creature: new THREE.Color("#4cff6a"),
  other: new THREE.Color("#c0c0c0"),
  winding: new THREE.Color("#ffe14a"),
  contact: new THREE.Color("#ff3030"),
  reach: new THREE.Color("#8a8a8a"),
  bite: new THREE.Color("#ff9a2a"),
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
  update(view: HitboxView, viewer: readonly number[], now: number): void {
    const lines = this.#lines;
    lines.count = 0;
    const near = (point: readonly number[]) => Math.hypot(point[0]! - viewer[0]!, point[2]! - viewer[2]!) <= RANGE_METRES;
    for (const body of view.bodies) {
      if (!near(body.centre)) continue;
      box(lines, body.centre, body.half, body.kind === "player" ? COLOURS.player : body.kind === "creature" ? COLOURS.creature : COLOURS.other);
    }
    const current = new Map<string, Flash>();
    for (const strike of view.strikes) {
      if (!near(strike.feet)) continue;
      const draw = (into: LineBuffer, colour: THREE.Color) => {
        if (strike.slash.length > 0) {
          slash(into, strike.slash, strike.slashRadius, colour);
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
      draw(lines, COLOURS.winding);
      current.set(`strike-${strike.player}`, { key: `strike-${strike.player}`, until: 0, draw });
    }
    for (const bite of view.bites) {
      if (!near(bite.centre)) continue;
      const draw = (into: LineBuffer, colour: THREE.Color) =>
        sector(into, bite.centre, bite.centre[1]!, bite.facing, bite.reach, bite.halfArc, colour);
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
