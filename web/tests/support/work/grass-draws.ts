import { Grass } from "../../../src/world/grass";

// The `grass-draws` measurement (#1420): `web/tests/grass-blocks.test.ts` asserts its bounds and
// `web/scripts/work-evidence.ts` emits it as work evidence. The field is streamed round a resting character at the
// medium world detail until every cell in reach is resident, then a frame's drawn meshes are counted.

/** `clumps` clumps on a cell `size` metres square at (`column`, `row`), laid out as the shared owner's; every fifth flowers. */
function cell(size: number, clumps: number, column: number, row: number): Float32Array {
  const out = new Float32Array(clumps * 9);
  const side = Math.ceil(Math.sqrt(clumps));
  for (let index = 0; index < clumps; index += 1) {
    const at = index * 9;
    out.set([
      (column + ((index % side) + 0.5) / side) * size, 0, (row + (Math.floor(index / side) + 0.5) / side) * size,
      index * 0.7, 0.75, 0.25, 0.6, 0.2, index % 5 === 0 ? 1 + (index % 4) : 0,
    ], at);
  }
  return out;
}

/**
 * The resident cells (near and far) of a field of `clumps` clumps a cell, the meshes one frame draws (every kind of
 * clump of every block in its band, before frustum culling) and those meshes per hundred resident cells.
 */
export function grassDraws(clumps: number): { cells: number; meshes: number; meshesPerHundredCells: number } {
  const grass = new Grass({
    cellMetres: 8, cell: (column, row) => cell(8, clumps, column, row),
    farCellMetres: 32, farCell: (column, row) => cell(32, clumps, column, row),
  }, "medium");
  try {
    // The streamer builds a few cells a frame: enough frames to fill the reach.
    for (let frame = 0; frame < 400; frame += 1) { grass.update([4, 1.7, 12], [4, 0, 4], frame / 60); }
    const { cells, meshes } = grass.observe();
    return { cells, meshes, meshesPerHundredCells: Math.round((100 * meshes) / cells) };
  } finally {
    grass.dispose();
  }
}
