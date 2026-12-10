import type { Point } from './district';

export type CameraPose = { eye: Point; target: Point };

export function cameraFragment(view: string, { eye, target }: CameraPose) {
  return view + '?camera=' + [...eye, ...target].map(value => value.toFixed(4)).join(',');
}

export function readCameraFragment(fragment: string): { view: string; pose?: CameraPose } {
  const [view = '', query] = fragment.split('?');
  const raw = new URLSearchParams(query).get('camera');
  if (!raw) return { view };
  const parts = raw.split(',');
  if (parts.length !== 6 || parts.some(value => !value.trim())) return { view };
  const numbers = parts.map(Number);
  if (!numbers.every(Number.isFinite) || numbers.some(value => Math.abs(value) > 1e6)) return { view };
  const eye: Point = [numbers[0]!, numbers[1]!, numbers[2]!];
  const target: Point = [numbers[3]!, numbers[4]!, numbers[5]!];
  if (Math.hypot(eye[0] - target[0], eye[1] - target[1], eye[2] - target[2]) < .01) return { view };
  return { view, pose: { eye, target } };
}
