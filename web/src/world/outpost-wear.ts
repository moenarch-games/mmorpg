import * as THREE from "three";
import type { GLTF } from "three/examples/jsm/loaders/GLTFLoader.js";

/** The Outpost kit's wear masks entry (asset-tooling docs/outpost-kit.md#wear-masks); older bundles lack it. */
export const OUTPOST_WEAR_MASKS = "outpost.kit.wear-masks";

/**
 * How each kit material ages, and which texture's mask it reads: plaster stains and shows a subdued clay undercoat,
 * timber and planks grey, stone and roofs gather moss, and roofs lose units to a dark brown recess.
 */
const KINDS: Readonly<Record<string, { kind: number; mask: string }>> = {
  "outpost-plaster": { kind: 0, mask: "plaster" },
  "outpost-timber": { kind: 1, mask: "wood" },
  "outpost-wood": { kind: 1, mask: "wood" },
  "outpost-stone": { kind: 2, mask: "stone" },
  "outpost-shingle": { kind: 3, mask: "shingle" },
  "outpost-slate": { kind: 3, mask: "slate" },
};

/** Shared Outpost roof identifiers. The caller supplies the linear-data wearMask sampler. */
export const OUTPOST_ROOF_UNITS_GLSL = /* glsl */ `
#define UNIT_IDS 64.0
// An avalanching 32-bit integer hash (Chris Wellons' lowbias32), as roofUnitHash below.
uint lowbias32(uint v) { v ^= v >> 16; v *= 0x7feb352du; v ^= v >> 15; v *= 0x846ca68bu; v ^= v >> 16; return v; }
// A roof unit's id (R, unfiltered). UASTC blurs R across joints, so a pixel or two there decodes to a foreign id (1-3 %
// of the pixels, which dropped stray specks): a pixel that no neighbour 2 texels away agrees with takes the id two of
// them share.
uint roofUnitId(ivec2 t, ivec2 size) { return uint(texelFetch(wearMask, (t % size + size) % size, 0).r * UNIT_IDS); }
uint roofUnitAt(ivec2 t, ivec2 size) {
    uint c = roofUnitId(t, size), l = roofUnitId(t - ivec2(2, 0), size), r = roofUnitId(t + ivec2(2, 0), size);
    uint d = roofUnitId(t - ivec2(0, 2), size), up = roofUnitId(t + ivec2(0, 2), size);
    if (c == l || c == r || c == d || c == up) return c;
    if (l == r || l == d || l == up) return l;
    if (r == d || r == up) return r;
    return d == up ? d : c;
}
uint roofOccurrence(vec2 vUv, out ivec2 tile) {
    ivec2 size = textureSize(wearMask, 0);
    ivec2 texel = clamp(ivec2(fract(vUv) * vec2(size)), ivec2(0), size - 1);
    uint unit = roofUnitAt(texel, size);
    // The unit at the row's u = 0 straddles the 1 m seam: key both its halves by the seam's tile, or they drop apart.
    // The kit's roofs run V on down the slope (asset-tooling#898), so floor(uv) tells a roof's tiles apart.
    float u = unit == roofUnitAt(ivec2(0, texel.y), size) ? floor(vUv.x + 0.5) : floor(vUv.x);
    tile = ivec2(int(u), int(floor(vUv.y)));
    return unit;
}
uint roofOccurrenceHash(vec2 vUv, uint vPlacement) {
    ivec2 origin;
    uint unit = roofOccurrence(vUv, origin);
    uvec2 tile = uvec2(origin + 32768);
    // Nested, not XORed products: a linear mix of the keys drops units in lattices (runs and columns of holes).
    uint h = lowbias32(unit ^ lowbias32(tile.x ^ lowbias32(tile.y ^ lowbias32(vPlacement))));
    return h;
}
`;

/**
 * Ages a sampled material by the draw's wear in [0, 1] (`vWear`) from its texture's mask: R when plaster reveals its
 * undercoat or a roof unit's id, G how much full wear darkens it, B the undercoat tone or when moss settles, and A
 * (roofs) how far a pixel turns to the recess when its unit is gone. Plaster keeps a subdued undercoat (#801): nearly
 * black pixels without missing geometry read as rendering corruption. A roof's missing unit instead leaves the kit's
 * soft-edged brown recess, often with a broken stub (asset-tooling docs/outpost-kit.md#wear-masks, #1396).
 */
