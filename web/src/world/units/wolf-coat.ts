import * as THREE from "three";

/** Shape the default wolf once in its bind space, before either measuring or
 * sampling it. Keep the muzzle, soles, skin weights and animated joints intact. */
export function wolfCoat(root: THREE.Object3D): void {
  const smooth = THREE.MathUtils.smoothstep;
  root.traverse((node) => {
    if (!(node instanceof THREE.SkinnedMesh)) return;
    const geometry = node.geometry;
    const points = geometry.getAttribute("position");
    for (let i = 0; i < points.count; i++) {
      const x = points.getX(i), y = points.getY(i), z = points.getZ(i);
      // A fuller ruff fading out before the eyes, and broader toes below the hocks.
      const ruff = smooth(z, 0.18, 0.44) * (1 - smooth(z, 0.55, 0.72)) * smooth(y, 0.4, 0.62);
      const paw = (1 - smooth(y, 0.04, 0.13)) * smooth(Math.abs(x), 0.015, 0.06);
      points.setX(i, x * (1 + 0.21 * ruff) + 0.22 * paw * (x - Math.sign(x) * 0.11));
    }
    geometry.computeBoundingBox();
    geometry.computeBoundingSphere();
    geometry.computeVertexNormals();
    const material = node.material;
    if (!(material instanceof THREE.MeshStandardMaterial)) return;
    // Keep the source fur map. Separating the mantle and bib helps the neck
    // and muzzle read against grass in the sandbox's outdoor light.
    if (material.name === "Main") material.color.setHex(0x585e60);
    if (material.name === "Main_Light") material.color.setHex(0xb9ac94);
    if (material.name === "Eyes_Black") material.color.setHex(0x8c5620);
  });
}
