# Fresh fighting rules

The tables of the fresh fighting rules (#1896, Atlas `5.2.i1896` to `5.2.i1896-12`). A zone plays
by them only when its content binds them; for now that is a combat sandbox fight that names them
(#1897). Every other zone keeps the earlier rules until the one switch.

The `sim-fight` crate reads and compiles the files (`crates/sim-fight/src/source.rs`,
`rules.rs`) and holds the skeleton and the fight driver that play by them (#1904); the zone's
adapter onto it is the next step, and until then `mmorpg-core`'s earlier driver
(`crates/mmorpg-core/src/fight.rs`) does not build. The numbers are data; what an effect `kind` does
is code. The files are part of the [tuning loop](../../docs/TUNING.md): the editor checks them
against `content/schemas/fight-*.schema.json`, `check-content` runs the loader over them, and
`bun run dev` reloads the local zone on an edit. These first values are untuned.

| File | Holds |
| --- | --- |
| `tuning.json` | The aim help's cones and range, what a hit gives the class bar, how long an opening lasts, the ranged chain's window, and how long a class ability holds the next move back. |
| `weapons/<family>.json` | What a weapon family adds to its basic strikes. A ranged family names its `chain` (three moves, the last its finisher) and its move while `running` forward, `backing` off and `airborne`. Every family may name `charged` tiers: the move a release strikes with once the input was held `hold_ms`. A melee family keeps the strike table's chain, running and jumping strikes. |
| `classes/<class>.json` | A class's four ability `slots`, in input order: the ability, the `empowered` version an opening turns it into, its `cost_percent` of the class bar, an optional `cooldown_ms` (at most the ability's own cooldown in the catalogue, which a projection measures a cooldown against), its aim help and whether it is `placed` on the ground. |
| `moves.json` | The moves only these tables use, in the [ability format](../abilities/README.md) without a learn level or cost: weapon basics, charged moves and the stronger versions of class abilities. |

A move or slot names its ability by string ID, from `moves.json` or a class file under
`content/abilities/`. One move:

```json
{ "ability": "split-shot", "aim": "magnet", "shots": 3, "spread_degrees": 5, "recovery_ms": 500, "opens": true }
```

- `aim`: `exact` (default: flies or lands where the reticle points), `magnet` (bends at release
  to the enemy nearest the reticle inside `tuning.json`'s magnet cone and leads its movement) or
  `sticky` (picks within the wider cone; meant for ally spells, not used by a kit yet).
- `shots` and `spread_degrees`: the ability is loosed this many times at once, fanned this far
  apart.
- `recovery_ms`: until the next basic move may begin.
- `opens`: a hit of it fills the class bar by the opening gain and opens the window in which the
  next class ability is its `empowered` version.
