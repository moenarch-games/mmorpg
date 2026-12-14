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
| **Sword and shield** | 48 | 14 | 27 | 7 | 44 | 3 | 68 | 72 | 78 | 18 | **37** | 28.2 |
| **Bow** | 44 | 39 | 43 | 46 | 67 | 44 | 62 | 40 | 62 | 51 | **51** | 67.2 |
| **Staff** | 84 | 14 | 51 | 7 | 92 | 43 | 88 | 87 | 99 | 59 | **64** | 28.5 |
| **Wand** | 73 | 42 | 73 | 34 | 84 | 79 | 77 | 70 | 90 | 73 | **73** | 62.2 |
| **Daggers** | 57 | 4 | 11 | 1 | 48 | 9 | 88 | 76 | 80 | 16 | **38** | 26.8 |
| **Greatsword** | 94 | 7 | 73 | 4 | 92 | 56 | 95 | 97 | 99 | 69 | **70** | 27.3 |
| **Axes** | 39 | 18 | 14 | 4 | 14 | 6 | 52 | 58 | 40 | 9 | **22** | 26.7 |
| **Sword** | 30 | 11 | 12 | 8 | 25 | 0 | 39 | 47 | 52 | 13 | **21** | 27.0 |
| **Dagger** | 23 | 1 | 6 | 0 | 18 | 1 | 58 | 53 | 50 | 8 | **19** | 28.5 |
| **Mace** | 80 | 25 | 43 | 15 | 86 | 28 | 83 | 92 | 94 | 54 | **61** | 26.2 |

## Mirror matches

The same weapon and skill on both sides: player 1 starts on the south half of the floor, player 2 on the north. Neither should be favoured.

| | Player 1 wins | Player 2 wins | Draws | Seconds |
| --- | ---: | ---: | ---: | ---: |
| Sword and shield | 48 | 52 | 0 | 18.3 |
| Bow | 39 | 36 | 25 | 70.8 |
| Staff | 51 | 47 | 2 | 22.3 |
| Wand | 34 | 36 | 30 | 63.4 |
| Daggers | 48 | 52 | 0 | 19.7 |
| Greatsword | 56 | 42 | 2 | 19.7 |
| Axes | 52 | 48 | 0 | 17.6 |
| Sword | 47 | 53 | 0 | 17.3 |
| Dagger | 50 | 50 | 0 | 25.0 |
| Mace | 54 | 44 | 2 | 17.9 |
| **All** | **48** | **46** | 6 | 29.2 |

## Every weapon against the enemy groups

Wins in percent · seconds a fight lasts · health left after a win in percent. The creatures are level 6 (or the nearest their template allows) and fight on their skeletons as the demo's enemies do (#1916).

| | Three wolves | Two bandits | A brute | Two bandits and a brute |
| --- | ---: | ---: | ---: | ---: |
| **Sword and shield** | 100 % · 14 s · 68 % | 100 % · 12 s · 86 % | 100 % · 14 s · 87 % | 99 % · 23 s · 55 % |
| **Bow** | 6 % · 89 s · 92 % | 98 % · 34 s · 96 % | 0 % · 90 s · 0 % | 0 % · 89 s · 0 % |
| **Staff** | 100 % · 19 s · 69 % | 100 % · 16 s · 87 % | 100 % · 16 s · 94 % | 99 % · 28 s · 65 % |
| **Wand** | 88 % · 43 s · 95 % | 100 % · 22 s · 99 % | 100 % · 23 s · 100 % | 98 % · 42 s · 91 % |
| **Daggers** | 100 % · 11 s · 72 % | 100 % · 10 s · 86 % | 100 % · 12 s · 96 % | 100 % · 19 s · 64 % |
| **Greatsword** | 100 % · 15 s · 72 % | 100 % · 13 s · 96 % | 100 % · 15 s · 95 % | 100 % · 24 s · 74 % |
| **Axes** | 100 % · 14 s · 70 % | 100 % · 13 s · 86 % | 100 % · 14 s · 91 % | 100 % · 24 s · 59 % |
| **Sword** | 100 % · 15 s · 66 % | 100 % · 13 s · 85 % | 100 % · 14 s · 87 % | 97 % · 24 s · 55 % |
| **Dagger** | 100 % · 12 s · 71 % | 100 % · 11 s · 84 % | 100 % · 12 s · 95 % | 100 % · 19 s · 58 % |
| **Mace** | 100 % · 18 s · 65 % | 100 % · 15 s · 92 % | 100 % · 15 s · 95 % | 100 % · 26 s · 66 % |

