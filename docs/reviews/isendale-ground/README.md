# Isendale ground: the landform (#2096) and its refinement, reviewed by the agent

Isendale's ground was rebuilt in #2096 (step 3 of #2081) after the review of steps 1 and 2 found
a bare 30 % mountainside and the Isen as a staircase of water ribbons. The landform is a relief
scale, a new design and a new refinement, `isendale-ground-2`
(`content/isendale/authoring/terrain-candidates/isendale-ground-2.json`,
[docs/TERRAIN_CANDIDATE.md](../../TERRAIN_CANDIDATE.md#isendales-ground-2088-2096)), adopted on the
agent's review (Atlas 5.1.i2096 to 5.1.i2096-4). The first refinement, `isendale-ground` (#2088),
was rolled back: the design under it changed everywhere.

## What changed

- **Relief scale 0.45** about the new reference elevation, atlas 347 m (Tarnwick's bench), in
  `atlas.py zone-export` (the anchor's `reliefScale`).
- **Isen Tarn** in the dale's central basin: centre (60, 225), radii 95 × 62 m, surface −5 m,
  a wadeable shelf, then a bowl 6 m deep, dammed to the north by a low moraine.
- **Tarnwick's bench** on its south-western shore, about 160 × 130 m at y = 0, the spawn grid's
  32 × 16 slots centred on (−150, 330).
- **Tarn Beck** from the tarn's north shore over the moraine, across the shelf at −31 to −35 m
  and down the slope north-east to the outline near (300, −560): about 1 km inside the walls.
- **The Tarnwick Track** along the tarn's southern shore to the Isen Road at (965, 450).
- **The West Shelf**, a second clearing at about +36 m round (−855, 555).
- **Taiga** (three conifer forests) over the dale below a tree line of +110 m (atlas about
  590 m), apart from the clearings, the tarn and the rock fields: Fellside Scree on the Crown's
  flank south of the dale and the Isendale Tor on its shoulder.
- **The Isen, the Hagwater and Tarn Beck as torrents**: their steep segments are short pools
  stepping at most 1.29 m (Isen 235 reaches, Hagwater 55, Tarn Beck 121; the zone has 412 water
  volumes with the tarn). The Isen's channel is cut 4 m into the macro terrain as a gorge.

## Slope statistics (inside the outline, 3.58 km²)

| Ground | median | < 3 % | < 10 % | < 15 % | < 25 % | < 40 % | range |
| --- | --- | --- | --- | --- | --- | --- | --- |
| before: atlas cells (40 m), relief 1:1 | 30.1 % | 0.9 % | 5.5 % | 13.8 % | 35.3 % | 74.3 % | 604 m |
| before: design terrain (16 m) | 30.8 % | 1.0 % | 6.1 % | 13.2 % | 35.9 % | 72.2 % | 642 m |
| atlas cells at 0.45 | 13.6 % | 2.7 % | 30.1 % | 59.9 % | 90.1 % | 98.3 % | 272 m |
| design terrain (16 m) | 13.9 % | 3.7 % | 28.1 % | 56.4 % | 88.5 % | 97.9 % | 287 m |
| zone ground (4 m), designed | 14.0 % | 3.6 % | 27.5 % | 55.6 % | 87.3 % | 97.7 % | 289 m |
| zone ground (4 m), with `isendale-ground-2` | 15.7 % | 3.3 % | 21.7 % | 46.2 % | 83.6 % | 97.2 % | 290 m |

Tarnwick's bench, 150 × 120 m round the spawn, on the refined ground: median 0.8 %, 88 % below
3 %, 99 % below 10 %, 2 m of height. The West Shelf (120 × 120 m): median 1.4 %, 80 % below 3 %.
Erosion's gullies take the share below 15 % from 56 % to 46 %. The steep ground that remains is
the Crown's flank south of the dale (40–130 % on the 16 m terrain) and the Isen's gorge.

Measured with a throwaway script over `region.json`, `terrain.json` and the geography fixture's
4 m heights (plus the candidate's coarse offsets), by central differences.

## What was baked

- **Window:** the whole zone grid, 849 × 743 samples at 4 m; subject Tarnwick.
- **Erosion:** as `isendale-ground` (incision cap 4 m, creep 0.5, seed `0x4953454e`).
- **Channels:** every reach of the Isen, the Hagwater and Tarn Beck, and Isen Tarn's shore.
- **Fine ground:** 21 blocks at 1 m (13 680 cells): Tarn Beck inside the walls, the tarn, the
  bench and the Isen's torrent in the lobe. The waterside stage shapes the beck and the Isen as
  natural reaches.
- **Repeat bake:** three full bakes gave identical bytes (`candidate.bin` sha256 `9f15fd8a…`).

| Check | Result |
| --- | --- |
| `--verify` (candidate build) | the ground is the fixture plus the offsets at all 630 807 samples; the 21 fine patches are in the build; areas, rules and sites unchanged |
| `--check-adopted isendale-ground-2` | passes |
| exactly protected samples moved | 2 238, all by the channel stage (water samples), none by erosion |
| roads | the Isen Road's 799 and the Tarnwick Track's 299 profile points are unchanged |
| offsets | from −4.0 m to +1.5 m, rms 1.7 m |
| conflicts | river profiles moved (the channels); 102 bank samples would need more than the 1.5 m raise |

Isendale's content revision is `9492fd016242b170`. Greyhaven's stays `a47d29f635a23d04`.

## Maps

The pipeline's own maps at 40 %. North is up; the tarn is the oval in the middle, the Isen the
line in the east.

- `relief-design.jpg`: the designed ground before erosion.
- `relief-after.jpg`, `slope-after.jpg`, `drainage-after.jpg`: after the refinement.
- `delta.jpg`: the height change (blue lowered, red raised).
- `fine-blocks.jpg`: the fine blocks.

Tarn Beck follows the design's trough. The eroded drainage runs beside it in the same direction
north-east, so the beck's course was kept.

## Cover, falls and look (#2102)

The frames below are from #2102 (taiga cover, falls, Isendale's look); #2096's frames, the
"before", are in git history at commit `2fdfefe8`. The tarn-bench pose moved to the eastern
edge of Tarnwick's clearing, so the tarn shows.

- **`frame-forest.jpg`**: tall spruces, pole spruces, giant firs and pines and a snag stand
  close round a knoll, young spruces between them; Isendale's cooler light. Still: the knoll
  itself is a glade of tall grass, the needle litter reads as flat brown patches, and between
  the trunks one sees about 100 m into the forest, not the closed wall a real taiga is.
- **`frame-dale.jpg`**: the forests cover the dale as forest, not parkland. Beyond the outline
  the firth lies as water with pale shoals and fades into a haze band under the sky; the brown
  void is gone. From this height the tarn still reads as a rounded pool: its shore is broken
  only in small coves.
- **`frame-tarn-shore.jpg`**: Isen Tarn at eye height from its shore: still water reflecting
  the spruce line, a narrow pale beach, the Crown's flank faint behind the trees.
- **`frame-crown-north.jpg`**: the far terrain toward the firth from the high ground.
- **`frame-beck.jpg`**: the beck is one sloped, foaming chute down its steps with softened
  banks; the fall's surface is still visibly faceted close up.
- **`frame-tarn-bench.jpg`**: the tarn's water shows between spruces from the clearing.
- **`frame-isen-gorge.jpg`**: conifers with a snag and young spruces on the gorge's rim.

The second pull request of #2102 added the horizon (the atlas's far terrain and the firth as
water, a hazed sky below the horizon), the tarn's irregular shore with the ground baked again
(`isendale-ground-3`) and softer water edges. Still open: the tarn's outline from above, the
faceted falls, and fallen logs (they need generated collision, which only Greyhaven's
`collision.py` makes).

## Frames of #2096

What #2096's frames (now in git history) showed. Native offscreen frames at the poses of
`poses.json`, taken with the review shots test
(`MMORPG_REVIEW_SHOTS=DIR MMORPG_REVIEW_POSES=docs/reviews/isendale-ground/poses.json`, the
`graphics::tests::review_pose_shots` test of `mmorpg-client`, ignored by default).

- **`frame-tarn-bench.jpg`**: Tarnwick's bench at eye height from its western edge, looking east.
  - A level meadow of tall grass to the horizon, scattered pines and birches, hills far off.
  - The tarn is not in sight: the bench lies about 5 m above the water and the grass hides the
    shore. The ground reads level, as wanted; the view toward the water needs a pose nearer the
    shore or a higher eye.
- **`frame-dale.jpg`**: the dale from 150 m over its southern side, looking north.
  - Isen Tarn is a clean oval of dark water with a pale shore ring; the Tarnwick Track runs
    past its southern shore; the dale beyond falls gently to the north.
  - The trees stand singly and far apart: it reads as parkland, not taiga.
  - Past the terrain's edge the firth is a pale blue plain and above it a band of brown void.
- **`frame-beck.jpg`**: Tarn Beck's trough from the moraine, looking north-east.
  - The beck runs in a cut channel with grass banks, through open pine and birch.
  - The short reaches read as a staircase of flat glassy sheets with hard edges and no white
    water between them: no longer cliff-high, but not yet a running stream.
- **`frame-isen-gorge.jpg`**: from the Isen's west rim in the lobe, looking downstream.
  - A grass slope with conifers falls to the river, a thin line of water in the valley floor.
  - The gorge does not read deep from here: 10–15 m in 50 m is a valley, not a ravine.
- **`frame-forest.jpg`**: eye height in the taiga south of the Tarnwick Track.
  - Bare forest floor and grass on a knoll, a few pines, the Crown's grey flank on the right.
  - It is not a forest at eye height either: one trunk every 12 m cell at 58 % cover, less the
    glades, is too sparse.

## What still looks wrong

- **The forest is too thin.** The trunks are the design's colliders; the cover (old growth,
  understorey, deadwood, forest floor) is the next step's (#2081 step 4). Its exports should fill
  the three forests, which already leave out the clearings, the tarn, the scree and the ground
  above +110 m.
- **The torrent's steps are flat sheets.** Each reach is a level water volume and a level ribbon;
  the 1 m steps between them have no fall, foam or spray drawn. A cascade presentation between
  reaches is missing.
- **The Isen's gorge is shallow.** The macro carve is 4 m deep and the channel stage adds about
  1–2 m; a ravine would need a deeper, narrower cut in the design.
- **The void past the terrain's edge** (brown band, flat pale firth) and the missing far scenery
  are the next step's.
- **Gullies are uniform** as in the first refinement (incision cap 4 m).
- **102 bank samples** along the channels would need more than the 1.5 m raise; the water's edge
  may stand proud of the ground there. Where they lie was not mapped.
