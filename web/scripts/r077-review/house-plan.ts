import type { Point } from './district';

type XZ = [number, number];
export type HouseSite = {
  position: Point;
  yaw: number;
  footprint: XZ[];
  porchFootprint?: XZ[];
  workroom?: { side: 'left' | 'right'; footprint: XZ[]; passage: Point; use?: 'weaving' };
  enclosedFootprint?: XZ[];
  entry?: { mouth: Point; threshold: Point; footprint: XZ[]; depth: number };
  floor?: { material: 'planks'; elevation: number; threshold: Point; outline: XZ[] };
  foundations?: { name: string; depthMetres: number }[];
  parts?: { name: string; position: Point }[];
  approach: Point;
  walkFromRoad: Point[];
};

/** A metric projection about the house base. Its entrance elevation faces down the page. */
export function housePlan(site: HouseSite) {
  const c = Math.cos(site.yaw), s = Math.sin(site.yaw);
  const local = ([x, z]: XZ): XZ => {
    const dx = x - site.position[0], dz = z - site.position[2];
    return [c * dx - s * dz, s * dx + c * dz];
  };
  const modules = new Map(site.parts?.map(part => [part.name, part.position]));
  const stations = [
    { key: 'furniture-loom', symbol: 'L' },
    { key: 'furniture-spinning-wheel', symbol: 'W' },
  ].flatMap(({ key, symbol }) => {
    const position = modules.get(key);
    return position ? [{ symbol, position }] : [];
  });
  const deepFootings = (site.foundations ?? []).flatMap(footing => {
    const position = modules.get(footing.name);
    if (!position || footing.depthMetres <= .5) return [];
    const point: XZ = [position[0], position[2]];
    return [{ point, depth: footing.depthMetres }];
  });
  return {
    footprint: site.footprint.map(local),
    porch: site.porchFootprint?.map(local) ?? [],
    workroom: site.workroom?.footprint.map(local) ?? [],
    workroomPassage: site.workroom ? local([site.workroom.passage[0], site.workroom.passage[2]]) : undefined,
    stations,
    hearth: modules.get('furniture-hearth'),
    floor: site.floor?.outline.map(local) ?? [],
    enclosed: site.enclosedFootprint?.map(local) ?? [],
    recess: site.entry?.footprint.map(local) ?? [],
    walk: site.walkFromRoad.map(([x, , z]) => local([x, z])),
    approach: local([site.approach[0], site.approach[2]]),
    deepFootings,
  };
}

export function drawHousePlan(canvas: HTMLCanvasElement, site: HouseSite) {
  const ctx = canvas.getContext('2d');
  if (!ctx) return;
  const { footprint, enclosed, floor, porch, recess, walk, approach, deepFootings, workroom, workroomPassage, stations, hearth } = housePlan(site);
  const points = [...footprint, ...walk, approach];
  const xs = points.map(p => p[0]), zs = points.map(p => p[1]);
  const x = Math.min(...xs), z = Math.min(...zs);
  const dx = Math.max(...xs) - x, dz = Math.max(...zs) - z;
  const { width, height } = canvas;
  const pad = 65;
  const scale = Math.min((width - 2 * pad) / Math.max(1, dx), (height - 2 * pad) / Math.max(1, dz));
  const xy = ([u, v]: XZ): XZ => [(width - dx * scale) / 2 + (u - x) * scale, (height - dz * scale) / 2 + (v - z) * scale];
  ctx.fillStyle = '#f6f3e8';
  ctx.fillRect(0, 0, width, height);
  const shape = (ring: XZ[], fill: string, stroke: string) => {
    if (!ring.length) return;
    ctx.beginPath();
    ctx.moveTo(...xy(ring[0]!));
    for (const point of ring.slice(1)) ctx.lineTo(...xy(point));
    ctx.closePath();
    ctx.fillStyle = fill;
    ctx.fill();
    ctx.strokeStyle = stroke;
    ctx.lineWidth = 3;
    ctx.stroke();
  };
  shape(footprint, enclosed.length ? '#e5e5d7' : '#c2c9b8', '#475a4c');
  shape(enclosed, '#c2c9b8', '#475a4c');
  shape(floor, '#f2dbac', '#8e7456');
  if (workroomPassage && workroom.length) {
    const [wall, door] = workroomPassage;
    const back = Math.min(...workroom.map((point) => point[1]));
    const front = Math.max(...workroom.map((point) => point[1]));
    ctx.beginPath();
    ctx.moveTo(...xy([wall, back]));
    ctx.lineTo(...xy([wall, door - .6]));
    ctx.moveTo(...xy([wall, door + .6]));
    ctx.lineTo(...xy([wall, front]));
    ctx.strokeStyle = '#475a4c';
    ctx.lineWidth = 3;
    ctx.stroke();
  }
  shape(recess, '#a7c7cb', '#355b64');
  shape(porch, '#d7a367', '#724c27');
  ctx.font = 'bold 17px system-ui, sans-serif';
  for (const { symbol, position: [px, , pz] } of hearth ? [...stations, { symbol: 'H', position: hearth }] : stations) {
    const [u, v] = xy([px, pz]);
    ctx.fillStyle = '#294438';
    ctx.fillRect(u - 9, v - 10, 18, 19);
    ctx.fillStyle = '#fff9e8';
    ctx.fillText(symbol, u - ctx.measureText(symbol).width / 2, v + 5);
  }
  ctx.fillStyle = '#735580';
  for (const { point, depth } of deepFootings) {
    ctx.beginPath();
    ctx.arc(...xy(point), 3 + depth * 2, 0, Math.PI * 2);
    ctx.fill();
  }
  if (walk.length) {
    ctx.beginPath();
    ctx.moveTo(...xy(walk[0]!));
    for (const point of walk.slice(1)) ctx.lineTo(...xy(point));
    ctx.strokeStyle = '#685e4c';
    ctx.lineWidth = 4;
    ctx.setLineDash([9, 6]);
    ctx.stroke();
    ctx.setLineDash([]);
    ctx.fillStyle = '#685e4c';
    const [u, v] = xy(walk[0]!);
    ctx.fillRect(u - 6, v - 6, 12, 12);
  }
  ctx.beginPath();
  ctx.arc(...xy(approach), 7, 0, Math.PI * 2);
  ctx.fillStyle = '#243a30';
  ctx.fill();
  ctx.strokeStyle = '#444c40';
  ctx.lineWidth = 3;
  const bar = 2 * scale;
  ctx.beginPath();
  ctx.moveTo(24, height - 33);
  ctx.lineTo(24, height - 24);
  ctx.lineTo(24 + bar, height - 24);
  ctx.lineTo(24 + bar, height - 33);
  ctx.stroke();
  ctx.fillStyle = '#38433a';
  ctx.font = '20px system-ui, sans-serif';
  ctx.fillText('2 m', 24, height - 39);
  return Math.max(0, ...deepFootings.map(footing => footing.depth));
}
