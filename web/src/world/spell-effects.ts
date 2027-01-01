import * as THREE from "three";
import { LitMaterial, ParticleEmitter } from "@moritzbrantner/three-lighting";
import { wasm } from "../wasm";
import { emitterDescription, spriteTexture, type SharedEmitter, type SpriteName } from "./particle-sprites";

/**
 * What the spells show beside their bundle's pieces on the WebGL 2 page: particles, glowing shapes and ground marks, and
 * the light they cast. The shared Rust presenter says what bursts where and lays out the shapes
 * (`mmorpg_presentation::units::spell_fx`, `mmorpg-wasm`'s `takeSpells`); the particles run on three-lighting's CPU port
 * of render-engine's emitters, with the same descriptions and seeds as the native and WebGPU world's.
 */

/** render-engine's fixed particle step (`graphics/particles.rs`), and the most one frame runs. */
const STEP_SECONDS = 1 / 60;
const MAX_STEPS_PER_FRAME = 3;
/** Floats of one burst (kind, count, model) and of one light, as `staticScenePointLights` lays it out. */
const BURST_FLOATS = 18;
const LIGHT_FLOATS = 8;
/** The lights the page's spells may cast at once: always this many, dark while unused, so no light compiles a new program. */
export const SPELL_LIGHTS = 2;
/** Frames the emitters stay in the scene without particles, so entering the world compiles their programs. */
const WARM_FRAMES = 60;

/** Work of the last `update`, for tests and the frame profile. */
export type SpellEffectsWork = { bursts: number; alive: number; triangles: number; steps: number };

export class SpellEffects {
  readonly root = new THREE.Group();
  readonly #describe: () => string;
  readonly #sprite: (sprite: SpriteName) => THREE.Texture;
  #emitters: ParticleEmitter[] | null = null;
  readonly #glow: THREE.Mesh<THREE.BufferGeometry, LitMaterial>;
  readonly #matrix = new THREE.Matrix4();
  readonly #lights = new Float32Array(SPELL_LIGHTS * LIGHT_FLOATS);
  #remainder = 0;
  #frames = 0;
  work: SpellEffectsWork = { bursts: 0, alive: 0, triangles: 0, steps: 0 };

  constructor(describe: () => string = () => wasm.spellEmitters(), sprite: (sprite: SpriteName) => THREE.Texture = spriteTexture) {
    this.root.name = "spell-effects";
    this.#describe = describe;
    this.#sprite = sprite;
    const geometry = new THREE.BufferGeometry();
    grow(geometry, "position", 3, 1);
    grow(geometry, "normal", 3, 1);
    grow(geometry, "color", 4, 1);
    geometry.setIndex(new THREE.BufferAttribute(new Uint32Array(3), 1));
    this.#glow = new THREE.Mesh(geometry, new LitMaterial({ baseColor: [1, 1, 1], alphaMode: "blend", unlit: true, doubleSided: true }));
    this.#glow.name = "spell-glow";
    this.#glow.frustumCulled = false;
    this.root.add(this.#glow);
  }

  #made(): ParticleEmitter[] {
    if (!this.#emitters) {
      this.#emitters = (JSON.parse(this.#describe()) as SharedEmitter[]).map((shared) => {
        const emitter = new ParticleEmitter(emitterDescription(shared, this.#sprite));
        emitter.frustumCulled = false;
        this.root.add(emitter);
        return emitter;
      });
    }
    return this.#emitters;
  }

