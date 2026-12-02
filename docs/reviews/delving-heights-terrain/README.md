# Delving Heights terrain candidate (#1394)

A review of one offline erosion candidate for Delving Heights (area 25), made with the shared
`worldgen` generator from the then accepted ground. How candidates are baked, built and adopted
is in [TERRAIN_CANDIDATE.md](../../TERRAIN_CANDIDATE.md).

**Outcome: adopted as baked (A) by the owner on 2026-12-02** (Atlas 5.1.i1395, #1395). The ground
called the candidate below is the accepted ground since then, and "unmodified" is
`unrefined_terrain()`. The text below is the review as it was written, before the decision: it
asked the owner to adopt, adjust or reject (Atlas 5.1.i1394), with the recommendation at the end.

## Identity

| | |
| --- | --- |
| Site | Delving Heights with 200 m of its neighbours: 425 × 356 samples at 4 m (1.7 × 1.4 km), the zone grid block from cell (530, 0) |
| Input commit | mmorpg `263b3219` (content as on `a8c9a9bd`), content revision `bfdb690bdb851790` |
| Fixture | fingerprint `979dc7c8…`, SHA-256 `bea5e973…` |
| Generator | worldgen `1536a075` ([worldgen#97](https://github.com/moritzbrantner/worldgen/pull/97), hillslope creep, was added for this candidate) |
| Settings and seeds | `content/greyhaven/authoring/terrain-candidates/delving-heights.json` (SHA-256 `6b7ee976…`): region seed `0x47524559` set explicitly, erosion layer seed 3259605809 derived from it |
| Candidate | `candidate.bin`, 302,616 bytes, SHA-256 `dd0b14a8…`; worldgen eroded fingerprint `3e1ead6fc3e39527`, digest `ee1909fcff755b3f` |
| Candidate build | content revision `a66f17e0e1729448` |

Cost on the development machine, as a diagnostic: fixture export 16 s, amplification to 1 m 4.9 s
(168 MB peak resident, 12.1 MB body), erosion 4.8 s (73 MB peak resident, 1.5 MB body). Two
erosion bakes give the same bytes.

## The three surfaces

- **Unmodified**: the accepted ground.
- **Noise-amplified** (worldgen #88, 1 m): detail between the 4 m samples, RMS 5.7 cm and at most
  1.11 m. Every 4 m sample keeps its height, so **on the game's ground it is the unmodified
  surface**: the game cannot show it or collide with it today. It appears below as a 1 m map only.
- **Eroded** (worldgen #91 with creep, on the 4 m lattice): stream-power incision over the whole
  window, valleys widened by hillslope creep. This is the candidate.

![Relief with area borders, the Delving Track, the Delving Run and sites](maps-relief.jpg)

The accepted ground is smooth noise hills. The candidate gives them a drainage network: valleys
with tributaries that run to the Delving Run and out of the area, and ridges between them.

![Height change, protection and slope](maps-overlays.jpg)

![Drainage before and after](maps-drainage.jpg)

A 240 m crop of all three at 1 m per pixel. The amplified detail is real but small; it is what a
finer ground would add (Atlas 5.1.i1394-2).

![Unmodified, amplified and eroded crop](crop-three.jpg)

## What changed and what did not

| Check | Result |
| --- | --- |
| Exactly protected samples (roads, river channels, pads, structures, collision geometry, water: 2,029) | 0 moved |
| The window's edge | 0 moved, so the block joins the rest of the zone without a seam |
| Delving Track (256 profile points), Delving Run (259) | 0 changed |
| Samples moved by 10 cm or more | 134,583 of 151,300; in Delving Heights 55,258 of 60,272 |
| Height change | −6.00 m to +0.34 m, RMS 1.77 m, mean −1.02 m in the area |
| Blend-protected ground (banks, aprons, sites, boundary, trunks and boulders: 26,669) | mean 0.61 m, against 1.28 m on free ground |
| Drainage (worldgen) | 0 introduced sinks, 0 introduced uphill channel links; sink samples 3,322 → 639; 91 % of the accepted channels keep a channel within one sample |
| Slopes in the area | steeper than 30°: 7.8 % → 8.2 %; steeper than 45°: 0.20 % → 0.22 %; steepest unchanged |
| Areas, site positions | unchanged in a candidate build |

Water continuity: the Delving Run's channel, bed and water levels are exactly protected and
unchanged, and the candidate's valleys drain into it without new sinks.

## In the game

The candidate build (`MMORPG_TERRAIN_CANDIDATE`) was checked against the fixture: the zone's
ground is the fixture's plus the offsets at all 151,300 samples, and no exactly protected sample
moved.

On that build, `cargo test -p mmorpg-core -p mmorpg-scenery`:

- all 883 `mmorpg-core` tests pass (rules, zone, combat, content, world traversal, climbing,
  crossings, water);
- `mmorpg-scenery` fails two tests, both by design: `scenery_is_deterministic_with_a_stable_hash`
  and the Outpost grass test's "other scenery is unchanged" hash. They compare recorded hashes of
  the whole scenery, which adoption would re-record.

**Walked route** (`tests/world/delving_heights.rs`, the zone's own physics): 646 m along the
Delving Track over the Delving Run's footbridge, then off the road up the hillside to the mine's
pad and down its eastern slope. It passes on both grounds, with the feet within 0.8 m of
`ground_at` off the bridge, which is the collider and the game's ground agreeing. The candidate
adds two valley crossings of about 4 m and 23 ticks (0.3 %) to the walk.

![Route profile](route-profile.png)

**Matched frames**, same poses (`delving-heights-poses.json`) on an ordinary and a candidate
build. Trees, rocks and spawns stand on the new ground.

![Track valley, native](native-track-valley.jpg)
![South valley, native](native-south-valley.jpg)
![Hillside spawn, native](native-hillside-spawn.jpg)
![Overview, native](native-overview.jpg)

The browser shows the same ground (the Greyhaven Downs review scenario, on the GPU, 0 page errors):

![Track valley, browser](browser-track-valley.jpg)
![Hillside spawn, browser](browser-hillside-spawn.jpg)

All eight poses were captured on both clients; the folder holds the pairs that show a difference.
At `pad-outlook`, `bridge-up-the-run` and `mountain-foot` the two builds look alike.

## Conflicts to look at

- **Three spawns move with their ground**: wolf spawn 1275 at (950, −760) by −3.8 m, into a new
  valley; 1146 by −0.3 m and 1276 by −0.4 m. Positions in plan are unchanged.
- **The zone boundary band is `blend`**, and the ground beyond the walls is free: within 12 m of
  a boundary sample the ground falls up to 5.2 m further than the sample. Where a valley crosses
  the boundary this is the valley's side; along the northern mountains it can read as a low bank.
- **2.5 % of the window (1.6 % of the area) reaches the 6 m cap**, where the lowering is uniform
  rather than shaped.
- **Twelve closed hollows stay** (the deepest 5.6 m at (1692, −972)): authored, not filled.
- **A source finding, not caused by the candidate**: the Delving Run's last 27 profile samples
  near the Fenwater have their bed above the river's water level.
- At eye level the valleys read where they are 4 m deep or more (track valley, south valley).
  From the pad and from far away the two builds look alike.

## Not covered

- Combat, creature pathing and quest play on the candidate ground beyond the existing tests.
- The 1 m amplified surface in the game: it needs a finer ground (Atlas 5.1.i1394-2).
- Ecology (worldgen #90) and materials: terrain only.
- Performance: the candidate keeps the grid's size, so collider, mesh and memory are unchanged.

## Recommendation

**Adjust once, then adopt (B).** The method is sound on the real area: it is reproducible,
protected geometry and both profiles are untouched, drainage improves, every gameplay test passes
and the route walks. What is not yet good enough is the look at eye level: the valleys are right
in plan but shallow in view. Before adoption:

1. raise the incision cap from 6 m to about 10 m inside Delving Heights and keep 6 m beyond the
   walls, with per-area erosion profiles, so the valleys read from the Track and the pad;
2. class the zone boundary as free for the height and erosion layers in
   `generation-protection.json`, since nothing stands on it;
3. decide 5.1.i1394-2 separately; it does not block this candidate.

Adopting it as it is (A) is safe but modest. Rejecting it (C) keeps the smooth hills.
