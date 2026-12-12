import { AnimationClip, AnimationMixer, Box3, LinearInterpolant, Object3D, Vector3 } from 'three';

export type Point = [number, number, number];
type Resident = { rig: 'male' | 'female'; id: string; name: string; role: string; dialogue: string; route: Point[] };
export type District = {
  town: { x: number; height: number; z: number; buildings: unknown[]; streets: Point[][] };
  cave: { mouth: Point; lantern: Point; chamber: Point; summit: Point; direction: [number, number]; mouthIndex: number;
    path: Point[]; summitPath: Point[]; minHeadroomMetres: number };
  residents: Resident[]; townToChamber: Point[]; townToChamberMetres: number;
};

export function walkingRoute(line: Point[]) {
  const points = line.map(p => new Vector3(...p));
  const stations = [0];
  let length = 0;
  for (let i = 1; i < points.length; i++) {
    length += points[i]!.distanceTo(points[i - 1]!);
    stations.push(length);
  }
  if (!length) throw new Error('Empty walking route');
  const position = new LinearInterpolant(Float64Array.from(stations), Float64Array.from(line.flat()), 3);
  const at = (metres: number) => new Vector3().fromArray(position.evaluate(Math.min(length, Math.max(0, metres))));
  return { at, length, bounds: new Box3().setFromPoints(points), points };
}

export function townResidents(region: Object3D, residents: Resident[], clips: ReadonlyMap<string, AnimationClip[]>) {
  return residents.map((person, i) => {
    const node = region.getObjectByName(person.id);
    if (!node) throw new Error('Missing resident in scene: ' + person.name);
    const route = walkingRoute(person.route);
    // GLTFLoader makes names unique across a scene; retain its original glTF name
    // when binding clips authored against each figure's skeleton.
    const names = new Map<string, string>();
    node.traverse(object => {
      if (typeof object.userData.name === 'string') names.set(object.userData.name, object.name);
    });
    const sex = person.rig;
    const source = clips.get(sex);
    if (!source) throw new Error('Missing resident animation clips: ' + sex);
    const mixer = new AnimationMixer(node);
    function action(name: string) {
      const original = source!.find(clip => clip.name === name);
      if (!original) throw new Error('Missing resident animation: ' + name);
      const clip = original.clone();
      for (const track of clip.tracks) {
        const dot = track.name.indexOf('.');
        if (dot < 0) continue;
        const target = names.get(track.name.slice(0, dot));
        if (target) track.name = target + track.name.slice(dot);
      }
      return mixer.clipAction(clip);
    }
    const idle = action('Idle_Loop');
    const walk = action('Walk_Loop');
    let walking = false;
    idle.play();
    const speed = 1.05 + (i % 4) * .1;
    const leg = route.length / speed;
    // Stagger the morning walk. Residents linger before retracing the street.
    let phase = (i * .381966 % 1) * (leg + 4) * 2;
    function advance(seconds: number, paused = false) {
      if (!paused) phase = (phase + seconds) % (2 * (leg + 4));
      const returning = phase >= leg + 4;
      const shouldWalk = !paused && phase % (leg + 4) < leg;
      if (shouldWalk !== walking) {
        (shouldWalk ? idle : walk).fadeOut(.2);
        (shouldWalk ? walk : idle).reset().fadeIn(.2).play();
        walking = shouldWalk;
      }
      mixer.update(seconds);
      const progress = Math.min(leg, phase % (leg + 4)) * speed;
      const station = returning ? route.length - progress : progress;
      const p = route.at(station);
      const tangent = route.at(station + .15).sub(route.at(station - .15));
      node!.position.copy(p);
      node!.rotation.y = Math.atan2(tangent.x, tangent.z) + (returning ? Math.PI : 0);
    }
    advance(0);
    return { person, node, advance };
  });
}
