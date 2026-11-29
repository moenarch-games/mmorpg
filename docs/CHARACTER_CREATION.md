# Character creation MVP

The browser demo supports a local character roster for testing the character-selection and world-entry flow without pretending that the browser owns authoritative MMO accounts.

## Creation flow

From **Choose your character**, select **Create character**. Creation is a three-step journey:

1. **Choose your class:** Warden, Ranger, Arcanist, Necromancer, Rogue, Cleric, or Druid.
2. **Shape your character:** Male or Female presentation, face, hair, headwear, and the available physique options.
3. **Begin your story:** enter a 2–24 character name, review the choice, and create the character.

Back and Continue move between steps without discarding the draft, and stay in view at the bottom of the panel however long the appearance step grows. Enter on a class or sex choice continues like Continue, and each step focuses its own choice, so the whole flow runs from the keyboard: Enter, Enter, the name, Enter. A gamepad walks it too (#1331): on the roster the d-pad steps through the characters and Start enters the world; while creating, the d-pad steps through the current step's classes or sexes, A continues and B goes back a step; B on the first step asks "Discard this character?" (A discards, B stays), and Escape still cancels outright. On the name step a pad in use gets an on-screen keyboard (Atlas 6.4.i1331-3): the d-pad or left stick moves over the keys, A types, B deletes (and goes back a step once the name is empty), and Done or Start creates the character, saying what the name still needs. A second page holds accented letters, Shift toggles capitals (on for each word's first letter), and a key the shared name policy could never accept (a leading space, apostrophe or hyphen, a 25th character) is refused with the reason. A physical key press hides the on-screen keyboard and types into the name field as before. On the roster X opens **Appearance** and Y **Equipment** (X opens Appearance while creating too); in an open section the d-pad walks its controls, left and right change a face select or a physique slider, A presses a button and B closes the section. All of these are rebindable browser-only actions. A draft that switches to a body which cannot draw its headwear or hair (the female figure has no Ranger cap, iron helm, buzzed or parted hair) takes the first one it can draw instead; a saved character keeps its choice, shown disabled. Creation stays on the character turntable; it does not enter Greyhaven. The selected figure loads and shows before any of the world (#1331): the page builds the world and starts the inn, area art and kits only once the figure is on the stage, and the world then prepares in the background while the player makes their choices; Enter World waits for the figure. Downloaded assets are already persisted by the versioned Pages Cache Storage worker; localStorage is for character records, not large model files.

The 3D preview updates before creation and remains rotatable. Class changes update the starter equipment and main-hand presentation: Warden uses a sword, Ranger a bow, and Arcanist a staff. Sex changes the presentation frame only; it does not change gameplay statistics. Physique (#633, Atlas 5.1.i633) is the one appearance choice with a stat effect: eleven sliders in the durable character record, of which only frame, muscularity, body fat, shoulder width and height change maximum health and melee damage, by at most ±2 % each, computed in `mmorpg-core`. The browser edits it in the Appearance section (#634, Atlas 5.1.i634): six presets, the five Build sliders and a live preview of both modifiers as signed percentages with the ±2 % cap, all computed by `mmorpg-core` through `mmorpg-wasm`. Edits are a preview until **Confirm physique** saves them (into the stored record, or for a never-played character until its first entry creates the record); **Cancel** restores the saved values, and reopening shows them. The body draws the real targets supported by the loaded base (#635, Atlas 5.1.i635-2), as detailed below. Online and Battle Royale play do not carry physique yet.

The collapsible **Appearance** section joins the Create form while drafting: headwear, hair, hair colour and one select per face feature (#411) the Ranger bundle's `humanoid-appearance.face` offers (face shape, eyes, nose, mouth), each applied as morph-target weights on the real preview. **Close-up** frames the head, where eyes, nose and mouth read; at gameplay distance mainly the face shape shows. If the loaded bundle carries no face morphs for its drawn entry, the selects are absent, the editor says so and the base face is drawn. **Create** keeps the drafted appearance as the new character's own and saves it. Faces are cosmetic and local: they show on the viewer's own in-world model only; other players keep the bundle default, and the command wire is unchanged. The native client has no appearance editor (hair, headwear or face).

The expanded physique path (#635, Atlas 5.1.i635-2) selects the actual male/female base and reads available
shape controls from its descriptor and loaded morph targets. The male base supports ten controls
(no bust target); the female supports all eleven. The existing preview, confirmation and saved
local-world look use those real targets. Female face compositions remain editable through the
same feature selects and save. Unavailable hair/headwear choices stay saved and disabled.
See the [current renderer and clothing capability table](RANGER_ASSETS.md#player-physique-635)
for supported outfits and the unchanged native/online average-physique fallback.

Created characters start at level 1 in Greyhaven Outpost. The original Aelric Stormward preview remains a built-in level-18 character. **Enter World** spawns a new level-1 unit in the local WASM zone host and chooses the character's class and sex with `ChooseClass` as its first command, so the zone grants that class's resource and abilities. The preview's level stays presentation.

## Local identity and persistence

Created characters receive stable local IDs such as `local-1`. The browser stores only the created roster in the versioned `mmorpg.offline-roster.v1` record; the built-in character is not duplicated into storage.

Each character ID owns its own appearance save key. Every appearance change on a stored character is saved at once (#1331, Atlas 6.4.i1331); there is no Save button, and the line under the Appearance section says what was saved. Without browser storage the change lasts for this visit and that line says so. Selecting a character, including after a reload, restores its saved appearance. The save is `schemaVersion` 2, adding `appearance.face` (feature id → option id); version 1 saves (hat and hair only) still load with the default face. Played progress is kept in the character's durable record; see [save/load](SAVE_LOAD.md). A character ID that still has a stored character entry, an appearance save or a legacy offline checkpoint is never reissued to a new character.

Roster parsing fails closed for unsupported schemas, malformed records, duplicate IDs, duplicate names (including the built-in character), invalid class/sex values, excessive slots, and oversized data. If roster storage is unavailable or corrupt, the existing bytes are not silently replaced; newly created characters remain session-only.

## Authority boundary

This is local browser-demo state. It does not add account creation, durable multiplayer character records, inventory authority, or server-side character persistence. Those remain future server-owned boundaries (#30 owns the durable character record; #40 composes it with zone/world checkpoints for demo save/load). The feature does not change `mmorpg-core`, `physics-engine`, `game-server`, or control-plane authority.
