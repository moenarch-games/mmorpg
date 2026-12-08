# Greyhaven fort: pieces, levels of detail and a shadow/reflection proxy (#1742)

The authored fort (`content/greyhaven/authoring/fortifications.py`, committed under
`web/public/authored/greyhaven-fort/`) was one node and one 92,988-triangle mesh over about
128 × 218 m, so nothing culled by piece and every shadow cascade and reflection drew all of it
([frame budget](../frame-budget/README.md), recommendation 6). It is now thirteen entries
`greyhaven.fort.<piece>`, each in the world's frame, each with four levels the script builds
from simpler geometry (no runtime simplifier):

- `default`: the full art, unchanged (collision is generated from it alone);
- `lod1`: the same objects without bevels and with about three quarters of the facets
  (palisade logs as five-sided stakes without the caps the crown and the ground hide), the
  smallest iron details gone;
- `lod2`: masses with their larger details (a palisade run is one flat-faced slab with a crown
  per log, the mill wheel its closed envelope, the bridge deck one board);
- `lod3`: masses alone (a crown every third log), also the **shadow and reflection proxy**: the
  native client casts it into sun cascades 1–3 (`ShadowCasting::proxies`, cascade 0 keeps the
  drawn level) and links every finer level to it for the water reflections
  (`World::set_coarser_level`), part by part by material; a detail the
  proxy lacks casts only into cascade 0 and is not reflected.

The fern bed north of the north wall (12,880 triangles of leaf cards) left the mesh: twenty of
the old-growth kit's ferns stand there as dressing (`content/greyhaven/dressing/outpost.json`).
The browser draws every piece's full level, as it drew the whole fort before.

## Triangles

| Piece | default | lod1 | lod2 | lod3 (proxy) |
| --- | ---: | ---: | ---: | ---: |
| keep | 19,456 | 3,376 | 1,072 | 204 |
| palisade-north (gate, two towers) | 9,276 | 2,976 | 984 | 364 |
| palisade-south (gate, two towers) | 10,152 | 3,291 | 1,052 | 388 |
| palisade-west | 4,908 | 1,707 | 558 | 186 |
| palisade-east (gate) | 6,836 | 1,949 | 662 | 262 |
| mill | 4,768 | 1,280 | 240 | 120 |
| well | 536 | 248 | 92 | 62 |
| bridge | 9,280 | 1,344 | 216 | 72 |
| barn | 680 | 440 | 116 | 32 |
| windmill | 2,456 | 532 | 156 | 48 |
| hollow (three tents, four crates) | 4,020 | 588 | 96 | 48 |
| redbrand (tents, stockade) | 7,524 | 2,391 | 784 | 292 |
| threshold (Greyfang) | 216 | 120 | 60 | 12 |
| **Total** | **80,108** | **20,242** | **6,088** | **2,090** |

The full level is the old mesh less the fern bed (92,988 − 12,880). The coarser levels sit below
the guide's 50/25/10 % (about 46k, 23k and 9k): most of the full level's triangles are the
bevels on dressed stone and timber, which no silhouette needs past the first switch. Each level
holds a piece until its bounding sphere shrinks under its `minScreenSize`: the full art to
40 m past the piece's own size (56 m for the keep, 78 m for the north palisade), then about
twice as far per level (`descriptor.json`).

## Frame time

`outpost_frame_time` (release), RTX 3060 Ti, Vulkan, 1920×1080, 120 frames per view, median
GPU ms over frames 31–120, before (`main` at 5a6265f with the four `outpost-*` poses of #1741)
and after back to back per preset under the machine's GPU lock, each pair run twice; the table
is the second pair (the first agreed within noise except a disturbed before-market run on high).

| Pose | High before | High after | Medium before | Medium after |
| --- | ---: | ---: | ---: | ---: |
| Gate | 10.36 | **9.84** | 7.69 | **7.59** |
| Market | 8.93 | **8.58** | 6.63 | **6.58** |
| Lanes at dusk | 10.25 | **9.92** | 6.88 | 7.00 |
| Overview | 17.75 | **17.26** | 12.11 | **11.99** |

On high the fort's share falls by 0.3–0.5 ms: at the overview the water reflection 4.35 →
3.86 ms, the shadow passes 1.93 → 1.86 ms and the shadow triangles 4.70M → 4.31M. Medium
reflects a quarter-size single plane, so its gain is within 0.1 ms. The overview stays over the
16.7 ms budget on high; the rest of its cost is the trees, terrain and ground cover.

## Shots

Before (left) and after (right), the same frames, halved.

| Pose | High | Medium |
| --- | --- | --- |
| Gate | ![gate, high](gate-high.jpg) | ![gate, medium](gate-medium.jpg) |
| Market | ![market, high](market-high.jpg) | ![market, medium](market-medium.jpg) |
| Lanes at dusk | ![lanes at dusk, high](lanes-dusk-high.jpg) | ![lanes at dusk, medium](lanes-dusk-medium.jpg) |
| Overview | ![overview, high](overview-high.jpg) | ![overview, medium](overview-medium.jpg) |

Reproduce (with the `outpost-*` poses in `scripts/review-poses.json`):

```sh
for level in 0 1 2 3; do
  blender -b -t 6 --factory-startup --python content/greyhaven/authoring/fortifications.py -- $level
done
P=outpost-gate,outpost-market,outpost-lanes-dusk,outpost-overview
MMORPG_PROFILE_REVIEW_POSES=$P MMORPG_PROFILE_VIEW=$P MMORPG_PROFILE_QUALITY=high \
MMORPG_PROFILE_SIZE=1920x1080 MMORPG_PROFILE_FRAMES=120 MMORPG_PROFILE_SHOTS=out \
cargo test --release -p mmorpg-client --lib outpost_frame_time -- --ignored --nocapture
```

## Collision

No collision or gameplay geometry changed: `crates/mmorpg-core/content/collision/` is as it was.
`collision.py` now reads every piece's `default` level; rerun, it gives the same 90 fort bodies
except two Hollow crates (431, 432), whose hulls pick other vertices within 2 cm (Blender 5.3's
bevel against the 5.2 export the committed collision came from), so the committed collision was
kept rather than regenerated.

Not covered: the browser's frame time (it draws the full levels: the old mesh without its
fern bed, plus the kit's ferns), the low preset and the WebGPU page.
