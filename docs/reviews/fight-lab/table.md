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
| **Spear** | Militia Spear | empty | warden | +1 stamina, +3 strength |
| **Maul** | Ironbound Maul | empty | warden | +2 stamina, +5 strength |
| **Great axe** | Woodsman's Great Axe | empty | warden | +2 stamina, +5 strength |

## Every weapon against every weapon

The row wins against the column, in percent of their fights. `All` leaves the mirror match out; `Seconds` is the mean length of the row's fights.

| | Sword and shield | Bow | Staff | Wand | Daggers | Greatsword | Axes | Sword | Dagger | Mace | Spear | Maul | Great axe | All | Seconds |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| **Sword and shield** | 61 | 71 | 29 | 39 | 49 | 11 | 65 | 69 | 76 | 12 | 14 | 4 | 8 | **37** | 24.4 |
| **Bow** | 12 | 2 | 10 | 6 | 23 | 13 | 18 | 8 | 18 | 4 | 8 | 21 | 18 | **13** | 73.4 |
| **Staff** | 84 | 59 | 57 | 34 | 95 | 37 | 92 | 94 | 95 | 55 | 31 | 19 | 22 | **60** | 25.7 |
| **Wand** | 24 | 14 | 30 | 8 | 43 | 24 | 31 | 22 | 41 | 18 | 26 | 22 | 25 | **27** | 73.9 |
| **Daggers** | 61 | 28 | 14 | 16 | 52 | 6 | 81 | 75 | 81 | 13 | 6 | 4 | 8 | **33** | 25.5 |
| **Greatsword** | 85 | 23 | 64 | 28 | 96 | 52 | 94 | 96 | 96 | 63 | 50 | 43 | 41 | **65** | 24.6 |
| **Axes** | 34 | 63 | 11 | 27 | 23 | 2 | 52 | 50 | 52 | 6 | 3 | 2 | 4 | **23** | 23.6 |
| **Sword** | 28 | 64 | 11 | 41 | 29 | 5 | 61 | 46 | 61 | 6 | 5 | 2 | 1 | **26** | 23.4 |
| **Dagger** | 31 | 24 | 9 | 11 | 25 | 4 | 63 | 41 | 51 | 7 | 2 | 2 | 2 | **18** | 26.2 |
| **Mace** | 81 | 84 | 46 | 56 | 86 | 37 | 97 | 92 | 91 | 47 | 19 | 30 | 40 | **63** | 22.0 |
| **Spear** | 92 | 56 | 83 | 53 | 98 | 53 | 96 | 95 | 94 | 77 | 45 | 40 | 44 | **73** | 23.1 |
| **Maul** | 94 | 23 | 75 | 23 | 96 | 64 | 99 | 99 | 100 | 74 | 65 | 55 | 53 | **72** | 24.4 |
| **Great axe** | 92 | 37 | 74 | 18 | 94 | 45 | 95 | 98 | 97 | 68 | 46 | 44 | 49 | **67** | 24.7 |

## Mirror matches

The same weapon and skill on both sides: player 1 starts on the south half of the floor, player 2 on the north. Neither should be favoured.

| | Player 1 wins | Player 2 wins | Draws | Seconds |
| --- | ---: | ---: | ---: | ---: |
| Sword and shield | 61 | 39 | 0 | 17.0 |
| Bow | 2 | 5 | 93 | 88.6 |
| Staff | 57 | 43 | 0 | 19.5 |
| Wand | 8 | 6 | 86 | 86.4 |
| Daggers | 52 | 48 | 0 | 19.0 |
| Greatsword | 52 | 47 | 1 | 15.9 |
| Axes | 52 | 47 | 1 | 16.6 |
| Sword | 46 | 54 | 0 | 15.8 |
| Dagger | 51 | 49 | 0 | 23.0 |
| Mace | 47 | 53 | 0 | 15.0 |
| Spear | 45 | 55 | 0 | 15.9 |
| Maul | 55 | 44 | 1 | 15.1 |
| Great axe | 49 | 51 | 0 | 16.1 |
| **All** | **44** | **42** | 14 | 28.0 |

## Every weapon against the enemy groups

Wins in percent · seconds a fight lasts · health left after a win in percent. The creatures are level 6 (or the nearest their template allows) and fight on their skeletons as the demo's enemies do (#1916).

