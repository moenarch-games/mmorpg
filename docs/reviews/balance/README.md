# Balance sheet (#1765)

A headless, deterministic measure of how every class fares against every Greyhaven creature,
and the first data-only tuning pass it informed.

- [sheet.md](sheet.md) and [cells.csv](cells.csv): the current sheet (after the tuning pass).
- [before/](before/): the same sheet on the content before the pass.

```sh
cargo run --release -p mmorpg-scenarios --locked -- balance --out docs/reviews/balance
```

It takes about two minutes on two threads (`--threads N`, default 2; `--seeds N`, default 4): the
matrix runs once with unskilled bots and once with skilled ones (#1770, below).
`--class warden` and `--template 6` narrow the matrix, and `--trace` prints one fight tick by tick
(`--skilled` traces a skilled bot).
Without `--out` it prints the Markdown sheet. The numbers are game time and repeat exactly for the
same content and seeds.

## Method

- **Matrix.** Each of the seven classes fights each Greyhaven creature template at each level of
  its range, at the same level as the creature: 735 cells and 2,940 fights over four seeds.
  Every template fights alone. Aggressive ordinary templates also fight in pulls of two and three,
  standing within the 8 m assist radius. Props and the practice yard's sparring partner are left
  out.
- **Arena.** The runner uses flat ground and the ordinary `ZoneSimulation`, with the hosted
  template, its creature ability, shield, boss rules and timed combat. Creatures wait 22 m north
  of the player, outside every aggro radius. Bats wait 12 m out, inside their 15 m roost leash.
- **Character.** The runner admits a fresh durable record of the class at the cell's level
  (`admit_character`), with full health and the level's starting resource. Below level 3 it wears
  starter gear. From level 3 it wears the class weapon and the catalog armour
  (`EphemeralCharacterBuild::standard`). Wardens hold the techniques a returning Warden knew.
- **Bot.** Each class plays a priority list a competent player would use
  (`crates/mmorpg-scenarios/src/balance/rotation.rs`). Openers come first (Charge, Concussive
  Shot, Throwing Knife), then self-shields, DoTs the target lacks, heals when hurt, interrupts on
  casts and AoE into crowds, then the filler. Melee classes close in and keep pressing attack, and
  circle a shielded foe (Brute, crayfish, badger) so their blows land past its front. Casters
  stand and cast, step back from a rooted foe, and swing their staff when out of mana or when a
  foe hugs them. The bot reads only its own projection and sends ordinary commands.
- **Measures.**
  - Time-to-kill runs from the first input to the last kill.
  - Damage taken is a percentage of maximum health.
  - The sheet also records health left and resource spent and gained per fight.
  - After a win the bot rests until health and mana are back to 95%. That rest is the downtime;
    its share is rest ÷ (fight + rest).
  - The sheet also records health and mana regained per second of rest, deaths and timeouts
    (120 s).

## Proposed target bands

| Fight | TTK s | Deaths | Damage taken % | Downtime share |
| --- | --- | --- | --- | --- |
| ordinary ×1 | 8–20 | 0% | 15–60 | ≤ 50% |
| ordinary ×2 | 16–40 | ≤ 25% | 35–90 | ≤ 55% |
| ordinary ×3 | 24–60 | ≤ 75% | 50–100 | ≤ 60% |
| heavy ×1 (200+ health, non-elite) | 20–45 | ≤ 25% | 40–95 | ≤ 55% |
| elite ×1 | 30–90 | ≤ 50% | 60–100 | ≤ 60% |

A class whose TTK in one fight is outside 0.6–1.6× the classes' median for that fight is flagged.
The bands are a proposal for the owner, not playtested.

## What was off (before)

- **On-level fights were nearly free.** A single ordinary creature cost 4–16% of health at levels
  1–2 and 0–10% from level 3. No class died to one, and casters often took no damage at all. The
  level-3 step to the class weapon and catalog armour roughly doubles a character's margin.
- **Ranger and Rogue kill about twice as fast** as the other classes: 5.1 and 5.6 s against
  7.6–9.3 s. At range, a Ranger's Aimed Shot and Piercing Shot take about 70% of a bandit's health
  before it arrives.
- **Downtime dominates even when nothing hurts.** The downtime share was 28–74%. Every class sits
  through 11 s before health regenerates: 5 s of combat linger, then a 6 s regen delay. Casters rest
  about 22 s after each fight for mana, having spent 115–133 of 154.
- **Pulls of three were survivable for everyone** (0–18% deaths), and pulls of two were
  near-certain wins.
- **Elites were soloed by every class** in 20–38 s, with 0–5% deaths.
- **Shielded foes need flanking.** Before the bot circled them, melee classes died 18–100% of the
  time to River Crayfish and the Redbrand Brute. With flanking they win, but slowly: about 25 s for
  a Warden against a crayfish.
- **Bug: a Cave Spider can hug a stationary caster.** It circles within 1 m without biting, and
  Smite, being a projectile, cannot hit it there. Without a melee fallback the fight never ends.
  The bot now swings at a hugging foe, which leaves two cleric-versus-spider timeouts in the
  sheet before the pass and none after it.

## The tuning pass

Data only, in `content/greyhaven/creatures/`. The first proposal (ordinary health ×1.25 and
damage ×1.5, elites ×1.4 and ×1.2) was too hard, so the owner halved it (2026-12-08):

| Templates | Health and health per level | Damage |
| --- | --- | --- |
| Every ordinary and heavy (non-elite) creature but props and the sparring partner | ×1.1 | ×1.25 |
| Old Scarback, Ironback, Redbrand Deserter, Shrine Warden (elites) | ×1.2 | ×1.1 |
| Garrick Redbrand (the shared boss, +60% health per extra player) | ×1.1 | unchanged |

Values are rounded half up. Swing timings, levels, respawns, behaviour and the class kits are
unchanged. For example, a Timber Wolf goes from 42 (+14/level) health and 2–4 damage to 46 (+15)
and 3–5. A Redbrand Bandit goes from 75 (+16) and 4–7 to 83 (+18) and 5–9. A Hill Ogre goes from
300 and 9–15 to 330 and 11–19.

| Class | TTK s, single ordinary | Health lost per single fight | Deaths, pull of 2 | Deaths, pull of 3 | Deaths, elite |
| --- | --- | --- | --- | --- | --- |
| warden | 9.1 → 9.5 | 9 → 13% | 0% | 0 → 6.9% | 0% |
| ranger | 5.1 → 6.0 | 8 → 12% | 6.9 → 7.8% | 14.7 → 28.4% | 5 → 25% |
| arcanist | 9.0 → 9.2 | 2 → 3% | 0% | 18.1 → 35.3% | 5 → 40% |
| necromancer | 7.6 → 8.4 | 5 → 7% | 0 → 4.3% | 18.1 → 25% | 0 → 5% |
| rogue | 5.6 → 5.8 | 7 → 10% | 0% | 6 → 15.5% | 0% |
| cleric | 8.2 → 8.5 | 5 → 9% | 0% | 13.8 → 27.6% | 0 → 5% |
| druid | 9.3 → 10.0 | 3 → 5% | 0 → 2.6% | 14.7 → 22.4% | 0% |

TTK is the median over single ordinary cells. Health lost is the mean over them, in percent of
maximum health. Deaths are over every fight of that kind.

- **Damage taken.** Single ordinary fights at levels 1–2 now cost 7–23% of health (was 4–16%).
  From level 3 they cost 0–15% (was 0–10%).
- **Elites.** They now take 23–30 s and cost 25–86% of health. Ironback and the Deserter kill 21%
  of solo attempts, Garrick 11%. They were 20–25 s, cost 16–69% and killed 0–3.6%.
- **Outliers.** Flagged cells fell from 1,500 to 1,384. Time-to-kill flags fell from 465 to 413,
  and damage-taken flags from 576 to 451. Death flags rose from 20 to 42, downtime flags from 380
  to 423, and the two timeouts are gone.

## Skilled against unskilled play (#1770)

Readable threats (#1770) gave beasts charges and heavy blows that a dodge leaves winded and
punishable, and gave every creature special a ground footprint. The matrix now runs twice, and
the sheet closes with both side by side ([sheet.md](sheet.md), `cells-skilled.csv`):

- **Unskilled** bots are the rotation bots above (`cells.csv`, and every table before the
  comparison). They stand in every blow.
- **Skilled** bots read their projection's `CreatureAttackBegan` and `CastStarted` events. They
  roll sideways when a blow that would wind its beast is 13 ticks from contact, so the contact
  falls inside the roll's invulnerable window and the roll carries them out of its path. They
  walk straight away from a special's caster until 1 m clear of its footprint, unless an
  interrupt is ready. They hold any cast that a pending blow or footprint would land on less than
  0.25 s after it finished, as the cast bar's mark shows.

| Class | normal ×1 | normal ×2 | normal ×3 | heavy ×1 | elite ×1 |
| --- | --- | --- | --- | --- | --- |
| warden | 0% → 0% | 0% → 0% | 12.9% → 6% | 25% → 25% | 0% → 0% |
| ranger | 0% → 0% | 8.6% → 0% | 24.1% → 12.9% | 0% → 0% | 10% → 0% |
| arcanist | 0% → 0% | 0% → 0% | 34.5% → 22.4% | 0% → 0% | 20% → 0% |
| necromancer | 0% → 0% | 7.8% → 4.3% | 25.9% → 19.8% | 0% → 0% | 0% → 0% |
| rogue | 0% → 0% | 0% → 0% | 15.5% → 11.2% | 0% → 8.3% | 0% → 0% |
| cleric | 0% → 0% | 0% → 0% | 27.6% → 26.7% | 0% → 0% | 0% → 0% |
| druid | 0% → 0% | 0% → 0% | 21.6% → 16.4% | 0% → 0% | 0% → 0% |

Death rate over every fight, unskilled → skilled.

- **Charging beasts become nearly harmless to a skilled player.** Damage taken falls from 4–5% to
  0 against the Young Boar, Lynx, Adder, Bat and Crayfish, from 4.4% to 1% against the Ram and from
  66.8% to 1.3% against Ironback, an elite boar whose every attack is a charge.
- **Footprints and heavy blows matter on the big foes.** The Hill Ogre's damage halves (44.9% →
  19.8%), the Shrine Warden's falls from 24.4% to 13.2%, and the elite humanoids stop killing:
  Garrick 7.1% → 0%, the Deserter 14.3% → 0%.
- **Pulls of three** kill skilled bots less often for every class, by up to 12 points.
- **The Redbrand Brute** stays a coin toss for melee: 10.7% → 14.3%. Walking out of Overhead Smash
  costs a Rogue its Gouge into Exposed when Gouge is on cooldown. One seed of the level-5 Rogue cell
  that an unskilled Rogue wins with 12 health left now ends in death.
- **Quick bites are not dodged.** Wolves and bears bite with no wind-up worth a roll. A skilled bot
  that rolled from a heavy blow comes back into their bites a little more hurt (Timber Wolf 13.4%
  → 15.1%, Brown Bear 16.5% → 19%).

The unskilled sheet moved too. Since #1769, class combos (#1775) and this change's boar charge and
punish window landed. The Ranger's single-fight TTK fell from 6 to 4.5 s, and elite deaths fell:
the Ranger from 25% to 10%, the Arcanist from 40% to 20%, and Ironback no longer kills anyone. A
beast whose charge the hit table turns aside stands winded and takes 130%.

## Remaining outliers

1. **Pulls of two still kill early casters.** A level-2 Druid dies to two wolves every time. A
   level-2 Necromancer or Druid dies in 75% of fights against two Field Marauders. At those levels
   casters have little control and 50–65 health.
2. **The Redbrand Brute** kills a Warden in 75% of fights even when it flanks, though it is 10.7%
   lethal across classes. Ironback kills Arcanists every time, and the Deserter kills Rangers and
   Arcanists in 75% of fights.
3. **Ranger and Rogue still kill about 1.6× faster.** They take 5.8–6 s against 8.4–10 s for
   the others. That gap lives in the class kits, which this pass left alone because Battle Royale
   shares them and many combat tests pin them. A follow-up kit change could take Aimed Shot's
   bonus from 8 to 4 and Piercing Shot's from 10 to 6.
4. **Single fights stay below the 15% damage band** for every class from level 3, and casters stay
   below it at every level: they kill or root a creature before it arrives.
5. **Downtime stays over the 50% band:** 36–72%, with casters at 68–72% for mana. Most of it is the
   11 s regeneration lockout, which is code.
6. **Shrine Warden** fights without its ward and glyphs on the flat arena, so its row (0% deaths)
   is not representative.

## Missing data knobs

These are rules in code, so this pass did not change them.

- **Player regeneration:** 5 s combat linger and 6 s regen delay, then 3% of health per second
  (`sim-combat/src/unit.rs`). Mana has a five-second rule, then 5% per second out of combat and
  1% in combat; rage decay and focus regeneration are fixed too (`sim-combat/src/class.rs`). They
  set most of the downtime.
- **Aggro, assist and leash:** 10 m aggro radius ±1 m per level, clamped to 5–20 m, an 8 m assist
  radius and a 40 m leash, all global constants (`mmorpg-core/src/creature.rs`). No template can
  have its own. The bat's 15 m roost leash is `flight::LEASH_UNITS`.
- **Player baseline:** 50 health + 15 per level, 3–6 damage + 1 per level
  (`sim-combat/src/unit.rs`), and health per stamina. Item stats are data; the curves are not.
- **The hit table:** 5% misses and 5% critical hits for every unit.
- **Respawn** is data (`respawn_ms`), but the sheet does not measure it, so it is unchanged.

## Limits

- The arena is flat, with no line-of-sight breaks, wandering adds or terrain, and the creatures
  wait in the open.
- The bots do not kite beyond stepping out of roots, do not use Druid wolf form or the
  Necromancer's corpse abilities, and pull from 22 m.
- Gear is an assumption: starter gear below level 3, the full catalog set from level 3.
- Elites fight without their encounter scripting (Garrick's rally, the Shrine Warden's ward).
- None of this is playtested. The bands and numbers are a first pass for the owner to review.

## Tests and scenario outputs

The Timber Wolf's new health and damage move four bot scenarios. All their expectations still
pass:

- `corpse-loot-resume`: the den wolf now dies at tick 2319 instead of 2245, and its loot claims
  name the new death tick.
- `class-abilities`: the wolf dies 28 ticks later, so the check that rage decays 2 a second moves
  to the decay step at ticks 2509–2513 (23 → 21).
- `vale-wolf-hunt` and `warden-guard`: only the health digests change (harder bites, later kills).

Three content tests stood a level-1 player still under a level 2–3 creature for 20 s, to watch
four or more attacks. The creature now kills that player first, so the watched player is level 5
(`tests/content/{forest_lynx,river_crayfish,southwood_stag}.rs`). The powder watch test
(`tests/combat/powder_watch.rs`) pins its seed so that no watchman idles on the Ranger's draw
spot. The longer bandit fight moved the old seed's watchman onto it, so the seed is re-pinned. The
template contract table in `greyhaven_vale_units.rs` follows the new numbers.
