import * as THREE from "three";
import { foliageMaterial, litMaterial, lookMaterials, shiftedMaterial, type FoliageLook } from "./lighting";
import { taskPacer } from "./paced-links";
import { KIT_FAR_SHADOW, simplifiedShadow } from "./shadow-lod";

/** Uploads only the first `count` items of `attribute` (the drawn instances), not its whole capacity. */
function upload(attribute: THREE.BufferAttribute, count: number): void {
  attribute.clearUpdateRanges();
  attribute.addUpdateRange(0, count * attribute.itemSize);
  attribute.needsUpdate = true;
}

/** Draws the first `count` instances of `mesh` (hidden at none unless `warm`); whether it draws any. */
function place(mesh: THREE.InstancedMesh, count: number, warm: boolean): boolean {
  mesh.count = count;
  mesh.visible = count > 0 || warm;
  if (count > 0) {
    upload(mesh.instanceMatrix, count);
    if (mesh.instanceColor) { upload(mesh.instanceColor, count); }
  }
  return count > 0;
}

/** Sets instance `slot`'s colour to the grey `factor`. */
function tint(mesh: THREE.InstancedMesh, slot: number, factor: number): void {
  (mesh.instanceColor!.array as Float32Array).fill(factor, slot * 3, slot * 3 + 3);
}

type ShaderPatch = (shader: THREE.WebGLProgramParametersWithUniforms) => void;

/**
 * A copy of `material` that is the same LitMaterial (#600): its uniforms, alpha mode and sides, so shadows and lighting
 * treat both alike. `patch` edits its shaders after the material's own patch, such as a layered surface's blend (#732);
 * `key` tells its program apart.
 */
function litCopy(material: THREE.ShaderMaterial, key: string, patch: ShaderPatch): THREE.ShaderMaterial {
  const copy = material.clone();
  Object.assign(copy, { uniforms: material.uniforms, alphaMode: (material as { alphaMode?: string }).alphaMode,
    doubleSided: (material as { doubleSided?: boolean }).doubleSided, unlit: (material as { unlit?: boolean }).unlit });
  const own = material.onBeforeCompile.bind(material);
  const ownKey = material.customProgramCacheKey();
  copy.onBeforeCompile = (shader, renderer) => {
    own(shader, renderer);
    patch(shader);
  };
  copy.customProgramCacheKey = () => `${ownKey}|${key}`;
  return copy;
}

/**
 * Screen-door cross-fade: an instance with fade `t` in (0, 1) keeps the fraction `t` of its pixels, one with `-t` the
 * complementary pixels, so two levels of one placement blend without sorting. A per-instance attribute carries the fade.
 */
function crossFaded(material: THREE.ShaderMaterial): THREE.Material {
  return litCopy(material, "instanced-levels-cross-fade", (shader) => {
    shader.vertexShader = shader.vertexShader
      .replace("void main() {", "in float instanceFade;\nout float vInstanceFade;\nvoid main() {\n    vInstanceFade = instanceFade;");
    shader.fragmentShader = shader.fragmentShader
      .replace("void main() {", `in float vInstanceFade;
void main() {
    if (vInstanceFade < 0.999) {
        float screenDoor = fract(52.9829189 * fract(dot(gl_FragCoord.xy, vec2(0.06711056, 0.00583715))));
        if (vInstanceFade >= 0.0 ? screenDoor >= vInstanceFade : screenDoor < -vInstanceFade) discard;
    }`);
  });
}

/** Both passes of a masked part compute the same clip position bit for bit, so the lit pass's equal test holds. */
function invariantPosition(shader: THREE.WebGLProgramParametersWithUniforms): void {
  shader.vertexShader = shader.vertexShader.replace("void main() {", "invariant gl_Position;\nvoid main() {");
}

