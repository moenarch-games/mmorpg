import * as THREE from "three";
import {
  DayCycle,
  DEFAULT_SKY,
  FogFalloff,
  Lighting,
  LitMaterial,
  loadToneMappingLuts,
  RAW_SUNLIGHT,
  type HeightFog,
  type MistVolume,
  type PointLight,
  type SunShadows,
  type ToneMappingLuts,
  type ColorGrading,
  type ColorGradingSection,
  DEFAULT_COLOR_GRADING,
  type Vec3,
  type Vec4,
  type Wind,
} from "@moritzbrantner/three-lighting";
import {
  applyQuality,
  lightingOptions,
  resolveQuality,
  webgl2Capabilities,
  type QualityProfile,
  type ResolvedQuality,
} from "@moritzbrantner/three-lighting/quality";
import type { RendererMaterialRequest } from "@moritzbrantner/three-d-renderer";
import { profileRenderPasses } from "./frame-profile";
import { HeldMatrices } from "./held-matrices";
import { ENTRY_PACE, PacedLinks, PREPARE_STEP_MS, SELECTION_PACE, type PacedLinkPace, type PacedLinkWork } from "./paced-links";
import { shadowLodReady } from "./shadow-lod";
import { loadWasm, wasm } from "../wasm";

/**
 * Greyhaven's lighting on the web (#600): render-engine's `@moritzbrantner/three-lighting`, driven by the shared
 * `mmorpg_presentation::lighting` (#1059) like the native client's render-engine scene
 * (`crates/mmorpg-client/src/graphics/frame.rs`), so both clients light alike:
 * the zone hour places the sun and moon (`DayCycle`), Bevy's atmosphere draws the sky, filters them and lights the
 * scene, and the frame is exposed by sun elevation and tone mapped. Every lit mesh draws with a `LitMaterial`;
 * anything else (sprites, effects) is drawn as three draws it.
 */

/** The shared lighting constants (`mmorpg_presentation::lighting`), read from the module once it loaded. */
export type LightingTables = {
  noonElevationDegrees: number; moonLagHours: number;
  /** Aerial perspective (#526): contrast falls to 5 % here; the per-metre coefficients below redden distance least. */
  fogVisibilityMetres: number; fogExtinction: Vec3; fogInscattering: Vec3;
  /** Emissive presentation colours glow at this luminance, cd/m² (`EMISSIVE_NITS`). */
  emissiveNits: number;
  /**
   * The sun shadows (#1573): the native `SUN_SHADOWS` out to the same 160 m but in three cascades instead of four
   * (`sun_cascades`, #600), the far ones taking turns (#1083: the near one every frame, the two far ones every other
   * frame each; three-lighting `cascadeUpdateIntervals`), and a caster under `minCasterTexels` of a cascade casting
   * nothing there (three-lighting `minCasterTexels`).
   */
  sunShadows: SunShadows; cascadeUpdateIntervals: readonly number[]; minCasterTexels: number;
};

let tables: LightingTables | null = null;

/** The shared lighting constants; needs the module loaded. */
export function lightingTables(): LightingTables {
  tables ??= JSON.parse(wasm.lightingTables()) as LightingTables;
  return tables;
}

/** A material class's colour shift in Greyhaven's look: its linear base colour tint and, for leaves, a roughness. */
export type MaterialShift = { tint: Vec3; roughness: number | null };

/** Greyhaven's look's colour shifts (#1727, `wasm.lookMaterials`, `docs/ART_DIRECTION.md`), as the native client's. */
export type LookMaterials = { leaves: MaterialShift; woodAndRock: MaterialShift; ground: MaterialShift };

let shifts: LookMaterials | null = null;

/** Greyhaven's look's colour shifts of the nature library and the ground; needs the module loaded. */
export function lookMaterials(): LookMaterials {
  if (!shifts) {
    const v = wasm.lookMaterials();
    shifts = {
      leaves: { tint: [v[0]!, v[1]!, v[2]!], roughness: v[3]! < 0 ? null : v[3]! },
      woodAndRock: { tint: [v[4]!, v[5]!, v[6]!], roughness: null },
      ground: { tint: [v[7]!, v[8]!, v[9]!], roughness: null },
    };
  }
  return shifts;
}

const shiftedSources = new WeakMap<THREE.Material, Map<MaterialShift, THREE.Material>>();

/** A glTF `material` with a look's colour `shift` (native `frame::shifted`): its base colour tinted, its roughness replaced; one per source and shift. */
export function shiftedMaterial(material: THREE.Material, shift: MaterialShift): THREE.Material {
  let byShift = shiftedSources.get(material);
  if (!byShift) {
    byShift = new Map();
    shiftedSources.set(material, byShift);
  }
  let shifted = byShift.get(shift);
  if (!shifted) {
    shifted = material.clone();
    const standard = shifted as THREE.MeshStandardMaterial;
    standard.color?.multiply(new THREE.Color(...shift.tint));
    if (shift.roughness !== null && "roughness" in standard) { standard.roughness = shift.roughness; }
    byShift.set(shift, shifted);
  }
  return shifted;
}

/**
 * How far the sun or moon may turn and the camera move or turn before the atmosphere's sky-view and aerial-view LUTs
 * are drawn again (#1289, three-lighting `skyReuse`): radians, metres, radians. render-engine #171 measured 1.2–3 ms
 * of GPU a frame on the Greyhaven views at these tolerances with no visible change; the sky lags by at most them.
 */
