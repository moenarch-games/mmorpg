import { describe, expect, test } from "bun:test";
import * as THREE from "three";
import { LitMaterial } from "@moritzbrantner/three-lighting";
import { InstancedLevels } from "../src/world/instanced-levels";

// Alpha-masked kit parts (leaf cards) draw a depth pass, then the lit pass at equal depth (#1114), so overlapping
// cut-out layers are lit once per visible sample instead of once per layer.
type Lit = THREE.ShaderMaterial & { alphaMode: string };

function levels() {
  const leaves = new LitMaterial({ alphaMode: "mask", alphaCutoff: 0.4, doubleSided: true });
  const bark = new LitMaterial();
  const scene = new THREE.Group();
  scene.add(new THREE.Mesh(new THREE.PlaneGeometry(1, 1), leaves), new THREE.Mesh(new THREE.BoxGeometry(1, 1, 1), bark));
  const placements = [0, 4, 8].map((x) => ({ key: "tree", matrix: new THREE.Matrix4().makeTranslation(x, 0, 0).toArray(new Float32Array(16)) }));
  const instanced = new InstancedLevels("test", ["tree"], [[scene]], placements);
  const meshes = new Map((instanced.root.children as THREE.InstancedMesh[]).map((mesh) => [mesh.name, mesh]));
  return { instanced, meshes, leaves, bark };
}

/** `material`'s shaders after its `onBeforeCompile`. */
function compiled(material: THREE.ShaderMaterial): { vertexShader: string; fragmentShader: string } {
  const shader = { vertexShader: material.vertexShader, fragmentShader: material.fragmentShader, uniforms: material.uniforms };
  material.onBeforeCompile(shader as THREE.WebGLProgramParametersWithUniforms, {} as THREE.WebGLRenderer);
  return shader;
}

describe("masked kit parts' depth pass", () => {
  test("a masked part draws a depth pass with the opaque draws, then lights at equal depth; an opaque part does not", () => {
    const { meshes, leaves } = levels();
    expect([...meshes.keys()].sort()).toEqual(["tree#0", "tree#0.depth", "tree#0.fading", "tree#1", "tree#1.fading"]);
    const depth = meshes.get("tree#0.depth")!.material as Lit;
    const lit = meshes.get("tree#0")!.material as Lit;
    // three-lighting draws opaque draws first, then masked ones (Bevy's Opaque3d, then AlphaMask3d).
    expect([depth.alphaMode, depth.colorWrite, depth.depthWrite]).toEqual(["opaque", false, true]);
    expect([lit.alphaMode, lit.depthFunc, lit.depthWrite]).toEqual(["mask", THREE.EqualDepth, false]);
    // The same material: its uniforms (texture, cutoff) and sides, and the masked shadows stay with the lit part.
    expect(depth.uniforms).toBe(leaves.uniforms);
    expect(lit.uniforms).toBe(leaves.uniforms);
    expect(depth.side).toBe(THREE.DoubleSide);
    expect(meshes.get("tree#0.depth")!.userData.notShadowCaster).toBe(true);
    expect(meshes.get("tree#0")!.userData.notShadowCaster).toBeUndefined();
    expect(meshes.get("tree#1")!.material).toBeInstanceOf(LitMaterial);
  });

  test("the depth pass cuts out like the material and lights nothing; both passes keep the same clip position", () => {
    const { meshes } = levels();
    const depth = compiled(meshes.get("tree#0.depth")!.material as Lit);
    const lit = compiled(meshes.get("tree#0")!.material as Lit);
    const main = depth.fragmentShader.slice(depth.fragmentShader.indexOf("void main() {"));
    expect(main).toContain("discard;");
    expect(main).not.toContain("litRadiance");
    expect(lit.fragmentShader.slice(lit.fragmentShader.indexOf("void main() {"))).toContain("litRadiance");
    for (const { vertexShader } of [depth, lit]) { expect(vertexShader).toContain("invariant gl_Position;\nvoid main() {"); }
  });

  test("the depth pass draws the settled instances from their own matrices", () => {
    const { instanced, meshes } = levels();
    const settled = meshes.get("tree#0")!;
    const depth = meshes.get("tree#0.depth")!;
    expect(depth.instanceMatrix).toBe(settled.instanceMatrix);
    // Two settled placements and one fading: the depth pass draws the settled ones only.
    instanced.apply(new Float32Array([0, 0, 1, 2, 0, 1, 1, 0, 0.5]));
    expect([settled.count, depth.count, depth.visible]).toEqual([2, 2, true]);
    instanced.apply(new Float32Array([1, 0, 0.5]));
    expect([settled.count, depth.count, depth.visible]).toEqual([0, 0, false]);
  });
});