/** The depth pass's fragment stage: the material's alpha cut-out (the lit pass's own test) and nothing lit. */
const DEPTH_MAIN = `void main() {
    MaterialSample m = sampleMaterial();
    if (m.baseColor.a < alphaCutoff) {
        discard;
    }
    fragColor = vec4(0.0);
}
`;

/**
 * Alpha-masked parts draw in two passes (#1114): a depth pass first, cut out like the material, then the lit pass at
 * equal depth without writing it. Leaf cards overlap many layers deep, and a masked material's `discard` costs every
 * layer its early depth test, so each was fully lit (shadow cascades, environment light, fog) and drawn over by the
 * next: 7.5 ms of the dense-woods frame's GPU time, almost all of it lighting. Behind the depth pass, the lit pass
 * writes no depth and lights each visible sample once. The depth pass runs with the opaque draws (three-lighting
 * draws masked ones after them, Bevy's AlphaMask3d) and casts no shadow; the lit part keeps the masked shadows.
 */
function maskedPasses(source: THREE.ShaderMaterial): { depth: THREE.ShaderMaterial; lit: THREE.ShaderMaterial } {
  const depth = litCopy(source, "instanced-levels-depth-pass", (shader) => {
    invariantPosition(shader);
    const main = shader.fragmentShader.indexOf("void main() {");
    // Should three-lighting's fragment stage change, the depth pass draws it whole: unseen colour, the same depths.
    if (main >= 0 && shader.fragmentShader.includes("sampleMaterial()")) {
      shader.fragmentShader = shader.fragmentShader.slice(0, main) + DEPTH_MAIN;
    }
  });
  // The depth pass cuts out at the cutoff; an alpha-to-coverage lit pass anti-aliases the edge behind it (#1705).
  Object.assign(depth, { alphaMode: "opaque", colorWrite: false, alphaToCoverage: false });
  const lit = litCopy(source, "instanced-levels-equal-depth", invariantPosition);
  Object.assign(lit, { depthFunc: THREE.EqualDepth, depthWrite: false });
  return { depth, lit };
}

/** Whether `material` cuts out by alpha (a LitMaterial's 'mask', or its anti-aliased 'alphaToCoverage', #1705). */
function masked(material: THREE.Material): boolean {
  const mode = (material as { alphaMode?: string }).alphaMode;
  return mode === "mask" || mode === "alphaToCoverage";
}

/**
 * One drawn primitive of one entry level: its settled instances through the glTF material, and its cross-fading
 * instances through the dithered copy (#593). The copy's `discard` would cost every settled pixel its early depth
 * test, so only the few fading instances pay for it. An alpha-masked part's settled instances also draw a depth pass
 * first (`depth`, [`maskedPasses`]), from the same instance matrices. All share the geometry's buffers.
 */
type Part = {
  settled: THREE.InstancedMesh; depth: THREE.InstancedMesh | null; fading: THREE.InstancedMesh; fade: THREE.InstancedBufferAttribute;
  surface: string;
  /** A plant part's materials in a foliage look (#1705); null for everything that stands still. */
  looks: ((look: FoliageLook) => PartMaterials) | null;
};

/** A part's materials: settled (the masked lit pass), its masked depth pass, and the cross-fading copy. */
type PartMaterials = { settled: THREE.Material; depth: THREE.Material | null; fading: THREE.Material };

/** The `greyhaven-nature` library's kit label (`placed-kit`'s `nature`), whose materials Greyhaven's look shifts (#1727). */
const NATURE_KIT = "greyhaven.nature";

/** A plant entry's foliage for its height (#1705, `mmorpg-wasm`'s `plantFoliage`): its leaves' wind and backlight, or empty. */
export type PlantFoliage = (key: string, height: number) => ArrayLike<number>;
let plantFoliage: PlantFoliage | null = null;
let foliageLook: FoliageLook = { backlight: true, coverage: true, keep: true };
const live = new Set<InstancedLevels>();

