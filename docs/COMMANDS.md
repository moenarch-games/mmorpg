# Commands

Every command of this repository. Which of them a change needs is in [AGENTS.md](../AGENTS.md#checks); most changes need two or three. Whole suites, smoke tests, sweeps and captures are for CI, for a failure you are chasing, or for a request that asks for them. Start what computes for long with `heavy`, and what draws with `heavy --gpu`.

```sh
scripts/fetch-bundles.sh             # asset-tooling bundles both clients build from, the Ranger figures file by file (#866); run before any client build
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
RUSTDOCFLAGS="-D rustdoc::broken_intra_doc_links" cargo doc --workspace --no-deps --all-features --locked   # doc comments link only items that exist (#1914); runs beside clippy in the merge queue
cargo test --workspace --all-features --locked
cargo build --workspace --all-features --locked
cargo build -p mmorpg-core -p mmorpg-protocol -p mmorpg-wasm --target wasm32-unknown-unknown --locked
(cd web && bun install --frozen-lockfile && bun test && bun run build)
cargo test -p mmorpg-core --features physics-ab --test physics_ab --locked                                     # Rapier vs physics-engine A/B invariants (docs/PHYSICS_AB.md)
cargo run --release -p mmorpg-core --example physics_ab --features physics-ab --locked                           # manual A/B physics timing
cargo run -p mmorpg-greyhaven --example check-content --locked                                                          # every tuning loader over content/ without a client; `bun run dev` reloads edits live (docs/TUNING.md, #1591)
cargo run -p mmorpg-scenarios --locked -- bots crates/mmorpg-scenarios/scenarios/bots/*.toml                    # headless multiplayer bots, no GPU
cargo run -p mmorpg-scenarios --locked -- control-plane crates/mmorpg-scenarios/scenarios/control-plane/*.toml  # lease/handoff invariants
cargo test --release -p mmorpg-core --locked --test world stuck_sweep::climbs -- --ignored --nocapture  # opt-in traversal soft-lock sweep: drops near the basin climbs that end stuck airborne (#1526)
cargo test --release -p mmorpg-core --locked --test world stuck_sweep::areas -- --ignored --nocapture   # opt-in coarse soft-lock sweep: a 5 m grid over every named area's ground (#1580); MMORPG_SWEEP_STEP, MMORPG_SWEEP_AREA
MMORPG_SCENARIOS_UPDATE=1 cargo test -p mmorpg-scenarios --locked                                              # regenerate expected scenario outputs
cargo run --release -p mmorpg-scenarios --locked -- balance --out docs/reviews/balance              # class-against-creature balance sheet: TTK, damage taken, resource flow, downtime, deaths (#1765, docs/reviews/balance)
cargo run --release -p mmorpg-scenarios --locked -- fight-lab --fights 100 --out docs/reviews/fight-lab  # bots fighting by the fresh rules in the sandbox zone: weapon against weapon and against the enemy groups; wins, length, health left, damage by move; `--skill`, `--distance`, `--seed`, `--mirror`, `--trace sword bow`, `--record sword camp fight.json` for the sandbox's Load (#1906, #1785, docs/reviews/fight-lab)
MMORPG_UPDATE_FIXTURES=1 cargo nextest run --workspace --locked                                                 # regenerate every golden fixture (protocol hex, traces, scenarios); review the diff
python3 scripts/smoke-native.py      # offscreen end-to-end: host + client + GPU frame
python3 scripts/smoke-handoff.py     # two handoff hosts on PostgreSQL 17 (Docker): the native autopilot walks and teleports between them (#145); --routed through the route service (#1356)
deploy/greyhaven/greyhavenctl help   # one persistent invite-only Greyhaven world on one Linux server: provision, start/stop, retire, backup/restore (docs/DEPLOYMENT.md)
python3 scripts/smoke-deployment.py  # that runbook in Docker: restart, crash + retire, isolated restore, failure diagnostics, secret scan (#1355)
python3 scripts/load-capacity.py --memory-max 8G --out ../load-out --runs crowd:16 --runs dispersed:16  # opt-in sustained load on real durable hosts + the deployment's storage (Docker), under a memory cap; docs/reviews/capacity/README.md (#1359)
MMORPG_DIAGNOSTICS_DIR=DIR mmorpg-zone-host  # opt-in playtest diagnostics on a durable host: `mmorpg-zone-host --operator OPERATOR_DIR mark [LABEL]` and sustained anomalies write bounded incident bundles; `MMORPG_DIAGNOSTICS_REPLAY=1` adds private journal slices for `mmorpg-zone-host --replay SLICE` / `--replay-export SLICE OUT`; `load-capacity.py --diagnostics` sets it (docs/DIAGNOSTICS.md, #1496)
./scripts/dev-native.sh              # full local native dev environment
./scripts/run-native.sh              # build an optimised standalone game into dist/mmorpg-native and launch it (for playing; Host World starts its own host)
python3 scripts/smoke-browser.py     # real Chromium against the built web/dist (needs Playwright)
python3 scripts/smoke-browser-online.py  # two Chromium pages join one real zone host over WebTransport; on the GPU by default, `MMORPG_SMOKE_RENDERER=swiftshader` for software (#1863)
uv run --with playwright scripts/smoke-graphics-backends.py  # ?renderer=webgl2|webgpu|auto with and without a WebGPU adapter, device and context loss, on a GPU machine (#1382)
python3 scripts/profile-browser.py --out artifacts/profile/report.json --trace artifacts/profile  # opt-in Greyhaven frame phases, input latency, GPU time (#546)
python3 scripts/profile-browser.py --no-sweep --budgets .performance/runtime.json --baseline .performance/browser-baseline.json  # browser runtime budgets on a GPU machine (#1256)
python3 scripts/runtime_budget.py native     # native zone runtime budgets: ceilings fail, --baseline regressions warn (#1256)
python3 scripts/capture-browser-reference.py docs/reviews/greyhaven-reference/views.json --out artifacts/greyhaven-reference  # browser at the native reference shots' poses (render-engine#74)
uv run --with playwright scripts/review-shots.py     # review gallery of the built web/dist at scripts/review-poses.json's named poses, plus report.json, in artifacts/review/ (#864)
cargo run -p mmorpg-world-studio     # web app for the whole map, Krita and agent workflow (docs/WORLD_STUDIO.md)
cargo run -p mmorpg-world-studio -- capture --tiles     # the same capture from the command line: layered Krita documents, masks and map tiles
cargo run -p mmorpg-world-studio -- import <region>.ora # painted height and biome layers into content/greyhaven/paint/
cargo run -p production-studio -- serve --config crates/production-studio/studio.dev.toml --dev  # content review API and reviewer inbox on 127.0.0.1:8738 with development tokens; build the inbox first: (cd crates/production-studio/frontend && bun install --frozen-lockfile && bun run build) (docs/PRODUCTION_STUDIO.md)
bun scripts/studio-established.ts list|submit --assets 'greyhaven.wild.*' --export <gameplay-geometry.json> --url <studio> --token-file <file>  # shipped assets as established review tasks over asset-tooling's submission flow (#1691, docs/PRODUCTION_STUDIO.md)
uv run --with playwright scripts/smoke-production-studio.py  # Chromium reviews candidates in two projects: stale and concurrent decisions, anchored feedback, restart (#1433)
uv run content/world/authoring/atlas.py check         # provisional continent atlas: build, previews in artifacts/world-atlas/, geographic checks (docs/WORLD_ATLAS.md)
uv run content/world/authoring/atlas.py horizon-export isendale  # a zone's far terrain and sea level for its horizon, presentation only (content/isendale/horizon.json, #2102)
uv run content/greyhaven/authoring/areas.py           # Greyhaven's named areas traced from its geography into content/greyhaven/areas.json (--check, docs/WORLD_ATLAS.md)
uv run content/greyhaven/authoring/region_design.py --zone isendale  # a terrain zone's macro terrain from its design (default greyhaven; --check); areas.py takes the same --zone (docs/WORLD_ATLAS.md, #2082)
uv run content/greyhaven/authoring/geography_fixture.py --out artifacts/geography-fixture/delving-heights  # read-only offline generation fixture of an area: exported twice and compared, protection classes, preview (docs/GENERATION_FIXTURE.md); `--zone isendale --area Tarnwick --margin 4000` for another terrain zone (#2088)
cargo run -p mmorpg-presentation --example export-cathedral-forest -- --zone isendale > content/isendale/dressing/cathedral-forest.json  # a terrain zone's forest cover and waterside as its dressing (default greyhaven, then collision.py); then export-nature-dressing -- --zone isendale > content/isendale/dressing/nature.json (#2102, Atlas 5.1.i2102)
cargo run -p mmorpg-scenery --example export-site-dressing > content/isendale/dressing/sites.json  # what clients draw a zone's built sites from, after a change to content/isendale/sites/ or its practice yard (#2118, docs/ISENDALE.md)
cargo run -p mmorpg-presentation --example export-gameplay-geometry -- --out artifacts/gameplay-geometry --check  # read-only asset-review export: a fully equipped humanoid's collider, hurt box, strike reach/band/slash and clips at sampled ticks plus a prop's collision, exported twice and compared (docs/GAMEPLAY_GEOMETRY_EXPORT.md)
uv run content/greyhaven/authoring/terrain_candidate.py --worldgen ../worldgen --out artifacts/terrain-candidate/delving-heights  # offline terrain candidate for review: worldgen erosion over that fixture, baked twice and compared; MMORPG_TERRAIN_CANDIDATE=<candidate.bin> makes a candidate build; --adopt DIR imports an owner-approved one as content, --check-adopted NAME checks it; `--zone isendale` bakes and checks another terrain zone's (#2088, docs/TERRAIN_CANDIDATE.md)
./scripts/dev-browser-online.sh      # zone host + browser client in online mode
```

A test that reads a fetched bundle panics with the `scripts/fetch-bundles.sh` hint when the bundle is missing, since CI fetches them before the Rust tests; `MMORPG_ALLOW_MISSING_BUNDLES=1` turns that into a printed skip for local runs without bundles (#1158). Never set it in CI.

`bun run build` and `bun run dev` first sync browser dependencies with `bun install --frozen-lockfile`. They and `bun test` compile `mmorpg-wasm` for `wasm32-unknown-unknown` (listed in the stable `rust-toolchain.toml`); the build and dev server also compile `mmorpg-webgpu`, whose build lists the fetched bundles (#1382). `web/scripts/build-wasm.ts` picks a `wasm-bindgen` CLI matching `Cargo.lock`, automatically installing a compatible version under the ignored Cargo target directory when the system CLI is missing or different; it never replaces a system CLI. Generated bindings land in the ignored `web/src/generated/`.

## GPU timing

Several agents in different repositories share the development machine's GPU, and timings taken while another session renders are not comparable (runs swung by up to 60 % on 2026-12-08). Every GPU timing (frame times, route timings, benchmark A/B runs) takes the machine-wide lease that render-engine's `scripts/gpu-timing.sh` takes (moritzbrantner/render-engine#349): wrap the measured command in `flock "$HOME/.cache/gpu-timing.lock" <command>`, after building. Renders, builds and tests take no lease. Before and after, list the GPU's other compute apps (`nvidia-smi --query-compute-apps=pid,process_name --format=csv,noheader`). If any besides the desktop's ran, report the numbers as contaminated. Alternate before and after runs, and quote the fastest of each side with the spread.
