import { describe, expect, test } from "bun:test";
import * as THREE from "three";
import { garmentLitMaterial } from "../src/world/units/garment-wardrobe";

// A garment family's LitMaterial patches three-lighting's shader text (#1338): it reads the family's texture and normal
// arrays at the vertex's layer. The patch throws when the text it expects is gone, which failed every garment program
// on WebGL 2 after a three-lighting update moved the normal map's read to `LIT_NORMAL_MAP_UV` (#1808).

function layers(): THREE.DataArrayTexture {
  return new THREE.DataArrayTexture(new Uint8Array(4 * 2), 1, 1, 2);
}

/** A garment family's material as `Wardrobe` builds it: a glTF material carrying the family's arrays. */
function familyMaterial(normals: boolean): THREE.MeshStandardMaterial {
  const source = new THREE.MeshStandardMaterial({ normalMap: normals ? new THREE.Texture() : null });
  source.userData = { garmentArray: layers(), garmentNormals: normals ? layers() : null };
  return source;
}

function compiled(material: THREE.Material): { vertexShader: string; fragmentShader: string } {
  const lit = material as THREE.ShaderMaterial;
  const shader = { vertexShader: lit.vertexShader, fragmentShader: lit.fragmentShader, uniforms: lit.uniforms };
  lit.onBeforeCompile(shader as THREE.WebGLProgramParametersWithUniforms, {} as THREE.WebGLRenderer);
  return shader;
}

describe("garment shader patch", () => {
  // Run the production compile hook with each three-lighting spelling. Start from the installed
  // shader so that a future change to the actual normal read also fails this test.
  test.each(["texture", "LIT_SAMPLE"])("%s reads the normal array at the vertex's layer and chosen UV", (sample) => {
    const material = garmentLitMaterial(familyMaterial(true));
    const read = /\b(?:texture|LIT_SAMPLE)\(normalMapTexture, LIT_NORMAL_MAP_UV\)/g;
    // More than one since three-lighting's layered surfaces read it too: one left as it was fails to compile.
    expect(material.fragmentShader.match(read)?.length).toBeGreaterThan(0);
    material.fragmentShader = material.fragmentShader.replace(read, `${sample}(normalMapTexture, LIT_NORMAL_MAP_UV)`);
    const shader = compiled(material);
    expect(shader.vertexShader).toContain("vGarmentLayer = garmentLayer;");
    expect(shader.fragmentShader).toContain("uniform highp sampler2DArray normalMapTexture;");
    expect(shader.fragmentShader).toContain(`${sample}(normalMapTexture, vec3(LIT_NORMAL_MAP_UV, vGarmentLayer))`);
    expect(shader.fragmentShader.match(read)).toBeNull();
    expect(shader.fragmentShader).toContain("texture(garmentAlbedo, vec3(vUv, vGarmentLayer))");
  });

  test("a family without normal maps keeps the plain normal sampler", () => {
    const shader = compiled(garmentLitMaterial(familyMaterial(false)));
    expect(shader.fragmentShader).toContain("texture(garmentAlbedo, vec3(vUv, vGarmentLayer))");
    expect(shader.fragmentShader).not.toContain("sampler2DArray normalMapTexture");
  });
});