| | Three wolves | Two bandits | A brute | Two bandits and a brute |
| --- | ---: | ---: | ---: | ---: |
| **Sword and shield** | 100 % · 13 s · 76 % | 100 % · 13 s · 90 % | 100 % · 12 s · 92 % | 99 % · 23 s · 59 % |
| **Bow** | 4 % · 89 s · 87 % | 100 % · 36 s · 95 % | 100 % · 26 s · 100 % | 57 % · 75 s · 62 % |
| **Staff** | 100 % · 18 s · 70 % | 100 % · 16 s · 90 % | 100 % · 14 s · 94 % | 100 % · 29 s · 66 % |
| **Wand** | 84 % · 45 s · 95 % | 100 % · 23 s · 98 % | 100 % · 23 s · 100 % | 97 % · 45 s · 85 % |
| **Daggers** | 100 % · 13 s · 66 % | 100 % · 10 s · 89 % | 100 % · 11 s · 95 % | 100 % · 20 s · 65 % |
| **Greatsword** | 100 % · 14 s · 80 % | 100 % · 12 s · 96 % | 100 % · 11 s · 99 % | 100 % · 22 s · 78 % |
| **Axes** | 100 % · 13 s · 70 % | 100 % · 13 s · 89 % | 100 % · 12 s · 92 % | 100 % · 24 s · 63 % |
| **Sword** | 100 % · 14 s · 74 % | 100 % · 13 s · 90 % | 100 % · 12 s · 90 % | 100 % · 24 s · 59 % |
| **Dagger** | 100 % · 12 s · 68 % | 100 % · 11 s · 88 % | 100 % · 11 s · 95 % | 100 % · 20 s · 60 % |
| **Mace** | 100 % · 16 s · 69 % | 100 % · 13 s · 94 % | 100 % · 12 s · 97 % | 100 % · 23 s · 72 % |
| **Spear** | 100 % · 16 s · 75 % | 100 % · 14 s · 92 % | 100 % · 12 s · 93 % | 100 % · 24 s · 73 % |
| **Maul** | 100 % · 14 s · 78 % | 100 % · 13 s · 96 % | 100 % · 11 s · 99 % | 100 % · 21 s · 78 % |
| **Great axe** | 100 % · 14 s · 80 % | 100 % · 12 s · 97 % | 100 % · 12 s · 99 % | 100 % · 22 s · 78 % |

## Where each weapon's damage came from

Shares of all the damage the weapon dealt as the row of the tables above, in percent: its chain's first two moves, its finisher, its move while running forward, backing off or in the air, its charged move, and each class ability by name.

| | Against fighters | Against the enemy groups |
| --- | --- | --- |
| **Sword and shield** | chain 40 · charged 20 · heroic-strike 14 · earthsplitter 8 · running 8 · finisher 6 · heroic-leap 4 | earthsplitter 34 · chain 27 · charged 13 · heroic-strike 10 · finisher 10 · heroic-leap 4 · running 3 |
| **Bow** | charged 56 · chain 30 · impaling-shot 8 · finisher 2 · storm-shot 2 · firepot 2 · running 0 | charged 51 · chain 20 · storm-shot 14 · impaling-shot 6 · finisher 4 · firepot 3 · running 1 |
| **Staff** | chain 25 · charged 23 · finisher 13 · earthsplitter 12 · running 12 · heroic-strike 11 · heroic-leap 4 · backing 0 | earthsplitter 30 · chain 22 · charged 16 · finisher 13 · heroic-strike 9 · running 6 · heroic-leap 4 · backing 0 |
| **Wand** | chain 56 · charged 27 · frost-breath 11 · fire-blast 2 · inferno 2 · finisher 1 · frost-nova 0 | chain 42 · charged 16 · inferno 14 · fire-blast 10 · frost-breath 9 · finisher 9 · frost-nova 0 |
| **Daggers** | chain 25 · earthsplitter 18 · finisher 15 · heroic-strike 15 · charged 12 · running 11 · heroic-leap 4 | earthsplitter 53 · chain 13 · finisher 11 · heroic-strike 9 · charged 8 · heroic-leap 3 · running 2 |
| **Greatsword** | chain 43 · running 16 · charged 16 · heroic-strike 12 · finisher 6 · heroic-leap 4 · earthsplitter 4 | chain 29 · charged 19 · earthsplitter 15 · running 12 · heroic-strike 10 · finisher 10 · heroic-leap 4 |
| **Axes** | chain 31 · charged 18 · heroic-strike 14 · finisher 14 · running 11 · earthsplitter 8 · heroic-leap 5 | earthsplitter 36 · chain 22 · finisher 16 · charged 11 · heroic-strike 8 · heroic-leap 4 · running 3 |
| **Sword** | chain 47 · charged 15 · heroic-strike 10 · running 9 · earthsplitter 7 · finisher 7 · heroic-leap 5 | earthsplitter 33 · chain 29 · charged 11 · finisher 11 · heroic-strike 9 · heroic-leap 4 · running 3 |
| **Dagger** | chain 34 · charged 16 · earthsplitter 14 · heroic-strike 14 · finisher 11 · running 6 · heroic-leap 5 | earthsplitter 55 · chain 15 · finisher 9 · charged 9 · heroic-strike 8 · heroic-leap 4 · running 1 |
| **Mace** | chain 43 · charged 15 · heroic-strike 11 · running 11 · earthsplitter 8 · finisher 8 · heroic-leap 4 | chain 30 · earthsplitter 24 · finisher 15 · charged 13 · heroic-strike 9 · running 5 · heroic-leap 4 |
| **Spear** | charged 27 · chain 24 · earthsplitter 14 · finisher 12 · running 10 · heroic-strike 9 · heroic-leap 4 · backing 0 | earthsplitter 31 · charged 21 · chain 19 · finisher 13 · heroic-strike 8 · running 5 · heroic-leap 4 · backing 0 |
| **Maul** | chain 40 · running 17 · charged 16 · heroic-strike 13 · finisher 6 · heroic-leap 4 · earthsplitter 4 | chain 29 · charged 19 · earthsplitter 14 · running 12 · heroic-strike 11 · finisher 10 · heroic-leap 4 |
| **Great axe** | chain 42 · running 17 · charged 14 · heroic-strike 13 · finisher 6 · heroic-leap 4 · earthsplitter 4 | chain 29 · charged 18 · earthsplitter 16 · running 13 · heroic-strike 11 · finisher 10 · heroic-leap 5 |
