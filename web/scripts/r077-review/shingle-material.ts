import { Mesh, MeshStandardMaterial, NoColorSpace, type Object3D, type Texture } from 'three';
import { OUTPOST_ROOF_UNITS_GLSL } from '../../src/world/outpost-wear';

function timberShingles(root: Object3D) {
  const materials = new Set<MeshStandardMaterial>();
  root.traverse(object => {
    if (!(object instanceof Mesh)) return;
    for (const material of Array.isArray(object.material) ? object.material : [object.material]) {
      if (material instanceof MeshStandardMaterial && material.name === 'outpost-shingle' && material.map) {
        materials.add(material);
      }
    }
  });
  return materials;
}

export function hasTimberShingles(root: Object3D) {
  return timberShingles(root).size > 0;
}

const SHINGLE_VERTEX = /* glsl */ `
varying vec3 vShingleWorld;
`;

const SHINGLE_POSITION = /* glsl */ `
mat4 shingleModel = modelMatrix;
#ifdef USE_BATCHING
  shingleModel = shingleModel * batchingMatrix;
#endif
#ifdef USE_INSTANCING
  shingleModel = shingleModel * instanceMatrix;
#endif
vShingleWorld = (shingleModel * vec4(transformed, 1.0)).xyz;
`;

const SHINGLE_FRAGMENT = /* glsl */ `
uniform sampler2D wearMask;
uniform float shingleVariation;
varying vec3 vShingleWorld;

${OUTPOST_ROOF_UNITS_GLSL}

// Module UVs restart every bay. Reconstruct the physical tile origin in the
// roof plane so a shingle crossing two flush modules receives one tone.
float timberTone(vec2 uv, vec2 dx, vec2 dy, vec3 worldDx, vec3 worldDy) {
    ivec2 tile;
    uint unit = roofOccurrence(uv, tile);
    float det = dx.x * dy.y - dx.y * dy.x;
    if (abs(det) < 1e-14) return 0.0;
    vec2 offset = uv - vec2(tile);
    vec3 anchor = vShingleWorld - ((dy.y * offset.x - dy.x * offset.y) * worldDx
                              + (dx.x * offset.y - dx.y * offset.x) * worldDy) / det;
    ivec3 key = ivec3(floor(anchor * 4.0 + 0.5));
    uint hash = lowbias32(unit ^ lowbias32(uint(key.x) ^ lowbias32(uint(key.y) ^ lowbias32(uint(key.z)))));
    return float(hash >> 8) / 16777216.0 - 0.5;
}
float weatherCell(ivec2 cell) {
    return float(lowbias32(uint(cell.x) ^ lowbias32(uint(cell.y) ^ 0x88bf135au)) >> 8) / 16777216.0;
}

float coherentRoofWeather(vec2 world) {
    vec2 grid = world / 4.5;
    ivec2 cell = ivec2(floor(grid));
    vec2 p = smoothstep(vec2(0.0), vec2(1.0), fract(grid));
    return mix(mix(weatherCell(cell), weatherCell(cell + ivec2(1, 0)), p.x),
               mix(weatherCell(cell + ivec2(0, 1)), weatherCell(cell + ivec2(1, 1)), p.x), p.y) - 0.5;
}
`;

const SHINGLE_COLOR = /* glsl */ `
#ifdef USE_MAP
    if (shingleVariation > 0.0) {
        // Fade individual shingle tone once a pixel starts to span multiple units.
        vec2 dx = dFdx(vMapUv), dy = dFdy(vMapUv);
        vec3 worldDx = dFdx(vShingleWorld), worldDy = dFdy(vShingleWorld);
        vec2 span = abs(dx) + abs(dy);
        float resolved = 1.0 - smoothstep(0.025, 0.11, max(span.x, span.y));
        float individual = 0.0;
        if (resolved > 0.0) {
            individual = timberTone(vMapUv, dx, dy, worldDx, worldDy) * resolved;
        }
        float weather = coherentRoofWeather(vShingleWorld.xz);
        diffuseColor.rgb *= 1.0 + shingleVariation * (0.96 * individual + 0.20 * weather);
    }
#endif
`;

/** Apply timber-only colour variation while retaining the source texture, normals and opacity. */
export function applyShingleVariation(root: Object3D, mask: Texture, variation: number) {
  const materials = timberShingles(root);
  if (!materials.size) return undefined;
  const amount = { value: 0 };
  const setVariation = (value: number) => { amount.value = Number.isFinite(value) ? Math.min(1, Math.max(0, value)) : 0; };
  setVariation(variation);
  mask.colorSpace = NoColorSpace;
  mask.needsUpdate = true;

  for (const material of materials) {
    const compile = material.onBeforeCompile.bind(material);
    const key = material.customProgramCacheKey();
    material.onBeforeCompile = (shader, renderer) => {
      compile(shader, renderer);
      shader.uniforms.wearMask = { value: mask };
      shader.uniforms.shingleVariation = amount;
      shader.vertexShader = shader.vertexShader.replace('#include <common>', '#include <common>\n' + SHINGLE_VERTEX)
        .replace('#include <project_vertex>', SHINGLE_POSITION + '\n#include <project_vertex>');
      shader.fragmentShader = shader.fragmentShader.replace('#include <common>', '#include <common>\n' + SHINGLE_FRAGMENT)
        .replace('#include <map_fragment>', '#include <map_fragment>\n' + SHINGLE_COLOR);
    };
    material.customProgramCacheKey = () => key + '/r077-shingle-variation';
    material.needsUpdate = true;
  }
  return setVariation;
}