## Where each weapon's damage came from

Shares of all the damage the weapon dealt as the row of the tables above, in percent: its chain's first two moves, its finisher, its move while running forward, backing off or in the air, its charged move, and each class ability by name.

| | Against fighters | Against the enemy groups |
| --- | --- | --- |
| **Sword and shield** | chain 42 · heroic-strike 15 · charged 15 · earthsplitter 9 · running 8 · finisher 7 · heroic-leap 4 | earthsplitter 35 · chain 30 · finisher 13 · heroic-strike 8 · charged 8 · heroic-leap 4 · running 3 |
| **Bow** | charged 51 · chain 33 · impaling-shot 8 · finisher 3 · storm-shot 3 · firepot 2 · running 0 | charged 53 · chain 21 · storm-shot 9 · impaling-shot 7 · firepot 4 · running 3 · finisher 2 |
| **Staff** | chain 28 · charged 19 · finisher 15 · earthsplitter 13 · heroic-strike 11 · running 10 · heroic-leap 4 · backing 0 | earthsplitter 31 · chain 23 · charged 16 · finisher 14 · heroic-strike 7 · running 5 · heroic-leap 4 · backing 0 |
| **Wand** | chain 62 · charged 22 · frost-breath 9 · fire-blast 3 · finisher 2 · inferno 1 · frost-nova 0 | chain 41 · charged 18 · inferno 13 · fire-blast 11 · frost-breath 10 · finisher 7 · frost-nova 1 |
| **Daggers** | chain 28 · earthsplitter 20 · finisher 18 · heroic-strike 16 · running 9 · charged 4 · heroic-leap 4 | earthsplitter 55 · chain 14 · finisher 12 · charged 8 · heroic-strike 7 · heroic-leap 4 · running 1 |
| **Greatsword** | chain 46 · running 14 · heroic-strike 13 · charged 11 · finisher 7 · earthsplitter 4 · heroic-leap 4 | chain 33 · charged 15 · earthsplitter 15 · finisher 12 · running 11 · heroic-strike 10 · heroic-leap 4 |
| **Axes** | chain 34 · finisher 17 · heroic-strike 14 · charged 11 · running 10 · earthsplitter 9 · heroic-leap 5 | earthsplitter 36 · chain 22 · finisher 17 · charged 9 · heroic-strike 8 · running 4 · heroic-leap 4 |
| **Sword** | chain 49 · heroic-strike 11 · charged 10 · finisher 9 · running 9 · earthsplitter 7 · heroic-leap 5 | earthsplitter 34 · chain 30 · finisher 13 · heroic-strike 9 · charged 7 · heroic-leap 4 · running 3 |
| **Dagger** | chain 39 · heroic-strike 16 · earthsplitter 15 · finisher 15 · charged 7 · heroic-leap 5 · running 4 | earthsplitter 54 · chain 16 · finisher 10 · charged 8 · heroic-strike 7 · heroic-leap 4 · running 1 |
| **Mace** | chain 47 · heroic-strike 12 · finisher 10 · charged 10 · running 9 · earthsplitter 8 · heroic-leap 4 | chain 33 · earthsplitter 23 · finisher 17 · charged 12 · heroic-strike 8 · heroic-leap 4 · running 4 |
