# Load graph step 3 evidence (#1812)

Throwaway before/after evidence for moenarch-games/mmorpg#1812: one batched GPU run of `capture_load_graph_1812.py` (here) under the gpu-timing lease.

- **Browser (WebGL 2):** `before` is the branch's instrumented commit, without the picker's figure warm-up. `after` has it. The runs alternated, each entered 6 s after Enter World was enabled.
- **Native (debug):** the client launched twice against one fresh driver shader cache, entered after 900 picker frames.
- **The timings are contaminated:** the desktop browser's GPU process ran before and after the run (`gpu-apps-*.txt`).

| | before | after |
| --- | --- | --- |
| Enter World → playable | 2411 ms, 2297 ms | 1478 ms, 1451 ms |
| programs compiled by Enter World's prepare | 35 | 0 |
| programs compiled on the first world frame | 22 | 16 |
| skinned programs warmed on the picker | 27 | 59 |

Each `browser-webgl2-*-entered.json` lists every program created (`programLog`: family, name, `USE_*` features, phase).

**What still compiles at the first frame:** instanced variants with instance colour (5), instanced (3), batched (3), plain (4) and skinned (2). All are unnamed shader materials, most likely shadow and depth variants of objects the prebuild frame does not hold.

**Native:**
- **Warm-up:** the pipeline warm-up took 4961 ms on the first launch and 1125 ms on the second, with only the driver's disk cache. A persistent wgpu pipeline cache is moritzbrantner/render-engine#391.
- **Exit segfault:** the debug client still exits with SIGSEGV at its `--frames` limit. `native-exit-segfault-gdb.txt` shows it in egui-winit's Wayland clipboard thread (`smithay_clipboard::State` dropped after the Wayland connection, inside `wl_proxy_destroy`). It is teardown in a dependency, not the game.
