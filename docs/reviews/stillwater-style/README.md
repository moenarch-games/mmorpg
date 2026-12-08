# Stillwater Lake in the art direction (#1750)

Style rollout, second area: Stillwater Lake gets the Wolfrun ruins' and the Outpost's treatment
([ruins atmosphere](../ruins-atmosphere/README.md), [Outpost in the look](../outpost-style/README.md))
in [the look](../../ART_DIRECTION.md) through the same data, with no new system, asset or
collision (Atlas 6.3.i1750): calm, misty and reflective. Each image is the same view before
(left) and after (right), 1920×1080 halved, native client, both drawn by one build in one process
(the before hides the lake's new ground cover, draws `main`'s `mist.json` and no ambient animals;
see [Frame time](#frame-time)).

| Pose (hour) | High | Medium |
| --- | --- | --- |
| Shore (10, north-east bank) | ![shore, high](shore-high.jpg) | ![shore, medium](shore-medium.jpg) |
| Reeds at dusk (18.9, north-west reed bed) | ![reeds at dusk, high](reeds-dusk-high.jpg) | ![reeds at dusk, medium](reeds-dusk-medium.jpg) |
| Dock in the morning (7.3) | ![dock, high](dock-morning-high.jpg) | ![dock, medium](dock-morning-medium.jpg) |
| Overview (17.2, golden hour) | ![overview, high](overview-high.jpg) | ![overview, medium](overview-medium.jpg) |

The poses are `stillwater-shore`, `stillwater-reeds-dusk`, `stillwater-dock-morning` and
`stillwater-overview` in `scripts/review-poses.json`.

## What changed

- **Mist** (`content/greyhaven/mist.json`, area "Stillwater Lake", three volumes like the ruins
  and the Outpost, reach and glow unchanged): haze lying on the water, one soft box whose inner box
  starts at the surface (a soft box is the mean of two boxes inset a quarter and three quarters of
  its edge on every face, floor and top included), ending about 2 m short of the banks so the shore
  stays clear in the reflection and thinning 0.8/m with height so the banks' eye height is nearly
  clear; and two low caps (sunk spheres) in the north-west reed bed and in the outlet's. The old
  single box had a 7 m edge on a 3.9 m tall box, so only its outer box drew: a thin sheet at half
  density 1.2 m over the water, whose edge showed as a line from the banks.
- **Ambient life** (`content/greyhaven/ambient-life.json`, existing kinds only): butterflies over
  the flower drifts on the south, east and north-east banks and fireflies gathering in the two reed
  beds from dusk; the fireflies derived over the whole water stay. Presentation-only animals
  (`mmorpg_presentation::ambient`): a heron wading slowly at the edge of the north-west reed bed
  (25–37 cm deep) and two ducks dabbling on the south shelf's 3–12 cm margin.
- **Ground** (`content/greyhaven/dressing/stillwater-shore.json`, composed by
  `content/greyhaven/authoring/stillwater_shore.py` from the meadow and old-growth kits): a wet
  fringe of tall grass and clumps at the water, broken into patches so stones and open water meet
  the bank between them, bank grass behind it thinning to dry patches on the open east slope, ferns
  (hart's-tongue, polypody) in the bank trees' shade, a few mossy stones, pebbles and branches, and
  small white and yellow flower drifts on the sunny banks. The ridge path along the west shore
  keeps its trodden verge and the dock's landing stays bare. 953 placements: 828 meadow cards (the
  budget is 1,000), 111 ferns, 14 stones, pebbles and branches. Ground detail keeps 2.5 m off every
  lake (`world_dressing::ground_details`, for recipe meadows), so the cards within 2.6 m of the
  water are placed as scatter on the drawn surface (drawn within 60 m like ground detail).
- **Review knobs** (`outpost_frame_time`'s `MMORPG_PROFILE_VARIANTS`): `hide=<x0>/<z0>/<x1>/<z1>`
  leaves out the meadow and old-growth kits' placements in a rectangle, `mist=<path>` draws another
  `mist.json` and `animals=off` the ambient animals, so an area's before and after run in one
  process.

## Gaps (not modelled)

- **Swimming water birds:** the wildlife kit's duck and heron stand on the drawn surface (the lake
  bed under the shallows); nothing floats an ambient animal on the water, so they wade.
- **Dragonflies:** no ambient-life kind; butterflies stand in by day.
- **Reeds as a kit:** no kit has reeds; the lake keeps `mmorpg_presentation::brook`'s procedural
  reed beds.
- **Wetness on bank stones:** no shore stone kit carries a wetness mask (render-engine #316's
  surface detail has none; asset-tooling #1007's river-stone masks do not exist yet).

## Frame time

`outpost_frame_time` (release), RTX 3060 Ti, Vulkan, 1920×1080, 120 frames per view, median GPU ms
over frames 41–120, each preset in one process with the variants `before` (`hide=-115/-81/-58/-26,
mist=<main's mist.json>,animals=off`), `after` (shipped) and `coarse` (shipped, water reflections
two levels coarser: `refl=0.5/2/2` on high, `refl=0.25/1/2` on medium), machine GPU lock held.

| Pose | High before | High after | High coarse | Medium before | Medium after | Medium coarse |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Shore | 20.06 | **21.42** | 18.88 | 13.13 | **14.97** | 14.35 |
| Reeds at dusk | 13.72 | **14.88** | 13.65 | 13.16 | **13.21** | 12.85 |
| Dock in the morning | 22.84 | **23.35** | 19.28 | 16.74 | **17.08** | 14.68 |
| Overview | 24.69 | **25.90** | 22.13 | 16.14 | **16.96** | 16.03 |

Budgets: high 16.7 ms, medium 60 fps (16.7 ms). The lake was already over on high at the shore,
the dock and the overview (the water reflection 4.4–5.4 ms, the lit pass 9.5–13.5 ms) and stays
over; the reeds at dusk are within. On medium the shore and the reeds are within, the dock and the
overview cross the budget by 0.4 and 0.3 ms. The lake's data itself costs the lit pass +0.1 to
+0.65 ms (the cards and the mist per fragment), the reflection up to +0.4 ms (the bank cover in
the water), the shafts and mist grid about 0.05 ms. The particle pass climbs with each variant run
after another whatever the data (0.4, 1.9 and 2.4 ms at the shore with the variants in either
order), since the GPU emitters carry their state across views, so the after columns carry up to
1.5 ms of that warm-up; the lake's existing water-mist particles take 3–5 ms at the dock pose.

**Reflections:** two levels coarser in the water (render-engine #297's level bias 2 instead of 1)
keep the shore, the trunks and the canopies readable in the reflection (`refl` shots compared at
the dock) and save 1.8–3.7 ms on high and 0.7–1.0 ms on medium in the reflection pass: medium is
then within at all four poses, high still over at three. Not shipped here: the reflection level is
the presets' and applies zone-wide.

```sh
MMORPG_PROFILE_REVIEW_POSES='stillwater-shore,stillwater-reeds-dusk,stillwater-dock-morning,stillwater-overview' \
MMORPG_PROFILE_VIEW='stillwater-shore,stillwater-reeds-dusk,stillwater-dock-morning,stillwater-overview' \
MMORPG_PROFILE_VARIANTS='before:hide=-115/-81/-58/-26,mist=<main mist.json>,animals=off;after:;coarse:refl=0.5/2/2' \
MMORPG_PROFILE_QUALITY='high' MMORPG_PROFILE_SIZE='1920x1080' MMORPG_PROFILE_FRAMES='120' \
MMORPG_PROFILE_SHOTS=<dir> cargo test --release -p mmorpg-client --lib outpost_frame_time -- --ignored --nocapture
```