/** Names the page's plants (#1705): kits built from now on draw their trees, bushes and meadow cards as foliage. */
export function setPlantFoliage(provider: PlantFoliage | null): void {
  plantFoliage = provider;
}

/** The graphics preset's (or a review's) foliage look (#1705), applied to every live kit's plants at once. */
export function setFoliageLook(look: FoliageLook): void {
  if (look.backlight === foliageLook.backlight && look.coverage === foliageLook.coverage && look.keep === foliageLook.keep) { return; }
  foliageLook = { ...look };
  for (const levels of live) { levels.restyle(); }
}

/**
 * Whether a geometry's vertex normals stray from its faces' (on average more than about 18°): foliage normals authored
 * up or out of the plant rather than a flat card's, kept on back faces (#1705, as the native `nature::bent_normals`).
 */
function bentNormals(geometry: THREE.BufferGeometry): boolean {
  const position = geometry.getAttribute("position");
  const normal = geometry.getAttribute("normal");
  if (!position || !normal) { return false; }
  const index = geometry.index;
  const count = index ? index.count : position.count;
  const at = (corner: number) => index ? index.getX(corner) : corner;
  const [a, b, c, face, n] = [new THREE.Vector3(), new THREE.Vector3(), new THREE.Vector3(), new THREE.Vector3(), new THREE.Vector3()];
  let sum = 0;
  let samples = 0;
  for (let corner = 0; corner + 2 < count; corner += 3) {
    a.fromBufferAttribute(position, at(corner));
    b.fromBufferAttribute(position, at(corner + 1));
    c.fromBufferAttribute(position, at(corner + 2));
    face.subVectors(b, a).cross(c.sub(a));
    if (face.lengthSq() === 0) { continue; }
    face.normalize();
    for (let k = 0; k < 3; k += 1) {
      sum += Math.abs(n.fromBufferAttribute(normal, at(corner + k)).normalize().dot(face));
      samples += 1;
    }
  }
  return samples > 0 && sum / samples < 0.95;
}

/** An entry's placement: 16 column-major entry-to-world floats (metres), and optionally a base-colour multiplier (#1675). */
export type Placement = { key: string; matrix: ArrayLike<number>; tint?: number };

/** Where a placement's instance stands this frame: its level and slot in the settled or fading meshes. */
type Slot = { level: number; slot: number; fading: boolean };

/**
 * Placements of a few bundle entries drawn as one `InstancedMesh` per entry level and primitive, from the shared
 * Rust level selection (`mmorpg_presentation::lod::Lods`): Greyhaven's trees and rocks (#49) and the Battle Royale
 * fortress kit (#599). Every placement of an entry shares its geometry and materials; [`apply`] places the drawn
 * levels of a selection and [`move`] follows a moving placement (a lift piece) without re-placing the rest.
 */
export class InstancedLevels {
  readonly root = new THREE.Group();
  /** Per entry, per level its parts. */
  readonly #levels: Part[][][] = [];
  /** The cross-fade and masked-pass copies this instance made (#1005: owned, unlike the shared glTF materials). */
  readonly #ownMaterials = new Set<THREE.Material>();
  /** The simplified far shadow levels this instance made (#1083). */
  #shadowGeometries: THREE.BufferGeometry[] = [];
  #disposed = false;
  /** Per placement its entry index and current model matrix. */
  readonly #entryOf: number[];
  readonly #matrices: Float32Array[];
  /** Per placement its base-colour multiplier (#1675), or null when every one draws its art as authored. */
  readonly #tints: Float32Array | null;
  /** Per placement where it is drawn (one slot settled, two while cross-fading). */
  #slots: Slot[][];
  /** Per entry, per level how many placements it draws (settled and fading). */
  #counts: number[][] = [];
  /**
   * Until the first selection is placed, every level is drawn empty: the renderer compiles each level's programs on the
   * frame the kit arrives rather than mid-walk, when a level first comes into reach (a hitch of tens of ms each).
   */
  #warm = true;
  /**
   * In how many [`settle`] calls the empty levels drawn warm are hidden (0: none are): the frame the kit arrives (before
   * or with its warm selection) draws them, the next hides them. Until #1113 they stayed drawn while the selection held
   * (a camera at rest, or a kit with nothing in reach), and every sun cascade and main pass set up a draw of each that
   * drew no instance: about 1,100 a frame in Greyhaven.
   */
  #settleIn = 2;

