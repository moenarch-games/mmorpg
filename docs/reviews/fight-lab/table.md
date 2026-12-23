# Fight lab: average bots

100 fights per pairing, starting 12 m apart, seed 1. A fight past 90 s, or one both sides fall in, is a draw. Fighters are level 6 in standard armour, fight with the items of their kit in hand, and start with full health and a full class bar, as every sandbox fight does.

## The kits

Each kit is the items in its fighter's hands, and the class whose slots it fights with. Stats are the items' own.

| | Main hand | Off hand | Slots | Item stats |
| --- | --- | --- | --- | --- |
| **Sword and shield** | Worn Shortsword | Worn Buckler | warden | none |
| **Bow** | Worn Shortbow | empty | ranger | none |
| **Staff** | Worn Staff | empty | warden | none |
| **Wand** | Worn Wand | empty | arcanist | none |
| **Daggers** | Worn Daggers | empty | warden | none |
| **Greatsword** | Outpost Greatsword | empty | warden | +2 stamina, +5 strength |
| **Axes** | Worn Hand Axes | empty | warden | none |
| **Sword** | Worn Shortsword | empty | warden | none |
| **Dagger** | Worn Dagger | empty | warden | +2 strength, +2 agility |
| **Mace** | Worn Mace | empty | warden | none |

## Every weapon against every weapon

The row wins against the column, in percent of their fights. `All` leaves the mirror match out; `Seconds` is the mean length of the row's fights.

| | Sword and shield | Bow | Staff | Wand | Daggers | Greatsword | Axes | Sword | Dagger | Mace | All | Seconds |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| **Sword and shield** | 53 | 17 | 18 | 10 | 42 | 2 | 57 | 64 | 73 | 23 | **34** | 28.1 |
| **Bow** | 52 | 41 | 50 | 44 | 63 | 47 | 58 | 44 | 67 | 50 | **53** | 67.3 |
| **Staff** | 78 | 16 | 55 | 6 | 92 | 22 | 85 | 93 | 98 | 55 | **61** | 29.1 |
| **Wand** | 78 | 42 | 81 | 34 | 84 | 82 | 84 | 70 | 84 | 79 | **76** | 60.9 |
| **Daggers** | 58 | 4 | 8 | 0 | 47 | 6 | 85 | 78 | 79 | 17 | **37** | 27.2 |
| **Greatsword** | 92 | 5 | 73 | 4 | 93 | 59 | 92 | 98 | 99 | 76 | **70** | 27.0 |
| **Axes** | 35 | 20 | 11 | 3 | 15 | 2 | 48 | 49 | 38 | 8 | **20** | 26.8 |
| **Sword** | 28 | 13 | 9 | 10 | 20 | 3 | 48 | 52 | 52 | 10 | **21** | 27.3 |
| **Dagger** | 37 | 2 | 2 | 0 | 19 | 2 | 64 | 48 | 51 | 8 | **20** | 28.9 |
| **Mace** | 79 | 22 | 45 | 12 | 85 | 27 | 92 | 89 | 91 | 48 | **60** | 27.0 |

## Mirror matches

The same weapon and skill on both sides: player 1 starts on the south half of the floor, player 2 on the north. Neither should be favoured.

| | Player 1 wins | Player 2 wins | Draws | Seconds |
| --- | ---: | ---: | ---: | ---: |
| Sword and shield | 53 | 47 | 0 | 18.7 |
| Bow | 41 | 34 | 25 | 71.0 |
| Staff | 55 | 44 | 1 | 21.6 |
| Wand | 34 | 36 | 30 | 63.8 |
| Daggers | 47 | 53 | 0 | 19.3 |
| Greatsword | 59 | 41 | 0 | 18.3 |
| Axes | 48 | 51 | 1 | 16.9 |
| Sword | 52 | 48 | 0 | 18.2 |
| Dagger | 51 | 49 | 0 | 25.5 |
| Mace | 48 | 48 | 4 | 19.9 |
| **All** | **49** | **45** | 6 | 29.3 |

## Every weapon against the enemy groups

Wins in percent · seconds a fight lasts · health left after a win in percent. The creatures are level 6 (or the nearest their template allows) and fight on their skeletons as the demo's enemies do (#1916).