export const SKY_REUSE = {
  lightTurn: THREE.MathUtils.degToRad(0.05),
  cameraMove: 1,
  cameraTurn: THREE.MathUtils.degToRad(0.25),
} as const;
/** `lighting` with Greyhaven's tone mapping, shadow filter, cascade cadence, caster cut-off and sky reuse. */
function configured(lighting: Lighting): Lighting {
  lighting.tonemapping = "tonyMcMapface";
  lighting.shadowFilter = "gaussian";
  const { cascadeUpdateIntervals, minCasterTexels } = lightingTables();
  lighting.cascadeUpdateIntervals = [...cascadeUpdateIntervals];
  lighting.minCasterTexels = minCasterTexels;
  lighting.skyReuse = { ...SKY_REUSE };
  return lighting;
}

/** The presentation materials' surface (`standard_material`). */
const ROUGHNESS = 0.86;
const METALLIC = 0.02;

/**
 * One frame's shared `SceneLight` (`wasm.sceneLight`'s layout): everything but the sun's and moon's directions. Without
 * the atmosphere (the character-selection stage, which keeps its page backdrop, or a browser lacking
 * `OES_texture_float_linear`/`EXT_color_buffer_float`) its analytic sunlight and sky ambient light the scene; the
 * canvas is then transparent where nothing is drawn, so the CSS sky shows.
 */
type SceneLight = {
  ev100: number; transmission: number; environmentIntensity: number; bounceNits: number; sunShadows: boolean;
  ambientNits: number; sunLux: number; moonLux: number; fogDensity: number;
  sunlight: Vec3; ambientColor: Vec3; sunColor: Vec3; moonColor: Vec3; bounceColor: Vec3; fogColor: Vec3;
  /** The fog's warm haze towards the sun (#1698, three-lighting `directionalLightColor`): colour, strength in alpha. */
  sunGlow: Vec4; sunGlowExponent: number;
  /** The day's wind (#1705, `mmorpg_presentation::foliage::wind_at`), three-lighting's `Lighting.wind`. */
  wind: Wind;
  /** Greyhaven's grade (#1705, `mmorpg_presentation::grading`), three-lighting's `Lighting.colorGrading`. */
  grade: ColorGrading;
  /**
   * Greyhaven's authored ground mist round the camera (#1713, `mmorpg_presentation::mist`): three-lighting's height
   * fog without a layer, its colour still sRGB; null away from it. WebGL 2 draws its glow without light shafts.
   */
  mist: (Omit<HeightFog, "color"> & { color: Vec3; volumes: MistVolume[] }) | null;
};

/** Floats `wasm.sceneLight` packs per mist volume. */
const MIST_VOLUME_FLOATS = 10;

/** A packed `grading::Grade` section: saturation, contrast, gamma, gain, lift. */
function gradeSection(v: ArrayLike<number>, at: number): ColorGradingSection {
  return { saturation: v[at]!, contrast: v[at + 1]!, gamma: v[at + 2]!, gain: v[at + 3]!, lift: v[at + 4]! };
}

function sceneLight(toSunUp: number, frame: LightingFrame, eye: THREE.Vector3): SceneLight {
  const { hour, interior, sky, viewer } = frame;
  const v = wasm.sceneLight(toSunUp, interior, sky, RAW_SUNLIGHT, hour, viewer?.[0], viewer?.[1], eye.x, eye.z);
  // The wasm binding returns adjacent RGB triples after the scalar fields.
  const rgb = (at: number): Vec3 => [v[at]!, v[at + 1]!, v[at + 2]!];
  return {
    ev100: v[0]!, transmission: v[1]!, environmentIntensity: v[2]!, bounceNits: v[3]!, sunShadows: v[4] === 1,
    ambientNits: v[5]!, sunLux: v[6]!, moonLux: v[7]!, fogDensity: v[8]!,
    sunlight: rgb(9), ambientColor: rgb(12), sunColor: rgb(15), moonColor: rgb(18), bounceColor: rgb(21), fogColor: rgb(24),
    sunGlow: [v[27]!, v[28]!, v[29]!, v[30]!], sunGlowExponent: v[31]!,
    wind: { direction: [v[32]!, v[33]!], strength: v[34]!, gustStrength: v[35]!, gustSpacing: v[36]!, gustSpeed: v[37]! },
    grade: {
      global: { exposure: v[38]!, temperature: v[39]!, tint: v[40]!, postSaturation: v[41]! },
      shadows: gradeSection(v, 42), midtones: gradeSection(v, 47), highlights: gradeSection(v, 52),
    },
    mist: mist(v),
  };
}

/** The mist block after the grade: its volume count, colour, glow, exponent, then each volume. */
function mist(v: Float32Array): SceneLight["mist"] {
  const count = v[57]!;
  if (count === 0) return null;
  const volumes: MistVolume[] = [];
  for (let index = 0; index < count; index += 1) {
    const at = 66 + index * MIST_VOLUME_FLOATS;
    const density = v[at + 9]!;
    volumes.push(v[at] === 0
      ? { shape: "box", min: [v[at + 1]!, v[at + 2]!, v[at + 3]!], max: [v[at + 4]!, v[at + 5]!, v[at + 6]!], falloff: v[at + 7]!, edge: v[at + 8]!, density }
      : { shape: "sphere", center: [v[at + 1]!, v[at + 2]!, v[at + 3]!], radius: v[at + 4]!, density });
  }
  return {
    color: [v[58]!, v[59]!, v[60]!], directionalLightColor: [v[61]!, v[62]!, v[63]!, v[64]!], directionalLightExponent: v[65]!,
    volumes,
  };
}

