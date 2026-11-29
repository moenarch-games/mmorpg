# First 30 minutes in Greyhaven

Playthrough review for [#985](https://github.com/moenarch-games/mmorpg/issues/985): one fresh level-1 Warden played from character creation to the first lead toward *Into Redbrand Hollow*.

## Build and client

- Browser client: the built `web/dist` on `main` `ae4dc970` plus this branch's fixes, local zone host (single player).
- Playwright Chromium 159, new headless mode, `--use-angle=gl`, RTX 3060 Ti, 1440 × 900, about 31 ms frames.
- Played with real input: W/A/S/D, mouse-look under Pointer Lock, H, Q, 1–5, E, B/C/V/L/M, R, and clicks on NPCs, dialogs and corpses. `__valeDebug` was used only to read state, to steer the walker toward waypoints and for a few overhead debug shots.
- Times are zone time. The world was held while the harness was thinking, so they measure active play, including short reading pauses.

## Timeline (fresh Warden "Wayfarer")

| Time | Milestone |
| --- | --- |
| 0:40 | Accepted *The Wolfrun Cart* from Marshal Elden |
| 1:11 | Wolfrun Woods discovered at the foot of the climb |
| 1:27 | First wolf fight |
| 2:14 | 3/3 supply sacks |
| 2:48 | Turned in at Hilda: level 3, Worn Boots |
| 3:12 | Read the smith's Hollowpine Boar-Spear recipe |
| 3:41–3:44 | Mined two ore veins (4 Iron Ore) |
| 4:38 | First boar skinned |
| 4:55 | **Died** to the wolf pack beside the boar (had not rested); released at the graveyard |
| 6:07 | Second boar skinned |
| 6:14 | *Cut Sacks, Red Rags* evidence 3/3 |
| 7:05 | **Crafted and equipped the Hollowpine Boar-Spear** |
| 7:30 | Millbrook Farm discovered |
| 7:42 | *The Missing Farmhand* turned in: level 4 |
| 10:51 | Marauder group of three, won at 76/105 HP |
| 11:24 | Marauders 8/8 |
| 11:49 | Turned in: Padded Trousers |
| 11:55 | Page reload, persistence check |
| 13:00 | Stillwater Lake discovered |
| 14:53 | *Scout the Lake* turned in: level 5; *Mirefin Menace* accepted as the lead toward *Into Redbrand Hollow* |

The scripted route reaches level 5 in about 15 minutes of active play. A human player who reads every dialog, explores and rests will take noticeably longer, so the 20–35-minute window is plausible but was not measured.

**Persistence after the reload:** every field was identical. That covers active quests and objective progress, completed quests, discoveries, bags, the crafted spear and the boots equipped, XP, copper, mastery, HP and position. Osric re-offered nothing and no reward was duplicated. The crafting route is optional: the story quests never asked for the spear.

## Frames

Opening: no quest yet, the hint says to look for "!", but Marshal Elden stands behind the spawn.

![Spawn at Greyhaven Outpost, facing away from the Marshal](opening.jpg)

World map at the start and after Stillwater Lake (the starting area is not counted, so four named places read as 3 / 26):

![World map, nothing discovered](map-start.jpg)
![World map with Wolfrun Woods, Millbrook Farm and Stillwater Lake discovered](map-progress.jpg)

The Wolfrun cart, the first quest's clue:

![Approach to the Wolfrun cart](wolfrun-cart.jpg)

Gathering: an iron vein below the Wolfrun Climb. The refusal "Sheathe your weapon to interact" shows only in chat.

![Ore vein, refusal in the chat log](ore-vein.jpg)

Death beside the boar, and the crafted Hollowpine Boar-Spear equipped:

![Dead beside the skinned boar, wolves approaching](death.jpg)
![Character sheet with the Hollowpine Boar-Spear and Worn Boots](crafted-spear.jpg)

Group fight with three Field Marauders at Millbrook Farm:

![Three marauders around the Warden in the fields](group-fight.jpg)

Next lead: Marshal Elden's offers after *Scout the Lake*:

![Marshal Elden's quest list after level 5](next-lead.jpg)

The Wolfrun Climb soft-lock:

![Character hanging airborne against the cliff above the Wolfrun Climb landing](wolfrun-climb-stuck.jpg)

## Fixed on this branch

1. **A character saved during its global cooldown could never enter again.** Entry failed with "player ability state is out of range": admission checked the record's remaining global cooldown against a total of 0. Hit for real after leaving mid-fight. Test: `recovery::a_character_saved_during_its_global_cooldown_enters_again`.
2. **A stale NPC selection swallowed E** (#1252's ladder). NPCs stay selected after talking or trading, so E at an ore vein did nothing for the rest of the walk. A selected NPC now takes its step only within talk reach; out of reach it comes last, before but never instead of the nearest NPC.
3. **Quest directions.** *Scout the Lake* said "south-east" (the lake has been north-west since #644). *The Hamlets* said "north" (the hamlets are south).

## Observed, not fixed

- **Soft-lock on the Wolfrun Climb landing** (no open owner). After a jump against the cliff past the landing's north edge the character hangs "Airborne" at about (-4664, 716, -2025) in core units, and no input moves it. It survives a reload. Placing a player at that point reproduces it deterministically in core. Honest jump variants did not reproduce it. Area owner was #423 (closed).
- **V hits the same stale selection** (#1252). With a non-vendor NPC selected, V answers "No vendor nearby" beside the smith. A web test pins "never redirect trade", so it was left as is. Clicking an NPC under Pointer Lock (centred click) did not open its shop or dialog.
- **Quiet feedback** (#917): the E refusal "Sheathe your weapon" shows only as a chat line; mining shows no visible message; crafting says just "Purchased."; skinning a second corpse needs a precise click, because Loot keeps the previous corpse selected, and E is silent otherwise.
- **Opening orientation** (#984): the spawn faces away from Marshal Elden; no "!" is on screen until the player turns around.
- **Character select after a reload** preselects the first character (Aelric), not the one last played.
- **Stillwater's east bank is a one-way drop for swimmers** (#1343). Only the south-west beach let the character out.

## Not verified

Native client; the optional 30–45-minute free exploration; *Into Redbrand Hollow* itself; a human-paced (unscripted) timing.
