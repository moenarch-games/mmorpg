import { expect, test } from 'bun:test';
import { Group, Mesh, MeshStandardMaterial, NoColorSpace, ShaderLib, SRGBColorSpace, Texture } from 'three';
import type { WebGLRenderer } from 'three';
import { OUTPOST_ROOF_UNITS_GLSL } from '../../src/world/outpost-wear';
import { applyShingleVariation, hasTimberShingles } from './shingle-material';

test('timber uses the shared roof occurrence rules and leaves slate, textures and alpha alone', () => {
  const base = new Texture();
  const normals = new Texture();
  const shingle = new MeshStandardMaterial({ name: 'outpost-shingle', map: base, normalMap: normals, opacity: .8 });
  const slate = new MeshStandardMaterial({ name: 'outpost-slate', map: new Texture() });
  const slateCompile = slate.onBeforeCompile;
  const roof = new Group().add(new Mesh(undefined, [shingle, slate]));
  const mask = new Texture();
  mask.colorSpace = SRGBColorSpace;
  expect(hasTimberShingles(roof)).toBe(true);
  expect(hasTimberShingles(new Mesh(undefined, slate))).toBe(false);
  const control = applyShingleVariation(roof, mask, .6);
  expect(control).toBeDefined();
  const shader: Parameters<typeof shingle.onBeforeCompile>[0] = {
    ...ShaderLib.standard, uniforms: {},
  };
  shingle.onBeforeCompile(shader, {} as WebGLRenderer);
  expect(shader.uniforms.wearMask?.value).toBe(mask);
  expect(mask.colorSpace).toBe(NoColorSpace);
  expect(shader.uniforms.shingleVariation?.value).toBe(.6);
  control?.(0);
  expect(shader.uniforms.shingleVariation?.value).toBe(0);
  control?.(2);
  expect(shader.uniforms.shingleVariation?.value).toBe(1);
  expect(shader.fragmentShader).toContain(OUTPOST_ROOF_UNITS_GLSL);
  expect(shader.fragmentShader).toContain('roofOccurrenceHash(vMapUv, vShinglePlacement)');
  expect(shader.fragmentShader).toContain('diffuseColor.rgb *=');
  expect(shader.fragmentShader).not.toContain('RECESS_HOLE');
  expect(shader.fragmentShader).not.toContain('diffuseColor.a *=');
  expect(shingle.normalMap).toBe(normals);
  expect(shingle.map).toBe(base);
  expect(shingle.opacity).toBe(.8);
  expect(slate.onBeforeCompile).toBe(slateCompile);
});