  /** Spawns and draws the frame's `spells` (`takeSpells`' stream) and moves the particles by `deltaSeconds`. */
  update(spells: Float32Array, deltaSeconds: number): void {
    const emitters = this.#made();
    const work: SpellEffectsWork = { bursts: 0, alive: 0, triangles: 0, steps: 0 };
    this.work = work;
    const [bursts, vertices, indices, lights] = spells.length > 0 ? [spells[0]!, spells[1]!, spells[2]!, spells[3]!] : [0, 0, 0, 0];
    let at = 4;
    for (let index = 0; index < bursts; index += 1, at += BURST_FLOATS) {
      const emitter = emitters[spells[at]!];
      if (!emitter) { continue; }
      emitter.burst(spells[at + 1]!, this.#matrix.fromArray(spells, at + 2));
      this.#place(emitter, spells, at + 2);
      work.bursts += 1;
    }
    this.#shape(spells, at, vertices, indices);
    work.triangles = indices / 3;
    at += vertices * 7 + indices;
    this.#lights.fill(0);
    this.#lights.set(spells.subarray(at, at + Math.min(lights, SPELL_LIGHTS) * LIGHT_FLOATS));
    this.#remainder = Math.min(this.#remainder + Math.max(0, Math.min(deltaSeconds, 0.05)), MAX_STEPS_PER_FRAME * STEP_SECONDS);
    const spawned = new Set<ParticleEmitter>();
    for (let index = 0, from = 4; index < bursts; index += 1, from += BURST_FLOATS) {
      const emitter = emitters[spells[from]!];
      if (emitter) { spawned.add(emitter); }
    }
    while (this.#remainder >= STEP_SECONDS) {
      this.#remainder -= STEP_SECONDS;
      work.steps += 1;
      // An emitter at rest with nothing to spawn has nothing to move.
      for (const emitter of emitters) {
        if (emitter.aliveCount > 0 || spawned.has(emitter) || this.#waiting.has(emitter)) { emitter.step(STEP_SECONDS); }
      }
      spawned.clear();
      this.#waiting.clear();
    }
    for (const emitter of spawned) { this.#waiting.add(emitter); }
    this.#frames += 1;
    const warm = this.#frames <= WARM_FRAMES;
    for (const emitter of emitters) {
      work.alive += emitter.aliveCount;
      emitter.visible = warm || emitter.aliveCount > 0;
    }
    this.#glow.visible = warm || indices > 0;
  }

  /** The emitters that burst since the last step. */
  readonly #waiting = new Set<ParticleEmitter>();

  /** An emitter sorts among the blended draws by where it burst last. */
  #place(emitter: ParticleEmitter, spells: Float32Array, at: number): void {
    emitter.position.set(spells[at + 12]!, spells[at + 13]!, spells[at + 14]!);
    emitter.updateMatrix();
  }

  /** The glowing shapes, relative to their first vertex, which places them among the blended draws. */
  #shape(spells: Float32Array, at: number, vertices: number, indices: number): void {
    const { geometry } = this.#glow;
    geometry.setDrawRange(0, indices);
    if (indices === 0) { return; }
    const position = grow(geometry, "position", 3, vertices);
    grow(geometry, "normal", 3, vertices);
    const colour = grow(geometry, "color", 4, vertices);
    const origin = [spells[at]!, spells[at + 1]!, spells[at + 2]!] as const;
    const placed = position.array as Float32Array;
    for (let index = 0; index < vertices * 3; index += 1) { placed[index] = spells[at + index]! - origin[index % 3]!; }
    (colour.array as Float32Array).set(spells.subarray(at + vertices * 3, at + vertices * 7));
    let index = geometry.index!;
    if (index.count < indices) {
      index = new THREE.BufferAttribute(new Uint32Array(powerOfTwo(indices)), 1);
      index.setUsage(THREE.DynamicDrawUsage);
      geometry.setIndex(index);
    }
    (index.array as Uint32Array).set(spells.subarray(at + vertices * 7, at + vertices * 7 + indices));
    for (const [attribute, count] of [[position, vertices * 3], [colour, vertices * 4], [index, indices]] as const) {
      attribute.clearUpdateRanges();
      attribute.addUpdateRange(0, count);
      attribute.needsUpdate = true;
    }
    this.#glow.position.set(...origin);
  }

  /** `scenery`'s point lights and the spells' after them. */
  lights(scenery: Float32Array): Float32Array {
    const all = new Float32Array(scenery.length + this.#lights.length);
    all.set(scenery);
    all.set(this.#lights, scenery.length);
    return all;
  }

  /** Leaves the world: what still flies is gone. */
  clear(): void {
    for (const emitter of this.#emitters ?? []) { emitter.setParticles([]); }
    this.#waiting.clear();
    this.#lights.fill(0);
    this.#remainder = 0;
    this.#frames = 0;
    this.#glow.geometry.setDrawRange(0, 0);
  }

  /** Acceptance state: the last frame's work. */
  observe(): SpellEffectsWork { return { ...this.work }; }
}

function powerOfTwo(count: number): number { return 2 ** Math.ceil(Math.log2(Math.max(count, 3))); }

/** `geometry`'s attribute `name` with room for `count` vertices; normals point up. */
function grow(geometry: THREE.BufferGeometry, name: string, size: number, count: number): THREE.BufferAttribute {
  const held = geometry.getAttribute(name) as THREE.BufferAttribute | undefined;
  if (held && held.count >= count) { return held; }
  const array = new Float32Array(powerOfTwo(count) * size);
  if (name === "normal") { for (let index = 1; index < array.length; index += 3) { array[index] = 1; } }
  const attribute = new THREE.BufferAttribute(array, size);
  attribute.setUsage(THREE.DynamicDrawUsage);
  geometry.setAttribute(name, attribute);
  return attribute;
}
