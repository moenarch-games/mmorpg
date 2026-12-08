# Greyhaven Outpost in the art direction (#1737)

Style rollout, first area: the Outpost gets the Wolfrun ruins' treatment
([ruins atmosphere](../ruins-atmosphere/README.md)) in [the look](../../ART_DIRECTION.md) through
the same data, with no new system, asset or collision (Atlas 6.3.i1737). The Outpost grade, lamps
and lit windows (#1299) are unchanged; the mist takes its fog colour. Each image is the same view
before (left, `main` at 5a6265f) and after (right), 1920×1080 halved, native client.

| Pose (hour) | High | Medium |
| --- | --- | --- |
| Gate (8.5, outside the south gate) | ![gate, high](gate-high.jpg) | ![gate, medium](gate-medium.jpg) |
| Market (15.5) | ![market, high](market-high.jpg) | ![market, medium](market-medium.jpg) |
| Lanes at dusk (18.9, west lane) | ![lanes at dusk, high](lanes-dusk-high.jpg) | ![lanes at dusk, medium](lanes-dusk-medium.jpg) |
| Overview (17.2, golden hour) | ![overview, high](overview-high.jpg) | ![overview, medium](overview-medium.jpg) |

The poses are `outpost-gate`, `outpost-market`, `outpost-lanes-dusk` and `outpost-overview` in
`scripts/review-poses.json`.

## What changed

- **Mist** (`content/greyhaven/mist.json`, area "Greyhaven Outpost", three volumes like the
  ruins): a thin hearth haze over the lanes (one hard-faced box inside the palisade, 0.014/m at
  its floor, thinning 0.3/m with height), mist lying in the brook's channel (a soft box) and a
  low cap where the brook comes in by the west gate (a sunk sphere). Drawn within 55 m of the hub,
  faded out by 80 m, so the ruins' and the lake's poses (81 m and more away) never draw it. Sun
  glow 0.35 at noon to 0.8 at golden hour; the shafts march 60 m.
- **Ambient life** (`content/greyhaven/ambient-life.json`, existing kinds only): dust in the
  sunlit market square and at the crossroads, butterflies over the flower drifts in the yards,
  fireflies along the brook from dusk. Presentation-only animals (`mmorpg_presentation::ambient`):
  sparrows (the wildlife kit's songbird) in the market and by the well, a crow in a north-east yard
  and two hens behind the south-east houses.
- **Ground** (`content/greyhaven/dressing/outpost-ground.json`, composed by
  `content/greyhaven/authoring/outpost_ground.py` from the meadow and old-growth kits): the lanes
  and 2.6 m of their edges stay bare (ground detail keeps 2.5 m off lanes everywhere), a dry short
  verge beyond, tall grass and clumps at the backs of the houses, the palisade's foot and the
  brook's banks, short patches in the yards, hart's-tongue and polypody in the shade, a few pebbles
  at the lanes' edges and flower drifts at the house fronts. 1,318 placements: 1,100 meadow cards
  (the budget; the ruins' precinct has 809), 208 ferns, 10 pebbles.
- **Readability:** the market square stays bare, nothing grows within 1.2 m of any resident's,
  guard's or quest-giver's post and only short grass within 4 m, so no tall grass stands between
  the camera and their feet (the first cut hid a resident's skirt at the market pose). The haze is
  thin enough that people and stalls keep their colour at 20 m.

Not reusable as asked, so not added: pigeons, moths at the lanterns and chimney sparks (no such
ambient-life kind or animal; sparrows stand in for pigeons).

## Frame time

`outpost_frame_time` (release), RTX 3060 Ti, Vulkan, 1920×1080, 120 frames per view, median GPU ms
over frames 31–120, before and after back to back per preset under the machine's GPU lock (a first
run overlapped another GPU program and was discarded).

| Pose | High before | High after | Medium before | Medium after |
| --- | ---: | ---: | ---: | ---: |
| Gate | 9.75 | **11.29** | 7.27 | **8.57** |
| Market | 8.69 | **9.73** | 6.45 | **7.33** |
| Lanes at dusk | 9.26 | **10.87** | 6.52 | **7.72** |
| Overview | 16.00 | **18.29** | 10.64 | **12.38** |

Budgets: high 16.7 ms, medium 60 fps (16.7 ms). Medium is within at every pose; on high the three
ground-level poses are within, the elevated overview is 1.6 ms over (it had 0.7 ms headroom
before). Where the time goes on high: the lit pass +0.4 to +1.4 ms (the grass cards and the mist
per fragment), the water reflection +0.3 to +0.5 ms (the bank cover reflected in the brook), the
shafts 0.24 to 0.40 ms where the sun is up, the mist grid 0.03 ms. At the overview the brook's
reflection alone is 3.7 ms before and 4.3 ms after: it draws the whole settlement mesh (below).

## Settlement proxy: the gap

`greyhaven.fort.settlement` has **no authored proxy or level anywhere**. It is not an asset-tooling
asset: this repository authors it (`content/greyhaven/authoring/fortifications.py`, Blender) and
commits it under `web/public/authored/greyhaven-fort/`; asset-tooling's `main` has no reference to
it. The glTF is one node with one mesh of 16 primitives (one per material), **92,988 triangles**,
bounding 128 × 218 m (x −35.6 to 92.5, z −166.1 to 52.2): culling sees one object, so every sun
cascade, every reflection plane and the camera draw all of it wherever any part is in view.

| Piece (triangles split by where they lie) | Triangles | Mostly |
| --- | ---: | --- |
| Palisade runs, gates and towers | 34,371 | weathered oak 29,306 (round logs) |
| Everything else in and round the walls | 22,039 | limestone 8,762, oak 8,428, iron 3,148 |
| Fern bed north of the north wall (x −33 to −5, z −52 to −30) | 12,880 | leaf cards (three leaf materials) |
| Hollow camp (z < −90) | 11,760 | oak 9,480, canvas 1,848 |
| Keep | 8,802 | limestone 7,342 |
| Millbrook farm (x > 50) | 3,136 | oak 1,944 |

Against the guide's budgets (modular piece about 1,000, hero object about 9,000, LOD levels at
about 50, 25 and 10 %) an authored proxy needs, per piece: separate nodes (the keep, each palisade
run, each gate and tower, the yard pieces, Millbrook, the Hollow camp) so culling and shadow
distance work; LOD1 to LOD3 at about 46k, 23k and 9k triangles in total (palisade logs with fewer
facets, then flat-faced runs); a shadow and reflection level of at most about 9,000 (10 %); and the
fern bed taken out of the mesh in favour of the old-growth kit's ferns as dressing. No runtime
simplifier was built.
