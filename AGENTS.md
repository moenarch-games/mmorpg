# Agent Instructions

Server-authoritative MMORPG foundation that scales by distributing zone ownership, with deterministic physics and a separate client presentation layer: a Rust workspace, a native wgpu client and a browser demo without authority (`web/`).

This file holds what applies to every task. Read the documents it links when your task touches them.

## Find your way

| You need | Look at |
| --- | --- |
| where a gameplay feature lives | [CONTEXT.md](CONTEXT.md), from the feature's name |
| what a crate owns and must not do | [docs/CRATES.md](docs/CRATES.md), one line each; the full statement is the header of its `src/lib.rs` |
| what the owner wants | [docs/decisions/atlas.md](docs/decisions/atlas.md) |
| a command | [docs/COMMANDS.md](docs/COMMANDS.md) |
| what CI checks; budgets, fixtures, protocol and content versions | [docs/VALIDATION.md](docs/VALIDATION.md) |
| the documents and focused commands for a file | `coding-tooling inspect --target <file> --json`, with `--task-kind presentation` for drawing. What it does not know is in `docs/ARCHITECTURE.md`, `docs/PROTOCOL.md` and `docs/adr/` |
| general engineering rules | `coding-tooling conventions resolve`, and read those that cover the change; `conventions.json` selects them |

- Before you add behaviour, find the implementation that exists, who uses it and its tests. Tell production paths from experiments and fallbacks. A text search that finds nothing does not prove that a capability is missing.
- **The Atlas** holds Decisions and Questions. Follow the Decisions, and ask the owner an open Question only when the task depends on it, one at a time. Never rewrite an answered entry: add a Decision that links to it. A new entry's ID is its parent's plus `i` and the issue number (`5.9.i415`, then `5.9.i415-2`), so that parallel pull requests do not collide.
- When a crate's ownership changes, update its header, its row in `docs/CRATES.md` and the pointers in `CONTEXT.md` in the same change.

## Authority

- The one fenced writer of a zone owns every outcome that affects other players, persistent progress or the shared world, PvE rewards included. Simulate locally and predict shared gameplay where that is practical. Delegate expensive computation only when it stays correct and the gain is measured (Atlas 1.1.i1516).
- `mmorpg-core` owns deterministic zone-local gameplay and interest/visibility policy: movement intent, gravity, jumps and all outcomes.
- `physics-engine`, through `sim-foundation/src/physics.rs`, is the only collision and character backend in production and WASM (Atlas 2.1.i330, 2.1.i1134). It also owns free debris and movable props. Rapier compiles only under the diagnostic feature `physics-ab`. Never approximate authored collision with bounding boxes. Positions and velocities are rounded only for gameplay and network views.
- `game-server` owns transport, sessions, ticks, reconnects, replay and recovery. Keep the MMO adapters thin.
- `mmorpg-control-plane` owns placement, leases, fencing, handoff metadata and the depths run directory. It never changes a zone's gameplay state.
- `mmorpg-scenery` derives scenery from core's colliders and never feeds back into gameplay. Network hosts and `mmorpg-local-host` never link it. `mmorpg-game-server/tests/dependency_boundary.rs` checks the crate boundaries.
- Input, settings, asset authoring and social systems belong to `input-bindings`, `settings`, `asset-tooling` and `social-service`.
- Rendering and asset import use mature external providers until an internal tool matches them in this game's own scenarios. A gap in an internal tool is no reason to hold back a fix. One owner per capability: grow no second engine or parser here.

### A distributed world

- A zone has exactly one active writer for a lease epoch. Eventual agreement never permits two hosts to simulate the same authoritative zone.
- Every operation that changes ownership is fenced by the expected zone epoch.
- A handoff between zones is idempotent and identified independently of connection and session. The source keeps its authority until the destination has accepted.
- Never spread one physics step over machines. Divide the world at explicit authority boundaries.

### Determinism

- Authoritative code uses stable IDs and ordered collections. Commands with stale or repeated sequence numbers fail closed.
- Canonical snapshots stay fit for replay and recovery, also where clients get projections for one player.
- Recovery after a crash restores the last snapshot and applies the outcomes logged since, idempotently, without losing or repeating an acknowledged one. It need not repeat the exact ticks (Atlas 3.3.i1548-3, ADR 0023).
- A performance change needs deterministic evidence of its work. Wall-clock time never decides correctness.

## Architecture

- Lightweight CQRS/CQS at service boundaries. Event sourcing needs a concrete reason. Durable persistence stays out of the simulation's hot loop.
- Choose no cloud scheduler, database or service mesh before the contract that needs it exists.
- Infrastructure follows demand (Atlas 7.2.i1157): playable multiplayer, durable progress and reliable hosting come first.
- The owner's foundations are followed by branch, not by revision (Atlas 7.2.i1126): Cargo `branch = "main"`, npm packages by the branch they are published on. Lockfiles are committed and builds stay `--locked`. Fix a defect of a foundation in its own repository, merge it there, then `cargo update -p <crate>` or `bun update <package>` here, and review the fixtures that move.
- The browser takes the latest compatible Bun: `web/package.json` names no `packageManager` version (owner's exception to BUN-001, 2026-11-02).

## Scope of a task

- One task, one branch, one pull request. A task is a GitHub issue, or the half of one that it names. Deliver all of it: rules, protocol, server, both presentations, scenarios and docs. If it cannot land as one, propose the split on the issue and stop.
- Stay inside the task. No foundation, tooling, CI, maintenance or budget work unless the task cannot be done without it. Put an unrelated finding into the pull request in one line, or in a TODO; open no issue for it.
- Where a design choice is open, take the simplest option that fits this file, say so in the pull request, or in an ADR when it is hard to reverse, and go on.

## Checks

The aim is the requested behaviour, working (Atlas 7.1.5). These rules win over stricter ones in shared conventions, skills and old issues.

1. Run `scripts/fetch-bundles.sh` once before you build a client.
2. Before a push: `cargo fmt --all`, and `cargo check -p <crate>` for the crates you touched. For the browser, `(cd web && bun run build)`.
3. Make one inexpensive check that the requested thing works. Then stop.
4. A failing test, or the one you are working on, runs by name: `cargo test -p mmorpg-core --test zone interest::`. New tests go as a `mod` into a themed binary (`tests/{combat,world,zone,content}` in core, `tests/{client,presentation}` in the client), not into a new file at the top of `tests/`.
5. Development PRs run the fast checks in [docs/VALIDATION.md](docs/VALIDATION.md). The nightly integration PR runs full validation before the main queue.

Look further only when something is really broken: a crash, a path that cannot be used, corrupted data, a breach of authority. Fix that cause with the smallest check that shows it. A flaky fixture, a cosmetic difference or a speculative worry does not widen the task.

Changed a wire or canonical layout, a hot path or a budgeted scenario? [docs/VALIDATION.md](docs/VALIDATION.md) says what goes with it.

## Pull requests

- Short: what changed, changes of format or compatibility, what you checked, what you did not. Never claim a check that did not run.
- Start from the latest `origin/develop` and target `develop` with auto-merge under GIT-006. Only promotion PRs go through the `main` merge queue.
- GPU timings follow [docs/COMMANDS.md](docs/COMMANDS.md#gpu-timing).
