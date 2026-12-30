# Crates

Each crate's `src/lib.rs` header is the full statement of what it owns and must not do (#1914); this table indexes them in one line each. When a crate's ownership changes, update its header and its row together.

| Crate | Role |
| --- | --- |
| `sim-foundation` | Lowest simulation layer shared by every game: fixed-point maths, seeded randomness, tick timing, unit identity, collision geometry and the physics world; no combat, zones or content |
| `sim-movement` | How a character body moves, over `sim-foundation`: run and jump speeds, the walk, cradled support in steep creases, dodge roll, climbing and surface hazards; no combat, zones or content |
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
| `mmorpg-webgpu` | wasm-bindgen adapter: the browser's WebGPU world (#1382, [ADR 0019](adr/0019-browser-webgpu-backend.md)): exports `mmorpg-client`'s presentation on render-engine's browser adapter (`graphics::page`) to `web/`, which loads it only under `?renderer=auto` or `webgpu` and hands it projections, camera and the fetched bundle files; empty on other targets (owns no rules) |
| `mmorpg-world-studio` | Local web app over the capture, paint-import and agent reconciliation workflow (tooling; links no game crate but runs `mmorpg-scenery`'s `export-world-layers` example as a separate program, loopback only; `docs/WORLD_STUDIO.md`) |
| `production-studio` | Game-neutral, hash-bound human review of generated content candidates: projects, tasks, revisions, decisions, comments, integration records and audit over an authenticated HTTP API (tooling; links no game crate and none links it; `docs/PRODUCTION_STUDIO.md`, ADR 0020) |
| `web/` | GitHub Pages single-player tech demo over the WASM local host; no MMO authority |

`mmorpg-core`'s integration tests are four themed binaries, `tests/{combat,world,zone,content}/main.rs` (#1087), and `mmorpg-client`'s two, `tests/{client,presentation}/main.rs` (#1326). Add a new test file as a `mod` of its theme, not as a new top-level `tests/*.rs` binary, and select a former file's tests by module (`cargo test -p mmorpg-core --test zone interest::`, `cargo test -p mmorpg-client --test client connected_world::`). Dev and test builds of `mmorpg-client` read the fetched bundles from `web/public/` at run time instead of embedding them; release-based builds embed them (#1326, `docs/NATIVE_CLIENT.md`).
