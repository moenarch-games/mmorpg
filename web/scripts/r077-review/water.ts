import { WaterMaterial } from '@moritzbrantner/three-lighting';
import { Box3, Frustum, Matrix4, Mesh, PropertyBinding, type Object3D, type PerspectiveCamera } from 'three';

/** Use the surveyed surface and let the existing outdoor pass sample the opaque bed. */
export function reviewWater(region: Object3D, hasWaterBed: boolean) {
  if (!hasWaterBed) {
    return;
  }
  const surface = region.getObjectByName(PropertyBinding.sanitizeNodeName('Atlas water'));
  const bed = region.getObjectByName(PropertyBinding.sanitizeNodeName('Atlas water bed'));
  if (!surface || !bed) {
    throw new Error('The water bed requires both Atlas water meshes');
  }

  const material = new WaterMaterial();
  surface.traverse(node => {
    if (node instanceof Mesh) {
      node.material = material;
      node.castShadow = false;
      node.userData.notShadowCaster = true;
    }
  });
  const bounds = new Box3().setFromObject(surface);
  const frustum = new Frustum();
  const clip = new Matrix4();

  return {
    render(camera: PerspectiveCamera, outdoors: boolean, draw: () => void): boolean {
      const visible = surface.visible;
      let inView = false;
      if (outdoors && visible) {
        camera.updateMatrixWorld();
        clip.multiplyMatrices(camera.projectionMatrix, camera.matrixWorldInverse);
        frustum.setFromProjectionMatrix(clip, camera.coordinateSystem, camera.reversedDepth);
        inView = camera.position.y > bounds.min.y && frustum.intersectsBox(bounds);
      }
      surface.visible = inView;
      try {
        draw();
      } finally {
        surface.visible = visible;
      }
      return inView;
    },
  };
}
