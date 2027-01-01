import * as THREE from "three";
import { GrassField, GrassView, type GrassSpeciesParams, type GrassViewParams, type GrassWork } from "@moritzbrantner/three-lighting";
import { QUALITY_PRESETS, type GraphicsQuality, type WorldDetail } from "../settings/preferences";

/**
 * The grass field's tiles from the WASM owner (#1760, `mmorpg_presentation::grass::FieldStream` behind `grassStream`):
 * per terrain tile, heights and a coverage per species on a lattice split along the terrain's own diagonal.
 */
export type GrassSource = {
  /** Greyhaven's species, in coverage order (`grassSpecies`). */
  readonly species: readonly Partial<GrassSpeciesParams>[];
  /** Advances the tiles for the eye (metres), building at most `most` (by default all missing): the resident tiles that grow grass, ascending. */
  update(x: number, y: number, z: number, most?: number): ArrayLike<number>;
  /** Tiles resident after the last update, those that grow no grass included. */
  resident(): number;
  /** A listed tile's `[x0, z0, size, samples]`. */
  frame(index: number): ArrayLike<number>;
  /** A listed tile's heights (world y), rows along +z. */
  heights(index: number): ArrayLike<number>;
  /** A listed tile's coverage, four bytes a sample. */
  coverage(index: number): ArrayLike<number>;
  /** Frees the stream behind it, if any. */
  free?(): void;
};

/** render-engine's and three-lighting's views by the presets' names (`graphics-quality.json`'s `grass`). */
const VIEWS: Readonly<Record<GraphicsQuality, GrassViewParams>> = { low: GrassView.LOW, medium: GrassView.MEDIUM, high: GrassView.HIGH };
/** Main-thread milliseconds a frame may spend placing blades, per view: the cheaper the view, the less. */
const BUDGET_MS: Readonly<Record<GraphicsQuality, number>> = { low: 1.5, medium: 2, high: 3 };

/** What the field did last frame, for the page's frame profile and the work contract. */
export type GrassObservation = GrassWork & {
  /** Tiles the field holds, those resident in its source, and those it added and removed last frame. */
  tiles: number;
  resident: number;
  added: number;
  removed: number;
};

/**
 * Greyhaven's grass on WebGL 2 (#1760): three-lighting's procedural `GrassField`, the blades render-engine generates
 * natively and in the WebGPU world, placed by its module workers (render-engine#338) from the tiles the WASM owner
 * streams round the eye. The
 * world detail setting (`graphics.world_detail`) picks the view of the preset it names. The wind and the clock bend
 * it through `Lighting`, which lights it as a `LitMaterial`.
 */
export class Grass {
  /** The scene root it draws under: the field. */
  readonly root: THREE.Group;
  readonly field: GrassField;
  readonly #source: GrassSource;
  /** Field handles by terrain tile index. */
  readonly #tiles = new Map<number, number>();
  #added = 0;
  #removed = 0;

  /** `workers`: three-lighting's placement workers (render-engine#338), its default unless given; 0 places on the main thread. */
  constructor(source: GrassSource, detail: WorldDetail = "medium", workers?: number) {
    this.#source = source;
    this.field = new GrassField({ species: source.species, ...(workers === undefined ? {} : { workers }) });
    this.root = new THREE.Group();
    this.root.name = "greyhaven.grass";
    this.root.add(this.field);
    this.setDetail(detail);
  }

  /** The world detail (`graphics.world_detail`): the grass view of the preset it names. */
  setDetail(detail: WorldDetail): void {
    const view = QUALITY_PRESETS[detail].grass;
    this.field.view = VIEWS[view];
    this.field.budgetMs = BUDGET_MS[view];
  }

  /** This frame's grass for `camera` (its matrices current) drawing `height` pixels high, building at most `most` tiles. */
  update(camera: THREE.Camera, height: number, most?: number): void {
    const eye = camera.getWorldPosition(EYE);
    const listed = this.#source.update(eye.x, eye.y, eye.z, most);
    this.#added = 0;
    this.#removed = 0;
    const keep = new Set<number>();
    for (let at = 0; at < listed.length; at += 1) { keep.add(listed[at]!); }
    for (const [index, handle] of this.#tiles) {
      if (!keep.has(index)) {
        this.field.removeTile(handle);
        this.#tiles.delete(index);
        this.#removed += 1;
      }
    }
    for (const index of keep) {
      if (this.#tiles.has(index)) { continue; }
      const [x0, z0, size, samples] = Array.from(this.#source.frame(index));
      this.#tiles.set(index, this.field.addTile({
        origin: [x0!, z0!], size: size!, samples: samples!,
        heights: this.#source.heights(index), coverage: this.#source.coverage(index), split: "antiDiagonal",
      }));
      this.#added += 1;
    }
    this.field.update(camera, height);
  }

  observe(): GrassObservation {
    return { ...this.field.work, tiles: this.#tiles.size, resident: this.#source.resident(), added: this.#added, removed: this.#removed };
  }

  dispose(): void {
    this.field.dispose();
    this.#tiles.clear();
    this.#source.free?.();
  }
}

const EYE = new THREE.Vector3();
