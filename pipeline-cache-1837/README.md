# Native pipeline cache evidence (#1837)

Throwaway evidence for moenarch-games/mmorpg#1837: one batched GPU run of `capture_pipeline_cache_1837.py` (here) under the gpu-timing lease.

**Setup:**
- The debug native client against a local zone host, entered after 600 picker frames.
- The NVIDIA driver's own disk shader cache was off (`__GL_SHADER_DISK_CACHE=0`).
- The pipeline cache lived in one fresh directory for the whole run.
- The warm-up time is the load graph's `pipeline:*` span (`native-*/native-*.json`).
- **The timings are contaminated:** the desktop browser's GPU process ran before and after (`gpu-apps-*.txt`).

| Launch | Pipeline cache | Warm-up |
| --- | --- | --- |
| cold-no-cache | off (`MMORPG_PIPELINE_CACHE=off`) | 6922 ms |
| first-launch | empty, written after the warm-up (3.46 MB) | 6940 ms |
| second-launch | read | 1859 ms |
| cold-no-cache-2 | off | 6765 ms |
| third-launch | read | 1885 ms |

**What remains:** what remains from the cache is the debug build's own shader translation and pipeline setup. render-engine measured 0.14–0.20 s on its release `first_draws` harness.

**Corrupt file** (`native-corrupt*`): 4 KiB of random bytes under the cache's name.
- **Startup:** the client started without an error and compiled cold (7127 ms).
- **Replacement:** the cache it then wrote (3.1 MB) replaced the bad file.

**Exit code:** the debug client still exits with SIGSEGV at its `--frames` limit (egui-winit's Wayland clipboard thread, #1812's evidence). The cache is written right after the warm-up regardless.
