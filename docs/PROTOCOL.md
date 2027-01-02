# Zone snapshot protocol

All multibyte fields are big-endian. Integers are unsigned unless marked `i8`/`i16`/`i32`. Simulation positions use 100 units per metre; velocities use units per tick at `TICK_HZ` (60 Hz, #379). Ticks and content revisions are 64-bit values; browser decoders retain them as `bigint`.

A yaw or facing is a `u16`: 65 536 steps are one full turn. Yaw 0 faces +Z and increasing yaw turns toward +X, so the facing direction is `(sin yaw, cos yaw)` in XZ. A character's right is the direction of `yaw − 90°`; facing +Z, right is −X.

## Session envelope

Commands and projections travel inside the pinned `game-server` session frames (protocol version 3), which `game-server` owns. A client datagram is a command frame `[version = 3, kind = 1, sequence: u32, length: u16, payload]`. A host datagram is a snapshot frame `[3, kind = 2, tick: u64, state hash: u64, length: u16, payload]` whose FNV-1a hash covers tick, payload length and payload, or one fragment of such a frame (kind 4, see [Datagram byte budget](#datagram-byte-budget)). The welcome is the host's first unidirectional stream: 46 bytes carrying player ID, tick rate, player capacity, current tick, connection epoch, the 16-byte reconnect token and the reconnect grace in ticks.

The shared fixture `fixtures/protocol/session-frames-v3.hex` pins these frames and the browser route contract: `crates/mmorpg-game-server/tests/session_frames.rs` renders it from the pinned encoders and decodes it with the pinned decoders, and the browser (`web/tests/session-frames.test.ts`) decodes and encodes the same bytes. A `game-server` pin bump that changes a frame fails in both languages.

## Commands

The shared session runtime supplies player identity, connection epoch and command sequence separately. Core rejects zero, stale and duplicate sequences without changing state.

| Command | Bytes | Layout |
| --- | ---: | --- |
| Move | 6 | `[protocol, tag = 1, forward: i8, strafe: i8, facing: u16]` |
| Jump | 2 | `[protocol, tag = 2]` |
| SelectTarget | 7 | `[protocol, tag = 3, kind: u8, id: u32]` |
| Swing | 4 | `[protocol, tag = 4, facing: u16]` |
| ReleaseSpirit | 2 | `[protocol, tag = 6]` |
| MoveItem | 6 | `[protocol, tag = 7, source_slot: u8, destination_slot: u8, quantity: u16]` |
| Loot | 14 | `[protocol, tag = 8, creature_id: u32, died_at: u64]` |
| UseAbility | 14 | `[protocol, tag = 9, ability: u32, kind: u8, id: u32, has_facing: u8, facing: u16]` |
| CancelCast | 2 | `[protocol, tag = 10]` |
| ChooseClass | 4 | `[protocol, tag = 11, class: u8, sex: u8]` |
| EquipItem | 3 | `[protocol, tag = 12, bag_slot: u8]` |
| UnequipItem | 3 | `[protocol, tag = 13, equipment_slot: u8]` |
| BuyItem | 9 | `[protocol, tag = 14, npc: u32, offer: u8, quantity: u16]` |
| SellItem | 9 | `[protocol, tag = 15, npc: u32, bag_slot: u8, quantity: u16]` |
| Chat | 4 + n | `[protocol, tag = 16, channel: u8, length: u8, text: n bytes]` |
| Emote | 3 | `[protocol, tag = 17, emote: u8]` |
| AcceptQuest | 7 | `[protocol, tag = 18, npc: u32, quest: u8]` |
| CompleteQuest | 8 | `[protocol, tag = 19, npc: u32, quest: u8, choice: u8]` |
| AbandonQuest | 3 | `[protocol, tag = 20, quest: u8]` |
| DirectedStrike | 7 | `[protocol, tag = 21, ability: u8, facing: u16, side: u8, height: u8]` |
| Guard | 3 | `[protocol, tag = 22, lane: u8]` |
| UseDoor | 4 | `[protocol, tag = 23, door: u8, open: u8]` |
| Sit | 3 | `[protocol, tag = 36, seat: u8]`; seat 0 sits on the ground (#619) |
| Repair | 4 | `[protocol, tag = 24, piece: u16]` (0 stops, else the piece ID + 1) |
| Rise | 3 | `[protocol, tag = 25, rise: i8]` (1 ascends, -1 descends, 0 neither) |
| CommandMinions | 11 | `[protocol, tag = 26, order: u8, body: 8 bytes]` (see [Summoned minions](#summoned-minions-295)) |
| Observed | 9 + inner | `[protocol, tag = 27, observed: u64, inner command without its protocol byte]` (see [Observed commands](#observed-commands-and-late-combo-inputs-415)) |
| ReleaseAbility | 4 | `[protocol, tag = 28, ability: u8, retired: u8]` (0 the key went up, 1 the hold was retired; see [Held ability inputs](#held-ability-inputs-414)) |
| Roll | 2 | `[protocol, tag = 29]` (#516, see below) |
| UseWaystone | 3 | `[protocol, tag = 30, waystone: u8]` (#145, see below; waystone 0 or above the network's 6 is malformed) |
| Acknowledged | 4 to 36 + inner | `[protocol, tag = 31, held mask: u16 (bit per sheet, as in the projection's sheet mask), one nonzero u32 revision per held sheet in sheet order, inner plain or observed command without its protocol byte]` (#544, #897, see [Sheets](#sheets-sent-until-acknowledged-544)) |
| RaidAid | 3 | `[protocol, tag = 32, task: u8]` (#531, see [Night raid aftermath](#night-raid-aftermath-531)) |
| RaidPrepare | 3 | `[protocol, tag = 33, step: u8]` (#532: 0 investigate, 1 report, `2 + k` brace `k` below 3; see [Night raid forewarning](#night-raid-forewarning-and-preparation-532)) |
| RollDepthsDrop | 12 | `[protocol, tag = 34, run: u64, drop: u8, choice: u8]` (#404: 0 need, 1 greed, 2 pass; see [Private depths instances](#private-depths-instances-404-part-2)) |
| ClaimDepthsDrop | 11 | `[protocol, tag = 35, run: u64, drop: u8]` (#404; takes a held boss drop) |
| Training | 3 | `[protocol, tag = 47, control: u8]` (#1466, 0 reset the active resource to its class starting value, 1 refill it, 2 reset cooldowns, 3 clear statistics) |
| ResetCharacter | 2 | `[protocol, tag = 48]` (#1525): no payload; the zone picks the release spot |

The Outpost yard projection carries an empty training section when the zone admits the viewer to practice. The client fills the journal, five-second damage window, recent attacks and pending strike geometry for its own presentation. Practice controls remain decodable for client adapters. The host refuses them and explicit dummy combat targets. Private damage, resets and cooldowns never cross the network or enter a new checkpoint. This change keeps the shared wire layout and protocol ID. Greyhaven alone fingerprints its authored client-local yard rules. A stopped Greyhaven world written before that content change uses the normal content upgrade, which retains its durable character records and their ordinary clocks.

Version 14 adds `Rise` (tag 25, #274): held swim intent like `Move`, kept until the next `Rise`. It acts only while the player swims (feet more than 1.3 m under a water volume's surface) and is otherwise ignored; values outside -1..=1 are malformed payloads.

Version 12 adds `UseDoor` (tag 23); tags 1–22 retain their field layouts.

- `Move` is held intent relative to `facing`. `forward` and `strafe` are each in `[-1, 1]`; positive strafe is the character's right. The server rotates the intent into one of eight headings (multiples of 45° relative to `facing`) through its integer trigonometry table. Horizontal speed is 21 units/tick (6.3 m/s) when `forward ≥ 0` and 13 units/tick when `forward < 0`. Zero intent stops horizontal movement; vertical velocity always stays with physics. Dead units cannot move: death clears the held intent and a pending jump, and while dead `Move` and `Jump` consume their sequence without holding any intent, so the released spirit stands until the next `Move`. Dead units cannot move: death clears the held intent and a pending jump, and while dead `Move` and `Jump` consume their sequence without holding any intent, so the released spirit stands until the next `Move`.
- `Jump` is edge-triggered. It is recorded as pending and evaluated during the next tick before physics steps: when a thin probe directly below the feet touches any body other than the character (ground, geometry or another unit), vertical velocity becomes 16 units/tick. The tick always consumes the pending jump, so a mid-air jump has no effect and is not buffered until landing.
- `Roll` (#516) is edge-triggered like `Jump`. A living player with no roll running or recovering records it as pending (otherwise it consumes its sequence and does nothing); the next tick starts the roll when the player stands on the ground, is out of deep water, holds no face and is not stunned, and drops it otherwise. A roll runs along the held movement (or straight back without any) at 5.85 m/s for 0.6 s through the character controller, under gravity, ignoring movement and jump intent. It cancels the player's cast and any cast started during it, and grants no invulnerability. Death, a stun, deep water or a forced move end it early. After a roll the player cannot roll again for 1 s.
- `UseWaystone` (#145, Atlas 5.1.9) is a discrete intent. A living player whose body centre comes within 8 m (XZ) of a waystone bound in the zone's content unlocks it for good (durable in the character record, canonical and in the self flags). Standing within 8 m of a stone, the player travels at once, with no cast or cooldown, to an unlocked stone of the same zone: body, facing and interest move there, velocity, held movement, selection, a cast and a repair end. It is refused with `in combat` while the combat timer runs or a creature threatens the player, `handoff corridor` in a corridor and `invalid waystone` away from a stone or toward a locked, unknown or the current stone. Toward a stone of another logical zone the player departs through the fenced transfer: it stays put until its host freezes it, and its session then receives a redirect notice (below). A host that cannot move it drops the departure, and a host without a handoff service refuses such travel with `invalid waystone`.
- `SelectTarget` carries an [entity reference](#entity-references): kind 1 player, 2 creature or 3 NPC with its ID, or kind 0 with ID 0 to clear the selection. `Swing` (#517) turns the player to `facing` and swings the weapon once: combat resolution in the same tick hits every attackable living unit within melee reach (250 units XZ centre distance) and 50° either side of the facing (a 100° arc; another player only in line of sight), whatever is selected, each with its own hit roll; a swing that covers nobody whiffs and still emits `AttackPerformed` without a target. A press while the swing timer runs, during a stun or a landing recovery waits and resolves as soon as it allows (one queued swing; further presses merge into it). Tag 5 (the retired stop-attack) is an unknown tag. `ReleaseSpirit` returns a dead player to the graveyard with half health. `ResetCharacter` (#1525, Atlas 5.2.12.i1525) returns the sender to the same release spot through the same respawn: a dead player releases; a living one out of combat lets go of what held it and keeps at most half its health; in combat it is refused with `InCombat`, and within two minutes of the player's last reset with error code 77 `ResetNotReady` (#1588). Its pending canonical intent is code 40, bare like a spirit release. Only the commands changed, so `PREVIOUS_LAYOUTS` reads protocol `4235a0`'s checkpoints as the current layout (fixture `fixtures/persistence/greyhaven-4235a0/`, recorded on that release).

The twenty discrete intents (every command but `Move`, `Jump`, `Roll` and `Guard`) are queued in sequence order (at most 16 per player between ticks) and resolved during the next tick in `(player id, sequence)` order, never inside `apply_command`. A well-formed intent that is not allowed right now, such as attacking without a target or out of range, or selecting a unit that is not visible, is accepted and answered with an `Error` [event](#events); it never closes the session. An intent that finds the queue full is accepted the same way: it consumes its sequence, is dropped, and the next tick answers with one `too many intents` error. Only malformed payloads and stale or duplicate sequences fail.

`MoveItem` names only slots in the sender’s own bag. Slot/quantity values that fit the wire but cannot be applied are tick-time feedback, not session errors; there is no item grant command. `EquipItem` equips the item in one of the sender's bag slots into its catalog equipment slot, and `UnequipItem` moves the item in equipment slot 0 main hand, 1 off hand, 2 head, 3 chest, 4 legs or 5 feet to the lowest empty bag slot; every `u8` fits the wire and invalid slots are tick-time feedback. See [INVENTORY.md](INVENTORY.md#equipment).

`UseAbility` names a global ability ID, an [entity reference](#entity-references) as in `SelectTarget` (kind 0, ID 0, means the current selection) and an optional facing: with `has_facing` 1 the living player turns to `facing` before the ability resolves, so the cast fires where the client aimed (#884); with 0 the facing must be 0 and the player keeps its own. Offensive abilities fire where the player faces (#517) and aim at a unit (#884, Atlas 5.2.i884): the referenced or selected unit when it lies inside the ability's aim cone, otherwise the attackable unit in front, for a melee ability the nearest within melee reach and the 100° swing arc, for a ranged one the nearest to the aim line within its range and 15° either side, in line of sight (melee: only another player needs one). Any other ability lands on that unit, and nobody there refuses it with `NoTarget` at no cost; a shot turns and pitches toward it but flies freely, and leaves along the facing with nobody there. Only an open combo follow-up keeps its struck unit. Self-centred abilities ignore the reference, and friendly abilities (Renew, Divine Shield, Rejuvenation) land on a selected non-hostile player or else on the caster. `CancelCast` stops the player's own cast or channel (nothing happens without one). `ChooseClass` picks class 0 Warden, 1 Ranger, 2 Arcanist, 3 Necromancer, 4 Rogue, 5 Cleric or 6 Druid and sex 0 female or 1 male, once per player. Every `u8` value fits the wire: unknown abilities, classes or sexes, repeats and every other refusal are `Error` events, never session errors (see [Classes and abilities](#classes-and-abilities)).

`DirectedStrike` executes an ability's directed mode (#154; only Heroic Strike, ability 1, has one): the player turns to `facing` and sweeps toward side 0 left, 1 centre or 2 right and height 0 low, 1 middle or 2 high. It shares the ability's validation order, Rage cost, cooldown and global cooldown; an ability without a directed mode is `not learned`. Instead of a target and range check, core resolves which living creature the sweep physically covers: the arc is centred on `facing` turned 25° toward the side (left is `facing + 25°`) and spans ±30°, so a side sweep also covers a unit straight ahead (#884), it reaches the melee reach (2.5 m XZ centre distance), the creature's physics body must overlap the height band above the striker's feet (low 0–0.6 m, middle 0.6–1.3 m, high 1.3–2 m), and a `physics-engine` ray between body centres must not hit static geometry. The nearest covered creature (ties in `EntityRef` order) takes the ability's weapon-strike damage; a sweep that covers nobody is a whiff that still pays and starts the global cooldown. Side and height codes above 2 are malformed payloads.

`Guard` is held intent like `Move` (#156): lane 0 lowers the Warden's shield guard and 1–3 hold it in the low, middle or high lane (1 + the height code); the zone keeps the hold until the next `Guard`, death or a directed strike, and a dead player's `Guard` consumes its sequence without holding anything. The guard protects only while the player is a living, unstunned Warden standing on ground (the jump probe; a jump or fall suspends it, Atlas 5.2.63) and not recovering from a break. A creature melee hit that rolled damage meets a protecting guard when its lane matches and it comes from the shield's coverage (Atlas 5.2.68): the lane is the height band containing the attacker's contact point, three quarters up its physics body, above the defender's feet (rats low, wolves and boars middle, humanoids high), and the bearing from the defender to the attacker must lie within ±75° of the facing turned 30° toward the shield (left) side, so the front and shield flank are covered and the sword flank and rear are not. Its impact is the rolled damage plus the attacker's physics velocity toward the defender (units per tick) times its body volume over the defender's. Below 18 the blow is fully blocked (no damage, no Rage); at 18 or more it overpowers: the guard breaks for 45 ticks (1.5 s) and the blow lands in full (Atlas 5.2.33/5.2.35). Stationary blows of ordinary creatures are blocked; a charging wolf, boar or humanoid and the heaviest critical hits overpower. The hold survives a break, so the same lane protects again when recovery ends (Atlas 5.2.59). A protecting guard slows horizontal movement to 60 % (Atlas 5.2.61); a suspended or broken one does not. Guarding costs nothing (Atlas 5.2.66). Death and a directed strike (the last-pressed gesture, Atlas 5.2.37) lower the guard; only melee swings are blocked, never abilities. Lane codes above 3 are malformed payloads.

`BuyItem` buys `quantity` units of offer `offer` (its index in the vendor's stock) from vendor NPC `npc`; `SellItem` sells `quantity` units from one of the sender's bag slots to that vendor. Every value fits the wire; unknown vendors and offers, reach, copper, capacity and slot problems are tick-time feedback. See [INVENTORY.md](INVENTORY.md#vendors-67).

`Chat` says (channel 0) or yells (channel 1) one line of `length` UTF-8 bytes. The text must be 1–80 bytes, contain no control character and not be only whitespace; anything else is a malformed payload that fails the command. In tick step 1 a speaker who spoke within the last 30 ticks is refused with a `chat throttled` error; otherwise every player whose position is within 20 m (say) or 60 m (yell) of the speaker, horizontally and inclusively, the speaker included, hears the line in that tick's projection, in ascending player ID order and at most four lines per player per tick. Lines are not stored or replayed: like events, a lost datagram loses them.

`Emote` performs emote 1 wave, 2 bow, 3 cheer, 4 laugh or 5 point; any other ID is a malformed payload that fails the command. An emote is delivered exactly like a `/say` line: it shares the speaker's once-per-second limit with `Chat` (a refusal is the same `chat throttled` error), reaches every player within 20 m, the speaker included, in ascending player ID order, and counts toward the same four-per-tick bound. Core only names the emote; clients choose how to present it.

`AcceptQuest` accepts quest `quest` from its giver NPC `npc` or, for an active quest with recoverable supplies (#1841), requests only missing still-needed quest items and loans without changing its log; `CompleteQuest` turns it in at its ender NPC, taking reward `choice` (an index into the quest's reward items, 0 when it offers none); `AbandonQuest` drops an active quest and its progress. Every value fits the wire; unknown quests, wrong NPCs, prerequisites, a full log, reach (5 m XZ from the NPC's feet), incomplete objectives, invalid choices, bag capacity and copper overflow are tick-time feedback. A dead player may abandon but neither accept nor turn in. See [STARTER_ZONE.md](STARTER_ZONE.md#quests).

`Sit` (#619) asks to sit on seat `seat`, or on the ground where the player stands with seat 0. In tick step 1 the zone refuses a player that is dead (error 5), in the air, climbing or rolling (error 49, cannot sit here), swimming (error 34), out of reach of the seat (2.5 m, error 2), or on a seat a player or a routine NPC holds (error 48, seat taken); a seat accepted moves the body to the seat's `stand` spot and turns it to the seat's facing. Asking again stands up. Canonical player state carries the sit as two bytes after the traversal record (0 nothing, 1 the ground, 2 and the seat ID) and pending intent code 29 mirrors the command.

`UseDoor` asks for content door `door` to be open (`open` = 1) or closed (0) (#158). In tick step 1 a living player within 2.5 m (XZ) of the closed leaf's centre moves the door's leaf body to that box unless a unit's body overlaps it (`door blocked`); a dead player gets `you are dead`, an unknown door `invalid target`, a far one `out of range`. Asking for the state a door already has changes nothing and is not refused, so two players cannot toggle it against each other. A leaf that moved within the last 45 ticks (1.5 s) refuses players with `door busy`; a routine NPC opens a closed door on its path regardless. `open` values above 1 are malformed payloads.

`Repair` starts repairing destructible piece `piece` (#305), or stops with 0. In tick step 1 a living player within 2.5 m (XZ) of the piece's box starts repairing it (`out of range` beyond, `invalid target` for an unknown piece, `you are dead` when dead); repair is free and, held until the player moves, jumps, dies, leaves reach or the piece is whole, counts four extra ticks toward the piece's regrowth every tick.

`Loot` names a creature spawn and its observed death tick. Core checks life, owner, expiry, authoritative 3D reach and remaining rewards during the tick, then atomically settles money and items. Refusals preserve rewards; no client supplies reward amounts. See [LOOT.md](LOOT.md).

Decoding is strict: exact lengths per tag, known tags only, `forward`/`strafe`, strike aim and guard lane codes in range, known entity kinds, ID 0 for the absent reference, and a leading protocol byte equal to the low byte of the current [protocol ID](#protocol-identity); any other byte is rejected.

The shared command fixture is `fixtures/protocol/commands.hex`: one encoded command per line followed by its fields, covering every tag, with the protocol byte written as the placeholder `PP` ([Protocol identity](#protocol-identity)). `mmorpg-protocol` renders and verifies it; the browser encodes commands with the same Rust encoder through `mmorpg-wasm` (#541).

## Entity references

An entity reference is 5 bytes: kind (`u8`) then ID (`u32`). Kind 1 is a player (session-local player ID), 2 a creature (its spawn ID in zone content), 3 an NPC (its content ID). Kind 0 means no unit and requires ID 0. Ordering units by `(kind, id)` is the `EntityRef` order core uses for every ordered pass.

## Common snapshot prefix (16 bytes)

| Offset | Width | Field |
| --- | --- | --- |
| 0 | 3 | [Protocol ID](#protocol-identity) (`PROTOCOL_ID`, big-endian) |
| 3 | 1 | Scope: 1 canonical, 2 player-visible |
| 4 | 4 | Zone ID |
| 8 | 8 | Simulation tick |

## Player-visible scope

Sections follow in fixed order: header, self (including class, resource, cast, melee damage range, guard, melee stance, combo phase and breath), target (target-of-target, then the target's cast), the sheets the client lacks (bag, quests, loot, abilities; see [Sheets](#sheets-sent-until-acknowledged-544)), doors, pieces, raid, events, chat, entities, projectiles, debris.

| Offset | Width | Field |
| --- | --- | --- |
| 16 | 8 | Content revision |
| 24 | 4 | Acknowledged command sequence of the addressed player |
| 28 | 4 | Viewer player ID: the entity that is "self" |
| 32 | 4 | Self: health |
| 36 | 4 | Self: maximum health |
| 40 | 1 | Self: level (1–10) |
| 41 | 4 | Self: current-level XP |
| 45 | 4 | Self: XP to next level (0 at level 10) |
| 49 | 4 | Self: copper |
| 53 | 1 | Self flags: bit 0 dead, 1 in combat, 2 training, 3 fight bar, 4 encounter claim |
| 54 | 5 | Self: target (entity reference, kind 0 for none). Six fight bar bytes precede it when bit 3 is set. |
| Optional after target | 20 | Encounter claim: anchor creature ID (`u32`), life generation (`u64`) and first tap tick (`u64`) when bit 4 is set. Following offsets advance by 20. |
| 59 | 1 | Self: class code, 0 without a class, otherwise `1 + class × 2 + sex` (1–14) |
| 60 | 1 | Self: resource kind, 0 none, 1 rage, 2 focus, 3 mana, 4 faith |
| 61 | 2 | Self: resource value |
| 63 | 2 | Self: resource maximum |
| 65 | 1 | Self: the running global cooldown's length in ticks, haste included (#885); 0 without a class |
| 66 | 1 | Self: global cooldown ticks left (at most its length) |
| 67 | 6 | Self: cast record |
| 73 | 2 | Self: melee damage minimum, the equipment bonus included |
| 75 | 2 | Self: melee damage maximum (at least the minimum) |
| 77 | 1 | Self: guard lane, 0 none, otherwise 1 + the held lane's height code |
| 78 | 1 | Self: guard flags: bit 0 protecting (the zone blocks in the lane now); other bits 0 |
| 79 | 2 | Self: guard-break recovery ticks left (at most 45) |
| 81 | 1 | Self: melee stance of a living Warden, 0 none, 1 planted, 2 charging, 3 moving, 4 airborne, 5 landing |
| 82 | 1 | Self: a living Warden's combo phase, 0 none, 1 impact (a Shield Bash waits), 2 open (Shield Bash follows up), 3 cleave impact and 4 cleave open: the same with another swing also following up after a slash damaged two or more units (#910) |
| 83 | 2 | Self: breath ticks left (#274) |
| 85 | 2 | Self: the harm a Divine Reckoning would draw on against the target, 0 without one (#936) |
| 87 | 5 | Target: the target's own target (entity reference) |
| 92 | 6 | Target: its cast record |
| 98 | 2 | Sheet mask (`u16`, #544, #897): bit 0 bag sheet, bit 1 quest sheet, bit 2 loot sheet, bit 3 ability sheet, bit 4 party sheet, bit 5 depths loot sheet, bit 6 world sheet, bit 7 waystone sheet (#882), bit 8 looks sheet (#1371), bit 9 faces sheet (#1372). The sheets it names follow in bit order |
| … | 136 if sent | Bag sheet: inventory revision (`u64`, nonzero, shared by bag and equipment), sixteen ordered bag slots (item ID `u32`, quantity `u16`), six equipment slots in slot order (main hand, off hand, head, chest, legs, feet: item ID `u32`, 0 empty) and the stat totals over the equipment (`u16` each: stamina, strength, agility, intellect) |
| … | 5 or more if sent | Quest sheet: turned-in quest count `u16` and quest IDs (`u32`, never 0) in ascending order, as many as content defines (#862, #882), active quest count (at most 10) and quests in ascending ID order (quest ID `u32`, progress of objective slots 0–2 `3 × u8`), marker count `u16` and markers in ascending NPC order (NPC ID `u32`, marker `u8`: 1 `!` available, 2 grey `?` in progress, 3 `?` complete) |
| … | 1 or 19 to 31 if sent | Loot sheet: present (`u8`), then creature ID (`u32`), death tick (`u64`), copper reward (`u32`), item present (`u8`), optional item ID (`u32`) and quantity (`u16`), quest item present (`u8`), optional quest item ID (`u32`) and quantity (`u16`) |
| … | 8 or more if sent | Ability sheet: the viewer's target the target auras belong to (entity reference), cooldown count (at most 20) and cooldowns in ability order (ability ID `u32`, end tick `u16`), aura count (at most 8) and aura records in slot order, target aura count (at most 8) and target aura records |
| … | 5 or more if sent | World sheet (#882): door count `u16` and doors in ascending ID order (door ID `u32`, state `u8`: 0 closed, 1 open), piece count `u16` and the pieces that are not intact in ascending ID order (piece ID `u32`, stage `u8`), then the night raid signal (presence `u8`, then phase, integrity and flags `u8` each, the open aid tasks and the braced spots as `u32` sets), then the spent ore veins' content indices as a `u32` set (#917) |
| … | 4 or more if sent | Waystone sheet (#882): count `u16` and the unlocked waystones (`u32`) in ascending order, only stones of the network; then count `u16` and the viewer's discovered areas (`u32`, #916) in ascending order, which the exploration map draws (#983); then the recorded rares (#1388) and the limited vendor offers bought from this period (#1589, below) |
| … | 1 + 12 per look if sent | Looks sheet (#1371, #1373, #1372): count `u8` (at most 64) and the public looks of the projected players with a class, the viewer's among them, in ascending player ID: player ID (`u32`), hair (`u8`: style code in the low five bits, colour code in the high three), facial hair (`u8`: option code in the low nibble, its own colour in the high, 0 following the hair), face (`u8`: the face, eyes, nose and mouth option codes, two bits each from the low bits) and the four cosmetic morphs (`4 × u8`, `0..=255` for `[0, 1]`, 128 neutral), then the skin tone (`u8`, `0..=255` for `[0, 1]` of the tone stops). Absent without a classed player in view |
| … | 1 + 36 per detail if sent | Faces sheet (#1372): count `u8` (at most 16) and the face detail of each projected look that carries one (the viewer and its nearest players, `MAX_FACE_DETAILS`) other than the default, in ascending player ID: player ID (`u32`), the iris code in the low nibble and the age code in the high one (`u8`), the 25 face controls (`u8` each, 128 neutral) and the six marks (`u8` each, 0 none). Sent beside the looks sheet, empty when no detail differs from the default, absent with it; a detail whose player has no look is dropped |
| … | 1 | Event count, at most 16 |
| … | 14 × events | Event records |
| … | 1 | Chat line count, at most 4, then the [lines](#chat) |
| … | 2 | Entity count |
| … | 21 × count | Entity records |

The self section is the viewer's exact state: `dead` holds exactly when health is 0, and health never exceeds its maximum. A cast record is ability ID (`u32`, 0 for none), flags (`u8`, bit 0 channel), elapsed ticks (`u16`) and total ticks (`u16`); without a cast every field is 0, otherwise total and the channel flag equal the catalog's and elapsed stays below total. An aura record is ability ID (`u32`), aura kind (`u8`: 1 damage over time, 2 heal over time, 3 absorb, 4 root, 5 snare, 6 stun, 7 haste, 8 corpse mark), ticks left (`u16`) and amount (`u16`: the total of a damage or heal over time, the remaining shield of an absorb, the percentage of a snare or haste, 0 for roots, stuns and corpse marks). The resource is present exactly with a class and its maximum is the class's at the viewer's level (rage and focus 100, mana 110 + 22 per level above 1). A viewer without a class has no global cooldown, cast, cooldowns or auras, and a dead viewer neither casts nor keeps auras. The target section is the target-of-target (a player's selection or an engaged creature's threat leader, so entity records need no per-entity target) and the target's cast and auras, which are empty unless the viewer's target is a living player or creature within the interest radius. The guard is the viewer's held lane, whether it protects right now and the break recovery left; only a Warden's guard protects, a protecting guard is raised and unbroken, and a dead viewer holds no guard. The fixed part is 117 bytes (`PLAYER_SNAPSHOT_FIXED_BYTES`); a projection is `117 + optional viewer sections + the sheets sent + 20 × summoned + 6 × traps + 17 × events + chat + 30 × entities + 20 × projectiles + 25 × debris` bytes. The world sheet carries every content door's state, the same for every viewer, until the client acknowledges it (#882). Empty slots are exactly `(0, 0)`; occupied slots must match item catalog revision 3’s IDs and stack limits. Every equipped item must be a catalog item made for its slot, and the stat totals must equal the sums of the equipped items' stats. The melee damage range is the viewer's swing and weapon roll range, the class damage bonus of its equipment included. A sheet a projection does not carry means retain the held copy, never an empty bag or log; core projects every sheet each tick and the protocol sends each one until the client acknowledges it (#544).

The quest part is the viewer's quest log ([STARTER_ZONE.md](STARTER_ZONE.md#quests)): which quests are turned in, each active quest's current progress per objective slot (kills, talks and explores as stored; collect objectives as the bag's count, capped at the required count; unused slots 0), and the per-player marker of every quest giver or ender that shows one. An NPC's marker is `?` when a quest ending there is complete, otherwise `!` when a quest starting there is available (not active, not turned in, prerequisite turned in), otherwise grey `?` when a quest ending there is active. Decoders require ascending quest IDs within 1–32 that are not also turned in, and ascending distinct NPC IDs with known marker codes; whether content defines them is the catalog's concern.

Copper repeats every projection; the loot sheet travels like the other sheets (#544). A loot sheet's quest item is one unit of an item a quest of the corpse's tapper still needed when the creature died; it drew nothing from the loot stream. A sheet describes an owned, unexpired corpse within inclusive 300-unit 3D centre distance of a living viewer. Presence means replace the sheet; absence means clear it, unlike an omitted bag. It contains nonempty rewards and a death fence. Four-slot fighters receive the nearest eligible visible corpse by 3D distance, breaking ties by creature ID. It follows the viewer immediately in the packet, independent of ally selection. Earlier rules require the selected corpse. In either case the matching dead, lootable entity accompanies the sheet. This unconditional state recovers lost changes without relying on cosmetic events.

### Ordinary PvE encounter claims

The host sends a claim only for a participating viewer of a visible selected creature while everyone in its component is connected. The zone comes from the projection header. An absent block means the target has no isolated claim in that projection, including during reconnect grace. The claim is an observation. All actions and rewards continue to resolve on the single fenced host.

Canonical recovery preserves first tap ticks and current environmental interference. Earlier checkpoints keep their original taps and rewards. A tap without a recorded start stays ineligible through the end of that claim.

### Events

The events are the viewer's feedback from the tick the snapshot describes (see [ARCHITECTURE.md](ARCHITECTURE.md#units-combat-and-creature-ai)). each record is 17 bytes:

| Offset | Width | Field |
| --- | --- | --- |
| 0 | 1 | Kind: 1 damage dealt, 2 damage taken, 3 miss, 4 died, 5 evade, 6 error, 7 cast started, 8 ability used, 9 healed, 10 aura applied, 11 aura removed, 12 interrupted, 13 absorbed, 14 quest progress, 15 quest completed, 16 ordinary attack performed, 17 neutral damage observed, 18 strike swept, 19 blocked, 20 guard broken, 21 lost interest, 22 raid notice, 23 trap hit, 24 swing began, 25 clashed, 26 strike began, 27 creature attack began, 28 strike rewarded, 30 [strike contact](#strike-contacts-1817), 31 [mutual impact](#mutual-impacts-1912) |
| 1 | 4 | Flags (`u32`, #882): bit 0 critical, allowed only for damage; for kinds 7–12 the ability ID instead (a catalog ability); for kinds 14 and 15 the quest ID (never 0); for trap hits the trap ID; for kinds 19 and 20 the guard lane's height code; otherwise 0 |
| 5 | 5 | Source (entity reference) |
| 10 | 5 | Target (entity reference) |
| 15 | 2 | Amount |

- Damage dealt and damage taken carry both units and the damage in `amount`; they remain participant-relative feedback.
- Attack performed carries the attacker, the struck unit, flags 0 and amount 0. It identifies a real ordinary swing roll, including misses and full absorption; waiting, refused or evaded attempts do not produce it. A player's swing that covered nobody (#517) carries no target (kind 0) and reaches the swinger and its observers as a whiff. Damage observed carries both units, effective positive health damage and the critical bit, exclusively for non-participant witnesses. Neither event grants the viewer damage credit or combat state.
- Miss and evade carry both units and amount 0: a missed swing between the viewer and a unit, or the viewer's swing ignored by an evading creature.
- Died carries the dead unit as target, its killer as source (or none) and amount 0.
- Error carries no source, the unit the refused intent concerned as target (or none) and the error code in `amount`: 1 no target, 2 out of range, 3 target dead, 4 not attackable, 5 you are dead, 6 not dead, 7 invalid target, 8 too many intents (a full queue dropped an intent), 9 invalid inventory move, 10 inventory full, 11 invalid loot (unknown/non-corpse, expired or wrong death tick), 12 not loot owner, 13 empty loot, 14 money overflow, 15 no class, 16 not learned, 17 not ready (global or ability cooldown), 18 not enough resource, 19 stunned, 20 already casting, 21 invalid class (unknown or repeated choice), 22 not equippable (the bag item has no equipment slot), 23 invalid vendor (not a bound vendor NPC, or no such offer), 24 not enough money, 25 chat throttled (the speaker spoke within the last second), 26 invalid quest (unknown, not given or ended by that NPC, unavailable, not active, or an invalid reward choice), 27 quest log full (ten active quests), 28 quest incomplete, 29 line of sight (static world geometry blocks the straight line to the target), 30 door blocked (a unit stands where the door's leaf would go), 31 vendor closed (the vendor does not trade at night), 32 door busy (the leaf moved within the last 1.5 s), 33 no minions, 34 not while swimming (an experimental action graph refuses this attack in water, #413), 35 handoff corridor (loot, trades and quest changes do not begin in a cross-zone seam corridor, #145), 36 in combat (waystone travel does not start in combat, #145), 37 invalid waystone (no stone in reach, or a locked, unknown or current destination, #145), 38 private home (the door is a private home's and the character has no quest with its resident, #158), 39 no answer (a night knock wakes no one: the resident is not in bed or the knocker has nothing to turn in to it), 40 not at night (a private-home resident offers no new quests at night), 41 depths locked (a new run of the Redbrand Depths needs a roster character who has ended Garrick, #404), 42 depths closed (no run has room for this character: its run has begun without it, or every instance slot is busy), 43 depths wipe (notice: every player in a depths zone fell and stands again at the checkpoint), 44 depths boss open (notice: every chamber of the run is cleared).
- Cast started carries the caster, its target (or none) and the cast or channel ticks in `amount`. Ability used carries the user, its target (none for self-centred abilities) and amount 0. Strike swept (kind 18) carries the striker, the creature its directed sweep struck (none for a whiff), the ability in the flag byte and the aim in `amount`: side code high byte, height code low byte; observers in range receive it like ability used.
- Healed carries the healer, the healed unit and the effective healing. Aura applied carries the caster, the unit and the aura's ticks; aura removed (expiry, a broken root, an emptied shield or replacement on a full unit) carries the caster, the unit and amount 0.
- Interrupted carries the interrupting unit (none for movement, a jump or cancellation), the interrupted unit and amount 0, with the interrupted ability in the flag byte.
- Absorbed carries the attacker, the shielded unit and the absorbed damage; its flags are 0.
- Blocked (kind 19) carries the attacker, the guarding player, the lane in the flag byte and the fully blocked damage; guard broken (kind 20) the same units and lane and the recovery ticks in `amount` (the overpowering blow's damage follows as damage taken). The defender receives both; observers who see both units receive them too. A shielded creature's block (#160 arrows, #953 melee) targets the creature and goes to the attacking player (and, for melee, observers), with the middle lane for a shot or an undirected blow.
- Quest progress carries no units, the quest in the flag byte and in `amount` the objective slot (high byte, 0–2) and its new progress (low byte, at least 1): a credited kill, a looted quest item, a talk or an explore. Quest completed carries no units, the quest in the flag byte and amount 0.

A unit's ability events reach the players among its source and target; events between creatures only (a bandit's bandage) reach the players engaged with them. When the queue overflows, deaths outrank damage taken, then errors and quest completions, then damage dealt and quest progress, then ability events (kinds 7–13), then misses, evades and the new attack/damage observations.

Visible bystanders additionally receive cast-start, ability-resolution and interruption observations. Delivery uses the existing spatial interest index and requires every named identity to pass visibility. Observation cues are filtered again against the capped projection and the actual packed entity prefix; participant feedback remains unchanged. Packing plans a conservative entity prefix using the original event section, then removes cosmetics naming omitted actors. Freed bytes do not expand that prefix.

Events are cosmetic: a lost datagram may lose them. Health/XP and copper repeat in every projection; a sheet whose datagram was lost is sent again until the client acknowledges its revision (#544).

### Chat

After the events, a count (`u8`, at most 4) and that many lines the viewer heard this tick: speaker player ID (`u32`) and channel (`u8`). Channels 0 (say) and 1 (yell) continue with the text length (`u8`, 1–80) and the UTF-8 text, validated like the command; channel 2 (emote) continues with the emote ID (`u8`, 1–5). Four 80-byte lines take at most 344 bytes, so the viewer and its target still fit beside every other section.

### Entity records

Each entity record is 30 bytes (`EntityRecord`, #1088):

| Offset | Width | Field |
| --- | --- | --- |
| 0 | 1 | Entity kind: 1 player, 2 creature, 3 NPC |
| 1 | 4 | Entity ID, unique per kind |
| 5 | 4 | Appearance (`u32`, #882): creature template ID, NPC ID, a minion's summoning ability, or for players the class code (0 without a class, otherwise `1 + class × 2 + sex`) with the drawn weapon in the top bit and, in bits 24–26, 1 + its great weapon's code (#1073; 0 none, 1 maul, 2 great hammer, 3 great axe, 4 greatsword; every other unit 0) and, in bits 27–30, 1 + its named main-hand weapon's code (#918; 0 none, 1 Garrick's Cleaver, 2 Hollowpine boar-spear; every other unit 0) and, in bit 23, wolf form (#957; every other unit 0) and, in bit 22, airborne: the zone holds the player off the ground after its last physics step (#1527; every other unit 0) and, in bit 13, an occupied off hand, whose class shield clients draw only then (#1884; every other unit 0) |
| 9 | 12 | Position (`3 × i32`, absolute units) |
| 21 | 3 | Velocity (`3 × i8`, units per tick) |
| 24 | 2 | Facing (`u16` yaw) |
| 26 | 1 | Level |
| 27 | 1 | Health percent, 0–100, rounded up so a living unit never shows 0 |
| 28 | 1 | Flags: bit 0 dead, bit 1 in combat, bit 2 hostile, bit 3 attackable, bit 4 tapped by another player, bit 5 evading, bit 6 targets the viewer, bit 7 lootable by the viewer. Only creatures are tapped or evade: on a player record bit 4 means climbing and bit 5 mantling (#490), both together a dodge roll (#516), never while dead; a climber's or mantler's facing faces the wall. An NPC is never tapped, evading or lootable: on an NPC record bits 4, 5 and 7 carry its posture code (#619, #991, #992; bit 7 is the code's bit 2): 0 free, 1 sitting, 2 asleep in bed, 3 getting up, 4 a hunter stalking, 5 a hunter carrying its catch, 6 a hunter or robbed merchant hurt, 7 a merchant hauling its handcart. On a player record the health percent byte's bit 7 says it sits (the percent keeps 7 bits). A sitter's seat follows from its position on a seat's `stand` spot in content; a dead unit never sits |
| 29 | 1 | Weapon (#1088): on a player record 1 + its melee weapon family's code (#914; 0 none, 1 unarmed, 2 sword, 3 mace, 4 dagger, 5 staff, 6 spear, 7 bow, 8 two-handed); 0 on every other unit, and any other value there fails closed |

Records are in relevance-priority order: the viewer first, then any four-slot loot claim, then the viewer's current target when it is a unit or corpse within the radius, then ascending `(squared XZ distance, kind, id)`, with breakable props other than boulders after every other unit. The interest policy keeps players, living creatures, corpses and NPCs within the inclusive 4,500-unit (45 m) XZ radius and caps relevance at the 64 (`MAX_VISIBLE_ENTITIES`) highest-priority units; the byte budget below then decides how many of those are written. Creature and NPC names come from content by appearance ID ([`mmorpg-wasm`'s catalog](../crates/mmorpg-wasm/src/catalog.rs) for the browser). A corpse keeps its record, flagged dead with health 0, until it despawns. Bit 7 means a creature corpse has nonempty rewards owned by the viewer; it promises neither reach nor a living viewer. It cannot accompany attackable or tapped-by-other flags. Under four-slot rules it also marks a nearby owned corpse still available for skinning after looting. Claiming rewards never shortens the corpse lifetime.

Positions are absolute `i32` units, as are projectile and debris positions (#424). Zone content keeps every collider bound and every spawned body within ±100,000 units (1 km, `MAX_CONTENT_COORDINATE_UNITS`). The simulation closes that cube with six fixed world-limit bodies that are not content, so no player admitted at a spawn slot can leave it, whatever the content's walls or gravity; content boundary walls, such as Greyhaven Vale's, are the gameplay boundary inside it. Recovery restores captured positions unchanged. Canonical state keeps exact `f32` positions. Velocity is presentation data: core saturates each component to the `i8` range when projecting, while canonical state keeps the exact physics velocity (run speed is 21 and jump velocity 16 units/tick, well inside that range).

### Datagram byte budget

The pinned `game-server` sends a session snapshot frame unchanged when it fits the connection's current WebTransport datagram size. Otherwise it sends bounded, tick-keyed fragments; the native client and the browser's online mode reassemble and verify the session frame before decoding this payload. A lost fragment loses that snapshot, and newer complete ticks supersede older incomplete ones. The reassembler is reset on reconnect. This transport behavior does not change the MMO projection policy: its current budget derives from the smallest negotiated datagram size:

| Term | Bytes | Source |
| --- | ---: | --- |
| Measured floor (`MEASURED_MIN_DATAGRAM_BYTES`) | 1,161 | QUIC's 1,200-byte initial MTU before path MTU discovery, observed by both peers over the pinned wtransport/quinn stack |
| `game-server` snapshot frame header | − 20 | `game_server::SNAPSHOT_HEADER_BYTES` |
| Safety margin | − 64 | Headroom for unmeasured transport overhead |
| **`MAX_PLAYER_PROJECTION_BYTES`** | **1,077** | Largest player projection payload |

On loopback, path MTU discovery raises the host's value to 1,287 bytes before admission and the client's to 1,350–1,413 bytes, but on a real path the host can capture its limit before discovery completes, so the budget uses the floor. `mmorpg-client`'s `connected_world` tests log the negotiated size, pin the floor with discovery disabled on both peers, and deliver a crowded projection packed to the budget through a real host, with or without the self sheet.

Encoding is budget-driven in fixed section priority: `pack_snapshot_acknowledged` writes the header, self and target, then the sheets whose revision differs from the client's acknowledged one as far as they fit beside this tick's summoned terrain, traps, events, chat, the viewer and its target (a sheet that does not fit waits for a later tick, #544), then the world sections and this tick's events, then entities in priority order until the next record would exceed the budget, and reports how many it packed. Hosts publish with it; `pack_snapshot` packs for a client that holds no sheet. Without events or sheets, `(1,077 − 117) / 30 = 32` records fit (`MAX_WIRE_ENTITIES`); doors, pieces and the raid signal travel in the world sheet (#882). Every per-tick section at its largest leaves the viewer and its target room: `117 + 16 × 17 + 4 × 86 + summoned + traps + 2 × 30 ≤ 1,077` bytes, which a compile-time assertion checks, as is that a tick without events or chat carries the bag, loot, ability and depths loot sheets at their largest at once. At 60 Hz a full projection is at most 1,077 × 60 = 64,620 bytes per second per player (about 258 kbit/s). Relevant units beyond the budget are omitted by priority, never truncated by transport. `encode_snapshot`, used by fixtures and tests, fails closed instead of omitting any entity or sheet. A test with extreme field values (maximum IDs, tick and revision, `i32`/`i8` extremes, a full event section and the whole relevance cap) proves the packing fits one datagram. Future payload growth requires a deliberate MMO budget and wire change; transport fragmentation alone does not raise the budget. Future sections take their place before the entities.

Player IDs are zone/session-local. These snapshots have no authority epoch field; the future online session/routing envelope must bind the stream to a grant and reset presentation on grant changes. An acknowledgement supports future prediction reconciliation, not permission to mutate authoritative state.

Decoders reject payloads above the byte budget, a wrong wire version, scope or schema, inconsistent self state (level 0, health above its maximum, a dead flag that disagrees with zero health), more than 16 events, 10 doors or 35 entities, unordered doors or door states other than 0 or 1, zero inventory revision, unknown sheet mask bits, quest logs with more than 10 entries, out-of-range, unordered or turned-in active quests, more than 8 markers, unordered markers or unknown marker codes, unknown items or invalid stack quantities, equipment items that are unknown or in the wrong slot, stat totals that do not match the equipment, an inverted melee damage range, inconsistent loot presence/rewards/target/death tick or corpse flags or ability timers outside their catalog bounds in a sheet the projection carries, unknown entity kinds, event kinds or error codes, event flags or fields that do not fit their kind, an absent reference with a non-zero ID, reserved flag bits, a health percent above 100, counts not matching the payload length, a first record that is not the viewer, truncation and trailing bytes. The browser decoder additionally rejects duplicate `(kind, id)` identities. The native client rejects duplicates, a projection addressed to another viewer, and a projection without its own player.

Decoders additionally reject class codes above 14, a resource that does not match the class or its maximum, a global cooldown longer than its length or a length above 45, casts with unknown abilities or a wrong total, channel flag or progress, more than 4 cooldowns or out-of-order, unknown or over-long cooldowns, more than 8 auras, auras whose kind or time left does not match the catalog, ability state without a class or on a dead viewer, target detail without a target, and unknown abilities in ability events; quest events need a quest ID in 1–32, no units, an objective slot below 3 with a nonzero count, or amount 0 for a completion.

The shared fixture is `fixtures/protocol/player-snapshot.hex`: a level-4 Arcanist wearing an Apprentice Wand, a Cloth Hood and a Padded Tunic (3 stamina, 6 intellect: 110 maximum health and a 9–12 melee range) casting Firebolt behind an Arcane Barrier at a rooted Mirefin Lurker that casts Muck Bolt, next to an NPC and a corpse tapped by another player, with a sparse self bag, one turned-in quest, one active quest and two markers (`!` and grey `?`), one event of every participant-feedback kind but the evade (the 16-event cap keeps the lurker's lost interest instead), two chat lines (a say and a yell with non-ASCII text), an emote, two doors (1 open, 2 closed), two structure pieces (2 damaged, 261 destroyed), two summoned obstacles (an Ice Wall and an Earth Pillar), a fired trap (#300), three projectiles (a flying arrow, a stuck bolt and a flying magic missile) and an empty debris section (debris records are round-tripped by a separate projection test). Rust encoding and browser decoding both verify these exact bytes. `player-loot.hex` additionally pins an owned eligible corpse with two copper, two Torn Fur and a Wolf Pelt quest item. The viewer holds a broken high guard and, as an Arcanist, no melee stance or combo. `presentation-observation.hex` covers the two neutral observation records.

## Canonical scope

After the common prefix:

1. content revision (`u64`);
2. zone shared RNG state (`u64`; each creature's own stream is in its record);
3. independent loot RNG state (`u64`);
4. world seed (`u64`, #1111): the host's secret seed every creature life's streams and the raid, sign, cart-ambush and hunt days derive from, mixed with the content's declared seed; 0 means the content seed alone. It is canonical only: no player projection, observation or character record carries it, and it is not part of the content revision;
5. player count (`u16`, at most 512), then player records;
6. creature count (`u16`, at most 1,024), then creature records in creature-ID order.

Content is referenced, not embedded: the revision (FNV-1a 64 over a canonical encoding of every content table, colliders included, plus item catalog, starter grant, declared RNG seed and any explicitly bound loot, ability, vendor and quest catalogs) identifies the exact `ZoneContent`, and `ZoneSimulation::from_snapshot` fails closed unless the supplied content has it (the content-addressed checkpoint rule in [ARCHITECTURE.md](ARCHITECTURE.md#snapshots-and-compatibility)). Content that never bound the ability catalog (such as `ZoneContent::new` or `from_definition` alone) leaves it out of the revision, so its zones refuse `ChooseClass` with invalid class and every ability with no class, and recovery rejects a class player against it. Static colliders, NPCs and world-limit bodies come from that content during recovery.

A player record starts with 39 movement bytes, 92 inventory and equipment bytes and then its unit state:

| Offset | Width | Field |
| --- | --- | --- |
| 0 | 4 | Player ID |
| 4 | 12 | Position (`3 × i32`) |
| 16 | 12 | Velocity (`3 × i32`) |
| 28 | 2 | Facing (`u16` yaw) |
| 30 | 1 | Forward intent (`i8`) |
| 31 | 1 | Strafe intent (`i8`) |
| 32 | 1 | Jump pending: 0 or 1 |
| 33 | 4 | Last command sequence |
| 37 | 2 | Spawn slot |
| 39 | 8 | Inventory revision (nonzero) |
| 47 | 64 | Sixteen ordered item ID/quantity slots, as in the bag sheet |
| 111 | 12 | Six equipment item IDs (`u16`, 0 empty), as in the bag sheet |
| 123 | 4 | Copper |
| 127 | 1 | Level |
| 128 | 4 | Current-level XP |
| 132 | 4 | Health (0 means dead) |
| 136 | 5 | Target (entity reference) |
| 141 | 1 | Queued swing (#517): 0 or 1; a pressed swing waiting for the swing timer, a stun or a landing |
| 142 | 2 | Swing timer (ticks until the next swing) |
| 144 | 2 | Combat timer (ticks left in combat after the last blow) |
| 146 | 2 | Calm ticks (out-of-combat ticks driving regeneration) |
| 148 | 1 | Pending intent count, at most 16 |
| 149 | Variable | Intent code: 1 select target, 2 swing (#517), 4 release spirit, 5 move item, 6 loot; code 3 is unused. Codes 1, 4 and 5 occupy 6 bytes: codes 1 and 4 carry an entity reference (none except select); code 5 carries source/destination (`u8`), quantity (`u16`) and a reserved zero byte. Code 2 occupies 3 bytes: code plus facing (`u16`). Code 6 occupies 13 bytes: code plus creature ID (`u32`) and death tick (`u64`) |
| … | 1 | Intents dropped: 0 or 1; a full queue dropped a later intent, which the next tick reports |
| … | 1 | Event count, at most 16 |
| … | 14 × events | This tick's events, as in the player-visible scope |
| … | 1 | Class code: 0 without a class, otherwise `1 + class × 2 + sex` |
| … | 2 | Resource value |
| … | 2 | Resource ticks counted toward the next step (below 30) |
| … | 2 | Mana delay: ticks left of the five-second rule (at most 150) |
| … | 2 | Global cooldown ticks left |
| … | 1 | Cooldown count, at most 4 |
| … | 3 × cooldowns | Ability ID (`u8`) and ticks left (`u16`), in ability order |
| … | 17 | Cast: ability ID (`u8`, 0 for none, then every field 0), elapsed ticks (`u16`), target (entity reference), point present (`u8`), channel target point (`2 × i32`, XZ) |
| … | 1 | Aura count, at most 8 |
| … | 10 × auras | Ability ID (`u8`), caster (entity reference), ticks left (`u16`), amount (`u16`), in slot order |

Pending intent codes 7–11 extend the list: code 7 (use ability, 7 bytes) carries the ability ID and an entity reference, code 8 (cancel cast, 6 bytes) the absent reference, code 9 (choose class, 3 bytes) class and sex, code 10 (equip item, 2 bytes) the bag slot, code 11 (unequip item, 2 bytes) the equipment slot, codes 12 (buy item) and 13 (sell item), 8 bytes each, the vendor NPC (`u32`), the offer or bag slot (`u8`) and the quantity (`u16`), code 14 (chat) the channel, length and text as in the command, codes 15 (accept quest, 6 bytes) and 16 (complete quest, 7 bytes) the NPC (`u32`), the quest (`u8`) and for code 16 the choice (`u8`), code 17 (abandon quest, 2 bytes) the quest, code 18 (directed strike, 6 bytes) the ability, facing (`u16`) and side and height codes, and code 19 (guard, 2 bytes) the lane as in the command. After each player's auras come its guard (lane `u8` as in the command, break ticks `u16`, at most 45; a dead player holds none) and its landing state (airborne `u8` 0 or 1, landing recovery ticks `u16` at most 15 and only on the ground, airborne-attack `u8` 0 or 1 and only while airborne), its climb or mantle (#490, 18 bytes: kind `u8` 0 free, 1 released, 2 climbing, 3 mantling; ticks `u16`, a release's at most 30, a mantle's at most 120; the wall's yaw `u16`; a mantle's feet goal `3 × i32`; a mantle's across flag `u8`; every field a kind does not use is zero), its dodge roll (#516, 5 bytes: kind `u8` 0 ready, 1 pending, 2 rolling, 3 recovering; the roll's yaw `u16`; ticks `u16`, a roll's below 36, a recovery's below 60; every field a kind does not use is zero; a dead player's is ready), its strike recovery (`u16`, at most 6) and its combo opening (present `u8`, struck creature `u32`, ticks since the slash `u16`, at most 24, and units the slash damaged `u8`, 1 to 3 (#910), all zero when absent; a dead player holds none), then the first tick it may speak again (`u64`, at most one interval ahead) and the chat lines it heard this tick (count `u8`, at most 4, then records as in the projection) follow, then the quest log: the turned-in mask (`u32`), the active quest count (`u8`, at most 10) and the active quests (quest ID and three stored progress bytes each, ascending). Stored progress of a collect objective is 0: its progress is the bag's count.

A creature record (after its ID come its life generation (`u64`) and its life's random stream state (`u64`, #861); the offsets below leave both out):

| Offset | Width | Field |
| --- | --- | --- |
| 0 | 4 | Creature ID (its spawn ID) |
| 4 | 1 | Level |
| 5 | 4 | Health |
| 9 | 2 | Facing |
| 11 | 12 | Position (`3 × i32`): the body, or the corpse |
| 23 | 12 | Velocity (`3 × i32`) |
| 35 | 1 | Life: 1 alive, 2 corpse, 3 despawned |
| 36 | 8 | Death tick (0 while alive) |
| 44 | 1 | AI: 1 idle, 2 engaged, 3 evading |
| 45 | 2 | AI timer: idle wait or walk ticks, evade ticks so far; 0 when engaged |
| 47 | 1 | Wander destination present: 0 or 1 (idle only) |
| 48 | 8 | Wander destination (`2 × i32`, XZ), zero when absent |
| 56 | 1 | Threat entry count, at most 64 |
| 57 | 9 × entries | Threat entries in entity order: entity reference and threat (`u32`) |
| … | 2 | Swing timer |
| … | 2 | Combat timer |
| … | 1 | Tapped: 0 or 1 |
| … | 4 | Tapping player ID, 0 when untapped |
| … | 1 | Remaining loot present: 0 or 1 |
| … | 6 to 14 if present | Copper (`u32`), item present (`u8`), optional validated item ID/quantity (`2 × u16`), quest item present (`u8`), optional validated quest item ID/quantity (`2 × u16`) |
| … | 2 | Ability timer: ticks until its content-bound ability may be used |
| … | 17 | Cast, as in the player record |
| … | 1 | Aura count, at most 8 |
| … | 10 × auras | Aura records, as in the player record |

The decoder rejects booleans other than 0 or 1, unknown codes, unknown or misplaced equipment items, an alive creature with a death tick, AI fields that do not fit their state, an absent threat unit, an untapped creature with a tapper, excessive counts, truncation and trailing bytes. Core then validates the state against the content during recovery: player uniqueness, nonzero bag revision, spawn slots, movement range, level and health bounds (the maximum includes the equipment's stamina), queue sizes, that only a full intent queue has dropped intents, that dead players hold no queued swing (a dead player's movement or jump intent from an earlier build is cleared on restore), that creature records match the content's spawns one-to-one in ID order with levels and health inside their template, positions inside the ±32,000-unit content range, wander destinations at most one unit beyond their spawn's wander radius, and state consistent with their life cycle (corpses and despawned creatures rest; only engaged creatures have threat, and threat tables hold only living players), and that player targets and tapping owners exist. Remaining loot requires an owned, unexpired corpse and rewards inside its exact authored template table (or none without a table), and a quest item must be one unit of a collect objective's item that the content's quests drop from that template; unknown items, impossible quantities/outcomes or money bounds fail closed. A quest log must name ascending, distinct quests of the content (none without a quest catalog), at most ten, none also turned in, each with its prerequisite turned in and stored progress within its objectives' counts (0 for collect objectives and unused slots); turned-in quests must exist and have their prerequisites turned in. Ability state is validated too: a player without a class has none; a class player's resource clock fits its class and level, its cooldowns are learned, ascending and within their catalog cooldowns, and its cast is a learned cast or channel in progress (only channels keep a point, only targeted abilities a target); a creature's ability timer stays within its bound ability's cooldown plus jitter (or the 120-tick lockout) and only an engaged creature casts its own ability; auras name catalog abilities with an aura, time left within the duration, the fixed amount of snares, hastes, roots and stuns, and a nonzero damage-over-time, heal-over-time or shield amount no larger than any player level reaches (the catalog effect at level 10), at most one per caster and ability, each cast by a living player who learned it, on that player for heal over time, haste and absorb and on a creature otherwise; cast targets and aura casters exist, players cast only at creatures and creatures only at living players (a death removes every creature cast at the fallen player); dead units neither cast nor keep auras, and a dead Warden has no rage and no decay ticks. Default engine configuration and pinned physics behavior are part of the continuation contract: recovering mid-run, mid-jump, with a pending jump, mid-chase, mid-swing, after a death, during an evade, mid-cast, mid-channel, during a creature cast or with a damage or heal over time, root or shield active reproduces the continuation exactly.

Canonical data is for trusted replay/recovery and server-side verification. It must never be passed to the browser renderer or substituted for a player projection.

## Protocol identity

Every snapshot leads with the 24-bit protocol ID and every command with its low byte. The ID is `mmorpg_protocol::PROTOCOL_ID`, which the browser reads through `mmorpg-wasm`. It is not a counter and nobody picks it: at compile time it is a hash of the wire layout description `fixtures/protocol/layout.txt` and of the byte fixtures ([ADR 0006](adr/0006-merge-safe-format-identities.md), [ADR 0012](adr/0012-derived-protocol-id.md)), with the low byte kept off 1–13. The description has one line per command kind and one line per field of the canonical snapshot, player projection and redirect samples (`message @offset width`). `mmorpg-protocol`'s layout test traces it from the decoders. The byte fixtures (`commands.hex`, `player-snapshot.hex`, `player-loot.hex`, `presentation-observation.hex`, `canonical-snapshot.hex`) spell the ID bytes `PP`. A change to the command, projection, observation or canonical layout re-records them (`MMORPG_UPDATE_FIXTURES=1 cargo test -p mmorpg-protocol --locked`, or `scripts/rerecord.sh`), and the next build derives the new ID. Two branches that change different messages edit different lines and merge cleanly. Two that change the same message conflict in its lines, never silently. Decoders accept only the current ID, and every error names both IDs. Old bytes are never reinterpreted: recovery bundles and saved browser worlds of another ID fail closed. The one exception is a persistent world's stopped checkpoint, which the upgrade step reads in one of the earlier canonical layouts `mmorpg_protocol::PREVIOUS_LAYOUTS` lists ([ADR 0015](adr/0015-persistent-world-upgrades.md)). A change to the canonical layout either keeps every listed layout decoding its fixture in `fixtures/persistence/` or retires the oldest with its fixture.

The content revision is the content hash ([Canonical scope](#canonical-scope)); content changes never edit a number. Battle Royale projections carry the content revision of the pinned battle-royale host, which `web/src/world/battle-royale/protocol.ts` pins with the host.

The sections below record how the layouts grew; their version numbers are historical.

## World traps (#300)

Canonical snapshots add, after the boulders, a `u8` count and per trap in ID order its ID (`u8`), a fired flag and tick (`u8`, `u64`) and a `u8` hit count with, per hit in unit order, the unit reference and the tick from which it may be hit again (`u64`), so a restored zone continues a fall and never deals a hit twice. Player projections add, after the summoned terrain, a `u8` count (at most 4) and per fired pressure trap its ID (`u8`) and age in ticks (`u16`), nearest first; blades and spikes need no projection, clients derive them from content and the tick. Event kind 23 is `TrapHit`: flags the trap ID, no source, the victim as target and `amount` the damage. The protocol ID is new.

## Boulders in canonical state (#299)

The boulder trap appends, after the debris in canonical snapshots, a count (`u16`) and per boulder in creature-ID order its creature ID (`u32`), spin (`3 × f32`, radians per tick), a pusher flag and player (`u8`, `u32`) and idle ticks (`u16`). Its position and velocity are the creature record's, so a restored zone continues a roll exactly. Player projections need no new layout: a boulder is an ordinary creature record, prop kind 5, and clients derive its drawn roll from where it is. The protocol ID is new.

## Full `i32` positions (#424)

Farmland and Hamlets extends Greyhaven's zone to z = +640 m, beyond the old `i16` range, so every projected position travels as a full `i32` in units (owner decision 2026-10-25): entity records grow from 21 to 27 bytes, projectile records from 14 to 20 and debris records from 19 to 25. `MAX_WIRE_ENTITIES` drops from 45 to 35, `MAX_CONTENT_COORDINATE_UNITS` rises from 32,000 to 100,000 and `MAX_DOORS` drops from 16 to 10, so the viewer and its target still fit beside every other full section. Commands and canonical snapshots are unchanged; the protocol ID is new.

## Starter XP snapshot v6

Version 6 adds current-level XP (`u32`) after each canonical player's level,
and XP plus next-level threshold (two `u32`s) after the self section's level.
The 1,077-byte projection budget is unchanged: 63 fixed bytes, up to 48 entities
without events or 37 with all 16 events. The largest attainable payload is
1,071 bytes because records advance in multiples of seven.

Both Rust and browser decoders reject out-of-range player levels, nonzero
capped XP/threshold, zero uncapped thresholds and XP at or above its threshold.
Canonical restore validates XP against the exact shared curve. Version 5 is
retained as legacy fixture evidence and rejected; there is no implicit save or
recovery migration. Existing version-5 recovery directories need an explicit
migration or fresh development state. Commands remain version 2.

## Starter inventory snapshot v7

Version 7 adds the canonical bag/revision/change tick and optional self bag sheet
above. Core schema is also 7. Content identity includes the immutable catalog,
starter grant and declared RNG seed. Greyhaven revision 4 preserves revision 3’s
RNG seed, so adding bags does not reroll existing creature/combat scripts.

Version 6 and earlier snapshots and recovery bundles fail closed. The v5/v6
fixtures remain legacy rejection evidence; this change supplies no implicit
migration for saved recovery directories. Commands remain v2 with additive tag 7.
The browser validates the supported wire catalog’s stack shapes, not grant rules.

## Corpse loot snapshot v8 and command v3

Version 8 adds canonical copper, remaining corpse rewards, an independent loot RNG
state and queued death-fenced claims. Projections add copper, optional complete
loot state and creature flag bit 7. Command version 3 adds tag 8 and rejects v2.
Greyhaven revision 5 binds loot catalog revision 1; its fingerprint is
`5dcb5d3b46dc5451`. The existing AI/combat seed remains unchanged.

Version 7 and earlier snapshots/checkpoints, version 2 and earlier commands, and
old recovery bundles fail closed. Historical fixtures remain rejection evidence.
This change provides no automatic migration; arrange an explicit migration or
fresh development recovery state before upgrading a standalone host.

## Classes and abilities: snapshot v9 and command v4

Version 9 adds the class choice, class resources, the global cooldown, cooldowns, casts, channels and auras of players and creatures to canonical records, the viewer's ability state and the target's cast and auras to projections, player appearance by class, ability events 7–13 and error codes 15–21. Command version 4 adds tags 9–11 and rejects v3. Greyhaven revision 6 binds ability catalog revision 1 (fingerprint `19e2d33bf767bf2f`) and keeps the existing AI/combat seed; lurker and bandit abilities draw from it, so fights with them change.

### Classes and abilities

The catalog (`mmorpg_core::ABILITY_CATALOG`, revision 1) gives every ability a global `u8` ID; the WASM `catalog()` export (format v3) carries names, users, unlock levels, costs, cast times and cooldowns for clients. Abilities resolve in tick step 1 (instants) or step 6 (casts and channels); see [ARCHITECTURE.md](ARCHITECTURE.md#units-combat-and-creature-ai). A refused `UseAbility` reports the first failing check in this order: class (no class), learned (not learned, also for other classes' and unknown IDs), alive (you are dead), stunned, casting (already casting), global cooldown and cooldown (not ready), resource (not enough resource), then for an offensive ability without a projectile the aimed unit (no target: nobody in front, #517) and, for a combo follow-up, its struck unit's target and range checks (invalid target, out of range, line of sight). A cast whose target died completes as interrupted; one that cannot be paid on completion reports not enough resource.

Version 8 and earlier snapshots/checkpoints, version 3 and earlier commands and old recovery bundles fail closed. Historical fixtures remain rejection evidence. This change provides no automatic migration; arrange an explicit migration or fresh development recovery state before upgrading a standalone host.

## Equipment: snapshot v10 and command v5

Version 10 adds the six canonical equipment slots after each player's bag, pending intent codes 10 and 11, the viewer's melee damage range after its cast record, equipment and stat totals in the self sheet (84 bytes when present) and error code 22. Command version 5 adds tags 12 and 13 and rejects v4. Item catalog revision 2 adds seven equippable items, loot catalog revision 2 drops them from humanoids, and Greyhaven revision 7 binds both (fingerprint `5a8f35c63f4c8849`) and keeps the existing AI/combat seed. The projection budget, `MAX_WIRE_ENTITIES` and the entity record are unchanged. The WASM `catalog()` export is format v4: each item gains `slot` (`null` or `"mainHand"`, `"offHand"`, `"head"`, `"chest"`, `"legs"`, `"feet"`) and `stats` (`{stamina, strength, agility, intellect}`).

Version 9 and earlier snapshots/checkpoints, version 4 and earlier commands and old recovery bundles fail closed. Historical fixtures remain rejection evidence. This change provides no automatic migration; arrange an explicit migration or fresh development recovery state before upgrading a standalone host.

## Vendors: snapshot v11 and command v6

Version 11 adds pending intent codes 12 and 13 to canonical player records and error codes 23 and 24 to events; the player-visible layout is otherwise unchanged. Command version 6 adds tags 14 and 15 and rejects v5. Vendor catalog revision 1 gives every catalog item a sale value and binds Innkeeper Bram Tolliver's eight-offer stock; Greyhaven revision 8 binds it (fingerprint `e07f6bec8e077beb`) and keeps the existing AI/combat seed. The projection budget, `MAX_WIRE_ENTITIES` and the entity record are unchanged. The WASM `catalog()` export is format v5: each item gains `sellPrice`, and `vendorCatalogRevision` and `vendors` (`[{npc, offers: [{item, price}]}]`, offer order is the wire offer index) list the stock.

Version 10 and earlier snapshots/checkpoints, version 5 and earlier commands and old recovery bundles fail closed. Historical fixtures remain rejection evidence. This change provides no automatic migration; arrange an explicit migration or fresh development recovery state before upgrading a standalone host.

## Zone chat: snapshot v12 and command v7

Version 12 adds the chat section after the events of player projections (one count byte when empty, so the fixed part is 105 bytes), pending intent code 14 and the per-player chat rate limit and heard lines to canonical records, and error code 25. Command version 7 adds tag 16 and rejects v6. Content, catalogs and the entity record are unchanged; whole entity records now fill a projection to at most 1,074 bytes.

## Zone emotes: snapshot v13 and command v8

Version 13 adds channel 2 (emote) to chat records in player projections and canonical heard lines, and to pending chat intents (code 14) in canonical records. Command version 8 adds tag 17 and rejects v7. Content, catalogs, the entity record and the projection budget are unchanged; an emote record (6 bytes) is smaller than any chat line.

Version 12 and earlier snapshots/checkpoints, version 7 and earlier commands and old recovery bundles fail closed. Historical fixtures remain rejection evidence. This change provides no automatic migration; arrange an explicit migration or fresh development recovery state before upgrading a standalone host.

## Quests: snapshot v14 and command v9

| Training | 3 | `[protocol, tag = 47, control: u8]` (#1466, 0 reset the active resource to its class starting value, 1 refill it, 2 reset cooldowns, 3 clear statistics) |

The Outpost yard projection carries an empty training section when the zone admits the viewer to practice. The client fills the journal, five-second damage window, recent attacks and pending strike geometry for its own presentation. Practice controls remain decodable for client adapters. The host refuses them and explicit dummy combat targets. Private damage, resets and cooldowns never cross the network or enter a new checkpoint. This change keeps the shared wire layout and protocol ID. Greyhaven alone fingerprints its authored client-local yard rules. A stopped Greyhaven world written before that content change uses the normal content upgrade, which retains its durable character records and their ordinary clocks.

Version 14 adds the quest part to the self sheet, a quest item to loot sheets and canonical corpse rewards, quest events 14 and 15, error codes 26–28, pending intent codes 15–17 and each player's quest log to canonical records. The projection's fixed part is unchanged (105 bytes), so `MAX_WIRE_ENTITIES` stays 46; with every section full the viewer and its target still fit (1,003 of 1,077 bytes). Command version 9 adds tags 18–20 and rejects v8. Item catalog revision 3 adds the Wolf Pelt (item 10, stacks to 10), vendor catalog revision 2 prices it, quest catalog revision 1 is the Greyhaven chain, and Greyhaven revision 9 binds all three (fingerprint `2630ca15716973f3`) and keeps the existing AI/combat seed; quest drops draw nothing from the loot stream. The WASM `catalog()` export is format v6: `questCatalogRevision` and `quests` (`[{id, name, text, giver, ender, prerequisite, objectives: [{kind, target, source, count}], experience, copper, choices}]`; objective order is the progress slot, choice order the reward index) list the quests.

Version 13 and earlier snapshots/checkpoints, version 8 and earlier commands and old recovery bundles fail closed. Historical fixtures remain rejection evidence. This change provides no automatic migration; arrange an explicit migration or fresh development recovery state before upgrading a standalone host.

Quest evidence (#1019) adds the `Inspect` command (tag 40: version, tag, evidence spot ID `u32`) and pending intent code 33 with the same spot ID in canonical records. The quest sheet is unchanged: an inspect objective is stored progress (0 or 1) like a talk objective, and its objective code in the content identity is 7.

Quest actions (#1019, slice 2) add the `QuestAction` command (tag 41: version, tag, NPC ID `u32`) and pending intent code 34 with the same NPC ID in canonical records, error codes 54 `Distrusted`, 55 `NpcBusy`, 56 `EscortLost` and 57 `NotSellable` (a vendor refuses quest supplies and lent arms), and a canonical escorts section after gathering: a count (`u8`), then per escort in NPC order its NPC and player (`u32`), feet XZ (`i32` each), facing (`u16`), velocity (`i8` each), ticks behind (`u16`), rest end tick (`u64`) and its trail, a count (`u8`, at most 64) of XZ points (`i32` each). Objective codes 8–13 (use item, escort, interview, defeat with a loan, crush, demolish) enter the content identity; the quest sheet is unchanged, as each stores its progress in the log.

Carried loads (#1077) add the `Lift` command (tag 42: version, tag, load source ID `u32`, 0 for the player's own set-down load) and the bare `SetDown` command (tag 43), pending intent codes 35 (with the same `u32`) and 36 in canonical records, error codes 58 `HandsFull`, 59 `NotCarrying`, 60 `NoFooting` and 61 `LoadLost`, and a canonical loads section after the escorts: a count (`u16`, at most 4,096), then per load in player-ID order its player and source (`u32`) and whether it is set down (`u8`); a set-down load adds its base (`i32` each), facing (`u16`) and the tick it is gone (`u64`). Projections do not grow: a player record's weapon byte keeps the weapon family in its low nibble and carries 1 + the code of the load in both arms in its high nibble (0 for none; crate 0, sack 1, firewood 2, hay 3, basket 4, water jug 5), and the debris count byte counts the debris in its low five bits and up to four set-down loads near the viewer, nearest first, in its high three. Each load record follows the debris records: kind code with bit 7 set when the viewer set it down, base (`3 × i32`) and facing (`u16`), 15 bytes. Loads take the budget the units leave before the debris. Objective code 14 (deliver a load: source and NPC) and the content's load sources enter the content identity; the quest sheet is unchanged.

Farm defence (#1019, slice 3a) adds no command: a defence starts through `QuestAction`, material goes into a construction site through `SetDown`, and civilians are tended through `RaidAid` with task indices after the authored aid tasks. It adds error code 62 `SiteNotReady`; raid notices 5 `Stood` and 6 `Overrun`; in the canonical raid state, after the running incident's participants, a defence's civilians' health (count `u8`, at most 4, each `u32`; empty for a night raid) and, after the last resolution's outcome, whether it was a defence (`u8`); and a canonical constructions section after the loads: a count (`u16`, at most 64), then per site in content order its piece (`u32`), materials (`u8`), builders (count `u8`, at most 4, each `u32`) and whether it is raised (`u8`), a raised site adding the tick it rose (`u64`). The raid signal's flags byte gains bit 3 for a running defence, followed by its standing civilians (`u8`) before the aid tasks. Objective codes 15 (build: piece), 16 (defend: NPC) and 17 (aid: chore and count), the construction sites and the raid site's civilians enter the content identity.
The shrine and the ledger (#1019, slice 3b) add the `Decide` command (tag 44: version, tag, NPC ID `u32`, 1-based option `u8`) and the `Operate` command (tag 45: version, tag, mechanism ID `u32`), with pending intent codes 37 (NPC `u32`, option `u8`) and 38 (mechanism `u32`) in canonical records; error codes 63 `SealOpen` and 64 `Warded`. The world sheet ends with the seals (count `u8`, each piece `u32`, set-glyph mask `u8` and open `u8`) and the wards (count `u8`, each mechanism `u32` and the tick its weak point closes `u64`), so it changes only when a glyph is worked or a seal opens or closes. The canonical snapshot ends with the seals (count `u16`, each piece `u32`, its glyphs' set ticks as a count `u8` of flag `u8` and tick `u64` when set, openers as a count `u16` of `u32`, and open `u8` with the opening tick `u64`) and the wards (count `u16`, each mechanism `u32` and exposed-until tick `u64`). A quest log (canonical and in character records) ends with its decisions' outcomes: a count (`u16`), then per turned-in quest in ascending order its ID (`u32`) and option (`u8`); the character record schema is `0xe26d`, and records of the previous schema `0x47e2` load with none decided. Objective codes 18 (transcribe: spot and item), 19 (unseal: piece) and 20 (decide: NPC), a quest's further required quests and decision options, the mechanisms, seals, wards and NPC departures enter the content identity.

The farmland's stories (#1019, slice 4a) change no layout: a paid decision option's price and a hidden evidence spot's directions enter the content identity where authored, and the world sheet's seals list holds the mill sluice beside the shrine's seal (one more 6-byte entry). Paying for an option is refused with the existing error code `NotEnoughMoney`.

The flock (#1019, slice 4b) adds no command and no projected record: its sheep are NPC records whose position, velocity and health the zone drives. It adds error codes 65 `FlockUnsettled`, 66 `FlockFell` and 67 `StrayBolted`, and the canonical snapshot ends with the livestock: the driven or penned strays (count `u8`, each NPC `u32`, feet XZ `i32` each, facing `u16`, velocity `i8` each, driver flag `u8` with the player `u32` when set, ticks still `u16` and pen rest end `u64`), then the watch (flag `u8`; when set its start tick `u64`, the sheep's health as a count `u8` of `u32`, the wolves' gap holds as a count `u8` of `u16`, the wolves stood `u8` bits and the recovery tick `u64`). Objective codes 21 (herd: NPC), 22 (watch: NPC) and 23 (lay: spot and item), the strays and the watch enter the content identity.

The missing family and the granary (#1019, slice 4c) add no command, error code or projected record. The canonical snapshot ends with each further raid site's state after the livestock: a count (`u8`, at most 3), then each state in content order encoded as the night raid's. A raid signal is the site's whose signal reaches the viewer (at most one does), and `RaidAid` task indices are that site's. Objective codes 24 (escort home: NPC and destination NPC) and 25 (recruit: NPC), the escort companions, each raid site and its steward enter the content identity.

The ring and the barrow (#1019, slice 5a) add no command, projected record or snapshot section. They add error codes 68 `OutOfOrder` and 69 `StaffShown`. A decide objective's projected progress is now its chosen option (as the log already stored it), so clients see which option was taken. Objective code 26 (work in order: sequence and count), the mechanism sequences, an option's handed item and fight, an attitude's arcane distrust and an evidence-free confrontation enter the content identity.

The debt and the Downs road (#1019, slice 5b) add no command or projected record. They add error codes 70 `PatrolResting` and 71 `PatrolArrived`. The canonical snapshot ends with the supply patrols' runs after the further raid sites: a count (`u8`, at most 16), then per run in lookout order its lookout NPC (`u32`), start tick (`u64`), its members' marches (count `u8`, at most 6, each the next waypoint `u8` and anchor XZ `i32` each) and its rest end tick (`u64`). Objective codes 27 (sight: lookout NPC) and 28 (ambush: lookout NPC) and each supply patrol (lookout, members, route, sight and post radii) enter the content identity.

The village and the river (#1019, slice 6a) add no command, error code, projected record or canonical byte. A decision option's turn-in reward enters the content identity only where authored (`reward` and its copper), so earlier content keeps its identity bytes.

Crossings under threat (#1019, slice 6b) add no command or projected record: the carter's cart is his NPC record (placement along the route, `Hauling` posture and health percent). They add error codes 72 `CartResting`, 73 `CartLost` and 74 `TooDeep`. The canonical snapshot ends with the ford crossings after the supply runs: a count (`u8`, at most 4), then per crossing in carter order its carter NPC (`u32`), start tick (`u64`), progress along the route (`u32`), cart health (`u32`), stood raiders (`u8` bits), halted (`u8`, 0 or 1) and rest end tick (`u64`); then the lying lures, a count (`u8`, at most 8) and per lure in spot order its evidence spot (`u32`) and end tick (`u64`). Objective codes 29 (crossing: carter NPC) and 30 (outflank: template and count), each crossing (carter, route, health, raiders with their delays, radius) and each lure spot (spot, item, template) enter the content identity.

Westmere Tarn (#1019, slice 7) adds no command, projected record or canonical section: Old Tarnjaw is an ordinary creature record while it stands, and the lodge's defence is a raid site's existing state. It adds error code 76 `NotNight`. Objective code 31 (lead: NPC and evidence spot), an attitude's `wary` flag, a lure's risen creature and a raid site's `night_only` flag enter the content identity only where authored.

## Procedural action observations: snapshot v15, command v9 unchanged

Wire and core schema version 15 apply to both canonical and player-visible snapshots. They add event tags 16 and 17 within the existing 14-byte event record, without changing section layouts, entity sizes, content revision, gameplay/RNG, commands or the datagram budget. Ordinary attack occurrences are distinct from generic damage: periodic damage, ranged abilities and channel pulses never imply a new melee swing. Cast and action observations support per-actor presentation; damage observations support target-local impacts without participant HUD attribution. Queue priority and conservative packet filtering keep critical participant feedback and required viewer/target entities.

Version 14 and earlier snapshots/checkpoints and recovery bundles fail closed. Existing command version 9 remains compatible. No automatic checkpoint migration is provided; use an explicit migration or fresh development state when upgrading a host.

## Line of sight: snapshot v16, command v9 unchanged

Wire and core schema version 16 add error code 29, line of sight, without changing section layouts, record sizes, content revision, commands or the datagram budget. Core refuses a targeted ranged ability (`AbilityRange::Units`) when a deterministic `physics-engine` ray between the caster's and target's body centres hits a static content collider, both at use (nothing is paid, no cast starts) and again when a cast completes. Units never block each other. A creature does not start Muck Bolt without line of sight and the bolt fizzles as interrupted if its target moved behind cover. Version 15 and earlier snapshots/checkpoints and recovery bundles fail closed; `player-snapshot-v15.hex` remains as rejection evidence.

## Directed Heroic Strike: snapshot v17 and command v10

Command version 10 adds `DirectedStrike` (tag 21) and rejects v9. Wire and core schema version 17 add pending intent code 18 and event kind 18 (strike swept) within the existing 14-byte event record, without changing section layouts, record sizes, content revision, the ability catalog or the datagram budget. The directed mode is one more way to execute Heroic Strike (Atlas 5.2.27, 5.2.53): one ability ID, unlock, Rage cost, cooldown and global cooldown; core alone resolves the sweep's physical coverage (see [Commands](#commands)). Version 16 and earlier snapshots/checkpoints, version 9 and earlier commands and recovery bundles fail closed; `player-snapshot-v16.hex` and `commands-v9.hex` remain as rejection evidence.

## Shield guard: snapshot v18 and command v11

Command version 11 adds `Guard` (tag 22) and rejects v10. Wire and core schema version 18 add the viewer's guard (four bytes after the melee damage range, so the fixed part grows from 105 to 109 bytes and the 46-record `MAX_WIRE_ENTITIES` is unchanged), each canonical player's guard after its auras, and event kinds 19 (blocked) and 20 (guard broken) within the existing 14-byte record. Content revision, the ability catalog and the datagram budget are unchanged. Core alone decides lane, coverage, overpower and recovery (see [Commands](#commands)). Version 17 and earlier snapshots/checkpoints, version 10 and earlier commands and recovery bundles fail closed; `player-snapshot-v17.hex` and `commands-v10.hex` remain as rejection evidence.

## Movement-dependent Warden melee: snapshot v19, command v11 unchanged

Wire and core schema version 19 add the viewer's melee stance (one byte after the guard, so the fixed part grows from 109 to 110 bytes and the 46-record `MAX_WIRE_ENTITIES` is unchanged) and each canonical player's landing state after its guard. Only a living Warden has a stance; core alone derives it from the physics body and landing state and applies it (Atlas 5.2.69–5.2.70, `crates/mmorpg-core/src/stance.rs`). Commands, content revision and the datagram budget are unchanged. Version 18 and earlier snapshots/checkpoints and recovery bundles fail closed; `player-snapshot-v18.hex` remains as rejection evidence.

## Sword → Shield Bash combo: snapshot v20, command v11 unchanged

Wire and core schema version 20 add the viewer's combo phase (one byte after the melee stance; the fixed part grows from 110 to 111 bytes and the 46-record `MAX_WIRE_ENTITIES` is unchanged) and each canonical player's combo opening after its landing state. Core alone opens, ages, consumes and validates the opening (Atlas 5.2.39–5.2.51, `crates/mmorpg-core/src/combo.rs`): only a directed Heroic Strike that lowers a creature's health opens it; a Shield Bash requested during the 0.2 s impact waits in the intent queue, and one resolving in the following 0.6 s window strikes the struck creature, may ignore only that slash's global cooldown and otherwise obeys every Shield Bash rule. Commands are unchanged. Version 19 and earlier snapshots/checkpoints and recovery bundles fail closed; `player-snapshot-v19.hex` remains as rejection evidence.

## Buffered guard: snapshot v21, command v11 unchanged

Wire and core schema version 21 change only canonical state: a `Guard` command now becomes pending intent code 19 (2 bytes, the lane), consumed in order with strikes so the last-pressed gesture wins, and each player carries its directed strike's committed recovery (`u16`, at most `STRIKE_RECOVERY_TICKS` = 6) before its combo opening. A guard raised during that recovery is held but protects only when it ends; a release or stun before then discards it (Atlas 5.2.39, 5.2.41, #156). The player projection's layout is unchanged; its version moves with the shared constant. Version 20 and earlier snapshots/checkpoints and recovery bundles fail closed; `player-snapshot-v20.hex` remains as rejection evidence.

## Magic missiles: snapshot v28

Wire version 28 and core schema 27 (#289) add the projectile kind 3, a magic missile, to the
player projection's and canonical snapshots' projectile records; layouts are unchanged. A
missile ignores gravity: a tracking missile homes on its target at its own speed, a free one
flies level along the caster's facing. Ability catalog revision 5 makes Firebolt (ID 9) carry a
missile and lets it be cast without a target (along the facing), and the catalog bytes now
include each ability's projectile kind (0 for none). A recovered cast may have no target when
its ability aims freely. Commands are unchanged (v13). Version 27 snapshots and checkpoints
fail closed; `player-snapshot-v27.hex` remains as rejection evidence.

## Destructible structures: snapshot v27 and command v13

Wire version 27 and core schema 26 (#305) add destructible structure pieces. After the doors, the player projection carries a piece count (`u8`, at most 6) and per piece that is not intact, in ascending ID order: ID (`u16`) and stage (`u8`: 1 damaged below two thirds of its health, 2 crumbling below one third, 3 destroyed); intact pieces are not sent. The fixed part grows to 115 bytes (`MAX_WIRE_ENTITIES` stays 45). Canonical snapshots append, after the debris, a count (`u8`) and per content piece its ID (`u16`), health (`u32`), last change tick (`u64`) and the regrowth ticks repair added since (`u32`); each player record gains the piece it is repairing (`u16`, 0 none, else ID + 1) after its strike recovery. Command version 13 adds `Repair` (tag 24) as pending intent code 21 (2 bytes, the piece reference). Content binds sites and pieces with `ZoneContent::with_structures` (fingerprint `mmorpg.zone-content/v11`); Greyhaven revision 20 adds the Redbrand watch post. Version 26 and earlier snapshots/checkpoints, version 12 and earlier commands and recovery bundles fail closed; `player-snapshot-v26.hex` and `commands-v12.hex` remain as rejection evidence.

## Breakable props and debris: snapshot v26

Wire version 26 and core schema 25 (#288) add debris. After the projectiles, the player projection carries a debris count (`u8`, at most 16) and per piece, nearest first: ID (`u16`, the zone's ID truncated; presentation identity only), prop kind (`u8`: 0 crate, 1 barrel, 2 powder barrel, 3 fence), piece index (`u8`, into `mmorpg_core::debris_pieces`, which also gives its half extents), position (`3 × i16` units, the centre), rotation (`4 × i16` quaternion `[x, y, z, w]` in 1/32,767 steps) and age (`u8` ticks since the break, saturating): 19 bytes. The fixed part grows to 114 bytes (`MAX_WIRE_ENTITIES` stays 45); debris takes only the budget the units and projectiles leave. Breakable props are ordinary creature records (family and behaviour `prop`) ranked after every other unit in a projection. Canonical snapshots append, after forced movement, the next debris ID (`u32`), a count (`u16`, at most 192) and per piece its ID (`u32`), kind, piece index, exact `f32` position, rotation, velocity (units per tick) and spin (radians per tick), age (`u16`, below 150) and a resting flag. Greyhaven revision 15 (fingerprint `1d9921ce3c12b1e1`) adds the prop templates 9–12 and spawns 900–924 and keeps the AI/combat seed; props draw nothing from the zone RNG. The WASM `catalog()` export is format v7: each creature template gains `prop` (`crate`, `barrel`, `explosive_barrel`, `fence` or `null`), and the family and behaviour vocabularies gain `prop`. Commands are unchanged. Version 25 snapshots and checkpoints fail closed; `player-snapshot-v25.hex` remains as rejection evidence.

## Forced movement: core schema 24

Core schema 24 (#287, Atlas 5.2.72) adds forced movement to canonical snapshots; wire version 25 and the player projection layout stay, and the projection's schema field moves with the shared constant. After the projectiles, canonical snapshots carry a count (`u16`, at most players + creature spawns) and per unit, in unit order: its reference, a move flag (`u8`) followed when set by the XZ velocity (`2 × i32` units per tick), remaining ticks (`u16`) and a charge flag (`u8`) with the charge target and its knockback (`i32` units), then the immunity left (`u16`, at most 30). A forced move sets its unit's horizontal velocity before the physics step; a move the world stopped (a wall) ends early, and every move is followed by 1 s of immunity. Ability catalog revision 3 adds Shield Bash's 3 m knockback, Fire Blast (ID 16) and Charge (ID 17). Each player now has at most 8 cooldowns (`MAX_COOLDOWNS`), one per action-bar slot. Schema 23 snapshots and checkpoints fail closed.

## Projectiles: snapshot v25

Wire version 25 and core schema 23 (#286) add projectiles. After the entities, the player projection carries a projectile count (`u8`, at most 8) and per projectile, nearest first: ID (`u16`, the zone's ID truncated; presentation identity only), kind (`u8`: 1 arrow, 2 crossbow bolt), position (`3 × i16` units, the tip), heading (`u16`, the facing convention) and pitch (`i16`, positive up; both 1/65,536 turns) and a stuck flag (`u8`, 0 or 1): 14 bytes. The fixed part grows to 113 bytes (`MAX_WIRE_ENTITIES` stays 45); projectiles are packed after the viewer and its target but before other entities. Canonical snapshots append the next projectile ID (`u32`), a count (`u16`, at most 256) and per projectile its ID (`u32`), kind, owner, ability, exact `f32` position and velocity, age (`u16`) and flight: 1 tracking (target, remaining ticks `u16`), 2 free, or 3 stuck (optional unit, `f32` offset, remaining ticks `u16`). Ability catalog revision 2 adds Crossbow Bolt (ID 15) and the projectile that carries Aimed Shot, Serpent Sting, Concussive Shot and Crossbow Bolt; loot catalog revision 3 adds the Redbrand Crossbowman. Version 24 snapshots and checkpoints fail closed; `player-snapshot-v24.hex` remains as rejection evidence.

## Rapier physics state: snapshot v24

Wire version 24 (#271) keeps the player projection layout (positions and velocities stay rounded `i16`/`i8`). Canonical snapshots now store each player's and living creature's position (units) and velocity (units per tick) as big-endian IEEE-754 `f32` (same four bytes per component), the exact physics-resolved state (Rapier's then; Physics Engine's since #648, with the layout unchanged), so recovery continues exactly; decoders reject non-finite values. A corpse keeps its whole-unit position. Version 23 snapshots and checkpoints fail closed; `player-snapshot-v23.hex` remains as rejection evidence.

## Zone clock, NPC routines and door cooldown: snapshot v23

Wire version 23 (#158) keeps the player projection layout and adds error codes 31 `vendor closed` and 32 `door busy`. Canonical snapshots append each door's last change tick (`u64`) after the door list; recovery restores it so the 45-tick player door cooldown survives a restart. The zone clock is a pure function of the tick (`mmorpg_core::time_of_day`): a day is 216,000 ticks (two real hours) and tick 0 is 08:00. Clients derive the time of day from the projected tick, and both skies follow it. NPC routines (`ZoneContent::with_routines`, fingerprint layer `mmorpg.zone-content/v8`) place their NPCs from the tick as well, so they add no canonical state. Hilda walks into the inn at 20:00 and back at 06:00; Bram refuses trade from 20:00 to 06:00. Greyhaven content revision 11. Version 22 snapshots and checkpoints fail closed; `player-snapshot-v22.hex` remains as rejection evidence.

## Doors: snapshot v22 and command v12

Wire and core schema version 22 add content doors (#158). `ZoneContent::with_doors` authors up to 16 doors, each a static collider-namespace body with a closed and an open leaf box; the Greyhaven inn's front door (door 1, content revision 10) is closed at zone start. The player projection carries every door's state after the self loot sheet (one count byte, then two bytes per door, so the fixed part grows from 111 to 112 bytes and `MAX_WIRE_ENTITIES` drops from 46 to 45). Canonical snapshots carry the same door list after the creatures, and recovery restores each open door's body; a content fingerprint with doors binds them (`mmorpg.zone-content/v7`). Command version 12 adds `UseDoor` (tag 23) as pending intent code 20 (2 bytes: door, open) and error code 30 `door blocked`. NPC services (vendors and quest givers) additionally need a clear head-height (1.6 m) sight line from the player to the NPC: static colliders and closed doors block it, a bar counter does not. Version 21 and earlier snapshots/checkpoints, version 11 and earlier commands and recovery bundles fail closed; `player-snapshot-v21.hex` and `commands-v11.hex` remain as rejection evidence.

## Managed hosted character controls

Native hosted worlds (#733) retain the existing game-server WebRTC channels, sequencing, welcome, reconnect, reliable control and snapshot codecs; no zone command/projection/canonical layout changes. The owner's WebTransport listener is loopback-only. Its character claim is `[1, 3, HMAC-SHA256 (32 bytes), inner claim…]`, where the inner claim is the development `[1, 1, appearance, CharacterId…]` payload. The per-run private local capability keys the HMAC over the player ID and connection epoch (`u32` big-endian each), then the complete inner payload. Unauthenticated development claims are rejected on a managed listener.

A WebRTC guest instead proves its local Ed25519 key before ticket issuance, bound to authenticated lobby/participant/match. The participant-aware control service translates its claim into the host-assigned character ID, ignoring any supplied ID. Unknown keys require owner approval; revoked keys fail connection revalidation. Character storage/lease acquisition, trusted admission inputs, class checks and save/recovery remain unchanged. Party controls retain family byte `2`. See [native hosted admission](adr/0011-native-hosted-guest-admission.md).

## Account character controls

An account host (#1354, [ADR 0017](adr/0017-account-authentication.md)) answers the capability request `[1, 0]` with `[1, 5]`. Its requests, encoded by `mmorpg_protocol::account` inside game-server's opaque control payload (no zone command, projection, observation or canonical layout change; the protocol ID is unchanged):

| Request | Answer |
| --- | --- |
| `[1, 5, ID token ASCII…]` — sign the session in (at most 4000 bytes) | `[1, 5, count u8]` then per character `appearance u8 · level u8 (0 before its first commit) · id length u8 · CharacterId…` |
| `[1, 6, appearance]` — create a character for the account | `[1, 6, CharacterId…]` (server-assigned) |
| `[1, 1, appearance, CharacterId…]` — claim one of the account's characters | `[1, 1]` |

A claim reaches character storage only for a signed-in session whose token is still valid, whose account is not revoked or blocked, and whose roster owns the ID with that class. Owner claims `[1, 3, …]` are refused. Refusals carry a reason, never the token.

## Development character controls

With `MMORPG_CHARACTER_DIR`, the host accepts these application payloads inside the
existing game-server reliable-control envelope (version 1, maximum 4096 bytes):

| Request | Response on success |
| --- | --- |
| `[1, 0]` — discover character storage | `[1, 1]` |
| `[1, 1, appearance, CharacterId UTF-8 bytes…]` — claim the character | `[1, 1]` |
| `[1, 2]` — commit and release the bound character | `[1, 2]` |

Appearance uses the existing `1 + class × 2 + sex` encoding. The client sends no
record or gameplay facts. A rejected capability permits the existing anonymous
session path; a refused or interrupted claim fails entry without a fresh character
fallback. Reconnect preserves the existing binding and command sequences.

The host leases storage before submitting trusted host input `[1, 1, record…]`,
where `record` uses the existing character-record codec. Input `[1, 2]` parks the
exact bound record for logout. These inputs appear only in private replay/recovery;
no client command or player-snapshot version changes. Private canonical snapshots
with bindings use the `MMOC` adapter envelope described in
[the admission decision](adr/0003-development-character-admission.md); v1 is no longer read, v2 (#1153)
adds park-time grants, and v3 (#1449) appends the durable outbox of recent grants and
departures while it holds anything ([ADR 0022](adr/0022-batched-durable-commits.md)).

## Summoned terrain (#293)

Ice Wall (ability 49) and Earth Pillar (50) are Arcanist instants that raise a temporary obstacle 4 m in front of the caster along its facing: an exact oriented `RigidBody::turned_box` in the static collider namespace (body IDs 983,616–999,999, reserved below zone content), so movement, forced moves, line of sight, projectiles and navigation meet it as authored walls. A cast is refused before any cost (`NoRoom`, error 45) when no ground lies within reach of the caster's feet, a unit (player, creature, NPC or minion) or moving platform would touch the footprint, or the zone already holds its limit (`MAX_SUMMONED_TERRAIN`); `LineOfSight` when authored geometry blocks the way to the spot. Recasting replaces the caster's own obstacle of that kind. Projectiles that strike it chip it by 6, blasts deal their falloff damage, and a melee swing that covers no unit chips the nearest obstacle in its arc by 8; it melts at its expiry tick or at zero health, and its body leaves the world then.

The player projection's world section gains, after the structure pieces, a count (`u8`, at most 4) and per obstacle, nearest first: ID (`u32`), kind (`u8`: 0 Ice Wall, 1 Earth Pillar), centre (`3 × i32` units), facing (`u16`) and health percent (`u8`): 20 bytes. Canonical snapshots add, after the structure pieces, the next ID (`u32`), a count (`u16`, at most `MAX_SUMMONED_TERRAIN`) and per obstacle in ID order: ID (`u32`), kind, caster (`u32`), centre, facing, health (`u32`) and expiry tick (`u64`). A restored zone re-adds each body exactly as it stood.

## Movement spells and surface hazards (#294)

The catalog adds Warden **Heroic Leap** (51: instant, 20 s, 8 m along the facing, landing impact 6–10 + 2/level damage and 4 m knockback within 4 m, both falling to half at the edge), Ranger **Grappling Hook** (52: instant, 25 focus, 14 s, 20 m, 4–7 + 1/level damage, pulls the selected or aimed unit to melee reach at 18 m/s) and Arcanist **Blink** (53: instant, 40 mana, 15 s, 10 m along the facing). `MAX_COOLDOWNS` becomes 20 and the action bar's slots grow to 20. Canonical forced-movement records gain, after the charge, a leap byte: 0 or the leaping ability's ID (the landing is delivered when the unit next stands on the ground; a walled leap keeps falling). Two error codes join the wire: 46 `NoLanding` (no clear landing for a Blink, or a Heroic Leap from the air or deep water) and 47 `MovementImmune` (a Hook's target or a Heroic Leap's caster is already moved or immune).

Blink sweeps the caster's body from knee height along its facing: walls, closed doors, props, summoned terrain and terrain ridges above a stride end it short of them, it never crosses them, and it steps back until the ground within 1.2 m up or 3 m down has room for the body. Otherwise it is refused, free, with `NoLanding`.

Surface hazards are authored content with stable IDs (`ZoneContent::surfaces`, in the content identity): ellipses over a height band, each one `SurfaceKind`. Greyhaven has a frozen pond and Redbrand camp tar. `SurfaceKind::effect` is the contract: ice limits how fast velocity changes (players only); tar leaves 45% speed. No state is added: a slide continues from the body's canonical velocity, and ability-placed patches can reuse the same patch and effect records through a timed canonical list later.

## Cones, beams and chains: ability catalog 7

Ability catalog revision 7 (#292) adds Frost Breath (21), Lightning Beam (22, a channel) and Chain Lightning (23) for Arcanists. No wire or schema change: clients draw the cone from the caster's facing, the beam along it to its farthest damaged victim, and the chain through the caster's damage events in order.

## Trick shots: core schema 30

Core schema 30 (#291) adds to each canonical projectile its ricochet bounce count (`u8`, at most 2) and the two units a piercing shot already passed (two optional entity refs), after its age. Ability catalog revision 6 adds Piercing Shot (19) and Ricochet Shot (20). Player projections keep their wire layout: projectiles are still drawn from position and heading, so bounces and pass-throughs need no new fields. Schema 29 snapshots and checkpoints fail closed.

## Durable reward receipts: snapshot v29

Wire version 29 and core schema 28 (#40) add a nonzero `u64` creature-life
generation to each canonical creature and an optional canonical reward history.
The history contains configured receipt/tick limits, ordered consumed world and
per-player receipt sets, and this tick's ordered grants. XP and quest credit are
per character; corpse money/items are finite world entitlements. Respawn advances
the life generation; restoring older world state reloads durable receipts before
activation. These fields never enter player projections; their layout is unchanged.
Commands remain v13. Older v28 snapshots/checkpoints fail closed, and their fixtures
are retained as compatibility evidence. Reward storage and admission are composed
by the host, with no database I/O inside core ticks.

Trusted receipt admission uses host-input family version 1, tag 3, followed by a
version-1 reward receipt (at most 16 bytes). These inputs come from the fenced
storage worker, never a client command. Load every receipt before the character
admission input activates its body; duplicate pages are idempotent and emit no
new grant. Personal receipts survive the staged placeholder-body replacement.
Host-input family version 1, tag 4 clears only an unbound session's personal
receipt cache before cancelling or switching a pending character claim; it
rejects an active character and preserves globally consumed world receipts.
Queries retain only current/future creature lives and (#1128) this zone's raid and cart
incidents still able to pay or still to come, plus character-global quest
completion, and fail closed if the configured receipt bound is exceeded.

An explicit weaker-world reset requires confirmed retirement of the expected
writer and a compatible verified checkpoint without player sessions or durable
character bindings. It retains the world UUID, character records and all grant
receipts, advances the journal timeline once, and atomically publishes position
zero before discarding the old disposable journal. Identical retries are
idempotent; an active/stale writer or conflicting reset is rejected. The backend
must confirm replicated metadata before granting a successor. Ordinary recovery
never substitutes this reset for missing/corrupt checkpoint or journal data.

## Reward capacity never aborts a tick (#1112)

A new protocol ID (ADR 0006) covers two changes. The canonical reward history is now
`present u8 · max receipts u32 · max tick grants u16 · deferred count u32 · deferred ·
world count u32 · world keys · player count u32 · (player u32 · count u32 · keys)… · grant
count u32 · (player u32 · key)…`: every count widened from `u16` to `u32` and the receipt
bound with them, and the deferred zone payouts come right after the limits, each
`since u64 · player u32 · key · experience u32 · copper u32`, strictly ascending in that
order (the tick it was earned, then recipient, then key), at most 4,096 of them. Only
zone-paid keys (kill experience and objectives, raid participation and defence, cart
defence) may wait, none already consumed, each at most once. Error events gain code 53,
rewards busy: a loot claim or quest turn-in the tick cannot record is refused, the corpse
keeps its rewards and the quest stays in the log. Projections and commands are unchanged.

Host defaults derive from the 512-player zone: 256 receipts per character (131,072) and 4
zone payouts per player per tick (2,048). A trusted receipt input that does not fit the
zone's bound is rejected before the character activates (`the zone's reward receipt bound
cannot hold this character's stored receipts`), and the claim is cleared.

## Incident receipts expire (#1128)

No layout changes and the protocol ID stays. A raid or cart incident's receipt
(`RaidParticipation`, `RaidDefence`, `CartDefence`) expires once the incident can no
longer pay (Atlas 3.2.i1128). Incident numbers are the zone's own: its raid counter and
its cart day (from 1), so they mean something only in one zone of one world; the grant
IDs already carry both. The zone's incident floors, a pure function of canonical state,
name the oldest incident of each kind still able to pay: the running raid, or the last
lost one while an aid task is open, otherwise the next raid; the coming tick's cart day
until its ambush hold ends, otherwise the next day. With reward tracking, a tick that
raises a floor drops every receipt below it except those it granted itself, which drop
as the next tick begins; replay and recovery drop exactly the same. A trusted receipt
input below the floors is accepted and not loaded, and an aborted transfer restores
only receipts still above them. A payout waiting in the deferred backlog needs no
receipt: the waiting entry is its once-only guard, and the receipt it records when paid
expires with its incident.

Storage keeps every grant row. Admission loads a stored incident receipt only from the
zone's own world and zone and only at or above the zone's current floors, reading the
incident from the stored receipt bytes (version, tag, big-endian `u32`), so existing
characters shed their expired receipts on their next load without a migration. A weaker
world restore that rewinds a zone's counters loads the rewound incidents' receipts again
as still to come and never pays them twice.

## Arena combo continuation: snapshot v30 (#339)

Snapshot wire version 30 / core schema 29 extend the canonical combo opening's target
from a creature ID to the existing five-byte optional entity reference. The record is
still seven bytes: target kind + ID, then elapsed ticks (`u16`); an absent opening has
an absent target and zero elapsed ticks. Eligible arena players can therefore be the
confirmed directed-strike target and receive the existing buffered Shield Bash.
Canonical validation checks arena eligibility and entity existence. Command version 13
and the player projection payload layout are unchanged; snapshot headers advance with
the shared version. Older snapshot/checkpoint versions fail closed. Arena opt-in is
bound separately through the immutable content fingerprint; ordinary Greyhaven remains
safe. Dedicated arena admission belongs to its host; this format does not implement
in-world duels or alter their deferred nonlethal/isolation policy.

## Shared boss encounters: snapshot v31 / core schema 31 (#276)

Each canonical creature gains, after its auras, an optional boss encounter: a presence byte, then
the locked participants and the contributors, each a `u8` count (at most 64) and that many
`u32` player IDs in ascending order. The creature AI gains `Rallying` (code 4): its tick counter
in the timer field and its rally point in the destination field. Ability catalog revision 8 adds
Redbrand Whirl (24). Player projections keep their layout; only the version bytes change.
Snapshot v30 / schema 30 payloads fail closed.

## Water, swimming and breath: snapshot v32 / core schema 32 / command v14 (#274)

Greyhaven revision 23 gives Stillwater Lake an authoritative water volume (an XZ ellipse with a
flat surface) over a 9 m basin. Each canonical player gains, after its jump flag, the held `rise`
(`i8`, -1..=1) and its breath clock: the `u16` breath ticks left (at most 900, 30 s) and the `u16`
drowning tick counter. The player projection's self-ability section gains the viewer's `u16`
breath ticks after the combo phase code (fixed part 117 bytes); values above 900 are malformed.
Entity records keep their layout: clients derive a player's water mode (dry, wading, swimming,
submerged) from its projected position and the content's water volumes, as the zone does. Packing
now reserves the trailing debris count byte when it plans the entity prefix, so a kept observation
never names an entity that did not fit. Snapshot v31 / schema 31 payloads and command v13 fail
closed.

## The Sunken Shrine: snapshot v33 / core schema 33 (#274)

Greyhaven revision 24 sinks a ruined shrine and a flooded 64 m cave into Stillwater Lake; water
volumes may carry authored air-pocket boxes, where a head is not submerged. The canonical creature
AI gains `Trailing` (code 5): its ticks left (at most 180) in the timer field, no destination, and
then the trailed player's `u32` ID. Event kind 21 is `LostInterest`: flags 0, the creature as the
source, no target and amount 0, sent to the player a trailing lurker gave up on. Item catalog 4
adds the Sunken Relic (11), vendor catalog 3 prices it, and quest catalog 2 adds the retrieve
objective (code 5: an item granted by swimming into an area) and quest 10, *The Sunken Shrine*.
No combat reaches into, out of or between submerged units. Commands stay v14. Snapshot v32 /
schema 32 payloads fail closed.

## The Necromancer: snapshot v34 / core schema 34 (#301)

Class code 3 is the Necromancer, a mana caster like the Arcanist (same maximum and five-second
rule, intellect as its primary stat); player appearance codes 7 and 8 follow from
`1 + class × 2 + sex`. Projectile kind 4 is a shadow missile, which flies and homes like the
magic missile (kind 3); layouts are unchanged. Ability catalog revision 10 adds Shadow Bolt (26),
Corruption (27), Drain Life (28) and Bone Shield (29), and effect code 20, a channelled drain:
every pulse damages the channel's target and heals the caster by the health it lost, and the
channel breaks when the target dies or leaves line of sight or range. Commands stay v14 (class 3
is now a valid `ChooseClass`). Snapshot v33 / schema 33 payloads fail closed;
`player-snapshot-v33.hex` remains as rejection evidence.

## The Rogue: snapshot v35 / core schema 35 (#302)

Class code 4 is the Rogue, a focus fighter like the Ranger (100 focus, +5 per second, agility as
its primary stat); player appearance codes 9 and 10 follow from `1 + class × 2 + sex`. Layouts
are unchanged. Ability catalog revision 11 adds Sinister Strike (30, a melee weapon strike),
Poisoned Blade (31, a melee damage over time), Gouge (32, an interrupt and stun without
knockback) and Adrenaline Rush (33, a self haste), all from existing effect codes. Commands
stay v14 (class 4 is now a valid `ChooseClass`). Snapshot v34 / schema 34 payloads fail closed;
`player-snapshot-v34.hex` remains as rejection evidence.

## The Cleric: snapshot v36 / core schema 36 (#303)

Class code 5 is the Cleric; player appearance codes 11 and 12 follow from `1 + class × 2 + sex`.
Its resource is faith, resource kind 4: 0–100, starting empty, built by half of each hit's
damage dealt and each heal's health restored (at least 1, at most 15 per event), decaying 2 per
second out of combat like rage and drained on death. Projectile kind 5 is a holy missile, which
flies and homes like the magic missile. Ability catalog revision 12 adds Smite (34, a 2 s cast
holy missile, free), Renew (35, a heal over time of 25 % of the recipient's maximum health),
Holy Beam (36, a channelled beam like Lightning Beam) and Divine Shield (37, an absorb). Renew
and Divine Shield are friendly abilities: with another non-hostile living player selected
within 30 m and line of sight they land on that player (out of range or sight is refused),
otherwise on the caster. Layouts are unchanged. Commands stay v14 (class 5 is now a valid
`ChooseClass`). Snapshot v35 / schema 35 payloads fail closed; `player-snapshot-v35.hex`
remains as rejection evidence.

## The Druid: snapshot v37 / core schema 37 (#304)

Class code 6 is the Druid; player appearance codes 13 and 14 follow from `1 + class × 2 + sex`.
Its resource is mana with the Arcanist's rules. Projectile kind 6 is a nature missile, which
flies and homes like the magic missile. Ability catalog revision 13 adds Wrath (38, a 2 s cast
nature missile), Entangling Roots (39, a new single-target root at 30 m: 6 s, and damage breaks
it after its first second, like a Frost Nova root), Rejuvenation (40, a friendly heal over time
like Renew) and Barkskin (41, a self absorb). Layouts are unchanged; the root reuses aura kind 4.
Commands stay v14 (class 6 is now a valid `ChooseClass`). Snapshot v36 / schema 36 payloads fail
closed; `player-snapshot-v36.hex` remains as rejection evidence.

## 60 Hz (#379)

The zone simulates at `TICK_HZ` = 60 (16⅔ ms per tick), physics, AI, movement and replication
alike: every tick still publishes one projection per player. Layouts are unchanged; what the
fields mean in time changes, so the protocol ID is rerolled once and nothing is shimmed:

- tick-valued fields (casts, cooldowns, auras, swing timers, breath, recovery and window
  ticks, corpse and respawn deadlines, the zone clock, `reconnect_grace_ticks`) count 60 Hz
  ticks, twice their former values for the same durations;
- velocities (`i8` units per tick in projections, exact `f32` in canonical snapshots) are per
  60 Hz tick, half their former values for the same speeds; forced-move velocities in canonical
  snapshots are in subunits (1/256 unit) per tick;
- content gravity is in subunits per tick², so the Greyhaven content revision (its hash)
  changes.

Payloads, canonical checkpoints and recovery bundles of the former protocol ID are rejected: a
host restarted on old state fails closed and starts fresh (no migration).

## The Rogue's thrown weapons (#290)

Projectile kinds 7, 8 and 9 are a throwing knife, a venom flask and a bomb. The ability catalog
adds Throwing Knife (42: a knife that tracks a selected target like an arrow, or flies along the
facing without one), Venom Flask (43: lobbed along the facing, it shatters on the first thing it
meets and puts a damage over time on every hostile unit within 3 m the point can see; effect
fields code 22) and Blasting Bomb (44: lobbed along the facing, it bounces off surfaces, rolls
to rest and bursts like Fire Blast when it touches a unit or 2.5 s after the throw). A flask or
bomb throw arcs onto the nearest hostile straight ahead within 15 m.

The player projection's projectile flag byte becomes a state: 0 flying, 1 stuck, 2 bursting (a
flask or bomb showing its burst for 0.3 s where it happened). Canonical snapshots add flight 4,
burst (remaining ticks `u16`). The protocol ID is rerolled; former payloads and checkpoints fail
closed.

### The Smoke Bomb (#949)

Projectile kind 10 is a smoke bomb: Smoke Bomb (61, effect fields code 34: radius, duration) is
lobbed like the venom flask and shatters on the first thing it meets. Its burst (projection state
2) shows for as long as its cloud stands, 4 s, instead of 0.3 s; clients draw the cloud from it.
The cloud itself is canonical only: the canonical snapshot ends, after the lying lures, with the
standing clouds, a count (`u8`, at most 16), then per cloud oldest first its caster (`u32`),
centre (three `i32`), radius (`i32`), end tick (`u64`) and the creatures the caster has damaged
since, which see through it (count `u8`, at most 16, then each creature ID `u32` ascending). A
projected creature's `targets viewer` flag follows the leader it can see, so a creature the
cloud hides its thrower from no longer shows as targeting that player. The protocol ID derives
anew from the re-recorded layout and fixtures.
## Summoned minions (#295)

A Necromancer's skeletons are units of entity kind 4 (minion): projected like other units, with
the summoning ability ID (45, Raise Skeleton) as appearance, their health, level and facing; only
`in_combat` of the flags is ever set (players never attack minions, minions fight creatures
only). Creatures may name a minion as their target or threat leader, and events may name minions
(`Died` for a crumbled skeleton, `Miss`/`DamageTaken` for blows it takes, reported to its
summoner). Error code 33, `no minions`, refuses an order without any minion.

`CommandMinions` (tag 26, 11 bytes) orders all of the sender's minions at once: order code 1
follow, 2 attack, 3 defend, 4 retreat, then 8 bytes: an attack's target entity reference followed
by three zero bytes, a defended point's `x` and `z` (`i32` units each), or zeros for follow and
retreat; any other padding is malformed. It queues as pending intent code 22 with the same 9-byte
order. Canonical snapshots append, after the destructible pieces and before the reward history,
the next minion ID (`u32`), a count (`u16`, at most `MAX_MINIONS`) and per minion in ID order: ID
and summoner (`u32` each), summoning ability and level (`u8` each), health (`u32`), facing (`u16`),
order (9 bytes), fight target (entity reference), swing timer and remaining ticks (`u16` each) and
the exact body position and velocity (`f32` × 3 each). Ability catalog revision changes with
Raise Skeleton (45; effect fields code 23, a summon), so content revisions (hashes) change. The protocol ID
is rerolled; former payloads and checkpoints fail closed.

## Pet companion (#296)

A Druid's wolf companion is a minion whose appearance is Call Companion (46; effect fields code 24,
a companion, without a duration), so content revisions (hashes) change. Each owner keeps one; it is
not timed (its canonical remaining ticks are always zero), outlives its owner's death and obeys the
same `CommandMinions` orders. Layouts are unchanged.

## Corpse payoffs (#935)

A creature that dies under a Necromancer's Corruption gives that Necromancer a corpse mark: an
aura of Raise Dead (54) with the new aura kind 8 (corpse mark, amount 0, 10 s) whose caster is the
corpse. Raise Dead (54; effect fields code 29, a summon of at most one helper) and Corpse Burst
(55; effect fields code 30, damage, per level and radius) spend it; their `AbilityUsed` names the
corpse as target, and spending reports `AuraRemoved` for every mark naming it. A Raise Dead helper
is a minion with appearance 54. Recovery accepts a corpse mark only on a living player who learned
Raise Dead, cast by a creature that lies as a corpse. Catalog and content revisions change; the
protocol ID is rerolled for the new aura kind, and former payloads and checkpoints fail closed.

## Observed commands and late combo inputs (#415)

An online client may wrap a timing-sensitive command (the browser and native clients wrap
`UseAbility` and `DirectedStrike`) as `Observed` (tag 27): `[protocol, tag = 27, observed: u64,
inner tag, inner fields]`, the inner command without its protocol byte. `observed` is the newest
completed zone tick whose projection the client had received; an observed command cannot wrap
another. The zone fails closed on an observation ahead of its current tick or older than the
player's previous one, like a stale sequence. The command's pending intent is **late** by the ticks
the zone completed between the observation and its arrival, at most `LATE_INPUT_GRACE_MS` (150 ms,
9 ticks). An action-graph edge whose window closed no more than that many ticks before the intent
resolves is still open for it; a precision window counts only on arrival, never through lateness;
nothing is backdated, every other rule reads the arrival state, and a plain command is never late.
The slash → Shield Bash opening is therefore kept canonically for the grace after its window
closes, invisible to projections and inspection except to a late enough input.

Canonical player records gain a lateness byte before each pending intent and the player's last
observation (`u64`) after the dropped-intent flag. Layouts change, so the protocol ID changed.

## Sheets sent until acknowledged (#544)

The parts of a player projection that rarely change travel as nine sheets: the bag sheet (inventory revision, bag, equipment and stat totals), the quest sheet, the loot sheet, the ability sheet (the viewer's cooldowns and auras and its target's auras), the party sheet ([Parties](#parties-404)), the depths loot sheet ([Private depths instances](#private-depths-instances-404-part-2)), the world sheet (doors, the pieces that are not intact and the night raid signal), the waystone sheet (#882) and the looks sheet ([Durable cosmetic appearance](#durable-cosmetic-appearance-1371)). Core projects all four every tick. A sheet's revision is the FNV-1a hash of its encoded bytes (0 is reserved for "none held"), so equal contents share a revision on any host and a change back to earlier contents needs no counter. The ability sheet's timers travel as the low 16 bits of the tick they end, so the sheet stays unchanged while they run down; the receiver keeps them running from the tick the sheet arrived and drops the ones that ended.

Every online command is `Acknowledged` (tag 31): it carries the revisions of the sheets the client holds, and the zone host records them when the command applies (only an applied command counts, so replay rebuilds the same acknowledgements). A projection carries a sheet only while its revision differs from the acknowledged one; nothing is sent while the sheets are unchanged, and a lost sheet is sent again until a command acknowledges it. The movement heartbeat (every 50 ms) acknowledges new sheets of an idle client. A sheet that does not fit beside a tick's events, chat, world sections, viewer and target waits for a later tick; entities take what is left. The bag, loot, ability and depths loot sheets at their largest fit a tick without events or chat together; the party sheet fits such a tick on its own, and the quest, world and waystone sheets are bounded by the budget alone (#862, #882): each fits such a tick on its own, and content whose fullest such sheet would not fails to encode. A client that never acknowledges (a local WASM host's browser page, the headless tests) receives every sheet in every projection.

Clients decode with `SnapshotDecoder` (the browser through `mmorpg-wasm`'s `ProjectionStore`, which also keeps the decoded projections for the unit presenter, #1009), one per session and zone: it keeps the newest copy of each sheet and completes every decoded projection from them. `decode_snapshot` decodes one projection without held sheets. A held sheet that no longer applies (a corpse sheet of a creature no longer selected, target auras of another target, auras of a dead viewer) is not shown until its successor arrives. The page receives a slim view of each decoded projection, its units packed into one `Int32Array` (#1084, [Browser page frame](PRESENTATION_WORKLOADS.md#browser-page-frame-1084)); the wire format is unchanged.


## Held ability inputs (#414)

`ReleaseAbility` (tag 28) reports that the held key which sent `UseAbility` for `ability` went up
(`retired` 0) or that `input-bindings` retired the hold (`retired` 1: focus loss, a menu, a profile
or screen change), which must never act. The browser sends it for every ability-slot release; it
is held state like `Move` and queues no intent. Only an experimental action graph with
hold-to-charge or chord triggers tracks presses and releases, in the ticks they arrived (nothing is
backdated); the production graph ignores it. The tracked holds are zone setup like a running
authored action, not canonical state, so the canonical layout is unchanged. A release may be sent
plain; lateness matters only to the edge and follow-up windows its press answers. The command
layout changed, so the protocol ID changed.

## Free-aim combat (#517)

Auto-attack is gone. `Swing` (tag 4, `facing: u16`) replaces `StartAttack` and `StopAttack`; tag 5
is unknown. The zone turns the player to the facing and begins a movement-state strike (#885,
below), whose contact hits every attackable living unit within 250 units (XZ centre distance) and 50° either side of the
facing, with a hit roll each; another player needs line of sight, as melee always did. A swing
that covers nobody whiffs: `AttackPerformed` (event 16) then names no target (kind 0) and reaches
the swinger and its observers. A press during the previous strike's interval (hasted), a stun or a
landing waits as the player's one queued swing. Offensive abilities ignore the selection and fire where the
player faces (see `UseAbility` above); heals and buffs still land on the selected friendly player or
the caster, and minion orders still name their target.

The projection's self flags drop the auto-attacking bit (bit 2 is reserved). Canonical player
records replace the auto-attacking flag with the queued-swing flag, drop the out-of-range error
cooldown (`u16`), and pending intent code 2 becomes the swing with its facing (3 bytes); code 3 is
unused. Layouts change, so the protocol ID changed.

## Night raid (#530)

After the pieces, the player projection carries the night raid's signal (Atlas 5.1.53) for a viewer within 150 m of the raid target (`signals.radius_m` in `content/greyhaven/incidents/raid.json`). The section starts with a code byte (`u8`): 0 when there is no signal, otherwise one more than the assault phase (1–3, or 0 once the raid resolved while the barn still recovers). The barn's integrity in percent (`u8`, at most 100) follows only when the code is nonzero. The fixed part grows to 118 bytes. Clients take the minimap's approximate disturbance circle from content (`RaidSite::area`, `raidArea` in the WASM export), not from the wire. `MAX_DOORS` drops from 10 to 9, so the viewer and its target still fit beside every other full section: `118 + 120 + 26 + 154 + 16 × 14 + 4 × 86 + 9 × 2 + 6 × 3 + 1 + 2 × 27 = 1,077`. Each canonical creature record ends with its raid membership: presence (`u8`), then incident (`u32`), leg (`u8`: 0 assault, 1 retreat, 2 camp), waypoint (`u8`), anchor (`2 × i32`) and the leg's start tick (`u64`). After the minions, the canonical zone record carries the raid state. That is the incident count (`u32`) and the barn's lost integrity (`u32`). Next comes the running incident: presence, ID (`u32`), phase (`u8`), phase start (`u64`), one participation snapshot per committed phase (count `u8`, each `u8`) and the participants (count `u8`, each `u32`). Last comes the most recent resolution: presence, incident (`u32`), tick (`u64`) and outcome (`u8`: 0 defended, 1 lost). Content binds the target with `ZoneContent::with_raid` (fingerprint `mmorpg.zone-content/raid-v1`). Layouts change, so the protocol ID changed.

## Night raid aftermath (#531)

A lost raid leaves the site's authored aid tasks open (Atlas 5.1.50–5.1.51): Greyhaven authors five, three breaches in the barn and the east and south gate guards, who lie injured west of Millbrook's farmhouse (projected there at 30 % health) until their task closes. The raid signal's code byte now carries the phase plus one in bits 0–2 and the open tasks in bits 3–7 (one bit per task in content order). A code with an empty phase field but task bits set is malformed. The tasks close on their own in content order as the barn regains equal shares of its integrity, the last when it is whole. `RaidAid` (tag 32) asks to close task `task`: a living player within 3 m of its spot closes an open one, and the barn regains 360 integrity points; an unknown or closed task is refused with `invalid target`, a far one with `out of range`, and the dead and corridor rules match looting. The cooldown still runs from the resolution tick. A character that has threat on one of the incident's raiders, or whose aid is accepted, earns 120 XP and 15 copper once per incident (Atlas 5.1.52), recorded in the zone and as the durable reward key `RaidParticipation` (tag 7: incident `u32`; grant ID `character/…/zone/…/raid/{incident}/participation`). After the last resolution the canonical raid state carries the open tasks (`u8`) and the players rewarded for the current incident (count `u16`, each `u32`, ascending). Pending intent 24 is `RaidAid` with its task (`u8`). Layouts change, so the protocol ID changed.

## Night raid forewarning and preparation (#532)

From 19:00 until the 22:00 check, on every raid night and on one of two other nights (a false alarm), the scouts' tracks lie on the Rim Trail while the barn is eligible (Atlas 5.1.61). Viewers within 150 m then get a raid signal whose code byte's low three bits are 5 (no phase); its high five bits carry the readiness (bits 3–6: bit 3 the warned guards, then one per brace) and whether this viewer read the tracks (bit 7). No integrity byte follows: the barn is whole. During an assault (low bits 2–4) the high bits carry the incident's readiness instead of aid tasks, which only exist after it. `RaidPrepare` (tag 33) takes one step on a forewarned evening, each once: read the tracks within 3 m (step 0), report them to the lookout, the east gate guard, within 5 m once read (step 1), then brace barn wall `k` within 3 m (step `2 + k`, Greyhaven authors two). Out of order, repeated or outside the evening is `invalid target`; too far is `out of range`; the dead and corridor rules match `RaidAid`. Nothing earns XP or money, and nothing cancels or postpones the check (5.1.62). Each accepted step takes 10 % off every raider's hit on the barn: a fully prepared barn falls about 18 s later to an unopposed raid, but it still falls (5.1.59). The readiness retires when its incident resolves and expires at the check when none commits (5.1.69). Event kind 22 is a raid notice (flags: 0 tracks, 1 warned, 2 braced, 3 held, 4 fell; no source, target or amount): the actor gets 0–2, players within 150 m of the barn get 3 or 4 when a prepared incident resolves (5.1.60). After the rewarded players the canonical raid state carries the players who read the tracks (count `u16`, each `u32`, ascending) and the readiness (`u8`). Pending intent 25 is `RaidPrepare` with its step (`u8`). Content binds the tracks, the lookout and the brace spots into the raid fingerprint. Layouts change, so the protocol ID changed.

## Private homes (#158)

Marshal Elden Greywatch's house (door 2) is a private home (Atlas 5.1.48). Error codes 38 private home, 39 no answer and 40 not at night refuse its door and his night offers. After the raid state, the canonical zone record carries the residents a night knock woke: a count (`u8`), then per wake in NPC-ID order the NPC (`u32`), the knock tick and the tick of the last quest request addressed to it (`u64` each). A woken resident's placement is a pure function of those ticks and the zone tick, like every routine. Layouts change, so the protocol ID changed.

## Redirect notice (#145)

Once a source zone retired a departed character (seam crossing or waystone travel to another logical zone, [ADR 0007](adr/0007-seam-corridors-and-character-transfer.md)), the departed session receives a redirect notice in place of its player projection: the common prefix with scope 3 (the source zone and tick), then the destination zone (`u32`), the transfer ID (`u64`, nonzero), the cutover command sequence (`u32`: the destination applies only later sequences) and the destination's session route (length `u8`, 1–255, then UTF-8). The client reconnects to the route and claims its character there; a client of a routed fleet takes the destination's route from the route service instead, once it names the destination ([ADR 0018](adr/0018-authorized-global-zone-routing.md)). The notice's layout is unchanged. Before the cutover the session keeps its last projection from the freeze. `mmorpg_protocol::is_redirect_notice` tells the two apart. A new scope changes the projection layout, so the protocol ID changed.

A durable host that hands characters over (the trusted-LAN handoff host, `MMORPG_HANDOFF_DATABASE_URL`, or a production host with `MMORPG_TRANSFER_LINK`, #1139) adds private host inputs, never client commands: `[1, 5, transfer…]` makes the claiming session the arriving character, `[1, 6, transfer ID u64]` freezes the session's departing player, `[1, 7, transfer ID u64]` puts a frozen player back and `[1, 8]` declines a departure.

## Private depths instances (#404, part 2)

The Redbrand Depths run on the trusted-LAN handoff host ([ADR 0009](adr/0009-private-depths-instances.md)). Private host inputs, never client commands: `[1, 10, run start]` binds a run to a depths slot, its run ID (`u64`), roster (`u8` count, then per character a `u8` length and its ID bytes) and cleared chamber mask (`u8`) and checkpoint flag (`u8`); `[1, 11, zone u32, x, y, z i32, facing u16]` queues the session's player's fenced departure toward that location; `[1, 12, code u16]` refuses the session's player at the threshold with that error code (41 locked, 42 closed), which reaches the player as an ordinary `Error` event the next tick, and holds it back until it leaves the strip. Canonical snapshots append after the raid state an optional depths run (present flag, then run ID, roster as above, cleared mask, checkpoint flag and an optional wipe tick). Pending intent code 26 is a queued notice (the wire error code, `u16`). Command and projection layouts are unchanged; the protocol ID is new. A depths zone's `ZoneContent` binds its encounter table and a public zone its threshold, each part of the content's identity (fingerprint layer `mmorpg.zone-content/depths-v1`); Greyhaven's revision changes with its threshold binding.


**Captain Thorn and his loot (#404 part 3, [ADR 0010](adr/0010-boss-outcome-and-shared-loot.md)).** `RollDepthsDrop` (tag 34) answers one drop's open window with need (0), greed (1) or pass (2); `ClaimDepthsDrop` (tag 35) takes a held drop. Both name the run (`u64`) and drop index, so a stale or foreign run fails closed as `invalid loot`; a repeated or late answer is refused (`invalid loot`), a character outside the kill's eligible set gets `not loot owner`, a Need on an unequippable item `not equippable`, a claim with a full bag `inventory full`. A settled roll never changes. Pending intents 27 (`RollDepthsDrop`) and 28 (`ClaimDepthsDrop`) mirror the commands. Error code 44 (notice) says the boss chamber is ready.

The depths loot sheet is the sixth sheet (bit 5): `present u8 · run u64 · count u8 · drops`, each drop `drop u8 · item u16 · state u8 (0 rolling, 1 held, 2 awarded) · answer u8 (0 need, 1 greed, 2 pass, 3 none) · may need u8 · claimable u8 · won u8 · need u8 · pending u8 · roll u8 · deadline tick u64`; absent for a character not eligible for the kill. Canonical snapshots carry, after each player's waystones, an optional durable character (`present u8`, length `u8`, ID bytes) and its depths record (`thorn defeated u8 · receipt run u64 · credited u8 · drops u8`); the run gains the boss progress (announced, attempt, outcome) after the wipe tick, the host input `[1, 13, run u64, version u32]` confirms the run directory holds an outcome, and the character record gains the same depths record (`CHARACTER_RECORD_SCHEMA_VERSION` changed). The boss outcome (`version, confirmed, roll seed, eligible, credited, drops`) is stored as opaque bytes in the run directory, and a `RunStart` carries it when a host rebinds a completed run. Layouts change, so the protocol ID changed.
## Parties (#404)

The party directory ([ADR 0008](adr/0008-party-directory.md)) owns membership; a zone holds only each player's view, set by the trusted host input `[1, 9, view]` (never a client command), in order with commands so replay reproduces it. A view at or below the revision held changes nothing.

**Party sheet** (the fifth sheet, [sheet ordering](#sheets-sent-until-acknowledged-544), revision echoed like the others): `revision u64 · flags u8 (1 roster, 2 invite) · [party u64 · version u32 · member count u8 · members] · [invite ID u64 · from name]`, a member being `name length u8 · name · player u32 · flags u8 (1 online, 2 in this zone: player is valid)`. Names are 1–48 UTF-8 bytes without control characters. Members are in join order, so the first leads. Canonical snapshots carry each player's view (`u16` count, then player ID and view) after the raid state, and each creature carries its corpse's sharing party (`u8` count, then `u32` player IDs ascending), both validated on recovery.

**Reliable control:** party requests use the same control channel as character claims, payload first byte `2` (character control uses `1`). A connection first announces its roster name:

| Request | Layout |
| --- | --- |
| Hello | `[2, 1, name length, name]` |
| InvitePlayer | `[2, 2, player: u32]` (a selected player) |
| InviteName | `[2, 3, name length, name]` (`/invite`; `Player <n>` or `#<n>` also name a player in this zone) |
| Accept / Decline | `[2, 4 or 5, invite: u64]` |
| Leave | `[2, 6]` |
| Kick | `[2, 7, roster index: u8, roster version: u32]` |

The reply is `[2, 0]` when accepted or `[2, code]` naming the refusal (1 not found, 2 ambiguous name, 3 already in a party, 4 self invite, 5 invitee busy, 6 not leader, 7 party full, 8 invite gone, 9 not in a party, 10 party changed, 11 unavailable); the directory is unchanged by a refusal. The browser reaches these through `mmorpg-wasm` (`encodePartyRequest`, `partyReplyError`, `parsePartyChat`). A host's party service also answers on hosts without durable characters; `mmorpg-wasm`'s local host has none, so the browser shows a local note there.

Physique V1 (#633, Atlas 5.1.i633): canonical player snapshots carry, after the depths record, the player's physique, `count u8 · count × value u16` (eleven values in canonical order `frame, muscularity, bodyFat, shoulderWidth, height, bustFullness, waistWidth, hipWidth, gluteFullness, jawWidth, jawProjection`, each `0..=10000` for `[0, 1]`, 5000 neutral). The durable character record appends the same field after the facing (`CHARACTER_RECORD_SCHEMA_VERSION` changed); a record of the previous schema identity (`0x6671`) still decodes, with every slider neutral, and a shorter list leaves the missing sliders neutral. The canonical layout changed, so the protocol ID changed. Commands and player projections carry no physique; clients never send stat modifiers.

Cosmetic-only appearance (#1370, Atlas 5.1.i1370): the physique field and its eleven-value layout are unchanged, so neither the record schema nor the protocol ID changes. Physique has no gameplay effect; only `bustFullness`, `gluteFullness`, `jawWidth` and `jawProjection` are still choices. Retired values still decode and round-trip in records and canonical snapshots; a zone resets them to neutral when it admits or customizes a character, and caps a record's health saved above the fixed maximum (up to the retired +2 %) at that maximum, never raising it.

Turned-in quests without a cap (#862): the quest sheet, the canonical quest log and the durable character record carry the turned-in quests as `count u8 · count × quest u8` in ascending ID order instead of the `u32` mask, so content may define any quest ID `1..=255`; the quest sheet's marker count is no longer capped at sixteen NPCs, only by the quest sheet's packet budget (see [Sheets](#sheets-sent-until-acknowledged-544)). `CHARACTER_RECORD_SCHEMA_VERSION` changed; records of the previous identity (`0x9d41`) and the pre-physique one (`0x6671`) still decode, their mask migrated to the set, and are written again in the current schema. The protocol ID changed; commands are unchanged.

Content IDs and counts without fixed caps (#882, Atlas 5.9.i882): every content ID is a `u32` on the wire, in canonical snapshots and in the durable character record: quests, items, abilities, creature templates (entity appearances become `u32`, a player's weapon mode in the top bit), NPCs in quest markers, doors, seats, traps, platforms, pieces and structure sites, areas, waystones, vendor offers and raid aid tasks and brace spots. Commands grow with them (use ability 11 bytes, release ability 7, directed strike 10, trades 12, accept quest 10, complete quest 11, abandon quest, sit, repair, waystone and raid aid 6, use door 7, raid preparation 7 with a kind byte and a `u32` brace spot). Event records carry a `u32` flags slot and grow to 17 bytes; cast records grow to 9 bytes and entity records to 29, so `MAX_WIRE_ENTITIES` drops from 35 to 33. The content-count caps are gone: doors, seats, platforms, vendor offers, routine waypoints, areas, structure sites and pieces, traps, water volumes and handoff corridors grow with content, and an action graph may author up to 128 actions. Doors and the pieces that are not intact leave the per-tick sections for the world sheet, beside the night raid signal, and the unlocked waystones leave the viewer's flag byte for the waystone sheet; both are bounded by the packet budget alone, like the quest sheet, and the party sheet now waits for a tick with room for it alone. The progress bitmasks become ordered sets: the unlocked waystones (`count u16 · count × u32`), a depths run's cleared chambers and the raid's open aid tasks and braced spots (`u32` sets in canonical snapshots and the depths run start), the raid's warning a flag of its own. `CHARACTER_RECORD_SCHEMA_VERSION` changed; records of the previous identity (`0x20ba`, with `u16` item IDs, one-byte quest and ability IDs and a `u32` waystone mask) and the older ones still decode, migrated, and are written again in the current schema. Reward receipts are version 2 with `u32` quest and item IDs; version 1 receipts still decode. The protocol ID changed.

Sixteen-bit sheet masks (#897): the projection's sheet mask grows to a `u16` (the fixed part from 111 to 112 bytes; `MAX_WIRE_ENTITIES` stays 33), and the acknowledgement carries a `u16` held mask and a nonzero `u32` revision only for each sheet the client holds, instead of one `u32` per sheet. Unknown mask bits and a held revision of 0 fail closed. A sheet beyond the eighth takes the next bit of both masks, so adding one changes no layout around it. The protocol ID changed.

Timed swings and clashes (#679, Atlas 5.2.i679): content built `with_timed_combat` (fingerprint `mmorpg.zone-content/timed-combat-v1`, binding the startup and active milliseconds, the three clash switches and the arrow and Firebolt clash radii) runs a `DirectedStrike` command as the **begin** of a timed swing; the command layout is unchanged. Canonical player combat carries, after the combo opening, the running swing: presence (`u8`), then ability (`u8`, a directed-mode ability), facing (`u16`), side and height codes, elapsed ticks (`u16`), startup and active ticks (`u16` each, as the content gives them, at most 63, active at least 1, elapsed below their sum) and the struck flag (`u8`); restoring one into content without the same timed rules, or onto a dead player, fails closed. Event kind 24 (swing began) carries the ability as flags, the swinger as source, no target, and in `amount` the side code (bits 0–1), height code (2–3), startup ticks (4–9) and active ticks (10–15, at least 1); kind 25 (clashed) carries the meeting as flags (0 swings, 1 projectiles, 2 parry), the two owners as source and target and a zero amount. Observers within interest see both, like a strike sweep. Layouts change, so the protocol ID changed.

Sweep presentation heading (#679): `SwingBegan` also carries the `u16` heading frozen by `begin_swing`. Its five-byte target slot is now `[0, 0, 0, facing: u16 big-endian]`, with the three-byte prefix required to be zero; it is not an entity reference for this event. Both canonical and player-visible snapshots use this encoding, still 14 bytes per event. A later movement command may change the entity record's facing but cannot rotate the accepted sweep's presentation. The protocol ID changes and all active protocol fixtures are re-recorded; commands and section sizes stay unchanged.

Capped hit rewind (#680, Atlas 5.9.i680): content built `with_hit_rewind` (needs timed combat; fingerprint `mmorpg.zone-content/hit-rewind-v1`, binding the cap in milliseconds, at most 200) rewinds timed swings' hits on bodies; the command layout is unchanged, and the rewind comes from the zone's own measurement of an observed command's lateness (#415) plus the clients' 2-tick interpolation (#1058), never from a client-named time. The canonical running swing appends its rewind in ticks (`u16`, at most the content's cap, 0 without one). The canonical snapshot appends, after the reward history, the position history: a frame count (`u8`, at most the cap in ticks), then per frame its completed tick (`u64`, increasing, within the cap of the snapshot tick) and a body count (`u16`), then per body its entity reference (players and living creatures, in reference order) and `i32` centre in units. Zones without the option carry no frames; restoring frames or a rewound swing into content without the option fails closed. Layouts change, so the protocol ID changed.

Movement-state strikes (#885, Atlas 5.2.i885): `Swing` now begins one strike of the weapon family's row (`sim_combat::melee::FamilyMelee`): standing, the chain's first, second or finisher; running forward, the running strike with its lunge; airborne, the jumping strike that lands on touchdown. Its damage, reach, arc and height band resolve on the strike's contact tick, not the press. Canonical player records carry the strike state after the timed swing: chain `u8` (0–2), chain window `u16`, then a pending strike as family code plus one (`u8`, 0 none), variant code (`u8`), contact countdown (`u16`; a jumping strike counts down its longest flight, 90 ticks) and the Warden's stance code at its start (`u8`, 0 none); an absent strike is five zero bytes. Canonical ability state adds the running global cooldown's length (`u16`) after the ticks left, and the viewer section packs the length and the ticks left into the existing two bytes (each at most the full global cooldown), so the projection keeps its size. Event kind 26 (strike began) is new. Item catalog entries gain their weapon family (the content revision follows), and item 23, the Militia Spear, joins the catalog and both traders' stock. The protocol ID changes and all fixtures are re-recorded; commands are unchanged.

Creature attacks with a wind-up (#889, Atlas 5.2.i889): the wildlife families (wolf, boar, vermin, bear, spider, lurker) begin an attack before it lands. Event kind 27 (creature attack began) carries the creature as source, no target, the attack code in the flags (0 quick `Attack_A`, 1 heavy `Attack_B`) and the ticks until its bite in the amount (never 0). Each canonical creature record carries its pending bite after the swing timer: `0` (`u8`) for none, else one more than the attack code, the unit it began on (entity reference) and the contact countdown (`u16`). Creature families gain bear (9), spider (10) and lurker (11) in the content fingerprint; templates 18–20 and their spawns join Greyhaven, so its revision follows. The protocol ID changes and all fixtures are re-recorded; commands and projections keep their layout.

Strike timing rewards (#928, Atlas 5.2.i928): event kind 28 (strike rewarded) goes to the striker alone, with the player as source, no target, the reward code in the flags (0 landing strike, 1 follow-up) and its ticks in the amount (the halved landing recovery, or the follow-up window). The canonical strike state gains the follow-up window (`u16`) after the chain window, and a pending strike ends with its ticks on the ground since touchdown (`u8`); an absent strike is six zero bytes. The protocol ID changes and all fixtures are re-recorded; commands and projections keep their layout.

Flanks (#949, Atlas 5.2.i949): event kind 29 (flanked) goes to the striker alone, with the player as source, the struck creature as target, and zero flags and amount. The canonical layout is unchanged; the new event kind changed the protocol ID.

Flank wariness (#949, Atlas 5.2.i949-2): each canonical creature record carries its wary ticks (`u16`) right after its combat timer: how long it still guards its flank after one was struck, at most 180 (3 s), zero once dead. Projections and commands keep their layout; the protocol ID changes and the fixtures are re-recorded.

Cleaving swings (#909, Atlas 5.2.i909): a timed swing strikes every eligible unit its slices cover, each once and at most three (`SWING_HITS`) per swing, each hit with its own strike-sweep event. The canonical running swing's struck flag becomes the struck units: three optional [entity references](#entity-references), filled from the front, before the rewind. Restoring a swing with a gap among them fails closed. The canonical layout changes, so the protocol ID changed; commands and projections are unchanged.

Cleave follow-up (#910, Atlas 5.2.i910): a timed swing that damages two or more units also opens the action graph's `CleaveToSlash` edge, so one further Warden melee use in the Shield Bash combo's window may ignore the slash's global cooldown. Each canonical combo opening ends with the units its slash damaged (`u8`, 1 to 3; 0 when absent), and the viewer's combo phase gains codes 3 (cleave impact) and 4 (cleave open). The protocol ID changes and all fixtures are re-recorded; commands keep their layout.

Weapon mastery (#915, Atlas 5.2.i915): the canonical player and the character record carry the sword's mastery (`level u8 · progress u16`) after the discovered areas; the canonical player then carries its banked practice (`count u8` ≤ 4, then per foe `creature u32 · life u64 · points u8`, points 1–6). The viewer section gains the same `level u8 · progress u16` after the reckoning. Records of the previous schema (0x51ee) load untrained. The action graph gains the `SwordMastery` condition and the `LeapingSlash` edge (Landing → Warden melee); commands keep their layout. The protocol ID changes and all fixtures are re-recorded.

Divine Reckoning (#936, Atlas 5.2.i936): ability 56, the Cleric's level 3 reckoning (30 faith, 12 s cooldown, instant, 30 m), with effect fields `[31, percent, pool]` in the catalog identity (70 %, cap 200). Each player's canonical abilities carry, after the guard, its pools: `count u8` (at most 16) and per pool the creature (`u32`) and its stored harm (`u16`, 1 to the cap), in ascending creature order; only a living Cleric holds any. The projection's self section gains the `u16` harm stored against the viewer's target after the breath ticks (the fixed part from 112 to 114 bytes). A creature's hit adds the health it took to the pool of the Cleric it hit and of every in-combat Cleric within 30 m of the non-hostile player it hit; props, boulders and environmental damage add nothing. A pool ends when its creature dies or stops fighting, all end when the Cleric dies or leaves combat, and a cast consumes only its target's pool. A cast with nothing stored against the target is refused (`InvalidTarget`) before anything is paid.
World-activity experience (#916, Atlas 5.2.4.i916): canonical player snapshots carry, after the unlocked waystones, the player's discovered areas (`count u16 · count × area u32`, ascending), and the durable character record carries the same set after its physique. `CHARACTER_RECORD_SCHEMA_VERSION` changed; records of the previous identity (`0xb809`) and older still decode with nothing discovered and are written again in the current schema. Content built `with_discoveries` (fingerprint `mmorpg.zone-content/discoveries-v1`, binding the area IDs) pays a living player [`discovery_experience`](PROGRESSION.md#world-activities-916) the first time it stands in each listed area. Two personal reward keys join the receipts: `RaidDefence` (tag 8: incident `u32`; grant ID `character/…/zone/…/raid/{incident}/defence`) and `Discovery` (tag 9: area `u32`; `character/…/zone/…/discovery/{area}`). The player projection is unchanged. The protocol ID changed.

Discovery caches (#913): each canonical player carries the caches it opened after its discovered areas (count `u16`, each nonzero `u32`, ascending), and the character record ends with the same list after the discovered areas (schema `0x55e2`; records of schema `0x51ee` load with none opened). The durable reward key `Cache` is tag 10 (cache `u32`; grant ID `character/…/zone/…/cache/{cache}`). Layouts change, so the protocol ID changed.

Rare enemies' journal (#1388, Atlas 5.3.i1388): each canonical player ends with the rares it recorded (count `u16`, each nonzero `u32`, ascending), the character record ends with the same list after the mastery (schema `0x29d9`; records of schemas `0xf97c` and `0x8c0e` load with none recorded), and the viewer's waystone sheet carries them after the discovered areas. The durable reward key `Rare` is tag 12 (rare `u32`; grant ID `character/…/zone/…/rare/{rare}`). The canonical layout changed, so `PREVIOUS_LAYOUTS` reads protocol `9f142a`'s checkpoints (`fixtures/persistence/greyhaven-9f142a/`, recorded on that release) with no rare recorded, and `e205cd`'s as before.

Merchant cart (#992): an NPC record's posture code 7 is a merchant hauling its handcart; held up by robbers it is projected at 60 % health, robbed it is hurt (code 6) at 35 % (both tuned in `content/greyhaven/incidents/cart.json`). The canonical raid state, the zone's one public incident state, ends with the players already rewarded for defending the day's cart (count `u16`, each `u32`, ascending), and the durable reward key `CartDefence` (tag 11: incident `u32`, the day's number from 1; grant ID `character/…/zone/…/cart/{incident}/defence`) keeps that 120 XP and 15 copper once per incident and character. Content binds the journey (merchant, hour, path, robbery site, trade time and robbers) into its fingerprint. Layouts change, so the protocol ID changed.

Record codecs and the player weapon byte (#1088): each fixed-width record (entity, cast, event, entity reference, projectile, debris, summoned obstacle, fired trap) is declared once with `record!` in `mmorpg-protocol`, which sums its size constant from the field widths, and its game type's `Codec` implementation encodes and decodes it side by side; the canonical player and creature records are `Codec` implementations too. Every field read still goes through `wire::take`, so `layout.txt` keeps tracing the decoders. A player's melee weapon family leaves the appearance word (bits 19–22 are free) for its own byte at the end of the entity record, which grows from 29 to 30 bytes, so `MAX_WIRE_ENTITIES` drops from 33 to 32. Any other unit's weapon byte is 0. A swing-began event's heading (#679) now reads as an absent target reference whose ID is below 2^16, with the same bytes as before. Canonical snapshots and commands keep their layout. The protocol ID changed.

## Durable cosmetic appearance (#1371)

A character's look is one bounded descriptor (`mmorpg_core::Appearance`, Atlas 5.1.i1371): the eleven physique values of 5.1.i1370, then the hairstyle, the hair colour and one option per face feature, each a stable code with 0 the default (hair: 0 parted, 1 buzzed, 2 long, 3 bald; colour: 0 brown, 1 black, 2 blond; face, eyes, nose and mouth: 0 the base option and 1–2 the bundles' alternatives in `FaceFeature::options` order). It is written the same way in the durable character record, the canonical player and the command: the physique (count `u8` and `u16` values), then hair `u8`, colour `u8`, face count `u8` (at most 4; missing features stay at their default) and one option code `u8` per feature. An unknown code or too many features fail closed.

- **Record:** the look follows the physique; the record schema is `0x8c0e`. Records of the previous schema `0x1f36` load with the default look, their physique and everything else kept, and are written again in the current schema. The browser migrates its old appearance save into such a record once (see [character creation](CHARACTER_CREATION.md)).
- **Canonical snapshot:** each player ends with the same appearance encoding, so handoff, reconnect and recovery restore it.
- **Command:** `CustomizeAppearance` (tag 46: version, tag, the appearance) replaces the sender's own look on arrival, retired physique values held neutral; it has no pending intent and no gameplay effect. A session commands only its own player, so the edit is always the owner's; the host persists it with the record under the existing fenced character lease. Codes only: no meshes, paths, payloads or modifiers.
- **Projection:** the looks sheet (sheet bit 8) lists the public looks of the projected classed players ([layout](#player-visible-scope)); it travels like the other sheets, only while its revision differs from the one the client acknowledged, so a look costs bytes when it changes or a player comes into view, not every tick. The morphs travel to a byte; the record keeps them exact. The work contract's `project-one-viewer` operation counts `looks_listed`.

The layout change re-recorded `fixtures/protocol/layout.txt` and the byte fixtures, so the protocol ID changed (ADR 0012). Checkpoints and journals written under the previous protocol ID are not served by this build; durable character records are read. A stopped world's checkpoint of the previous ID (`365e56`) is converted by the upgrade step (#1357, [ADR 0015](adr/0015-persistent-world-upgrades.md)): a player saved before it carries its physique and the default look.

### Hairstyles, facial hair and colours (#1373)

New option codes append, so every saved code keeps its meaning (Atlas 5.1.i1373). Hairstyle codes 4–15: 4 buns, 5 receding, 6 swept, 7 balding, 8 tied, 9 short coils, 10 rounded afro, 11 cornrows, 12 box braids, 13 tied box braids, 14 loose curls, 15 curly bun. Hair colour code 3 grey. The look gains two fields after the face list: the facial hair `u8` (0 clean-shaven, 1 stubble, 2 short beard, 3 full beard, 4 long beard, 5 goatee, 6 moustache, 7 walrus moustache) and the facial hair colour `u8` (0 follows the hair, else a hair colour code plus one), which the eyebrows, stubble and beard take. Which body draws which option is presentation's fit catalogue (`mmorpg_presentation::units::hair`); the protocol carries the choice only.

- **Record:** schema `0xf97c`. Records of the previous schema `0x8c0e` load clean-shaven with brows in the hair colour, their hair, colour, face, physique and progress kept.
- **Looks sheet:** still 11 bytes per look: player ID (`u32`), the hair byte (style code in the low five bits, colour code in the high three), the facial hair byte (option in the low nibble, its colour code in the high nibble), the face byte (face, eyes, nose and mouth option codes two bits each from the low bits) and the four morphs.
- The canonical player and `CustomizeAppearance` carry the extended look; layout and fixtures were re-recorded, so the protocol ID changed. A stopped world's checkpoint of the previous ID (`e205cd`) is converted by the upgrade step: `PREVIOUS_LAYOUTS` reads its players' looks clean-shaven with brows in the hair colour (fixture `fixtures/persistence/greyhaven-e205cd/`, recorded on that release); `365e56` stays readable too.

### Face detail, skin tone, iris and age (#1372)

The look appends, after the facial hair colour (Atlas 5.1.i1372): the skin tone `u8` (`0..=255` for `[0, 1]` of the bodies' tone stops; default 51, their light tone), the iris `u8` (0 brown, 1 dark brown, 2 hazel, 3 amber, 4 green, 5 blue, 6 grey), the age `u8` (0 adult, 1 young, 2 middle-aged, 3 old, 4 weathered), a control count `u8` and the face controls (`u8` each, 128 exactly neutral, in `mmorpg_core::FaceControl::ALL` order: face width, face length, cheekbones, cheek fullness, jaw angle, chin height, chin width, chin projection, brow height, brow ridge, brow tilt, brow thickness, eye size, eye spacing, eye tilt, eye depth, eyelids, nose bridge, nose width, nose length, nose tip, mouth width, upper lip, lower lip, mouth corners), then a mark count `u8` and the marks' strengths (`u8` each, 0 none: freckles, wrinkles, cheek, brow, lip and nose scars). A shorter list leaves the rest at their defaults; an unknown code or a longer list fails closed. Which body draws what is presentation's (`mmorpg_presentation::units::face`, from each body's published `humanoid-appearance`); the protocol carries the choice only.

- **Record:** schema `0x7a3c`. Records of the previous schema `0x29d9` (and `0xf97c`, `0x8c0e`, …) load with the default skin tone and face detail, everything else kept.
- **Looks sheet:** 12 bytes per look, the skin tone after the morphs. **Faces sheet** (bit 9): the face detail of the viewer and its nearest players (`mmorpg_core::MAX_FACE_DETAILS` = 16, in the entities' priority order) whose detail differs from the default, 36 bytes each after the player ID; the core gives the other looks the default detail, since 64 full looks do not fit one budgeted sheet. It travels beside the looks sheet, present (perhaps empty) whenever looks are, so a detail back at the default clears.
- The canonical player and `CustomizeAppearance` carry the extended look; layout and fixtures were re-recorded, so the protocol ID changed. A stopped world's checkpoint of the previous ID (`11bed9`) is converted by the upgrade step: `PREVIOUS_LAYOUTS` reads its players' looks with the default skin and face detail (fixture `fixtures/persistence/greyhaven-11bed9/`, recorded on that release); `9f142a`, `e205cd` and `365e56` stay readable too.

### Viewer combat bar (#1896)

Viewer flag bit 2 still marks Outpost training. Bit 3 now carries the four-slot combat bar
in place of the old trainer masks. It is clear in worlds using the earlier combat rules.

That same bit adds a pose count (u8) after the entity records, before projectiles.
Poses correspond to the first players in visible entity order, skipping other units.
Each has flags (bit 0 at rest, bit 1 sampled, bit 2 no pose sent), main and off-hand item IDs (u32 each,
zero for empty), then a sword sample index (u16) with the lean after the aim (i16, sixteenths
of a degree), or nothing for a fighter standing at rest (bits 0 and 2), or the 25 channels of
`sim_fight::figure` (i16 at 16 units per channel unit). The host reserves the
viewer and target records before fitting poses. Distant players can have no pose
in a crowded datagram. The server alone resolves hits at full precision.
The player poses are followed by a count (u8) of foe poses, in increasing
visible entity index order. Each carries that index, the sorted foe kind (u8 each),
the centre-to-feet offset (u16), and flags for alive, wolf and optional data
(bits 0–2). Bit 3 marks an authored wolf sample or a humanoid bracing a crossbow
during a bolt wind-up. A humanoid has the same 25 channels and optionally a ring centre
(3 × i32), radius and fill (u16 each, fill normalized). A wolf has stride (f32),
movement, crouch and lunge (normalized bytes), fallen ticks (u16), flinch (u8)
and optionally an attack index (u8) and tick (u16). No strike ledger is sent.
When set, the following six bytes precede the target.

| Bytes | Meaning |
| --- | --- |
| 0 | Weapon index in the shared fight catalogue plus one, or zero for unsupported equipment |
| 1 | Chain step in bits 0–1, shield in bit 2, held placement slot plus one in bits 3–5 (zero when absent), bit 6 while the fighter reads the reticle's aim (#2098) |
| 2–3 | Charge ticks held, big-endian |
| 4–5 | Opening ticks remaining, big-endian |

The client reconstructs slot costs, charge tiers, empowered abilities and cooldowns from
the same kit as the zone, using the existing class, resource and cooldown fields.
The viewer receives no other player's queued inputs or hit ledger.

### Earlier training records

A quest sheet starts with the viewer's level in its high nibble and class code plus one in its low nibble (zero for unclassed).

Canonical players and character records carry the sorted stable IDs of taught techniques beside their quest logs. Previous layouts reconstruct the eligible Warden repertoire from the saved class and level and retain the saved quest history. Canonical forced movement also carries a tagged Broken Patrol approach origin or the responsible player's ID and the victim's knockback origin while the relevant physical move is active.

### Reset Character cooldown (#1588)

Each canonical player ends its record, after the recorded rares and before an optional training session, with Reset Character's cooldown: the ticks left (`u16`, at most 7,200, two minutes). The character record carries the same `u16` after its taught techniques (schema `0x3025`; records of schema `0x3288` and earlier load ready, with 0). The viewer's flags byte uses bit 5 while the cooldown runs; the ticks left (`u16`, 1–7,200) then follow the encounter claim, outside the projection's fixed part, so `MAX_WIRE_ENTITIES` is unchanged. Error code 77 `ResetNotReady` refuses a reset on its cooldown. Commands are unchanged. The canonical layout changed, so `PREVIOUS_LAYOUTS` reads protocol `d95323`'s checkpoints (fixture `fixtures/persistence/greyhaven-d95323/`, recorded on that release) and `4235a0`'s, which only the commands separate from it, with every player ready to reset.

### Vendor stock limits (#1589)

A canonical snapshot ends, after its smoke clouds, with the limited vendor offers' purchase counts (Atlas 5.3.i1589): a count (`u16`, at most `MAX_VENDOR_SALES`, 4,096), then per count in the zone's key order (global counts first, then each buyer's) its buyer, a tag byte (0 global; 1 a durable character, its ID as a length byte and the bytes; 2 a session-only player, its ID `u32`), the vendor NPC (`u32`), the offer index (`u32`), the refill period (`u64`, `tick / refill_ticks`) and the units sold in it (`u16`). Recovery checks each names a limited offer of the content, a buyer exactly for a per-player offer, a period no later than the snapshot's tick and a count within the limit, once. The waystone sheet ends with the limited offers the viewer or, for a global limit, anyone bought from this period: a count (`u8`, at most `MAX_LIMITED_OFFERS`, 32), then per offer in ascending `(npc, offer)` order the vendor NPC (`u32`), the offer index (`u32`), the units sold (`u16`, nonzero) and the tick it refills at (`u64`); a client treats an entry as spent from that tick. Error codes 78 `SoldOut` and 79 `PurchaseLimit` refuse a buy beyond a global or per-player limit. Commands and the character record are unchanged. The canonical layout changed, so `PREVIOUS_LAYOUTS` reads protocol `7d5ec4`'s checkpoints (fixture `fixtures/persistence/greyhaven-7d5ec4/`, recorded on that release) with no count remembered, every limited offer full.

### Hit reactions (#1627)

A canonical snapshot ends, after the purchase counts, with the running hit reactions (Atlas 5.2.i1627): a count (`u16`, at most one per player and creature), then per reaction in unit order the unit's [entity reference](#entity-references), its reaction code (`u8`: 0 flinch left, 1 flinch right, 2 stagger, 3 knockback, 4 shove) and the ticks since the blow (`u16`). Recovery checks each names a player or non-prop creature once, in order, and drops one on a dead unit or one that has run its course. A projected entity record carries a living player's or creature's reaction in one byte, 0 for none, else `1 + code` in its high three bits and the ticks since the blow (at most 31) in its low five: a player record in its appearance word's bits 14–21, a creature record in the weapon byte only a player's weapon uses. NPC and minion records carry none, so the record and `MAX_WIRE_ENTITIES` keep their size. Clients play a reaction from its blow's tick and start it again when the ticks since the blow drop. The viewer's flags byte uses bit 6 while its reaction holds its actions (Atlas 5.2.i1627-3); one byte then follows the encounter claim, before Reset Character's cooldown: the ticks the hold has left (1–127) in its low seven bits and, in its high bit, whether it holds movement too. Commands are refused during a hold with error code `Stunned`. Commands and the character record are otherwise unchanged. The canonical layout changed, so `PREVIOUS_LAYOUTS` reads protocol `d67487`'s checkpoints (fixture `fixtures/persistence/greyhaven-d67487/`, recorded on that release) with no reaction running.

### Action tails (#1692)

A canonical snapshot ends, after the running hit reactions, with the rolls and landings players' bodies are still drawn finishing (Atlas 5.2.i1692): a count (`u16`, at most one per player), then per tail in player order the player's ID (`u32`), its action (`u8`: 0 a dodge roll that ran its full length, 1 a plain landing whose recovery ran out), the tick of the action's hurt track it is at (`u16`, from the roll's length or the landing's recovery on) and a roll's turn off the facing as it ended (`i16` yaw units, 0 for a landing). The zone's hurt volumes follow the track on through the tail while the body stands still and begins nothing else; recovery checks each tail lies on its track's measured keys. Projections, commands and the character record are unchanged. The canonical layout changed, so `PREVIOUS_LAYOUTS` reads protocol `7d0044`'s checkpoints (fixture `fixtures/persistence/greyhaven-7d0044/`, recorded on that release) with no tail running.

### Footings and the viewer's motion (#1763)

A canonical snapshot ends, after the action tails, with the players whose walk carries something on (Atlas 5.1.i1763): a count (`u16`, at most one per player), then per footing in player order the player's ID (`u32`), its walk's drive `x` and `z` (`i32` subunits per tick each), its ticks off the ground since it last stood (`u8`, 255 once it jumped or rose) and its buffered jump's ticks left (`u8`, under one second). A player standing still with nothing buffered writes none. The viewer's flags byte uses bit 7 while the viewer moves (a footing or a non-zero body velocity); its footing as above and its exact body velocity (`i32` subunits per tick per axis, the entity record's is rounded) then follow the weapon masteries, 22 bytes, which its movement predictor restarts from. Commands, entity records and the character record are unchanged. The canonical layout changed, so `PREVIOUS_LAYOUTS` reads protocol `334547`'s checkpoints (fixture `fixtures/persistence/greyhaven-334547/`, recorded on that release) with every walk still.

### Winded creatures (#1770)

A canonical snapshot ends, after the footings, with the beasts still standing winded after a missed charge or heavy attack (Atlas 5.2.i1770): a count (`u16`, at most one per creature), then per creature in creature order its ID (`u32`) and the ticks it stays winded (`u16`, nonzero). Recovery checks each names a creature once and holds no more than the combat tuning's longest winded time (`content/greyhaven/combat.json`). Projections, commands and the character record are unchanged: clients read the window from the `Miss` a winded beast's blow already sends. The canonical layout changed, so `PREVIOUS_LAYOUTS` reads protocol `dcdff3`'s checkpoints (fixture `fixtures/persistence/greyhaven-dcdff3/`, recorded on that release) with no beast winded, and `334547`'s as before.

### Fresh fighting rules (#1897)

The fresh fighting rules (Atlas 5.2.i1896) add one command. **Fight** is tag 49, 7 bytes: version, tag, the input code (`u8`: 0 the basic attack, 1 the charge held, 2 released, 3 dropped, 4–7 the four class ability slots), the aim's yaw (`u16`) and its pitch (`i16`, yaw units above the horizon, within ±15 000). The aim is where the sender's reticle points as seen from its own character; the command names no unit. An unknown input code or a pitch out of range is refused when decoding. Only a zone whose content binds the fresh rules answers it (the combat sandbox's fresh fights, for now); every other zone refuses it with error code `NotReady`. A queued fighting input is canonical intent 41: its input code, yaw and pitch.

A canonical snapshot ends, after the winded creatures, with the fighters whose pacing under the fresh rules runs: a count (`u16`, at most one per player), then per fighter in player order its ID (`u32`), the ticks of recovery, lock, chain window, held charge and opening left (`u16` each) and the chain's next move (`u8`, 0–2). A fighter at rest is not written. Recovery checks each names a player once, is not at rest and is in range, and that a zone without the fresh rules holds none. Projections and the character record are unchanged: the browser's local host reads a fighter's bar, charge and opening from the zone for now (`LocalZone.fightView`), and they join the projection at the switch. The canonical layout changed, so `PREVIOUS_LAYOUTS` reads protocol `1cc8f1`'s checkpoints (fixture `fixtures/persistence/greyhaven-1cc8f1/`, recorded on that release) with every fighter at rest.

### Fighters on their skeleton (#1904)

The fight command keeps its tag and its 7 bytes; its input code now carries the edges the fighter's own rules read (`sim-fight`): 0 the basic attack pressed, 8 let go, 1 the charge pressed, 2 released, 3 what is held dropped, 4–7 a class slot's use (a placed slot's release, cast where the aim meets the ground), 9–12 a placed slot's press (its ring is held), and 16 + n the fight weapon of index n taken in hand (the rule files' weapons in name order). Codes 13–15 are no input and are refused when decoding; a slot past the fourth or a weapon the rules do not write is refused by the zone. In a zone that plays by the fresh rules a movement command's facing is where the fighter looks, not where its body faces at once, a roll or jump command is a request the fighter grants, and the earlier combat's commands (swing, directed strike, guard, use and release ability, cancel cast, selecting a hostile target) are answered with error code `NotReady`.

A canonical snapshot now ends, after the winded creatures, with every fighter not at rest, whole, so a replay continues mid-move, and with the tokens of the shots in flight (`mmorpg-protocol/src/fighters.rs` lists every field): a count (`u16`), then per fighter its player ID (`u32`), where it looks (a flag, yaw `u16`, pitch `i16`), the fight weapon it took in hand (`u8`, 255 for its default), its flags, chain, timers, held ring, key timers, stride, flinch and fall, the next token and its eight uses' ledgers, the press that waits, and the move in progress with its tick, lean, token, ground, the units it struck and the pose it began from; then a count (`u16`) and per projectile with a token its ID and token (`u32` each). Recovery checks each fighter is reachable and names a weapon the rules write, that a zone without the fresh rules holds none, and that under the fresh rules nothing of the earlier combat runs beside it (no queued or recovering swing, pending strike, timed swing, raised guard, open follow-up or cast). Projections and the character record are unchanged. The canonical layout changed, so `PREVIOUS_LAYOUTS` reads protocol `c159ec`'s checkpoints (fixture `fixtures/persistence/greyhaven-c159ec/`, recorded on that release), which closed with the first rules' pacing: each such fighter stands at rest.

### The equipped fight weapon (#1908)

A fighter fights with the weapon it has equipped (Atlas 5.2.i1908), so the weapon left the wire and the canonical state. The fight command keeps its tag and its 7 bytes, but input code 16 + n (a fight weapon taken in hand) is gone: codes 13 and up are no input and are refused when decoding. A canonical fighter no longer writes the fight weapon it took in hand after where it looks: what it holds is read from the player's equipped items (the main-hand item's fight weapon, and a shield in the off hand), which the snapshot already carries. Error code 80 (no fight weapon) refuses a press of hands that hold nothing with fight moves. Projections and the character record are unchanged. The canonical layout changed, so `PREVIOUS_LAYOUTS` reads protocol `00c942`'s checkpoints (fixture `fixtures/persistence/greyhaven-00c942/`, recorded on that release): a fighter's written weapon is read past, and one that was not at rest only for it stands at rest. A queued intent of that layout that takes a weapon in hand names an input that no longer exists and is refused; only a sandbox fight in progress could hold one, and no world saves one.

### Foes on the skeleton (#1916)

The demo's enemies fight on their skeletons under the fresh rules (Atlas 5.2.i1916), and a foe's attack in progress is canonical creature state, so a replay continues mid-swing. A canonical snapshot now closes, after the fighters and their shots' tokens, with the foes not at rest (`mmorpg-protocol/src/fighters.rs` lists every field): a count (`u16`), then per creature in ID order its ID (`u32`), its flags (alive, stunned), its crouch, stretch, stride phase and stride share (`f32` each), its flinch and the ticks since its death, and its attack in progress: which of its foe's attacks, its tick, the pose it began from, the unit it struck and where its ring lies. A foe of a creature the zone's content names no foe for, or one beside a beast's pending attack of the earlier rules, is refused when the zone restores the snapshot. Commands, projections and the character record are unchanged. The canonical layout changed, so `PREVIOUS_LAYOUTS` reads protocol `6efc39`'s checkpoints (fixture `fixtures/persistence/greyhaven-6efc39/`, recorded on that layout): they hold no foe, and every creature stands at rest as one.

### Pursuits (#1882)

How a creature's chase goes is canonical, so a restored fight gives up on the same tick (Atlas 5.2.i1882). A canonical snapshot now closes, after the foes, with the living creatures' pursuits not at rest: a count (`u16`), then per creature in ID order its ID (`u32`), the unit it chases (an entity reference, none allowed), the ticks it stalled (`u16`) and the spots it gave up on (a count `u8` of at most 8, then per spot its centre, three `i32`, and the tick until which it holds, `u64`). The canonical layout changed, so `PREVIOUS_LAYOUTS` reads protocol `d1942c`'s checkpoints (fixture `fixtures/persistence/greyhaven-d1942c/`, recorded on that release) with every chase just begun. Commands, projections and the character record are unchanged.

### Capsule trims (#1951)

How much of its box a player's collision capsule leaves out (tucked legs, a roll's low body, a body not yet grown back under a ceiling) depends on its way there, so it is canonical and a restored zone moves as the unbroken one. A canonical snapshot now closes, after the pursuits, with the players whose capsule is trimmed (`mmorpg-protocol/src/trims.rs`): a count (`u16`), then per player in ID order its ID (`u32`) and what its capsule leaves out below, above and all round, in units (three `u16`). A player not named has its whole capsule; one named twice, unknown or with nothing left out is refused, and the zone refuses a trim that leaves no capsule. The canonical layout changed, so `PREVIOUS_LAYOUTS` reads protocol `0fa530`'s checkpoints (fixture `fixtures/persistence/greyhaven-0fa530/`, recorded on that release) with every capsule low, which grows into the room it finds on the first tick. Commands, projections and the character record are unchanged.

### Mutual impacts (#1912)

Under the fresh rules two units whose attacks reach each other in the same tick both land their blows (Atlas 5.2.i1912), and the zone tells that once per pair and tick as a `MutualImpact` event (kind 31, to both parties and to observers who see both): `source` and `target` are the two units, the lower entity reference first; flags and amount are 0. It accompanies the two hits' own damage events and changes nothing by itself. The presentation observation fixture carries one, so the protocol ID changed; `PREVIOUS_LAYOUTS` names the ID before (`6b028f`) with the canonical layout of that change.

### The aim apart from the heading (#2098)

A fighter walks from its movement command's facing and attacks along its fight commands' aim (Atlas 5.2.i2098). A movement command never changes the aim. The fight command keeps its tag and its 7 bytes; input code 13 presses nothing and carries the aim alone. A client sends it while the viewer's combat bar has bit 6 set and for half a second after a fighting input, at most once per tick when the aim changes and every 50 ms otherwise. It is taken on arrival and queues no intent. The zone drops the aim once the fighter attacks nothing (no move running, recovering, waiting, held or charged, and no chain that may go on); without one the fighter looks where its movement command faces, so a sender of movement alone is unaffected.

A canonical fighter now writes the heading its keys walk from (a flag and a yaw `u16`) and then its aim (a flag, yaw `u16`, pitch `i16`), where it wrote one look (a flag, yaw, pitch). The canonical layout changed, so `PREVIOUS_LAYOUTS` reads protocol `851bd1`'s checkpoints (fixture `fixtures/persistence/greyhaven-851bd1/`, recorded on that layout): the look's yaw is the heading, and the look is the aim of a fighter that was attacking. The character record is unchanged.

### Braced foes (#2145)

Whether a heavy foe is braced (staggered, stunned or thrown, and no attack carried through since, Atlas 5.2.i2145) is canonical, so a restored fight goes on exactly. It is the value 4 in the flags of a [foe not at rest](#foes-on-the-skeleton-1916); every other byte is as before. A dead foe that is braced is refused. The canonical bytes' meaning changed, so `PREVIOUS_LAYOUTS` reads protocol `be0d8d`'s checkpoints (fixture `fixtures/persistence/greyhaven-be0d8d/`, recorded on that layout): that flag was never set, so no foe is braced. Commands, projections and the character record are unchanged: a player sees the flinch and the attack that follows.

### Strike contacts (#1817)

A sword blow that lands is followed by a `StrikeContact` event (kind 30, to both parties and observers): where the blade met the struck hurt volume, so every client draws its contact, sparks and marks at that point and not at a guess. `source` and `target` are the striker and the struck unit. The 32 flag bits hold the contact's offset from the target's centre, in centimetres from −256 to +255 per axis, stored biased by +256 in nine bits each (x at bits 0–8, y at 9–17, z at 18–26), and the struck body part's code in bits 27–31. The 16-bit amount holds the blade's direction of travel at the contact: its yaw in 1/1024 turns in the top ten bits and its rise in 1/64 half turns, from −31 to +31, biased by +32 in the low six. The zone measures it from the same trace that decided the hit (the timed chain strike's frames for its contact tick, a directed cut's swept frames, rewound like the hit test), at the first accepted frame and capsule, including the actual tolerance and magnetized yaw for a forgiven basic hit. The accepted witness is carried through damage resolution, not measured again. Event records stay 17 bytes; the protocol ID changes.
