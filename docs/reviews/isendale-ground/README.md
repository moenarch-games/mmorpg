# Isendale ground (#2088): the first refinement, reviewed by the agent

Isendale's first terrain refinement, `isendale-ground`
(`content/isendale/authoring/terrain-candidates/isendale-ground.json`,
[docs/TERRAIN_CANDIDATE.md](../../TERRAIN_CANDIDATE.md#isendales-first-ground-2088)), was adopted
on the agent's review of these maps and frames (Atlas 5.1.i2088). Isendale had no accepted ground
yet, and the owner reviews the whole region once it is playable. The owner can replace it the way
Delving Heights candidate 2 replaced candidate 1.

## What was baked

- **Window:** the whole zone grid, 849 × 743 samples at 4 m.
- **Erosion:** worldgen's erosion and drainage with Greyhaven ground 4's settings, but an
  incision cap of 4 m and hillslope creep 0.5 (the first bake used 5 m and 0.45). Seed
  `0x4953454e`.
- **Channels:** every reach of the Isen (14 m wide) and the Hagwater (5 m) is carved as a channel.
- **Fine ground:** 12 fine blocks at 1 m (6 480 cells, 212 KB) cover the Isen at Isenford with
  Isenford Lane's ford and the Hagwater's head inside the walls. The waterside stage shapes them
  as natural reaches.
- **Repeat bake:** two full bakes from committed inputs gave identical bytes
  (`candidate.bin` sha256 `35f0068b…`).

| Check | Result |
| --- | --- |
| `--verify` (candidate build) | the ground is the fixture plus the offsets at all 630 807 samples; the 12 fine patches are in the build; areas, rules and sites unchanged |
| `--check-adopted isendale-ground` | passes |
| exactly protected samples moved | 1 806, all by the channel stage (river samples), none by erosion |
| spawn pad | every slot stays at y = 0 (`the_refined_ground_keeps_the_spawn_pad_level`), and a new character still stands at Isenford |
| roads | the Isen Road's 799 profile points are unchanged; 4 of Isenford Lane's 64 points move, where it wades the Isen |
| offsets | from −33.7 m to +1.4 m, rms 2.3 m |

Isendale's content revision moves from `0b030d868fc72f88` to `58fdec6c90b4274f`.

## Maps

These are the pipeline's own maps, scaled down to 40 %. North is up and the Isen is in the east.

- `relief-before.jpg`, `relief-after.jpg`: the relief before and after.
- `delta.jpg`: the height change. Blue is lowered, red is raised.
- `slope-after.jpg`: the slope classes after.
- `drainage-after.jpg`: D8 drainage over the eroded ground.
- `fine-blocks.jpg`: the fine blocks over the relief.

## Frames

Native offscreen frames at the poses of `poses.json`. They were taken with the review shots test:
`scripts/smoke-native.py --review-shots DIR --review-poses docs/reviews/isendale-ground/poses.json`,
or `cargo test -p mmorpg-client --lib review_pose_shots -- --ignored` with `MMORPG_REVIEW_SHOTS` set.

- **`frame-valley.jpg`**: the valley from about 160 m over the western slope, looking east.
  - The Isen shows as a staircase of short water ribbons along a pale, bare-earth bank. Those
    are its stepped reaches.
  - The road runs beside it, and the slopes have scattered conifers.
  - At this distance, under the haze, the far tiles show little of the gullies the maps have.
  - The relief reads smooth, almost flat.
- **`frame-isen.jpg`**: the Isen below Isenford from its west bank.
  - A grass slope, the Isen Road, an earth cut face, and water at two levels.
  - The level on the left stands as a flat plane past the crest. It is an upper reach's surface
    seen beyond the ground, as in #2082's ground.
  - It looks almost the same as before the refinement: near Isenford the offsets are within
    about a metre.
- **`frame-isenford.jpg`**: Isenford's clearing.
  - A character stands on the level spawn pad, and the road climbs past earth cut banks.
  - The valley floor with its conifers lies beyond, the mountains behind.
  - It is unchanged from before, because the pad and the roads are exact.

The frames of the ground before the refinement (same poses, taken before adoption) looked the same
at Isenford and on the Isen; they are not kept.

## What looks wrong

- **Waterfalls on the Isen.** The Isen's reach volumes from #2082 fall from 177 m to −357 m in
  34 steps, some of them 18–33 m high. On the 4 m lattice each step was a cliff between two
  samples. The channel and waterside stages now cut it straight across the channel where two
  reaches meet, so the largest lowering (−33.7 m) is such a step. A river that falls this steeply
  needs rapids or a gorge in the design, not a refinement.
- **The gullies are uniform.** The incision cap gives them a flat-bottomed, equal-depth look on the
  slopes. They read as drainage on the maps but could be softer.
- **Blocky patches in the west and south.** The coarse atlas ground (40 m) shows squares
  under the erosion. These come from the base ground, not from erosion.
- **The southern margin.** Beyond the walls the far peaks are clipped at +1 km (#2082), and
  drainage on that plateau runs in straight streaks. This is scenery only.
