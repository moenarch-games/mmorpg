# Fight lab (#1906)

Bots fight by the fresh fighting rules in the combat sandbox's zone itself, through a player's
commands (Atlas 5.2.i1906). The table measures what the game plays: its rules (`sim-fight` through
the zone's one adapter), its numbers (`content/fight/`, the ability catalogue, level 6 characters
in standard gear) and its creatures, which still fight by their earlier rules.

- [table.md](table.md) and [table.json](table.json): the first table, average bots, 100 fights a
  pairing.
- [mirror.md](mirror.md): the mirror matches again with the player numbers swapped, 400 fights
  each way.

```sh
cargo run --release -p mmorpg-scenarios --locked -- fight-lab --fights 100 --threads 6 --out docs/reviews/fight-lab
cargo run --release -p mmorpg-scenarios --locked -- fight-lab --fights 400 --threads 6 --mirror --out docs/reviews/fight-lab
```

The table's 7,700 fights take about a minute on six threads (about 150 fights a second; 78 on
three). The same seed gives the same files whatever the thread count; game time only, no clock.
Options: `--fights N` (default 20), `--skill novice|average|expert`, `--distance METRES` (default
12), `--seed S`, `--threads N` (default 4), `--out DIR` (without it the Markdown is printed).
`--trace sword bow` (or `--trace bow wolves`) follows one fight: every fight input and roll, every
hit with where it came from, what the zone turned aside, and where the fighters stand each second.

## Method

- **Fighters.** A fight weapon with the class whose slots it fights with, as the approved demo
  pairs them: sword, staff, daggers, greatsword and axes with the Warden's, the bow with the
  Ranger's, the wand with the Arcanist's. Level 6, standard gear, full health and a full class
  bar, as every sandbox fight starts its fighters.
- **Zone.** The combat sandbox's content under the fresh rules (`mmorpg_core::sandbox`), run by
  the ordinary zone simulation. Two fighters are two players hostile to each other, as the
  sandbox's trainee and partner are, either side of the floor's middle. Enemy groups stand ahead of
  the sandbox's start: three Timber Wolves, two Redbrand Bandits, a Redbrand Brute, two bandits and
  a brute.
- **Bots.** `mmorpg-fight-bot`'s one brain, the same that plays the sandbox's sparring partner in
  the browser. It reads only what the zone shows its player (its projection and the fresh rules'
  read-only views) and sends only a player's commands: movement with where it looks, fight inputs
  with an aim, a roll. Its skill is how late it sees (average 0.28 s), how far its aim wanders (4°),
  the share of blows seen in time it rolls out of (45 %), how often it decides (0.18 s) and how
  often it picks the right ability (70 %). Both bots decide on the same zone state before either's
  commands arrive.
- **Measures.** Who is left standing (a fight past 90 s, or one both fall in, is a draw), its
  length, the winner's health, and each point of damage by the move or ability the zone credits
  it to (`ZoneSimulation::fight_hits`).

## Reading the first table

These are findings about the game's untuned first values, not changes; nothing in `content/` was
touched.

- **The wand leads (71 %), the axes trail (18 %), the sword is weak (31 %).** Staff and greatsword
  sit near 55 %. Melee fights last about 20 s in a mirror and 33 s on average; fights with a bow or
  wand in them last about a minute, and a quarter of the bow and wand mirrors run out of time.
- **The bow deals little.** A chain arrow is 60 % of the weapon's damage (6 or 7 a hit against a
  Warden's 270 health), and its move while backing off (Staggering Shot) is a bash without damage in the
  game's data, where the demo's dealt damage. A bow that kites therefore staggers and deals
  nothing while it retreats; the bot keeps pressing it, which is a bot weakness on top of the
  number. Half the bow's damage is its charged shot.
- **The bow cannot hurt the Redbrand Brute from the front** (0 %, every fight a draw): the brute
  carries a shield under the earlier rules, which turns a class ability's weapon strike aside but
  not a weapon's cut (ADR 0025, consequences), and a turned shot draws no attention, so the brute
  never comes. The wand's blasts are not weapon strikes and pass.
- **Every melee weapon clears every enemy group**, keeping about half its health against wolves
  or the camp and three quarters against bandits or the brute. Earthsplitter (the opened Heroic
  Strike) is between an eighth (greatsword) and half (daggers) of the damage against groups.
- **Player 1 wins a same-tick trade.** The zone ticks its fighters in player order, and a blow
  that staggers or throws ends what its target was doing at once, so of two blows that would land
  in the same tick only the lower player number's does
  (`fight_lab::tests::a_same_tick_trade_goes_to_the_lower_player_number`). It shows where every
  chain move staggers: in the greatsword mirror player 1 wins 57 % of the decided fights from
  either side of the floor; over all mirrors it is 51 %. The side of the floor decides nothing
  (50 %).
