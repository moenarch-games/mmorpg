import { describe, expect, test } from "bun:test";
import * as THREE from "three";
import { kitStandIns } from "../src/world/lighting";

// The joining roots' warm-up (#1758, #1799) compiles the programs the meshes draw with: three keys a program on the
// mesh as well as the material, so a stand-in carries the mesh's instance colour, geometry and depth material.
const lit = () => Object.assign(new THREE.ShaderMaterial(), { isLitMaterial: true });

function level(material: THREE.Material, colored: boolean, depth: THREE.Material | undefined = undefined) {
  const geometry = new THREE.BufferGeometry().setAttribute("position", new THREE.BufferAttribute(new Float32Array(9), 3));
  const mesh = new THREE.InstancedMesh(geometry, material, 4);
  if (colored) { mesh.instanceColor = new THREE.InstancedBufferAttribute(new Float32Array(12).fill(1), 3); }
  if (depth) { mesh.customDepthMaterial = depth; }
  return mesh;
}

describe("kitStandIns", () => {
  test("a tinted instanced level's stand-in has an instance colour, its geometry and its depth material", () => {
    const material = lit();
    const depth = new THREE.MeshDepthMaterial();
    const root = new THREE.Group().add(level(material, true, depth));
    const [standIn] = kitStandIns([root]).children as THREE.InstancedMesh[];
    const source = root.children[0] as THREE.InstancedMesh;
    expect(standIn).toBeInstanceOf(THREE.InstancedMesh);
    expect(standIn!.instanceColor).not.toBeNull();
    expect(standIn!.geometry).toBe(source.geometry);
    expect(standIn!.customDepthMaterial).toBe(depth);
    expect(source.parent).toBe(root);
  });

  test("one stand-in per program: the same material tinted and untinted is two, repeated is one", () => {
    const material = lit();
    const root = new THREE.Group().add(level(material, true), level(material, true), level(material, false));
    const standIns = kitStandIns([root]).children as THREE.InstancedMesh[];
    expect(standIns.map((mesh) => mesh.instanceColor !== null)).toEqual([true, false]);
  });

  test("unlit, skinned and batched meshes are left to their first frame", () => {
    const geometry = new THREE.BufferGeometry();
    const root = new THREE.Group().add(
      new THREE.Mesh(geometry, new THREE.MeshBasicMaterial()),
      new THREE.SkinnedMesh(geometry, lit()),
    );
    expect(kitStandIns([root]).children).toHaveLength(0);
  });

  test("the scene's lights are listed with the stand-ins and keep their parent (#1919)", () => {
    const scene = new THREE.Scene().add(new THREE.DirectionalLight());
    const [light] = scene.children;
    const standIns = kitStandIns([new THREE.Group().add(level(lit(), false))], scene.children);
    expect(standIns.children).toHaveLength(2);
    expect(standIns.children[1]).toBe(light!);
    expect(light!.parent).toBe(scene);
    expect(kitStandIns([], scene.children).children).toHaveLength(0);
  });
});
