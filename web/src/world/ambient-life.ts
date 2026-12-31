import * as THREE from "three";
import { ParticleEmitter, type EmitterDescription } from "@moritzbrantner/three-lighting";
import { wasm } from "../wasm";
import { emitterDescription, spriteTexture, type SharedEmitter, type SpriteName } from "./particle-sprites";

/**
 * The WebGL 2 page's campfires and ambient life (#1698): flames, sparks and smoke over the fires, fireflies at night,
 * butterflies by day, dust motes in the light and falling leaves, on three-lighting's CPU port of render-engine's emitters. `mmorpg_presentation::ambient_life` owns the sites,
 * the choice of the nearest and each site's emitter (through `mmorpg-wasm`'s `AmbientLife`), so the native and WebGPU
 * world run the same emitters with the same seeds on the GPU. Cosmetic only: the graphics preset's ambient particles
 * turn it on, its cosmetic particle budget thins it, and reduced motion stops it.
 */

/** What the page needs of `mmorpg-wasm`'s `AmbientLife` (a test passes its own). */
export type AmbientLifeSource = {
  near(x: number, y: number, z: number): Uint32Array | undefined;
  active(index: number, hour: number): boolean;
  emitter(index: number, hour: number): string;
  free?(): void;
};

/** A site's or a campfire's emitter as `AmbientLife.emitter` describes it, and where it stands. */
type SiteEmitter = SharedEmitter & { centre: [number, number, number] };

/** render-engine's fixed particle step (`graphics/particles.rs`), and the most one frame runs. */
const STEP_SECONDS = 1 / 60;
const MAX_STEPS_PER_FRAME = 3;

/** Work of the last `update`, for tests and the frame profile. */
export type AmbientLifeWork = { emitters: number; added: number; removed: number; steps: number };

export class AmbientLife {
  readonly root = new THREE.Group();
  readonly #create: () => AmbientLifeSource;
  readonly #sprite: (sprite: SpriteName) => THREE.Texture;
  #source: AmbientLifeSource | null = null;
  readonly #emitters = new Map<number, { emitter: ParticleEmitter; active: boolean }>();
  #remainder = 0;
  work: AmbientLifeWork = { emitters: 0, added: 0, removed: 0, steps: 0 };

  constructor(create: () => AmbientLifeSource = () => new wasm.AmbientLife(), sprite: (sprite: SpriteName) => THREE.Texture = spriteTexture) {
    this.root.name = "ambient-life";
    this.#create = create;
    this.#sprite = sprite;
  }

  /**
   * Runs the sites nearest `eye` (metres) at zone-clock `hour` for `deltaSeconds` while `enabled`, each cosmetic
   * emitter spawning `cosmeticScale` of its particles. Disabled, it removes every emitter.
   */
  update(eye: readonly [number, number, number], hour: number, deltaSeconds: number, enabled: boolean, cosmeticScale: number): void {
    const work: AmbientLifeWork = { emitters: 0, added: 0, removed: 0, steps: 0 };
    this.work = work;
    if (!enabled) {
      work.removed = this.#emitters.size;
      this.clear();
      return;
    }
    const source = (this.#source ??= this.#create());
    const near = source.near(eye[0], eye[1], eye[2]);
    if (near) {
      const wanted = new Set(near);
      for (const [index, { emitter }] of this.#emitters) {
        if (wanted.has(index)) { continue; }
        this.root.remove(emitter);
        emitter.dispose();
        this.#emitters.delete(index);
        work.removed += 1;
      }
      for (const index of near) {
        if (this.#emitters.has(index)) { continue; }
        const { description, centre } = this.#description(source.emitter(index, hour));
        const emitter = new ParticleEmitter(description);
        emitter.setTransform(new THREE.Matrix4().makeTranslation(centre[0], centre[1], centre[2]));
        emitter.frustumCulled = false;
        this.root.add(emitter);
        this.#emitters.set(index, { emitter, active: emitter.desc.active });
        work.added += 1;
      }
    }
    for (const [index, site] of this.#emitters) {
      site.emitter.cosmeticScale = cosmeticScale;
      // A kind's hours began or ended: it starts or stops spawning, and what lives finishes.
      const active = source.active(index, hour);
      if (active !== site.active) {
        site.active = active;
        site.emitter.setEmitter({ ...site.emitter.desc, active });
      }
    }
    work.emitters = this.#emitters.size;
    this.#remainder = Math.min(this.#remainder + Math.max(0, Math.min(deltaSeconds, 0.05)), MAX_STEPS_PER_FRAME * STEP_SECONDS);
    while (this.#remainder >= STEP_SECONDS) {
      this.#remainder -= STEP_SECONDS;
      for (const { emitter } of this.#emitters.values()) { emitter.step(STEP_SECONDS); }
      work.steps += 1;
    }
  }

  /** A site's emitter with its sprite's texture, and where it stands. */
  #description(json: string): { description: EmitterDescription; centre: [number, number, number] } {
    const { centre, ...shared } = JSON.parse(json) as SiteEmitter;
    return { description: emitterDescription(shared, this.#sprite), centre };
  }

  /** Removes every emitter; the next enabled `update` chooses the sites of the zone hosted then. */
  clear(): void {
    for (const { emitter } of this.#emitters.values()) {
      this.root.remove(emitter);
      emitter.dispose();
    }
    this.#emitters.clear();
    this.#source?.free?.();
    this.#source = null;
    this.#remainder = 0;
  }
}
