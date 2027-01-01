# Fight lab (#1906, #1908, #1916)

Bots fight by the fresh fighting rules in the combat sandbox's zone itself, through a player's
commands (Atlas 5.2.i1906). The table measures what the game plays: its rules (`sim-fight` through
the zone's one adapter), its numbers (`content/fight/`, the ability catalogue, level 6 characters
in standard armour with real items in their hands) and its creatures: the bandits, the brute and
the wolves fight on their skeletons as the demo's enemies do (#1916, Atlas 5.2.i1916).

- [table.md](table.md) and [table.json](table.json): the table, average bots, 100 fights a
  pairing.
- [mirror.md](mirror.md): the mirror matches again with the player numbers swapped, 400 fights
  each way.

```sh
cargo run --release -p mmorpg-scenarios --locked -- fight-lab --fights 100 --threads 6 --out docs/reviews/fight-lab
cargo run --release -p mmorpg-scenarios --locked -- fight-lab --fights 400 --threads 6 --mirror --out docs/reviews/fight-lab
```

The table's 22,100 fights take four to five minutes on six threads of a busy machine. The same seed gives the same files whatever the thread count; game time only, no clock.
Options: `--fights N` (default 20), `--skill novice|average|expert`, `--distance METRES` (default
12), `--seed S`, `--threads N` (default 4), `--out DIR` (without it the Markdown is printed).
`--trace sword+shield bow` (or `--trace mace wolves`) follows one fight: every fight input and
roll, every hit with where it came from, what the zone turned aside, and where the fighters stand
each second. A kit is named by its fight weapon, with `+shield` when it carries one: `sword+shield`,
`bow`, `staff`, `wand`, `daggers`, `greatsword`, `axes`, `sword`, `dagger`, `mace`.

## Method

- **Fighters.** A fighter fights with the weapon it has equipped (#1908, Atlas 5.2.i1908), so the
  lab arms it with items and nothing else: each kit is the plainest catalog item that names its
  fight weapon in the fighter's main hand, and the plainest shield for the one kit that carries
  one (`mmorpg_core::sandbox::fight_kits`, the same thirteen the sandbox page offers on its number
  keys; [table.md](table.md) lists them). The class is the one whose slots the kit fights with,
  as the approved demo pairs them: the Warden's for sword, staff, daggers, greatsword, axes,
  dagger and mace, the Ranger's for the bow, the Arcanist's for the wand. Level 6, standard
  armour, full health and a full class bar, as every sandbox fight starts its fighters.
- **Zone.** The combat sandbox's content under the fresh rules (`mmorpg_core::sandbox`), run by
  the ordinary zone simulation. Two fighters are two players hostile to each other, as the
  sandbox's trainee and partner are, either side of the floor's middle. Enemy groups stand ahead of
  the sandbox's start: three Timber Wolves, two Redbrand Bandits, a Redbrand Brute, two bandits and
  a brute.
- **Bots.** `mmorpg-fight-bot`'s one brain, the same that plays the sandbox's sparring partner in
  the browser. It reads only what the zone shows its player (its projection and the fresh rules'
  read-only views) and sends only a player's commands: movement with where it looks, fight inputs
  with an aim, a roll. What its enemy holds it reads off the enemy's body (`fight_tell`: the
  hands and the class), never off a weapon the lab named. Its skill is how late it sees (average
  0.28 s), how far its aim wanders (4°), the share of blows seen in time it rolls out of (45 %),
  how often it decides (0.18 s) and how often it picks the right ability (70 %). Both bots decide
  on the same zone state before either's commands arrive.
- **Measures.** Who is left standing (a fight past 90 s, or one both fall in, is a draw), its
  length, the winner's health, and each point of damage by the move or ability the zone credits
  it to (`ZoneSimulation::fight_hits`).

## What changed with #1908

The first table (#1906) named a fight weapon directly and left the standard gear in the hands.
This one is re-recorded with the equipped items as the only owner of what a fighter holds:

- **Ten kits instead of seven.** The sword without a shield, the one-hand dagger and the mace
  are new; "Sword" of the first table is "Sword and shield" here. `All` now averages nine
  opponents instead of six, so it is not comparable number for number.
- **The hands hold the kit's own items.** In the first table every Warden kit carried the Militia
  Shortsword's stats (+1 stamina, +3 strength) and a Pine Buckler (+2 stamina) whatever weapon it
  fought with, the Ranger a Worn Dagger and the Arcanist an Apprentice Wand (+4 intellect). Now
  the worn starter items carry no stats and the off hand is empty unless the kit has a shield.
  Two kits hold the only item their weapon has, which does carry stats: the Outpost Greatsword
  (+2 stamina, +5 strength) and the Worn Dagger (+2 strength, +2 agility). The greatsword's rise
  (53 % to 70 %) is partly its item.
- **The seven earlier weapons' rules are unchanged** (their parity dumps are byte-identical); the
  mace and the dagger are first tuning from the demo's bot fights.

## What changed with #1916

The enemy groups fight on their skeletons now: a bandit's club swing, the brute's swing and heavy
smash with its ground ring, the wolf's crouch and lunge bite, at the demo's reach, speed and
cooldowns. Only the enemy groups' table moved; the kits' table and the mirror are the same rules.
The groups cost the kits less health (a wolf pack about a third instead of half, the camp a third
to two fifths instead of half or more), since the foes wind up visibly, strike one unit a blow and
miss what their club or head does not reach, and the bots roll out of a share of them. The
bandits close in at the demo's 3.2 m/s instead of the earlier 5.7, so the bow and the wand now
win against two bandits (98 % and 100 %, from 36 % and 91 %) and the wand against the camp (98 %,
from 20 %).

## What changed with #1912

The blows of one tick land together (Atlas 5.2.i1912). Before, a blow that staggered ended what its
target was doing at once, in player order, so of two blows that would land in the same tick only
the lower player number's did (`fight_lab::tests::a_same_tick_trade_lands_both_blows` holds the
rule now). The tables were not recorded since #1916 and the fighting rules changed in between, so
the difference below compares the code before and after #1912 on the same seeds, not the files.

- **The lower number's edge is gone where every chain move staggers.** Player 1 won 54 % of the
  greatsword mirrors and wins 49 %; maul 53 % to 50 %, great axe 53 % to 50 %. Over all mirrors it
  wins 50 % (4,476 of 8,919 decided fights), from 51 % (4,585 of 8,939).
- **Every fight that holds such a trade runs differently from there on.** The kits' averages move
  by up to two points, which is about what they stray by from one seed to the next. Only the
  greatsword's moves more (70 % to 65 %), which puts it behind the great axe.
- No number of a weapon, an ability or a bot changed.

## Reading the table

These are findings about the game's untuned first values, not changes.

- **The spear (73 %) and the maul (72 %) lead**, then the great axe (67 %), the greatsword (65 %),
  the mace (63 %) and the staff (60 %). The bow (13 %), the one-hand dagger (18 %), the axes
  (23 %), the sword alone (26 %) and the wand (27 %) trail; daggers (33 %) and sword and shield
  (37 %) sit below the middle.
- **Fights with a bow or a wand in them mostly run out of time.** They last about 74 s, and 93 of
  100 bow mirrors and 86 of 100 wand mirrors are draws. A draw counts for neither side, so both
  kits' shares are low without their losing as often.
- **Every melee kit clears every enemy group** (99 % or more). The bow fails against three wolves
  (4 %) and wins the camp in 57 %; the wand wins 84 % and 97 %.
- **No player number is favoured** over all mirrors (50 %), and the side of the floor decides
  nothing (50 %). A single mirror of the table's 100 fights still strays by several points.
