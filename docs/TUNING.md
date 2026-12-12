# Tuning loop

Greyhaven's tuning lives in readable files under `content/greyhaven/`, the class kits under `content/abilities/`,
and the game compiles them in with `include_str!`, so WASM, network hosts and replays see the same content without
file I/O. The tuning loop (#1591) lets a designer edit one of them and see the change in seconds, in local
development only.

## The files

The tuning loaders read these files (`mmorpg_core::content_sources::files()`), under `content/greyhaven/` unless
the path starts at `content/`:

| Files | Schema | Loader |
| --- | --- | --- |
| `creatures/<family>.json` | `creatures` | `greyhaven_vale/units.rs` |
| `items/<category>.json` | `items` | `greyhaven_vale/items.rs` |
| `vendors/<vendor>.json` | `vendor` | `greyhaven_vale/economy.rs` |
| `loot/<family>.json` | `loot` | `greyhaven_vale/economy.rs` |
| `spawns/<area>.json` | `spawns` | `greyhaven_vale/spawns.rs` |
| `practice-yard.json` | `practice-yard` | `greyhaven_vale/practice_yard.rs` |
| `combat.json` | `combat` | `greyhaven_vale/combat_tuning.rs` |
| `incidents/<incident>.json` | `incident-<incident>` | `content/incidents.rs` |
| `waystones.json` | `waystones` | `greyhaven_vale/waystones.rs` |
| `items/finds.json` | `item-finds` | `greyhaven_vale/finds.rs` |
| `region.json` | `region` | `greyhaven_vale/region.rs` |
| `quests/<chain>.json` | `quests` | `greyhaven_vale/quests.rs` |
| `archetypes.json` | `archetypes` | `greyhaven_vale/settlement_model.rs` |
| `settlements/<settlement>.json` | `settlement` | `greyhaven_vale/settlement_model.rs` |
| `content/abilities/<class>.json`, `abilities/creatures.json` | `abilities` | `ability/catalog.rs` |
| `content/feel/movement.json` | `movement-feel` | `content/feel.rs` |
| `content/feel/combat.json` | `combat-feel` | `content/combat_feel.rs` |
| `content/fight/moves.json` | `abilities` | `ability/catalog.rs` |
| `content/fight/tuning.json` | `fight-tuning` | `content/fight.rs` over `sim-fight` |
| `content/fight/motions.json` | `fight-motions` | `content/fight.rs` over `sim-fight` |
| `content/fight/weapons/<weapon>.json` | `fight-weapon` | `content/fight.rs` over `sim-fight` |
| `content/fight/classes/<class>.json` | `fight-class` | `content/fight.rs` over `sim-fight` |

### Movement feel (#1763)

`content/feel/movement.json` holds the walk's start and stop ramps, the backpedal and strafe speeds, the
air control, the jump buffer and coyote windows, the dodge roll's invulnerable and cancel windows, the drawn
body's turn and the shoulder camera's follow, in milliseconds rounded to whole ticks. The walk, jump and roll
values are authoritative and part of the content revision; the turn and camera are presentation only. Greyhaven,
the Redbrand Depths and the seam zones move players by it, while content built in code (test arenas, tools)
keeps the instant walk unless it names a feel (`ZoneContent::with_movement_feel`). After an edit, rerun the feel
report (`cargo run -p mmorpg-client-model --example feel-report`, [reviews/game-feel](reviews/game-feel/README.md))
to see what it changes.

### Feel panel (#1763)

F6 opens every knob of `content/feel/movement.json` and `content/feel/combat.json` in one panel
(`mmorpg_client_model::feel_panel`, modelled on shooter's F7 handling panel). Each change edits the file's own
text, is checked by the same loaders and plays live (`mmorpg_core::set_live_feel`): the presentation (body turn,
camera follow, hit-stop, hit feedback, hit sounds) at once, and the zone knobs (marked ●: walk, roll, queue window,
melee forgiveness) in every zone the client hosts itself from its next tick (`ZoneSimulation::retune`; the content
revision follows). A refused value shows the loader's error and keeps the last good one; Revert plays the files again.

- **Browser:** in `bun run dev`, or any build with `?feel`, while the page hosts the world (the local world and
  scenarios such as the combat sandbox; never online, whose zone keeps its host's feel). "Save as preset" posts the
  two files to the dev server (`/__mmorpg/feel`, which writes only them), and the tuning loop then reloads on them.
- **Native (debug builds):** the presentation knobs play at once. Host World runs its zone in its own durable
  process, whose saves recover only under the content revision it was built with, so its zone knobs reach it on
  the next build: "Save as preset" writes the files into the checkout for that.

Geometry, layout and art files (`design.json`, `terrain.json`, `areas.json`, `landscape.json`, `dressing/`,
`paint/`, collision, …) are not part of the loop: they feed terrain, colliders and the scenery other modules derive,
so a change to them needs a rebuild. So does a new or renamed file in a tuning directory: each loader lists its
files in code. The interface theme (`content/ui/theme.json` and `logo.json`, HUD palette included) is not a zone
loader's either: the client rules parse it and the dev server writes it into the page's CSS when it starts, so an
edit needs a restart of `bun run dev`.

### Settlements by relation (#1655)

A migrated settlement (so far only Fenford, the pilot of campaign #1568) has a file in `settlements/`: its named
places by stable ID, each naming a structure of `settlements.rs` or a placed prop of `village_props.rs` by kind and
position (the geometry stays there), and its people by NPC name, each with one archetype of `archetypes.json`, the
place it works at and the place it lives in. A person's chores and a trader's markup and buy-back rates resolve
from the person's own value, else its archetype's, else the settlement's `defaults`, and the report shows which.
An archetype edit therefore reaches every person of it on the next build, while a person's own value stays.
Loading refuses what cannot hold: a place that is not what it says, a person standing over 12 m from its work,
a walk home that ends outside its home, a home over 60 m from work without `lives_away`, a vendor file that sets
the markup or rates its settlement resolves, a `chores.json` row for a settlement person (the presentation's
check), and a stall offer whose item names none of the settlement's `origins`. Items may name an `origin`
(`items/<category>.json`).

## Edit, check, see

1. **Editor:** `.vscode/settings.json` maps every tuning file to its JSON Schema in `content/schemas/`, so VS Code
   completes field names and marks unknown or missing fields and wrong types as you type. The schemas come from the
   loaders' own source types (`schemars`); `cargo test -p mmorpg-core --lib content::sources` fails when a committed
   one is stale, and `MMORPG_UPDATE_FIXTURES=1` regenerates them and the mapping.
2. **Check without a client:** `cargo run -p mmorpg-core --example check-content` runs every tuning loader over
   `content/` (or `-- --dir <dir>`) and prints every error: a missing or unlisted file, each file's shape with its
   JSON path, line and column, then each loader's own validation and what spans files (names resolve, every creature
   has loot, no vendor buys back above any sell price, …). It exits non-zero on any error. For how the domains
   relate beyond what loading refuses (spawnable quest targets, item sources, level bands, reward outliers, a
   settlement's people, buildings and creatures), `cargo run -p mmorpg-core --example content-coherence -- --out
   docs/reviews/coherence/greyhaven.md` regenerates the read-only coherence report
   ([docs/reviews/coherence/](reviews/coherence/README.md), #1644) from the compiled-in content.
3. **See it in the browser:** run `bun run dev` in `web/`, open the local single-player world and edit a tuning file.
   The dev server sends the files edited since it started; the page checks them with the same loaders inside its
   WASM module and reloads, and the fresh module installs them before anything reads content, so the local zone
   restarts on the edited content. An edit that does not load shows the loader's errors in an overlay and the page
   keeps running on the last content that did. An edited geometry or art file is listed as needing a rebuild
   (restart `bun run dev`).

The content revision is a hash of the parsed content, so an edit changes it: a local save from another revision is
refused or migrated as it always is.

## What stays as it was

- Release, hosted and Pages builds read only the compiled-in files. Installing edited files needs `mmorpg-core`'s
  non-default `dev-content` feature, which only `mmorpg-wasm`'s `dev-content` feature turns on, and only
  `bun run dev` builds the module with it (`scripts/build-wasm.ts --dev-content`). The dev server's watcher and the
  page's `src/dev-content.ts` exist only under `vite` serve and `import.meta.env.DEV`.
- The simulation never reads files: the browser hands the text to the module, which installs it once, before any
  loader runs, and the loaders parse and validate it exactly as they parse the compiled-in text. Determinism and
  authority are unchanged.
- The WebGPU world (`?renderer=webgpu` or `auto`) is a separate WASM module that keeps the compiled-in abilities:
  the zone and the HUD play the edited ones, but its presentation-only reads (an instant ability's wind-up, a
  knockback's reaction, an aura's look) need a restart of `bun run dev` after an edit that changes them. The
  default WebGL2 renderer reads the installed set.
- The combat feel (`content/feel/combat.json`, #1764): the queue window and the basic strike's forgiveness are
  authoritative and bind the authored zones' content revision; the hit-stop, hit feedback and hit sounds' weights
  are presentation only (the WebGPU world keeps the compiled-in ones, as it keeps the abilities). The feel panel
  edits them live (below). `docs/reviews/game-feel/combat.md` measures them.
- The native client keeps compiled-in content: rebuild it after an edit (`cargo run -p mmorpg-client`), and use
  `check-content` first for a fast check. Network hosts never take edited content.

## Balance sheet (#1765)

To see what a tuning change does to fights, run the balance sheet before and after it:

```sh
cargo run --release -p mmorpg-scenarios --locked -- balance --out docs/reviews/balance
```

Every class fights every creature template at each of its levels, alone and in pulls of two and three, on flat
ground through the ordinary zone simulation, with a bot playing the class's rotation. The sheet reports
time-to-kill, damage taken, resource flow, downtime and deaths per class, level band and tier, and flags the cells
outside the proposed target bands. It runs headless on the CPU in about a minute and repeats exactly for the same
content. `--class NAME` and `--template ID` narrow it, and `--trace` prints one fight tick by tick. The runner reads
the compiled-in content, so rebuild after an edit (`docs/reviews/balance/README.md` has the method, the bands, the
first tuning pass and the rules that are not yet data).