/** Linear 0–1 channels of an sRGB `#rrggbb` colour or 0xrrggbb number. */
export function linearRgb(color: string | number): Vec3 {
  const value = new THREE.Color(color);
  return [value.r, value.g, value.b];
}

function linear(channel: number): number {
  return channel <= 0.04045 ? channel / 12.92 : ((channel + 0.055) / 1.055) ** 2.4;
}

/** The `LitMaterial` for a presentation node or instance batch (the native `standard_material`). */
export function presentationMaterial({ node }: RendererMaterialRequest): THREE.Material {
  const opacity = node.opacity ?? 1;
  const material = new LitMaterial({
    baseColor: linearRgb(node.color ?? 0xffffff),
    alpha: opacity,
    alphaMode: opacity < 1 ? "blend" : "opaque",
    emissive: linearRgb(node.emissive ?? 0x000000).map((channel) => channel * lightingTables().emissiveNits) as unknown as Vec3,
    perceptualRoughness: opacity < 1 && node.unlit !== true ? 0.3 : ROUGHNESS,
    metallic: opacity < 1 ? 0 : METALLIC,
    doubleSided: node.doubleSided === true,
    unlit: node.unlit === true,
  });
  // Blended water/foam receives shadows without stamping an opaque silhouette on its bed.
  // The visible blend shader ignores this cutoff; shadow variants share the uniform.
  if (opacity < 1) material.uniforms.alphaCutoff = { value: 1 };
  return material;
}

const converted = new WeakMap<THREE.Material, LitMaterial>();

/** The `LitMaterial` for a glTF (or other three) material, one per source material. */
export function litMaterial(material: THREE.Material): THREE.Material {
  if ((material as Partial<LitMaterial>).isLitMaterial) { return material; }
  let lit = converted.get(material);
  if (!lit) {
    if (material instanceof THREE.MeshLambertMaterial || material instanceof THREE.MeshPhongMaterial) {
      lit = new LitMaterial({
        baseColor: [material.color.r, material.color.g, material.color.b], alpha: material.opacity,
        alphaMode: material.transparent ? "blend" : "opaque", perceptualRoughness: ROUGHNESS, metallic: METALLIC,
        doubleSided: material.side === THREE.DoubleSide,
      });
    } else {
      lit = LitMaterial.fromGltf(material);
    }
    lit.name = material.name;
    converted.set(material, lit);
  }
  return lit;
}

/** What a preset (or a review's before shot) draws of the foliage (#1705): backlit leaves, alpha-to-coverage edges, back faces keeping authored normals. */
export type FoliageLook = { backlight: boolean; coverage: boolean; keep: boolean };

/**
 * The `LitMaterial` of a plant's glTF material (#1705; `LitMaterial.fromGltf`'s fields) in a foliage `look`: it moves in
 * `Lighting.wind` (`plant` is `mmorpg-wasm`'s `plantFoliage`: sway, height, branch, flutter, then the backlight); its
 * `leaves` flutter, let the light through and anti-alias their masked edges, bark only bends. The native client's
 * `frame::foliage_material`.
 */
export function foliageMaterial(material: THREE.Material, plant: ArrayLike<number>, leaves: boolean, look: FoliageLook): LitMaterial {
  const m = material as THREE.MeshStandardMaterial;
  const masked = !m.transparent && m.alphaTest > 0;
  const e = m.emissive;
  const strength = m.emissiveIntensity ?? 1;
  const lit = new LitMaterial({
    baseColor: m.color ? [m.color.r, m.color.g, m.color.b] : [1, 1, 1],
    alpha: m.opacity ?? 1,
    baseColorTexture: m.map ?? null,
    alphaMode: m.transparent ? "blend" : masked ? (leaves && look.coverage ? "alphaToCoverage" : "mask") : "opaque",
    alphaCutoff: masked ? m.alphaTest : 0.5,
    doubleSided: m.side === THREE.DoubleSide,
    backFaceNormals: look.keep ? "keep" : "flip",
    metallic: m.metalness ?? 0,
    perceptualRoughness: m.roughness ?? 1,
    metallicRoughnessTexture: m.roughnessMap ?? m.metalnessMap ?? null,
    normalMapTexture: m.normalMap ?? null,
    occlusionTexture: m.aoMap ?? null,
    emissive: e ? [e.r * strength, e.g * strength, e.b * strength] : [0, 0, 0],
    emissiveTexture: m.emissiveMap ?? null,
    wind: { sway: plant[0]!, height: plant[1]!, branch: plant[2]!, flutter: leaves ? plant[3]! : 0, weights: "height" },
    translucency: leaves && look.backlight && plant[4]! > 0
      ? { diffuseTransmission: plant[4]!, thickness: plant[5]!, forwardScatter: plant[6]!, forwardScatterExponent: plant[7]! }
      : null,
  });
  lit.name = material.name;
  return lit;
}

