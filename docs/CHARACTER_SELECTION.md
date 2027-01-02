# Character selection — approved layout

Product decision: [Decision Atlas 6.4.4](decisions/atlas.md). This document specifies the user-visible character-selection layout; it does not change server authority, persistence contracts, or gameplay.

![Approved character-selection layout schematic](images/character-selection-layout.svg)

The schematic is the **structural reference**. The approved cinematic Greyhaven mockup defines the dark-fantasy atmosphere, restrained gold accents, readable contrast, and upgraded humanoid presentation. Illustrative concept artwork is **not** a shippable asset or proof that distinct class/sex models already exist.

## One front end in both clients

The browser and the native client draw the same selection screens from one description in
`mmorpg_client_model::front_end` (the browser reads it through `mmorpg-wasm`):

- **Mode tabs** above the heading choose what to play. **Greyhaven Vale** opens the
  **Characters** screen below: it shapes a lasting character (roster, appearance).
  **Battle Royale** opens the **Loadout** screen: it picks only what one match needs and changes
  no roster character (see [BATTLE_ROYALE.md](BATTLE_ROYALE.md)). A platform that cannot play a
  mode yet shows its tab disabled with the reason (the native client has no arena).
- The heading, tagline, class names, roles and descriptions, and the game menu's entries
  (Resume, Settings, then **Characters** or **Change loadout** in the browser, **Quit game**
  natively, which claims its character for the whole session) come from the same module.
