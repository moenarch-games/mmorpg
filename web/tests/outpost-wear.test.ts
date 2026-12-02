import { describe, expect, test } from "bun:test";
import * as THREE from "three";
import { applyOutpostWear, lowbias32, roofUnitGone, roofUnitHash } from "../src/world/outpost-wear";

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
    // The hash the statistics below check, nested so the keys avalanche.
    expect(shader.fragmentShader).toContain("uint h = lowbias32(unit ^ lowbias32(tile.x ^ lowbias32(tile.y ^ lowbias32(vPlacement))));");
    expect(shader.fragmentShader).toContain("float(lowbias32(h) & 255u)");
    // Foreign ids at the joints are voted away, and a unit straddling the tile seam keeps one key.
    expect(shader.fragmentShader).toContain("uint unit = roofUnitAt(texel, size);");
    expect(shader.fragmentShader).toContain("roofUnitAt(ivec2(0, texel.y), size) ? floor(vUv.x + 0.5)");
  });

  test("lowbias32 matches its reference values", () => {
    // Computed independently (Python, 64-bit integers masked to 32 bits).
    expect([0, 1, 0xffffffff, 0x12345678].map(lowbias32)).toEqual([0, 0x688990c0, 0x6768824a, 0xf5e71c96]);
  });

  // The holes the shader drops on a wide roof: 64 x 32 tiles of 35 units each on two placements. A linear mix of the
  // keys put them in lattices (runs and columns, #1396); a random drop is independent of every neighbour's.
  test("drops 7 % x wear of the units with no neighbour correlation", () => {
    const W = 64, H = 32, U = 35;
    for (const placement of [0x9e3779b9, 12345]) {
      const at = (u: number, x: number, y: number) => (u * H + y) * W + x;
      const gone = new Uint8Array(U * W * H);
      for (let u = 0; u < U; u += 1) for (let y = 0; y < H; y += 1) for (let x = 0; x < W; x += 1) {
        gone[at(u, x, y)] = roofUnitGone(roofUnitHash(u, x + 32768, y + 32768, placement), 1) ? 1 : 0;
      }
      const drops = gone.reduce((sum, g) => sum + g, 0);
      expect(Math.abs(drops / gone.length - 0.07)).toBeLessThan(0.005);
      // Half the wear drops half as many, all of them among full wear's.
      let half = 0;
      for (let u = 0; u < U; u += 1) for (let y = 0; y < H; y += 1) for (let x = 0; x < W; x += 1) {
        if (!roofUnitGone(roofUnitHash(u, x + 32768, y + 32768, placement), 0.5)) continue;
        half += 1;
        expect(gone[at(u, x, y)]).toBe(1);
      }
      expect(Math.abs(half / gone.length - 0.035)).toBeLessThan(0.004);
      // P(a neighbour drops | this one drops), for every offset of up to 3 tiles and any other unit, stays near 7 %.
      let worst = 0;
      for (let du = 0; du < U; du += 1) for (let dy = 0; dy <= 2; dy += 1) for (let dx = 0; dx <= 3; dx += 1) {
        if (du === 0 && dx === 0 && dy === 0) continue;
        let both = 0;
        for (let u = 0; u < U; u += 1) for (let y = 0; y < H; y += 1) for (let x = 0; x < W; x += 1) {
          if (gone[at(u, x, y)] && gone[at((u + du) % U, (x + dx) % W, (y + dy) % H)]) both += 1;
        }
        worst = Math.max(worst, both / drops);
      }
      expect(worst).toBeLessThan(0.12);
      // Per unit, drops spread like independent draws (a lattice spreads them far too evenly or unevenly).
      const perUnit = Array.from({ length: U }, (_, u) => gone.subarray(u * W * H, (u + 1) * W * H).reduce((sum, g) => sum + g, 0));
      const mean = drops / U, variance = perUnit.reduce((sum, n) => sum + (n - mean) ** 2, 0) / (U - 1);
      const binomial = W * H * 0.07 * 0.93;
      expect(variance / binomial).toBeGreaterThan(0.4);
      expect(variance / binomial).toBeLessThan(2.5);
    }
  });
});
