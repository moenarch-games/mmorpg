/** Loaded for the WebGL picker or when entering a world that needs the page's HUD and input. */
export * as three from "three";
import { createThreeSceneRenderer, type ThreeSceneRenderer } from "@moritzbrantner/three-d-renderer";
import type { WebGLRenderer } from "three";
import { CONTEXT_ATTRIBUTES } from "./gpu-start";
import { GreyhavenLighting, presentationMaterial } from "./lighting";
export { WorldView, webGpuProjection } from "./world-view";
export { retainedBundleCount } from "./zone-lifecycle";

/** The world HUD and camera can be used without WebGL. Configure their loaders and last canvas
 * size when a WebGL draw is first needed, including a fallback in an already running world. */
export function pageRenderer(canvas: HTMLCanvasElement, drawn: (renderer: WebGLRenderer) => void, failed: () => void) {
  const lighting = new GreyhavenLighting(import.meta.env.BASE_URL, true);
  let active: ThreeSceneRenderer | null = null;
  let size: Parameters<ThreeSceneRenderer["setSize"]> = [1, 1, 1];
  const loaders: Parameters<ThreeSceneRenderer["configureTextureLoader"]>[0][] = [];
  function start(): ThreeSceneRenderer {
    if (active) return active;
    try {
      lighting.start();
      active = createThreeSceneRenderer(canvas, {
        ...CONTEXT_ATTRIBUTES, pixelRatioLimit: 2, material: presentationMaterial,
        draw(target, scene, camera) { drawn(target); lighting.draw(target, scene, camera); },
        prepare(target, scene, camera) { drawn(target); return lighting.prepare(target, scene, camera); },
      });
      for (const loader of loaders) active.configureTextureLoader(loader);
      active.setSize(...size);
      return active;
    } catch (error) {
      failed();
      throw error;
    }
  }
  const renderer: ThreeSceneRenderer = {
    configureTextureLoader(loader) { loaders.push(loader); active?.configureTextureLoader(loader); },
    setSize(...next) { size = next; active?.setSize(...next); },
    render: frame => start().render(frame),
    prepare: (frame, options) => start().prepare(frame, options),
    renderCamera: camera => start().renderCamera(camera),
    renderImportedRoots: frame => start().renderImportedRoots(frame),
    dispose: () => active?.dispose(),
  };
  return { lighting, renderer, start };
}
