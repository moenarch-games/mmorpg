# Surface detail on the Wolfrun ruins and the shrine (#1745)

render-engine's detail normals and moss (render-engine #316) on the monuments' and shrine kits'
stone, wired from the kits' `surfaceDetail` descriptor blocks (asset-tooling #1007) and the shared
`surface-detail` bundle of tiling detail maps: per glTF material a detail map, its repeat, strength
and fade (full to 8 m, gone beyond 24 m), and moss masked by the vertex colour's alpha. The native
client and the WebGPU page take each entry's own repeat (`nature.rs`, one material per
primitive); the WebGL 2 page makes one `LitMaterial` per glTF material and repeat
(`web/src/world/surface-detail.ts`), so it uses the entry's repeat too. Kits without the block draw
as before. `mmorpg_presentation::surface_detail` reads the block once for both.

The moss colour is the look's (`content/greyhaven/looks/greyhaven.json`, `moss`): linear
(0.052, 0.092, 0.042), a darker, greener olive than the descriptor's (0.07, 0.10, 0.035). Under the
amber sun the descriptor's read yellow-olive (hue about 62–77°, saturation 0.42–0.44 on the drum
top at midday); the look's reads between the palette's sap and olive (hue 95°, saturation 0.37).

Native, high, 1920×1080; left without surface detail (the review knob `detail=off`), right with it:

| Arch | Glade |
| --- | --- |
| ![Arch](arch.jpg) | ![Glade](glade.jpg) |

| Path | Dusk |
| --- | --- |
| ![Path](path.jpg) | ![Dusk](dusk.jpg) |

Close-up of the statue's plinth beside a broken column (eye −92.6, 12.2, 44.6):

![Mossy stone close up](close.jpg)

## Frame time

`outpost_frame_time` (release), RTX 3060 Ti, Vulkan, 1920×1080, preset high, median GPU ms over
frames 41–120 of 120 per view, before and after in one process
(`MMORPG_PROFILE_VARIANTS='before:detail=off;after:'`):

| Pose | Before | After | Main pass before | Main pass after |
| --- | ---: | ---: | ---: | ---: |
| Arch | 18.77 | 18.82 | 14.17 | 14.24 |
| Glade | 21.78 | 21.89 | 15.04 | 15.20 |
| Path | 15.59 | 15.70 | 11.78 | 11.87 |
| Dusk | 10.35 | 10.50 | 8.66 | 8.80 |
| Close-up | 14.25 | 14.38 | 8.97 | 9.09 |

About 0.05–0.16 ms on the main pass, where the stone is a small part of the screen.

```sh
P=wolfrun-ruins-arch,wolfrun-ruins-glade,wolfrun-ruins-path,wolfrun-ruins-dusk
MMORPG_PROFILE_REVIEW_POSES=$P MMORPG_PROFILE_VIEW="$P,pose" \
MMORPG_PROFILE_POSE='-92.6,12.2,44.6/-94.8,11.2,42.9' \
MMORPG_PROFILE_VARIANTS='before:detail=off;after:' MMORPG_PROFILE_QUALITY=high \
MMORPG_PROFILE_SIZE=1920x1080 MMORPG_PROFILE_FRAMES=120 MMORPG_PROFILE_SHOTS=out \
cargo test --release -p mmorpg-client --lib outpost_frame_time -- --ignored --nocapture
```

The browser pages draw it too (`scripts/review-shots.py --gpu --quality high`, WebGL 2 at the arch
and glade, WebGPU at the glade, no page errors); they have no before switch.

Not covered: the walk-in mausoleum (drawn by the buildings path, not a placed kit), medium and low
presets, and the review looks (which keep Greyhaven's moss). The column drums sit within the mask's
1.2 m "damp feet" reach, so their tops are moss all over; a softer mask there is asset-tooling's.
