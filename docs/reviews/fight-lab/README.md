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

The table's 14,000 fights take a minute and a half to two on six threads (130 to 155 fights a
second). The same seed gives the same files whatever the thread count; game time only, no clock.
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
  one (`mmorpg_core::sandbox::fight_kits`, the same ten the sandbox page offers on its number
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

The blows of one tick land together (Atlas 5.2.i1912). Before, a blow that staggered ended what
its target was doing at once, in player order, so of two blows that would land in the same tick
only the lower player number's did, and player 1 won 53 % of the greatsword mirrors. Now both land
and it wins 49 %
(`fight_lab::tests::a_same_tick_trade_lands_both_blows`).

Every fight that holds such a trade runs differently from there on, so all tables are re-recorded.
The weapons keep their order but for the close last three, and no weapon's `All` moves by more than three points. No number of a
weapon or ability changed.

## Reading the table

These are findings about the game's untuned first values, not changes; no number of an existing
weapon or ability was touched.

- **The wand leads (76 %), then the greatsword (70 %), the staff (61 %) and the mace (60 %).**
  The one-hand dagger (20 %), the axes (20 %) and the sword alone (21 %) trail; sword and shield
  (34 %) and daggers (37 %) sit below the middle. Melee fights last about 20 s in a mirror and
  27 s on average; fights with a bow or wand in them last about a minute, and a quarter to a third
  of the bow and wand mirrors run out of time.
- **The mace is strong for a one-handed weapon.** It beats sword and shield 79 : 23, daggers,
  axes, the lone sword and the dagger by more, and holds the staff (45 %); only the greatsword
  (27 %), the bow and the wand stand against it. Its second swing staggers and its finisher throws
  back, each for 140 % of the weapon's damage or more.
- **The shield is worth more than its bash.** Sword and shield beats the same sword alone 64 : 28
  with the same cuts. The difference is the first slot: the lone sword's Pommel Strike reaches
  less far than the shield arm's bash, so its stun, and the Heroic Strike that pays off on it,
  land less often (Heroic Strike dealt 2,554 against 1,082 in that pairing).
- **The one-hand dagger is the pair without half its hits**: lighter (50 % a hit against 55 %),
  one line instead of two, and the same short reach. It wins about a third or less of its fights
  against every melee kit but the axes and the lone sword.
- **The bow deals little.** A chain arrow is 60 % of the weapon's damage, and its move while
  backing off (Staggering Shot) is a bash without damage in the game's data, where the demo's
  dealt damage. A bow that kites therefore staggers and deals nothing while it retreats; the bot
  keeps pressing it, which is a bot weakness on top of the number. Half the bow's damage is its
  charged shot.
- **The bow cannot hurt the Redbrand Brute from the front** (0 %, every fight a draw): the brute
  carries a shield under the earlier rules, which turns a class ability's weapon strike aside but
  not a weapon's cut (ADR 0025, consequences), and a turned shot draws no attention, so the brute
  never comes. The wand's blasts are not weapon strikes and pass.
- **Every melee kit clears every enemy group** (97 % or more), keeping about two thirds of its
  health against wolves or the camp and nearly all of it against bandits or the brute. Earthsplitter
  (the opened Heroic Strike) is between a seventh (greatsword) and over half (daggers, dagger) of the
  damage against groups.
- **No player number is favoured.** Over all mirrors player 1 wins 50 % of the decided fights, in
  the greatsword mirror 49 %; the side of the floor decides nothing (49 %). A single mirror of the
  table's 100 fights still strays by several points.
