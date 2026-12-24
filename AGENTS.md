# Agent Instructions

Server-authoritative MMORPG foundation that scales by distributing zone ownership, with deterministic physics and a separate client presentation layer.
Rust workspace + native wgpu client + non-authoritative browser demo (`web/`).

## Read first

Read this entire file and `README.md` for every task. Authority, distributed-world invariants, determinism and completion requirements below apply to every scope.

Decision Atlas: `docs/decisions/atlas.md` is the canonical product-intent map. Its semantic leaf entries are only Decisions and Questions. Retrieve relevant entries before making consequential product choices; follow Decisions, and ask the owner one unanswered Question at a time only when it materially affects the task. Preserve answered/superseded entries through linked append-only Decisions rather than rewriting history. New entries take an issue-derived ID (parent ID + `i` + issue number, e.g. `5.9.i415`; `-2`, `-3` for further entries of the same issue under that parent) instead of the next sequential number, so parallel PRs never collide; existing numeric IDs never change.

Use [CONTEXT.md](CONTEXT.md) to locate the existing gameplay capability when starting from a feature name. Before proposing or adding behavior, retrieve its current authoritative implementation, state/data, consumers and relevant tests. Distinguish production paths from experiments, fallbacks and incomplete integration; a failed text search is not evidence that a capability is absent. If discovery is partial, state what was inspected and what remains unknown. When ownership moves, update the applicable task relationships and domain pointers in the same change (AGENT-006, DESIGN-006, REPO-019).

