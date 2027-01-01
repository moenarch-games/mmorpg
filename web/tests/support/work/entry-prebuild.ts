import { EntryPrebuild, STATIC_PARTS, type PrebuildTarget } from "../../../src/world/entry-prebuild";

// The `entry-prebuild` measurement (#855, #1120): `web/tests/entry-prebuild.test.ts` asserts its bounds and
// `web/scripts/work-evidence.ts` emits it as work evidence. The target below counts what `WorldView`'s prebuild target
// does: parts built, compose rounds and prepares, and the static builds a first world frame would run
// (`#inputStage` builds the remaining parts).

export { STATIC_PARTS };

/**
 * The slices each static part takes in the contract's measurement (#1919): the seeded scene decoded, then its tiles; the
 * scene's layout and buffers read, then built; the batches; the ground's far levels, 25 ms at a time; the grass.
 */
export const PART_PIECES: readonly number[] = [3, 3, 1, 4, 1];

type Entry = { at: number };

/**
 * `grassDerived`: whether the grass's seed has reached the page, which the last static part (the grass) waits for.
 * `warmSteps`: the slices warming what a prepare compiles besides the view (#1919: the world view's are two, the
 * expected entry's projection, then its figures); none leaves the target without them. `partPieces`: the slices each
 * static part takes (#1919), one unless given.
 */
export function harness(composeRoundsToSettle = 2, grassDerived = true, warmSteps = 0, partPieces: readonly number[] = []) {
  const slices: (() => void)[] = [];
  const counts = { parts: 0, pieces: 0, composes: 0, warms: 0, prepares: 0, frameStaticBuilds: 0, preparedAt: [] as number[] };
  let piece = 0;
  let built = 0;
  let roots = 0;
  let streamed = 0;
  let grass = grassDerived;
  const target: PrebuildTarget<Entry> = {
    staticBuilt: () => built >= STATIC_PARTS,
    staticPartReady: () => built !== STATIC_PARTS - 1 || grass,
    buildStaticPart: () => {
      counts.pieces += 1;
      piece += 1;
      if (piece < (partPieces[built] ?? 1)) { return false; }
      piece = 0;
      built += 1;
      counts.parts += 1;
      return true;
    },
    compose: () => { counts.composes += 1; streamed += 1; return streamed % composeRoundsToSettle === 0; },
    ...(warmSteps > 0 ? { warm: () => { counts.warms += 1; return counts.warms % warmSteps === 0; } } : {}),
    prepareKey: () => String(roots),
    prepare: (entry) => { counts.prepares += 1; counts.preparedAt.push(entry.at); return Promise.resolve(); },
  };
  const prebuild = new EntryPrebuild(target, (slice) => slices.push(slice));
  /** Runs idle slices (and the prepares' settling) until nothing is scheduled. */
  const idle = async (limit = 100): Promise<number> => {
    let ran = 0;
    for (;;) {
      await Promise.resolve();
      await Promise.resolve();
      const slice = slices.shift();
      if (!slice) {
        await new Promise((resolve) => setTimeout(resolve, 0));
        if (slices.length === 0) { return ran; }
        continue;
      }
      slice();
      ran += 1;
      if (ran > limit) { throw new Error("the prebuild did not settle"); }
    }
  };
  /** A world frame: it builds whatever static parts remain (`WorldView.#inputStage`). */
  const frame = () => {
    if (built < STATIC_PARTS) { counts.frameStaticBuilds += 1; built = STATIC_PARTS; }
  };
  return { prebuild, idle, frame, counts, slices, addRoot: () => { roots += 1; }, deriveGrass: () => { grass = true; } };
}

/**
 * The selection screen prebuilds `entries` entry views in turn (the first, then one per character switch), then the
 * player enters the world: the static parts built, the entry views prepared and the static builds the first world frame ran.
 */
export async function prebuildThenEnter(entries: number) {
  const { prebuild, idle, frame, counts } = harness(2, true, 2, PART_PIECES);
  for (let entry = 1; entry <= entries; entry += 1) {
    prebuild.request({ at: entry }, String(entry), true);
    await idle();
  }
  frame();
  return {
    staticParts: counts.parts, staticPieces: counts.pieces - counts.parts, prepares: counts.prepares, warmSteps: counts.warms,
    frameStaticBuilds: counts.frameStaticBuilds,
  };
}
