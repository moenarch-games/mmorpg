# Load graph step 2 evidence (#1811)

This folder holds throwaway before/after evidence for moenarch-games/mmorpg#1811, produced by `capture_load_graph_1811.py` (here) in one batched GPU run under the gpu-timing lease.

**Inputs:**
- **Browser:** a `web/dist` built from main (`before`) and one built from `load-graph-1811` (`after`), in Chromium at 1440×900 with `?debug&loading`. Each was entered as soon as Enter World was enabled, twice per side.
- **Native:** the branch's debug client against a local zone host. Enter World was pressed after 2 stage frames (`immediate`, the zone barely prepared, as on main) or after 1500 (`prepared`).
- **Shots:** every `.png` shows the load graph overlay, and every `.json` is its export. `results.json` has the summary of every run.

**The timings are contaminated:** the desktop browser's GPU process ran before and after the run (see `gpu-apps-*.txt`).

| Client | Enter World → first world frame, before | after |
| --- | --- | --- |
| WebGL 2 | 2549 ms, 2034 ms | 2311 ms, 2828 ms |
| WebGPU | 6263 ms, 8872 ms | 6312 ms, 7818 ms |
| Native (debug) | 26601 ms, 28704 ms | 14376 ms, 10532 ms |

**What moved into the picker:**
- **WebGL 2:** the kits around the spawn and the rest of the spawn area. At Enter World, T1 was 49/76 and 40/76 done before and 67/73 after, which is all but the pipeline families no loader reports. T2 was 99/137 before and 137/137 after.
- **Native:** the scenery build, static world and nature/ground libraries (13–16 s and 3.5 s), which were the largest items in the first frame's wait before.

**Unchanged:**
- The WebGL 2 first frame still waits on its program compiles, 1.2–1.8 s (#1812).
- WebGPU's entry path is unchanged; its terrain tiles are built twice (#1807).
