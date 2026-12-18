import * as T from "three";

/** Sample the original clip on its target rig, including both endpoints. A body
 * supplies only its track selection and the numbers its simulation reads. */
export function sampleClip(
  model: T.Object3D,
  source: T.AnimationClip | undefined,
  name: string,
  rate: number,
  last: number,
  width: number,
  capture: () => number[],
): number[] {
  if (!source || Math.abs(source.duration * rate - last) > 0.001) {
    throw Error(`${name}: expected ${last} intervals at ${rate} Hz, got ${source?.duration ?? "no clip"}`);
  }
  const mixer = new T.AnimationMixer(model);
  const action = mixer.clipAction(source).setLoop(T.LoopOnce, 1).play();
  action.clampWhenFinished = true;
  const samples: number[] = [];
  for (let frame = 0; frame <= last; frame++) {
    mixer.setTime(Math.min(frame / rate, source.duration));
    model.updateMatrixWorld(true);
    const values = capture();
    if (values.length !== width || !values.every(Number.isFinite)) {
      throw Error(`${name} frame ${frame}: expected ${width} finite values, got ${values.length}`);
    }
    samples.push(...values);
  }
  mixer.stopAllAction();
  return samples;
}