Use the existing `coding-tooling inspect` task lookup (coding-tooling #272) to select declared links and focused commands from `.coding-tooling.json`:

```sh
coding-tooling inspect --target web/src/world/world-view.ts --task-kind presentation --json
coding-tooling inspect --target crates/mmorpg-control-plane/src/lib.rs --json
coding-tooling inspect --target web/src/command-wire.ts --json
coding-tooling inspect --target crates/mmorpg-core/src/melee.rs --target web/src/world/action-lab.ts --json
```

Presentation lookup retains the browser's local-host authority decision and relevant avatar/character documentation; protocol adapters also retain wire compatibility and producer checks. Native gameplay and control-plane scopes retain their architecture/workload/scenario links. Related owners are declared references, not evidence that their validation ran.

Lookup is read-only and does not replace the full completion gate or required native/WASM/browser acceptance below. If lookup is unavailable, partial or the relationship is undeclared, read `docs/ARCHITECTURE.md`, `docs/PROTOCOL.md`, `docs/INTEREST_WORKLOADS.md`, `docs/NATIVE_CLIENT.md`, `docs/SCENARIOS.md` and `docs/adr/`, then use the full workspace commands. Native crate lookup retains the existing root workspace commands because the capability catalog models the Cargo workspace as one component. Scope is a navigation aid, never permission to weaken authority or completion.

## Layout

Each crate's `src/lib.rs` header is the full statement of what it owns and must not do (#1914); this table indexes them in one line each. When a crate's ownership changes, update its header and its row together.

| Crate | Role |
| --- | --- |
| `sim-foundation` | Lowest simulation layer shared by every game: fixed-point maths, seeded randomness, tick timing, unit identity, collision geometry and the physics world; no combat, zones or content |
| `sim-movement` | How a character body moves, over `sim-foundation`: run and jump speeds, the grounded walk/jump step, cradled support in steep creases, dodge roll, climbing and surface hazards; no combat, zones or content |
| `sim-combat` | Combat rules shared by every game, over `sim-foundation`: unit baseline, hit table, swing reach and height band, player classes and resources; no zones, quests or content |
| `sim-fight` | The complete fresh fight rules of one fighter (#1904): the data of `content/fight/`, the capsule skeleton and its motions, what a press does (chain, charge, slots, commitment) and what a striking limb touches; and of one foe (#1916): a creature's skeleton body, its attacks (club motions, the brute's ring, the wolf's lunge) and what they touch, the host's AI deciding when it attacks. The host owns where the body is and what a hit costs. Links no other workspace crate, so it cannot reach `sim-combat`, `sim-movement` or zone code |
| `mmorpg-core` | Deterministic zone-local gameplay and interest/visibility policy, composed over the `sim-*` crates |
| `mmorpg-greyhaven` | Greyhaven's content (#1633): the vale, Redbrand Depths, the Seam Test zones, the combat sandbox's creatures and the world map, the values of the rules core reads process-wide and its ruleset `install()`, and every tuning file's loader and check (`sources`); every consumer imports Greyhaven from here. Links only the simulation, and core uses it only in its integration tests and examples |
| `mmorpg-protocol` | Command/snapshot wire encoding |
| `mmorpg-game-server` | Adapter from a zone simulation into `game-server` |
| `mmorpg-control-plane` | Placement, leases, fencing and handoff metadata, the party and depths run directories, authorized zone routing (in memory or, with `postgres`, stored); logical-zone partition maps are a reference model no host runs yet |
| `mmorpg-characters` | Durable character records under exclusive fenced character leases; storage-backend neutral, WASM-compatible |
| `mmorpg-postgres` | PostgreSQL connections for native hosts: reads `sslmode`, builds the verifying rustls connector and checks schema versions; never in WASM |
| `mmorpg-scenery` | Presentation-only scenery derived from core content (props, roads, water, relief, terrain grid); clients only (native client, `mmorpg-wasm`'s scenery export), never network hosts |
| `mmorpg-presentation` | Shared procedural presentation drawn by both clients: static world (terrain, roads, water, props), units under the earlier combat rules (models, poses, effects, imported-model clip choice, equipment tables), lighting curves and the day clock; renderer-neutral, WASM-compatible, clients only. A fresh fighter's skeleton and combat motions are `sim-fight`'s and are drawn as given, never posed here (ADR 0025, Atlas 5.2.i1914) |
| `mmorpg-client-model` | Client rules both clients share (#543): action bar and cast bar, chat parsing and logs, movement outbox, quest views; pure, no I/O or rendering, clients only (the browser through `mmorpg-wasm`) |
| `mmorpg-client` | Native wgpu/winit client; links `mmorpg-game-server` only because Host World runs a zone host in its process |
| `mmorpg-fight-bot` | The one bot brain of the fresh fighting rules (#1906): reads what the zone shows a player and answers with that player's commands, by a skill and seeded dice; drives the fight lab's fighters and the sandbox's sparring partner (tooling; owns no rules, WASM-compatible; linked only by `mmorpg-scenarios` and `mmorpg-local-host`, never by a rule owner or a network host) |
| `mmorpg-scenarios` | Headless deterministic bot and control-plane scenario runners (tooling; owns no rules) |
| `mmorpg-local-host` | The browser's local single-player zone host over the shared zone simulation, with the review scenarios and Action Lab it drives (owns no rules; never links presentation or the client rules) |
| `mmorpg-wasm` | wasm-bindgen adapter: exports `mmorpg-local-host` and the browser's presentation to `web/` (owns no rules) |
| `mmorpg-character-wasm` | Shared browser bindings for character records and the appearance editor, linked into both Wasm adapters so the WebGPU picker can work before the zone module loads (owns no rules) |
| `mmorpg-webgpu` | wasm-bindgen adapter: the browser's WebGPU world (#1382, [ADR 0019](docs/adr/0019-browser-webgpu-backend.md)): exports `mmorpg-client`'s presentation on render-engine's browser adapter (`graphics::page`) to `web/`, which loads it only under `?renderer=auto` or `webgpu` and hands it projections, camera and the fetched bundle files; empty on other targets (owns no rules) |
| `mmorpg-webgpu-spike` | Evidence only (#1291): exports `mmorpg-client`'s Greyhaven frame-time views on render-engine to a WebGPU page (`web/webgpu-spike/`, `scripts/webgpu-spike.py`); empty on other targets, not part of the shipped browser client |
| `mmorpg-world-studio` | Local web app over the capture, paint-import and agent reconciliation workflow (tooling; links no game crate but runs `mmorpg-scenery`'s `export-world-layers` example as a separate program, loopback only; `docs/WORLD_STUDIO.md`) |
| `production-studio` | Game-neutral, hash-bound human review of generated content candidates: projects, tasks, revisions, decisions, comments, integration records and audit over an authenticated HTTP API (tooling; links no game crate and none links it; `docs/PRODUCTION_STUDIO.md`, ADR 0020) |
| `web/` | GitHub Pages single-player tech demo over the WASM local host; no MMO authority |

`mmorpg-core`'s integration tests are four themed binaries, `tests/{combat,world,zone,content}/main.rs` (#1087), and `mmorpg-client`'s two, `tests/{client,presentation}/main.rs` (#1326). Add a new test file as a `mod` of its theme, not as a new top-level `tests/*.rs` binary, and select a former file's tests by module (`cargo test -p mmorpg-core --test zone interest::`, `cargo test -p mmorpg-client --test client connected_world::`). Dev and test builds of `mmorpg-client` read the fetched bundles from `web/public/` at run time instead of embedding them; release-based builds embed them (#1326, `docs/NATIVE_CLIENT.md`).

## Commands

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
cargo run --release -p mmorpg-scenarios --locked -- party-pve --faults                                         # client-coordinated party PvE vs zone simulation (#1512, docs/reviews/party-pve)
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
uv run --with playwright scripts/webgpu-spike.py     # Greyhaven's native frames through render-engine on WebGPU in Chromium, timed (#1291, evidence; docs/PRESENTATION_WORKLOADS.md)
uv run --with playwright scripts/review-shots.py     # review gallery of the built web/dist at scripts/review-poses.json's named poses, plus report.json, in artifacts/review/ (#864)
cargo run -p mmorpg-world-studio     # web app for the whole map, Krita and agent workflow (docs/WORLD_STUDIO.md)
cargo run -p mmorpg-world-studio -- capture --tiles     # the same capture from the command line: layered Krita documents, masks and map tiles
cargo run -p mmorpg-world-studio -- import <region>.ora # painted height and biome layers into content/greyhaven/paint/
cargo run -p production-studio -- serve --config crates/production-studio/studio.dev.toml --dev  # content review API and reviewer inbox on 127.0.0.1:8738 with development tokens; build the inbox first: (cd crates/production-studio/frontend && bun install --frozen-lockfile && bun run build) (docs/PRODUCTION_STUDIO.md)
bun scripts/studio-established.ts list|submit --assets 'greyhaven.wild.*' --export <gameplay-geometry.json> --url <studio> --token-file <file>  # shipped assets as established review tasks over asset-tooling's submission flow (#1691, docs/PRODUCTION_STUDIO.md)
uv run --with playwright scripts/smoke-production-studio.py  # Chromium reviews candidates in two projects: stale and concurrent decisions, anchored feedback, restart (#1433)
uv run content/world/authoring/atlas.py check         # provisional continent atlas: build, previews in artifacts/world-atlas/, geographic checks (docs/WORLD_ATLAS.md)
uv run content/greyhaven/authoring/areas.py           # Greyhaven's named areas traced from its geography into content/greyhaven/areas.json (--check, docs/WORLD_ATLAS.md)
uv run content/greyhaven/authoring/geography_fixture.py --out artifacts/geography-fixture/delving-heights  # read-only offline generation fixture of an area: exported twice and compared, protection classes, preview (docs/GENERATION_FIXTURE.md)
cargo run -p mmorpg-presentation --example export-gameplay-geometry -- --out artifacts/gameplay-geometry --check  # read-only asset-review export: a fully equipped humanoid's collider, hurt box, strike reach/band/slash and clips at sampled ticks plus a prop's collision, exported twice and compared (docs/GAMEPLAY_GEOMETRY_EXPORT.md)
uv run content/greyhaven/authoring/terrain_candidate.py --worldgen ../worldgen --out artifacts/terrain-candidate/delving-heights  # offline terrain candidate for review: worldgen erosion over that fixture, baked twice and compared; MMORPG_TERRAIN_CANDIDATE=<candidate.bin> makes a candidate build; --adopt DIR imports an owner-approved one as content, --check-adopted NAME checks it (docs/TERRAIN_CANDIDATE.md)
./scripts/dev-browser-online.sh      # zone host + browser client in online mode
```

A test that reads a fetched bundle panics with the `scripts/fetch-bundles.sh` hint when the bundle is missing, since CI fetches them before the Rust tests; `MMORPG_ALLOW_MISSING_BUNDLES=1` turns that into a printed skip for local runs without bundles (#1158). Never set it in CI.

`bun run build` and `bun run dev` first sync browser dependencies with `bun install --frozen-lockfile`. They and `bun test` compile `mmorpg-wasm` for `wasm32-unknown-unknown` (listed in the stable `rust-toolchain.toml`); the build and dev server also compile `mmorpg-webgpu`, whose build lists the fetched bundles (#1382). `web/scripts/build-wasm.ts` picks a `wasm-bindgen` CLI matching `Cargo.lock`, automatically installing a compatible version under the ignored Cargo target directory when the system CLI is missing or different; it never replaces a system CLI. Generated bindings land in the ignored `web/src/generated/`.

## Authority

- Run simulation locally wherever possible and predict shared gameplay where practical. The single fenced zone writer still owns outcomes that affect other players, persistent progress or the shared world, including PvE rewards. Delegate expensive computation only when correctness can be preserved and benefits measured (Atlas 1.1.i1516).

- `mmorpg-core` owns deterministic zone-local gameplay and interest/visibility policy.
- Physics Engine (`physics-engine`, through `sim-foundation/src/physics.rs`, Atlas 2.1.i330 and 2.1.i1134) is the default collision/character backend in production and WASM, including immutable authored triangle meshes and fixed convex rock hulls. Physics Engine also owns free-rotating debris and upright movable-prop contacts against those authored shapes, through isolated retained static response worlds with canonical pieces transferred in and out each tick. Rapier (`rapier3d`) and backend selectors compile only under the non-default `physics-ab` diagnostic feature; production has no fallback. Never silently approximate authored collision with bounding boxes. `mmorpg-core` retains movement intent, gravity/jumps and all gameplay outcomes; authoritative f32 positions and velocities are rounded only for gameplay/network views. Preserve deterministic replay and use the non-default `physics-ab` feature only for A/B diagnostics, not for enabling the engine.
- `game-server` owns reusable transport/session/tick/reconnect/replay/recovery behavior. Keep MMO adapters thin.
- `mmorpg-control-plane` owns placement, leases, fencing and handoff metadata, and the depths run directory with the instance flow both zone hosts call (`instance`: threshold answers, run binding, run reports). It must not mutate zone gameplay state.
- `mmorpg-scenery` owns presentation scenery and relief derived from core colliders. Network hosts and the browser's local zone host (`mmorpg-local-host`) never link it, and it never feeds back into gameplay. `mmorpg-game-server/tests/dependency_boundary.rs` asserts each documented crate boundary over the resolved `cargo metadata` graph.
- Use mature external rendering and asset-import providers until internal tools demonstrate equivalent capability on the game’s actual acceptance scenarios. Existing working `3d-lab` mesh/camera contracts may remain, but missing internal capabilities must not automatically become prerequisites for playable-game fixes. Compare correctness, visual quality and resource use before adopting or expanding an internal provider. Keep one implementation owner per capability; do not grow a competing generic engine/parser here.
- Input, settings, asset authoring/provenance and social systems retain their `input-bindings`, `settings`, `asset-tooling` and `social-service` boundaries. A declared internal ownership map is not proof of runtime adoption or capability.

## Distributed-world invariants

- A zone has exactly one active writer for a lease epoch.
- Never use eventual agreement as permission for two zone hosts to simulate the same authoritative zone.
- Every ownership-changing operation is fenced by the expected zone epoch.
- Cross-zone handoff is idempotent and identified independently from connection/session identity.
- Source authority is not retired until the destination has accepted the handoff.
- Do not distribute one physics step across machines. Partition the world at explicit authority boundaries.

## Determinism

- Stable IDs and ordered collections are preferred inside authoritative code.
- Commands with stale or duplicate sequence numbers fail closed.
- Canonical snapshots remain suitable for replay/recovery even when clients receive player-scoped projections.
- MMORPG production crash recovery need not reproduce the exact pre-crash ticks (Atlas 3.3.i1548-3, ADR 0023): it restores the last snapshot and applies the durable outcomes logged since, idempotently, without losing or duplicating an acknowledged one. Deterministic simulation and reproducible tests and diagnostics stay requirements, and `game-server` keeps its reusable replay for consumers that need exact recovery.
- Performance changes need deterministic workload evidence; do not gate correctness on wall-clock timings. Wall-clock runtime gates performance only, through the named scenarios of `.performance/runtime.json` (Atlas 7.1.i1256).

## Architecture

- Prefer lightweight CQRS/CQS at service boundaries. Event sourcing is optional and requires concrete justification.
- Keep durable persistence outside the simulation hot loop.
- Do not pick a cloud/provider-specific scheduler, database or service mesh until the contract that needs it exists.
- The owner's reusable foundations and Battle Royale are followed by branch, not exact revision (owner decision, Atlas 7.2.i1126): Cargo `branch = "main"`; GitHub npm packages by the branch they are published on (`dist/<package>`, settings' `browser-dist`, otherwise `main`). No exact version pins and no duplicate revisions of a sibling. `Cargo.lock` and `bun.lock` stay committed and builds stay `--locked` / `--frozen-lockfile`; update with `cargo update -p <crate>` or `bun update <package>`, check compatibility, and review any fixture, scenario or workload movement in the same PR.

## Direction

- Infrastructure is demand-driven (Atlas 7.2.i1157): prioritise playable multiplayer, durable character progress and reliable hosting, and take up distributed-foundation work when gameplay or multiplayer acceptance exposes a limit. Gameplay slices are welcome but must not break the ownership, fencing, handoff or determinism contracts above.

## Execution scope

These rules govern task scope and verification effort. The owner’s happy-path policy below controls validation frequency; Authority, distributed-world invariants and Determinism remain product requirements.

- **One task = one branch = one PR.** A task is one GitHub issue, typically a plan step of a tracking issue or an explicitly specified core or presentation half of one. Deliver the task's complete declared scope on one branch, including the core rules, protocol, server integration, presentations, scenarios and docs it requires, in small commits (GIT-007). Do not split a task into new issues or follow-up PRs on your own; if it cannot land as one PR, stop and propose the split on the issue instead of creating it.
- **Stay inside the task.** Do not start foundation, tooling, CI, pin-refresh, maintenance or budget work unless the task cannot be completed without it (DEP-003). Note unrelated findings as a TODO (REPO-010) or one line in the PR description; do not open issues for them.
- **No new ratchets unless the task asks for one.** Do not add size/performance budgets, baselines, evidence collectors or gates on your own initiative. Existing ratchets stay; when a task legitimately moves one, update its baseline in the same PR. **Exception (owner decision, Atlas 7.1.i1055):** a change that adds or reshapes a per-tick or per-frame hot path declares or tightens its operation in `.performance/contract.json`, with deterministic work counters (and allocation counts where they matter), in the same PR. A declared operation also emits those counters as evidence through `scripts/operation-work.py` (a Rust example, or for browser code `web/scripts/work-evidence.ts`, `docs/PRESENTATION_WORKLOADS.md`), so `coding-tooling performance work --root .` passes. **Runtime budgets (owner decision, Atlas 7.1.i1256):** the work contract runs on every PR and merge-queue run that changes Rust or browser code, and `.performance/runtime.json` budgets the wall-clock runtime of named scenarios beside it: an absolute ceiling crossed is an error (only a warning when main measured on the same runner shares it, Atlas 7.1.i1686), a regression against main's baseline beyond the section's `warnRatio` only a warning. Native zone scenarios run in CI (`scripts/runtime_budget.py native`, the `runtime-budgets` job); browser frame times and per-frame JS↔WASM crossings need a GPU and run through `scripts/profile-browser.py --budgets` (`docs/PRESENTATION_WORKLOADS.md`). A change that moves a budgeted scenario on purpose updates its ceiling or baseline in the same PR. Timings never decide correctness, and there are no file-size budgets.
- **No hand-bumped version numbers** ([ADR 0006](docs/adr/0006-merge-safe-format-identities.md), [ADR 0012](docs/adr/0012-derived-protocol-id.md)). The content revision is a hash of the content, so content changes need no edit. The protocol ID is a hash of the wire layout description `fixtures/protocol/layout.txt` and of the byte fixtures, which hold the ID only as a `PP` placeholder. A change to the command, projection, observation or canonical layout re-records them with `MMORPG_UPDATE_FIXTURES=1` (or `scripts/rerecord.sh`), and the next build derives the new ID. The browser reads the ID through `mmorpg-wasm`. Never edit the ID by hand or add a counter for compatibility. A merge conflict in `layout.txt` or a fixture means both changes touched the same message: rebase and re-record. A change to the canonical layout also keeps `mmorpg_protocol::PREVIOUS_LAYOUTS` decoding its fixtures in `fixtures/persistence/`, or retires the oldest entry with its fixture, so persistent worlds upgrade ([ADR 0015](docs/adr/0015-persistent-world-upgrades.md)).
- **Happy-path development is the default (owner decision, Atlas 7.1.5).** Implement the requested user-visible outcome and make one inexpensive relevant check that is not a test suite. A successful existing build or direct happy-path run can be sufficient; do not manufacture an acceptance project, independent worker handoff, exhaustive edge-case matrix, paired image gallery, benchmark or upstream prerequisite for routine work. Stop checking once the requested path works.
- **Escalate only for a serious observed breakage or an explicit owner request.** A crash, inability to start/use the requested path, data corruption, authority/security failure or comparable actual failure can justify targeted diagnosis. A speculative concern, unrelated test failure, cosmetic difference or flaky fixture does not authorize widening the task. Fix the evidenced cause with the smallest relevant check, then return to delivery; do not turn diagnosis into repeated full-suite runs.
- **Local tests and lints depend on load and urgency (owner decision 2026-12-24, replaces the local lint rule of 2026-11-14).** Before pushing a Rust change, run `cargo fmt --all` and make sure the crates you touched compile (`cargo check -p <crate>`). On a busy machine (1-minute load at or above the core count) leave Clippy and tests to CI; with room, running them for the crates you touched is fine (`-p <crate>`, never `--workspace`). When it is urgent, run the one test that answers the question, whatever the load. PR CI runs the tests and the merge queue runs Clippy; when the queue rejects a PR on a lint, fix that finding and queue it again. Reproducing a CI failure and GPU tests are always fine.
- **Expensive checks are opt-in, locally and in CI.** Full workspace/all-target/all-feature test suites, scenario matrices, native/browser acceptance, repeated screenshots, asset reproduction and size/performance audits are not routine prerequisites. Existing tests and assertions remain available; do not delete or weaken them. For Rust-related changes, normal CI uses format, `cargo check --workspace --locked` and `cargo test --workspace --locked` (GPU tests stay `#[ignore]`d; owner decision 2026-10-18). Clippy is not part of PR CI but is **enforced at merge time**: the merge queue runs `cargo clippy --workspace --all-targets --all-features --locked -- -D warnings` beside the tests for Rust changes, and it feeds the required `merge-ready` check (owner decision 2026-10-25); the same job then runs `cargo doc --workspace --no-deps --all-features` with broken intra-doc links denied, so a doc comment links only items that exist (owner decision 2026-12-14, #1914); documentation/workflow-only edits skip Rust compilation and its cache restore; Pages builds remain available for preview/publication and run the browser `bun test` suite, and the Rust tests include the native/Pages world parity tests, so neither rots on `main` (owner request #896). Select `full-validation` on a PR or the `full_validation` workflow-dispatch input to run comprehensive validation: the all-features Rust suite and the asset reproduction checks (the work-complexity contract and the native runtime budgets run on every Rust or browser change, #1256). It does not run browser acceptance (owner decision 2026-11-23, #1130): hosted runners have no GPU and the suite does not finish on the software renderer. `browser-evidence` explicitly selects browser acceptance only; run `scripts/smoke-browser.py` on a machine with a GPU for a result. Do not add these labels automatically for ordinary changes. Do not duplicate CI locally or repeat a completed check without a concrete reason.
- **This owner policy overrides older verification mandates.** It supersedes conflicting instructions in shared conventions, skills, old issue handoffs and acceptance documents, including mandatory tests-first/independent acceptance for every behavioral change and the earlier all-target/all-feature pre-push requirement. Keep honest reports of what ran, failures and untested scope; satisfy configured branch protection without claiming an unrun check passed.
- **Codex reviews are optional and risk-targeted.** Do not assume automatic PR review or request one for documentation, formatting, Renovate, or mechanical dependency changes. For substantive security, server-authority, storage, protocol, or architecture risk, the implementation agent may request one focused `@codex review` after validation. Missing, running, or stale review is not a merge gate; triage any actual findings by demonstrated impact, and resolve or explicitly answer high-priority findings. A new commit or ordinary fix alone never demands another review.
- **Decide and continue.** When a task leaves a design choice open, pick the simplest option consistent with this file, record it in the PR description (or an ADR when consequential, REPO-020) and keep going.
- **Short PR descriptions.** Cover only what changed, format/compatibility changes, one line naming the gate steps that ran, and anything not verified (REPO-017). Leave detailed evidence to CI and the tests.

## Shared conventions

- **BUN-001 owner exception (2026-11-02):** The browser accepts the latest compatible Bun runtime instead of declaring an exact `packageManager` version in `web/package.json`. The committed Bun lockfile remains frozen during normal builds. Stable Rust is selected through `rust-toolchain.toml`; wasm-bindgen CLI compatibility is resolved from `Cargo.lock`, not through a hardcoded global installation.

General engineering rules (git and merging, commits, testing, ADRs, docs, dependencies, Rust style, …) come from the current `coding-agent-conventions` source; `conventions.json` selects the modules and no copy is kept here. List the rules with `coding-tooling conventions resolve` and read the ones that cover your change before implementing. Rules below are repository-specific additions or exceptions.

## Shared foundations

- Shared foundations (`game-server`, `3d-lab`, …) are checked out beside this repo. Fix defects there, merge them to its `main`, then update this repository's lockfile to it (`cargo update -p <crate>` / `bun update <package>`, DEP-003). For rendering/asset-import gaps, apply the owner’s external-provider adoption rule above before starting upstream work; extending an unproven internal tool is not the default way to unblock the game.

## Done means

- Deliver the requested behavior and report the one focused check used to confirm it, plus any known remaining problem.
- Do not make unrelated findings or comprehensive verification a delivery prerequisite. Apply the happy-path policy above instead of older blanket full-suite requirements.
- Keep documentation and any directly affected protocol/scenario examples consistent with the change. Authoritative gameplay, fencing, determinism and core WASM portability remain requirements, without automatically running every available suite for every task.

## Pull-request integration

Follow the current shared `coding-agent-conventions` rule `GIT-006` for approved PR integration, including explicit merge-queue submission when ready. Preserve this repository's review, validation, dependency, and owner-approval requirements.

## GPU timing on the shared machine

Several agents in different repositories share the development machine's GPU, and timings taken while another session renders are not comparable (runs swung by up to 60 % on 2026-12-08). Every GPU timing (frame times, route timings, benchmark A/B runs) takes the machine-wide lease that render-engine's `scripts/gpu-timing.sh` takes (moritzbrantner/render-engine#349): wrap the measured command in `flock "$HOME/.cache/gpu-timing.lock" <command>`, after building. Renders, builds and tests take no lease. Before and after, list the GPU's other compute apps (`nvidia-smi --query-compute-apps=pid,process_name --format=csv,noheader`). If any besides the desktop's ran, report the numbers as contaminated. Alternate before and after runs, and quote the fastest of each side with the spread.