/**
 * Stand-ins for the lit meshes under `roots` (#1758), one per program they draw with, in a scene of their own for
 * three-lighting's `prepare`. three keys a program on the mesh as well as the material: an instance colour defines
 * `USE_INSTANCING_COLOR`, a four-component vertex colour or morph targets their own defines, and a custom depth
 * material draws the shadow views. A stand-in shares the mesh's geometry and copies those, so it compiles the very
 * programs the mesh draws with (#1799): three-lighting's `prepareMaterials` triangle has no instance colour, which
 * compiled a variant the tinted kit levels and the grass never use (and broke the grass, whose vertex stage reads
 * `instanceColor`). Skinned and batched meshes are left out: their first frame compiles them.
 */
export function kitStandIns(roots: readonly THREE.Object3D[]): THREE.Scene {
  const seen = new Set<string>();
  const scene = new THREE.Scene();
  for (const root of roots) {
    root.traverse((object) => {
      if (!(object instanceof THREE.Mesh) || object instanceof THREE.SkinnedMesh || object instanceof THREE.BatchedMesh) { return; }
      const geometry = object.geometry as THREE.BufferGeometry;
      const instanced = object instanceof THREE.InstancedMesh;
      const colored = instanced && object.instanceColor !== null;
      const shape = `${geometry.getAttribute("color")?.itemSize ?? 0}:${Object.keys(geometry.morphAttributes).length > 0}`;
      const depth = `${object.customDepthMaterial?.uuid ?? ""}:${object.customDistanceMaterial?.uuid ?? ""}`;
      for (const material of Array.isArray(object.material) ? object.material : [object.material]) {
        if (!(material as Partial<LitMaterial>).isLitMaterial) { continue; }
        const key = `${material.uuid}:${instanced}:${colored}:${shape}:${depth}`;
        if (seen.has(key)) { continue; }
        seen.add(key);
        const standIn = instanced ? new THREE.InstancedMesh(geometry, material, 1) : new THREE.Mesh(geometry, material);
        if (colored) { (standIn as THREE.InstancedMesh).instanceColor = new THREE.InstancedBufferAttribute(new Float32Array([1, 1, 1]), 3); }
        standIn.customDepthMaterial = object.customDepthMaterial;
        standIn.customDistanceMaterial = object.customDistanceMaterial;
        standIn.frustumCulled = false;
        standIn.castShadow = true;
        scene.add(standIn);
      }
    });
  }
  return scene;
}

/** Gives every mesh under `root` the `LitMaterial` of its material (shared sources stay shared). */
export function litObject<T extends THREE.Object3D>(root: T): T {
  root.traverse((object) => {
    if (!(object instanceof THREE.Mesh)) { return; }
    object.material = Array.isArray(object.material) ? object.material.map(litMaterial) : litMaterial(object.material);
  });
  return root;
}

/**
 * One frame's lighting inputs: the hour, whether the atmosphere draws the sky (the world) or the page shows through
 * (the selection stage), the fog colour (`#rrggbb`, null for none) and the point lights.
 */
/** `seconds`: the presentation clock water ripples move with (#1342, three-lighting `Lighting.time`); 0 when omitted. */
export type LightingFrame = {
  hour: number; sky: boolean; interior: number; fog: boolean; pointLights: Float32Array | null; seconds?: number;
  /** Projected player's X and Z in metres, absent on the character stage and in the arena. */
  viewer: readonly [number, number] | null;
};

const negate = ([x, y, z]: Vec3): Vec3 => [-x, -y, -z];
/** The least an idle slice gives a step: an idle period this short still makes progress. */
const MIN_IDLE_STEP_MS = 4;

/** A port as Node and Bun have it: a listening port keeps their process alive unless unreferenced. */
type TaskPort = MessagePort & { ref?(): void; unref?(): void };

let taskChannel: MessageChannel | null | undefined;
const taskQueue: (() => void)[] = [];

/**
 * The channel steps take their tasks from, made on first use. Outside a browser its listening port holds the process
 * open only while a step waits (#1923: the work evidence ran to completion and then never exited).
 */
function stepChannel(): MessageChannel | null {
  if (taskChannel === undefined) {
    taskChannel = typeof MessageChannel === "function" ? new MessageChannel() : null;
    if (taskChannel) {
      const port = taskChannel.port1 as TaskPort;
      port.onmessage = () => {
        taskQueue.shift()?.();
        if (taskQueue.length === 0) { port.unref?.(); }
      };
      port.unref?.();
    }
  }
  return taskChannel;
}

/** Resolves in a task of its own, without a timer's clamping, with the step budget it allows. */
function nextTask(): Promise<number> {
  return new Promise((resolve) => {
    const channel = stepChannel();
    if (!channel) { setTimeout(() => resolve(PREPARE_STEP_MS), 0); return; }
    taskQueue.push(() => resolve(PREPARE_STEP_MS));
    (channel.port1 as TaskPort).ref?.();
    channel.port2.postMessage(null);
  });
}

