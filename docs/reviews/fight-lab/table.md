# Fight lab: average bots

100 fights per pairing, starting 12 m apart, seed 1. A fight past 90 s, or one both sides fall in, is a draw. Fighters are level 6 in standard gear and start with full health and a full class bar, as every sandbox fight does.

## Every weapon against every weapon

The row wins against the column, in percent of their fights. `All` leaves the mirror match out; `Seconds` is the mean length of the row's fights.

| | Sword | Bow | Staff | Wand | Daggers | Greatsword | Axes | All | Seconds |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| **Sword** | 52 | 17 | 25 | 9 | 44 | 22 | 68 | **31** | 33.5 |
| **Bow** | 39 | 41 | 35 | 46 | 64 | 48 | 56 | **48** | 67.6 |
| **Staff** | 81 | 13 | 47 | 8 | 93 | 57 | 87 | **57** | 33.5 |
| **Wand** | 72 | 43 | 72 | 35 | 83 | 84 | 74 | **71** | 61.3 |
| **Daggers** | 63 | 4 | 7 | 1 | 47 | 26 | 90 | **32** | 31.1 |
| **Greatsword** | 87 | 4 | 55 | 1 | 87 | 62 | 83 | **53** | 33.4 |
| **Axes** | 37 | 21 | 12 | 4 | 15 | 18 | 55 | **18** | 31.3 |

## Mirror matches

The same weapon and skill on both sides: player 1 starts on the south half of the floor, player 2 on the north. Neither should be favoured.

| | Player 1 wins | Player 2 wins | Draws | Seconds |
| --- | ---: | ---: | ---: | ---: |
| Sword | 52 | 48 | 0 | 18.5 |
| Bow | 41 | 35 | 24 | 70.4 |
| Staff | 47 | 52 | 1 | 21.8 |
| Wand | 35 | 39 | 26 | 61.1 |
| Daggers | 47 | 53 | 0 | 19.9 |
| Greatsword | 62 | 37 | 1 | 21.3 |
| Axes | 55 | 45 | 0 | 17.8 |
| **All** | **48** | **44** | 7 | 33.0 |

## Every weapon against the enemy groups

Wins in percent · seconds a fight lasts · health left after a win in percent. The creatures are level 6 (or the nearest their template allows) and fight by their earlier rules.

| | Three wolves | Two bandits | A brute | Two bandits and a brute |
| --- | ---: | ---: | ---: | ---: |
| **Sword** | 100 % · 15 s · 55 % | 100 % · 12 s · 78 % | 100 % · 14 s · 75 % | 100 % · 21 s · 49 % |
| **Bow** | 7 % · 88 s · 94 % | 55 % · 64 s · 73 % | 0 % · 90 s · 0 % | 0 % · 51 s · 0 % |
| **Staff** | 100 % · 19 s · 56 % | 100 % · 16 s · 75 % | 100 % · 16 s · 86 % | 100 % · 27 s · 53 % |
| **Wand** | 78 % · 48 s · 96 % | 97 % · 29 s · 84 % | 89 % · 32 s · 98 % | 35 % · 64 s · 58 % |
| **Daggers** | 100 % · 15 s · 54 % | 100 % · 10 s · 80 % | 100 % · 12 s · 85 % | 100 % · 19 s · 47 % |
| **Greatsword** | 100 % · 18 s · 64 % | 100 % · 14 s · 73 % | 100 % · 15 s · 82 % | 100 % · 24 s · 53 % |
| **Axes** | 100 % · 17 s · 56 % | 100 % · 13 s · 74 % | 100 % · 15 s · 71 % | 100 % · 22 s · 48 % |

## Where each weapon's damage came from

Shares of all the damage the weapon dealt as the row of the tables above, in percent: its chain's first two moves, its finisher, its move while running forward, backing off or in the air, its charged move, and each class ability by name.

| | Against fighters | Against the enemy groups |
| --- | --- | --- |
| **Sword** | chain 42 · charged 16 · heroic-strike 14 · running 10 · finisher 7 · earthsplitter 7 · heroic-leap 3 | chain 35 · earthsplitter 29 · finisher 13 · heroic-strike 10 · charged 7 · running 4 · heroic-leap 3 |
| **Bow** | charged 49 · chain 34 · impaling-shot 8 · finisher 4 · storm-shot 3 · firepot 2 · running 0 | charged 47 · chain 26 · storm-shot 9 · impaling-shot 7 · running 4 · firepot 3 · finisher 3 |
| **Staff** | chain 29 · charged 20 · finisher 14 · running 12 · earthsplitter 11 · heroic-strike 10 · heroic-leap 4 · backing 0 | earthsplitter 28 · chain 28 · finisher 16 · charged 11 · heroic-strike 7 · running 5 · heroic-leap 4 · backing 0 |
| **Wand** | chain 62 · charged 21 · frost-breath 9 · finisher 3 · fire-blast 3 · inferno 2 · frost-nova 0 | chain 41 · charged 20 · frost-breath 13 · fire-blast 12 · inferno 7 · finisher 5 · frost-nova 1 · running 0 |
| **Daggers** | chain 29 · earthsplitter 18 · finisher 18 · heroic-strike 16 · running 11 · charged 5 · heroic-leap 4 | earthsplitter 51 · chain 15 · finisher 13 · charged 8 · heroic-strike 8 · running 3 · heroic-leap 2 |
| **Greatsword** | chain 48 · running 14 · charged 10 · heroic-strike 10 · finisher 9 · earthsplitter 5 · heroic-leap 4 | chain 40 · earthsplitter 13 · finisher 13 · heroic-strike 10 · charged 10 · running 10 · heroic-leap 4 |
| **Axes** | chain 33 · finisher 15 · heroic-strike 14 · running 13 · charged 12 · earthsplitter 8 · heroic-leap 4 | earthsplitter 30 · chain 28 · finisher 20 · heroic-strike 10 · charged 5 · running 4 · heroic-leap 3 |
