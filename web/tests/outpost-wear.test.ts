import { describe, expect, test } from "bun:test";
import * as THREE from "three";
import { applyOutpostWear } from "../src/world/outpost-wear";

function compiled(name: string, mask: string) {
  const material = new THREE.ShaderMaterial();
  material.name = name;
  const root = new THREE.Mesh(new THREE.PlaneGeometry(), material);
  const texture = new THREE.Texture();
  expect(applyOutpostWear([root], new Map([[mask, texture]]))).toBe(1);
  expect(applyOutpostWear([root], new Map([[mask, texture]]))).toBe(0);
  expect(material.uniforms.wearMask?.value).toBe(texture);
  const shader = {
    vertexShader: "out vec4 vColor;\nvoid main() {\n    vColor = color;\n}",
    fragmentShader: "MaterialSample sampleMaterial() { return m; }\nvec3 litRadiance() { return vec3(1.0); }",
    uniforms: {},
  };
  material.onBeforeCompile(shader as Parameters<typeof material.onBeforeCompile>[0], {} as THREE.WebGLRenderer);
  return { material, shader };
}

// The Outpost's wear is cosmetic. Plaster shows a subdued undercoat, not black pixel-only holes (#801); roofs drop
// whole occurrences of a unit to the kit's brown recess from the wear mask's A (#1396).
describe("Outpost wear shader", () => {
  test("keeps plaster's subdued undercoat", () => {
    const { material, shader } = compiled("outpost-plaster", "plaster");
    expect(material.defines.OUTPOST_WEAR_KIND).toBe(0);
    expect(shader.vertexShader).toContain("vWear = getBatchingColor");
    expect(shader.vertexShader).not.toContain("vPlacement");
    expect(shader.fragmentShader).toContain("0.45 * reveal");
  });

  test("drops roof units per occurrence to the recess in the mask's A", () => {
    const { material, shader } = compiled("outpost-slate", "slate");
    expect(material.defines.OUTPOST_WEAR_KIND).toBe(3);
    expect(shader.vertexShader).toContain("flat out uint vPlacement;");
    expect(shader.vertexShader).toContain("litObjectMatrix()[3].xyz");
    expect(shader.fragmentShader).toContain("texelFetch(wearMask");
    expect(shader.fragmentShader).toContain("MISSING_SHARE * wear");
    expect(shader.fragmentShader).toContain("base = mix(base, recess, mask.a)");
  });
});
