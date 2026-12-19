# Over-the-shoulder movement, focus and aiming

> **Approved replacement (owner, 2026-12-12, [#1896](https://github.com/moenarch-games/mmorpg/issues/1896)).** [Four-slot fighting](#fresh-fighting-controls-1896) applies in Greyhaven, the Redbrand Depths and training. Earlier combat controls below apply only to scenarios that still use those rules.

## Fresh fighting controls (#1896)

At Greyhaven’s practice dummies, aim directly and use ordinary weapon attacks or offensive slots. The private range shows your fighter’s pose, resource and cooldowns. Healing, summons and traversal still go to the host.

The browser training yard opens the combat sandbox with all seven class kits and the sampled sword and wolf animations. Use the **Weapon** and **Shield** pickers or number keys to equip items and restart. An empty main hand gives you fists without class slots. Spears, mauls and greataxes have their own moves. A held item without moves cannot attack. See the [move tables](../content/fight/README.md) and Atlas 5.2.i1896.

Friendly spells prefer a valid selected ally, then an ally near the reticle, then the caster. Necromancer and Druid companions attack the last creature you hit and return to defending you when it dies or escapes. Both clients use the four slots when the zone projects a fight bar.

Ranged attacks against players use exact aim. Each move gives mouse and gamepad the same aim assistance against creatures. Nearby hostiles show health bars overhead even with Selected nameplates. **No enemy is ever selected**: a hostile move lands on what it physically hits and can see. You can select allies and interact with NPCs.

| Default input | Action |
| --- | --- |
| Free cursor | Click a friendly player, NPC or door to interact. Click the ground or an enemy to resume mouse look. Touch drags turn the camera. |
| Left mouse in mouse look | The weapon's basic chain; held, it keeps chaining; its last hit is a finisher. Attacking while running forward, backing off or in the air gives a different move. |
| Right mouse | Hold to charge the weapon's charged move, release to strike. Cancels a ground placement being held. Later: block with a shield. |
| Shift | Dodge roll, the only defence in the first step. |
| Space | Jump. |
| R, F, E, Q | The four class abilities, chosen from the class pool. Usable mid-chain. With a sword, mace or dagger, R is Shield Bash while a shield is worn and the weapon's own bash without one (Pommel Strike, Ram, Gouge). |
| G | Interact with an NPC, door or object, loot the nearest eligible corpse or skin it after looting. Your ally stays selected. |
| Gamepad X / left trigger | Hold X for the basic chain. Hold the trigger to charge and release it to strike. Disconnecting cancels the hold. |
| Gamepad D-pad | Use the four slots. Hold a placed slot to aim and release to cast. |
| Touch Attack / Charge | Hold for the basic chain or charged attack. Releasing Charge strikes. |
| 1 to 9, 0 (sandbox) | Equip a starter-grade weapon and start the fight again: sword and shield, bow, staff, wand, pair of daggers, two-handed sword, pair of axes, sword alone, one dagger, mace. |
| Escape | Game menu. |

- **Aim help belongs to the move.** *Exact* lands where the reticle points. *Magnet* marks the enemy nearest the reticle, bends the shot a few degrees to meet it and leads its movement, then flies straight. *Sticky* picks within a wider cone and follows its unit; ally spells use it.
- **Ground-placed moves** show a ring while held and cast on release. Connected clients use the movement predictor for terrain and cover. The zone checks the landing again on release.
- **Ally spells** go to the ally near the reticle, else to the caster. An ally selected by party frame or party key receives them wherever the caster looks, while in sight and range.
- **Pace.** No cast bars and no global cooldown. Basic hits fill the class bar; class abilities spend it.
- **Combos.** An ability cuts short a basic hit's recovery. A finisher or charged hit that lands opens a short window in which the ability slots glow and the next ability is its stronger version.
- **Enemy attacks.** A creature's wind-up pose announces an ordinary blow. A shape on the ground appears only for heavy, area and unblockable attacks.

Dropped: the held directional strike, the three-lane shield guard, random misses and crits on a landed hit, and blade and projectile clashes.

**Status:** the #650 shoulder camera, focus tracking, automatic facing and strafing (#665) and the [#636](https://github.com/moenarch-games/mmorpg/issues/636) mouse owner (see [Owner decisions of 2026-11-08](#owner-decisions-of-2026-11-08)) are implemented in both clients, pending real-client acceptance, and so is temporary manual aiming [#649](https://github.com/moenarch-games/mmorpg/issues/649) for the Rogue's Blasting Bomb (see [Manual bomb aim](#manual-bomb-aim-649)). Radial wheels [#653](https://github.com/moenarch-games/mmorpg/issues/653) are implemented in both clients as an option, also pending acceptance (see [Radial wheels as delivered](#radial-wheels-as-delivered-653)). Canonical decisions: [Decision Atlas](decisions/atlas.md), entries `5.2.i650`, `5.2.i649`, `5.2.i649-2`, and `5.2.i649-3`.

The first slice uses the existing camera and input bindings: mouse-look in free exploration (click the world to capture in browsers), left-click target switching, with no camera lock on a target and no Tab targeting since #1318 (#636; Escape is now the game menu). Native recaptures on clearing; browsers require a world click once Pointer Lock has been released. Touch drag and directional strike/guard input remain available. The radial wheels are off by default (Settings → Wheels).

## Camera and locomotion

There is **one continuous third-person, over-the-shoulder camera**, including exploration, focused combat and temporary aiming. It never switches into first person. The camera framing and mouse owner change with the player's state; the physical character stays in the same world.

The Fortnite-style framing (#787) starts **3.5 m behind the right shoulder**, looking almost horizontally along an offset aim line. The character sits to the left of the centred reticle, leaving the forward view clear. Both the eye and the look-at point carry the shoulder offset, so the free-look heading matches the horizontal direction through the reticle. The wheel adjusts the boom from **2 to 8 m**; looking up and down is available, with the existing vertical inversion and sensitivity settings. Terrain clearance and the adaptive indoor boom still pull the eye clear of the surroundings. Captured free look steers facing and A/D strafe; focus, held gestures, panels, chat and the game menu retain their existing mouse ownership and safe release behavior.

| | Free exploration (no combat focus) | Focused combat (selected opponent) | Temporary manual aiming |
| --- | --- | --- | --- |
| Camera | Shooter-like over-shoulder mouse look | Smoothly tracks the focused enemy, framing both player and target | Same shoulder camera, smoothly handed back to mouse-look aim |
| Cursor | Captured for looking when gameplay owns it; release for UI | Free cursor for abilities and interface | Aim/reticle cursor or captured look input according to the ability |
| Facing | Follows the mouse-controlled look direction | Automatically and continuously turns toward focused enemy | Temporarily follows the manual aim direction |
| W / S | Forward / backpedal | Approach / retreat while facing enemy | Forward / backpedal along aim direction |
| A / D | **Strafe** left / right | **Strafe** in character-local axes, naturally circling the enemy | Strafe left / right |
| Selection | No selection is needed to swing or use spatial attacks | Focus helps aim but does not guarantee hits | Previous focus identity is retained until changed or invalidated |

In focused combat, movement uses **character-local axes** while facing follows the enemy. Therefore pressing A or D moves sideways around the enemy without a special orbit-movement command. Rotating the camera must not silently redirect character strafing.

Since #1318 a target never locks the camera and Tab no longer selects: the focus described here is superseded, and a target is only a selection. Focus was a deliberate, persistent target choice, obtainable through the existing selection routes or an appropriate crosshair selection route while the mouse is captured. Switching focus updates facing and framing smoothly. Losing, clearing or invalidating focus returns to no-focus controls; it must not secretly select a replacement. Any manual UI interaction first releases captured pointer input safely.

Camera transitions preserve spatial continuity and the shoulder offset: avoid viewpoint teleportation, aim jumps, abrupt forced recentering, and rotation fights between focus tracking and free look. Smooth tracking should still be responsive enough for a moving enemy, with stable framing of both combatants. Large opponents may require framing adjustment; no new default camera system is implied.

### Movement feel (#1763)

How the keys turn into motion is tuning data, `content/feel/movement.json` ([TUNING.md](TUNING.md), Atlas `5.1.i1763`); the measured before and after is [docs/reviews/game-feel/](reviews/game-feel/README.md). On the ground the run reaches its 6.3 m/s in about 100 ms and stops in about 67 ms; turning up to a quarter at a run keeps the speed and takes the new way at once (a mouse turn never drifts), and a reversal starts again from rest. Backpedalling (S) runs at 62 % and pure strafing (A/D) at 90 %. In the air the velocity changes slowly, so a jump commits to its way. A jump pressed shortly before landing fires on landing, and one pressed just after walking off an edge still jumps. The dodge roll (F) evades hostile damage through the middle of its 0.6 s and a jump ends it from 433 ms on. The drawn body catches up with a snapped facing in about 50 ms while hits follow the facing itself, and the shoulder camera's pivot trails the body slightly (more in height, which softens the rise of a jump or a step) and never by more than 0.6 m; reduced motion keeps it on the body. The zone owns the walk, the jump and the roll; the predictor runs the same rules from the zone's state, so the feel never costs a correction.

## Attacks and ability targeting

**Ordinary attacks do not require a selected entity.** The existing [free-aim combat #517](https://github.com/moenarch-games/mmorpg/issues/517) already establishes an immediate sword swing along the character's facing, a physical hit arc/reach, multiple potential victims and an empty-air whiff. Focus supplies automatic direction for the same spatial attack; actual hits remain based on server-authoritative coverage, movement and obstacles. No camera-selected entity becomes an auto-hit.

Combos must work with or without focus. Running, backing and strafing can continue during compatible attacks; authored commitment, recovery and latest-valid input buffering still apply. Keep the existing Warden movement-dependent effects and hit-confirmed Heroic Strike → Shield Bash rules, including the authoritative struck-target identity for that particular combo ([#155](https://github.com/moenarch-games/mmorpg/issues/155), [#157](https://github.com/moenarch-games/mmorpg/issues/157)). Selecting another opponent does not rewrite a committed strike's actual hit or combo target.

An ability's targeting requirement belongs to **that ability**, for example:

| Targeting intent | Examples | Required selection? |
| --- | --- | --- |
| Spatial melee | Ordinary sword swing, ordinary spatial combo hit | No |
| Forward spatial / free shot | Bow shot, skill shot | No, unless that specific ability says otherwise |
| Selected entity | Explicitly target-bound heal, buff, tactical order, selected-target skill | Yes, or its declared self/default behavior |
| Self | Self-defense, self buff | No |
| Manual ground/arc aim | Grenade/bomb, aimed area spell | No; choose a point/direction manually |

The table classifies intended input semantics; it does not silently change all current spells, existing class kits, damage or balance. Preserve per-ability rules such as homing target-based projectiles versus freely moving projectiles (Atlas `5.2.71`). Under free aim (Atlas `5.2.i884`) a player's hostile ability aims at the selected unit when it lies inside that ability's aim cone (the swing arc for melee, 15° either side of the facing for ranged), in range and sight, and otherwise at the unit in front; a shot then turns and pitches to meet that unit's body but still flies freely, so it can be dodged. Only a combo follow-up's shot homes. A dedicated hold-key directional strike or guard may temporarily own mouse motion without moving the camera, per [#636](https://github.com/moenarch-games/mmorpg/issues/636), [#154](https://github.com/moenarch-games/mmorpg/issues/154), and [#156](https://github.com/moenarch-games/mmorpg/issues/156).

## Temporary manual aiming, such as a grenade

1. While focused on a wolf, press the grenade/throw ability. **Keep the wolf selected**.
2. Smoothly hand the same shoulder camera from target tracking to mouse-controlled free aim. Show a reticle and, for an arc throw, a predicted landing point/trajectory as a non-authoritative aid.
3. Strafe and aim normally within the ability's existing movement restrictions. The character temporarily faces the aim direction.
4. Deliberately confirm the throw; send an ordinary authoritatively validated ability intent. It may land away from the focused wolf and may miss or be obstructed.
5. Restore the previous focus, facing assistance, free cursor and target-framing camera smoothly. If there was no valid focus, return to mouse-look exploration instead.

### Throw confirmation (owner-approved)

Both interaction styles are available as configurable options for manually aimed grenades, using the existing input/settings system:

- **Default — hold to aim, release to throw:** holding the grenade ability enters shoulder-camera mouse aim; deliberate key release commits the throw. A quick tap can throw immediately along the current aim.
- **Alternative — press to aim, click to throw:** pressing the ability enters an armed aim state; an intentional left-click confirms the grenade.

A cancel, blur, blocking panel, device/remap/context change or refused throw must retire either style cleanly **without a phantom attack or stuck pointer capture**. Forced key release is never a deliberate throw. Neither style changes the existing immediate sword swing or automatically makes every skill held. This answers Atlas Question `5.2.i649-2` through Decision `5.2.i649-3` ([#649](https://github.com/moenarch-games/mmorpg/issues/649)).

## Pie and marking menus

**Implemented in both clients, not visually accepted** ([#653](https://github.com/moenarch-games/mmorpg/issues/653); Atlas `5.2.i653`, `5.2.i653-2`, `5.2.i653-3`; see [Radial wheels as delivered](#radial-wheels-as-delivered-653)). The design intent below stays the reference. A radial/pie menu is an optional fast command surface, especially useful as more combat and utility actions arrive. A practiced **marking-menu flick** lets a player choose an action by direction, keeping the number of dedicated hotkeys small.

Support **both** menu sources:

- **Fixed wheel:** user-configured slots referencing existing semantic actions (abilities, emotes, utility), with stable directions so muscle memory develops.
- **Context-sensitive wheel:** slots derived from supported actions for the current target/situation (NPC Talk/Trade, relevant object interaction, appropriate combat commands). Invalid or absent actions must not become fake client-side interactions.

A typical held gesture is **hold the menu action → show a compact wheel at screen center → move the mouse toward a sector → deliberately release to activate that action**. A short flick can select without waiting for animation. A central dead zone, Escape, losing focus or retiring the held input cancels without dispatch. A tap-to-open and click-to-confirm alternative, plus keyboard/gamepad access, can coexist with the same semantic action choices.

While the wheel owns mouse motion, the **same over-the-shoulder camera holds its current view**. Preserve any focused enemy and restore the previous captured/free cursor, camera mode and facing assistance when the wheel closes. An explicit menu gesture must not also turn the camera, swing a sword, guard or throw a grenade; reuse the existing `input-bindings` context/held lifecycle rather than creating conflicting hotkeys. The MMO simulation keeps running; the wheel is only a client-side command-selection aid.

**Combos:** selecting a combat action with a quick directional flick may serve as one input in an existing timed, authored combination. Repeated menu uses should be responsive enough to sequence actions, but server authority still decides attack timing, actual struck targets, hit confirmation and legal follow-up windows. Nested or multi-stroke gesture chains may be explored later; the first implementation should reuse the current action graph and avoid inventing a new combo engine.

### Companion controls

Necromancer and Druid companions follow the last enemy you damaged and defend you when there is no valid quarry. The clients discard retired pet commands when loading character bindings and keep the other remaps. List retired binding IDs in `retiredBindings` in the shared input catalog. For choices that only leave the fixed wheel, use `retiredSectors`. Both clients use these lists when importing earlier wheels.

### Radial wheels as delivered (#653)

Wheels are **off by default**: Settings → **Wheels** → *Radial wheels* turns them on (Atlas `5.2.i653-2`: an option, combined with the locked camera). Two held, rebindable keys open them from free look or focus, never during a strike or guard hold or an aim, nor over an open window:

- **T opens the fixed wheel.** Pick eight directions in Settings → Wheels, starting at north. West now defaults to interaction. A direction saved for enemy targeting, a manual pet order or a slot outside the current kit stays empty. The other directions keep their places.
- **K opens the context wheel.** A fighter gets the basic attack, current class slots, roll and interaction. You can also clear a selected ally. A selected NPC offers interaction, trade where available and clear target. Both wheels follow the current weapon and show empowered abilities during an opening.

The wheel appears around the screen centre while the **camera holds still** and a focused target stays focused; relative mouse motion lights the sector it points at (a 24 px dead zone in the centre). **Releasing the key out of the centre runs the lit action** (a quick flick needs no wait). A **tap** of under 250 ms in the centre keeps the wheel open: move toward a sector and **left-click** to run it, or click the centre to close it. **Right click**, a second press of the key, a held release in the centre, a window or menu, lost pointer lock or focus, death and a stun all close it **without an action**. The chosen action runs exactly as its own key would (a slot is used at once, like an action-bar click); the wheel never decides legality, cooldowns, hits or combo windows, and the zone validates every command. Native shows a vendor's wares in the NPC context, so *Trade* opens it there as *Talk* does. Both clients run the same rules: `mmorpg-client-model::pie_menu` and `mouse_owner` (the browser through `mmorpg-wasm`).

**Opt-in usage counters** (Settings → Wheels → *Count wheel use (playtest)*, off by default): opens, picks and cancels per wheel, and milliseconds spent under each mouse owner (free look, focus, strike, guard, aim, wheel), as readable JSON kept **only on this device** and never sent: native writes `wheel-usage.json` in the configuration directory (`$MMORPG_CONFIG_DIR`, otherwise the platform config dir) every 10 s and on exit; the browser stores it in local storage under `mmorpg.wheelUsage.v1` (view or copy it with the browser's storage tools). The counters are an opt-in setting in every build, an implementation choice pending owner confirmation of the "opt-in playtest build" in Atlas `5.2.i653-2`.

Not delivered yet: keyboard and gamepad sector selection (the wheel is mouse-driven), nested or multi-stroke chains, and real-client visual acceptance, including the combat follow-up demonstration of the issue.

## Owner decisions of 2026-11-08

These refine the sections above; where they differ, these win. Canonical entries: Atlas `5.2.i636` to `5.2.i636-6`, `5.2.i653-2`, `5.2.i679`, `5.2.i679-2` and `5.9.i680`.

**Left click selects and never attacks.** It confirms a free-targeted attack during an armed aim. **Q** is the instant basic swing. Directional gestures keep their own held inputs. **Right click cancels** a held strike, guard, aim or wheel without firing, and cancels a cast. **Escape is the game menu**: it closes an open panel first, and losing browser pointer lock opens the menu. This replaces the Escape cancels described above.

One owner holds the mouse at a time:

| Owner | Mouse motion | Left click | Right click |
| --- | --- | --- | --- |
| Free look | Camera and heading | Select under crosshair | Cancels a cast |
| Focus | Cursor; camera tracks target | Select or click UI | Cancels a cast |
| Strike or guard hold | Direction and lane | Nothing | Cancel, no attack |
| Manual aim | Aim | Confirm (click-to-throw style) | Cancel, no attack |
| Wheel | Pick a sector | Confirm (tap-to-open style) | Cancel, no action |

A wheel cannot open during a hold or aim. Stun, death and focus loss end the current owner without firing. Camera lock and free camera during a hold are both selectable, to compare in play. Wheels are an option alongside the locked camera. Mobile is frozen: no new touch work. Timed hitboxes and clashes are tracked in [#679](https://github.com/moenarch-games/mmorpg/issues/679), arena first, and netcode options in [#680](https://github.com/moenarch-games/mmorpg/issues/680).

**Implementation (#636).** Both clients run one state machine, `mmorpg-client-model::mouse_owner` (the browser through `mmorpg-wasm`'s `MouseOwners`). A held strike or guard reads relative mouse motion and keeps the capture free look had, so the cursor never jumps; Settings → Controls → "Camera during a strike or guard" selects **locked** (default for the comparison) or **free**. A click on empty world clears a focus, since Escape no longer does. The browser's game menu holds Resume, Settings and Characters; the native menu holds Resume, Settings and Quit game, as native has no in-session return to characters. The wheel owner gets its input from #653 ([Radial wheels as delivered](#radial-wheels-as-delivered-653)).

## Manual bomb aim (#649)

The Rogue's **Blasting Bomb** is the first ability that takes the temporary manual aim; Venom Flask, the knife and every other ability keep their immediate use. Pressing the bomb's key (or pad button) on any slot it sits on hands the mouse to the aim: the pointer is captured, the same shoulder camera leaves the focused target (which stays selected) and follows the mouse, the character faces the aim, and the reticle plus an orange ring show where the lob is expected to land: about 12 m ahead, or on the nearest attackable unit straight ahead within 15 m, as the zone arcs it. The ring is only an aid; walls, terrain and bounces are the zone's.

Settings → Controls → **Throw aim** picks how it throws (Atlas `5.2.i649-3`): **hold** (default) throws on the key's deliberate release, so a quick tap throws at once along the current aim; **armed** keeps aiming after the release and throws on a left click. Either way the client sends the ordinary ability use along the aimed facing, and the zone keeps the cost, cooldown, flight, landing and hits. Right click, a retired key, a menu or panel, a lost pointer lock or window focus, death, a stun, starting a cast or the bar no longer holding the bomb all end the aim without a throw. When it ends, the camera turns back to the kept focus and its free cursor returns; without a focus, free look continues. An action-bar click has no release and throws at once. Both clients run the same rule (`mmorpg-client-model::mouse_owner` and `manual_aim`).

## Action-bar rows (#294)

Keys 1–9 and 0 use the first ten action-bar slots; **Shift+1 to Shift+0** use slots 11–20, a second row of the bar in both clients for every class whose kit outgrows ten (Atlas `5.2.i294`). Shift is now only this modifier: the dodge roll moved to **F** (`5.2.i294-2`). Gamepad and touch reach of the second row stays out of scope until the wheels (#653).

## Sitting (#619)

`/sit` sits on the ground where you stand. E, with no NPC selected and no door in reach, takes the chair or bench place within 2.5 m (Atlas `5.4.i619`). `/sit` or E again stands you up; so do moving, jumping, damage, casting and attacking. A seat someone else holds refuses with "Someone is already sitting there."

## Hold-to-draw power shots (#607)

Aimed Shot and Piercing Shot draw while held, on whichever action-bar slot they sit, Shift row included (Atlas `5.2.i607`). A key, a gamepad button or a touch face held on them starts `Bow_Power_Draw` locally and keeps it drawn; **releasing it sends the shot**, the zone decides then, and `Bow_Release_Upper` plays. A tap fires at once from the partial draw. An action-bar click has no release to wait for and fires at once. Nothing here changes the abilities' cost, cooldown or damage, and no cast time is added: a release out of range or on cooldown is an ordinary refused cast.

The draw does not own the pointer, so free look keeps steering and a focused camera keeps tracking while it is held. Escape, a mouse click, losing focus or pointer lock, opening a panel or Settings, dying, a stun, starting a cast, the bar no longer holding the ability, or pressing another ability all drop the draw without firing; a superseded key's later release does nothing. A press while a panel is open or the ability cannot draw (a dead, stunned or casting viewer, an unlearned ability) is an ordinary use, and the zone answers it as before. Both clients run the same rule (`mmorpg-client-model`).

## Ownership and implementation order

1. **#650** — done: focus/no-focus over-shoulder camera, automatic facing, pointer capture and consistent strafing; browser and native parity.
2. **#636** — done: one mouse owner shared by both clients (`mmorpg-client-model::mouse_owner`), left click selects, Q swings, right click cancels, Escape opens the game menu; `input-bindings` keeps the keys and held lifecycle.
3. **#649** — done for the Blasting Bomb: temporary manual-aim override for one existing throwable, preserving focus and authoritative ability outcomes; extend only after the first playable throw feels correct.

The client owns camera framing, pointer capture and visual aim aids. `input-bindings` owns mapping/held lifecycle. `mmorpg-core` owns the authoritative facing/movement command interpretation, ability legality and spatial hits. `mmorpg-protocol`, local WASM and native/online must agree whenever a gameplay command changes. The renderer never determines damage or projectile impact.

The first acceptance journey is: **free-look strafe → focus a wolf → circle it while the camera tracks and mouse can click UI → swing/continue combo → temporarily aim a bomb away from the wolf → throw or cancel → return to the same focus → clear focus and look freely**. Verify the browser and native user-visible path, with a small state-transition regression test; do not add a second input or camera framework.