const WEAR_FRAGMENT = /* glsl */ `
uniform sampler2D wearMask;
in float vWear;
#if OUTPOST_WEAR_KIND == 3
flat in uint vPlacement;
// The share of roof units missing at full wear (the recipe's MISSING_SHARE) and the A from which
// a missing unit is a hole rather than the broken piece that stays (RECESS_HOLE).
#define MISSING_SHARE 0.07
#define RECESS_HOLE 0.75
${OUTPOST_ROOF_UNITS_GLSL}
#endif

MaterialSample sampleMaterial() {
    MaterialSample m = sampleCleanMaterial();
    float wear = clamp(vWear, 0.0, 1.0);
    if (wear <= 0.0) return m;
    vec4 mask = texture(wearMask, vUv);
    vec3 base = m.baseColor.rgb;
    float lum = dot(base, vec3(0.2126, 0.7152, 0.0722));
#if OUTPOST_WEAR_KIND == 0
    // Plaster: dulled towards ochre with stains and a visible, but not almost black, clay undercoat.
    float reveal = clamp((wear - mask.r) * 20.0, 0.0, 1.0);
    float rim = clamp((wear - mask.r) * 20.0 + 1.5, 0.0, 1.0) - reveal;
    base = mix(base, vec3(1.2, 0.975, 0.655) * lum, 0.35 * wear) * (1.0 - wear * mask.g) * (1.0 - 0.25 * rim);
    vec3 daub = mix(vec3(0.22, 0.16, 0.12), vec3(0.36, 0.30, 0.23), mask.b);
    base = mix(base, daub, 0.45 * reveal);
    m.perceptualRoughness = mix(m.perceptualRoughness, 0.95, 0.5 * reveal);
#elif OUTPOST_WEAR_KIND == 1
    // Timber and planks: greyed and grimy.
    base = mix(base, lum * vec3(1.012, 1.023, 1.056), 0.55 * wear) * (1.0 - wear * mask.g);
#else
    // Stone and roofs: grime, then moss from the joints out.
    base *= 1.0 - wear * mask.g;
    float moss = clamp((wear - mask.b) * 3.0, 0.0, 1.0) * wear;
#if OUTPOST_WEAR_KIND == 3
    // Roofs: each occurrence of a unit (its id, its 1 m tile, its module) goes missing at its own random wear, so the
    // holes scatter instead of repeating with the tile, and more wear only adds holes. The id is read unfiltered:
    // filtering would blend neighbouring ids at the joints.
    uint h = roofOccurrenceHash(vUv, vPlacement);
    if (float(h >> 8) / 16777216.0 < MISSING_SHARE * wear) {
        // Towards the recess (the shadowed underlayment) by A, filtered, so its edges stay soft: 0.3-0.46 x the kit's
        // shingle colour (#806b59) in sRGB, darker or lighter per occurrence. Up to 0.3 is the broken stub that stays;
        // the hole is flat and rough, with only a trace of moss.
        vec3 recess = vec3(0.044, 0.031, 0.022) * mix(0.39, 1.0, float(lowbias32(h) & 255u) / 255.0);
        base = mix(base, recess, mask.a);
        float hole = smoothstep(RECESS_HOLE - 0.1, RECESS_HOLE, mask.a);
        m.Nt = normalize(mix(m.Nt, vec3(0.0, 0.0, 1.0), hole));
        m.perceptualRoughness = mix(m.perceptualRoughness, 0.95, hole);
        moss *= 1.0 - 0.7 * mask.a;
    }
#endif
    base = mix(base, vec3(0.047, 0.073, 0.015), 0.85 * moss);
    m.perceptualRoughness = clamp(m.perceptualRoughness + 0.1 * moss, 0.0, 1.0);
#endif
    m.baseColor.rgb = base;
    return m;
}

`;

/** Chris Wellons' lowbias32, an avalanching 32-bit integer hash: the shader's `lowbias32`. */
export function lowbias32(value: number): number {
  let v = value >>> 0;
  v = Math.imul(v ^ (v >>> 16), 0x7feb352d) >>> 0;
  v = Math.imul(v ^ (v >>> 15), 0x846ca68b) >>> 0;
  return (v ^ (v >>> 16)) >>> 0;
}

/**
 * The roof shader's hash of one occurrence of a unit: its id, its tile (`floor(uv)` + 32768) and its placement
 * (`vPlacement`), nested so the keys avalanche into each other.
 */
