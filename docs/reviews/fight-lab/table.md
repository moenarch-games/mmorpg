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

Wins in percent · seconds a fight lasts · health left after a win in percent. The creatures are level 6 (or the nearest their template allows) and fight by their earlier rules.

| | Three wolves | Two bandits | A brute | Two bandits and a brute |
| --- | ---: | ---: | ---: | ---: |
| **Sword and shield** | 100 % · 16 s · 49 % | 100 % · 13 s · 73 % | 100 % · 14 s · 68 % | 97 % · 23 s · 44 % |
| **Bow** | 1 % · 90 s · 82 % | 36 % · 75 s · 75 % | 0 % · 90 s · 0 % | 0 % · 45 s · 0 % |
| **Staff** | 100 % · 21 s · 50 % | 100 % · 17 s · 71 % | 100 % · 17 s · 81 % | 99 % · 30 s · 49 % |
| **Wand** | 74 % · 50 s · 95 % | 91 % · 36 s · 84 % | 82 % · 38 s · 99 % | 20 % · 67 s · 50 % |
| **Daggers** | 98 % · 16 s · 47 % | 100 % · 11 s · 77 % | 100 % · 13 s · 83 % | 100 % · 19 s · 40 % |
| **Greatsword** | 100 % · 16 s · 65 % | 100 % · 13 s · 73 % | 100 % · 15 s · 82 % | 100 % · 22 s · 50 % |
| **Axes** | 100 % · 17 s · 49 % | 100 % · 14 s · 71 % | 100 % · 16 s · 64 % | 96 % · 24 s · 39 % |
| **Sword** | 100 % · 18 s · 50 % | 100 % · 13 s · 71 % | 100 % · 15 s · 67 % | 99 % · 23 s · 42 % |
| **Dagger** | 99 % · 17 s · 46 % | 100 % · 11 s · 77 % | 100 % · 12 s · 82 % | 100 % · 19 s · 38 % |
| **Mace** | 100 % · 19 s · 60 % | 100 % · 16 s · 69 % | 100 % · 16 s · 76 % | 99 % · 25 s · 46 % |

## Where each weapon's damage came from

Shares of all the damage the weapon dealt as the row of the tables above, in percent: its chain's first two moves, its finisher, its move while running forward, backing off or in the air, its charged move, and each class ability by name.

| | Against fighters | Against the enemy groups |
| --- | --- | --- |
| **Sword and shield** | chain 42 · heroic-strike 15 · charged 15 · earthsplitter 9 · running 8 · finisher 7 · heroic-leap 4 | chain 35 · earthsplitter 31 · finisher 13 · heroic-strike 9 · charged 6 · running 3 · heroic-leap 3 |
| **Bow** | charged 51 · chain 33 · impaling-shot 8 · finisher 3 · storm-shot 3 · firepot 2 · running 0 | charged 47 · chain 26 · storm-shot 9 · impaling-shot 7 · running 4 · firepot 3 · finisher 3 |
| **Staff** | chain 28 · charged 19 · finisher 15 · earthsplitter 13 · heroic-strike 11 · running 10 · heroic-leap 4 · backing 0 | earthsplitter 29 · chain 28 · finisher 16 · charged 11 · heroic-strike 8 · running 5 · heroic-leap 3 · backing 0 |
| **Wand** | chain 62 · charged 22 · frost-breath 9 · fire-blast 3 · finisher 2 · inferno 1 · frost-nova 0 | chain 40 · charged 23 · frost-breath 13 · fire-blast 11 · inferno 8 · finisher 5 · frost-nova 1 |
| **Daggers** | chain 28 · earthsplitter 20 · finisher 18 · heroic-strike 16 · running 9 · charged 4 · heroic-leap 4 | earthsplitter 53 · chain 15 · finisher 12 · heroic-strike 8 · charged 7 · running 2 · heroic-leap 2 |
| **Greatsword** | chain 46 · running 14 · heroic-strike 13 · charged 11 · finisher 7 · earthsplitter 4 · heroic-leap 4 | chain 41 · finisher 13 · earthsplitter 13 · charged 10 · heroic-strike 9 · running 9 · heroic-leap 4 |
| **Axes** | chain 34 · finisher 17 · heroic-strike 14 · charged 11 · running 10 · earthsplitter 9 · heroic-leap 5 | earthsplitter 32 · chain 27 · finisher 20 · heroic-strike 9 · charged 5 · running 4 · heroic-leap 3 |
| **Sword** | chain 49 · heroic-strike 11 · charged 10 · finisher 9 · running 9 · earthsplitter 7 · heroic-leap 5 | chain 35 · earthsplitter 29 · finisher 13 · heroic-strike 9 · charged 6 · running 4 · heroic-leap 4 |
| **Dagger** | chain 39 · heroic-strike 16 · earthsplitter 15 · finisher 15 · charged 7 · heroic-leap 5 · running 4 | earthsplitter 54 · chain 17 · finisher 10 · charged 8 · heroic-strike 7 · heroic-leap 3 · running 2 |
| **Mace** | chain 47 · heroic-strike 12 · finisher 10 · charged 10 · running 9 · earthsplitter 8 · heroic-leap 4 | chain 37 · finisher 19 · earthsplitter 19 · heroic-strike 10 · charged 6 · running 5 · heroic-leap 3 |
