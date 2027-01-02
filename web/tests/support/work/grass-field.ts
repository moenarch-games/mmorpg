import * as THREE from "three";
import { Grass, type GrassSource } from "../../../src/world/grass";

// The `grass-field-frame` measurement (#1760): `web/tests/grass-field.test.ts` asserts its bounds and
// `web/scripts/work-evidence.ts` emits it as work evidence. Three-lighting's `GrassField` over `tiles` flat tiles of
// full coverage round a resting eye, as the WASM owner's stream lists Greyhaven's: the squares a frame culls into
// view, and the tiles a frame adds and removes once the eye rests.

/** A source of `tiles` square tiles of 128 m at 1 m, full coverage of the first species, round the origin. */
function source(tiles: number): GrassSource {
  const side = Math.round(Math.sqrt(tiles));
  const samples = 129;
  const heights = new Float32Array(samples * samples);
  const coverage = new Uint8Array(samples * samples * 4);
  for (let at = 0; at < coverage.length; at += 4) { coverage[at] = 255; }
  const listed = Uint32Array.from({ length: side * side }, (_, index) => index);
  return {
    species: [{ density: 620, height: [0.14, 0.36] }],
    update: () => listed,
    resident: () => listed.length,
    frame: (index) => [((index % side) - side / 2) * 128, (Math.floor(index / side) - side / 2) * 128, 128, samples],
    heights: () => heights,
    coverage: () => coverage,
  };
}

/** Over `frames` frames from one eye: the most squares a frame culled into view, and the tiles the rest frames added and removed. */
export function grassFieldFrames(tiles: number, frames = 32): { squares: number; added: number; removed: number; tiles: number } {
  // Deterministic: on the main thread, one square placed a frame (`GrassField.budgetMs`'s floor), whatever the machine.
  const grass = new Grass(source(tiles), "high", 0);
  grass.field.budgetMs = 0;
  const camera = new THREE.PerspectiveCamera(50, 16 / 9, 0.1, 2_000);
  camera.position.set(3, 1.7, 5);
  camera.lookAt(40, 0.5, 30);
  camera.updateMatrixWorld(true);
  try {
    let squares = 0;
    let added = 0;
    let removed = 0;
    for (let frame = 0; frame < frames; frame += 1) {
      grass.update(camera, 1_080);
      const work = grass.observe();
      squares = Math.max(squares, work.squares);
      if (frame > 0) {
        added += work.added;
        removed += work.removed;
      }
    }
    return { squares, added, removed, tiles: grass.observe().tiles };
  } finally {
    grass.dispose();
  }
}
