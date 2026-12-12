# Fresh fighting rules

The tables of the fresh fighting rules (#1896, #1904, Atlas `5.2.i1896` to `5.2.i1896-12`). A zone
plays by them only when its content binds them; for now that is a combat sandbox fight that names
them. Every other zone keeps the earlier rules until the one switch.

The `sim-fight` crate owns the files' shape and everything a fighter's body does with them
(`crates/sim-fight/src/source.rs` reads them, `rules.rs` compiles them, `figure.rs` is the
skeleton, `fighter.rs` the driver). `mmorpg-core` only loads them
(`crates/mmorpg-core/src/content/fight.rs`: every weapon with every class that has a file, and
without a class, compiled once, with each move's ability resolved in the catalogue) and plugs the
fighter into a zone through one adapter (`crates/mmorpg-core/src/fight.rs`). The numbers are data;
what an effect `kind` does is code. The files are part of the
[tuning loop](../../docs/TUNING.md): `check-content` runs the loader over them and `bun run dev`
reloads the local zone on an edit. The editor's schemas (`content/schemas/fight-*.schema.json`)
say only that each is a versioned object, since `sim-fight` links no schema generator; the loader
names what is wrong with a file. These first values are untuned.

| File | Holds |
| --- | --- |
| `tuning.json` | The aim help's cones and range, what a hit gives the class bar, how long an opening lasts, the chain's window, and the feel of commitment: the pace of every motion, how fast the body may turn while a move winds up and while it cuts, the share of running speed a strike, the air and backing off leave, and how far a strike follows the look up and down. |
| `motions.json` | The `stances` a fighter rests in, one per weapon, and the `motions`: poses of the capsule skeleton at keyed times, the span in which the limb cuts (`cut`, with which limb) or the time a shot leaves (`release_ms`), and the `step_cm` the motion carries the body ahead. |
| `weapons/<weapon>.json` | A fight weapon: its `gear` on the skeleton (kind, length, thickness, two-handed or one in each hand), its `chain` (three moves, the last its finisher), its move while `running` forward, `backing` off and `airborne`, its `charged` tiers (the move a release strikes with once the input was held `hold_ms`), and what it changes in its class's `slots` (a weapon without a shield bashes with what it has). |
| `classes/<class>.json` | A class's four ability `slots`, in input order: the ability, the `empowered` version an opening turns it into, the motion of each, its `cost_percent` of the class bar, an optional `cooldown_ms` (at most the ability's own cooldown in the catalogue, which a projection measures a cooldown against), its aim help and whether it is `placed` on the ground. A class without a file fights with its weapon's moves and has no slots yet. |
| `moves.json` | The abilities only these tables use, in the [ability format](../abilities/README.md) without a learn level or cost: weapon moves that loose something, the stronger versions of class abilities, and the bashes of the weapons without a shield. |

A move names its motion and either the weapon's own `strike` or an `ability` by string ID, from
`moves.json` or a class file under `content/abilities/`; every ability a file names must be in the
catalogue, or loading fails. Two moves:

```json
{ "motion": "sword-chop", "strike": { "damage_percent": 160, "cleave": 3, "reaction": "stagger" }, "recovery_ms": 480, "opens": true }
{ "motion": "bow-shot", "ability": "split-shot", "aim": "magnet", "shots": 3, "spread_degrees": 5, "recovery_ms": 500, "opens": true }
```

- `strike`: the weapon's damage by `damage_percent`, on up to `cleave` units the limb's line
  really sweeps through during the motion's cut, with a `reaction` (`stagger`, or `knockback` by
  `throw_cm`). A blow that connects always lands: there is no miss and no critical.
- `ability`: loosed at the motion's release from the hand the skeleton holds out, or, on a
  motion that cuts, landed on the unit the limb sweeps into.
- `aim`: `exact` (default: flies or lands where the reticle points), `magnet` (bends at release
  to the enemy nearest the reticle inside `tuning.json`'s magnet cone and leads its movement) or
  `sticky` (picks within the wider cone; meant for ally spells, not used by a kit yet).
- `shots` and `spread_degrees`: the ability is loosed this many times at once, fanned this far
  apart.
- `recovery_ms`: until the next basic move may begin; for a charged or slot move, until any move
  may.
- `opens`: a hit of it fills the class bar by the opening gain and opens the window in which the
  next class ability is its `empowered` version.

The game's item families do not cover every fight weapon yet. A fighter takes the weapon its main
hand's family stands for (sword, bow, staff, a two-handed weapon as the greatsword, a dagger as
the daggers), else its class's (Warden sword, Ranger bow, Arcanist wand), else the sword; a
sandbox fight may name another (`weapon` beside `fresh`), and a fight input takes one in hand.
A shield is carried with the sword alone.