export function roofUnitHash(unit: number, tileX: number, tileY: number, placement: number): number {
  return lowbias32(unit ^ lowbias32(tileX ^ lowbias32(tileY ^ lowbias32(placement))));
}

/** Whether the shader drops an occurrence with hash `h` at `wear` in [0, 1]: 7 % of the units at full wear. */
export function roofUnitGone(h: number, wear: number): boolean {
  return (h >>> 8) / 16777216 < 0.07 * wear;
}

/** Each texture's wear mask from the bundle's wear-masks entry: the base colour of `outpost-wear-<texture>`, as data. */
export function wearMasks(gltf: GLTF): Map<string, THREE.Texture> {
  const masks = new Map<string, THREE.Texture>();
  gltf.scene.traverse((object) => {
    if (!(object instanceof THREE.Mesh)) { return; }
    for (const material of Array.isArray(object.material) ? object.material : [object.material]) {
      const map = (material as THREE.MeshStandardMaterial).map;
      const name = material.name.match(/^outpost-wear-([a-z]+)$/)?.[1];
      if (!map || !name) { continue; }
      // Thresholds and amounts, not colour: no sRGB decode.
      map.colorSpace = THREE.NoColorSpace;
      map.needsUpdate = true;
      masks.set(name, map);
    }
  });
  return masks;
}

const patched = new WeakSet<THREE.Material>();

/**
 * Makes every kit `LitMaterial` under `roots` that has a mask in `masks` age by its draw's wear, which a
 * `BatchedMesh` carries in its instance colour's alpha ([`StaticBatches`]): all wear levels then share one material,
 * and so one batch. A draw without an instance colour stays pristine. Returns how many materials age.
 */
export function applyOutpostWear(roots: readonly THREE.Object3D[], masks: ReadonlyMap<string, THREE.Texture>): number {
  let count = 0;
  for (const root of roots) {
    root.traverse((object) => {
      if (!(object instanceof THREE.Mesh)) { return; }
      for (const material of Array.isArray(object.material) ? object.material : [object.material]) {
        const kind = KINDS[material.name];
        const mask = kind && masks.get(kind.mask);
        if (!kind || !mask || patched.has(material) || !(material instanceof THREE.ShaderMaterial)) { continue; }
        patched.add(material);
        count += 1;
        material.uniforms.wearMask = { value: mask };
        material.defines = { ...material.defines, OUTPOST_WEAR_KIND: kind.kind };
        material.onBeforeCompile = (shader) => {
          const roof = kind.kind === 3;
          shader.vertexShader = replaceOnce(shader.vertexShader, "out vec4 vColor;", `out vec4 vColor;\nout float vWear;${roof ? "\nflat out uint vPlacement;" : ""}`);
          shader.vertexShader = replaceOnce(shader.vertexShader, "    vColor = color;", [
            "    vColor = color;",
            "#ifdef USE_BATCHING_COLOR",
            "    vWear = getBatchingColor(getIndirectIndex(gl_DrawID)).a;",
            "#else",
            "    vWear = 0.0;",
            "#endif",
            ...(roof ? [
              "    // The module's placement, to the centimetre: its roof units go missing independently of other modules'.",
              "    ivec3 placed = ivec3(floor(litObjectMatrix()[3].xyz * 100.0 + 0.5));",
              "    vPlacement = uint(placed.x) * 73856093u ^ uint(placed.y) * 19349663u ^ uint(placed.z) * 83492791u;",
            ] : []),
          ].join("\n"));
          shader.fragmentShader = replaceOnce(shader.fragmentShader, "MaterialSample sampleMaterial() {", "MaterialSample sampleCleanMaterial() {");
          shader.fragmentShader = replaceOnce(shader.fragmentShader, "vec3 litRadiance(", `${WEAR_FRAGMENT}vec3 litRadiance(`);
        };
        material.customProgramCacheKey = () => `outpost-wear-${kind.kind}`;
        material.needsUpdate = true;
      }
    });
  }
  return count;
}

function replaceOnce(source: string, anchor: string, replacement: string): string {
  const at = source.indexOf(anchor);
  if (at < 0 || source.indexOf(anchor, at + anchor.length) >= 0) {
    throw new Error(`The lit shader no longer has exactly one "${anchor}".`);
  }
  return source.slice(0, at) + replacement + source.slice(at + anchor.length);
}
