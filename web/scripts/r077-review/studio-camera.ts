// Link the region camera to Procgen Studio's variation comparison page.
// Protocol (same origin): post { type: 'procgen-studio:camera', position, target } after the
// person moves the camera, and apply { type: 'procgen-studio:set-camera', position, target }.

type Vector = [number, number, number];
type Camera = { position: { toArray(): number[]; fromArray(values: number[]): unknown } };
type Controls = {
  target: { toArray(): number[]; fromArray(values: number[]): unknown };
  addEventListener(type: 'start' | 'end' | 'change', listener: () => void): void;
  update(): unknown;
};

export const cameraMessage = 'procgen-studio:camera';
export const setCameraMessage = 'procgen-studio:set-camera';

export function readSetCamera(data: unknown): { position: Vector; target: Vector } | undefined {
  if (data === null || typeof data !== 'object') return undefined;
  const { type, position, target } = data as Record<string, unknown>;
  const vector = (value: unknown): value is Vector =>
    Array.isArray(value) && value.length === 3 && value.every(item => typeof item === 'number' && Number.isFinite(item));
  return type === setCameraMessage && vector(position) && vector(target) ? { position, target } : undefined;
}

export function linkStudioCamera(camera: Camera, controls: Controls, redraw: () => void, host: Window = window) {
  if (host.parent === host) return;
  // view.html hides the panel and footer under this marker so the region fills a comparison card.
  host.document.documentElement.dataset.embedded = 'comparison';
  let interacting = false;
  const notify = () => host.parent.postMessage({ type: cameraMessage,
    position: camera.position.toArray(), target: controls.target.toArray() }, host.location.origin);
  controls.addEventListener('start', () => { interacting = true; });
  controls.addEventListener('end', () => { interacting = false; notify(); });
  controls.addEventListener('change', () => { if (interacting) notify(); });
  host.addEventListener('message', event => {
    if (event.origin !== host.location.origin || event.source !== host.parent) return;
    const pose = readSetCamera(event.data);
    if (!pose) return;
    camera.position.fromArray(pose.position);
    controls.target.fromArray(pose.target);
    controls.update();
    redraw();
  });
}
