import { DEFAULT_WIND, GrassView, Lighting, loadToneMappingLuts, type GrassSpeciesParams } from '@moritzbrantner/three-lighting';
import { Color, Vector3, type PerspectiveCamera, type Scene, type WebGLRenderer } from 'three';
import { Grass, type GrassSource } from '../../src/world/grass';

const speciesOrder = ['short', 'tall', 'clump', 'dry'] as const;

type Tile = { x: number; z: number; size: number; samples: number; heights: string; coverage: string };
export type GrassPayload = {
  field: { version: 1; species: readonly string[]; patchScale: number; tiles: Tile[] };
  species: GrassSpeciesParams[];
  luts: { agx: string; tonyMcMapface: string };
};

function bytes(value: string) {
  return Uint8Array.from(atob(value), character => character.charCodeAt(0));
}

/** Read the reviewed tile stream with the production species order and terrain split. */
export function grassSource({ field, species }: GrassPayload, distance: () => number): GrassSource {
  if (field.version !== 1 || field.species.join() !== speciesOrder.join() || species.length !== speciesOrder.length
    || !Number.isFinite(field.patchScale) || field.patchScale <= 0) {
    throw new Error('Unsupported reviewed grass field');
  }
  const tiles = field.tiles.map(tile => {
    const { x, z, size, samples } = tile;
    if (!Number.isFinite(x) || !Number.isFinite(z) || !Number.isFinite(size) || size <= 0 || !Number.isSafeInteger(samples) || samples < 2) {
      throw new Error('Invalid reviewed grass tile frame');
    }
    const heights = bytes(tile.heights);
    const coverage = bytes(tile.coverage);
    const sampleCount = samples ** 2;
    if (heights.length !== 4 * sampleCount || coverage.length !== 4 * sampleCount) {
      throw new Error('Invalid reviewed grass tile samples');
    }
    const floats = new DataView(heights.buffer);
    return {
      frame: [x, z, size, samples],
      x, z, size, heights: Float32Array.from({ length: sampleCount }, (_, at) => floats.getFloat32(at * 4, true)),
      coverage,
    };
  });
  const scale = field.patchScale;
  let listed = 0;
  return {
    species: species.map(entry => ({ ...entry, height: [entry.height[0] * scale, entry.height[1] * scale],
      width: entry.width * scale, clumpSize: entry.clumpSize * scale })),
    update(x, _y, z) {
      const range = distance();
      const resident: number[] = [];
      tiles.forEach((tile, index) => {
        const dx = Math.max(0, tile.x - x, x - tile.x - tile.size);
        const dz = Math.max(0, tile.z - z, z - tile.z - tile.size);
        if (dx * dx + dz * dz <= range * range) { resident.push(index); }
      });
      listed = resident.length;
      return resident;
    },
    resident: () => listed,
    frame: index => tiles[index]!.frame,
    heights: index => tiles[index]!.heights,
    coverage: index => tiles[index]!.coverage,
  };
}

export async function reviewGrass(data: GrassPayload, scene: Scene) {
  const urls = Object.fromEntries(Object.entries(data.luts).map(([name, value]) => [name, 'data:application/octet-stream;base64,' + value]));
  const luts = await loadToneMappingLuts(urls);
  const lighting = new Lighting(luts);
  lighting.tonemapping = 'acesFitted';
  const sunColor = new Color(0xffe6bf);
  const ambient = new Color(0xfff2d9);
  lighting.sun = { direction: new Vector3(.7, -1, -.6).normalize().toArray(),
    color: [sunColor.r, sunColor.g, sunColor.b], illuminance: 2400, shadows: null };
  lighting.ambient = { color: [ambient.r, ambient.g, ambient.b], brightness: 950 };
  lighting.wind = DEFAULT_WIND;
  let distance = GrassView.MEDIUM.distance;
  const grass = new Grass(grassSource(data, () => distance), 'medium', 0);
  scene.add(grass.root);

  const label = document.createElement('label');
  label.htmlFor = 'grass-detail';
  label.textContent = 'Grass field';
  const select = document.createElement('select');
  select.id = label.htmlFor;
  for (const [value, name] of [['medium', 'Medium'], ['low', 'Low'], ['high', 'High'], ['off', 'Off']]) {
    select.add(new Option(name, value));
  }
  const stats = document.createElement('output');
  stats.id = 'grass-stats';
  stats.className = 'note';
  document.getElementById('altitude')!.after(label, select, stats);
  const enabled = () => select.value !== 'off';
  return {
    render(renderer: WebGLRenderer, camera: PerspectiveCamera, outdoors: boolean, showGrass = true) {
      grass.root.visible = enabled() && outdoors && showGrass;
      if (grass.root.visible) {
        camera.updateMatrixWorld();
        grass.update(camera, renderer.domElement.height);
      }
      if (outdoors) {
        lighting.time = performance.now() / 1000;
        lighting.render(renderer, scene, camera);
      } else {
        renderer.render(scene, camera);
      }

      const work = grass.observe();
      const blades = grass.root.visible ? work.blades.near + work.blades.far : 0;
      const tiles = grass.root.visible ? work.tiles : 0;
      stats.value = blades.toLocaleString() + ' blades · ' + tiles.toLocaleString() + ' active tiles';
      stats.dataset.blades = String(blades);
      stats.dataset.tiles = String(tiles);
      stats.dataset.pending = String(grass.root.visible ? work.pending : 0);
    },
    onChange(draw: () => void) {
      select.addEventListener('change', () => {
        const detail = select.value;
        if (detail === 'low' || detail === 'medium' || detail === 'high') {
          grass.setDetail(detail);
          distance = grass.field.view.distance;
        }
        draw();
      });
    },
    animates() {
      const { pending, blades } = grass.field.work;
      return grass.root.visible && (pending > 0 || blades.near + blades.far > 0);
    },
  };
}