/** Resolves in the next idle period (a timer without idle callbacks), with what of it a step may take. */
function nextIdle(): Promise<number> {
  return new Promise((resolve) => {
    if (typeof requestIdleCallback !== "function") { setTimeout(() => resolve(PREPARE_STEP_MS), 0); return; }
    requestIdleCallback((deadline) => {
      resolve(Math.min(PREPARE_STEP_MS, Math.max(MIN_IDLE_STEP_MS, deadline.timeRemaining())));
    }, { timeout: 1_000 });
  });
}

/** A step in the browser's performance timeline (`vale:prepare:<phase>`), for profiles and traces. */
function measureStep(phase: string, start: number): void {
  if (typeof performance === "undefined" || typeof performance.measure !== "function") { return; }
  performance.measure(`vale:prepare:${phase}`, { start, end: performance.now() });
}

/** The page's `Lighting`: the day clock's sun and moon, the sky, fog and the scenery's point lights. */
export class GreyhavenLighting {
  #lighting: Lighting | null = null;
  #frame: LightingFrame | null = null;
  /** Whether the browser can draw the atmosphere; known at the first draw. */
  #skySupported: boolean | null = null;
  /** Greyhaven's sun path (`mmorpg_presentation::lighting`), once the module loaded. */
  #dayCycle: DayCycle | null = null;
  /** The direction sunlight travelled at the last configured frame while the sun cast shadows. */
  #sunShadow: Vec3 | null = null;
  #luts: ToneMappingLuts | null = null;
  /** The graphics preset's shadow profile (#1383), resolved against the drawing context at the next frame. */
  #quality: QualityProfile = "high";
  #waterEffectsHidden = false;
  #resolved: ResolvedQuality | null = null;
  #resolvedContext: WebGL2RenderingContext | null = null;
  /** The shared sun shadows within the resolved profile's cascades, once resolved. */
  #sunShadows: SunShadows | null = null;

  /**
   * Loads the tone-mapping LUTs from `base`, where `vite.config.ts` copies them (`luts/`), and the module that owns the
   * lighting curves; nothing draws before.
   */
  readonly #base: string;
  #started = false;
  constructor(base: string, deferred = false) {
    this.#base = base;
    if (!deferred) this.start();
  }

