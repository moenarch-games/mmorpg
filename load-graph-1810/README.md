# Load graph evidence (#1810)

Throwaway evidence for moenarch-games/mmorpg#1810. One batched `heavy --gpu` run of `capture_load_graph.py` (here):
the built `web/dist` in Chromium with `?debug&loading` on WebGL 2 and WebGPU, and the debug native client against a
local zone host with `MMORPG_LOAD_OVERLAY=1 MMORPG_LOAD_CAPTURE=…`, each at the picker and after Enter World. Every
`.png` shows the overlay; every `.json` is the `mmorpg-load-graph-v1` export at that moment.

- Browser shots: branch `load-graph-1810` one commit before the native-site-path fix (the browser path is unchanged by it).
- Native shots: `cb5b20a4` (rebased since onto main as the PR head).
- **Timings are contaminated:** the owner's browser (Brave) had a GPU process running during the run.

## Findings

| Client | Enter World → first world frame | What finished in that window | Plan findings (unplanned loads it should have predicted) |
| --- | --- | --- | --- |
| WebGL 2 | 1.4 s | `pipeline:static` 687 ms: the first frame compiles its programs (all counted as static: three's program names do not tell skinned or batched apart, #1812) | 26: the body's `lods` files, `skin.complexion`, hair variants |
| WebGPU | 5.8 s | terrain tiles 393 ms, then kit textures and combat sounds the plan does not list | 0 (the WebGPU path reports files, derived work and phases only) |
| Native (`--url`, no picker) | first frame 21 s after start | the pipeline warm-up, 2.5 s, all families at once | 404: kit and garment files under listed directories that no entry's closure names (outpost kit 119, clothing 90, nature 78, …) |

Other things the graph shows:

- WebGL 2 at the picker: T2 (the spawn area) is 99/137 done before Enter World; T1 64/76 after. 1 618 files (333 MB) are
  loaded that the plan does not model at file level (scenery, buildings, the ground's `assets`): expected, as only the
  figure and equipment releases have file closures in the browser.
- WebGPU at the picker: T0 10/11, T1 7/73, and the zone's areas not yet attached to the plan.
- Native: the picker reads 16.8 MB of figure files before entry; with `--url` the spawn area is unknown, so T2/T3 are
  empty. The debug client exits with SIGSEGV at its `--frames` limit (teardown; not investigated here).
