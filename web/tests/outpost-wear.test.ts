import { describe, expect, test } from "bun:test";
import * as THREE from "three";
import { applyOutpostWear } from "../src/world/outpost-wear";

// The Outpost's wear is cosmetic: no near-black pixel-only holes. Plaster keeps a subdued undercoat; roofs drop units to
// the mask's dark brown recess, scattered per unit, tile and placement.
describe("Outpost wear shader", () => {
  test("keeps plaster ageing without pixel-only holes", () => {
    const material = new THREE.ShaderMaterial();
    material.name = "outpost-plaster";
    const root = new THREE.Mesh(new THREE.PlaneGeometry(), material);
    const mask = new THREE.Texture();
    expect(applyOutpostWear([root], new Map([["plaster", mask]]))).toBe(1);
    expect(applyOutpostWear([root], new Map([["plaster", mask]]))).toBe(0);
    expect(material.uniforms.wearMask?.value).toBe(mask);

    const shader = {
      vertexShader: "out vec4 vColor;\nvoid main() {\n    vColor = color;\n}",
      fragmentShader: "MaterialSample sampleMaterial() { return m; }\nvec3 litRadiance() { return vec3(1.0); }",
      uniforms: {},
    };
    material.onBeforeCompile(shader as Parameters<typeof material.onBeforeCompile>[0], {} as THREE.WebGLRenderer);
    expect(shader.vertexShader).toContain("vWear = getBatchingColor");
    expect(shader.fragmentShader).toContain("0.45 * reveal");
    expect(material.defines.OUTPOST_WEAR_KIND).toBe(0);
  });

  test("drops roof units to a brown recess, independently per unit, tile and placement", () => {
    const material = new THREE.ShaderMaterial();
    material.name = "outpost-shingle";
    const root = new THREE.Mesh(new THREE.PlaneGeometry(), material);
    expect(applyOutpostWear([root], new Map([["shingle", new THREE.Texture()]]))).toBe(1);
    expect(material.defines.OUTPOST_WEAR_KIND).toBe(3);
    const shader = {
      vertexShader: "out vec4 vColor;\nvoid main() {\n    vColor = color;\n}",
      fragmentShader: "MaterialSample sampleMaterial() { return m; }\nvec3 litRadiance() { return vec3(1.0); }",
      uniforms: {},
    };
    material.onBeforeCompile(shader as Parameters<typeof material.onBeforeCompile>[0], {} as THREE.WebGLRenderer);
    expect(shader.vertexShader).toContain("vPlacement = ");
    // The unit id unfiltered, the 7 % share, and the recess by the mask's A: brown in linear light, not near black.
    expect(shader.fragmentShader).toContain("texelFetch(wearMask");
    expect(shader.fragmentShader).toContain("#define MISSING_SHARE 0.07");
    expect(shader.fragmentShader).toContain("gone * mask.a");
    expect(shader.fragmentShader).toContain("mix(0.07, 0.18,");
    expect(shader.fragmentShader).not.toContain("vec3(0.0027");
  });
});