  start(): void {
    if (this.#started) return;
    this.#started = true;
    const base = this.#base;
    void Promise.all([loadToneMappingLuts({
      tonyMcMapface: `${base}luts/tony_mc_mapface.ktx2`,
      agx: `${base}luts/AgX-default_contrast.ktx2`,
    }), loadWasm(), shadowLodReady]).then(([luts]) => {
      this.#luts = luts;
      const shared = lightingTables();
      this.#dayCycle = new DayCycle({ noonElevation: THREE.MathUtils.degToRad(shared.noonElevationDegrees), moonLagHours: shared.moonLagHours });
      this.#lighting = configured(new Lighting(luts));
    });
  }

  /**
   * The graphics preset's shadow profile (#1383, three-lighting's `quality`, render-engine #202): `high` keeps the
   * lighting as configured here, `medium` and `low` only limit it (smaller maps, fewer cascades, cascades redrawn less
   * often, small casters dropped, the hardware filter). It takes effect at the next frame drawn.
   */
  setQuality(profile: QualityProfile): void {
    if (profile === this.#quality) return;
    this.#quality = profile;
    this.#resolved = null;
  }

  /** Review only (#1530): the water drawn without its effects (render-engine#229), so one build shoots it before and after. */
  setWaterEffects(shown: boolean): void {
    if (shown === !this.#waterEffectsHidden) return;
    this.#waterEffectsHidden = !shown;
    this.#resolved = null;
  }

  /** Review only (#1698): the fog drawn without its sun glow, so one build shoots it before and after. */
  setSunGlow(shown: boolean): void {
    this.#sunGlowHidden = !shown;
  }
  #sunGlowHidden = false;

  /** The graphics preset's foliage wind and colour grade (#1705), from the next frame. */
  setFoliage(wind: boolean, grading: boolean): void {
    this.#wind = wind;
    this.#grading = grading;
  }
  #wind = true;
  #grading = true;

  /** Review only (#1705): drawn without the wind and the colour grade, so one build shoots them before and after. */
  setFoliageEffects(shown: boolean): void {
    this.#foliageHidden = !shown;
  }
  #foliageHidden = false;

  /** The shadow profile in effect and what this context could not give it, once a frame resolved it. */
  get quality(): ResolvedQuality | null {
    return this.#resolved;
  }

  /**
   * Resolves the profile against `renderer`'s context; a new map size needs a new `Lighting`. Only a live context
   * answers: a lost one reports no texture limit, which would size every shadow map at zero. The resolution holds
   * while the context it read lives.
   */
  #resolveQuality(renderer: THREE.WebGLRenderer): void {
    const luts = this.#luts;
    let lighting = this.#lighting;
    if (!lighting || !luts || (this.#resolved && this.#resolvedContext?.isContextLost() === false)) return;
    const gl = renderer.getContext() as WebGL2RenderingContext;
    if (gl.isContextLost()) return;
    const capabilities = webgl2Capabilities(gl);
    if (!(capabilities.maxTextureSize > 0)) return;
    this.#resolvedContext = gl;
    const resolved = resolveQuality(this.#quality, capabilities);
    const sizes = lightingOptions(resolved);
    if (sizes.shadowMapSize !== lighting.shadowMapSize || sizes.pointShadowMapSize !== lighting.pointShadowMapSize) {
      lighting.dispose();
      lighting = new Lighting(luts, sizes);
      this.#lighting = lighting;
    }
    configured(lighting);
    // The sun is set per frame from `#sunShadows`; the profile limits the rest once.
    const sun = lighting.sun;
    lighting.sun = null;
    applyQuality(lighting, resolved);
    lighting.sun = sun;
    if (this.#waterEffectsHidden) { lighting.waterEffects = []; }
    const shared = lightingTables().sunShadows;
    this.#sunShadows = { ...shared, numCascades: Math.min(shared.numCascades, resolved.settings.sunCascades) };
    this.#resolved = resolved;
  }

  /** Whether the lighting has loaded, so `prepare` compiles its own passes' programs (#855). */
  get ready(): boolean {
    return this.#lighting !== null && this.#dayCycle !== null;
  }

  /** Whether the last frame's sky is the atmosphere's; otherwise the page (the CSS sky) shows through. */
  get drawsSky(): boolean {
    return this.#frame?.sky === true && this.#skySupported !== false;
  }

  /**
   * The direction sunlight travelled at the last drawn frame while the sun cast shadows, or null (#1038): the placed
   * kits keep the off-screen casters whose shadow it may throw into view.
   */
  get sunShadowDirection(): Vec3 | null {
    return this.#sunShadow;
  }

  /** Sets the lights for the next frame. */
  apply(frame: LightingFrame): void {
    this.#frame = frame;
  }

  /** The native client's `frame::scene` for `frame`: the shared `SceneLight` bound to three. */
  #configure(lighting: Lighting, dayCycle: DayCycle, frame: LightingFrame, eye: THREE.Vector3): void {
    const { hour, fog, pointLights } = frame;
    const shared = lightingTables();
    const sun = dayCycle.toSun(hour);
    const light = sceneLight(sun[1], frame, eye);
    const { transmission } = light;
    lighting.ev100 = light.ev100;
    lighting.time = frame.seconds ?? 0;
    const shadows = light.sunShadows ? (this.#sunShadows ?? shared.sunShadows) : null;
    this.#sunShadow = null;
    if (this.drawsSky) {
      lighting.sky = { ...DEFAULT_SKY, environmentIntensity: light.environmentIntensity };
      lighting.clearColor = [0, 0, 0];
      lighting.clearAlpha = 1;
      lighting.sun = { direction: negate(sun), color: light.sunColor, illuminance: light.sunLux * transmission, shadows };
      if (shadows) { this.#sunShadow = negate(sun); }
      lighting.moon = { direction: negate(dayCycle.toMoon(hour)), color: light.moonColor, illuminance: light.moonLux * transmission };
      // The sky's environment light is the ambient light, plus the sunlit ground's bounce by day.
      lighting.ambient = { color: light.bounceColor, brightness: light.bounceNits };
    } else {
      lighting.sky = null;
      lighting.moon = null;
      lighting.clearAlpha = 0;
      const lux = Math.max(...light.sunlight);
      // One directional light: the sun while it outshines the moon, then the moon.
      if (lux > light.moonLux) {
        lighting.sun = { direction: negate(sun), color: light.sunlight.map((channel) => channel / lux) as unknown as Vec3, illuminance: lux * transmission, shadows };
        if (shadows) { this.#sunShadow = negate(sun); }
      } else {
        const moon = dayCycle.toMoon(hour);
        lighting.sun = moon[1] > 0 ? { direction: negate(moon), color: light.moonColor, illuminance: light.moonLux * transmission, shadows: null } : null;
      }
      lighting.ambient = { color: light.ambientColor, brightness: light.ambientNits };
    }
    const scaleFog = ([r, g, b]: Vec3): Vec3 => [r * light.fogDensity, g * light.fogDensity, b * light.fogDensity];
    lighting.fog = fog ? {
      color: [linear(light.fogColor[0]), linear(light.fogColor[1]), linear(light.fogColor[2]), 1],
      falloff: FogFalloff.atmospheric(scaleFog(shared.fogExtinction), scaleFog(shared.fogInscattering)),
      // The warm haze towards the sun (#1698), as the native scene's.
      directionalLightColor: this.#sunGlowHidden ? [0, 0, 0, 0] : light.sunGlow,
      directionalLightExponent: light.sunGlowExponent,
    } : null;
    // The day's wind through the foliage and Greyhaven's grade (#1705), as the native viewport's; neither on the
    // character stage.
    const atmosphere = this.drawsSky && !this.#foliageHidden;
    lighting.wind = atmosphere && this.#wind ? light.wind : null;
    const graded = atmosphere && this.#grading;
    lighting.colorGrading = graded ? light.grade : DEFAULT_COLOR_GRADING;
    lighting.debandDither = graded;
    // The authored ground mist (#1713), as the native scene's height fog: volumes only, no layer, glow without shafts.
    const mist = fog ? light.mist : null;
    lighting.heightFog = mist ? {
      ...mist,
      color: [linear(mist.color[0]), linear(mist.color[1]), linear(mist.color[2])],
      density: 0,
    } : null;
    const lights: PointLight[] = [];
    if (pointLights) {
      for (let index = 0; index + 8 <= pointLights.length; index += 8) {
        lights.push({
          position: [pointLights[index]!, pointLights[index + 1]!, pointLights[index + 2]!],
          color: [linear(pointLights[index + 3]!), linear(pointLights[index + 4]!), linear(pointLights[index + 5]!)],
          intensity: pointLights[index + 6]!,
          range: pointLights[index + 7]!,
          radius: 0.1,
          shadows: null,
        });
      }
    }
    lighting.pointLights = lights;
  }

  /** The renderer's `draw` hook: the whole frame through `Lighting.render`, or nothing until it loaded. */
  draw(renderer: THREE.WebGLRenderer, scene: THREE.Scene, camera: THREE.PerspectiveCamera): void {
    this.#renderer = renderer;
    this.#resolveQuality(renderer);
    const lighting = this.#lighting;
    const dayCycle = this.#dayCycle;
    if (!lighting || !dayCycle || !this.#frame) {
      renderer.clear();
      return;
    }
    this.#skySupported ??= renderer.extensions.has("OES_texture_float_linear") && renderer.extensions.has("EXT_color_buffer_float");
    this.#configure(lighting, dayCycle, this.#frame, camera.position);
    this.#configuredFor = null;
    onceAcrossPasses(scene, () => profileRenderPasses(renderer, scene, camera, lighting.sky !== null, () => lighting.render(renderer, scene, camera)));
  }

  /**
   * The renderer's `prepare` hook (#855): creates every program `draw` would draw the frame `apply` last set with (its
   * sky, sun cascades, local-light views, HDR and tone-mapping passes, with the defines each pass gives the lit
   * materials), drawing nothing, so that frame creates none, and uploads the buffers and textures it draws. It runs in
   * steps of at most `PREPARE_STEP_MS` (three-lighting's `prepareSteps`, render-engine#580): Enter World's one task
   * per step, the selection prebuild's one idle slice per step, with the turntable drawing in between. Each step puts
   * this frame's lighting back first. Resolves once the programs have linked and the uploads are done. Before the
   * lighting loaded, three's own programs.
   */
  prepare(renderer: THREE.WebGLRenderer, scene: THREE.Scene, camera: THREE.PerspectiveCamera): Promise<unknown> {
    this.#resolveQuality(renderer);
    const parallel = renderer.extensions.has("KHR_parallel_shader_compile");
    // Inside `pacedPrepare` and `pacedEntry`, the programs it creates are issued a few per frame (#855).
    const links = this.#pacing && parallel ? this.#pacedLinks(renderer) : null;
    const lighting = this.#lighting;
    const dayCycle = this.#dayCycle;
    const frame = this.#frame;
    if (!lighting || !dayCycle || !frame) {
      return links ? links.hold(() => renderer.compileAsync(scene, camera)) : renderer.compileAsync(scene, camera);
    }
    this.#skySupported ??= renderer.extensions.has("OES_texture_float_linear") && renderer.extensions.has("EXT_color_buffer_float");
    const eye = camera.position.clone();
    this.#configure(lighting, dayCycle, frame, eye);
    const steps = lighting.prepareSteps(renderer, scene, camera);
    this.#configuredFor = steps;
    this.prepareWork.preparations += 1;
    // Enter World has no turntable to keep smooth: the next step goes in the next task.
    const next = this.#pace === ENTRY_PACE ? nextTask : nextIdle;
    const step = (budget: number): boolean => {
      // A frame drawn since (the turntable) configured the lighting for itself.
      if (this.#configuredFor !== steps) {
        this.#configure(lighting, dayCycle, frame, eye);
        this.#configuredFor = steps;
      }
      const done = links ? links.hold(() => steps.step(budget)) : steps.step(budget);
      this.prepareWork.steps += 1;
      this.prepareWork.longestStepMs = Math.max(this.prepareWork.longestStepMs, steps.work.longestStepMs);
      return done;
    };
    return (async () => {
      while (true) {
        const budget = await next();
        const started = performance.now();
        const done = step(budget);
        measureStep(steps.phase, started);
        if (done) { return; }
      }
    })();
  }

  /** The stepped prepare the lighting was last configured for; null once a frame configured it for itself. */
  #configuredFor: object | null = null;

  /** What the stepped prepares did (`?debug`'s prebuild report, #580). */
  readonly prepareWork = { preparations: 0, steps: 0, longestStepMs: 0 };

  /** The renderer `draw` last drew with: the one `prepareRoots` compiles for. */
  #renderer: THREE.WebGLRenderer | null = null;

  /**
   * Compiles the programs of `roots`' kit materials before they first draw (#1758, render-engine #322): three-lighting's
   * `prepare` over stand-ins of their meshes (`kitStandIns`, #1799), in every pass the last drawn frame had. With
   * `KHR_parallel_shader_compile` it resolves once they linked; without, at once, as `prepare` does. Skinned and batched
   * meshes are left to their first frame: the stand-ins draw neither. Nothing before the first draw.
   */
  prepareRoots(roots: readonly THREE.Object3D[], camera: THREE.PerspectiveCamera): Promise<unknown> {
    const renderer = this.#renderer;
    const lighting = this.#lighting;
    if (!renderer || !lighting) { return Promise.resolve(); }
    const standIns = kitStandIns(roots);
    if (standIns.children.length === 0) { return Promise.resolve(); }
    const parallel = renderer.extensions.has("KHR_parallel_shader_compile");
    // While Enter World paces its links (#1919), the kits arriving with it are paced with them.
    const linked = this.#pacing && parallel ? this.#pacedLinks(renderer).hold(() => lighting.prepare(renderer, standIns, camera))
      : lighting.prepare(renderer, standIns, camera);
    if (parallel) { return linked; }
    linked.catch((error: unknown) => console.warn("Preparing the kit materials' programs failed.", error));
    return Promise.resolve();
  }

  #pacing = false;
  #links: PacedLinks | null = null;
  /** How `#links` issues: faster, and fence-paced, while Enter World waits on them (#1919). */
  #pace: PacedLinkPace = SELECTION_PACE;

  #pacedLinks(renderer: THREE.WebGLRenderer): PacedLinks {
    const gl = renderer.getContext() as WebGL2RenderingContext;
    if (this.#links?.gl !== gl) {
      this.#links?.issueAll();
      this.#links = new PacedLinks(gl);
      this.#links.pace = this.#pace;
    }
    return this.#links;
  }

  #setPace(pace: PacedLinkPace): void {
    this.#pace = pace;
    if (this.#links) { this.#links.pace = pace; }
  }

  /**
   * Runs `prepare`, whose renderer prepares through this lighting, holding the shader compiles and links it creates and
   * issuing them a few per animation frame (`PacedLinks`, #855): the selection prebuild's prepare, which otherwise
   * saturates the GPU process for about 350 ms while the turntable draws. Its promise resolves once they all linked.
   */
  pacedPrepare<T>(prepare: () => T): T {
    this.#pacing = true;
    try {
      return prepare();
    } finally {
      this.#pacing = false;
    }
  }

  /**
   * Runs Enter World's `prepare` (#1919) with its program links paced too (`ENTRY_PACE`), and the programs a selection
   * prebuild still holds issued at that pace rather than all at once: the lighting's prepare polls each program's link
   * status, and a status query waits on the page's main thread until the GPU process has worked through everything
   * issued before it (1.3 s of the cold entry on ANGLE's GL backend). Resolves as `prepare` does.
   */
  async pacedEntry<T>(prepare: () => Promise<T>): Promise<T> {
    this.#pacing = true;
    this.#setPace(ENTRY_PACE);
    try {
      return await prepare();
    } finally {
      this.#pacing = false;
      this.#setPace(SELECTION_PACE);
    }
  }

  /** What link pacing did so far (`?debug`'s prebuild report). */
  get pacedLinkWork(): PacedLinkWork | null { return this.#links?.work ?? null; }
}

const skeletonUpdate = THREE.Skeleton.prototype.update;
/** Per held skeleton, the pose revision its bone texture holds (`HeldMatrices`, #1257). */
const uploadedPose = new WeakMap<THREE.Skeleton, number>();
/** The frame's skeletons already brought up to date; cleared after each frame's passes. */
const updatedSkeletons = new Set<THREE.Skeleton>();
/** Skeletons whose bone matrices were recomputed (and bone textures re-uploaded) since the last `takeSkeletonUpdates`. */
let skeletonUpdates = 0;

/** Bone matrix recomputations (each a bone texture upload) since the last call (#1257). */
export function takeSkeletonUpdates(): number {
  const updates = skeletonUpdates;
  skeletonUpdates = 0;
  return updates;
}

function skeletonUpdateOnce(this: THREE.Skeleton): void {
  if (updatedSkeletons.has(this)) { return; }
  updatedSkeletons.add(this);
  // A held skeleton whose root was not posed since its texture last uploaded keeps it.
  const pose = HeldMatrices.poseOf(this);
  if (pose !== undefined) {
    if (uploadedPose.get(this) === pose) { return; }
    uploadedPose.set(this, pose);
  }
  skeletonUpdates += 1;
  skeletonUpdate.call(this);
}

/** The scene's world matrices, already current for the frame's passes. */
function matricesCurrent(): void {}

/**
 * Runs `passes` (one `renderer.render` per sun cascade, local shadow view and the main pass) with the scene's world
 * matrices and skeletons brought up to date once: three redoes both in every `render` call, though nothing moves
 * between the passes of one frame, recomputing every world matrix and re-uploading every bone texture each time. The
 * lighting's own frame asks the scene for its world matrices once more before its passes (render-engine's `#frame`);
 * they were brought up to date just before, so that second walk of every node is skipped too (#1257).
 */
export function onceAcrossPasses(scene: THREE.Scene, passes: () => void): void {
  const autoUpdate = scene.matrixWorldAutoUpdate;
  // Unconditionally, as the lighting's frame did.
  scene.updateMatrixWorld();
  scene.matrixWorldAutoUpdate = false;
  const ownUpdate = Object.hasOwn(scene, "updateMatrixWorld") ? scene.updateMatrixWorld : null;
  scene.updateMatrixWorld = matricesCurrent;
  THREE.Skeleton.prototype.update = skeletonUpdateOnce;
  try {
    passes();
  } finally {
    THREE.Skeleton.prototype.update = skeletonUpdate;
    updatedSkeletons.clear();
    if (ownUpdate) { scene.updateMatrixWorld = ownUpdate; } else { delete (scene as Partial<THREE.Scene>).updateMatrixWorld; }
    scene.matrixWorldAutoUpdate = autoUpdate;
  }
}
