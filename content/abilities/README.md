# Class abilities

One file per playable class (`<class>.json`, the class's name): its kit, keyed by each ability's
stable string ID. The kits belong to the shared zone simulation, not to one world: Greyhaven and
Battle Royale's arenas both play them (Atlas 5.5.16, 5.5.17). Greyhaven's creature specials live in
[`content/greyhaven/abilities/creatures.json`](../greyhaven/abilities/creatures.json) in the same
format, without `learn_level` or `cost`.

`mmorpg-core` compiles the files in and parses them once (`crates/mmorpg-core/src/ability/catalog.rs`,
#1596). The numbers are data; what each effect `kind` does is code (`AbilityEffect` in
`crates/mmorpg-core/src/ability.rs`). A change here changes the content revision, as any content
change does. The files are part of the [tuning loop](../../docs/TUNING.md) (#1591): the editor checks
them against `content/schemas/abilities.schema.json`, `check-content` runs the loader over them, and
`bun run dev` reloads the local zone on an edit.

```json
"shield-bash": {
  "id": 2,
  "name": "Shield Bash",
  "learn_level": 2,
  "cost": 10,
  "cooldown_ms": 12000,
  "range": "melee",
  "effect": { "kind": "bash", "stun_ms": 2000, "lockout_ms": 4000, "knockback": 300 }
}
```

- `id`: the numeric ID the wire, character records and action bars use. IDs run 1..=N across all
  files without gaps; never renumber one.
- `learn_level` and `cost` (class abilities only): the level it unlocks at and the class
  resource it spends.
- `cast_ms` or `channel_ms` (neither is instant), `cooldown_ms` (default 0).
- `range`: `"melee"`, `"self"`, `{ "hostile": units }` or `{ "friendly": units }`.
- `projectile`: what carries it, if anything (`arrow`, `bolt`, `missile`, `shadow`, `holy`,
  `nature`, `knife`, `flask`, `bomb`, `smoke`).
- `effect`: its `kind` and that kind's numbers. Durations are milliseconds (rounded to the
  nearest 60 Hz tick), lengths game units (centimetres), `damage` is `[min, max]` and
  `per_level` what each level past the first adds.
- `note`: free text for authors.

Code names some abilities by handle (`ability::ids`); loading checks each handle is the ability
whose string ID matches it, so rename a string ID only together with its handle.

## Combos and shared statuses

A class ability may list `combos` (#1771, Atlas 5.2.i1771): each is one "condition → payoff" rule
the zone checks on every unit the ability lands on (`crates/mmorpg-core/src/synergy.rs`).

```json
"combos": [{ "name": "Shatter", "when": { "status": "chilled" }, "damage_percent": 160, "consume": true }]
```

- `when` (optional; without it the payoff always applies): `{ "status": "<aura kind>" }` from
  anyone (`root`, `snare`, `stun`, `chilled`, `exposed`, `judged`, …) or `{ "aura": "<string ID>" }`,
  that ability's aura from the caster itself.
- Payoffs: `damage_percent`, `refund` (class resource), `cooldown_percent` (its own running cooldown
  once it lands), `leech_percent` (heals the caster by that share of the health the hit took),
  `extra_jumps` (a chain), `consume`, `detonate` (a damage over time's undelivered rest at once),
  `refresh`, and `apply` (a status's string ID).
- `name`: the tooltip's name for it; both clients word the rest from the data.

`statuses.json` holds the shared statuses combos apply: Chilled (slows movement by `percent`, and a
creature's attack wind-ups run `windup_percent` longer), Exposed (takes `percent` more damage from
anyone), Judged and a bleed. No one casts them; they have no learn level, cost or range.
