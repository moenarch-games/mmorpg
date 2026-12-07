# Delving Heights terrain candidate (#1394)

A review of one offline erosion candidate for Delving Heights (area 25), made with the shared
`worldgen` generator from the then accepted ground. How candidates are baked, built and adopted
is in [TERRAIN_CANDIDATE.md](../../TERRAIN_CANDIDATE.md).

**Outcome: adopted as baked (A) by the owner on 2026-12-02** (Atlas 5.1.i1395, #1395). The ground
called the candidate below is the accepted ground since then, and "unmodified" is
`unrefined_terrain()`. The text below is the review as it was written, before the decision: it
asked the owner to adopt, adjust or reject (Atlas 5.1.i1394), with the recommendation at the end.
The adjusted candidate the owner then asked for is [candidate 2](#candidate-2-2026-12-07), at the end.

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

## Candidate 2 (2026-12-07)

The owner took the recommendation (Atlas 5.1.i1394-3) and answered 5.1.i1394-2 with fine patches
where the refinement shows (5.1.i1394-4). Candidate 2 is that adjusted candidate, for review
before adoption; nothing is adopted. Its frames and maps were handed to the owner outside the
repository.

| | |
| --- | --- |
| Spec | `terrain-candidates/delving-heights-2.json` (SHA-256 `2684da8d…`), poses `delving-heights-2-poses.json` |
| Changes from candidate 1 | incision cap 6 m → 10 m; the zone boundary free for height and erosion (was blend); fine ground at 1 m on 30 blocks; same seeds and other settings |
| Inputs | mmorpg `559e01ff`, worldgen `5770f33b`, content revision `e5cb8219dc74fcd6`; eroded from the ground before candidate 1 (`base/`, fixture `b13d1c45…`) |
| Candidate | `candidate.bin`, 830,948 bytes, SHA-256 `6fd76c6f…`, offsets over the accepted ground; two full bakes give the same bytes |
| Candidate build | content revision `e92530ee6623d1ff` |

**Against candidate 1 (the accepted ground).** The change is where candidate 1 reached its 6 m
cap: 3,195 of Delving Heights' 60,272 samples move by 10 cm or more, by up to 5.2 m deeper. No
sample rises more than 1 cm, no site's ground moves, and the boundary embankment of candidate 1
(5.2 m) is gone, because the boundary now erodes with its surroundings.

**Against the ground before candidate 1**, as candidate 1 was reviewed:

| Check | Result |
| --- | --- |
| Exactly protected samples (2,029), window edge | 0 moved |
| Delving Track (256 profile points), Delving Run (259) | 0 changed |
| Height change | −10.0 m to +0.34 m, RMS 2.13 m, mean −1.10 m in the area |
| At the 10 m cap | 0.9 % of the area, 1.3 % of the window |
| Drainage (worldgen) | 0 introduced sinks or uphill links; sink samples 3,322 → 444; 89 % of the accepted channels keep a channel within one sample |
| Slopes in the area | steeper than 30°: 7.8 % → 9.6 %; steeper than 45°: 0.20 % → 0.26 % |
| Spawns | the same three as candidate 1 (1275 by −3.8 m), which the owner accepted with it |

The cap is worldgen's one cap per bake, so it also applies beyond the walls: 2,547 of the 56,395
samples there go deeper than 6 m. A per-area cap would need a worldgen setting.

**Fine ground.** 30 blocks of 16 × 16-cell tiles (16,128 cells, about a quarter of the area's size) over the valley
floors (3 m of erosion or more) and cliffs (steeper than 35°), at 1 m: 264,030 fine samples. They
lie on the coarse ground smoothed over 3 m and curved, so channels cut diagonally across the 4 m
lattice lose its steps, plus worldgen's amplified detail at twice its height. Against the
coarse ground they move by 18 cm RMS, 99 % within 66 cm; 584 samples move more than a metre (−2.4
to +2.2 m), where the smoothing rounds a gully's floor or rim.

| Cost (development machine, diagnostic) | Ordinary build | Candidate build |
| --- | --- | --- |
| Candidate or refinement file | 302,616 bytes (candidate 1) | 830,948 bytes (+528,332 of fine patches) |
| Greyhaven content resident | 42.8 MB | 47.5 MB |
| Zone with physics resident | 248.9 MB | 271.3 MB (+22.4 MB) |
| Zone startup | 0.6–1.0 s | 0.6–1.2 s |
| 11.6 M height reads over the window | 0.20–0.30 s | 0.38–1.01 s (30 patches scanned per read) |

The ground reads stay inside `fine-ground-reads`' budget of 64 patches; with Greyhaven candidate 4's
5 (#1666) the zone would have 35.

**Traversal and continuity on the candidate build.** `--verify`: the build's ground is the
accepted ground plus the offsets at all 151,300 samples, the 30 patches are held as written, areas
and sites in plan are unchanged. All 168 `world` tests pass, among them the 646 m Delving Heights
route on the zone's physics. `stuck_sweep::areas` (`MMORPG_SWEEP_STEP=1000`): 0 stuck of 48,919.
`stuck_sweep::climbs`: 2 stuck of 23,294, both the Millbrook Farm samples already stuck on main
(#1667), far outside the window.

**Frames.** Native and browser at the eight poses of candidate 1 and three close ones on fine
blocks. The deeper gullies read from the Track and the south valley. Steep gully walls carry the
scenery's scree scatter, which lies in diagonal rows; that is the scatter's placement, not the
ground.

**Decision asked:** adopt candidate 2 (stacked after `delving-heights`), adjust again, or keep
candidate 1.

**Outcome: adopted as reviewed by the owner on 2026-12-07** (Atlas 5.1.i1394-5), with no
parameter changes. A re-bake from main (worldgen `5770f33b`) gave the same `candidate.bin`
(`6fd76c6f…`). Greyhaven ground 4 had been adopted in the meantime (#1666); it raises 381 bank
samples inside the window, none of which candidate 2 changes, so the bake now counts them
(`replaces.otherRefinements`) instead of refusing, and the refinement stacks after both
`delving-heights` and `greyhaven-ground-4`. The fixture fingerprints differ from the review's
because Greyhaven ground 4 changed the fixture's water and sites; worldgen's eroded and amplified
digests and every check against the ground before candidate 1 are the review's.