| | Three wolves | Two bandits | A brute | Two bandits and a brute |
| --- | ---: | ---: | ---: | ---: |
| **Sword and shield** | 100 % · 14 s · 68 % | 100 % · 12 s · 86 % | 100 % · 14 s · 86 % | 99 % · 24 s · 57 % |
| **Bow** | 6 % · 89 s · 92 % | 98 % · 34 s · 96 % | 0 % · 90 s · 0 % | 0 % · 89 s · 0 % |
| **Staff** | 100 % · 19 s · 68 % | 100 % · 16 s · 87 % | 100 % · 16 s · 92 % | 99 % · 29 s · 67 % |
| **Wand** | 81 % · 45 s · 95 % | 100 % · 21 s · 99 % | 100 % · 23 s · 100 % | 98 % · 45 s · 90 % |
| **Daggers** | 100 % · 11 s · 72 % | 100 % · 10 s · 85 % | 100 % · 12 s · 96 % | 100 % · 19 s · 63 % |
| **Greatsword** | 100 % · 16 s · 71 % | 100 % · 13 s · 96 % | 100 % · 15 s · 95 % | 100 % · 24 s · 73 % |
| **Axes** | 100 % · 15 s · 69 % | 100 % · 13 s · 86 % | 100 % · 14 s · 93 % | 100 % · 24 s · 59 % |
| **Sword** | 100 % · 15 s · 67 % | 100 % · 13 s · 85 % | 100 % · 14 s · 87 % | 97 % · 25 s · 55 % |
| **Dagger** | 100 % · 12 s · 70 % | 100 % · 11 s · 84 % | 100 % · 12 s · 96 % | 100 % · 20 s · 58 % |
| **Mace** | 100 % · 19 s · 65 % | 100 % · 15 s · 91 % | 100 % · 15 s · 95 % | 100 % · 26 s · 65 % |

## Where each weapon's damage came from

Shares of all the damage the weapon dealt as the row of the tables above, in percent: its chain's first two moves, its finisher, its move while running forward, backing off or in the air, its charged move, and each class ability by name.

| | Against fighters | Against the enemy groups |
| --- | --- | --- |
| **Sword and shield** | chain 43 · charged 15 · heroic-strike 15 · earthsplitter 8 · finisher 8 · running 8 · heroic-leap 4 | earthsplitter 35 · chain 30 · finisher 13 · heroic-strike 8 · charged 8 · heroic-leap 4 · running 3 |
| **Bow** | charged 50 · chain 33 · impaling-shot 8 · storm-shot 4 · finisher 3 · firepot 2 · running 0 | charged 53 · chain 21 · storm-shot 9 · impaling-shot 7 · firepot 4 · running 3 · finisher 2 |
| **Staff** | chain 28 · charged 19 · finisher 15 · earthsplitter 12 · running 11 · heroic-strike 11 · heroic-leap 4 · backing 0 | earthsplitter 30 · chain 22 · charged 17 · finisher 14 · heroic-strike 7 · running 6 · heroic-leap 4 · backing 0 |
| **Wand** | chain 63 · charged 22 · frost-breath 9 · fire-blast 3 · finisher 2 · inferno 1 · frost-nova 0 | chain 42 · charged 17 · inferno 13 · fire-blast 11 · frost-breath 10 · finisher 7 · frost-nova 1 |
| **Daggers** | chain 29 · earthsplitter 19 · finisher 18 · heroic-strike 16 · running 9 · charged 5 · heroic-leap 4 | earthsplitter 55 · chain 14 · finisher 12 · charged 8 · heroic-strike 7 · heroic-leap 4 · running 1 |
| **Greatsword** | chain 47 · running 14 · heroic-strike 12 · charged 11 · finisher 7 · heroic-leap 4 · earthsplitter 4 | chain 33 · charged 16 · earthsplitter 15 · finisher 12 · running 11 · heroic-strike 8 · heroic-leap 4 |
| **Axes** | chain 34 · finisher 17 · heroic-strike 13 · charged 11 · running 11 · earthsplitter 9 · heroic-leap 5 | earthsplitter 36 · chain 23 · finisher 17 · charged 10 · heroic-strike 7 · running 4 · heroic-leap 4 |
| **Sword** | chain 50 · heroic-strike 11 · charged 10 · running 9 · finisher 8 · earthsplitter 7 · heroic-leap 5 | earthsplitter 33 · chain 31 · finisher 13 · heroic-strike 8 · charged 8 · heroic-leap 4 · running 3 |
| **Dagger** | chain 39 · heroic-strike 15 · finisher 15 · earthsplitter 15 · charged 6 · heroic-leap 5 · running 5 | earthsplitter 55 · chain 16 · finisher 10 · charged 8 · heroic-strike 7 · heroic-leap 4 · running 1 |
| **Mace** | chain 47 · heroic-strike 11 · charged 10 · finisher 10 · running 9 · earthsplitter 7 · heroic-leap 4 | chain 33 · earthsplitter 23 · finisher 17 · charged 12 · heroic-strike 8 · heroic-leap 4 · running 3 |
