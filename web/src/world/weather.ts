import * as THREE from "three";
import { LitMaterial, ParticleEmitter } from "@moritzbrantner/three-lighting";
import { wasm } from "../wasm";
import { emitterDescription, spriteTexture, type SharedEmitter, type SpriteName } from "./particle-sprites";

/**
 * The weather on the WebGL 2 page (#1306): what falls round the camera, on three-lighting's CPU port of render-engine's
 * emitters, and the closed sky. `mmorpg_presentation::weather` owns the zone's timetable, how a weather lights the scene
 * (through `sceneLight`) and what each emitter of the weather kit does, so the native and WebGPU world stand in the same
 * rain. Cosmetic only: no unit, hit or path knows of it.
 */

/** What the page needs of `mmorpg-wasm`'s `WeatherFall` (a test passes its own). */
export type WeatherFallSource = {
  frame(weather: Float32Array, hour: number, eye: Float32Array, target: Float32Array, interior: number, seconds: number): string | undefined;
  clear(): void;
};

type Order =
  | { kind: "set"; layer: number; emitter: SharedEmitter }
  | { kind: "place"; layer: number; model: number[] }
  | { kind: "burst"; layer: number; count: number; model: number[] }
  | { kind: "remove"; layer: number };

/** One frame's weather: `weatherAt`'s numbers (none under a clear sky) and where the camera stands, metres. */
export type WeatherView = {
  weather: Float32Array; hour: number; eye: readonly number[]; target: readonly number[]; interior: number; seconds: number;
};

/** render-engine's fixed particle step (`graphics/particles.rs`), and the most one frame runs. */
const STEP_SECONDS = 1 / 60;
const MAX_STEPS_PER_FRAME = 3;
/** The page simulates its particles on the CPU: it draws this share of what the GPU simulates. */
const CPU_SHARE = 0.4;

const DESCRIPTOR = "effects/weather/weather-effects.descriptor.json";

/** The kit's descriptor, fetched with the first weather. */
async function fetchFall(): Promise<WeatherFallSource> {
  const response = await fetch(`${import.meta.env.BASE_URL}${DESCRIPTOR}`);
  if (!response.ok) { throw new Error(`${DESCRIPTOR}: ${response.status}`); }
  return new wasm.WeatherFall(await response.text());
}

/** Work of the last `update`, for tests and the frame profile. */
export type WeatherWork = { emitters: number; alive: number; steps: number };

export class WeatherEffects {
  readonly root = new THREE.Group();
  readonly sky = new ClosedSky();
  readonly #load: () => Promise<WeatherFallSource>;
  readonly #sprite: (sprite: SpriteName) => THREE.Texture;
  #fall: WeatherFallSource | "loading" | "missing" | null = null;
  readonly #emitters = new Map<number, ParticleEmitter>();
  readonly #matrix = new THREE.Matrix4();
  #remainder = 0;
  work: WeatherWork = { emitters: 0, alive: 0, steps: 0 };

  constructor(load: () => Promise<WeatherFallSource> = fetchFall, sprite: (sprite: SpriteName) => THREE.Texture = spriteTexture) {
    this.root.name = "weather";
    this.root.add(this.sky.mesh);
    this.#load = load;
    this.#sprite = sprite;
  }

