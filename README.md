# mmorpg

Server-authoritative MMORPG foundation that scales by distributing **zone ownership**, with deterministic physics and a separate client presentation layer.

## Current state

- **Playable:** the Greyhaven Vale starter zone with classes, abilities, creatures, quests, loot, vendors, chat and durable characters, played through the native wgpu client against a zone host, or through the GitHub Pages browser demo, which runs the same Rust zone simulation in the page as a local single-player host ([ADR 0002](docs/adr/0002-browser-embeds-zone-simulation.md)).
- **Development and LAN hosting:** a standalone zone host, the native client's **Host World** (a local host with invitations for native guests), browser online mode over WebTransport, and two PostgreSQL-backed host modes: crash-durable zone persistence and trusted-LAN cross-zone handoff. The two PostgreSQL modes cannot be combined in one host today. One invite-only persistent Greyhaven world [deploys on one Linux server](docs/DEPLOYMENT.md) with Docker Compose and an operator script.
- **Not production:** account authentication (standard OpenID Connect, [ADR 0017](docs/adr/0017-account-authentication.md)) runs on the PostgreSQL durable host with native and direct-browser sign-in. A live hosted registration and deployment are pending; authorized zone routing over statically placed durable hosts ([ADR 0018](docs/adr/0018-authorized-global-zone-routing.md)) is tested locally but no fleet is deployed, and there is no production deployment acceptance. The control plane's lease, fencing and handoff rules are tested contracts, not a deployed distributed fleet.
- **Priorities:** infrastructure is demand-driven (Atlas 7.2.i1157). Playable multiplayer, durable character progress and reliable hosting come first; the distributed foundation stays a goal and is extended when gameplay or multiplayer acceptance meets one of its limits. See the [roadmap](ROADMAP.md#priorities).

The [architecture capability map](docs/ARCHITECTURE.md#scope-and-current-state) lists what is implemented and what remains. Product intent and decision history live in the [Decision Atlas](docs/decisions/atlas.md); open work is in the [roadmap](ROADMAP.md).

## Authority map

| Concern | Authority |
| --- | --- |
| Zone-local gameplay rules and interest policy | `mmorpg-core` (over `sim-foundation`, `sim-movement`, `sim-combat`) |
| Collision and physical movement | Physics Engine (`physics-engine`); Rapier only as the optional `physics-ab` A/B oracle ([physics backends](docs/PHYSICS_AB.md)) |
| Command/snapshot wire encoding | `mmorpg-protocol` |
| Session ticks, reconnects, replay/recovery, WebTransport | `game-server` |
| Zone placement, lease fencing, handoff metadata, party and instance directories | `mmorpg-control-plane` |
| Durable character records and exclusive character leases | `mmorpg-characters` (file entries, browser `localStorage`, optional PostgreSQL) |
| Adapter from a zone simulation into `game-server`; host modes | `mmorpg-game-server` |
| Presentation scenery and shared client presentation (clients only) | `mmorpg-scenery`, `mmorpg-presentation`, `mmorpg-client-model` |
| Native graphics | `mmorpg-client`: wgpu/winit with `render-engine` and `3d-lab` geometry/camera |
| Browser graphics | `3d-lab`'s Three.js renderer adapter on WebGL 2; opt-in, Greyhaven on WebGPU through `mmorpg-webgpu` and `render-engine` ([ADR 0019](docs/adr/0019-browser-webgpu-backend.md)) |
| Browser zone host (single-player demo) | `mmorpg-local-host`, exported by `mmorpg-wasm` (a thin wasm-bindgen adapter); owns no rules |
| Runtime input semantics | `input-bindings` (both clients) |
| User-facing settings | `settings` (both clients) |
| Asset normalization and provenance | `asset-tooling`: the bundles both clients build from, and the saved authoring packages |
| Social systems | `social-service` where its existing authority fits |
| Runtime/performance evidence | `runtime-profiler` integration, without moving gameplay truth |

The repository composes those foundations and does not grow substitutes for them. The foundations and Battle Royale are followed at their `main` branch, not pinned to a revision (Atlas 7.2.i1126); `Cargo.lock` and `web/bun.lock` record the commit a build uses. See [ownership and dependency direction](docs/ARCHITECTURE.md#ownership-and-dependency-direction) and the [rendering and asset adoption record](docs/ARCHITECTURE.md#rendering-and-asset-provider-adoption).

## Build

[`mise.toml`](mise.toml) lists the tools (Bun, Python with uv, cargo-nextest, gh, jq, ripgrep); Rust comes from rustup through `rust-toolchain.toml`, including the `wasm32-unknown-unknown` target.

```sh
mise install && mise run setup   # tools, Rust toolchain, Playwright, asset bundles
scripts/fetch-bundles.sh         # the asset-tooling bundles both clients build from; run before any client build
```

The routine checks:

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo test --workspace --locked
cargo build -p mmorpg-core -p mmorpg-protocol -p mmorpg-wasm --target wasm32-unknown-unknown --locked
(cd web && bun install --frozen-lockfile && bun test && bun run build)
```

Tests that read a fetched bundle fail with the `scripts/fetch-bundles.sh` hint when it is missing, as CI fetches them first; set `MMORPG_ALLOW_MISSING_BUNDLES=1` to skip those tests locally instead (#1158).

[AGENTS.md](AGENTS.md#commands) lists every command, including scenarios, fixtures, smoke tests and profiling.

## Run the native client

```sh
./scripts/dev-native.sh                  # local zone host + client, rebuilt on every source edit
./scripts/run-native.sh                  # optimised standalone game in dist/mmorpg-native; Host World starts its own host
python3 scripts/smoke-native.py --window # offscreen host + client + GPU frame check, then a short window
```

Setup, controls, Host World, LAN play and the native limits are in [the native client guide](docs/NATIVE_CLIENT.md); camera and aiming rules are in [controls](docs/CONTROLS.md).

## Run the browser client

```sh
(cd web && bun run dev)              # local single-player page on the WASM zone host
./scripts/dev-browser-online.sh      # zone host + page; browser tabs join one real zone over WebTransport
```

The browser walkthrough, online mode and LAN play are in [the browser client guide](docs/BROWSER_CLIENT.md).

## Run a zone host

```sh
MMORPG_CERT_PEM=cert.pem MMORPG_KEY_PEM=key.pem \
  cargo run --locked -p mmorpg-game-server --bin mmorpg-zone-host
```

[Zone host modes](docs/NATIVE_CLIENT.md#zone-host-modes) explains the configuration, the status endpoints and which modes acquire control-plane leases.

## Documentation

- Audit snapshot: [capability inventory and combat integration findings](docs/reviews/capability-inventory/README.md) (#1217; dated review, not an implementation specification).

- Architecture and contracts: [architecture](docs/ARCHITECTURE.md), [protocol](docs/PROTOCOL.md), [zone lifecycle](docs/ZONE_LIFECYCLE.md), [ADRs](docs/adr/), [physics backends](docs/PHYSICS_AB.md), [static collision](docs/STATIC_COLLISION.md).
- Gameplay: [Greyhaven Vale starter zone](docs/STARTER_ZONE.md), [progression](docs/PROGRESSION.md), [inventory](docs/INVENTORY.md), [loot](docs/LOOT.md), [PvP combat](docs/PVP_COMBAT.md), [Battle Royale](docs/BATTLE_ROYALE.md), [ephemeral characters](docs/EPHEMERAL_CHARACTERS.md), [save and load](docs/SAVE_LOAD.md).
- Evidence: [scenarios](docs/SCENARIOS.md), [playtest diagnostics](docs/DIAGNOSTICS.md), [interest](docs/INTEREST_WORKLOADS.md), [combat](docs/COMBAT_WORKLOADS.md) and [presentation](docs/PRESENTATION_WORKLOADS.md) workloads.
- World authoring: [World Studio](docs/WORLD_STUDIO.md), [geography fixture for offline generation](docs/GENERATION_FIXTURE.md), [terrain candidates and adopted refinements](docs/TERRAIN_CANDIDATE.md), [Blender layout](docs/WORLD_LAYOUT_EDITOR.md), [continent atlas](docs/WORLD_ATLAS.md), [relief](docs/RELIEF_AUTHORING.md), [scatter](docs/SCATTER_AUTHORING.md), [terrain patches](docs/TERRAIN_PATCHES.md), [walk-in buildings](docs/WALK_IN_BUILDINGS.md).
- Assets: [Production Studio review service](docs/PRODUCTION_STUDIO.md), [avatars](docs/AVATAR_ASSETS.md), [Ranger](docs/RANGER_ASSETS.md), [Warden ability art](docs/WARDEN_ABILITY_ART.md).

## License

The source code is licensed under the [MIT license](LICENSE), `Copyright (c) 2026 Moritz Brantner`. The MIT license covers code only (Atlas 6.3.i1140):

- **Original artwork** (models, textures, animations, icons and other game art made for this project) is all rights reserved and is not licensed for reuse.
- **Third-party assets** keep their own licenses and notices, as recorded in their asset-tooling provenance (for example CC0 sources). Check that provenance before relying on the license of an individual asset.
