import { Mesh, MeshStandardMaterial, ShaderChunk, type Object3D } from 'three';
import { resolveSampling, samplingDefines, samplingShading, samplingValues, type ResolvedSampling } from '@moritzbrantner/three-lighting';

// The runtime ground layer order also supplies stable per-layer lattice seeds.
const LAYERS = ['grass', 'forest', 'gravel', 'mud', 'sand', 'path', 'rock'];

type PublishedSampling = {
  stochastic: 'hex'; rotation: 'free' | 'flip' | 'none'; weight: 'height' | 'luminance';
  latticeScaleRepeats: number; macroMetres: number; macroStrength: number;
};

export function groundSampling(source: string, value: unknown, overlay = false): ResolvedSampling | null {
  if (!value || typeof value !== 'object' || !('projection' in value) || value.projection !== 'world-xz' || !('sampling' in value)) return null;
  const layer = /^scenery\/greyhaven\.terrain\/scenes\/greyhaven\.terrain\.([a-z]+)\/default\.gltf$/.exec(source)?.[1];
  if (!layer || !LAYERS.includes(layer)) return null;
  // The composer copies these checked fields verbatim from the pinned terrain descriptor.
  const settings = value.sampling as PublishedSampling | undefined;
  if (settings?.stochastic !== 'hex') return null;
  return resolveSampling({
    mapping: 'uv0',
    hex: { rotation: settings.rotation, weight: overlay ? 'luminance' : settings.weight, scale: settings.latticeScaleRepeats, seed: LAYERS.indexOf(layer) + 1 },
    macro: { scaleM: settings.macroMetres, strength: settings.macroStrength },
  });
}

const samplingMaps = /* glsl */`
#define LIT_BASE_COLOR_TEXTURE
#define baseColorTexture map
#ifdef USE_NORMALMAP_TANGENTSPACE
#define LIT_NORMAL_MAP
#define normalMapTexture normalMap
#endif
#ifdef USE_ROUGHNESSMAP
#define LIT_METALLIC_ROUGHNESS_TEXTURE
#define metallicRoughnessTexture roughnessMap
#endif
#ifdef USE_AOMAP
#define LIT_OCCLUSION_TEXTURE
#define occlusionTexture aoMap
#endif
${samplingShading}
`;

function replace(source: string, token: string, code: string): string {
  if (!source.includes(token)) throw new Error(`Missing Three.js ground shader hook ${token}`);
  return source.replace(token, () => code);
}

function modifyGround(material: MeshStandardMaterial, sample: ResolvedSampling): void {
  const uniforms = samplingValues(sample);
  const installed = material.onBeforeCompile;
  const previousKey = material.customProgramCacheKey();
  material.defines = { ...material.defines, ...samplingDefines(sample) };
  material.customProgramCacheKey = () => `${previousKey}|ground-sampling-v1`;
  material.onBeforeCompile = function (shader, renderer) {
    installed.call(this, shader, renderer);
    shader.uniforms.samplingParams = { value: new Float32Array(uniforms.params.flat()) };
    shader.uniforms.samplingSeed = { value: uniforms.seed };
    shader.vertexShader = replace(shader.vertexShader, '#include <common>', '#include <common>\nvarying vec3 r077GroundWorld;');
    shader.vertexShader = replace(shader.vertexShader, '#include <project_vertex>',
      '#include <project_vertex>\nr077GroundWorld = (modelMatrix * vec4(transformed, 1.0)).xyz;');
    shader.fragmentShader = replace(shader.fragmentShader, 'void main() {', `varying vec3 r077GroundWorld;\n${samplingMaps}\nvoid main() {`);
    shader.fragmentShader = replace(shader.fragmentShader, '#include <map_fragment>', /* glsl */`
      SampledMaps r077Ground = samplingMaps(r077GroundWorld, vec3(0.0, 1.0, 0.0), vMapUv, false);
      diffuseColor *= r077Ground.base;
#ifdef LIT_SAMPLING_MACRO
      diffuseColor.rgb *= 1.0 + samplingParams[2].x * samplingFbm(r077GroundWorld.xz / samplingParams[1].w, samplingSeed + 999u);
#endif
    `);
    // Use Three's tangent frame, material factors and lighting. The shared sampler
    // already rotates each sampled tangent normal back by the copy's rotation.
    shader.fragmentShader = replace(shader.fragmentShader, '#include <normal_fragment_maps>',
      replace(ShaderChunk.normal_fragment_maps, 'vec3 mapN = texture2D( normalMap, vNormalMapUv ).xyz * 2.0 - 1.0;', 'vec3 mapN = r077Ground.Nt;'));
    shader.fragmentShader = replace(shader.fragmentShader, '#include <roughnessmap_fragment>',
      replace(ShaderChunk.roughnessmap_fragment, 'texelRoughness.g;', 'r077Ground.metallicRoughness.x;').replace(/\bvec4 texelRoughness = [^;]+;/, ''));
    shader.fragmentShader = replace(shader.fragmentShader, '#include <metalnessmap_fragment>',
      replace(ShaderChunk.metalnessmap_fragment, 'texelMetalness.b;', 'r077Ground.metallicRoughness.y;').replace(/\bvec4 texelMetalness = [^;]+;/, ''));
    shader.fragmentShader = replace(shader.fragmentShader, '#include <aomap_fragment>',
      replace(ShaderChunk.aomap_fragment, 'texture2D( aoMap, vAoMapUv ).r', 'r077Ground.occlusion'));
  };
  material.needsUpdate = true;
}

/** Enable the published ground sampler only for checked material bindings in an authored review GLB. */
export function applyGroundSampling(region: Object3D): number {
  let applied = 0;
  region.traverse(object => {
    if (!(object instanceof Mesh) || !object.geometry.hasAttribute('uv') || object.userData.groundSamplingApplied) return;
    // GLTFLoader can place multiple mesh primitives below the identified source node.
    let binding: Object3D | null = object;
    while (binding && !binding.userData.publishedMaterial) binding = binding.parent;
    const source: unknown = binding?.userData.publishedScene;
    if (typeof source !== 'string') return;
    const overlay = binding?.userData.terrainOverlay === true;
    const sampling = groundSampling(source, binding?.userData.publishedMaterial, overlay);
    if (!sampling) return;
    const material = object.material;
    if (!(material instanceof MeshStandardMaterial) || !material.map || material.map.channel !== 0
        || !material.roughnessMap || material.roughnessMap !== material.metalnessMap
        || [material.normalMap, material.roughnessMap, material.aoMap].some(texture => texture && texture.channel !== 0)) {
      throw new Error(`Published terrain mesh '${object.name}' has unsupported PBR texture slots`);
    }
    object.material = material.clone();
    // The full terrain remains opaque even if a future profile changes how it
    // uses height alpha. Only the feathered overlays use the authored cutoff.
    if (!overlay) object.material.alphaTest = 0;
    modifyGround(object.material, sampling);
    if (overlay) object.castShadow = false;
    object.userData.groundSamplingApplied = true;
    applied++;
  });
  return applied;
}