  /** Runs `view`'s weather for `deltaSeconds`, each emitter spawning `cosmeticScale` of its share; null removes it all. */
  update(view: WeatherView | null, deltaSeconds: number, cosmeticScale: number): void {
    const work: WeatherWork = { emitters: 0, alive: 0, steps: 0 };
    this.work = work;
    if (!view) {
      this.clear();
      return;
    }
    const fall = this.#ready(view);
    if (!fall) { return; }
    const orders = fall.frame(view.weather, view.hour, Float32Array.from(view.eye), Float32Array.from(view.target), view.interior, view.seconds);
    for (const order of orders ? JSON.parse(orders) as Order[] : []) { this.#follow(order); }
    work.emitters = this.#emitters.size;
    if (work.emitters === 0) {
      this.#remainder = 0;
      return;
    }
    this.#remainder = Math.min(this.#remainder + Math.max(0, Math.min(deltaSeconds, 0.05)), MAX_STEPS_PER_FRAME * STEP_SECONDS);
    work.steps = Math.floor(this.#remainder / STEP_SECONDS);
    this.#remainder -= work.steps * STEP_SECONDS;
    for (const emitter of this.#emitters.values()) {
      emitter.cosmeticScale = cosmeticScale * CPU_SHARE;
      for (let step = 0; step < work.steps; step += 1) { emitter.step(STEP_SECONDS); }
      work.alive += emitter.aliveCount;
    }
  }

  /** The kit's emitters, asked for with the first weather; null until they are here. */
  #ready({ weather }: WeatherView): WeatherFallSource | null {
    if (this.#fall === null && weather.length > 0) {
      this.#fall = "loading";
      this.#load().then((fall) => { this.#fall = fall; }, (error: unknown) => {
        this.#fall = "missing";
        console.warn("The weather kit did not load; only the sky changes.", error);
      });
    }
    return typeof this.#fall === "object" ? this.#fall : null;
  }

  #follow(order: Order): void {
    const held = this.#emitters.get(order.layer);
    switch (order.kind) {
      case "set": {
        const description = emitterDescription(order.emitter, this.#sprite);
        if (held) {
          held.setEmitter(description);
          return;
        }
        const emitter = new ParticleEmitter(description);
        emitter.frustumCulled = false;
        this.root.add(emitter);
        this.#emitters.set(order.layer, emitter);
        return;
      }
      case "place":
        held?.setTransform(this.#matrix.fromArray(order.model));
        return;
      case "burst":
        held?.burst(order.count, this.#matrix.fromArray(order.model));
        return;
      case "remove":
        if (held) {
          this.root.remove(held);
          held.dispose();
          this.#emitters.delete(order.layer);
        }
    }
  }

  /** Removes every emitter and opens the sky. */
  clear(): void {
    for (const emitter of this.#emitters.values()) {
      this.root.remove(emitter);
      emitter.dispose();
    }
    this.#emitters.clear();
    if (typeof this.#fall === "object") { this.#fall?.clear(); }
    this.#remainder = 0;
    this.sky.set(null);
  }
}

/** The closed sky's linear colour overhead and at the horizon, and how much of the blue sky it covers. */
export type SkyCover = { zenith: readonly number[]; horizon: readonly number[]; cover: number };

/** The clouds that close the sky: a dome round the camera, behind everything else that blends, over the atmosphere. */
export class ClosedSky {
  readonly mesh: THREE.Mesh<THREE.BufferGeometry, LitMaterial>;
  #shown = "";

  constructor() {
    this.mesh = new THREE.Mesh(new THREE.BufferGeometry(), new LitMaterial({ baseColor: [1, 1, 1], alphaMode: "blend", unlit: true, doubleSided: true }));
    this.mesh.name = "closed-sky";
    this.mesh.frustumCulled = false;
    this.mesh.renderOrder = -1000;
    this.mesh.visible = false;
  }

  /** Draws `cover` round `eye` for a camera that sees `far` metres; null draws nothing. */
  set(cover: SkyCover | null, eye: THREE.Vector3 = this.mesh.position, far = 1): void {
    this.mesh.visible = cover !== null && cover.cover > 0;
    if (!cover || !this.mesh.visible) { return; }
    const colour = this.#colours();
    this.mesh.position.copy(eye);
    this.mesh.scale.setScalar(far * 0.95);
    const shown = [...cover.zenith, ...cover.horizon, cover.cover].map((channel) => channel.toFixed(4)).join();
    if (shown === this.#shown) { return; }
    this.#shown = shown;
    const position = this.mesh.geometry.getAttribute("position");
    for (let index = 0; index < position.count; index += 1) {
      const high = Math.max(0, position.getY(index));
      const [r, g, b] = cover.horizon.map((channel, axis) => channel + (cover.zenith[axis]! - channel) * high);
      colour.setXYZW(index, r!, g!, b!, cover.cover);
    }
    colour.needsUpdate = true;
  }

  /** The dome's colours, its shape made on first use: the module owns it. */
  #colours(): THREE.BufferAttribute {
    const { geometry } = this.mesh;
    if (!geometry.hasAttribute("color")) {
      const corners = wasm.weatherDomeCorners();
      const count = corners.length / 3;
      geometry.setAttribute("position", new THREE.BufferAttribute(corners, 3));
      geometry.setAttribute("normal", new THREE.BufferAttribute(new Float32Array(corners.length).map((_, index) => index % 3 === 1 ? 1 : 0), 3));
      geometry.setAttribute("color", new THREE.BufferAttribute(new Float32Array(count * 4), 4));
      geometry.setIndex(new THREE.BufferAttribute(wasm.weatherDomeTriangles(), 1));
    }
    return geometry.getAttribute("color") as THREE.BufferAttribute;
  }
}
