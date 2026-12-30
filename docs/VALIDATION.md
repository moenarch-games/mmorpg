# Validation

What CI checks and when, and the rules for formats, budgets and fixtures. What to do yourself before a push is in [AGENTS.md](../AGENTS.md#checks).
## Development and daily integration

Use `develop` for feature branches and PRs. Its required `develop-ready` job checks formatting and
workspace compilation, builds the browser for web or Wasm adapter changes and tests changed
simulation libraries. Every push compiles the combined workspace again. A signed GitHub
`workflow_run` webhook wakes the T3 repair task when a Develop push fails. It verifies the current
tip and logs before opening a repair PR. Check GitHub webhook deliveries and T3 scheduled tasks
if a failure gets no response. Workers need the connected machine and GitHub access.

At 03:00 local time the T3 integration task snapshots develop on `integration/<date>-<short-sha>`
and opens a PR to `main`. Run that task manually for an earlier promotion. The branch prefix
selects full validation on the PR. The main queue checks the combined result under its usual
rules. Keep merge commits for promotions so later snapshots share ancestry with main.
Repair the candidate in isolation and carry fixes back to develop through a PR. Resume an open
promotion before creating another. A failed candidate stays out of main. Pages still publishes
from main. Existing PRs against main retain their original checks.


## What runs where

| Where | What |
| --- | --- |
| Every pull request to main that changes Rust | `cargo fmt`, `cargo check --workspace --locked`, `cargo test --workspace --locked`; GPU tests stay `#[ignore]`d (owner, 2026-10-18). The Rust tests include the native/Pages world parity tests |
| Main pull requests and merge-queue runs that change Rust or browser code | the work contract and the native runtime budgets (Atlas 7.1.i1256) |
| Merge queue, for Rust changes | `cargo clippy --workspace --all-targets --all-features --locked -- -D warnings` (owner, 2026-10-25), then `cargo doc --workspace --no-deps --all-features` with broken intra-doc links denied (owner, 2026-12-14, #1914). Both feed the required `merge-ready` check |
| Pages builds | the browser's `bun test` suite (owner, #896) |
| Promotion PRs, label `full-validation` on main PRs, or the `full_validation` dispatch input | the all-features Rust suite and the asset reproduction checks. No browser acceptance (owner, 2026-11-23, #1130): hosted runners have no GPU, and the suite does not finish on the software renderer |
| Main PR label `browser-evidence` | browser acceptance only. For a result run `scripts/smoke-browser.py` on a machine with a GPU |

Documentation-only PRs skip Rust compilation. Do not add the two labels to ordinary changes. When the queue rejects a pull request on a lint, fix that finding and queue it again.

Not routine for any change: full test suites, scenario matrices, native or browser acceptance, repeated screenshots, asset reproduction, size and performance audits (Atlas 7.1.5). The tests and their assertions stay; do not delete or weaken them.

## Budgets

Add no size or performance budget, baseline, evidence collector or gate on your own initiative. When a task legitimately moves an existing one, update its baseline in the same pull request. There are no file-size budgets.

- **The work contract** (owner, Atlas 7.1.i1055) is the exception: a change that adds or reshapes a hot path of a tick or a frame declares or tightens its operation in `.performance/contract.json`, with deterministic work counters, and allocation counts where they matter, in the same pull request. A declared operation also emits those counters through `scripts/operation-work.py` (a Rust example, or `web/scripts/work-evidence.ts` for browser code, [PRESENTATION_WORKLOADS.md](PRESENTATION_WORKLOADS.md)), so that `coding-tooling performance work --root .` passes.
- **Runtime budgets** (owner, Atlas 7.1.i1256): `.performance/runtime.json` limits the wall-clock time of named scenarios. Crossing a ceiling is an error, or only a warning when main shares it on the same runner (Atlas 7.1.i1686). A regression against main beyond the section's `warnRatio` is a warning. Native scenarios run in CI (`scripts/runtime_budget.py native`, the job `runtime-budgets`). Browser frame times and JS↔WASM crossings need a GPU: `scripts/profile-browser.py --budgets`. A change that moves a scenario on purpose updates its ceiling or baseline.
- Timings never decide correctness.

## Formats and fixtures

No version number is raised by hand ([ADR 0006](adr/0006-merge-safe-format-identities.md), [ADR 0012](adr/0012-derived-protocol-id.md)):

- **The content revision** is a hash of the content, so a content change needs no edit.
- **The protocol ID** is a hash of the wire layout description `fixtures/protocol/layout.txt` and of the byte fixtures, which hold the ID only as a `PP` placeholder. A change to the command, projection, observation or canonical layout re-records them with `MMORPG_UPDATE_FIXTURES=1` (or `scripts/rerecord.sh`), and the next build derives the new ID. The browser reads it through `mmorpg-wasm`. Never edit the ID, and never add a counter for compatibility.
- **A merge conflict** in `layout.txt` or a fixture means that both changes touched the same message: rebase and record again.
- **The canonical layout:** a change also keeps `mmorpg_protocol::PREVIOUS_LAYOUTS` decoding its fixtures in `fixtures/persistence/`, or retires the oldest entry with its fixture, so that persistent worlds upgrade ([ADR 0015](adr/0015-persistent-world-upgrades.md)).

## Reviews

Codex reviews are optional. For real risk in security, server authority, storage, protocol or architecture, the implementing agent may ask for one focused `@codex review` after validation; never for documentation, formatting, Renovate or mechanical dependency changes. A missing, running or outdated review does not block a merge, and a new commit does not call for another. Judge its findings by the impact they show, and resolve or answer the high-priority ones.
