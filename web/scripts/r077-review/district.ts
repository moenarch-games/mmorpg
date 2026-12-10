import { Box3, LinearInterpolant, Object3D, Vector3 } from 'three';

export type Point = [number, number, number];
type Resident = { id: string; name: string; role: string; dialogue: string; route: Point[] };
export type District = {
  town: { x: number; height: number; z: number; buildings: unknown[] };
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

export function townResidents(region: Object3D, residents: Resident[]) {
  return residents.map((person, i) => {
    const node = region.getObjectByName(person.id);
    if (!node) throw new Error('Missing resident in scene: ' + person.name);
    const route = walkingRoute(person.route);
    const speed = 1.05 + (i % 4) * .1;
    const leg = route.length / speed;
    // Stagger the morning walk. Residents linger before retracing the street.
    let phase = (i * .381966 % 1) * (leg + 4) * 2;
    function advance(seconds: number) {
      phase = (phase + seconds) % (2 * (leg + 4));
      const returning = phase >= leg + 4;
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
