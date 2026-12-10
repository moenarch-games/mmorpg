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
flat out uint vShinglePlacement;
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
ivec3 placed = ivec3(floor(shingleModel[3].xyz * 100.0 + 0.5));
vShinglePlacement = uint(placed.x) * 73856093u ^ uint(placed.y) * 19349663u ^ uint(placed.z) * 83492791u;
`;

const SHINGLE_FRAGMENT = /* glsl */ `
uniform sampler2D wearMask;
uniform float shingleVariation;
varying vec3 vShingleWorld;
flat in uint vShinglePlacement;
${OUTPOST_ROOF_UNITS_GLSL}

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
        vec2 span = fwidth(vMapUv);
        float resolved = 1.0 - smoothstep(0.025, 0.11, max(span.x, span.y));
        float individual = 0.0;
        if (resolved > 0.0) {
            uint occurrence = roofOccurrenceHash(vMapUv, vShinglePlacement);
            individual = (float(occurrence >> 8) / 16777216.0 - 0.5) * resolved;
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
