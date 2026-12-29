import { describe, expect, test } from 'bun:test';
import { Mesh, MeshStandardMaterial, PlaneGeometry, ShaderLib, Texture, type WebGLRenderer } from 'three';
import { applyGroundSampling, groundSampling } from '../scripts/r077-review/ground';

const path = (layer: string) => `scenery/greyhaven.terrain/scenes/greyhaven.terrain.${layer}/default.gltf`;
const sampling = { stochastic: 'hex', rotation: 'free', weight: 'height', latticeScaleRepeats: 1, macroMetres: 9, macroStrength: 0.18 };
const published = { projection: 'world-xz', sampling };

describe('published ground sampling', () => {
  test('uses the pinned profile and stable but distinct lattice seeds', () => {
    const forest = groundSampling(path('forest'), published)!;
    const gravel = groundSampling(path('gravel'), published)!;
    expect(forest).toMatchObject({ mapping: 'uv0', hex: { rotation: 'free', weight: 'heightAlpha', scale: 1, seed: 2 },
      macro: { scaleM: 9, strength: 0.18 } });
    expect(gravel.hex?.seed).toBe(3);
    expect(groundSampling(path('gravel'), published, true)?.hex?.weight).toBe('luminance');
    expect(groundSampling(path('forest'), { projection: 'world-xz' })).toBeNull();
    expect(groundSampling('scenery/other-kit/example.gltf', published)).toBeNull();
  });

  test('adapts the UV0 texture reads without replacing the original textures or tangent frame', () => {
    const orm = new Texture();
    const material = new MeshStandardMaterial({ map: new Texture(), normalMap: new Texture(),
      roughnessMap: orm, metalnessMap: orm, aoMap: orm, alphaTest: 0.5 });
    const ground = new Mesh(new PlaneGeometry(), material);
    ground.userData = { publishedScene: path('forest'), publishedMaterial: published };
    expect(applyGroundSampling(ground)).toBe(1);
    expect(applyGroundSampling(ground)).toBe(0);
    expect(ground.material.map).toBe(material.map);
    expect(ground.material.normalMap).toBe(material.normalMap);
    expect(ground.material).not.toBe(material);
    expect(ground.material.alphaTest).toBe(0);
    expect(material.alphaTest).toBe(0.5);
    const shader = { ...ShaderLib.standard, uniforms: { ...ShaderLib.standard.uniforms } };
    ground.material.onBeforeCompile(shader, {} as WebGLRenderer);
    expect(shader.vertexShader).toContain('(modelMatrix * vec4(transformed, 1.0)).xyz');
    expect(shader.fragmentShader).toContain('samplingMaps(r077GroundWorld, vec3(0.0, 1.0, 0.0), vMapUv, false)');
    expect(shader.fragmentShader).toContain('vec3 mapN = r077Ground.Nt;');
    expect(shader.fragmentShader).toContain('normalize( tbn * mapN )');
    expect(shader.fragmentShader).toContain('r077Ground.occlusion');
    expect(shader.fragmentShader).not.toContain('texture2D( roughnessMap, vRoughnessMapUv )');
  });
});
