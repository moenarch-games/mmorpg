import { describe, expect, test } from "bun:test";
import * as THREE from "three";
import { mergeSkinMaterials } from "../src/world/skin-materials";
import { skinDraws, species } from "./support/work/skin-draws";

describe("ambient animals draw one mesh per skin (#1420)", () => {
  test("an animal draws one mesh with one shared material and skeleton, whatever its materials (ambient-skin-draws)", () => {
    for (const materials of [2, 5, 8]) {
      expect(skinDraws(materials)).toEqual({ meshesPerAnimal: 1, materialsPerSpecies: 1, skeletonsPerAnimal: 1 });
    }
  });

  test("each merged vertex carries its material's colour, roughness and texture layer", () => {
    const scene = species(4);
    const sources = scene.children.filter((child): child is THREE.SkinnedMesh => (child as THREE.SkinnedMesh).isSkinnedMesh);
    expect(mergeSkinMaterials(scene)).toEqual({ meshesBefore: 4, meshesAfter: 1 });
    const merged = scene.children.find((child): child is THREE.SkinnedMesh => (child as THREE.SkinnedMesh).isSkinnedMesh)!;
    const geometry = merged.geometry;
    const color = geometry.getAttribute("color");
    const layer = geometry.getAttribute("skinLayer");
    const roughness = geometry.getAttribute("skinRoughness");
    let vertex = 0;
    sources.forEach((source, index) => {
      const material = source.material as THREE.MeshStandardMaterial;
      expect([color.getX(vertex), color.getY(vertex), color.getZ(vertex), color.getW(vertex)])
        .toEqual([material.color.r, material.color.g, material.color.b, 1].map(Math.fround));
      expect(roughness.getX(vertex)).toBe(Math.fround(material.roughness));
      // Two textures, used by parts 0 and 2; parts 1 and 3 are plain.
      expect(layer.getX(vertex)).toBe(index % 2 === 0 ? index / 2 : -1);
      vertex += source.geometry.attributes.position!.count;
    });
    expect(geometry.attributes.position!.count).toBe(vertex);
    const array = (merged.material as THREE.ShaderMaterial).uniforms.skinAlbedo!.value as THREE.DataArrayTexture;
    expect(array.image.depth).toBe(2);
    expect(merged.skeleton.bones).toEqual(sources[0]!.skeleton.bones);
  });

  test("the merged material shades with the vertex's roughness in every branch of LitMaterial's shader", () => {
    const scene = species(4);
    mergeSkinMaterials(scene);
    const merged = scene.children.find((child): child is THREE.SkinnedMesh => (child as THREE.SkinnedMesh).isSkinnedMesh)!;
    const material = merged.material as THREE.ShaderMaterial;
    const shader = { vertexShader: material.vertexShader, fragmentShader: material.fragmentShader, uniforms: material.uniforms };
    material.onBeforeCompile(shader as THREE.WebGLProgramParametersWithUniforms, {} as THREE.WebGLRenderer);
    // One read left as it was gave every part the merged material's own roughness, 1.
    const own = /m\.perceptualRoughness = perceptualRoughness;/g;
    expect(material.fragmentShader.match(own)?.length).toBeGreaterThan(0);
    expect(shader.fragmentShader.match(own)).toBeNull();
    expect(shader.fragmentShader).toContain("m.perceptualRoughness = vSkinRoughness;");
  });

  test("a blended material keeps its skin as it was", () => {
    const scene = species(3);
    const blended = scene.children.find((child): child is THREE.SkinnedMesh => (child as THREE.SkinnedMesh).isSkinnedMesh)!;
    (blended.material as THREE.MeshStandardMaterial).transparent = true;
    expect(mergeSkinMaterials(scene)).toEqual({ meshesBefore: 3, meshesAfter: 3 });
  });
});