- Colours, corner radii, spacing, text sizes and motion timings come from
  `content/ui/theme.json`: the browser build turns it into `--ui-*` CSS custom properties,
  the native client into egui visuals (`ui/theme.rs`). Change the look of both there. Its
  `game` section is the in-game HUD palette both clients draw (#1590): floating combat text,
  resource and cast bars, chat channels and name dispositions, as `--ui-game-*` properties.
- **The logo opens the game.** `content/ui/logo.json` defines the Greyhaven crest (a double
  ring, the vale's peaks, the keep and the waystone gem) and its opening timeline. The browser
  writes it as inline SVG into `index.html` at build time (`web/scripts/ui-logo.ts`, with the
  theme and `src/splash.css` in the head), so the splash paints before any script loads; the
  native window paints the same shapes with egui (`ui/splash.rs`, `mmorpg_client_model::logo`).
  The crest draws on, the gem lights, the title settles, and after about 3.3 s the splash
  dissolves into the selection screen; a click (or, in the browser, a key) skips it, and reduced
  motion shows the finished crest, then fades. The browser's stage loader turns its arc around
  the same crest. In the browser the splash stays until the game's script runs, says that it is
  loading, and offers a reload when the script cannot be downloaded or started. The page then opens
  on the mode its address names; `front-end.ts` holds the tabs' words until the module arrives.
- **Loading shows its progress.** Under the crest the browser counts the download of the game's
  module in percent (`web/src/stage-loader.ts`). After 15 s without a byte it says that the download
  has stalled; a download that fails says so, with the browser's reason and a **Reload the page**
  button. A return visit reads the stored module and counts nothing.
- **The stage shows only the real character.** The browser veils its stage with a turning
  gold sigil ("Preparing your character…") until the real model can stand there in its class
  outfit (at most 1.5 s more for the outfit), then lifts the veil; there is no stand-in figure.
  If the model fails to load, the stage says so and offers a reload. WebGL 2 reveals the joined world once the viewer has a posed figure, including when a different character was selected after the stage first appeared. The native client
  draws its own stage and loads nothing of the zone until Enter World
  ([NATIVE_CLIENT.md](NATIVE_CLIENT.md)).

## Desktop layout

- **Left / main:** Large real 3D character preview with existing drag, keyboard, left/right and reset rotation controls. The character and camera receive the space; explanatory chrome stays minimal.
- **Right / controls:** Three **independently collapsible** sections in order: **Characters**, **Appearance**, **Equipment & Loadout**. Each header is a real button with a visible chevron and accessible expanded state.
- **Below preview, left:** One compact continuation panel: last known area (e.g. **Greyhaven Outpost**), brief **Continue where you left off** text, and a prominent but not oversized **Enter World** button.
- **Secondary:** Retain functional **Settings** and development-only online-mode affordance without creating a competing large card.
- **Absent:** The **Selected character** card, **Destination** section, destination selector and **Choose where to enter the world** prompt.

The UI identifies the selected character through the highlighted roster row and actual 3D preview rather than repeating a large name card.

## Accordions and selection behavior

| Section | Initial | Expanded contents | Collapsed contents |
| --- | --- | --- | --- |
| Characters | Expanded | Roster rows (portrait or initials fallback, name, level/class), create-character action, existing status/error feedback | Header and optional count/selected-name summary |
| Appearance | Collapsed | Headwear, hair, face and cosmetic body-shape choices; immediate 3D preview update; appearance saves on every change (Atlas 6.4.i1331) | Current appearance summary |
| Equipment & Loadout | Collapsed | Existing six-slot equipment preview moved from removed character-details card | Concise equipment summary |

A section-header click/tap toggles **only that section**. Collapse does not mutate character, appearance, equipment, saves, or preview yaw. Use a real disclosure element or a header button with aria-expanded, aria-controls, visible focus and keyboard operation. Keep relevant loading/errors announced; never intercept text editing or browser-reserved shortcuts.

Selecting a roster entry updates preview, appearance, equipment, resume label and Enter World target together. Character creation keeps the present form and rotating preview; the continuation action is hidden or disabled while creating a character. Do **not** display an inert Edit loadout control: the selection equipment view stays read-only until real editing is supported.

## Continuation, not destination choice

- **Enter World resumes the selected character at its saved location** through the existing zone-entry, character lease and restoration path. A first-time character uses the existing default spawn. The user cannot select a spawn location on this screen. A character whose home is another start zone than the page hosts reads **Open Isendale** there and opens that zone's page (#2117, [BROWSER_CLIENT.md](BROWSER_CLIENT.md#where-the-local-world-starts)); the start itself is chosen once, at creation.
- The panel's area label is **read-only**, derived from committed character/area data when available, and never falsely hardcoded as Greyhaven Outpost for a character saved elsewhere. If location cannot be shown reliably, use a neutral continuation label.
- Preserve existing loading, disabled, error and online-development join behavior. The selection UI never writes authoritative location, introduces its own spawn selection or invents a second persistence model.
- Keep browser demo world and per-character checkpoints, cross-tab exclusion, and restore behavior described in [SAVE_LOAD.md](SAVE_LOAD.md). Keep creation in [CHARACTER_CREATION.md](CHARACTER_CREATION.md).
- Correct outdated selection text claiming world progress does not save.

## Real character preview / ownership

The selection preview in web/src/main.ts still constructs box, cylinder and sphere nodes; the in-world browser renderer already loads real skinned units with Three.js from web/src/world/units/quaternius-units.ts. Reuse the **existing approved packaged humanoid and loader/instance path** for the selection turntable. If necessary, extract only the narrow shared model-instantiation seam rather than duplicating a glTF parser, animation engine, asset manager or renderer. The render mesh/preview pose never affects gameplay authority.

Atlas 6.3.7 deliberately permits one Ranger humanoid across class/sex choices while other approved bundles are missing. **Newer models** means using the real existing asset in selection, not inventing or hardwiring unapproved class/sex variants. Update to the rolling bundle under [#272](https://github.com/moenarch-games/mmorpg/issues/272) only when adoption is actually required for this visible slice. Retain a deliberate loading/failure fallback; avoid additional upstream prerequisites.

Existing browser edit surfaces: web/index.html; web/src/main.ts; web/src/character-selection-layout.css and web/src/styles.css; character-selection, character-roster, character-customization, character-turntable, and the existing imported-unit path. Preserve stable IDs/semantics used by the current browser smoke tests. Native remains wgpu/winit; any later native-screen parity is separately reconciled, not implemented as a browser webview.

## Acceptance for the implementation issue

- Real browser screen reflects the two-column schematic with the approved mood, and displays an actual in-game humanoid instead of the primitive-only preview. Rotation visibly works.
- Characters start expanded, Appearance and Equipment collapsed; independently toggle by pointer and keyboard without changing character/saves. Switching characters updates correct preview and continuation target.
- Headwear choice works and saves on change; equipment preview is correct and read-only. Creation and Settings remain functional.
- **Enter World** resumes the existing saved character/location, or the existing first-entry spawn; no destination selection. Loading and errors remain honest.
- On desktop and mobile viewports, controls are reachable, focus is visible, and no horizontal overflow hides the primary action. Capture one real browser screenshot of the result.
- Extend a relevant existing regression path (web/tests/character-selection.test.mjs or scripts/smoke-browser.py), then use the narrow happy-path check mandated by AGENTS.md. No new test framework, extra ratchet or full-suite gate by default.