  /**
   * `levels[entry][level]` is the level's glTF scene in the entry frame; `placements` name their entry and carry 16
   * column-major entry-to-world floats (metres), and optionally a base-colour multiplier (`tint`, #1675).
   */
  constructor(name: string, entries: readonly string[], levels: readonly (readonly THREE.Object3D[])[], placements: readonly Placement[], inPieces = false) {
    this.root.name = name;
    // Never moved (the instances carry the placements): no world matrices to recompute per pass.
    this.root.matrixAutoUpdate = false;
    this.#entryOf = placements.map((placement) => entries.indexOf(placement.key));
    if (this.#entryOf.some((entry) => entry < 0)) { throw new Error(`a ${name} placement names no entry`); }
    this.#matrices = placements.map((placement) => Float32Array.from(placement.matrix));
    // Per-instance colour only where a placement is tinted: other kits keep their programs as they were.
    this.#tints = placements.some((placement) => (placement.tint ?? 1) !== 1)
      ? Float32Array.from(placements, (placement) => placement.tint ?? 1)
      : null;
    this.#slots = placements.map(() => []);
    if (!inPieces) { for (const _ of this.#build(name, entries, levels)) { /* all at once */ } }
  }

  /** The same levels built in tasks of their own, a primitive a piece (`taskPacer`, #1919): a kit's together took 100 ms. */
  static async inPieces(name: string, entries: readonly string[], levels: readonly (readonly THREE.Object3D[])[], placements: readonly Placement[]): Promise<InstancedLevels> {
    const turn = taskPacer();
    const built = new InstancedLevels(name, entries, levels, placements, true);
    try {
      for (const _ of built.#build(name, entries, levels)) { await turn(); }
    } catch (error) {
      built.dispose();
      throw error;
    }
    return built;
  }

  /** Builds every level's parts, a primitive per step, then their shadow levels. */
  *#build(name: string, entries: readonly string[], levels: readonly (readonly THREE.Object3D[])[]): Generator<void, void, void> {
    const capacity = entries.map((_, entry) => this.#entryOf.filter((of) => of === entry).length);
    // Materials are shared across levels and entries where the glTFs share them.
    const materials = new Map<THREE.Material, THREE.Material>();
    const maskedMaterials = new Map<THREE.Material, { depth: THREE.ShaderMaterial; lit: THREE.ShaderMaterial }>();
    const foliageMaterials = new Map<string, PartMaterials>();
    // Each plant entry's foliage (#1705) for its height: its finest level's top over the entry origin.
    const plants = levels.map((scenes, entry) => {
      if (!plantFoliage || !scenes[0]) { return null; }
      scenes[0].updateMatrixWorld(true);
      const height = Math.max(new THREE.Box3().setFromObject(scenes[0]).max.y, 0.1);
      const foliage = plantFoliage(entries[entry]!, height);
      return foliage.length >= 8 ? Float32Array.from(foliage) : null;
    });
    // A look set between two steps (`setFoliageLook`) restyles the parts built so far.
    if (plants.some((plant) => plant)) { live.add(this); }
    for (const scenes of levels) { this.#levels.push(scenes.map(() => [])); }
    const built = levels.flatMap((scenes, entry) => scenes.map((scene, level) => ({ scene, entry, parts: this.#levels[entry]![level]! })));
    for (const { scene, entry, parts } of built) {
      const plant = plants[entry]!;
      scene.updateMatrixWorld(true);
      const meshes: THREE.Mesh[] = [];
      scene.traverse((object) => { if (object instanceof THREE.Mesh) { meshes.push(object); } });
      for (const object of meshes) {
        // The entry frame is the bundle's: bake the node transforms into the shared geometry.
        const geometry = (object.geometry as THREE.BufferGeometry).clone().applyMatrix4(object.matrixWorld);
        const source = object.material as THREE.Material;
        // A plant's leaves and bark (#1705): its foliage materials per look, built as a look first asks for them.
        const leaves = source.side === THREE.DoubleSide || source.alphaTest > 0 || source.transparent;
        // Greyhaven's look (#1727) shifts the nature library's leaves, and its trunks, roots and rocks, as natively.
        const gltf = name === NATURE_KIT
          ? shiftedMaterial(source, plant && leaves ? lookMaterials().leaves : lookMaterials().woodAndRock)
          : source;
        const keep = leaves && gltf.side === THREE.DoubleSide && bentNormals(geometry);
        const looks = plant ? (look: FoliageLook): PartMaterials => {
          const key = `${gltf.uuid}|${keep && look.keep}|${look.backlight}|${look.coverage}`;
          let found = foliageMaterials.get(key);
          if (!found) {
            const lit = foliageMaterial(gltf, plant, leaves, { ...look, keep: keep && look.keep });
            this.#ownMaterials.add(lit);
            found = partMaterials(lit);
            foliageMaterials.set(key, found);
          }
          return found;
        } : null;
        // Lit like the rest of the world (#600); `litMaterial` keeps one per glTF material.
        const plain = litMaterial(gltf) as THREE.ShaderMaterial;
        const partMaterials = (source: THREE.ShaderMaterial): PartMaterials => {
          let material = materials.get(source);
          if (!material) {
            material = crossFaded(source);
            materials.set(source, material);
            this.#ownMaterials.add(material);
          }
          let passes = maskedMaterials.get(source);
          if (!passes && masked(source)) {
            passes = maskedPasses(source);
            maskedMaterials.set(source, passes);
            this.#ownMaterials.add(passes.depth).add(passes.lit);
          }
          return { settled: passes?.lit ?? source, depth: passes?.depth ?? null, fading: material };
        };
        const drawn = looks ? looks(foliageLook) : partMaterials(plain);
        const size = Math.max(capacity[entry]!, 1);
        // The fading copy shares the geometry's buffers and adds the per-instance fade.
        const fadingGeometry = new THREE.BufferGeometry();
        fadingGeometry.setIndex(geometry.index);
        for (const [attributeName, attribute] of Object.entries(geometry.attributes)) { fadingGeometry.setAttribute(attributeName, attribute); }
        const fade = new THREE.InstancedBufferAttribute(new Float32Array(size).fill(1), 1);
        fade.setUsage(THREE.DynamicDrawUsage);
        fadingGeometry.setAttribute("instanceFade", fade);
        const instanced = (meshGeometry: THREE.BufferGeometry, meshMaterial: THREE.Material, suffix: string, tinted = true) => {
          // Made for no instance, then given its room: three would write an identity matrix per instance, and every drawn
          // instance's matrix is written when it is placed.
          const mesh = new THREE.InstancedMesh(meshGeometry, meshMaterial, 0);
          mesh.instanceMatrix = new THREE.InstancedBufferAttribute(new Float32Array(size * 16), 16);
          if (tinted && this.#tints) {
            // LitMaterial multiplies the vertex colour by `instanceColor` (three's InstancedMesh.setColorAt).
            mesh.instanceColor = new THREE.InstancedBufferAttribute(new Float32Array(size * 3).fill(1), 3);
            mesh.instanceColor.setUsage(THREE.DynamicDrawUsage);
          }
          mesh.name = `${entries[entry]}#${parts.length}${suffix}`;
          // Placements are culled by the shared selection (by the descriptor bounds), not by one stale sphere.
          mesh.frustumCulled = false;
          mesh.matrixAutoUpdate = false;
          mesh.count = 0;
          mesh.instanceMatrix.setUsage(THREE.DynamicDrawUsage);
          this.root.add(mesh);
          return mesh;
        };
        const settled = instanced(geometry, drawn.settled, "");
        let depth: THREE.InstancedMesh | null = null;
        if (drawn.depth) {
          depth = instanced(geometry, drawn.depth, ".depth", false);
          // The settled instances' own matrices: one buffer, uploaded once.
          depth.instanceMatrix = settled.instanceMatrix;
          depth.userData.notShadowCaster = true;
        }
        parts.push({
          settled, depth, fading: instanced(fadingGeometry, drawn.fading, ".fading"), fade,
          surface: gltf.name, looks,
        });
        yield;
      }
    }
    this.#shadowGeometries = shadowLevels(this.#levels);
    this.#counts = this.#levels.map((entryLevels) => entryLevels.map(() => 0));
  }

  /** Places the drawn levels of a selection: per drawn level its placement, level and fade, three floats each. */
  apply(shown: Float32Array): void {
    const settled = this.#levels.map((entryLevels) => entryLevels.map(() => 0));
    const fading = this.#levels.map((entryLevels) => entryLevels.map(() => 0));
    for (const slots of this.#slots) { slots.length = 0; }
    for (let index = 0; index < shown.length; index += 3) {
      const placement: number = shown[index]!;
      const level: number = shown[index + 1]!;
      const t: number = shown[index + 2]!;
      const entry = this.#entryOf[placement]!;
      const parts = this.#levels[entry]?.[level];
      if (!parts) { continue; }
      const matrix = this.#matrices[placement]!;
      if (t >= 1) {
        const slot = settled[entry]![level]!++;
        for (const part of parts) { (part.settled.instanceMatrix.array as Float32Array).set(matrix, slot * 16); }
        if (this.#tints) { for (const part of parts) { tint(part.settled, slot, this.#tints[placement]!); } }
        this.#slots[placement]!.push({ level, slot, fading: false });
      } else {
        const slot = fading[entry]![level]!++;
        for (const part of parts) {
          (part.fading.instanceMatrix.array as Float32Array).set(matrix, slot * 16);
          (part.fade.array as Float32Array)[slot] = t;
          if (this.#tints) { tint(part.fading, slot, this.#tints[placement]!); }
        }
        this.#slots[placement]!.push({ level, slot, fading: true });
      }
    }
    this.#levels.forEach((entryLevels, entry) => entryLevels.forEach((parts, level) => {
      const settledCount = settled[entry]![level]!;
      const fadingCount = fading[entry]![level]!;
      this.#counts[entry]![level] = settledCount + fadingCount;
      for (const part of parts) {
        place(part.settled, settledCount, this.#warm);
        if (part.depth) {
          part.depth.count = settledCount;
          part.depth.visible = part.settled.visible;
        }
        if (place(part.fading, fadingCount, this.#warm)) { upload(part.fade, fadingCount); }
      }
    }));
    this.#settleIn = this.#warm ? 1 : 0;
    this.#warm = false;
  }

  /**
   * A frame whose selection is unchanged (no [`apply`]): once the kit's first frame drew its levels empty to compile
   * their programs, the empty ones are hidden, so no pass sets up a draw of them.
   */
  settle(): void {
    if (this.#settleIn === 0) { return; }
    this.#settleIn -= 1;
    if (this.#settleIn > 0) { return; }
    this.#warm = false;
    for (const parts of this.#levels.flat()) {
      for (const { settled, depth, fading } of parts) {
        settled.visible = settled.count > 0;
        if (depth) { depth.visible = settled.visible; }
        fading.visible = fading.count > 0;
      }
    }
  }

  /** Draws every plant part in the current foliage look (#1705, [`setFoliageLook`]). */
  restyle(): void {
    for (const part of this.#levels.flat(2)) {
      if (!part.looks) { continue; }
      const drawn = part.looks(foliageLook);
      part.settled.material = drawn.settled;
      if (part.depth && drawn.depth) { part.depth.material = drawn.depth; }
      part.fading.material = drawn.fading;
    }
  }

  /** Moves `placement` to `matrix` (16 column-major floats), uploading only its own instances. */
  move(placement: number, matrix: ArrayLike<number>): void {
    const kept = this.#matrices[placement];
    if (!kept) { return; }
    kept.set(matrix);
    const parts = this.#levels[this.#entryOf[placement]!]!;
    for (const { level, slot, fading } of this.#slots[placement]!) {
      for (const part of parts[level]!) {
        const attribute = fading ? part.fading.instanceMatrix : part.settled.instanceMatrix;
        (attribute.array as Float32Array).set(kept, slot * 16);
        attribute.addUpdateRange(slot * 16, 16);
        attribute.needsUpdate = true;
      }
    }
  }

  /**
   * Releases what this instance owns (#1005): each part's baked geometry copy, its fading geometry and instance
   * buffers, and the cross-fade materials. The glTF scenes it was built from, their materials and textures stay
   * untouched for the next zone that draws the bundle. Later calls do nothing.
   */
  dispose(): void {
    if (this.#disposed) { return; }
    this.#disposed = true;
    live.delete(this);
    for (const parts of this.#levels.flat()) {
      for (const { settled, depth, fading } of parts) {
        settled.geometry.dispose();
        settled.dispose();
        depth?.dispose();
        fading.geometry.dispose();
        fading.dispose();
      }
    }
    for (const geometry of this.#shadowGeometries) { geometry.dispose(); }
    for (const material of this.#ownMaterials) { material.dispose(); }
    this.#ownMaterials.clear();
    this.root.clear();
  }

  /** Per entry, per level how many placements the last selection draws. */
  get counts(): readonly (readonly number[])[] {
    return this.#counts;
  }
}

/**
 * Shadow levels of detail (#1083): sun cascade `c` draws a level's part with the matching part (same glTF material, so
 * the same texture for a masked cut-out) of the level `c` steps coarser, or the nearest finer one that has it (a
 * tree's far level drops its leaf cards), so the near cascade casts the drawn level and the far ones cheaper ones.
 * Past the coarsest level, a cascade draws that level simplified ({@link KIT_FAR_SHADOW}); returns those geometries.
 */
function shadowLevels(levels: readonly Part[][][]): THREE.BufferGeometry[] {
  const simplified = new Map<THREE.BufferGeometry, THREE.BufferGeometry>();
  const farShadow = (geometry: THREE.BufferGeometry) => {
    let far = simplified.get(geometry);
    if (!far) { simplified.set(geometry, far = simplifiedShadow(geometry, KIT_FAR_SHADOW) ?? geometry); }
    return far;
  };
  for (const entryLevels of levels) {
    const coarsest = entryLevels.length - 1;
    entryLevels.forEach((parts, level) => {
      for (const part of parts) {
        // Unnamed materials cannot be told apart across levels.
        if (part.surface === "") { continue; }
        const own = part.settled.geometry;
        const cascades = entryLevels.map((_, cascade) => {
          let geometry = own;
          for (let coarser = Math.min(level + cascade, coarsest); coarser > level; coarser--) {
            const match = entryLevels[coarser]!.find((other) => other.surface === part.surface);
            if (match) {
              geometry = match.settled.geometry;
              break;
            }
          }
          return level + cascade > coarsest ? farShadow(geometry) : geometry;
        });
        if (cascades.every((geometry) => geometry === own)) { continue; }
        part.settled.userData.shadowGeometry = cascades;
        part.fading.userData.shadowGeometry = cascades;
      }
    });
  }
  return [...simplified.values()].filter((far) => !simplified.has(far));
}
